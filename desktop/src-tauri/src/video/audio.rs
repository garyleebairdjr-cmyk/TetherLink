//! A video call's sound on Linux: the microphone through PipeWire's echo canceller, RNNoise and
//! the level control to Opus, and the other side's Opus through a small jitter buffer to the
//! speaker. 16 kHz mono like the phone-call chain, 20 ms packets. The webview never touches audio,
//! so only one echo canceller runs. Nothing is recorded or written anywhere.
//!
//! In a group call the microphone is encoded once and the packets go to every leg ([`Fan`]); what
//! arrives from each person has its own jitter buffer and decoder, and the speaker plays the sum,
//! each person at the volume chosen on this computer.
use super::rtc::Cmd;
use crate::{callaudio::{is_headphones, pactl, pulse}, voice::{self, CallOpts}};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{atomic::{AtomicBool, AtomicU32, Ordering}, mpsc::{self, Receiver, Sender}, Arc, Mutex},
    thread::JoinHandle,
    time::Duration,
};

/// Where our encoded sound goes: one sender per leg of the call, by the leg's number.
pub type Fan = Arc<Mutex<Vec<(u32, Sender<Cmd>)>>>;
/// Per person (by leg number): the volume chosen here (1.0 normal, 0.0 muted here), and how loud
/// they were in the last 20 ms (dBFS), for the active speaker.
pub type Gains = Arc<Mutex<HashMap<u32, f32>>>;
pub type Levels = Arc<Mutex<HashMap<u32, f32>>>;
fn send_all(fan: &Fan, data: &[u8], samples: u64) -> bool {
    let mut f = fan.lock().unwrap_or_else(|e| e.into_inner());
    f.retain(|(_, tx)| tx.send(Cmd::Audio { data: data.to_vec(), samples }).is_ok());
    true
}
enum Play {
    Packet(u32, u64, Vec<u8>),
    Forget(u32),
}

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
    /// Slots concealed in a row with nothing waiting (a lost packet, not a pause).
    missed: u32,
    /// Slots played since the queue was last trimmed back toward the target.
    since_trim: u32,
}
pub enum Slot {
    Packet(Vec<u8>),
    Lost,
    Silence,
}
impl Jitter {
    pub fn new(target: usize, max: usize) -> Self {
        Self { q: BTreeMap::new(), next: None, playing: false, target, max, lost: 0, missed: 0, since_trim: 0 }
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
        let Some(mut n) = self.next else { return Slot::Silence };
        // More waiting than the target (it grew after a burst): skip one slot every half second,
        // or every 100 ms when far above it, so the delay comes back down instead of staying high.
        self.since_trim += 1;
        let every = if self.q.len() > self.target + 4 { 5 } else { 25 };
        if self.q.len() > self.target + 1 && self.since_trim >= every {
            if let Some(first) = self.q.keys().next().copied() { self.q.remove(&first); n = first + TICKS; }
            self.since_trim = 0;
        }
        if let Some(p) = self.q.remove(&n) {
            self.next = Some(n + TICKS);
            self.missed = 0;
            return Slot::Packet(p);
        }
        if self.q.is_empty() {
            // Nothing waiting: a lost packet (conceal it and keep time), or, after 3 slots, a
            // pause (wait to refill instead of concealing silence forever).
            self.missed += 1;
            if self.missed <= 3 {
                self.lost += 1;
                self.next = Some(n + TICKS);
                return Slot::Lost;
            }
            self.playing = false;
            self.next = None;
            self.missed = 0;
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
    play: Sender<Play>,
    pub gains: Gains,
    pub levels: Levels,
    /// Levels for the meter, dBFS × 10 offset by 1000 (0 = silent).
    pub mic_level: Arc<AtomicU32>,
    pub jitter_ms: Arc<AtomicU32>,
    pub lost: Arc<AtomicU32>,
    pub label: String,
}
impl Audio {
    /// One Opus packet from the person on leg `leg`.
    pub fn received(&self, leg: u32, ts48: u64, data: Vec<u8>) {
        let _ = self.play.send(Play::Packet(leg, ts48, data));
    }
    /// That leg is gone: drop its buffer and decoder.
    pub fn forget(&self, leg: u32) {
        let _ = self.play.send(Play::Forget(leg));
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

/// Starts the call's sound. Encoded packets go to every leg in `net`.
pub fn start(o: &CallOpts, net: Fan) -> Result<Audio, String> {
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
    let (gains, levels): (Gains, Levels) = Default::default();
    let (g2, lv2) = (gains.clone(), levels.clone());
    let t2 = std::thread::Builder::new().name("tl-video-spk".into()).spawn(move || speaker_loop(out, play_rx, s2, j2, l2, g2, lv2)).map_err(|e| e.to_string())?;
    Ok(Audio { stop, threads: vec![t1, t2], modules, muted, play: play_tx, gains, levels, mic_level, jitter_ms, lost, label })
}

fn mic_loop(rec: pulse::Stream, net: Fan, o: CallOpts, stop: Arc<AtomicBool>, muted: Arc<AtomicBool>, level: Arc<AtomicU32>) {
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
                send_all(&net, &out[..n], samples);
            }
            samples += TICKS;
            pcm.drain(..PACKET);
        }
    }
}

/// One person's sound on its way to the speaker.
struct Voice {
    j: Jitter,
    dec: opus::Decoder,
}
/// Mixes everyone's sound into 20 ms slots: each person through their own jitter buffer and
/// decoder, at their volume here, summed and kept from clipping.
pub struct Mixer {
    voices: HashMap<u32, Voice>,
    pcm: Vec<f32>,
    pub lost: u32,
}
impl Default for Mixer {
    fn default() -> Self {
        Self { voices: HashMap::new(), pcm: vec![0f32; PACKET], lost: 0 }
    }
}
impl Mixer {
    pub fn push(&mut self, leg: u32, ts: u64, data: Vec<u8>) {
        let v = match self.voices.entry(leg) {
            std::collections::hash_map::Entry::Occupied(o) => o.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => match opus::Decoder::new(RATE, opus::Channels::Mono) {
                Ok(dec) => e.insert(Voice { j: Jitter::new(2, 10), dec }),
                Err(_) => return,
            },
        };
        v.j.push(ts, data);
    }
    pub fn forget(&mut self, leg: u32) {
        self.voices.remove(&leg);
    }
    /// The next 20 ms, or None when nobody has anything to play. `levels` gets each person's level.
    pub fn next(&mut self, gains: &HashMap<u32, f32>, levels: &mut HashMap<u32, f32>) -> Option<Vec<f32>> {
        let mut mix = vec![0f32; PACKET];
        let mut any = false;
        let mut lost = 0;
        for (leg, v) in self.voices.iter_mut() {
            let n = match v.j.pop() {
                Slot::Packet(p) => v.dec.decode_float(&p, &mut self.pcm, false).unwrap_or(0),
                Slot::Lost => v.dec.decode_float(&[], &mut self.pcm, false).unwrap_or(0),
                Slot::Silence => { levels.insert(*leg, -100.0); continue }
            };
            lost += v.j.lost;
            any = true;
            let g = gains.get(leg).copied().unwrap_or(1.0);
            levels.insert(*leg, voice::db(voice::power(&self.pcm[..n])));
            for (m, s) in mix.iter_mut().zip(&self.pcm[..n]) { *m += s * g; }
        }
        self.lost = lost;
        if !any { return None }
        // Several people at once must not clip: soft-limit the sum.
        for m in mix.iter_mut() { if m.abs() > 0.9 { *m = m.signum() * (0.9 + (m.abs() - 0.9).tanh() * 0.1); } }
        Some(mix)
    }
    pub fn depth_ms(&self) -> u32 {
        self.voices.values().map(|v| v.j.depth_ms()).max().unwrap_or(0)
    }
}

fn speaker_loop(out: pulse::Stream, rx: Receiver<Play>, stop: Arc<AtomicBool>, depth: Arc<AtomicU32>, lost: Arc<AtomicU32>, gains: Gains, levels: Levels) {
    let mut mixer = Mixer::default();
    let silence = vec![0f32; BLOCK];
    let mut lv = HashMap::new();
    while !stop.load(Ordering::Relaxed) {
        while let Ok(p) = rx.try_recv() {
            match p { Play::Packet(l, ts, d) => mixer.push(l, ts, d), Play::Forget(l) => { mixer.forget(l); lv.remove(&l); } }
        }
        let g = gains.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let Some(pcm) = mixer.next(&g, &mut lv) else {
            // Nothing to play: write 10 ms of silence (paces this loop), then look again.
            if !pulse::write_frame(&out, &silence) { break; }
            continue;
        };
        *levels.lock().unwrap_or_else(|e| e.into_inner()) = lv.clone();
        depth.store(mixer.depth_ms(), Ordering::Relaxed);
        lost.store(mixer.lost, Ordering::Relaxed);
        // The write blocks for as long as the sound takes to play, which paces this loop.
        for c in pcm.chunks(BLOCK) {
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
    /// What arrived from each leg, for tests of group calls.
    pub heard_from: Arc<Mutex<HashMap<u32, u32>>>,
    /// Mouth-to-ear delays measured on the beeps, milliseconds (the last 50).
    pub delays: Arc<Mutex<Vec<u32>>>,
    dec: std::sync::Mutex<HashMap<u32, opus::Decoder>>,
    play: Sender<Play>,
}

fn wall_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}
/// The beep: the first 100 ms of every second of the clock, so a copy on the same computer can
/// tell how late it comes out.
fn beeping(ms: u64) -> bool { ms % 1000 < 100 }

/// Plays what arrives as the speaker would (each person through a jitter buffer and decoder, a
/// 20 ms slot at a time) but into nothing, and times when each beep comes out: from the moment the
/// sound was "captured" to the moment it would reach the speaker, plus the 10 ms playback buffer
/// the real speaker uses. Not included: the microphone's 10 ms capture buffer, the echo canceller
/// and the sound card's own delay.
fn tone_playout(rx: Receiver<Play>, stop: Arc<AtomicBool>, delays: Arc<Mutex<Vec<u32>>>) {
    let mut mixer = Mixer::default();
    let mut lv = HashMap::new();
    let mut quiet_since: u64 = 0;
    let mut loud = false;
    let begin = std::time::Instant::now();
    let mut k = 0u64;
    while !stop.load(Ordering::Relaxed) {
        while let Ok(p) = rx.try_recv() {
            match p { Play::Packet(l, ts, d) => mixer.push(l, ts, d), Play::Forget(l) => mixer.forget(l) }
        }
        if let Some(pcm) = mixer.next(&HashMap::new(), &mut lv) {
            let out_at = wall_ms() + 10;
            for (i, x) in pcm.iter().enumerate() {
                let at = out_at + (i as u64 * 1000 / RATE as u64);
                if x.abs() > 0.05 {
                    if !loud && at.saturating_sub(quiet_since) > 300 {
                        // The beep began at the last whole second of the clock.
                        let d = (at % 1000) as u32;
                        let mut v = delays.lock().unwrap_or_else(|e| e.into_inner());
                        v.push(d);
                        if v.len() > 50 { v.remove(0); }
                    }
                    loud = true;
                } else if loud {
                    loud = false; quiet_since = at;
                }
            }
        }
        k += 1;
        let due = begin + Duration::from_millis(k * 20);
        std::thread::sleep(due.saturating_duration_since(std::time::Instant::now()));
    }
}
impl Tone {
    pub fn start(net: Fan) -> Self {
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
                // These 20 ms were "heard by the microphone" just now: from 20 ms ago to now.
                let from = wall_ms().saturating_sub(20);
                let pcm: Vec<f32> = (0..PACKET).map(|i| {
                    let t = (k as usize * PACKET + i) as f32 / RATE as f32;
                    let ms = from + (i as u64 * 1000 / RATE as u64);
                    if quiet || !beeping(ms) { 0.0 } else { 0.2 * (t * 440.0 * std::f32::consts::TAU).sin() }
                }).collect();
                if let Ok(n) = enc.encode_float(&pcm, &mut out) {
                    send_all(&net, &out[..n], k * TICKS);
                }
                k += 1;
                let due = begin + Duration::from_millis(k * 20);
                std::thread::sleep(due.saturating_duration_since(std::time::Instant::now()));
            }
        });
        let (play, rx) = mpsc::channel();
        let delays: Arc<Mutex<Vec<u32>>> = Default::default();
        let (s2, d2) = (stop.clone(), delays.clone());
        let _ = std::thread::Builder::new().name("tl-video-tone-out".into()).spawn(move || tone_playout(rx, s2, d2));
        Self { stop, muted, heard: Default::default(), heard_from: Default::default(), delays, dec: Default::default(), play }
    }
    /// The middle of the measured mouth-to-ear delays, if any.
    pub fn delay_ms(&self) -> Option<u32> {
        let mut v = self.delays.lock().unwrap_or_else(|e| e.into_inner()).clone();
        v.sort_unstable();
        v.get(v.len() / 2).copied()
    }
    pub fn received(&self, leg: u32, ts48: u64, data: Vec<u8>) {
        let _ = self.play.send(Play::Packet(leg, ts48, data.clone()));
        let mut pcm = vec![0f32; PACKET * 3];
        let mut decs = self.dec.lock().unwrap_or_else(|e| e.into_inner());
        let d = match decs.entry(leg) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => match opus::Decoder::new(RATE, opus::Channels::Mono) { Ok(d) => e.insert(d), Err(_) => return },
        };
        if d.decode_float(&data, &mut pcm, false).is_ok_and(|n| n > 0) {
            self.heard.fetch_add(1, Ordering::Relaxed);
            *self.heard_from.lock().unwrap_or_else(|e| e.into_inner()).entry(leg).or_default() += 1;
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
        assert_eq!(n(j.pop()), -1, "a late packet is dropped; nothing waiting is a lost packet: concealed, time kept");
        assert_eq!((n(j.pop()), n(j.pop()), n(j.pop())), (-1, -1, -2), "after 3 slots it is a pause: the buffer refills");
        for i in 10..20 { j.push(i * TICKS, vec![i as u8]); }
        assert_eq!(n(j.pop()), 14, "too deep: the oldest were dropped to keep the delay small");
        assert_eq!(j.depth_ms(), 100);
        j.push(40 * TICKS, vec![40]);
        for _ in 15..20 { j.pop(); }
        assert_eq!(n(j.pop()), 40, "a long gap is skipped, not concealed");
    }
    #[test]
    fn jitter_buffer_comes_back_down_after_a_burst() {
        // One packet lost now and then must not leave the delay higher each time.
        let mut j = Jitter::new(2, 10);
        let mut t = 0u64;
        for _ in 0..2 { j.push(t * TICKS, vec![0]); t += 1; }
        for step in 0..500u64 {
            if step % 20 != 7 { j.push(t * TICKS, vec![0]); }
            t += 1;
            j.pop();
            // A burst of 6 at once (a stalled network catching up) every 100 slots, then 2 s without.
            if step % 100 == 50 && step < 400 { for _ in 0..6 { j.push(t * TICKS, vec![0]); t += 1; } }
        }
        assert!(j.depth_ms() <= 60, "back near the target: {} ms waiting", j.depth_ms());
    }
    #[test]
    fn the_mixer_plays_everyone_at_their_own_volume() {
        let mut e = opus::Encoder::new(RATE, opus::Channels::Mono, opus::Application::Voip).unwrap();
        let mut out = vec![0u8; 400];
        let tone = |f: f32, k: usize| -> Vec<f32> { (0..PACKET).map(|i| 0.3 * (((k * PACKET + i) as f32 / RATE as f32) * f * std::f32::consts::TAU).sin()).collect() };
        let mut m = Mixer::default();
        for k in 0..6 {
            for (leg, f) in [(1u32, 300.0), (2, 500.0)] {
                let n = e.encode_float(&tone(f, k), &mut out).unwrap();
                m.push(leg, k as u64 * TICKS, out[..n].to_vec());
            }
        }
        let mut lv = HashMap::new();
        let both = (0..4).filter_map(|_| m.next(&HashMap::new(), &mut lv)).last().unwrap();
        assert!(lv[&1] > -20.0 && lv[&2] > -20.0, "both are heard: {lv:?}");
        let muted_two: HashMap<u32, f32> = [(2, 0.0)].into();
        let one = m.next(&muted_two, &mut lv).unwrap();
        assert!(voice::db(voice::power(&one)) < voice::db(voice::power(&both)) - 1.0, "person 2 muted here");
        m.forget(1);
        assert!(m.next(&muted_two, &mut lv).is_some_and(|p| voice::db(voice::power(&p)) < -60.0), "only the muted one is left");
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
