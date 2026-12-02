//! Phone calls through this computer's microphone and speakers (Linux, PipeWire).
//! The phone sends call audio to this computer as a Bluetooth hands-free unit, like a car kit.
//! While a call uses it, the caller is played on the chosen speaker and the chosen microphone is
//! sent to the phone, through WebRTC echo cancellation and, if wanted, noise suppression.
use serde_json::{json, Value};
use std::{process::Command, sync::Mutex, time::Duration};

fn pactl(args: &[&str]) -> Result<String, String> {
    let o = Command::new("pactl").args(args).output().map_err(|_| "The sound system could not be reached".to_string())?;
    if o.status.success() { Ok(String::from_utf8_lossy(&o.stdout).trim().to_string()) } else { Err(String::from_utf8_lossy(&o.stderr).trim().to_string()) }
}
fn list(kind: &str) -> Vec<Value> {
    pactl(&["-f", "json", "list", kind]).ok().and_then(|s| serde_json::from_str::<Vec<Value>>(&s).ok()).unwrap_or_default()
}
fn prop<'a>(v: &'a Value, k: &str) -> &'a str {
    v["properties"][k].as_str().unwrap_or("")
}
/// Ours and Bluetooth phones are not offered as choices.
fn real(v: &Value) -> bool {
    let n = v["name"].as_str().unwrap_or("");
    !n.starts_with("tl_call") && prop(v, "device.api") != "bluez5" && !prop(v, "device.class").contains("monitor") && prop(v, "media.class") != "Audio/Source/Virtual"
}

/// Microphones and speakers, plus whether the phone is ready to send call audio here.
pub fn devices() -> Value {
    let pick = |kind: &str, monitors: bool| -> Vec<Value> {
        list(kind).into_iter().filter(|v| real(v) && (monitors || !v["monitor_of_sink"].is_string() || v["monitor_of_sink"] == "n/a"))
            .map(|v| json!({"name": v["name"], "label": v["description"]})).collect()
    };
    json!({"mics": pick("sources", false), "speakers": pick("sinks", true), "phone": phone_card().is_some(), "active": held().is_some()})
}

/// The phone's Bluetooth card and the profile that carries calls when the phone is the gateway.
fn phone_card() -> Option<(String, String, String)> {
    list("cards").into_iter().find_map(|c| {
        if prop(&c, "device.api") != "bluez5" { return None }
        let profiles = c["profiles"].as_object()?;
        let call = profiles.keys().find(|p| p.contains("gateway"))?.clone();
        Some((c["name"].as_str()?.to_string(), call, c["active_profile"].as_str().unwrap_or("off").to_string()))
    })
}

struct Chain { modules: Vec<String>, card: String, before: String, mic: Option<(String, u32)> }
static CHAIN: Mutex<Option<Chain>> = Mutex::new(None);
fn held() -> std::sync::MutexGuard<'static, Option<Chain>> {
    CHAIN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Starts using this computer for the call. Safe to call again while running.
/// `mic_volume` 0 leaves the microphone level as it is; otherwise it is used for the call only.
pub fn start(mic: &str, speaker: &str, noise: bool, mic_volume: u32) -> Result<(), String> {
    let mut g = held();
    if g.is_some() { return Ok(()) }
    let (card, call, before) = phone_card().ok_or(NOT_READY)?;
    let (ds, dm) = (pactl(&["get-default-sink"]).unwrap_or_default(), pactl(&["get-default-source"]).unwrap_or_default());
    pactl(&["set-card-profile", &card, &call])?;
    let mut c = Chain { modules: vec![], card: card.clone(), before, mic: None };
    if mic_volume > 0 {
        let name = if mic.is_empty() { dm.clone() } else { mic.to_string() };
        if let Some(v) = source_volume(&name) { set_source_volume(&name, mic_volume); c.mic = Some((name, v)); }
    }
    let r = (|| {
        // The phone's two sides appear once the call profile is on.
        let (mut from, mut to) = (None, None);
        for _ in 0..30 {
            let mine = |v: &Value| v["properties"]["device.name"] == card.as_str() || v["properties"]["api.bluez5.address"].is_string() && card.contains(&prop(v, "api.bluez5.address").replace(':', "_"));
            from = list("sources").into_iter().find(|v| mine(v) && v["monitor_of_sink"].as_str().is_none_or(|m| m == "n/a")).and_then(|v| v["name"].as_str().map(String::from));
            to = list("sinks").into_iter().find(|v| mine(v)).and_then(|v| v["name"].as_str().map(String::from));
            if from.is_some() && to.is_some() { break }
            std::thread::sleep(Duration::from_millis(100));
        }
        let (from, to) = (from.ok_or(NOT_READY)?, to.ok_or(NOT_READY)?);
        let opt = |k: &str, v: &str| if v.is_empty() { String::new() } else { format!("{k}={v}") };
        let mut load = |args: Vec<String>| -> Result<(), String> {
            let args: Vec<&str> = std::iter::once("load-module").chain(args.iter().map(String::as_str).filter(|a| !a.is_empty())).collect();
            c.modules.push(pactl(&args)?);
            Ok(())
        };
        // Echo cancellation is always on: without it the caller hears themselves from the speakers.
        load(vec!["module-echo-cancel".into(), "source_name=tl_call_mic".into(), "sink_name=tl_call_spk".into(), opt("source_master", mic), opt("sink_master", speaker),
            "aec_method=webrtc".into(), format!("aec_args=\"{}\"", aec_args(noise)),
            "source_properties=device.description=\"Tether Link call microphone\"".into(), "sink_properties=device.description=\"Tether Link call speaker\"".into()])?;
        load(vec!["module-loopback".into(), format!("source={from}"), "sink=tl_call_spk".into(), "latency_msec=40".into(), "source_dont_move=true".into(), "sink_dont_move=true".into()])?;
        load(vec!["module-loopback".into(), "source=tl_call_mic".into(), format!("sink={to}"), "latency_msec=40".into(), "source_dont_move=true".into(), "sink_dont_move=true".into()])?;
        Ok(())
    })();
    // New devices must never become the system's default.
    if !ds.is_empty() { let _ = pactl(&["set-default-sink", &ds]); }
    if !dm.is_empty() { let _ = pactl(&["set-default-source", &dm]); }
    match r {
        Ok(()) => { *g = Some(c); Ok(()) }
        Err(e) => { undo(c); Err(e) }
    }
}
fn undo(c: Chain) {
    if let Some((name, v)) = &c.mic { set_source_volume(name, *v); }
    for m in c.modules.iter().rev() { let _ = pactl(&["unload-module", m]); }
    let _ = pactl(&["set-card-profile", &c.card, &c.before]);
}
pub fn stop() {
    if let Some(c) = held().take() { undo(c) }
}
/// A short sound on the chosen speaker.
pub fn test_speaker(speaker: &str) -> Result<(), String> {
    let f = "/usr/share/sounds/freedesktop/stereo/complete.oga";
    let mut c = Command::new("paplay");
    if !speaker.is_empty() { c.arg(format!("--device={speaker}")); }
    c.arg(f).status().ok().filter(|s| s.success()).map(|_| ()).ok_or_else(|| "Could not play a sound on that speaker".into())
}

/// Echo canceller settings. Delay-agnostic copes with Bluetooth's changing delay; automatic gain is
/// left off because it lifts leftover echo along with quiet voices.
pub fn aec_args(noise: bool) -> String {
    format!("webrtc.noise_suppression={noise} webrtc.gain_control=false webrtc.extended_filter=true webrtc.delay_agnostic=true webrtc.high_pass_filter=true webrtc.voice_detection=true")
}

// ---- echo test ----
const RATE: u32 = 16000;
/// Speech-like bursts: band-limited noise, 0.6 s on and 0.4 s off, for `secs`.
fn test_signal(secs: u32) -> Vec<i16> {
    let mut x: u32 = 12345;
    let (mut lo, mut hi) = (0f32, 0f32);
    (0..RATE * secs).map(|i| {
        x = x.wrapping_mul(1664525).wrapping_add(1013904223);
        let w = (x >> 9) as f32 / (1u32 << 23) as f32 * 2.0 - 1.0;
        // Rough 300-3400 Hz band: high-pass then low-pass.
        hi = 0.9 * (hi + w - lo); lo = w;
        let on = (i % RATE) < RATE * 6 / 10;
        (if on { hi * 9000.0 } else { 0.0 }).clamp(-32000.0, 32000.0) as i16
    }).collect()
}
fn wav(samples: &[i16]) -> Vec<u8> {
    let n = (samples.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + n as usize);
    b.extend(b"RIFF");
    b.extend((36 + n).to_le_bytes());
    b.extend(b"WAVEfmt "); b.extend(16u32.to_le_bytes()); b.extend(1u16.to_le_bytes()); b.extend(1u16.to_le_bytes());
    b.extend(RATE.to_le_bytes()); b.extend((RATE * 2).to_le_bytes()); b.extend(2u16.to_le_bytes()); b.extend(16u16.to_le_bytes());
    b.extend(b"data"); b.extend(n.to_le_bytes());
    for s in samples { b.extend(s.to_le_bytes()); }
    b
}
/// 16-bit mono samples from a WAV file written by pw-record.
fn read_wav(b: &[u8]) -> Vec<f32> {
    let Some(i) = b.windows(4).position(|w| w == b"data") else { return vec![] };
    b[i + 8..].as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c) as f32).collect()
}
fn source_volume(name: &str) -> Option<u32> {
    list("sources").into_iter().find(|v| v["name"] == name)?["volume"].as_object()?.values().next()?["value_percent"].as_str()?.trim_end_matches('%').parse().ok()
}
fn set_source_volume(name: &str, pct: u32) {
    let _ = pactl(&["set-source-volume", name, &format!("{pct}%")]);
}

/// Result of the echo test.
pub struct Tuning { pub mic_volume: u32, pub was: u32, pub clipped: f64, pub leftover_db: f64 }

/// Plays a test sound through the echo canceller, as in a call, and lowers the microphone until
/// the sound no longer clips it: clipped echo cannot be cancelled. Then measures what echo is
/// left. The system's own microphone level is put back afterwards.
pub fn tune(mic: &str, speaker: &str, noise: bool) -> Result<Tuning, String> {
    if held().is_some() { return Err("Not during a call".into()) }
    let dir = std::env::temp_dir().join(format!("tetherlink-echo-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = |n: &str| dir.join(n).display().to_string();
    std::fs::write(file("t.wav"), wav(&test_signal(5))).map_err(|e| e.to_string())?;
    let (ds, dm) = (pactl(&["get-default-sink"]).unwrap_or_default(), pactl(&["get-default-source"]).unwrap_or_default());
    let raw_mic = if mic.is_empty() { dm.clone() } else { mic.to_string() };
    let was = source_volume(&raw_mic).ok_or("The microphone was not found")?;
    let (sm, km) = (if mic.is_empty() { String::new() } else { format!("source_master={mic}") }, if speaker.is_empty() { String::new() } else { format!("sink_master={speaker}") });
    let aargs = format!("aec_args=\"{}\"", aec_args(noise));
    let load: Vec<&str> = ["load-module", "module-echo-cancel", "source_name=tl_test_mic", "sink_name=tl_test_spk", &sm, &km, "aec_method=webrtc", &aargs].into_iter().filter(|a| !a.is_empty()).collect();
    let module = pactl(&load)?;
    if !ds.is_empty() { let _ = pactl(&["set-default-sink", &ds]); }
    if !dm.is_empty() { let _ = pactl(&["set-default-source", &dm]); }
    // One pass: play the sound, record the plain microphone (48 kHz stereo, its own format) and
    // the canceller's output. Returns (share of clipped samples, leftover echo in dB).
    let pass = || -> Result<(f64, f64), String> {
        let rec = |target: &str, out: &str, rate: &str, ch: &str| Command::new("pw-record").args(["--target", target, "--rate", rate, "--channels", ch, "--format", "s16", out]).spawn();
        let mut a = rec("tl_test_mic", &file("aec.wav"), "16000", "1").map_err(|e| e.to_string())?;
        let mut b = rec(&raw_mic, &file("raw.wav"), "48000", "2").map_err(|e| e.to_string())?;
        std::thread::sleep(Duration::from_millis(300));
        let played = Command::new("pw-play").args(["--target", "tl_test_spk", &file("t.wav")]).status();
        std::thread::sleep(Duration::from_millis(400));
        for p in [&mut a, &mut b] { let _ = Command::new("kill").args(["-INT", &p.id().to_string()]).status(); let _ = p.wait(); }
        played.map_err(|e| e.to_string())?;
        let raw = read_wav(&std::fs::read(file("raw.wav")).unwrap_or_default());
        let aec = read_wav(&std::fs::read(file("aec.wav")).unwrap_or_default());
        if raw.len() < 48000 * 2 * 3 || aec.len() < 16000 * 3 { return Err("The test recording failed".into()) }
        let clipped = raw.iter().filter(|v| v.abs() >= 32000.0).count() as f64 / raw.len() as f64;
        let (on, off) = bursts(&aec, 16000, 2);
        Ok((clipped, 10.0 * (on.max(1.0) / off.max(1.0)).log10()))
    };
    let r = (|| {
        std::thread::sleep(Duration::from_millis(500));
        let mut vol = was;
        let mut last = pass()?;
        // Lower in steps until less than 0.1 % of samples clip.
        for _ in 0..4 {
            if last.0 < 0.001 || vol <= 15 { break }
            vol = (vol as f64 * if last.0 > 0.05 { 0.6 } else { 0.8 }) as u32;
            set_source_volume(&raw_mic, vol);
            std::thread::sleep(Duration::from_millis(300));
            last = pass()?;
        }
        Ok(Tuning { mic_volume: vol, was, clipped: last.0, leftover_db: last.1 })
    })();
    let _ = pactl(&["unload-module", &module]);
    set_source_volume(&raw_mic, was);
    let _ = std::fs::remove_dir_all(&dir);
    r
}
/// Mean power while the test sound plays and while it pauses, after `skip` seconds of learning.
fn bursts(x: &[f32], rate: usize, skip: usize) -> (f64, f64) {
    let (mut on, mut off, mut n_on, mut n_off) = (0f64, 0f64, 0usize, 0usize);
    for (i, v) in x.iter().enumerate().skip(rate * skip) {
        let t = i % rate;
        if (rate / 10..rate * 55 / 100).contains(&t) { on += (*v as f64).powi(2); n_on += 1 }
        if (rate * 75 / 100..rate * 95 / 100).contains(&t) { off += (*v as f64).powi(2); n_off += 1 }
    }
    (on / n_on.max(1) as f64, off / n_off.max(1) as f64)
}

pub const NOT_READY: &str = "Your phone is not sending call audio to this computer. On the phone, open Settings, Bluetooth, tap the gear next to this computer and turn on Calls.";
