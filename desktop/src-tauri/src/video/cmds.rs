//! What the window can ask about video calls: contacts, pairing, calls, and (on Linux) the
//! encoded frames between the webview and the call's network side.
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Value};
use std::sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex};
use tauri::{ipc::Request, AppHandle, Manager, State};
use tetherlink_core::{pairing::unb64_32, peer, vlink::{room_from, Peers}};

pub struct Video {
    pub peers: Arc<Peers>,
    #[cfg(target_os = "linux")]
    pub engine: Arc<super::engine::Engine>,
    /// Announces this computer nearby while its pairing window is open.
    pub mdns: Mutex<Option<mdns_sd::ServiceDaemon>>,
    pub port: Mutex<u16>,
    pub listen_error: Mutex<String>,
    /// The signaling server in use, to reconnect only when Settings change it.
    pub signal_url: Mutex<Option<tetherlink_core::signal::SignalUrl>>,
}
type V<'a> = State<'a, Video>;
type Res<T> = Result<T, String>;
fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
fn parse_fp(s: &str) -> Res<[u8; 32]> {
    unb64_32(s).map_err(|_| "Unknown contact".to_string())
}
fn parse_room(s: &str) -> Res<peer::Room> {
    room_from(s).ok_or_else(|| "Unknown call".to_string())
}

/// "wayland" or "x11" on Linux (screen sharing goes through the system's picker on both), else "".
pub fn session_type() -> String {
    if !cfg!(target_os = "linux") { return String::new() }
    match std::env::var("XDG_SESSION_TYPE").unwrap_or_default().as_str() {
        "wayland" => "wayland".into(),
        "x11" => "x11".into(),
        _ if std::env::var_os("WAYLAND_DISPLAY").is_some_and(|w| !w.is_empty()) => "wayland".into(),
        _ => "x11".into(),
    }
}

/// "native" where the call's network side runs in Rust (Linux), "browser" where the webview's own
/// WebRTC does it (Windows, macOS).
pub fn engine_kind() -> &'static str {
    if cfg!(target_os = "linux") { "native" } else { "browser" }
}

#[tauri::command]
pub fn vc_info(v: V, s: State<crate::Settings>) -> Value {
    let me = v.peers.hub.identity.fingerprint();
    let c = s.cfg.borrow().clone();
    json!({"engine": engine_kind(), "short": peer::short_fp(&me), "port": *lock(&v.port), "error": *lock(&v.listen_error),
           "addrs": *lock(&v.peers.addrs), "pairing": v.peers.pairing_open(), "e2ee": c.video_e2ee, "startCamera": c.video_start_camera,
           "camera": c.video_camera, "maxRes": c.video_max_res, "maxFps": c.video_max_fps, "dataSaver": c.video_data_saver, "audioFallback": c.video_audio_fallback, "fakeMedia": fake_media(), "selftest": selftest(),
           "share": {"fps": c.share_fps, "maxRes": c.share_max_res, "cursor": c.share_cursor}, "session": session_type()})
}
// ---- video calls and the internet ----

/// The TURN user name and password, kept apart from the settings (and so from settings backups)
/// in turn-credentials.json, readable by this user only.
pub fn turn_login(dir: &std::path::Path) -> (String, String) {
    let v: Value = std::fs::read(dir.join("turn-credentials.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    (v["user"].as_str().unwrap_or("").to_string(), v["pass"].as_str().unwrap_or("").to_string())
}
#[tauri::command]
pub fn vc_net_state(v: V, s: State<crate::Settings>) -> Value {
    let (user, pass) = turn_login(&s.dir);
    json!({"signal": v.peers.signal_state(), "turnUser": user, "turnPass": !pass.is_empty(), "sfuSecret": !sfu_secret(&s.dir).is_empty()})
}
/// The group-call server's secret, from sfu-secret (this user only). Empty when none is saved.
pub fn sfu_secret(dir: &std::path::Path) -> Vec<u8> {
    std::fs::read_to_string(dir.join("sfu-secret")).map(|s| s.trim().as_bytes().to_vec()).unwrap_or_default()
}
/// Saves the group-call server's secret (empty removes it) and uses it at once.
#[tauri::command]
pub fn vc_sfu_secret(app: AppHandle, s: State<crate::Settings>, secret: String) -> Res<()> {
    let secret = secret.trim();
    if secret.len() > 500 || secret.chars().any(char::is_control) { return Err("That secret is too long.".into()) }
    if !secret.is_empty() && secret.len() < 16 { return Err("The secret is at least 16 characters (the one in the server's secret file).".into()) }
    let path = s.dir.join("sfu-secret");
    if secret.is_empty() { let _ = std::fs::remove_file(&path); } else {
        tetherlink_core::identity::write_private(&path, secret.as_bytes()).map_err(|e| e.to_string())?;
    }
    let c = s.cfg.borrow().clone();
    crate::video_config(&app, &c);
    Ok(())
}
/// The host moves the group call to the group-call server.
#[tauri::command]
pub fn vc_conf_use_sfu(v: V) -> Res<()> {
    v.peers.conf_use_sfu().map_err(words)
}
/// What the window's own WebRTC (Windows, macOS) needs: the internet settings and the TURN login.
#[tauri::command]
pub fn vc_ice(s: State<crate::Settings>) -> Value {
    let c = s.cfg.borrow().clone();
    let (user, pass) = turn_login(&s.dir);
    json!({"config": {"stun_servers": c.stun_servers, "turn_server": c.turn_server, "relay_only": c.relay_only, "lan_only": c.lan_only}, "login": {"user": user, "pass": pass}})
}
/// Saves the TURN user name and password (`pass` None keeps the saved one) and uses them at once.
#[tauri::command]
pub fn vc_turn_login(app: AppHandle, s: State<crate::Settings>, user: String, pass: Option<String>) -> Res<()> {
    if user.len() > 200 || pass.as_ref().is_some_and(|p| p.len() > 200) || user.chars().any(char::is_control) {
        return Err("User name or password too long".into());
    }
    let pass = pass.unwrap_or_else(|| turn_login(&s.dir).1);
    let body = serde_json::to_vec(&json!({"user": user, "pass": pass})).map_err(|e| e.to_string())?;
    tetherlink_core::identity::write_private(&s.dir.join("turn-credentials.json"), &body).map_err(|e| e.to_string())?;
    let c = s.cfg.borrow().clone();
    crate::video_config(&app, &c);
    Ok(())
}
/// The Settings test buttons: "stun", "turn" or "signal", with the saved settings. Says plainly
/// what worked and what did not.
#[tauri::command]
pub async fn vc_net_test(v: V<'_>, s: State<'_, crate::Settings>, what: String) -> Res<String> {
    let c = s.cfg.borrow().clone();
    match what.as_str() {
        "sfu" => {
            if c.sfu_server.is_empty() { return Err("No group-call server is set.".into()) }
            let url = tetherlink_core::signal::SignalUrl::parse(&c.sfu_server).map_err(|e| e.to_string().trim_start_matches("protocol: ").to_string())?;
            let secret = sfu_secret(&s.dir);
            if secret.is_empty() { return Err("Save the server's secret first.".into()) }
            tetherlink_core::signal::probe_sfu(&v.peers.hub.identity, &url, &secret).await.map_err(|e| e.to_string().trim_start_matches("protocol: ").to_string())
        }
        "signal" => {
            if c.signal_server.is_empty() { return Err("No signaling server is set.".into()) }
            let url = tetherlink_core::signal::SignalUrl::parse(&c.signal_server).map_err(|e| e.to_string().trim_start_matches("protocol: ").to_string())?;
            let t = tetherlink_core::signal::probe(&v.peers.hub.identity, &url).await.map_err(|e| e.to_string().trim_start_matches("protocol: ").to_string())?;
            Ok(format!("Signaling server reachable ({} ms).", t.as_millis()))
        }
        #[cfg(target_os = "linux")]
        "stun" | "turn" => {
            use super::turn::{gather, NetCfg, TurnCfg};
            let (user, pass) = turn_login(&s.dir);
            let cfg = if what == "stun" {
                if c.stun_servers.is_empty() { return Err("No STUN server is set.".into()) }
                NetCfg { stun: c.stun_servers.clone(), ..Default::default() }
            } else {
                if c.turn_server.is_empty() { return Err("No TURN server is set.".into()) }
                NetCfg { turn: Some(TurnCfg { server: c.turn_server.clone(), user, pass }), ..Default::default() }
            };
            tauri::async_runtime::spawn_blocking(move || {
                let sock = std::net::UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
                let mut g = gather(&sock, &cfg, std::time::Duration::from_secs(3));
                let mut ok = vec![];
                if !g.stun_ok.is_empty() { ok.push(format!("STUN reached: {}.", g.stun_ok.join(", "))) }
                if let Some(r) = g.relay.as_mut() {
                    ok.push("TURN relay allocated.".to_string());
                    r.close(&sock);
                }
                let mut words = ok.join(" ");
                if !g.problems.is_empty() { words = format!("{words} {}.", g.problems.join("; ")).trim().to_string() }
                if ok.is_empty() { Err(words) } else { Ok(words) }
            }).await.map_err(|e| e.to_string())?
        }
        _ => Err("Not available on this system: the call window's own WebRTC uses these settings.".into()),
    }
}

/// Two copies on one computer and tests use a test pattern and a tone, never the camera or microphone.
pub fn fake_media() -> bool {
    std::env::var_os("TETHERLINK_FAKE_MEDIA").is_some_and(|v| v == "1")
}
/// Debug builds only, and only with the test pattern: TETHERLINK_SELFTEST=callee, or caller:ADDRESS,
/// makes the window pair, call and answer by itself, then print what it measured (docs/TESTING.md).
pub fn selftest() -> Option<String> {
    if !cfg!(debug_assertions) || !fake_media() { return None }
    std::env::var("TETHERLINK_SELFTEST").ok().filter(|s| s == "callee" || s == "callee-share" || s == "host-sfu" || s.starts_with("caller:") || s.starts_with("soak:"))
}
#[tauri::command]
pub fn vc_selftest_report(report: Value) {
    if selftest().is_some() {
        println!("SELFTEST {report}");
        // The self-test is over: this copy quits by itself.
        std::thread::spawn(|| { std::thread::sleep(std::time::Duration::from_millis(500)); std::process::exit(0) });
    }
}
#[tauri::command]
pub fn vc_contacts(v: V) -> Value {
    v.peers.contacts()
}
#[tauri::command]
pub fn vc_calls(v: V) -> Value {
    let names: std::collections::HashMap<String, String> = v.peers.hub.store().vcontacts().unwrap_or_default().into_iter().map(|c| (c.fp, c.name)).collect();
    json!(v.peers.hub.store().vcalls().unwrap_or_default().into_iter().take(50).map(|(f, start, end, dir, kind, result)| {
        json!({"fp": f, "name": names.get(&f).cloned().unwrap_or_else(|| "Removed contact".into()), "start": start, "end": end, "dir": dir, "kind": kind, "result": result})
    }).collect::<Vec<_>>())
}
#[tauri::command]
pub fn vc_rename(v: V, fp: String, name: String) -> Res<()> {
    v.peers.rename(&parse_fp(&fp)?, &name).map_err(|e| e.to_string())
}
#[tauri::command]
pub fn vc_verify(v: V, fp: String, yes: bool) -> Res<()> {
    v.peers.set_verified(&parse_fp(&fp)?, yes).map_err(|e| e.to_string())
}
#[tauri::command]
pub fn vc_remove(v: V, fp: String) -> Res<()> {
    v.peers.remove(&parse_fp(&fp)?).map_err(|e| e.to_string())
}
#[tauri::command]
pub fn vc_pair_open(v: V) -> Res<Value> {
    let link = v.peers.open_pairing();
    *lock(&v.mdns) = crate::lan::announce_as(crate::lan::PEER_SERVICE, *lock(&v.port));
    let svg = qrcode::QrCode::new(link.as_bytes()).map_err(|e| e.to_string())?.render::<qrcode::render::svg::Color>().min_dimensions(260, 260).build();
    Ok(json!({"qr": format!("data:image/svg+xml;base64,{}", STANDARD.encode(svg)), "link": link, "addrs": *lock(&v.peers.addrs)}))
}
#[tauri::command]
pub fn vc_pair_close(v: V) {
    v.peers.close_pairing();
    if let Some(d) = lock(&v.mdns).take() {
        let _ = d.shutdown();
    }
}
#[tauri::command]
pub fn vc_pair_answer(v: V, yes: bool) {
    v.peers.answer_code(yes)
}
/// The other install's pairing link (pasted, or read from its QR code).
#[tauri::command(async)]
pub async fn vc_pair_link(v: V<'_>, text: String) -> Res<String> {
    v.peers.pair_qr(text.trim()).await.map_err(|e| e.to_string())
}
/// Pairs with the install at `addr` by comparing a six-digit code on both screens.
#[tauri::command(async)]
pub async fn vc_pair_code(v: V<'_>, addr: String) -> Res<String> {
    let addr = if addr.contains(':') { addr } else { format!("{}:{}", addr.trim(), tetherlink_core::vlink::DEFAULT_PEER_PORT) };
    v.peers.pair_code_with(addr.trim()).await.map_err(|e| e.to_string())
}
/// Installs nearby whose pairing window is open, with the name each one shows.
#[tauri::command(async)]
pub async fn vc_nearby(v: V<'_>) -> Res<Value> {
    let mine = lock(&v.peers.addrs).clone();
    let mut out = vec![];
    for a in crate::lan::browse_peers(3).await {
        if mine.contains(&a) { continue }
        if let Some(name) = v.peers.who(&a).await {
            out.push(json!({"addr": a, "name": name}));
        }
    }
    Ok(json!(out))
}
#[tauri::command(async)]
pub async fn vc_call(v: V<'_>, fp: String, kind: String) -> Res<String> {
    v.peers.call(&parse_fp(&fp)?, &kind).await.map_err(|e| e.to_string())
}
#[tauri::command]
pub fn vc_accept(v: V, room: String, audio_only: bool) -> Res<()> {
    let r = parse_room(&room)?;
    #[cfg(target_os = "linux")]
    return v.engine.accept(r, audio_only);
    #[cfg(not(target_os = "linux"))]
    if v.peers.accept(&r, audio_only) { Ok(()) } else { Err("The call is no longer there.".into()) }
}
#[tauri::command]
pub fn vc_decline(v: V, room: String) -> Res<()> {
    v.peers.decline(&parse_room(&room)?);
    Ok(())
}
#[tauri::command]
pub fn vc_hangup(v: V, room: String) -> Res<()> {
    v.peers.hangup(&parse_room(&room)?);
    Ok(())
}
/// Browser engine: our offer or answer, to be bound to this install's identity and sent.
#[tauri::command]
pub fn vc_sdp(v: V, room: String, sdp: String) -> Res<()> {
    v.peers.send_sdp(&parse_room(&room)?, &sdp).map_err(|e| e.to_string())
}
/// Trickled candidates (browser engine) and camera, microphone and sharing state (both engines).
#[tauri::command]
pub fn vc_extra(v: V, room: String, body: Value) -> Res<()> {
    v.peers.send_extra(&parse_room(&room)?, body).then_some(()).ok_or_else(|| "The call is over.".into())
}
#[tauri::command]
pub fn vc_media_up(v: V, room: String) -> Res<()> {
    v.peers.media_up(&parse_room(&room)?);
    Ok(())
}
#[tauri::command]
pub fn vc_mute(_v: V, on: bool) {
    #[cfg(target_os = "linux")]
    _v.engine.mute(on);
    let _ = on;
}
#[tauri::command(async)]
pub fn vc_sound_again(_v: V) {
    #[cfg(target_os = "linux")]
    _v.engine.sound_again();
}
#[tauri::command]
pub fn vc_level(_v: V) -> Option<f32> {
    #[cfg(target_os = "linux")]
    return _v.engine.mic_db();
    #[cfg(not(target_os = "linux"))]
    None
}
/// One encoded VP8 frame from the webview, as raw bytes; header x-ts is its time in microseconds,
/// x-screen is "1" for the shared screen.
#[tauri::command]
pub fn vc_frame(_v: V, request: Request) -> Res<()> {
    let tauri::ipc::InvokeBody::Raw(data) = request.body() else { return Err("expected raw bytes".into()) };
    let h = |k: &str| request.headers().get(k).and_then(|h| h.to_str().ok()).unwrap_or("").to_string();
    let _ts: u64 = h("x-ts").parse().unwrap_or(0);
    let _screen = h("x-screen") == "1";
    #[cfg(target_os = "linux")]
    _v.engine.frame(data.clone(), _ts, _screen);
    let _ = data;
    Ok(())
}
#[tauri::command]
pub fn vc_keyframe(_v: V, screen: Option<bool>, leg: Option<u32>) {
    #[cfg(target_os = "linux")]
    _v.engine.want_keyframe(screen.unwrap_or(false), leg);
    let _ = (screen, leg);
}
/// One person's volume on this computer only, by the number of their leg (0 mutes them here).
#[tauri::command]
pub fn vc_volume(_v: V, leg: u32, gain: f32) {
    #[cfg(target_os = "linux")]
    _v.engine.set_volume(leg, gain);
    let _ = (leg, gain);
}
/// How loud each person is now, by leg (dBFS), for the active speaker.
#[tauri::command]
pub fn vc_levels(_v: V) -> Value {
    #[cfg(target_os = "linux")]
    return json!(_v.engine.levels().into_iter().map(|(k, v)| (k.to_string(), v)).collect::<std::collections::HashMap<_, _>>());
    #[cfg(not(target_os = "linux"))]
    json!({})
}

// ---- group calls ----
fn words(e: tetherlink_core::Error) -> String {
    e.to_string().trim_start_matches("protocol: ").to_string()
}
#[tauri::command]
pub fn vc_conf_state(v: V) -> Value {
    v.peers.conf_state()
}
/// Starts a group call hosted here; with `room`, the call in progress becomes its first leg.
#[tauri::command]
pub fn vc_conf_start(v: V, room: Option<String>) -> Res<String> {
    let r = room.as_deref().map(parse_room).transpose()?;
    v.peers.conf_start(r.as_ref()).map_err(words)
}
#[tauri::command(async)]
pub async fn vc_conf_invite(v: V<'_>, fp: String) -> Res<()> {
    v.peers.conf_invite(&parse_fp(&fp)?).await.map_err(words)
}
/// A new invite link and its QR code, valid for `minutes`.
#[tauri::command]
pub fn vc_conf_link(v: V, minutes: u32) -> Res<Value> {
    let link = v.peers.conf_link(minutes).map_err(words)?;
    let svg = qrcode::QrCode::new(link.as_bytes()).map_err(|e| e.to_string())?.render::<qrcode::render::svg::Color>().min_dimensions(260, 260).build();
    Ok(json!({"link": link, "qr": format!("data:image/svg+xml;base64,{}", STANDARD.encode(svg))}))
}
#[tauri::command]
pub fn vc_conf_revoke(v: V, id: Option<String>) -> Res<()> {
    v.peers.conf_revoke(id.as_deref()).map_err(words)
}
#[tauri::command]
pub fn vc_conf_admit(v: V, fp: String, yes: bool) -> Res<()> {
    let f = parse_fp(&fp)?;
    if yes { v.peers.conf_admit(&f) } else { v.peers.conf_refuse(&f) }.map_err(words)
}
#[tauri::command]
pub fn vc_conf_remove(v: V, fp: String) -> Res<()> {
    v.peers.conf_remove(&parse_fp(&fp)?).map_err(words)
}
#[tauri::command]
pub fn vc_conf_lock(v: V, on: bool) -> Res<()> {
    v.peers.conf_lock(on).map_err(words)
}
#[tauri::command]
pub fn vc_conf_waiting_room(v: V, on: bool) -> Res<()> {
    v.peers.conf_waiting_room(on).map_err(words)
}
#[tauri::command]
pub fn vc_conf_mute_all(v: V) -> Res<()> {
    v.peers.conf_mute_all().map_err(words)
}
#[tauri::command]
pub fn vc_conf_end(v: V) -> Res<()> {
    v.peers.conf_end().map_err(words)
}
#[tauri::command]
pub fn vc_conf_leave(v: V) {
    v.peers.conf_leave()
}
#[tauri::command]
pub fn vc_conf_hand(v: V, up: bool) {
    v.peers.conf_hand(up)
}
/// A chat message to everyone in the call, encrypted on each leg. Not stored by the app.
#[tauri::command]
pub fn vc_chat(v: V, text: String) -> Res<()> {
    v.peers.chat(&text).map_err(words)
}
/// Joins a group call with an invite link (pasted or read from a QR code), under `name`.
#[tauri::command(async)]
pub async fn vc_conf_join(v: V<'_>, link: String, name: String) -> Res<()> {
    v.peers.conf_join(link.trim(), &name).await.map_err(words)
}
/// Camera, microphone and sharing state to everyone in the call.
#[tauri::command]
pub fn vc_extra_all(v: V, body: Value) -> Res<()> {
    v.peers.send_extra_all(body).then_some(()).ok_or_else(|| "The call is over.".into())
}
/// Where the other side's encoded frames go: 1 byte of flags (1 keyframe, 2 shared screen), 4 bytes
/// the leg's number, 8 bytes RTP time (90 kHz), the frame.
#[tauri::command]
pub fn vc_subscribe(_v: V, channel: tauri::ipc::Channel<tauri::ipc::InvokeResponseBody>) {
    #[cfg(target_os = "linux")]
    _v.engine.set_sink(Some(Arc::new(move |f| { let _ = channel.send(tauri::ipc::InvokeResponseBody::Raw(f)); })));
    #[cfg(not(target_os = "linux"))]
    let _ = channel;
}

/// Set just before the window asks for a screen share; the webview's permission check takes it, so
/// a share can never start without the Share screen button (and then the system's picker).
pub static SHARE_ASKED: AtomicBool = AtomicBool::new(false);

#[tauri::command]
pub fn vc_share_asking() {
    SHARE_ASKED.store(true, Ordering::SeqCst);
}
/// This computer started or stopped sharing: the "You are sharing" bar above other windows, a
/// notification that stays, and Stop sharing in the tray. Each one stops the share.
#[tauri::command(async)]
pub fn vc_sharing(app: AppHandle, on: bool) {
    if !on { SHARE_ASKED.store(false, Ordering::SeqCst); }
    crate::notify::sharing(&app, on);
    if let (Some(t), Ok(m)) = (app.tray_by_id("tray"), crate::tray_menu(&app, on)) {
        let _ = t.set_menu(Some(m));
    }
    let bar = app.get_webview_window("sharebar");
    match (on, bar) {
        (true, None) => {
            let b = tauri::WebviewWindowBuilder::new(&app, "sharebar", tauri::WebviewUrl::App("index.html".into()))
                .initialization_script("window.__TETHERLINK_BAR__ = 'share'")
                .title("You are sharing your screen")
                .inner_size(360.0, 52.0)
                .decorations(false)
                .always_on_top(true)
                .visible_on_all_workspaces(true)
                .skip_taskbar(true)
                .focused(false)
                .disable_drag_drop_handler()
                .build();
            match b {
                Ok(w) => {
                    if let Ok(Some(m)) = w.primary_monitor() {
                        let (sz, sc) = (m.size(), m.scale_factor());
                        let x = (sz.width as f64 / sc - 360.0) / 2.0;
                        let _ = w.set_position(tauri::LogicalPosition::new(x.max(0.0), 36.0));
                    }
                }
                Err(e) => eprintln!("video: no sharing bar: {e}"),
            }
        }
        (false, Some(w)) => { let _ = w.close(); }
        _ => {}
    }
}
/// Stop sharing from the bar (the call window and the tray do the same).
#[tauri::command]
pub fn vc_share_stop(app: AppHandle) {
    use tauri::Emitter;
    let _ = app.emit("hub", json!({"t":"vcall.share.stop"}));
}

/// Starts listening for contacts and follows their events. Called once at startup.
pub fn start(app: &AppHandle, peers: Arc<Peers>, port: u16) {
    let v = app.state::<Video>();
    *lock(&v.port) = port;
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let v = handle.state::<Video>();
        match crate::lan::bind(port).await {
            Ok(l) => {
                *lock(&v.peers.addrs) = crate::lan::addresses(port);
                tauri::async_runtime::spawn(peers.clone().run(l));
            }
            Err(e) => {
                eprintln!("video: {e}");
                *lock(&v.listen_error) = e;
            }
        }
    });
    // Addresses change when Wi-Fi does.
    let p2 = app.state::<Video>().peers.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
            let now = crate::lan::addresses(port);
            if !now.is_empty() { *lock(&p2.addrs) = now; }
        }
    });
}
