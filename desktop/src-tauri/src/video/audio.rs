//! A video call's sound on Linux: the microphone through PipeWire's echo canceller, RNNoise and
//! the level control to Opus, and the other side's Opus through a small jitter buffer to the
//! speaker. 16 kHz mono like the phone-call chain, 20 ms packets. The webview never touches audio,
//! so only one echo canceller runs. Nothing is recorded or written anywhere.
use super::rtc::Cmd;
use crate::{callaudio::{is_headphones, pactl, pulse}, voice::{self, CallOpts}};
use std::{
    collections::BTreeMap,
    sync::{atomic::{AtomicBool, AtomicU32, Ordering}, mpsc::{self, Receiver, Sender}, Arc},
    thread::JoinHandle,
    time::Duration,
};

const RATE: u32 = 16000;
/// 10 ms blocks from the sound system, Opus packets of two blocks.
const BLOCK: usize = 160;
const PACKET: usize = 320;
/// RTP time per packet: Opus always counts at 48 kHz.
const TICKS: u64 = 960;

/// Orders packets by RTP time and hands one 20 ms slot at a time to the player, with Opus' own
/// concealment for a lost one. Waits for `target` packets before starting, and drops the oldest
/// when more than `max` are waiting, so the delay stays small.
pub struct Jitter {
    q: BTreeMap<u64, Vec<u8>>,
    next: Option<u64>,
    playing: bool,
    target: usize,
    max: usize,
    pub lost: u32,
}
pub enum Slot {
    Packet(Vec<u8>),
    Lost,
    Silence,
}
impl Jitter {
    pub fn new(target: usize, max: usize) -> Self {
        Self { q: BTreeMap::new(), next: None, playing: false, target, max, lost: 0 }
    }
    pub fn push(&mut self, ts: u64, data: Vec<u8>) {
        if self.next.is_some_and(|n| ts < n) {
            return; // too late, its slot was played
        }
        self.q.insert(ts, data);
        while self.q.len() > self.max {
            let first = *self.q.keys().next().expect("not empty");
            self.q.remove(&first);
            self.next = self.q.keys().next().copied();
        }
    }
    pub fn pop(&mut self) -> Slot {
        if !self.playing {
            if self.q.len() < self.target {
                return Slot::Silence;
            }
            self.playing = true;
            self.next = self.q.keys().next().copied();
        }
        let Some(n) = self.next else { return Slot::Silence };
        if let Some(p) = self.q.remove(&n) {
            self.next = Some(n + TICKS);
            return Slot::Packet(p);
        }
        if self.q.is_empty() {
            // Ran dry: wait to refill instead of concealing silence forever.
            self.playing = false;
            self.next = None;
            return Slot::Silence;
        }
        // A gap with later packets waiting: conceal it, or jump when the gap is long.
        let first = *self.q.keys().next().expect("not empty");
        if first > n + 3 * TICKS {
            self.next = Some(first);
            return self.pop();
        }
        self.lost += 1;
        self.next = Some(n + TICKS);
        Slot::Lost
    }
    pub fn depth_ms(&self) -> u32 {
        self.q.len() as u32 * 20
    }
}

pub struct Audio {
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
    modules: Vec<String>,
    pub muted: Arc<AtomicBool>,
    play: Sender<(u64, Vec<u8>)>,
    /// Levels for the meter, dBFS × 10 offset by 1000 (0 = silent).
    pub mic_level: Arc<AtomicU32>,
    pub jitter_ms: Arc<AtomicU32>,
    pub lost: Arc<AtomicU32>,
    pub label: String,
}
impl Audio {
    /// One Opus packet from the other side.
    pub fn received(&self, ts48: u64, data: Vec<u8>) {
        let _ = self.play.send((ts48, data));
    }
}
impl Drop for Audio {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
        for m in self.modules.iter().rev() {
            let _ = pactl(&["unload-module", m]);
        }
    }
}

/// Starts the call's sound. Encoded packets go to `net`.
pub fn start(o: &CallOpts, net: Sender<Cmd>) -> Result<Audio, String> {
    let ds = pactl(&["get-default-sink"]).unwrap_or_default();
    let dm = pactl(&["get-default-source"]).unwrap_or_default();
    let mic = if o.mic.is_empty() { dm } else { o.mic.clone() };
    let spk = if o.speaker.is_empty() { ds } else { o.speaker.clone() };
    let mut modules = Vec::new();
    let headphones = is_headphones(&spk);
    let cancel = !headphones && o.echo_reduce != "off";
    let (rec_dev, play_dev) = if cancel {
        // Our own canceller for this call, named like the phone-call one so device lists skip it.
        let opt = |k: &str, v: &str| format!("{k}={v}");
        let args = ["module-echo-cancel".to_string(), "source_name=tl_call_v_mic".into(), "sink_name=tl_call_v_spk".into(),
            opt("source_master", &mic), opt("sink_master", &spk), "aec_method=webrtc".into(),
            format!("aec_args=\"{}\"", crate::callaudio::aec_args(o.noise != "off", false)),
            "rate=16000".into(), "channels=1".into(), "channel_map=mono".into(),
            "source_properties=device.description=\"Tether Link video call microphone\"".into(),
            "sink_properties=device.description=\"Tether Link video call speaker\"".into()];
        let a: Vec<&str> = args.iter().map(String::as_str).collect();
        let m = pactl(&{ let mut v = vec!["load-module"]; v.extend(a); v })?;
        modules.push(m);
        ("tl_call_v_mic".to_string(), "tl_call_v_spk".to_string())
    } else {
        (mic.clone(), spk.clone())
    };
    let label = format!("video call audio: echo_cancel={cancel} headphones={headphones} noise={} agc={}", o.noise, o.agc);
    let open = |dir: std::ffi::c_int, dev: &str, what: &str, attr: fn() -> pulse::BufferAttr| {
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        loop {
            if let Some(s) = pulse::open(dir, dev, what, attr()) { return Ok(s) }
            if std::time::Instant::now() > deadline { return Err(format!("could not open the {what}")) }
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let rec = open(pulse::RECORD, &rec_dev, "video call microphone", pulse::record_attr);
    let out = open(pulse::PLAY, &play_dev, "video call speaker", pulse::play_attr);
    let (rec, out) = match (rec, out) {
        (Ok(r), Ok(p)) => (r, p),
        (Err(e), _) | (_, Err(e)) => {
            for m in modules.iter().rev() { let _ = pactl(&["unload-module", m]); }
            return Err(e);
        }
    };
    let stop = Arc::new(AtomicBool::new(false));
    let muted = Arc::new(AtomicBool::new(false));
    let mic_level = Arc::new(AtomicU32::new(0));
    let (jitter_ms, lost) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
    let (play_tx, play_rx) = mpsc::channel();
    let o2 = o.clone();
    let (s1, m1, l1) = (stop.clone(), muted.clone(), mic_level.clone());
    let t1 = std::thread::Builder::new().name("tl-video-mic".into()).spawn(move || mic_loop(rec, net, o2, s1, m1, l1)).map_err(|e| e.to_string())?;
    let (s2, j2, l2) = (stop.clone(), jitter_ms.clone(), lost.clone());
    let t2 = std::thread::Builder::new().name("tl-video-spk".into()).spawn(move || speaker_loop(out, play_rx, s2, j2, l2)).map_err(|e| e.to_string())?;
    Ok(Audio { stop, threads: vec![t1, t2], modules, muted, play: play_tx, mic_level, jitter_ms, lost, label })
}

fn mic_loop(rec: pulse::Stream, net: Sender<Cmd>, o: CallOpts, stop: Arc<AtomicBool>, muted: Arc<AtomicBool>, level: Arc<AtomicU32>) {
    let Ok(mut enc) = opus::Encoder::new(RATE, opus::Channels::Mono, opus::Application::Voip) else { return };
    let _ = enc.set_bitrate(opus::Bitrate::Bits(24_000));
    let _ = enc.set_inband_fec(true);
    let _ = enc.set_packet_loss_perc(10);
    let mut denoise = (o.noise == "high").then(voice::Denoiser::default);
    let mut agc = o.agc.then(voice::Agc::default);
    let mut block = vec![0f32; BLOCK];
    let mut pcm: Vec<f32> = Vec::with_capacity(PACKET);
    let mut out = vec![0u8; 400];
    let mut samples = 0u64;
    while !stop.load(Ordering::Relaxed) {
        if !pulse::read_frame(&rec, &mut block) { break; }
        let mut b = block.clone();
        if let Some(d) = denoise.as_mut() { b = d.process(&b); }
        let p = voice::power(&b);
        // After the canceller, what is left above the room's noise is this end talking.
        if let Some(a) = agc.as_mut() { b = a.process(&b, voice::db(p) > -45.0); }
        level.store((1000.0 + voice::db(voice::power(&b)) * 10.0).max(0.0) as u32, Ordering::Relaxed);
        if muted.load(Ordering::Relaxed) { b.iter_mut().for_each(|s| *s = 0.0); }
        pcm.extend_from_slice(&b);
        if pcm.len() >= PACKET {
            if let Ok(n) = enc.encode_float(&pcm[..PACKET], &mut out) {
                if net.send(Cmd::Audio { data: out[..n].to_vec(), samples }).is_err() { break; }
            }
            samples += TICKS;
            pcm.drain(..PACKET);
        }
    }
}

fn speaker_loop(out: pulse::Stream, rx: Receiver<(u64, Vec<u8>)>, stop: Arc<AtomicBool>, depth: Arc<AtomicU32>, lost: Arc<AtomicU32>) {
    let Ok(mut dec) = opus::Decoder::new(RATE, opus::Channels::Mono) else { return };
    let mut j = Jitter::new(2, 10);
    let mut pcm = vec![0f32; PACKET];
    let silence = vec![0f32; BLOCK];
    while !stop.load(Ordering::Relaxed) {
        while let Ok((ts, d)) = rx.try_recv() { j.push(ts, d); }
        let n = match j.pop() {
            Slot::Packet(p) => dec.decode_float(&p, &mut pcm, false).unwrap_or(0),
            Slot::Lost => dec.decode_float(&[], &mut pcm, false).unwrap_or(0),
            Slot::Silence => {
                // Nothing to play: write 10 ms of silence (paces this loop), then look again.
                if !pulse::write_frame(&out, &silence) { break; }
                continue;
            }
        };
        depth.store(j.depth_ms(), Ordering::Relaxed);
        lost.store(j.lost, Ordering::Relaxed);
        // The write blocks for as long as the sound takes to play, which paces this loop.
        for c in pcm[..n].chunks(BLOCK) {
            if !pulse::write_frame(&out, c) { return; }
        }
    }
}

/// A test tone instead of the microphone, and a decoder that only counts what arrives: for tests,
/// two copies on one computer and demo mode. Never touches a real microphone or speaker.
pub struct Tone {
    stop: Arc<AtomicBool>,
    pub muted: Arc<AtomicBool>,
    pub heard: Arc<AtomicU32>,
    dec: std::sync::Mutex<Option<opus::Decoder>>,
}
impl Tone {
    pub fn start(net: Sender<Cmd>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let muted = Arc::new(AtomicBool::new(false));
        let (s, m) = (stop.clone(), muted.clone());
        let _ = std::thread::Builder::new().name("tl-video-tone".into()).spawn(move || {
            let Ok(mut enc) = opus::Encoder::new(RATE, opus::Channels::Mono, opus::Application::Voip) else { return };
            let mut out = vec![0u8; 400];
            let begin = std::time::Instant::now();
            let mut k = 0u64;
            while !s.load(Ordering::Relaxed) {
                let quiet = m.load(Ordering::Relaxed);
                let pcm: Vec<f32> = (0..PACKET).map(|i| {
                    let t = (k as usize * PACKET + i) as f32 / RATE as f32;
                    if quiet { 0.0 } else { 0.2 * (t * 440.0 * std::f32::consts::TAU).sin() }
                }).collect();
                if let Ok(n) = enc.encode_float(&pcm, &mut out) {
                    if net.send(Cmd::Audio { data: out[..n].to_vec(), samples: k * TICKS }).is_err() { break; }
                }
                k += 1;
                let due = begin + Duration::from_millis(k * 20);
                std::thread::sleep(due.saturating_duration_since(std::time::Instant::now()));
            }
        });
        Self { stop, muted, heard: Default::default(), dec: std::sync::Mutex::new(opus::Decoder::new(RATE, opus::Channels::Mono).ok()) }
    }
    pub fn received(&self, _ts48: u64, data: Vec<u8>) {
        let mut pcm = vec![0f32; PACKET * 3];
        if let Some(d) = self.dec.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            if d.decode_float(&data, &mut pcm, false).is_ok_and(|n| n > 0) {
                self.heard.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}
impl Drop for Tone {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// For the call screen: whether a microphone level is above silence.
pub fn level_db(v: &AtomicU32) -> f32 {
    (v.load(Ordering::Relaxed) as f32 - 1000.0) / 10.0
}

#[cfg(test)]
mod tests {
    use super::*;
    fn n(s: Slot) -> i64 {
        match s { Slot::Packet(p) => p[0] as i64, Slot::Lost => -1, Slot::Silence => -2 }
    }
    #[test]
    fn jitter_buffer_orders_conceals_and_catches_up() {
        let mut j = Jitter::new(2, 6);
        assert_eq!(n(j.pop()), -2, "waits for two packets");
        j.push(2 * TICKS, vec![2]);
        j.push(TICKS, vec![1]);
        assert_eq!((n(j.pop()), n(j.pop())), (1, 2), "reordered");
        j.push(4 * TICKS, vec![4]);
        assert_eq!((n(j.pop()), n(j.pop())), (-1, 4), "3 lost: concealed");
        j.push(3 * TICKS, vec![3]);
        assert_eq!(n(j.pop()), -2, "a late packet is dropped, and the buffer refills");
        for i in 10..20 { j.push(i * TICKS, vec![i as u8]); }
        assert_eq!(n(j.pop()), 14, "too deep: the oldest were dropped to keep the delay small");
        assert_eq!(j.depth_ms(), 100);
        j.push(40 * TICKS, vec![40]);
        for _ in 15..20 { j.pop(); }
        assert_eq!(n(j.pop()), 40, "a long gap is skipped, not concealed");
    }
    #[test]
    fn opus_round_trip_at_16khz() {
        let mut e = opus::Encoder::new(RATE, opus::Channels::Mono, opus::Application::Voip).unwrap();
        let mut d = opus::Decoder::new(RATE, opus::Channels::Mono).unwrap();
        let x = voice::speech(1, 0.5, 120.0);
        let mut out = vec![0u8; 400];
        let mut pcm = vec![0f32; PACKET];
        let mut heard = Vec::new();
        for c in x.chunks(PACKET).filter(|c| c.len() == PACKET) {
            let k = e.encode_float(c, &mut out).unwrap();
            let m = d.decode_float(&out[..k], &mut pcm, false).unwrap();
            heard.extend_from_slice(&pcm[..m]);
        }
        assert!(voice::db(voice::power(&heard)) > voice::db(voice::power(&x)) - 6.0, "Opus keeps the speech level");
    }
}
