//! Phone calls through this computer's microphone and speakers (Linux, PipeWire).
//! The phone sends call audio to this computer as a Bluetooth hands-free unit, like a car kit.
//! While a call uses it, the caller is played on the chosen speaker and the chosen microphone is
//! sent to the phone. Speakers go through a 16 kHz mono echo canceller, then a talk-direction
//! gate that quiets the microphone while the caller is talking. Headphones skip both.
use serde_json::{json, Value};
use std::{collections::VecDeque, process::{Command, Stdio}, sync::Mutex, time::Duration};
#[cfg(target_os = "linux")]
use std::{
    sync::{atomic::{AtomicBool, Ordering}, Arc},
    thread::JoinHandle,
    time::Instant,
};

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
    json!({"mics": pick("sources", false), "speakers": pick("sinks", true), "phone": phone_bluez().is_some(), "active": held().is_some(), "chain": chain_log()})
}

/// A paired phone. Its call profile may not be connected until a call starts.
fn phone_bluez() -> Option<Value> {
    list("cards").into_iter().find(|c| {
        prop(c, "device.api") == "bluez5" && c["profiles"].as_object().is_some_and(|ps| {
            ps.keys().any(|k| k.contains("head-unit") || k.contains("gateway"))
        })
    })
}

/// The hands-free profile, the one that has a speaker and a microphone.
/// `audio-gateway` is the opposite role and has neither, so it is never used for a call.
/// An already active hands-free profile is kept, so a live call is not switched to another codec.
pub fn pick_call_profile(profiles: &serde_json::Map<String, Value>, active: &str) -> Option<String> {
    let usable = |name: &str, p: &Value| {
        name.contains("head-unit") && !name.contains("gateway")
            && p["sinks"].as_i64().unwrap_or(0) >= 1
            && p["sources"].as_i64().unwrap_or(0) >= 1
            && p["available"].as_bool().unwrap_or(true)
    };
    if profiles.get(active).is_some_and(|p| usable(active, p)) {
        return Some(active.to_string());
    }
    profiles.iter().filter(|(n, p)| usable(n, p))
        .max_by_key(|(_, p)| p["priority"].as_i64().unwrap_or(0))
        .map(|(n, _)| n.clone())
}

/// PipeWire only lists `headset-head-unit` after the phone connects hands-free, and it does not
/// switch the card on its own. Ask once. The path comes from the card, and only a BlueZ object path
/// is passed on, so a strange property cannot become a command.
fn bluez_device_path(card: &Value) -> Option<String> {
    let p = prop(card, "api.bluez5.path");
    if p.starts_with("/org/bluez/") && p.len() < 128 && p.chars().all(|c| c.is_ascii_alphanumeric() || "/_".contains(c)) {
        Some(p.to_string())
    } else {
        None
    }
}
fn nudge_handsfree(card: &Value) {
    let Some(path) = bluez_device_path(card) else { return };
    eprintln!("call audio: hands-free profile not up yet, asking the phone once");
    // Backgrounded so the wait keeps polling. `timeout` stops the ask if the phone never answers.
    // `$1` is the device path, so it is not parsed as part of the command.
    let script = "timeout 8 busctl --system call org.bluez \"$1\" org.bluez.Device1 ConnectProfile s 0000111f-0000-1000-8000-00805f9b34fb >/dev/null 2>&1 &";
    let _ = Command::new("bash").args(["-c", script, "bash", &path]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

/// Waits until the phone connects the hands-free profile. Returns card, profile, profile to restore.
/// Eight seconds, not four: the profile is hidden until the phone connects, which is often after
/// this computer has already asked for the call audio.
fn wait_call_profile() -> Result<(String, String, String), String> {
    let mut before: Option<String> = None;
    let mut nudged = false;
    for i in 0..80 {
        if let Some(c) = phone_bluez() {
            let name = c["name"].as_str().unwrap_or("").to_string();
            let active = c["active_profile"].as_str().unwrap_or("off").to_string();
            if before.is_none() && !name.is_empty() { before = Some(active.clone()); }
            if let Some(ps) = c["profiles"].as_object() {
                if let Some(call) = pick_call_profile(ps, &active) {
                    return Ok((name, call, before.unwrap_or(active)));
                }
            }
            if !nudged && i >= 10 {
                nudged = true;
                nudge_handsfree(&c);
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(NOT_READY.to_string())
}

struct Chain {
    modules: Vec<String>,
    card: String,
    before: String,
    mic: Option<(String, u32)>,
    speaker: Option<(String, u32)>,
    #[cfg(target_os = "linux")]
    gate: Option<GateIo>,
}
static CHAIN: Mutex<Option<Chain>> = Mutex::new(None);
static CHAIN_LOG: Mutex<String> = Mutex::new(String::new());
fn held() -> std::sync::MutexGuard<'static, Option<Chain>> {
    CHAIN.lock().unwrap_or_else(|e| e.into_inner())
}
fn chain_log() -> String {
    CHAIN_LOG.lock().unwrap_or_else(|e| e.into_inner()).clone()
}
fn remember(line: String) {
    eprintln!("{line}");
    *CHAIN_LOG.lock().unwrap_or_else(|e| e.into_inner()) = line.clone();
    // The desktop app's own output is not kept. syslog is, so the next session can read this line.
    let _ = Command::new("logger").args(["-t", "tetherlink", "--", &line]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
}
fn show_state(base: &str, state: &str) {
    *CHAIN_LOG.lock().unwrap_or_else(|e| e.into_inner()) = format!("{base} state={state}");
}

/// 16 kHz mono matches Bluetooth wideband and is the rate this canceller actually removes echo at.
const CALL_RATE: &str = "16000";
const LOOP_MS: &str = "20";
/// Above this the built-in speaker overloads the microphone and the canceller cannot keep up.
const SPEAKER_CAP: u32 = 50;
/// Used only when the echo test has not chosen a level and Reduce echo is off.
const UNTUNED_MIC_CAP: u32 = 40;
/// Speaker calls with Reduce echo on. A hot microphone makes the speaker leak louder than a voice,
/// and the gate then treats that leak as the person talking.
const ECHO_MIC_CAP: u32 = 20;

fn canonical_reduce(s: &str) -> &str {
    match s { "off" | "strong" => s, _ => "normal" }
}

/// Starts using this computer for the call. Safe to call again while running.
/// On speakers, `mic_volume` above 0 is used for the call only. Zero caps a hot microphone at 40%.
/// Headphones are left at the levels the user set. `echo_reduce` is off, normal or strong.
pub fn start(mic: &str, speaker: &str, noise: bool, mic_volume: u32, echo_reduce: &str) -> Result<(), String> {
    let mut g = held();
    if g.is_some() { return Ok(()) }
    let (ds, dm) = (pactl(&["get-default-sink"]).unwrap_or_default(), pactl(&["get-default-source"]).unwrap_or_default());
    let (card, call, before) = wait_call_profile()?;
    if call != before { pactl(&["set-card-profile", &card, &call])?; }
    let mic_name = if mic.is_empty() { dm.clone() } else { mic.to_string() };
    let spk_name = if speaker.is_empty() { ds.clone() } else { speaker.to_string() };
    let headset = is_headphones(&spk_name);
    let mut c = Chain {
        modules: vec![], card: card.clone(), before: before.clone(), mic: None, speaker: None,
        #[cfg(target_os = "linux")]
        gate: None,
    };
    // Headphones do not reach the microphone, so levels stay as the user set them.
    let reduce_now = canonical_reduce(echo_reduce);
    let mut mic_pct = source_volume(&mic_name).unwrap_or(0);
    if !headset {
        if let Some(now) = source_volume(&mic_name) {
            let cap = if reduce_now == "off" { UNTUNED_MIC_CAP } else { ECHO_MIC_CAP };
            let want = if mic_volume > 0 { mic_volume.min(cap) } else { now.min(cap) };
            mic_pct = want;
            if want != now { set_source_volume(&mic_name, want); c.mic = Some((mic_name.clone(), now)); }
        }
        if let Some(now) = sink_volume(&spk_name) {
            if now > SPEAKER_CAP { set_sink_volume(&spk_name, SPEAKER_CAP); c.speaker = Some((spk_name.clone(), now)); }
        }
    }
    let r = (|| {
        // The phone's two sides appear once the hands-free profile is on.
        let (mut from, mut to) = (None, None);
        for _ in 0..30 {
            let mine = |v: &Value| v["properties"]["device.name"] == card.as_str() || v["properties"]["api.bluez5.address"].is_string() && card.contains(&prop(v, "api.bluez5.address").replace(':', "_"));
            from = list("sources").into_iter().find(|v| mine(v) && v["monitor_of_sink"].as_str().is_none_or(|m| m == "n/a")).and_then(|v| v["name"].as_str().map(String::from));
            to = list("sinks").into_iter().find(|v| mine(v)).and_then(|v| v["name"].as_str().map(String::from));
            if from.is_some() && to.is_some() { break }
            std::thread::sleep(Duration::from_millis(100));
        }
        let (from, to) = (from.ok_or(NOT_READY)?, to.ok_or(NOT_READY)?);
        let mut gate_label = if headset { "skip".to_string() } else { canonical_reduce(echo_reduce).to_string() };
        let opt = |k: &str, v: &str| if v.is_empty() { String::new() } else { format!("{k}={v}") };
        let mut load = |args: Vec<String>| -> Result<(), String> {
            let args: Vec<&str> = std::iter::once("load-module").chain(args.iter().map(String::as_str).filter(|a| !a.is_empty())).collect();
            c.modules.push(pactl(&args)?);
            Ok(())
        };
        let shape = ["rate=16000".into(), "channels=1".into(), "channel_map=mono".into()];
        let loopback = |load: &mut dyn FnMut(Vec<String>) -> Result<(), String>, source: &str, sink: &str| {
            let mut args = vec!["module-loopback".into(), format!("source={source}"), format!("sink={sink}"), format!("latency_msec={LOOP_MS}"),
                "source_dont_move=true".into(), "sink_dont_move=true".into()];
            args.extend(shape.iter().cloned());
            load(args)
        };
        if headset {
            // Headphones do not feed the microphone, and the canceller only adds delay there.
            loopback(&mut load, &from, &spk_name)?;
            loopback(&mut load, &mic_name, &to)?;
        } else {
            // pactl loads PipeWire's pulse shim, which forwards rate, channels and webrtc.* .
            // Its buffer-size keys are ignored. They are not needed: the speaker-to-mic delay
            // measured on this machine is about 36 ms, inside the 128 ms filter.
            let mut args = vec!["module-echo-cancel".into(), "source_name=tl_call_mic".into(), "sink_name=tl_call_spk".into(), opt("source_master", &mic_name), opt("sink_master", &spk_name),
                "aec_method=webrtc".into(), format!("aec_args=\"{}\"", aec_args(noise)),
                "source_properties=device.description=\"Tether Link call microphone\"".into(), "sink_properties=device.description=\"Tether Link call speaker\"".into()];
            args.extend(shape.iter().cloned());
            load(args)?;
            loopback(&mut load, &from, "tl_call_spk")?;
            // off keeps a plain loopback. normal and strong replace it with the gate, which reads
            // the canceller's microphone and the caller's voice and writes the phone.
            if gate_label == "off" {
                loopback(&mut load, "tl_call_mic", &to)?;
            } else {
                let mut ran = false;
                #[cfg(target_os = "linux")]
                if let Some(io) = spawn_gate(&from, &to, &gate_label) {
                    c.gate = Some(io);
                    ran = true;
                }
                if !ran {
                    loopback(&mut load, "tl_call_mic", &to)?;
                    gate_label = "failed".into();
                }
            }
        }
        let mic_fmt = node_spec("sources", if headset { mic_name.as_str() } else { "tl_call_mic" });
        let spk_fmt = node_spec("sinks", if headset { spk_name.as_str() } else { "tl_call_spk" });
        // PipeWire 1.0 never sends AT+NREC=0, so the phone's own echo control stays on.
        let base = format!(
            "call audio: profile={call} was={before} modules={} rate={CALL_RATE} channels=1 mic={mic_fmt} mic_pct={mic_pct} speaker={spk_fmt} loopback_latency_msec={LOOP_MS} headset={headset} phone_nrec=on gate={gate_label}",
            c.modules.join(",")
        );
        let running = gate_is_running(&c);
        if running {
            remember(format!("{base} state=gated"));
            #[cfg(target_os = "linux")]
            if let Some(io) = &c.gate {
                *io.shared.base.lock().unwrap_or_else(|e| e.into_inner()) = base;
                io.shared.go.store(true, Ordering::Release);
            }
        } else {
            remember(base);
        }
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
fn gate_is_running(c: &Chain) -> bool {
    #[cfg(target_os = "linux")]
    { c.gate.is_some() }
    #[cfg(not(target_os = "linux"))]
    { let _ = c; false }
}
fn undo(mut c: Chain) {
    // Stop the gate before unloading the devices it is reading, or its read can sit there.
    #[cfg(target_os = "linux")]
    release_gate(&mut c);
    if let Some((name, v)) = &c.mic { set_source_volume(name, *v); }
    if let Some((name, v)) = &c.speaker { set_sink_volume(name, *v); }
    for m in c.modules.iter().rev() { let _ = pactl(&["unload-module", m]); }
    let _ = pactl(&["set-card-profile", &c.card, &c.before]);
}
fn node_spec(kind: &str, name: &str) -> String {
    list(kind).into_iter().find(|v| v["name"] == name).and_then(|v| v["sample_specification"].as_str().map(str::to_string)).unwrap_or_else(|| CALL_RATE.into())
}
/// True when this sink is a headphone or headset jack, so the speaker cannot reach the microphone.
/// A hands-free or speakerphone device is left on the canceller: that is where echo happens.
fn is_headphones(name: &str) -> bool {
    let Some(s) = list("sinks").into_iter().find(|v| v["name"] == name) else { return false };
    let form = prop(&s, "device.form_factor");
    if matches!(form, "headphone" | "headset") { return true }
    let active = s["active_port"].as_str().unwrap_or("");
    let blob = s["ports"].as_array().and_then(|ps| ps.iter().find(|p| p["name"].as_str() == Some(active))).map(|p| {
        format!("{} {} {}", p["name"].as_str().unwrap_or(""), p["description"].as_str().unwrap_or(""), p["type"].as_str().unwrap_or(""))
    }).unwrap_or_else(|| active.to_string());
    let b = blob.to_lowercase();
    b.contains("headphone") || b.contains("headset")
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

/// Echo canceller settings for webrtc-audio-processing 0.3, which PipeWire 1.0 on this machine uses.
/// `delay_agnostic` and `extended_filter` are real there, and they are already the library defaults.
/// A newer webrtc 1.x build ignores unknown keys instead of refusing to load. Voice detection is
/// off because it can stop adapting between words. Automatic gain is off because it lifts leftover
/// echo and throws off the delay estimate.
pub fn aec_args(noise: bool) -> String {
    format!("webrtc.noise_suppression={noise} webrtc.gain_control=false webrtc.extended_filter=true webrtc.delay_agnostic=true webrtc.high_pass_filter=true webrtc.voice_detection=false")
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
fn volume_percent(kind: &str, name: &str) -> Option<u32> {
    list(kind).into_iter().find(|v| v["name"] == name)?["volume"].as_object()?.values().next()?["value_percent"].as_str()?.trim_end_matches('%').parse().ok()
}
fn source_volume(name: &str) -> Option<u32> { volume_percent("sources", name) }
fn sink_volume(name: &str) -> Option<u32> { volume_percent("sinks", name) }
fn set_source_volume(name: &str, pct: u32) {
    let _ = pactl(&["set-source-volume", name, &format!("{pct}%")]);
}
fn set_sink_volume(name: &str, pct: u32) {
    let _ = pactl(&["set-sink-volume", name, &format!("{pct}%")]);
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
    // Same 16 kHz mono shape as a real call, so the test measures the canceller that calls use.
    let load: Vec<&str> = ["load-module", "module-echo-cancel", "source_name=tl_test_mic", "sink_name=tl_test_spk", &sm, &km, "aec_method=webrtc", &aargs, "rate=16000", "channels=1", "channel_map=mono"].into_iter().filter(|a| !a.is_empty()).collect();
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

/// One frame is 10 ms at 16 kHz. The gate adds one capture frame and one playback frame.
const FRAME: usize = 160;
/// 12 dB above the noise floor, so a steady hiss is not treated as speech.
const HOT_RATIO: f32 = 15.848934;
/// Anything quieter than this is noise, even if the floor estimate is still low.
const ABS_POWER: f32 = 1.0e-6;
/// While the caller is talking, the near end has to be at least this loud (as power) to count as speech.
const NEAR_WINS: f32 = 1.0;
/// A copy of the caller in the microphone. High enough that two different voices do not match.
const ECHO_CORR: f32 = 0.65;
/// How far back to look for that copy. 200 ms covers the speaker and a webcam microphone.
const ECHO_HISTORY: usize = 3200;
const FLOOR_MIN: f32 = 1.0e-5;
const FLOOR_CAP: f32 = 1.0e-3;
/// Normal turns the microphone down 24 dB. Strong mutes it.
const DUCK_NORMAL: f32 = 0.063_095_73;

/// Talk-direction gate. Starts closed. `frame` is one 10 ms block: it opens across that block
/// and stays open through a hangover so the ends of words are not cut.
struct Gate {
    duck: f32,
    hang_max: u32,
    floor_n: f32,
    floor_f: f32,
    gain: f32,
    hang: u32,
    open: bool,
    /// Recent caller audio, oldest first, so a delayed copy can be recognised.
    far_hist: VecDeque<f32>,
    echo_frames: u8,
}
impl Gate {
    fn new(mode: &str) -> Self {
        let (duck, hang_max) = if mode == "strong" { (0.0, 30) } else { (DUCK_NORMAL, 24) };
        Self {
            duck, hang_max, floor_n: FLOOR_MIN, floor_f: FLOOR_MIN, gain: duck, hang: 0, open: false,
            far_hist: VecDeque::with_capacity(ECHO_HISTORY), echo_frames: 0,
        }
    }
    fn is_open(&self) -> bool { self.open }
    /// Microphone at the closed level, without treating silence as a decision.
    fn closed_output(&self, near: &[f32]) -> Vec<f32> {
        near.iter().map(|s| s * self.duck).collect()
    }
    fn remember_far(&mut self, far: &[f32]) {
        self.far_hist.extend(far.iter().copied());
        while self.far_hist.len() > ECHO_HISTORY { self.far_hist.pop_front(); }
    }
    /// True when this microphone block is a delayed copy of the caller.
    fn looks_like_echo(&mut self, near: &[f32]) -> bool {
        if near.is_empty() || self.far_hist.len() < near.len() { return false; }
        let hist = self.far_hist.make_contiguous();
        let mut lag = 0;
        while lag + near.len() <= hist.len() {
            let start = hist.len() - near.len() - lag;
            if ncc(near, &hist[start..start + near.len()]) >= ECHO_CORR { return true; }
            lag += 16;
        }
        false
    }
    fn frame(&mut self, near: &[f32], far: &[f32]) -> Vec<f32> {
        let np = mean_power(near);
        let fp = mean_power(far);
        let near_hot = np > ABS_POWER && np > self.floor_n * HOT_RATIO;
        let far_hot = fp > ABS_POWER && fp > self.floor_f * HOT_RATIO;
        track(&mut self.floor_n, np);
        track(&mut self.floor_f, fp);
        self.remember_far(far);
        // Two matching frames, so one unlucky resemblance does not cut a word.
        if far_hot && self.looks_like_echo(near) { self.echo_frames = self.echo_frames.saturating_add(1); } else { self.echo_frames = 0; }
        let echo = self.echo_frames >= 2;
        let want = near_hot && !echo && (!far_hot || np >= fp * NEAR_WINS);
        if echo {
            // A copy of the caller closes the microphone now. Hangover would keep sending it.
            self.hang = 0;
            self.open = false;
        } else if want {
            self.hang = self.hang_max;
            self.open = true;
        } else if self.hang > 0 {
            self.hang -= 1;
            self.open = true;
        } else {
            self.open = false;
        }
        // Echo is silenced in every mode. Other closed frames use the mode's duck.
        let target = if self.open { 1.0 } else if echo { 0.0 } else { self.duck };
        let n = near.len();
        if n == 0 {
            self.gain = target;
            return vec![];
        }
        let step = (target - self.gain) / n as f32;
        let mut g = self.gain;
        let out = near.iter().map(|s| { g += step; s * g }).collect();
        self.gain = target;
        out
    }
}
fn ncc(a: &[f32], b: &[f32]) -> f32 {
    let mut dot = 0f32;
    let mut ea = 0f32;
    let mut eb = 0f32;
    for i in 0..a.len().min(b.len()) {
        dot += a[i] * b[i];
        ea += a[i] * a[i];
        eb += b[i] * b[i];
    }
    if ea < 1e-8 || eb < 1e-8 { 0.0 } else { (dot / (ea.sqrt() * eb.sqrt())).abs() }
}
fn mean_power(x: &[f32]) -> f32 {
    if x.is_empty() { 0.0 } else { x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32 }
}
fn track(floor: &mut f32, power: f32) {
    if power < *floor {
        *floor = ((*floor + power.max(FLOOR_MIN)) * 0.5).clamp(FLOOR_MIN, FLOOR_CAP);
    } else {
        *floor = (*floor * 1.02).min(power).clamp(FLOOR_MIN, FLOOR_CAP);
    }
}

#[cfg(target_os = "linux")]
mod pulse {
    use super::FRAME;
    use std::ffi::{c_char, c_int, CString};

    pub const BYTES: usize = FRAME * 4;
    const FORMAT_F32LE: i32 = 5;
    pub const PLAY: c_int = 1;
    pub const RECORD: c_int = 2;

    #[repr(C)]
    struct SampleSpec { format: i32, rate: u32, channels: u8 }
    #[repr(C)]
    pub struct BufferAttr { pub maxlength: u32, pub tlength: u32, pub prebuf: u32, pub minreq: u32, pub fragsize: u32 }
    enum PaSimple {}

    const _: () = assert!(std::mem::size_of::<SampleSpec>() == 12);
    const _: () = assert!(std::mem::size_of::<BufferAttr>() == 20);

    unsafe extern "C" {
        fn pa_simple_new(server: *const c_char, name: *const c_char, dir: c_int, dev: *const c_char, stream_name: *const c_char, ss: *const SampleSpec, map: *const u8, attr: *const BufferAttr, error: *mut c_int) -> *mut PaSimple;
        fn pa_simple_free(s: *mut PaSimple);
        fn pa_simple_write(s: *mut PaSimple, data: *const u8, bytes: usize, error: *mut c_int) -> c_int;
        fn pa_simple_read(s: *mut PaSimple, data: *mut u8, bytes: usize, error: *mut c_int) -> c_int;
        fn pa_simple_get_latency(s: *mut PaSimple, error: *mut c_int) -> u64;
    }

    pub struct Stream(*mut PaSimple);
    unsafe impl Send for Stream {}
    impl Drop for Stream {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: this thread owns the stream, and free is called once.
                unsafe { pa_simple_free(self.0) };
                self.0 = std::ptr::null_mut();
            }
        }
    }

    pub fn record_attr() -> BufferAttr {
        BufferAttr { maxlength: (BYTES * 4) as u32, tlength: u32::MAX, prebuf: u32::MAX, minreq: u32::MAX, fragsize: BYTES as u32 }
    }
    pub fn play_attr() -> BufferAttr {
        // 10 ms target. prebuf 0 starts at once. maxlength stops the buffer growing past 20 ms.
        BufferAttr { maxlength: (BYTES * 2) as u32, tlength: BYTES as u32, prebuf: 0, minreq: BYTES as u32, fragsize: u32::MAX }
    }
    pub fn open(dir: c_int, device: &str, label: &str, attr: BufferAttr) -> Option<Stream> {
        let (Ok(name), Ok(dev), Ok(stream)) = (CString::new("Tether Link"), CString::new(device), CString::new(label)) else { return None };
        let spec = SampleSpec { format: FORMAT_F32LE, rate: 16000, channels: 1 };
        // SAFETY: the name pointers and the spec live until this call returns. Null means the server refused.
        let p = unsafe { pa_simple_new(std::ptr::null(), name.as_ptr(), dir, dev.as_ptr(), stream.as_ptr(), &spec, std::ptr::null(), &attr, std::ptr::null_mut()) };
        if p.is_null() { None } else { Some(Stream(p)) }
    }
    pub fn read_frame(s: &Stream, buf: &mut [f32]) -> bool {
        // SAFETY: buf is exclusive to this thread and the stream is open.
        unsafe { pa_simple_read(s.0, buf.as_mut_ptr().cast(), buf.len() * 4, std::ptr::null_mut()) == 0 }
    }
    pub fn write_frame(s: &Stream, buf: &[f32]) -> bool {
        unsafe { pa_simple_write(s.0, buf.as_ptr().cast(), buf.len() * 4, std::ptr::null_mut()) == 0 }
    }
    pub fn latency_us(s: &Stream) -> Option<u64> {
        let mut err = 0;
        // SAFETY: the stream is open and err is a local.
        let us = unsafe { pa_simple_get_latency(s.0, &mut err) };
        if err != 0 || us == u64::MAX { None } else { Some(us) }
    }
}

#[cfg(target_os = "linux")]
#[derive(Clone)]
struct Shared {
    stop: Arc<AtomicBool>,
    go: Arc<AtomicBool>,
    ready: Arc<AtomicBool>,
    slot: Arc<Mutex<Vec<f32>>>,
    base: Arc<Mutex<String>>,
}
#[cfg(target_os = "linux")]
struct GateIo {
    shared: Shared,
    threads: Vec<JoinHandle<()>>,
}
#[cfg(target_os = "linux")]
impl Drop for GateIo {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        for t in self.threads.drain(..) { let _ = t.join(); }
    }
}
#[cfg(target_os = "linux")]
fn release_gate(c: &mut Chain) {
    let Some(g) = c.gate.take() else { return };
    g.shared.stop.store(true, Ordering::Relaxed);
    let start = Instant::now();
    while g.threads.iter().any(|t| !t.is_finished()) && start.elapsed() < Duration::from_millis(250) {
        std::thread::sleep(Duration::from_millis(10));
    }
    // A stuck read returns once its device is gone. Join after that, before the rest of undo.
    if g.threads.iter().any(|t| !t.is_finished()) {
        for m in c.modules.iter().rev() { let _ = pactl(&["unload-module", m]); }
        c.modules.clear();
    }
    drop(g);
}
#[cfg(target_os = "linux")]
fn spawn_gate(far: &str, sink: &str, mode: &str) -> Option<GateIo> {
    let (near, far_s, play) = open_gate_streams(far, sink)?;
    let shared = Shared {
        stop: Arc::new(AtomicBool::new(false)),
        go: Arc::new(AtomicBool::new(false)),
        ready: Arc::new(AtomicBool::new(false)),
        slot: Arc::new(Mutex::new(vec![0f32; FRAME])),
        base: Arc::new(Mutex::new(String::new())),
    };
    let far_shared = shared.clone();
    let far_thread = match std::thread::Builder::new().name("tl-call-far".into()).spawn(move || far_loop(far_s, far_shared)) {
        Ok(t) => t,
        Err(_) => return None,
    };
    let near_shared = shared.clone();
    let mode = mode.to_string();
    let near_thread = match std::thread::Builder::new().name("tl-call-gate".into()).spawn(move || near_loop(near, play, near_shared, mode)) {
        Ok(t) => t,
        Err(_) => {
            shared.stop.store(true, Ordering::Relaxed);
            let _ = far_thread.join();
            return None;
        }
    };
    Some(GateIo { shared, threads: vec![far_thread, near_thread] })
}
#[cfg(target_os = "linux")]
fn open_gate_streams(far: &str, sink: &str) -> Option<(pulse::Stream, pulse::Stream, pulse::Stream)> {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let near = pulse::open(pulse::RECORD, "tl_call_mic", "Call microphone", pulse::record_attr());
        let far_s = pulse::open(pulse::RECORD, far, "Call far end", pulse::record_attr());
        let play = pulse::open(pulse::PLAY, sink, "Call to phone", pulse::play_attr());
        if let (Some(near), Some(far_s), Some(play)) = (near, far_s, play) { return Some((near, far_s, play)); }
        if Instant::now() >= deadline { return None; }
        std::thread::sleep(Duration::from_millis(50));
    }
}
#[cfg(target_os = "linux")]
fn far_loop(stream: pulse::Stream, shared: Shared) {
    while !shared.go.load(Ordering::Acquire) {
        if shared.stop.load(Ordering::Relaxed) { return; }
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut buf = vec![0f32; FRAME];
    while !shared.stop.load(Ordering::Relaxed) {
        if !pulse::read_frame(&stream, &mut buf) { break; }
        shared.slot.lock().unwrap_or_else(|e| e.into_inner()).copy_from_slice(&buf);
        shared.ready.store(true, Ordering::Release);
    }
}
#[cfg(target_os = "linux")]
fn near_loop(near: pulse::Stream, play: pulse::Stream, shared: Shared, mode: String) {
    while !shared.go.load(Ordering::Acquire) {
        if shared.stop.load(Ordering::Relaxed) { return; }
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut base = shared.base.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut gate = Gate::new(&mode);
    let mut buf = vec![0f32; FRAME];
    let mut shown = "gated";
    let mut delay_noted = false;
    let mut frames = 0u32;
    while !shared.stop.load(Ordering::Relaxed) {
        if !pulse::read_frame(&near, &mut buf) { break; }
        // Until the caller's audio arrives, stay closed. Deciding on silence would open the mic.
        let out = if shared.ready.load(Ordering::Acquire) {
            let far = shared.slot.lock().unwrap_or_else(|e| e.into_inner()).clone();
            gate.frame(&buf, &far)
        } else {
            gate.closed_output(&buf)
        };
        let state = if gate.is_open() { "open" } else { "gated" };
        if state != shown {
            shown = state;
            show_state(&base, state);
        }
        if !pulse::write_frame(&play, &out) { break; }
        frames = frames.saturating_add(1);
        // A few frames in, so the playback buffer has filled and the number is the real delay.
        if !delay_noted && frames >= 8 {
            delay_noted = true;
            let us = pulse::latency_us(&near).unwrap_or(0).saturating_add(pulse::latency_us(&play).unwrap_or(0));
            if us > 0 {
                base = format!("{base} gate_delay_ms={}", us / 1000);
                show_state(&base, shown);
            }
        }
    }
    if !shared.stop.load(Ordering::Relaxed) {
        show_state(&base, "failed");
        eprintln!("call audio: the echo gate stopped");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prof(sinks: i64, sources: i64, priority: i64) -> Value {
        json!({"sinks": sinks, "sources": sources, "priority": priority, "available": true})
    }

    #[test]
    fn gateway_alone_is_not_a_call_profile() {
        let p = serde_json::Map::from_iter([("audio-gateway".into(), prof(0, 0, 256))]);
        assert_eq!(pick_call_profile(&p, "audio-gateway"), None);
    }

    #[test]
    fn prefers_wideband_hands_free_over_the_gateway() {
        let p = serde_json::Map::from_iter([
            ("audio-gateway".into(), prof(0, 0, 256)),
            ("headset-head-unit-cvsd".into(), prof(1, 1, 2)),
            ("headset-head-unit-msbc".into(), prof(1, 1, 3)),
            ("headset-audio-gateway".into(), prof(1, 1, 128)),
        ]);
        assert_eq!(pick_call_profile(&p, "audio-gateway").as_deref(), Some("headset-head-unit-msbc"));
    }

    #[test]
    fn keeps_the_live_hands_free_codec() {
        let p = serde_json::Map::from_iter([
            ("headset-head-unit-cvsd".into(), prof(1, 1, 2)),
            ("headset-head-unit-msbc".into(), prof(1, 1, 3)),
        ]);
        assert_eq!(pick_call_profile(&p, "headset-head-unit-cvsd").as_deref(), Some("headset-head-unit-cvsd"));
    }

    #[test]
    fn headset_audio_gateway_is_not_a_call_profile() {
        let p = serde_json::Map::from_iter([("headset-audio-gateway".into(), prof(1, 1, 128))]);
        assert_eq!(pick_call_profile(&p, "off"), None);
    }

    #[test]
    fn aec_args_match_this_webrtc_build() {
        let a = aec_args(true);
        for key in ["webrtc.noise_suppression=true", "webrtc.gain_control=false", "webrtc.extended_filter=true", "webrtc.delay_agnostic=true", "webrtc.voice_detection=false"] {
            assert!(a.contains(key), "{key} missing from {a}");
        }
    }

    fn level(amp: f32) -> Vec<f32> { vec![amp; 64] }
    fn tone(amp: f32, w: f32, start: usize, n: usize) -> Vec<f32> {
        (0..n).map(|i| amp * (w * (start + i) as f32).sin()).collect()
    }

    #[test]
    fn gate_far_end_only_is_muted() {
        // A different sound from the caller, quieter. Normal ducks about 24 dB. Strong mutes.
        let near = tone(0.15, 0.9, 0, 160);
        let far = tone(0.5, 0.13, 0, 160);
        let mut g = Gate::new("normal");
        let out = g.frame(&near, &far);
        assert!(!g.is_open());
        let ratio = out.iter().map(|s| s.abs()).fold(0f32, f32::max) / 0.15;
        assert!(ratio < 0.1 && ratio > 0.03, "attenuation ratio {ratio}");
        let mut strong = Gate::new("strong");
        let out = strong.frame(&near, &far);
        assert!(!strong.is_open());
        assert!(out.iter().all(|v| v.abs() < 1e-5));
    }

    #[test]
    fn gate_loud_echo_is_silenced() {
        // The microphone hears the caller late, and louder than the caller. That is the hot-mic case.
        let delay = 800usize;
        for mode in ["normal", "strong"] {
            let mut g = Gate::new(mode);
            let mut echoed = false;
            for n in 0..20 {
                let start = n * 160;
                let far = tone(0.3, 0.05, start, 160);
                let near = if start < delay { vec![0f32; 160] } else { tone(0.7, 0.05, start - delay, 160) };
                let out = g.frame(&near, &far);
                if start >= delay + 320 {
                    echoed = true;
                    assert!(!g.is_open(), "{mode} opened on echo at {start}");
                    assert!(out.iter().all(|s| s.abs() < 1e-4), "{mode} leaked echo");
                }
            }
            assert!(echoed);
        }
    }

    #[test]
    fn gate_near_end_only_opens() {
        let near = level(0.4);
        let far = level(0.0);
        let mut g = Gate::new("normal");
        assert!(!g.is_open());
        let first = g.frame(&near, &far);
        assert!(g.is_open(), "the microphone opens in the first frame");
        assert!(first[0] < first[first.len() - 1], "attack ramps up across the frame");
        let out = g.frame(&near, &far);
        assert!(g.is_open());
        assert!(out.iter().all(|s| (*s - 0.4).abs() < 1e-3));
    }

    #[test]
    fn gate_both_talking_near_end_wins() {
        // Two different voices at the same level. The near end is not a copy of the caller.
        let mut g = Gate::new("normal");
        let _ = g.frame(&tone(0.55, 0.62, 0, 160), &tone(0.4, 0.17, 0, 160));
        let near = tone(0.55, 0.62, 160, 160);
        let out = g.frame(&near, &tone(0.4, 0.17, 160, 160));
        assert!(g.is_open());
        assert!(out.iter().zip(&near).all(|(o, s)| (o - s).abs() < 1e-2));
    }

    #[test]
    fn gate_hangover_keeps_the_end_of_a_word() {
        let speech = level(0.4);
        let quiet = level(0.0);
        let caller = level(0.5);
        let mut g = Gate::new("normal");
        g.frame(&speech, &quiet);
        g.frame(&speech, &quiet);
        for i in 0..24 {
            g.frame(&quiet, &caller);
            assert!(g.is_open(), "closed too early at quiet frame {i}");
        }
        g.frame(&quiet, &caller);
        assert!(!g.is_open());
    }

    #[test]
    fn gate_background_noise_stays_closed() {
        let noise = level(0.002);
        let mut g = Gate::new("normal");
        for _ in 0..30 { g.frame(&noise, &level(0.0)); }
        assert!(!g.is_open());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn pulse_gate_latency_is_under_30ms() {
        let name = format!("tl_gate_test_{}", std::process::id());
        let Ok(id) = pactl(&["load-module", "module-null-sink", &format!("sink_name={name}"), "rate=16000", "channels=1", "channel_map=mono"]) else { return };
        struct Unload(String);
        impl Drop for Unload { fn drop(&mut self) { let _ = pactl(&["unload-module", &self.0]); } }
        let _module = Unload(id);
        let play = pulse::open(pulse::PLAY, &name, "Gate latency", pulse::play_attr()).expect("playback stream");
        let rec = pulse::open(pulse::RECORD, &format!("{name}.monitor"), "Gate latency rec", pulse::record_attr()).expect("record stream");
        let silence = vec![0f32; FRAME];
        assert!(pulse::write_frame(&play, &silence));
        let mut buf = vec![0f32; FRAME];
        assert!(pulse::read_frame(&rec, &mut buf));
        let play_us = pulse::latency_us(&play).unwrap_or(0);
        let rec_us = pulse::latency_us(&rec).expect("record latency");
        assert!(play_us < 30_000, "playback latency {play_us} us");
        assert!(rec_us < 30_000, "record latency {rec_us} us");
    }
}
