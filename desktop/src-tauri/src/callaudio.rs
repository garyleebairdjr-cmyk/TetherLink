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

struct Chain { modules: Vec<String>, card: String, before: String }
static CHAIN: Mutex<Option<Chain>> = Mutex::new(None);
fn held() -> std::sync::MutexGuard<'static, Option<Chain>> {
    CHAIN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Starts using this computer for the call. Safe to call again while running.
pub fn start(mic: &str, speaker: &str, noise: bool) -> Result<(), String> {
    let mut g = held();
    if g.is_some() { return Ok(()) }
    let (card, call, before) = phone_card().ok_or(NOT_READY)?;
    let (ds, dm) = (pactl(&["get-default-sink"]).unwrap_or_default(), pactl(&["get-default-source"]).unwrap_or_default());
    pactl(&["set-card-profile", &card, &call])?;
    let mut c = Chain { modules: vec![], card: card.clone(), before };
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
        let ns = if noise { "true" } else { "false" };
        // Echo cancellation is always on: without it the caller hears themselves from the speakers.
        load(vec!["module-echo-cancel".into(), "source_name=tl_call_mic".into(), "sink_name=tl_call_spk".into(), opt("source_master", mic), opt("sink_master", speaker),
            "aec_method=webrtc".into(), format!("aec_args=\"webrtc.noise_suppression={ns} webrtc.gain_control=true webrtc.extended_filter=true webrtc.high_pass_filter=true\""),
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

pub const NOT_READY: &str = "Your phone is not sending call audio to this computer. On the phone, open Settings, Bluetooth, tap the gear next to this computer and turn on Calls.";
