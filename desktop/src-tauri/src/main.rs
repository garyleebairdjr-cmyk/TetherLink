#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#[cfg(target_os = "linux")]
mod bluetooth;
#[cfg(target_os = "linux")]
mod callaudio;
mod backup;
mod config;
mod firewall;
mod kinds;
mod lan;
mod net;
mod notify;
mod patterns;
mod voice;
mod video;
mod photos;

use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::{path::PathBuf, sync::{atomic::{AtomicBool, AtomicU16, Ordering}, Arc}};
use tauri::{
    image::Image,
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
    AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder, WindowEvent,
};
use tetherlink_core::{hub::{now_ms, Hub}, pairing};

type H<'a> = State<'a, Arc<Hub>>;
type Res<T> = Result<T, String>;
/// The port in use, or 0 when not listening on Wi-Fi.
pub static PORT: AtomicU16 = AtomicU16::new(0);
static UPDATED: AtomicBool = AtomicBool::new(false);
/// When a call was answered or placed from this computer; the audio setting applies to that call.
static OURS: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
/// The user moved this call's audio by hand, so the setting no longer applies.
static MANUAL: AtomicBool = AtomicBool::new(false);
/// Where the call answered or placed from this computer should be heard: computer, phone, speaker, or empty to leave it.
static ROUTE: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
/// The steps of recent calls, newest last, so a failure can be traced: Settings, Calls shows them.
static STEPS: std::sync::Mutex<std::collections::VecDeque<String>> = std::sync::Mutex::new(std::collections::VecDeque::new());
/// This computer's speaker and microphone are carrying the call.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
static ON_PC: AtomicBool = AtomicBool::new(false);
static LAST_CALL_STATE: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// Notes one step of a call, with the time. Kept in memory and in the system log; never the number.
pub fn step(line: &str) {
    let at = chrono::Local::now().format("%H:%M:%S");
    let line = format!("{at} {line}");
    eprintln!("call: {line}");
    #[cfg(target_os = "linux")]
    let _ = std::process::Command::new("logger").args(["-t", "tetherlink", "--", &format!("call: {line}")])
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
    let mut s = lock(&STEPS);
    s.push_back(line);
    while s.len() > 40 { s.pop_front(); }
}
/// Answers the ringing call and remembers where its audio should go once it is picked up.
pub fn answer(hub: &Hub, how: &str) -> bool {
    *lock(&ROUTE) = how.to_string();
    OURS.store(now_ms(), Ordering::SeqCst);
    MANUAL.store(false, Ordering::SeqCst);
    step(&format!("answer sent, audio to {}", if how.is_empty() { "wherever the phone puts it" } else { how }));
    hub.request(json!({"t":"call.action","action":"answer"}))
}
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn call_opts(c: &config::Config) -> voice::CallOpts {
    voice::CallOpts {
        mic: c.call_mic.clone(), speaker: c.call_speaker.clone(), noise: c.noise().to_string(), agc: c.auto_gain,
        mic_volume: c.call_mic_volume, echo_reduce: c.echo_reduce.clone(), ducking: c.mic_ducking, delay_ms: c.call_delay_ms,
    }
}

pub struct Settings {
    dir: PathBuf,
    pub cfg: tokio::sync::watch::Sender<config::Config>,
    pub net_error: std::sync::Mutex<String>,
}
type S<'a> = State<'a, Settings>;

/// What has been learned about notifications, and what auto-dismiss already asked for.
pub struct Learn {
    book: std::sync::Mutex<patterns::Book>,
    sweeper: std::sync::Mutex<kinds::Sweeper>,
}
type L<'a> = State<'a, Learn>;
fn lock<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
fn local_hour(ms: i64) -> usize {
    use chrono::Timelike;
    chrono::DateTime::from_timestamp_millis(ms).map_or(0, |d| d.with_timezone(&chrono::Local).hour() as usize)
}

/// Asks the phone to clear what auto-dismiss rules say is due.
fn tidy(app: &AppHandle, hub: &Hub) {
    let rules = app.state::<Settings>().cfg.borrow().auto_dismiss.clone();
    let notifs = hub.status()["notifs"].as_array().cloned().unwrap_or_default();
    let learn = app.state::<Learn>();
    let keys = lock(&learn.sweeper).sweep(&notifs, &rules, now_ms());
    for k in keys {
        if hub.request(json!({"t":"notif.dismiss","key":k})) {
            lock(&learn.book).acted(&k, "auto");
        }
    }
}

fn e(x: impl std::fmt::Display) -> String {
    x.to_string()
}
fn need(ok: bool) -> Res<()> {
    ok.then_some(()).ok_or_else(|| "Phone is not connected".into())
}

#[tauri::command]
fn status(h: H) -> Value {
    let mut v = h.status();
    v["updated"] = json!(UPDATED.load(Ordering::SeqCst));
    if let Some(list) = v["notifs"].as_array_mut() {
        for n in list {
            n["kind"] = json!(kinds::kind(n));
        }
    }
    v
}
#[tauri::command]
fn settings_get(app: AppHandle, s: S) -> Value {
    json!({"config": *s.cfg.borrow(), "autostart": config::autostart::enabled(), "autostartSupported": config::autostart::supported(),
           "version": app.package_info().version.to_string(), "os": std::env::consts::OS, "bluetoothSupported": cfg!(target_os = "linux"),
           "kinds": kinds::KINDS.iter().map(|k| json!({"key": k.0, "label": k.1, "note": k.2})).collect::<Vec<_>>()})
}
#[tauri::command]
fn settings_set(app: AppHandle, s: S, h: H, config: config::Config) -> Res<()> {
    apply_config(&app, &s, &h, config)
}
fn apply_config(app: &AppHandle, s: &Settings, h: &Hub, config: config::Config) -> Res<()> {
    config.check()?;
    let old = s.cfg.borrow().clone();
    if config.wifi && (config.port != old.port || !old.wifi) {
        // Refuse a port that is taken before giving up the one that works.
        std::net::TcpListener::bind(("0.0.0.0", config.port)).map_err(|_| format!("Port {} is used by another program", config.port))?;
    }
    config.save(&s.dir).map_err(e)?;
    if config.wifi && config.port != old.port {
        h.request(json!({"t":"addrs","addrs":lan::addresses(config.port)}));
    }
    backup::snapshot(&s.dir, &config, &app.package_info().version.to_string(), now_ms());
    video_config(app, &config);
    s.cfg.send_replace(config);
    // A new rule applies to what is already on the phone.
    tidy(app, h);
    Ok(())
}

// ---- notification patterns and settings backups ----

/// A suggestion to show after the user dismissed one by hand, if its pattern is now clear and no rule covers it.
fn suggestion(cfg: &config::Config, book: &patterns::Book, group: &str) -> Value {
    match book.row_for(group, &cfg.auto_dismiss) {
        Some(r) if r["rule"].is_null() && !r["suggest"].is_null() => r,
        _ => Value::Null,
    }
}
#[tauri::command]
fn notif_open(h: H, l: L, key: String) -> Res<()> {
    need(h.request(json!({"t":"notif.open","key":key})))?;
    lock(&l.book).acted(&key, "open");
    Ok(())
}
/// The user followed a notification's link on this computer, such as to its chat.
#[tauri::command]
fn notif_used(l: L, key: String) {
    lock(&l.book).acted(&key, "open");
}
#[tauri::command]
fn notif_patterns(s: S, l: L) -> Value {
    let cfg = s.cfg.borrow().clone();
    json!({"learning": cfg.learn_patterns, "rows": lock(&l.book).rows(&cfg.auto_dismiss)})
}
#[tauri::command]
fn notif_patterns_clear(s: S, l: L) {
    let mut b = lock(&l.book);
    b.clear();
    b.save(&s.dir);
}
fn stamp() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}
/// Writes a backup to Downloads and returns where. format: json, encrypted, csv or patterns.
#[tauri::command(async)]
fn settings_export(app: AppHandle, s: S, l: L, format: String, password: String, patterns: bool) -> Res<String> {
    let cfg = s.cfg.borrow().clone();
    let version = app.package_info().version.to_string();
    let (name, body) = match format.as_str() {
        "csv" => (format!("tether-link-settings-{}.csv", stamp()), backup::to_csv(&cfg)),
        "patterns" => (format!("tether-link-patterns-{}.csv", stamp()), backup::patterns_csv(&lock(&l.book).rows(&cfg.auto_dismiss))),
        "json" | "encrypted" => {
            let doc = { let b = lock(&l.book); backup::document(&cfg, patterns.then_some(&*b), &version, now_ms()) };
            if format == "json" {
                (format!("tether-link-settings-{}.json", stamp()), serde_json::to_string_pretty(&doc).map_err(e)?)
            } else {
                (format!("tether-link-settings-{}-encrypted.json", stamp()), serde_json::to_string_pretty(&backup::seal(&doc, &password, backup::ITERATIONS)?).map_err(e)?)
            }
        }
        _ => return Err("Unknown export format".into()),
    };
    let dst = free_path(app.path().download_dir().map_err(e)?, &name);
    tetherlink_core::identity::write_private(&dst, body.as_bytes()).map_err(e)?;
    Ok(dst.display().to_string())
}
/// Reads a backup, CSV or config.json of any version and applies what it can. Err("password") asks for one.
#[tauri::command(async)]
fn settings_import(app: AppHandle, content: String, password: String) -> Res<Value> {
    if content.len() > 8 * 1024 * 1024 {
        return Err("This file is too large to be a settings backup".into());
    }
    let (s, h, l) = (app.state::<Settings>(), app.state::<Arc<Hub>>(), app.state::<Learn>());
    let current = s.cfg.borrow().clone();
    let f = backup::read(&content, &password, &current)?;
    // Keep the current backup first, so an import can be undone from the automatic copies.
    backup::snapshot(&s.dir, &current, &app.package_info().version.to_string(), now_ms());
    let port = f.config.port;
    let mut config = f.config;
    // A port taken on this computer is not worth failing the whole import for.
    let port_kept = apply_config(&app, &s, &h, config.clone()).is_err() && {
        config.port = current.port;
        apply_config(&app, &s, &h, config.clone())?;
        true
    };
    let has_patterns = f.patterns.is_some();
    if let Some(p) = f.patterns {
        let mut b = lock(&l.book);
        b.groups = p.groups;
        b.save(&s.dir);
    }
    Ok(json!({"skipped": f.skipped, "rulesSkipped": f.rules_skipped, "newer": f.newer, "patterns": has_patterns,
              "rules": config.auto_dismiss.len(), "portKept": port_kept.then_some(port)}))
}
#[tauri::command]
fn backups_list(s: S) -> Value {
    json!(backup::list(&s.dir).into_iter().map(|(name, at)| json!({"name": name, "at": at})).collect::<Vec<_>>())
}
#[tauri::command(async)]
fn backup_restore(app: AppHandle, name: String) -> Res<Value> {
    let text = backup::load(&app.state::<Settings>().dir, &name)?;
    settings_import(app, text, String::new())
}
#[tauri::command]
fn autostart_set(on: bool) -> Res<()> {
    config::autostart::set(on)
}
/// Connection details. Runs system tools, so it stays off the main thread.
#[tauri::command(async)]
fn net_info(s: S) -> Value {
    let c = s.cfg.borrow().clone();
    let port = PORT.load(Ordering::SeqCst);
    json!({"listening": port != 0, "port": c.port, "error": *s.net_error.lock().unwrap_or_else(|x| x.into_inner()),
           "addrs": if port == 0 { vec![] } else { lan::addresses(port) }, "wifiName": firewall::wifi_name(),
           "firewall": c.wifi.then(|| firewall::report(c.port))})
}
#[tauri::command(async)]
fn firewall_fix(s: S) -> Res<()> {
    let port = s.cfg.borrow().port;
    firewall::fix(port)
}
/// Quits for good, from the tray, the window or the keyboard, putting the computer's audio back first.
#[tauri::command]
fn quit(app: AppHandle) {
    eprintln!("quitting");
    #[cfg(target_os = "linux")]
    callaudio::stop();
    app.exit(0)
}
#[tauri::command]
fn restart(app: AppHandle) {
    app.restart()
}
/// Notices when the installer has replaced this program, since a running copy stays old.
async fn watch_update(app: AppHandle) {
    let Ok(exe) = std::env::current_exe() else { return };
    let stamp = || std::fs::metadata(&exe).and_then(|m| m.modified()).ok();
    let first = stamp();
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(15)).await;
        let now = stamp();
        if now.is_some() && now != first {
            UPDATED.store(true, Ordering::SeqCst);
            let _ = app.emit("hub", json!({"t":"status"}));
            return;
        }
    }
}
#[tauri::command]
fn threads(h: H) -> Res<Value> {
    let s = h.store();
    let mut ts = s.threads().map_err(e)?;
    // The phone has no snippet for many RCS chats; use the newest message we have.
    for t in &mut ts {
        if let Some(m) = s.messages(t.id, 1).map_err(e)?.pop() {
            let text = if m.body.is_empty() && !m.parts.is_empty() { "Attachment" } else { &m.body };
            if !text.is_empty() {
                t.snippet = format!("{}{}", if m.out { "You: " } else { "" }, text.chars().take(120).collect::<String>());
            }
        }
    }
    Ok(json!(ts))
}
#[tauri::command]
fn messages(h: H, thread: i64, limit: i64) -> Res<Value> {
    let s = h.store();
    let m = s.messages(thread, limit.clamp(1, 5000)).map_err(e)?;
    let p = s.outbox_problems(thread, now_ms() - 24 * 3600 * 1000).map_err(e)?;
    Ok(json!({"messages": m, "problems": p}))
}
/// Deletes messages from this computer only; `undo` brings them back.
#[tauri::command]
fn delete_messages(app: AppHandle, h: H, items: Vec<(String, i64)>, undo: bool) -> Res<()> {
    h.store().hide_messages(&items, undo).map_err(e)?;
    let _ = app.emit("hub", json!({"t":"messages","threads":[]}));
    let _ = app.emit("hub", json!({"t":"threads"}));
    Ok(())
}
/// Deletes chats from this computer only. Returns what undo needs.
#[tauri::command]
fn delete_chats(app: AppHandle, h: H, ids: Vec<i64>) -> Res<Value> {
    let was = h.store().hide_threads(&ids, now_ms()).map_err(e)?;
    let _ = app.emit("hub", json!({"t":"threads"}));
    Ok(json!(was))
}
/// Marks chats read on this computer, and presses Mark as read on their phone notifications.
#[tauri::command]
fn mark_read(app: AppHandle, h: H, ids: Vec<i64>, read: bool) -> Res<()> {
    h.store().mark_read(&ids, read).map_err(e)?;
    if read {
        for n in h.status()["notifs"].as_array().cloned().unwrap_or_default() {
            if n["thread"].as_i64().is_some_and(|t| ids.contains(&t)) {
                h.request(json!({"t":"notif.markRead","key":n["key"]}));
            }
        }
    }
    let _ = app.emit("hub", json!({"t":"threads"}));
    Ok(())
}
/// Saves an export in Downloads and returns where.
#[tauri::command(async)]
fn save_export(app: AppHandle, name: String, content: String) -> Res<String> {
    let ext = if name.ends_with(".csv") { "text/csv" } else { "text/vcard" };
    let dir = app.path().download_dir().map_err(e)?;
    let dst = free_path(dir, &safe_name(&name, ext));
    tetherlink_core::identity::write_private(&dst, content.as_bytes()).map_err(e)?;
    Ok(dst.display().to_string())
}
#[tauri::command]
fn show_file(path: String) -> Res<()> {
    let p = PathBuf::from(&path);
    let dir = p.parent().ok_or("No folder")?;
    open::that_detached(dir).map_err(e)
}
#[tauri::command]
fn undelete_chats(app: AppHandle, h: H, was: Vec<(i64, Option<i64>)>) -> Res<()> {
    h.store().unhide_threads(&was).map_err(e)?;
    let _ = app.emit("hub", json!({"t":"threads"}));
    Ok(())
}
#[tauri::command]
fn open_on_phone(h: H, thread: i64) -> Res<()> {
    need(h.request(json!({"t":"chat.open","thread":thread})))
}
/// Puts a notification on the phone that opens this computer's Bluetooth settings there.
#[tauri::command]
fn bt_settings_on_phone(h: H) -> Res<()> {
    need(h.request(json!({"t":"bt.settings"})))
}
#[tauri::command]
fn older(h: H, thread: i64, before: i64, limit: i64) {
    h.request(json!({"t":"thread.get","thread":thread,"before":before,"limit":limit}));
}
#[tauri::command]
fn send(h: H, thread: i64, addresses: Vec<String>, text: String, mode: String) -> Res<String> {
    h.send_text(thread, &addresses, &text, &mode).map_err(e)
}
#[tauri::command]
fn dismiss(h: H, cid: String) -> Res<()> {
    h.store().outbox_dismiss(&cid).map_err(e)
}
#[tauri::command]
fn notif_reply(h: H, l: L, key: String, text: String) -> Res<()> {
    let cid = pairing::b64(&pairing::random32()[..16]);
    need(h.request(json!({"t":"notif.reply","cid":cid,"key":key,"text":text})))?;
    lock(&l.book).acted(&key, "reply");
    Ok(())
}
/// Returns a suggested auto-dismiss rule when dismissing these by hand has become a habit.
#[tauri::command]
fn notif_dismiss(h: H, s: S, l: L, key: String) -> Res<Value> {
    need(h.request(json!({"t":"notif.dismiss","key":key})))?;
    let cfg = s.cfg.borrow().clone();
    let mut b = lock(&l.book);
    Ok(match b.acted(&key, "dismiss") { Some(g) if cfg.learn_patterns => suggestion(&cfg, &b, &g), _ => Value::Null })
}
#[tauri::command]
fn notif_dismiss_all(h: H) -> Res<()> {
    need(h.request(json!({"t":"notif.dismissAll"})))
}
/// Answers on this computer, the phone, or the phone's speaker.
#[tauri::command]
async fn answer_call(h: H<'_>, how: String) -> Res<()> {
    if !["computer", "phone", "speaker"].contains(&how.as_str()) {
        return Err("Unknown answer choice".into());
    }
    if how == "computer" {
        // Fails here, before answering, if this computer has no Bluetooth to take the call.
        my_bt().await?;
    }
    need(answer(&h, &how))
}
#[tauri::command(async)]
fn call_meter() -> Value {
    #[cfg(target_os = "linux")]
    return callaudio::meter();
    #[cfg(not(target_os = "linux"))]
    json!({"active": false})
}
#[tauri::command]
fn call_steps() -> Value {
    json!(lock(&STEPS).iter().collect::<Vec<_>>())
}
/// Records every microphone at once and ranks them. The recordings stay in memory for playback.
#[tauri::command(async)]
fn test_mics() -> Res<Value> {
    #[cfg(target_os = "linux")]
    return callaudio::test_mics(6);
    #[cfg(not(target_os = "linux"))]
    Err("Not available on this system yet".into())
}
#[tauri::command(async)]
fn play_mic_test(s: S, name: String) -> Res<()> {
    #[cfg(target_os = "linux")]
    return callaudio::play_mic_take(&name, &s.cfg.borrow().call_speaker.clone());
    #[cfg(not(target_os = "linux"))]
    { let _ = (s, name); Err("Not available on this system yet".into()) }
}
/// Measures the speaker-to-microphone delay and saves the look-ahead that suits it.
#[tauri::command(async)]
fn measure_call_delay(s: S) -> Res<Value> {
    #[cfg(target_os = "linux")]
    {
        let c = s.cfg.borrow().clone();
        let measured = callaudio::measure_delay(&c.call_mic, &c.call_speaker)?;
        let best = callaudio::best_delay(measured);
        let mut next = c.clone();
        next.call_delay_ms = best;
        next.save(&s.dir).map_err(e)?;
        s.cfg.send_replace(next);
        Ok(json!({"measured": measured, "best": best}))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = s;
        Err("Not available on this system yet".into())
    }
}
#[tauri::command]
async fn call_action(h: H<'_>, s: S<'_>, action: String) -> Res<()> {
    if action == "answer" {
        // An answer without a choice uses the default, or leaves the audio where the phone puts it.
        let how = s.cfg.borrow().answer_with.clone();
        return need(answer(&h, if how == "ask" { "" } else { &how }));
    }
    if action.starts_with("audio.") || action.starts_with("speaker.") {
        MANUAL.store(true, Ordering::SeqCst);
    }
    // The phone needs to know which Bluetooth device is this computer.
    let action = if action == "audio.computer" { format!("audio.bt:{}", my_bt().await?) } else { action };
    need(h.request(json!({"t":"call.action","action":action})))
}
async fn my_bt() -> Res<String> {
    #[cfg(target_os = "linux")]
    let addr = bluetooth::state().await["addr"].as_str().unwrap_or("").to_uppercase();
    #[cfg(not(target_os = "linux"))]
    let addr = String::new();
    if addr.is_empty() { Err("Bluetooth is not available on this computer".into()) } else { Ok(addr) }
}
#[tauri::command(async)]
fn audio_devices() -> Value {
    #[cfg(target_os = "linux")]
    return callaudio::devices();
    #[cfg(not(target_os = "linux"))]
    json!({"mics": [], "speakers": [], "phone": false, "active": false, "unsupported": true})
}
/// The echo test. Saves the microphone level it finds for calls.
#[tauri::command(async)]
fn echo_tune(s: S) -> Res<Value> {
    #[cfg(target_os = "linux")]
    {
        let c = s.cfg.borrow().clone();
        let t = callaudio::tune(&c.call_mic, &c.call_speaker, c.noise() != "off", c.auto_gain)?;
        let mut next = c.clone();
        next.call_mic_volume = if t.mic_volume < t.was { t.mic_volume } else { 0 };
        next.save(&s.dir).map_err(e)?;
        s.cfg.send_replace(next);
        Ok(json!({"micVolume": t.mic_volume, "was": t.was, "clipped": t.clipped, "leftover": t.leftover_db}))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = s;
        Err("Not available on this system yet".into())
    }
}
#[tauri::command(async)]
fn audio_test(s: S) -> Res<()> {
    #[cfg(target_os = "linux")]
    return callaudio::test_speaker(&s.cfg.borrow().call_speaker);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = s;
        Err("Not available on this system yet".into())
    }
}
/// Follows the call: applies the audio setting once, and runs this computer's audio while the
/// phone sends the call here.
fn follow_call(app: &AppHandle, hub: &Arc<Hub>, v: &Value) {
    let state = v["state"].as_str().unwrap_or("");
    {
        let mut last = lock(&LAST_CALL_STATE);
        if *last != state {
            step(&match state {
                "ringing" => format!("phone ringing{}", if v["controls"] == false { " (in-call controls not set up on the phone)" } else { "" }),
                "active" => "phone picked up".to_string(),
                _ => "call ended".to_string(),
            });
            *last = state.to_string();
        }
    }
    if state != "active" {
        if state == "idle" {
            OURS.store(0, Ordering::SeqCst);
            MANUAL.store(false, Ordering::SeqCst);
            lock(&ROUTE).clear();
        }
        #[cfg(target_os = "linux")]
        tauri::async_runtime::spawn_blocking(callaudio::stop);
        return;
    }
    #[cfg_attr(not(target_os = "linux"), allow(unused_variables))]
    let cfg = app.state::<Settings>().cfg.borrow().clone();
    let (app, hub, v) = (app.clone(), hub.clone(), v.clone());
    tauri::async_runtime::spawn(async move {
        let me = my_bt().await.unwrap_or_default();
        let fresh = now_ms() - OURS.load(Ordering::SeqCst) < 120_000;
        let route = lock(&ROUTE).clone();
        if fresh && !route.is_empty() && !MANUAL.load(Ordering::SeqCst) {
            if !v["ctl"].is_object() && route != "speaker" {
                OURS.store(0, Ordering::SeqCst);
                step("cannot move the audio: the phone's in-call controls are not set up");
                // Phone needs no warning: without controls the audio stays on the phone unless Bluetooth calls took it.
                if route == "computer" { let _ = app.emit("hub", json!({"t":"call.result","action":"audio","ok":false,"error":"The call was answered, but its audio stays where the phone put it: in-call controls are not set up on the phone."})); }
            } else {
                OURS.store(0, Ordering::SeqCst);
                let a = match route.as_str() {
                    "speaker" => "speaker.on".to_string(),
                    "computer" if !me.is_empty() => format!("audio.bt:{me}"),
                    "phone" => "audio.phone".to_string(),
                    _ => String::new(),
                };
                if a.is_empty() {
                    step("cannot use this computer: its Bluetooth address is unknown");
                } else {
                    step(&format!("asking the phone to move the audio to {route}"));
                    hub.request(json!({"t":"call.action","action":a}));
                }
            }
        }
        #[cfg(target_os = "linux")]
        {
            let here = !me.is_empty() && v["ctl"]["route"] == "bluetooth" && v["ctl"]["btAddr"].as_str().unwrap_or("").eq_ignore_ascii_case(&me);
            let opts = call_opts(&cfg);
            let r = tauri::async_runtime::spawn_blocking(move || if here { callaudio::start(&opts) } else { callaudio::stop(); Ok(()) }).await;
            // Logged when this computer joins or fails, not on every call update that finds it already on.
            let was = ON_PC.swap(here && matches!(r, Ok(Ok(()))), Ordering::SeqCst);
            if here && !(was && matches!(r, Ok(Ok(())))) {
                step(&match &r { Ok(Ok(())) => "this computer's speaker and microphone are on the call".to_string(), Ok(Err(e)) => format!("this computer's audio failed: {e}"), Err(_) => "this computer's audio failed".to_string() });
            }
            if let Ok(Err(e)) = r {
                let _ = app.emit("hub", json!({"t":"call.result","action":"audio","ok":false,"error":format!("Could not use this computer's audio. {e}")}));
            }
            let _ = app.emit("hub", json!({"t":"audio"}));
        }
        #[cfg(not(target_os = "linux"))]
        let _ = (app, hub);
    });
}
/// Asks the phone for recent calls, and contacts if wanted; they are shown but never stored.
#[tauri::command]
fn calls_get(h: H, contacts: bool) -> Res<()> {
    need(h.request(json!({"t":"calls.get","contacts":contacts})))
}
#[tauri::command]
fn dial(h: H, s: S, number: String) -> Res<()> {
    *lock(&ROUTE) = s.cfg.borrow().call_audio.clone();
    OURS.store(now_ms(), Ordering::SeqCst);
    MANUAL.store(false, Ordering::SeqCst);
    let cid = pairing::b64(&pairing::random32()[..16]);
    need(h.request(json!({"t":"call.dial","cid":cid,"number":number})))
}
#[tauri::command]
fn contacts_get(h: H) -> Res<()> {
    need(h.request(json!({"t":"contacts.get"})))
}
/// Sends one contact change (save, delete or picture) and returns the id its result will carry.
#[tauri::command]
fn contact_change(h: H, kind: String, change: serde_json::Map<String, Value>) -> Res<String> {
    let t = match kind.as_str() {
        "save" => "contact.save",
        "delete" => "contact.delete",
        "photo" => "contact.photo.set",
        _ => return Err("unknown change".into()),
    };
    let cid = pairing::b64(&pairing::random32()[..16]);
    let mut m = change;
    m.insert("t".into(), json!(t));
    m.insert("cid".into(), json!(cid));
    need(h.request(Value::Object(m)))?;
    Ok(cid)
}
#[tauri::command]
fn contact_photos(h: H, ids: Vec<i64>) -> Res<()> {
    need(h.request(json!({"t":"contact.photo.get","ids":ids})))
}
#[tauri::command(async)]
fn local_photos(s: S) -> Value {
    json!(photos::all(&s.dir))
}
#[tauri::command(async)]
fn local_photo_set(s: S, key: String, data: String) -> Res<()> {
    photos::set(&s.dir, &key, &data)
}
/// A picture as a data URL, or null after asking the phone for it.
#[tauri::command]
fn part(h: H, id: i64, mime: String) -> Res<Option<String>> {
    if !["image/jpeg", "image/png", "image/gif", "image/webp"].contains(&mime.as_str()) {
        return Err("not a picture".into());
    }
    match std::fs::read(h.part_path(id)) {
        Ok(b) => Ok(Some(format!("data:{mime};base64,{}", STANDARD.encode(b)))),
        Err(_) => {
            h.request(json!({"t":"part.get","part":id}));
            Ok(None)
        }
    }
}
#[tauri::command]
fn save_part(app: AppHandle, h: H, id: i64, name: String, mime: String) -> Res<String> {
    let src = h.part_path(id);
    if !src.exists() {
        need(h.request(json!({"t":"part.get","part":id})))?;
        return Ok("wait".into());
    }
    let dir = app.path().download_dir().map_err(e)?;
    let dst = free_path(dir, &safe_name(&name, &mime));
    std::fs::copy(src, &dst).map_err(e)?;
    Ok(dst.display().to_string())
}
/// The sender chose this name, so keep only harmless characters and no leading dot.
fn safe_name(name: &str, mime: &str) -> String {
    let s: String = name.chars().filter(|c| c.is_alphanumeric() || " ._-".contains(*c)).take(80).collect();
    let s = s.trim().trim_start_matches('.').trim().to_string();
    let s = if s.is_empty() { "attachment".into() } else { s };
    if s.contains('.') {
        return s;
    }
    let ext = match mime { "image/jpeg" => "jpg", "image/png" => "png", "image/gif" => "gif", "video/mp4" => "mp4", "application/pdf" => "pdf", _ => "bin" };
    format!("{s}.{ext}")
}
fn free_path(dir: PathBuf, name: &str) -> PathBuf {
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, "bin"));
    (0..)
        .map(|i| dir.join(if i == 0 { name.to_string() } else { format!("{stem} ({i}).{ext}") }))
        .find(|p| !p.exists())
        .unwrap()
}
/// This computer's Bluetooth address if Bluetooth is turned on in the settings and works.
async fn bt_address(on: bool) -> Res<String> {
    if !on {
        return Err("Bluetooth is turned off in Settings".into());
    }
    #[cfg(target_os = "linux")]
    return bluetooth::address().await;
    #[cfg(not(target_os = "linux"))]
    Err("Bluetooth is not available on this system yet".into())
}
/// Starts pairing mode. If the phone is connected, it is asked to start pairing by itself.
#[tauri::command]
async fn bt_start(app: AppHandle, h: H<'_>, s: S<'_>) -> Res<bool> {
    let on = s.cfg.borrow().bluetooth;
    let addr = bt_address(on).await?;
    #[cfg(target_os = "linux")]
    bluetooth::start(app, true);
    #[cfg(not(target_os = "linux"))]
    let _ = app;
    tokio::time::sleep(std::time::Duration::from_millis(1300)).await; // let pairing mode come up first
    Ok(h.request(json!({"t":"bt.pair","addr":addr})))
}
#[tauri::command]
fn bt_stop(app: AppHandle) {
    #[cfg(target_os = "linux")]
    app.state::<bluetooth::Pairing>().stop();
    #[cfg(not(target_os = "linux"))]
    let _ = app;
}
#[tauri::command]
fn bt_pick(app: AppHandle, addr: String) -> Res<()> {
    #[cfg(target_os = "linux")]
    return app.state::<bluetooth::Pairing>().pick(&addr);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (app, addr);
        Err("Bluetooth is not available on this system yet".into())
    }
}
#[tauri::command]
async fn bt_forget(addr: String) -> Res<()> {
    #[cfg(target_os = "linux")]
    return bluetooth::forget(&addr).await;
    #[cfg(not(target_os = "linux"))]
    {
        let _ = addr;
        Err("Bluetooth is not available on this system yet".into())
    }
}
/// Whether this computer's Bluetooth is on, for the setup guide. Changes nothing.
#[tauri::command]
async fn bt_state() -> Value {
    #[cfg(target_os = "linux")]
    return bluetooth::state().await;
    #[cfg(not(target_os = "linux"))]
    json!({"adapter": false, "on": false, "name": ""})
}
#[tauri::command]
fn bt_answer(app: AppHandle, yes: bool) {
    #[cfg(target_os = "linux")]
    app.state::<bluetooth::Pairing>().answer(yes);
    #[cfg(not(target_os = "linux"))]
    let _ = (app, yes);
}
#[tauri::command]
#[cfg_attr(not(target_os = "linux"), allow(unused_variables))]
async fn pair_open(app: AppHandle, h: H<'_>, s: S<'_>, via: String) -> Res<Value> {
    // For Bluetooth the code carries no network address, so the phone cannot use Wi-Fi by accident.
    let port = if via == "bluetooth" { 0 } else { PORT.load(Ordering::SeqCst) };
    let on = s.cfg.borrow().bluetooth;
    let bt = bt_address(on).await;
    if let (0, Err(x)) = (port, &bt) {
        return Err(format!("Not ready to pair. {x}"));
    }
    let addrs = if port == 0 { vec![] } else { lan::addresses(port) };
    let mut text = h.open_pairing(&addrs);
    if let Ok(a) = &bt {
        text += &format!("&b={}", a.replace(':', "%3A"));
        #[cfg(target_os = "linux")]
        bluetooth::start(app, false);
    }
    let svg = qrcode::QrCode::new(text.as_bytes()).map_err(e)?.render::<qrcode::render::svg::Color>().min_dimensions(280, 280).build();
    Ok(json!({"qr": format!("data:image/svg+xml;base64,{}", STANDARD.encode(svg)), "addrs": addrs, "bluetooth": bt.is_ok()}))
}
#[tauri::command]
fn pair_close(app: AppHandle, h: H) {
    bt_stop(app);
    h.close_pairing()
}
#[tauri::command]
fn pair_answer(h: H, yes: bool) {
    h.answer_code(yes)
}
#[tauri::command]
fn forget(h: H) -> Res<()> {
    h.request(json!({"t":"unpair"}));
    h.forget().map_err(e)
}
#[tauri::command]
fn open_url(url: String) -> Res<()> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err("only web links can be opened".into());
    }
    open::that_detached(url).map_err(e)
}

pub fn show(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn badge(app: &AppHandle, hub: &Hub) {
    let unread = hub.store().unread().unwrap_or(0);
    let online = !hub.status()["via"].is_null();
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.set_badge_count((unread > 0).then_some(unread));
    }
    if let Some(t) = app.tray_by_id("tray") {
        let img = match (unread > 0, online) {
            (true, _) => tauri::include_image!("icons/tray-unread.png"),
            (false, true) => tauri::include_image!("icons/tray.png"),
            (false, false) => tauri::include_image!("icons/tray-offline.png"),
        };
        let _ = t.set_icon(Some(img as Image));
        let state = if online { "connected" } else { "phone not connected" };
        let _ = t.set_tooltip(Some(if unread > 0 { format!("Tether Link: {unread} unread, {state}") } else { format!("Tether Link: {state}") }));
    }
}

/// Demo mode: `--demo` or TETHERLINK_DEMO=1. The window shows a fictional phone from demo/fixture.json.
/// Nothing real starts: no data folder, no network listener, no Bluetooth, no tray, no cache, and
/// the browser storage lives in a temporary folder. It can run next to the real app.
fn demo_requested() -> bool {
    std::env::args().any(|a| a == "--demo") || std::env::var("TETHERLINK_DEMO").is_ok_and(|v| v == "1")
}
fn run_demo() {
    let scratch = std::env::temp_dir().join(format!("tetherlink-demo-{}", std::process::id()));
    let webview_dir = scratch.clone();
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![quit])
        .setup(move |app| {
            WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
                .title("Tether Link (demo)")
                .inner_size(1000.0, 680.0)
                .min_inner_size(640.0, 420.0)
                .data_directory(webview_dir.clone())
                .initialization_script("window.__TETHERLINK_DEMO__ = true;")
                .build()?;
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("could not start Tether Link")
        .run(move |_, e| {
            // The demo's browser storage goes away with it.
            if let tauri::RunEvent::Exit = e { let _ = std::fs::remove_dir_all(&scratch); }
        });
}

/// The name of an extra copy, from TETHERLINK_INSTANCE: letters and digits only.
fn instance() -> Option<String> {
    let n = std::env::var("TETHERLINK_INSTANCE").ok()?;
    (!n.is_empty() && n.len() <= 20 && n.chars().all(|c| c.is_ascii_alphanumeric())).then_some(n)
}

/// Contacts, pairing and calls between Tether Link installs (docs/VIDEO_DESIGN.md).
fn start_video(app: &AppHandle, hub: &Arc<Hub>) {
    let peers = tetherlink_core::vlink::Peers::new(hub.clone());
    let cfg = app.state::<Settings>().cfg.borrow().clone();
    #[cfg(target_os = "linux")]
    let engine = {
        let h = app.clone();
        video::engine::Engine::new(peers.clone(), Arc::new(move |v| { let _ = h.emit("hub", v); }))
    };
    app.manage(video::cmds::Video {
        peers: peers.clone(),
        #[cfg(target_os = "linux")]
        engine,
        mdns: Default::default(),
        port: Default::default(),
        listen_error: Default::default(),
        signal_url: Default::default(),
    });
    video_config(app, &cfg);
    // A second copy on this computer takes the port after the usual one unless told otherwise.
    let port = std::env::var("TETHERLINK_PEER_PORT").ok().and_then(|p| p.parse().ok())
        .unwrap_or(if instance().is_some() { cfg.peer_port + 1 } else { cfg.peer_port });
    video::cmds::start(app, peers.clone(), port);
    let handle = app.clone();
    let mut events = peers.events();
    // The engine may wait for the network (STUN and TURN take up to 2.5 s), so it follows the
    // signaling on its own thread, in order, and never holds up the async runtime.
    #[cfg(target_os = "linux")]
    let to_engine = {
        let (tx, rx) = std::sync::mpsc::channel::<serde_json::Value>();
        let h = app.clone();
        let _ = std::thread::Builder::new().name("tl-video-sig".into()).spawn(move || {
            while let Ok(v) = rx.recv() { h.state::<video::cmds::Video>().engine.on_event(&v); }
        });
        tx
    };
    tauri::async_runtime::spawn(async move {
        use tokio::sync::broadcast::error::RecvError;
        loop {
            match events.recv().await {
                Ok(v) => {
                    #[cfg(target_os = "linux")]
                    let _ = to_engine.send(v.clone());
                    if v["t"] == "vcall.incoming" {
                        show(&handle);
                    }
                    notify::video(&handle, &v);
                    let _ = handle.emit("hub", v);
                }
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => break,
            }
        }
    });
}
/// Settings that the running video-call side follows at once.
pub(crate) fn video_config(app: &AppHandle, c: &config::Config) {
    let Some(v) = app.try_state::<video::cmds::Video>() else { return };
    v.peers.log_unknown.store(c.log_unknown_callers, Ordering::SeqCst);
    v.peers.lan_only.store(c.lan_only, Ordering::SeqCst);
    // Tests only: calls set up through the signaling server even when a direct way exists.
    if video::cmds::selftest().is_some() && std::env::var("TETHERLINK_SIGNAL_ONLY").is_ok_and(|v| v == "1") {
        v.peers.signal_only.store(true, Ordering::SeqCst);
    }
    // The signaling server: reconnect only when it changed.
    let url = if c.lan_only { None } else { tetherlink_core::signal::SignalUrl::parse(&c.signal_server).ok() };
    {
        let mut cur = v.signal_url.lock().unwrap_or_else(|e| e.into_inner());
        if *cur != url {
            *cur = url.clone();
            let p = v.peers.clone();
            tauri::async_runtime::spawn(async move { p.set_signal(url) });
        }
    }
    // The group-call server, for hosts: its address and the secret its owner gave.
    {
        let secret = video::cmds::sfu_secret(&app.state::<Settings>().dir);
        let ok = !c.lan_only && !c.sfu_server.is_empty() && !secret.is_empty();
        v.peers.set_sfu(ok.then(|| (c.sfu_server.clone(), secret)));
    }
    #[cfg(target_os = "linux")]
    {
        let dir = app.state::<Settings>().dir.clone();
        let (user, pass) = video::cmds::turn_login(&dir);
        let mut n = v.engine.net.lock().unwrap_or_else(|e| e.into_inner());
        n.ports = (c.ice_port_min, c.ice_port_max);
        n.stun = if c.lan_only { vec![] } else { c.stun_servers.clone() };
        n.turn = (!c.lan_only && !c.turn_server.is_empty()).then(|| video::rtc::TurnCfg { server: c.turn_server.clone(), user, pass });
        n.relay_only = c.relay_only && n.turn.is_some();
        drop(n);
        *v.engine.sound.lock().unwrap_or_else(|e| e.into_inner()) =
            if video::cmds::fake_media() { video::engine::Sound::Synthetic } else { video::engine::Sound::Real(call_opts(c)) };
    }
}
/// WebKitGTK keeps the camera off unless asked, and asks the app before each use. The window only
/// ever shows Tether Link's own pages, so the camera is allowed; the microphone is not, because
/// call sound goes through this program's own echo canceller instead.
#[cfg(target_os = "linux")]
fn is_for_display(m: &webkit2gtk::UserMediaPermissionRequest) -> bool {
    use webkit2gtk::glib::translate::ToGlibPtr;
    // SAFETY: a valid request object for the duration of the call; the function only reads it.
    unsafe { webkit2gtk::ffi::webkit_user_media_permission_is_for_display_device(m.to_glib_none().0) != 0 }
}

/// The tray's menu; while this computer shares its screen it starts with Stop sharing.
pub fn tray_menu(app: &AppHandle, sharing: bool) -> tauri::Result<Menu<tauri::Wry>> {
    let open_i = MenuItem::with_id(app, "open", "Open Tether Link", true, None::<&str>)?;
    let quit_i = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    if sharing {
        let stop = MenuItem::with_id(app, "stopshare", "Stop sharing your screen", true, None::<&str>)?;
        Menu::with_items(app, &[&stop, &open_i, &quit_i])
    } else {
        Menu::with_items(app, &[&open_i, &quit_i])
    }
}

#[cfg(target_os = "linux")]
fn camera_in_webview(win: &tauri::WebviewWindow) -> tauri::Result<()> {
    let fake = video::cmds::fake_media();
    win.with_webview(move |wv| {
        use webkit2gtk::{glib::prelude::{Cast, ObjectExt}, PermissionRequestExt, SettingsExt, UserMediaPermissionRequest, UserMediaPermissionRequestExt, WebViewExt};
        let v = wv.inner();
        if let Some(s) = WebViewExt::settings(&v) {
            s.set_enable_media_stream(true);
            s.set_enable_mock_capture_devices(fake);
        }
        v.connect_permission_request(move |_, req| {
            match req.downcast_ref::<UserMediaPermissionRequest>() {
                // A screen share: only right after Share screen was pressed, and the system's own
                // picker still asks which screen or window, or lets the person cancel.
                Some(m) if is_for_display(m) => {
                    if video::cmds::SHARE_ASKED.swap(false, std::sync::atomic::Ordering::SeqCst) && !m.is_for_audio_device() { req.allow() } else { req.deny() }
                }
                Some(m) if m.is_for_video_device() && !m.is_for_audio_device() => req.allow(),
                _ if req.is::<webkit2gtk::DeviceInfoPermissionRequest>() => req.allow(),
                _ => req.deny(),
            }
            true
        });
    })
}

fn main() {
    if demo_requested() {
        return run_demo();
    }
    let mut builder = tauri::Builder::default();
    // A second launch shows the window, or quits the running copy when asked to, as the launcher's Quit does.
    // A named extra copy (TETHERLINK_INSTANCE, for trying video calls on one computer) runs beside it.
    if instance().is_none() {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _| if args.iter().any(|a| a == "--quit") { quit(app.clone()) } else { show(app) }));
    }
    builder
        .invoke_handler(tauri::generate_handler![
            status, threads, messages, older, send, dismiss, notif_reply, notif_dismiss, notif_dismiss_all, notif_open, notif_used, notif_patterns, notif_patterns_clear,
            settings_export, settings_import, backups_list, backup_restore, open_on_phone,
            bt_settings_on_phone, quit, answer_call, call_meter, call_steps, measure_call_delay, test_mics, play_mic_test, delete_messages, delete_chats, undelete_chats, mark_read, save_export, show_file, call_action, calls_get, dial, contacts_get, contact_change, contact_photos,
            local_photos, local_photo_set, part, save_part,
            pair_open, pair_close, pair_answer, forget, open_url, settings_get, settings_set, autostart_set, net_info,
            firewall_fix, restart, bt_start, bt_stop, bt_pick, bt_forget, bt_state, bt_answer, audio_devices, audio_test, echo_tune,
            video::cmds::vc_info, video::cmds::vc_contacts, video::cmds::vc_calls, video::cmds::vc_rename, video::cmds::vc_verify, video::cmds::vc_remove,
            video::cmds::vc_pair_open, video::cmds::vc_pair_close, video::cmds::vc_pair_answer, video::cmds::vc_pair_link, video::cmds::vc_pair_code,
            video::cmds::vc_nearby, video::cmds::vc_call, video::cmds::vc_accept, video::cmds::vc_decline, video::cmds::vc_hangup, video::cmds::vc_sdp,
            video::cmds::vc_extra, video::cmds::vc_media_up, video::cmds::vc_mute, video::cmds::vc_level, video::cmds::vc_frame, video::cmds::vc_keyframe, video::cmds::vc_volume, video::cmds::vc_levels, video::cmds::vc_conf_state, video::cmds::vc_conf_start, video::cmds::vc_conf_invite, video::cmds::vc_conf_link, video::cmds::vc_conf_revoke, video::cmds::vc_conf_admit, video::cmds::vc_conf_remove, video::cmds::vc_conf_lock, video::cmds::vc_conf_waiting_room, video::cmds::vc_conf_mute_all, video::cmds::vc_conf_end, video::cmds::vc_conf_use_sfu, video::cmds::vc_sfu_secret, video::cmds::vc_conf_leave, video::cmds::vc_conf_hand, video::cmds::vc_chat, video::cmds::vc_conf_join, video::cmds::vc_extra_all, video::cmds::vc_share_asking, video::cmds::vc_sharing, video::cmds::vc_share_stop,
            video::cmds::vc_subscribe, video::cmds::vc_sound_again, video::cmds::vc_selftest_report,
            video::cmds::vc_net_state, video::cmds::vc_turn_login, video::cmds::vc_net_test, video::cmds::vc_ice
        ])
        .setup(|app| {
            // Asked to quit, but no copy was running: there is nothing to do.
            if std::env::args().any(|a| a == "--quit") {
                std::process::exit(0);
            }
            let mut dir = app.path().app_data_dir()?;
            if let Some(name) = instance() {
                // Its own contacts, settings and identity, beside the normal ones.
                dir = dir.with_file_name(format!("{}-{name}", dir.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default()));
                // Or a folder of its own choosing (the loopback script uses a fresh temporary one).
                if let Some(d) = std::env::var_os("TETHERLINK_DATA_DIR").filter(|d| !d.is_empty()) { dir = d.into(); }
            }
            std::fs::create_dir_all(&dir)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
            }
            // An extra copy for trying video calls gets a made-up name, never this computer's.
            let name = match instance() { Some(i) => format!("Test copy {}", i.to_uppercase()), None => gethostname::gethostname().to_string_lossy().into_owned() };
            let hub = Hub::new(&dir, &name)?;
            app.manage(hub.clone());
            #[cfg(target_os = "linux")]
            app.manage(bluetooth::Pairing::default());

            let (cfg, cfg_rx) = tokio::sync::watch::channel(config::Config::load(&config::Config::layers(&dir)));
            let hidden = std::env::args().any(|a| a == "--hidden") || cfg.borrow().start_hidden;
            app.manage(Settings { dir: dir.clone(), cfg, net_error: Default::default() });
            app.manage(Learn { book: std::sync::Mutex::new(patterns::Book::load(&dir)), sweeper: Default::default() });
            let win = WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
                .title(match instance() { Some(n) => format!("Tether Link ({n})"), None => "Tether Link".into() })
                .inner_size(1000.0, 680.0)
                .min_inner_size(640.0, 420.0)
                .visible(!hidden)
                // Lets pictures be dropped onto a contact.
                .disable_drag_drop_handler()
                .build()?;
            // Closing the window keeps running in the tray, unless the user chose otherwise.
            let w2 = win.clone();
            win.on_window_event(move |ev| {
                if let WindowEvent::CloseRequested { api, .. } = ev {
                    if w2.state::<Settings>().cfg.borrow().close_to_tray {
                        api.prevent_close();
                        let _ = w2.hide();
                    } else {
                        w2.app_handle().exit(0);
                    }
                }
            });

            TrayIconBuilder::with_id("tray")
                .icon(tauri::include_image!("icons/tray.png"))
                .menu(&tray_menu(app.handle(), false)?)
                .on_menu_event(|app, ev| match ev.id().as_ref() {
                    "open" => show(app),
                    "quit" => quit(app.clone()),
                    "stopshare" => { let _ = app.emit("hub", json!({"t":"vcall.share.stop"})); }
                    _ => {}
                })
                .build(app)?;

            #[cfg(target_os = "linux")]
            camera_in_webview(&win)?;
            start_video(app.handle(), &hub);
            // An extra copy leaves the phone to the normal one.
            if instance().is_none() {
                tauri::async_runtime::spawn(net::run(app.handle().clone(), hub.clone(), cfg_rx));
            }
            tauri::async_runtime::spawn(watch_update(app.handle().clone()));

            // Timed auto-dismiss rules, and saving what was learned.
            let (h2, hub2, dir2) = (app.handle().clone(), hub.clone(), dir.clone());
            tauri::async_runtime::spawn(async move {
                loop {
                    tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                    tidy(&h2, &hub2);
                    lock(&h2.state::<Learn>().book).save(&dir2);
                }
            });

            let handle = app.handle().clone();
            let mut events = hub.events();
            badge(&handle, &hub);
            tauri::async_runtime::spawn(async move {
                use tokio::sync::broadcast::error::RecvError;
                loop {
                    match events.recv().await {
                        Ok(v) => {
                            // Tells the phone which Bluetooth device this computer is, for its call audio setup.
                            if v["t"] == "status" && !hub.status()["via"].is_null() {
                                let hub = hub.clone();
                                tauri::async_runtime::spawn(async move {
                                    if let Ok(bt) = my_bt().await {
                                        hub.request(json!({"t":"computer","bt":bt}));
                                    }
                                });
                            }
                            if v["t"] == "threads" || v["t"] == "status" {
                                badge(&handle, &hub);
                            }
                            if v["t"] == "notif.posted" {
                                if handle.state::<Settings>().cfg.borrow().learn_patterns {
                                    lock(&handle.state::<Learn>().book).posted(&v, local_hour(v["time"].as_i64().unwrap_or(0)));
                                }
                                tidy(&handle, &hub);
                            }
                            if v["t"] == "notif.removed" {
                                lock(&handle.state::<Learn>().book).removed(v["key"].as_str().unwrap_or(""), now_ms());
                            }
                            notify::event(&handle, &hub, &v);
                            if v["t"] == "call" {
                                // A phone call makes new video calls hear "busy", and holds the current one.
                                let st = v["state"].as_str().unwrap_or("");
                                let v2 = handle.state::<video::cmds::Video>();
                                v2.peers.busy_elsewhere.store(st == "ringing" || st == "active", Ordering::SeqCst);
                                if !v2.peers.active_rooms().is_empty() {
                                    let _ = handle.emit("hub", json!({"t":"vcall.hold","on": st == "active"}));
                                }
                                follow_call(&handle, &hub, &v);
                            }
                            if v["t"] == "call.result" && v["action"] != "dial" {
                                step(&format!("phone {} {}{}", if v["ok"] == true { "did" } else { "refused" },
                                    // Never the Bluetooth address that follows "audio.bt:".
                                    v["action"].as_str().unwrap_or("?").split(':').next().unwrap_or("?"),
                                    v["error"].as_str().filter(|e| !e.is_empty()).map(|e| format!(": {e}")).unwrap_or_default()));
                            }
                            let _ = handle.emit("hub", v);
                        }
                        Err(RecvError::Lagged(_)) => {
                            let _ = handle.emit("hub", json!({"t":"status"}));
                        }
                        Err(RecvError::Closed) => break,
                    }
                }
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("could not start Tether Link");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn attachment_names_cannot_escape_the_folder() {
        assert_eq!(safe_name("../../.bashrc", "image/png"), "bashrc.png");
        assert_eq!(safe_name("", "image/jpeg"), "attachment.jpg");
        assert_eq!(safe_name("a/b\\c\0.pdf", "application/pdf"), "abc.pdf");
    }
    #[test]
    fn existing_files_are_not_overwritten() {
        let d = std::env::temp_dir().join(format!("tl-test-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("a.png"), b"x").unwrap();
        assert!(free_path(d.clone(), "a.png").ends_with("a (1).png"));
        std::fs::remove_dir_all(d).unwrap();
    }
}
