//! Call audio processing that needs no sound system, so it runs and is tested on every platform:
//! the look-ahead delay line, 16 kHz to 48 kHz resampling for RNNoise, levels, and the synthetic
//! speech used by the echo tests. Only Linux plays calls through it so far.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]
use std::collections::VecDeque;

pub const RATE: usize = 16000;
/// 10 ms at 16 kHz.
#[cfg_attr(not(test), allow(dead_code))]
pub const FRAME: usize = 160;

/// How this computer handles a call's audio. Comes from Settings, Calls.
#[derive(Clone, Debug, Default)]
pub struct CallOpts {
    pub mic: String,
    pub speaker: String,
    /// off, low or high.
    pub noise: String,
    pub agc: bool,
    pub mic_volume: u32,
    /// off, normal or strong.
    pub echo_reduce: String,
    pub ducking: bool,
    pub delay_ms: u32,
}

/// Plays the caller a fixed time later. The gate reads the caller before this delay, so it can
/// lower the microphone before their voice comes out of the speaker.
pub struct DelayLine {
    buf: VecDeque<f32>,
}
impl DelayLine {
    pub fn new(ms: u32) -> Self {
        let n = ms.min(250) as usize * RATE / 1000;
        Self { buf: std::iter::repeat_n(0.0, n).collect() }
    }
    /// Takes one block and returns the block from `ms` earlier, the same length.
    pub fn push(&mut self, input: &[f32]) -> Vec<f32> {
        self.buf.extend(input.iter().copied());
        self.buf.drain(..input.len()).collect()
    }
}

/// Brings this end's voice to a steady level for the caller. Learns only from blocks the gate
/// passed as speech, so it never turns up echo or room noise. Up to +30 dB, never below 0 dB, and
/// a soft limit stops a sudden loud word from clipping.
pub struct Agc {
    gain: f32,
}
impl Default for Agc {
    fn default() -> Self { Self { gain: 1.0 } }
}
impl Agc {
    /// Speech peaks near -6 dBFS; its average power sits about here.
    const TARGET: f32 = 0.01; // -20 dBFS
    const MAX: f32 = 31.6; // +30 dB
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn gain(&self) -> f32 { self.gain }
    /// `speech` says whether the gate judged this block to be this end talking.
    pub fn process(&mut self, x: &[f32], speech: bool) -> Vec<f32> {
        let start = self.gain;
        if speech {
            let p = power(x);
            if p > 1e-9 {
                let want = (Self::TARGET / p).sqrt().clamp(1.0, Self::MAX);
                // Closes 1% of the gap each block going up (about 2.5 s to settle), 5% going down.
                let rate: f32 = if want > self.gain { 0.01 } else { 0.05 };
                self.gain *= (want / self.gain).powf(rate.min(1.0));
                if want < self.gain { self.gain = self.gain.min(want * 2.0); }
            }
        }
        let n = x.len().max(1) as f32;
        x.iter().enumerate().map(|(i, v)| {
            let g = start + (self.gain - start) * (i as f32 + 1.0) / n;
            let y = v * g;
            // Soft limit above about -3 dBFS.
            if y.abs() > 0.7 { y.signum() * (0.7 + 0.3 * ((y.abs() - 0.7) / 0.3).tanh()) } else { y }
        }).collect()
    }
}

/// How one microphone did in the microphone test.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MicScore {
    /// Loud parts (the voice), in dBFS.
    pub voice_db: f32,
    /// Quiet parts (the room), in dBFS.
    pub noise_db: f32,
    /// How far the voice stands above the room, in dB. Higher is better.
    pub clarity_db: f32,
    /// Share of samples at full scale.
    pub clipped: f32,
    /// good, quiet, noisy, loud or silent.
    pub verdict: &'static str,
    /// Higher is better, for ranking.
    pub rank: f32,
}

/// Scores a recording made while the person stayed quiet, then talked.
pub fn score_mic(x: &[f32]) -> MicScore {
    let mut p: Vec<f32> = x.chunks(FRAME).filter(|c| c.len() == FRAME).map(power).collect();
    p.sort_by(|a, b| a.total_cmp(b));
    let at = |q: f32| p.get(((p.len() as f32 - 1.0) * q) as usize).copied().unwrap_or(0.0);
    let (voice_db, noise_db) = (db(at(0.9)), db(at(0.1)));
    let clarity_db = voice_db - noise_db;
    let clipped = if x.is_empty() { 0.0 } else { x.iter().filter(|v| v.abs() >= 0.99).count() as f32 / x.len() as f32 };
    // Very little sound, or only a faint steady hum: nothing reaches it. Plenty of steady sound is a noisy room.
    let verdict = if voice_db < -70.0 || (clarity_db < 3.0 && voice_db < -50.0) { "silent" }
        else if clipped > 0.001 { "loud" }
        else if clarity_db < 15.0 { "noisy" }
        else if voice_db < -40.0 { "quiet" }
        else { "good" };
    // Clarity matters most; a quiet microphone is fixed by its volume or the call's gain, so it costs less.
    let rank = clarity_db.min(50.0) - if verdict == "silent" { 100.0 } else if verdict == "loud" { 20.0 } else if voice_db < -40.0 { (-40.0 - voice_db) * 0.3 } else { 0.0 };
    MicScore { voice_db: voice_db.round(), noise_db: noise_db.round(), clarity_db: clarity_db.round(), clipped, verdict, rank }
}

/// Windowed-sinc low-pass filter with its history kept between blocks.
struct Fir {
    taps: Vec<f32>,
    hist: Vec<f32>,
}
impl Fir {
    fn lowpass(n: usize, cutoff: f32, rate: f32) -> Self {
        let fc = cutoff / rate;
        let m = (n - 1) as f32;
        let mut taps: Vec<f32> = (0..n).map(|i| {
            let x = i as f32 - m / 2.0;
            let sinc = if x == 0.0 { 2.0 * fc } else { (2.0 * std::f32::consts::PI * fc * x).sin() / (std::f32::consts::PI * x) };
            // Blackman window.
            let w = 0.42 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / m).cos() + 0.08 * (4.0 * std::f32::consts::PI * i as f32 / m).cos();
            sinc * w
        }).collect();
        let sum: f32 = taps.iter().sum();
        taps.iter_mut().for_each(|t| *t /= sum);
        Self { hist: vec![0.0; n - 1], taps }
    }
    fn run(&mut self, x: &[f32]) -> Vec<f32> {
        let n = self.taps.len();
        let mut buf = std::mem::take(&mut self.hist);
        buf.extend_from_slice(x);
        let out = (0..x.len()).map(|i| self.taps.iter().enumerate().map(|(k, t)| t * buf[i + n - 1 - k]).sum()).collect();
        self.hist = buf[buf.len() - (n - 1)..].to_vec();
        out
    }
}

/// RNNoise, which works on 10 ms blocks at 48 kHz. Call audio is 16 kHz, so each block is
/// resampled up and back down; the filters add about 1 ms, RNNoise itself 10 ms.
pub struct Denoiser {
    state: Box<nnnoiseless::DenoiseState<'static>>,
    up: Fir,
    down: Fir,
}
impl Default for Denoiser {
    fn default() -> Self {
        // 7 kHz keeps all of a wideband call and stops images of it above 8 kHz.
        Self { state: nnnoiseless::DenoiseState::new(), up: Fir::lowpass(48, 7000.0, 48000.0), down: Fir::lowpass(48, 7000.0, 48000.0) }
    }
}
impl Denoiser {
    /// One 10 ms block in, one out. Samples are -1..1.
    pub fn process(&mut self, x: &[f32]) -> Vec<f32> {
        let mut z = vec![0f32; x.len() * 3];
        // Zero-stuffing loses two thirds of the level; RNNoise expects 16-bit sample values.
        for (i, s) in x.iter().enumerate() { z[i * 3] = s * 3.0 * 32768.0; }
        let up = self.up.run(&z);
        let mut out = vec![0f32; up.len()];
        for (o, i) in out.chunks_mut(nnnoiseless::DenoiseState::FRAME_SIZE).zip(up.chunks(nnnoiseless::DenoiseState::FRAME_SIZE)) {
            if i.len() == nnnoiseless::DenoiseState::FRAME_SIZE { self.state.process_frame(o, i); } else { o.copy_from_slice(i); }
        }
        let low = self.down.run(&out);
        (0..x.len()).map(|i| low[i * 3] / 32768.0).collect()
    }
}

pub fn power(x: &[f32]) -> f32 {
    if x.is_empty() { 0.0 } else { x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32 }
}
/// Level in dB relative to full scale, floored at -100.
pub fn db(power: f32) -> f32 {
    10.0 * power.max(1e-10).log10()
}

/// Deterministic speech-like sound, for tests and the test vectors: a voiced buzz at `pitch` Hz
/// shaped by two moving formants, in syllables of 150 to 300 ms with short gaps and pauses
/// between words, plus a little breath noise. Not a recording, so it holds nobody's voice.
pub fn speech(seed: u32, secs: f32, pitch: f32) -> Vec<f32> {
    let mut x = seed.wrapping_mul(2654435761).max(1);
    let mut rnd = move || { x ^= x << 13; x ^= x >> 17; x ^= x << 5; (x as f32 / u32::MAX as f32) * 2.0 - 1.0 };
    let n = (secs * RATE as f32) as usize;
    let mut out = Vec::with_capacity(n);
    let (mut phase, mut syl_left, mut gap_left) = (0f32, 0usize, 0usize);
    let (mut f1, mut f2, mut env) = (500f32, 1500f32, 0f32);
    // Two resonators, as a vocal tract.
    let mut res = [[0f32; 2]; 2];
    let tau = 2.0 * std::f32::consts::PI / RATE as f32;
    while out.len() < n {
        if syl_left == 0 && gap_left == 0 {
            syl_left = RATE * (150 + ((rnd() + 1.0) * 75.0) as usize) / 1000;
            f1 = 350.0 + (rnd() + 1.0) * 250.0;
            f2 = 900.0 + (rnd() + 1.0) * 800.0;
        }
        let on = syl_left > 0;
        if on {
            syl_left -= 1;
            if syl_left == 0 { gap_left = RATE * if rnd() > 0.4 { 250 } else { 50 } / 1000; }
        } else {
            gap_left = gap_left.saturating_sub(1);
        }
        env += ((if on { 1.0 } else { 0.0 }) - env) * 0.004;
        let p = pitch * (1.0 + 0.03 * rnd());
        phase += p / RATE as f32;
        let buzz = if phase >= 1.0 { phase -= 1.0; 1.0 } else { 0.0 };
        let mut s = buzz + 0.02 * rnd();
        for (k, f) in [f1, f2].iter().enumerate() {
            let r = 0.97f32;
            let y = s + 2.0 * r * (f * tau).cos() * res[k][0] - r * r * res[k][1];
            res[k][1] = res[k][0];
            res[k][0] = y;
            s = y * (1.0 - r);
        }
        out.push(s * env * 6.0);
    }
    // Normalise to a typical speaking level, peaks near -6 dBFS.
    let peak = out.iter().fold(0f32, |m, v| m.max(v.abs())).max(1e-6);
    out.iter_mut().for_each(|v| *v *= 0.5 / peak);
    out
}

/// 16-bit mono WAV at 16 kHz.
#[cfg_attr(not(test), allow(dead_code))]
pub fn wav(samples: &[f32]) -> Vec<u8> {
    let n = (samples.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + n as usize);
    b.extend(b"RIFF");
    b.extend((36 + n).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend((RATE as u32).to_le_bytes());
    b.extend((RATE as u32 * 2).to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend(n.to_le_bytes());
    for s in samples { b.extend(((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()); }
    b
}
/// Samples of a 16-bit mono WAV, -1..1.
#[cfg_attr(not(test), allow(dead_code))]
pub fn read_wav(b: &[u8]) -> Vec<f32> {
    let Some(i) = b.windows(4).position(|w| w == b"data") else { return vec![] };
    b[i + 8..].as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c) as f32 / 32768.0).collect()
}

/// Where the caller's sound shows up in the microphone, in samples: the lag with the strongest
/// match between what was played and what was heard, and how strong it is (0 to 1).
pub fn find_lag(played: &[f32], heard: &[f32], max_lag: usize) -> (usize, f32) {
    let mut best = (0, 0f32);
    let n = played.len().min(heard.len()).saturating_sub(max_lag);
    if n == 0 { return best; }
    let ep: f32 = played[..n].iter().map(|v| v * v).sum();
    for lag in 0..=max_lag {
        let h = &heard[lag..lag + n];
        let eh: f32 = h.iter().map(|v| v * v).sum();
        if ep < 1e-9 || eh < 1e-9 { continue; }
        let dot: f32 = played[..n].iter().zip(h).map(|(a, b)| a * b).sum();
        let c = dot.abs() / (ep.sqrt() * eh.sqrt());
        if c > best.1 { best = (lag, c); }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delay_line_delays_by_the_set_time() {
        let mut d = DelayLine::new(20);
        let a: Vec<f32> = (0..FRAME).map(|i| i as f32).collect();
        assert!(d.push(&a).iter().all(|v| *v == 0.0));
        assert!(d.push(&vec![0.0; FRAME]).iter().all(|v| *v == 0.0));
        assert_eq!(d.push(&vec![0.0; FRAME]), a);
        assert!(DelayLine::new(0).push(&a) == a);
    }

    #[test]
    fn resampling_keeps_speech_band_level() {
        // A 1 kHz tone survives the up and down filters at the same level.
        let mut up = Fir::lowpass(48, 7000.0, 48000.0);
        let mut down = Fir::lowpass(48, 7000.0, 48000.0);
        let x: Vec<f32> = (0..1600).map(|i| (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / 16000.0).sin() * 0.5).collect();
        let mut z = vec![0f32; x.len() * 3];
        for (i, s) in x.iter().enumerate() { z[i * 3] = s * 3.0; }
        let back: Vec<f32> = down.run(&up.run(&z)).iter().step_by(3).copied().collect();
        let (a, b) = (power(&x[400..]), power(&back[400..]));
        assert!((db(a) - db(b)).abs() < 0.5, "{} vs {}", db(a), db(b));
    }

    #[test]
    fn denoiser_quiets_steady_noise() {
        let mut d = Denoiser::default();
        let mut seed = 7u32;
        let mut noise = || { seed ^= seed << 13; seed ^= seed >> 17; seed ^= seed << 5; (seed as f32 / u32::MAX as f32 - 0.5) * 0.05 };
        let mut before = 0f32;
        let mut after = 0f32;
        for i in 0..200 {
            let x: Vec<f32> = (0..FRAME).map(|_| noise()).collect();
            let y = d.process(&x);
            if i >= 100 { before += power(&x); after += power(&y); }
        }
        assert!(db(before) - db(after) > 10.0, "noise reduced only {} dB", db(before) - db(after));
    }

    #[test]
    fn finds_the_delay_between_played_and_heard() {
        let played = speech(3, 1.0, 140.0);
        let lag = 37 * RATE / 1000;
        let heard: Vec<f32> = std::iter::repeat_n(0.0, lag).chain(played.iter().map(|v| v * 0.3)).collect();
        let (found, strength) = find_lag(&played, &heard, 4000);
        assert_eq!(found, lag);
        assert!(strength > 0.9);
    }

    #[test]
    fn agc_brings_a_quiet_voice_up_and_leaves_noise_alone() {
        let quiet: Vec<f32> = speech(5, 6.0, 180.0).iter().map(|v| v * 0.01).collect(); // 40 dB down
        let mut agc = Agc::default();
        let out: Vec<f32> = quiet.chunks(FRAME).flat_map(|c| agc.process(c, power(c) > 1e-8)).collect();
        let last = 3 * RATE..6 * RATE;
        let gained = db(power(&out[last.clone()])) - db(power(&quiet[last]));
        assert!(gained > 25.0 && gained <= 30.5, "gain {gained} dB");
        assert!(out.iter().all(|v| v.abs() <= 1.0));
        // Not speech: the gain stays where it was.
        let mut idle = Agc::default();
        idle.process(&vec![0.001; FRAME], false);
        assert_eq!(idle.gain(), 1.0);
    }

    #[test]
    fn mic_scores_tell_good_from_noisy_quiet_and_dead() {
        let mut seed = 9u32;
        let mut hiss = |a: f32| { seed ^= seed << 13; seed ^= seed >> 17; seed ^= seed << 5; (seed as f32 / u32::MAX as f32 - 0.5) * a };
        let talk = speech(4, 4.0, 160.0);
        let take = |gain: f32, noise: f32, h: &mut dyn FnMut(f32) -> f32| -> Vec<f32> {
            std::iter::repeat_n(0.0, RATE).chain(talk.iter().copied()).map(|v| v * gain + h(noise)).collect()
        };
        let good = score_mic(&take(0.5, 0.0005, &mut hiss));
        let quiet = score_mic(&take(0.01, 0.00001, &mut hiss));
        let noisy = score_mic(&take(0.3, 0.2, &mut hiss));
        let dead = score_mic(&vec![0.0; RATE * 5]);
        let loud: Vec<f32> = take(8.0, 0.0005, &mut hiss).iter().map(|v| v.clamp(-1.0, 1.0)).collect();
        assert_eq!((good.verdict, quiet.verdict, noisy.verdict, dead.verdict, score_mic(&loud).verdict), ("good", "quiet", "noisy", "silent", "loud"));
        assert!(good.rank > quiet.rank && quiet.rank > noisy.rank && noisy.rank > dead.rank, "{good:?} {quiet:?} {noisy:?}");
    }

    #[test]
    fn wav_round_trip() {
        let s = speech(1, 0.2, 120.0);
        let back = read_wav(&wav(&s));
        assert_eq!(back.len(), s.len());
        assert!(s.iter().zip(&back).all(|(a, b)| (a - b).abs() < 1e-3));
    }
}
