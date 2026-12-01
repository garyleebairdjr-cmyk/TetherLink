#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#[cfg(target_os = "linux")]
mod bluetooth;
mod lan;
mod notify;

use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::{path::PathBuf, sync::{atomic::{AtomicU16, Ordering}, Arc}};
use tauri::{
    image::Image,
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
    AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder, WindowEvent,
};
use tetherlink_core::{hub::{now_ms, Hub}, pairing};

type H<'a> = State<'a, Arc<Hub>>;
type Res<T> = Result<T, String>;
static PORT: AtomicU16 = AtomicU16::new(0);

fn e(x: impl std::fmt::Display) -> String {
    x.to_string()
}
fn need(ok: bool) -> Res<()> {
    ok.then_some(()).ok_or_else(|| "Phone is not connected".into())
}

#[tauri::command]
fn status(h: H) -> Value {
    h.status()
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
fn notif_reply(h: H, key: String, text: String) -> Res<()> {
    let cid = pairing::b64(&pairing::random32()[..16]);
    need(h.request(json!({"t":"notif.reply","cid":cid,"key":key,"text":text})))
}
#[tauri::command]
fn notif_dismiss(h: H, key: String) -> Res<()> {
    need(h.request(json!({"t":"notif.dismiss","key":key})))
}
#[tauri::command]
fn call_action(h: H, action: String) -> Res<()> {
    need(h.request(json!({"t":"call.action","action":action})))
}
/// Asks the phone for recent calls, and contacts if wanted; they are shown but never stored.
#[tauri::command]
fn calls_get(h: H, contacts: bool) -> Res<()> {
    need(h.request(json!({"t":"calls.get","contacts":contacts})))
}
#[tauri::command]
fn dial(h: H, number: String) -> Res<()> {
    let cid = pairing::b64(&pairing::random32()[..16]);
    need(h.request(json!({"t":"call.dial","cid":cid,"number":number})))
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
#[tauri::command]
fn pair_open(h: H) -> Res<Value> {
    let addrs = lan::addresses(PORT.load(Ordering::SeqCst));
    let text = h.open_pairing(&addrs);
    let svg = qrcode::QrCode::new(text.as_bytes()).map_err(e)?.render::<qrcode::render::svg::Color>().min_dimensions(280, 280).build();
    Ok(json!({"qr": format!("data:image/svg+xml;base64,{}", STANDARD.encode(svg)), "addrs": addrs}))
}
#[tauri::command]
fn pair_close(h: H) {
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

fn badge(app: &AppHandle, unread: i64) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.set_badge_count((unread > 0).then_some(unread));
    }
    if let Some(t) = app.tray_by_id("tray") {
        let img = if unread > 0 { tauri::include_image!("icons/tray-unread.png") } else { tauri::include_image!("icons/tray.png") };
        let _ = t.set_icon(Some(img as Image));
        let _ = t.set_tooltip(Some(if unread > 0 { format!("Tether Link: {unread} unread") } else { "Tether Link".into() }));
    }
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show(app)))
        .invoke_handler(tauri::generate_handler![
            status, threads, messages, older, send, dismiss, notif_reply, notif_dismiss, call_action, calls_get, dial, part, save_part,
            pair_open, pair_close, pair_answer, forget, open_url
        ])
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
            }
            let hub = Hub::new(&dir, &gethostname::gethostname().to_string_lossy())?;
            app.manage(hub.clone());

            let hidden = std::env::args().any(|a| a == "--hidden");
            let win = WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
                .title("Tether Link")
                .inner_size(1000.0, 680.0)
                .min_inner_size(640.0, 420.0)
                .visible(!hidden)
                .build()?;
            // Closing the window keeps running in the tray.
            let w2 = win.clone();
            win.on_window_event(move |ev| {
                if let WindowEvent::CloseRequested { api, .. } = ev {
                    api.prevent_close();
                    let _ = w2.hide();
                }
            });

            let open_i = MenuItem::with_id(app, "open", "Open Tether Link", true, None::<&str>)?;
            let quit_i = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            TrayIconBuilder::with_id("tray")
                .icon(tauri::include_image!("icons/tray.png"))
                .menu(&Menu::with_items(app, &[&open_i, &quit_i])?)
                .on_menu_event(|app, ev| match ev.id().as_ref() {
                    "open" => show(app),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .build(app)?;

            let h2 = hub.clone();
            tauri::async_runtime::spawn(async move {
                match lan::bind().await {
                    Ok(l) => {
                        let port = l.local_addr().map(|a| a.port()).unwrap_or(0);
                        PORT.store(port, Ordering::SeqCst);
                        let _mdns = lan::announce(port);
                        lan::run(h2, l).await;
                    }
                    Err(x) => eprintln!("cannot listen: {x}"),
                }
            });
            #[cfg(target_os = "linux")]
            tauri::async_runtime::spawn(bluetooth::run(hub.clone()));

            let handle = app.handle().clone();
            let mut events = hub.events();
            badge(&handle, hub.store().unread().unwrap_or(0));
            tauri::async_runtime::spawn(async move {
                use tokio::sync::broadcast::error::RecvError;
                loop {
                    match events.recv().await {
                        Ok(v) => {
                            if v["t"] == "threads" || v["t"] == "status" {
                                badge(&handle, hub.store().unread().unwrap_or(0));
                            }
                            notify::event(&handle, &hub, &v);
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
