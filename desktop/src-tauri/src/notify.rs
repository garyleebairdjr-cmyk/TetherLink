//! Desktop notifications. Linux supports action buttons; elsewhere they are plain.
use notify_rust::Notification;
use serde_json::{json, Value};
use std::sync::{atomic::{AtomicU32, Ordering}, Arc};
use tauri::{AppHandle, Emitter, Manager};
use tetherlink_core::hub::{now_ms, Hub};

static CALL_ID: AtomicU32 = AtomicU32::new(0);

pub fn event(app: &AppHandle, hub: &Arc<Hub>, v: &Value) {
    let cfg = app.state::<crate::Settings>().cfg.borrow().clone();
    let hide = |s: String, instead: &str| if cfg.hide_content { instead.to_string() } else { s };
    match v["t"].as_str().unwrap_or("") {
        "incoming" if cfg.notify_messages => {
            if app.get_webview_window("main").and_then(|w| w.is_focused().ok()).unwrap_or(false) {
                return;
            }
            let m = &v["message"];
            let thread = m["thread"].as_i64().unwrap_or(0);
            let title = hub.store().threads().ok().and_then(|t| t.into_iter().find(|t| t.id == thread)).map(|t| t.title);
            let sender = m["sender"].as_str().unwrap_or("");
            let head = match title {
                Some(t) if t != sender && !sender.is_empty() => format!("{sender} ({t})"),
                Some(t) => t,
                None => sender.into(),
            };
            let body = m["body"].as_str().filter(|b| !b.is_empty()).unwrap_or("Attachment");
            toast(app, head, hide(body.into(), "New message"), json!({"t":"open","thread":thread}));
        }
        // Texts already matched to a chat are announced by "incoming".
        "notif.posted" if cfg.notify_apps && v["thread"].is_null() && now_ms() - v["time"].as_i64().unwrap_or(0) < 60_000 => {
            let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
            toast(app, if cfg.hide_content { s("app") } else { format!("{}: {}", s("app"), s("title")) }, hide(s("text"), "New notification"), json!({"t":"open","thread":-1}));
        }
        // An old ringing notification must still be cleared when calls are turned off.
        "call" if cfg.notify_calls || v["state"] != "ringing" => call(app, hub, v),
        _ => {}
    }
}

/// Notification servers may interpret a little markup; message text must stay text.
fn plain(s: &str) -> String {
    let s: String = s.chars().take(400).collect();
    if cfg!(target_os = "linux") { s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;") } else { s }
}

fn toast(app: &AppHandle, title: String, body: String, open: Value) {
    let app = app.clone();
    std::thread::spawn(move || {
        let mut n = Notification::new();
        n.appname("Tether Link").summary(&title).body(&plain(&body)).icon("tether-link");
        #[cfg(target_os = "linux")]
        {
            n.action("default", "Open").action("reply", "Reply");
            if let Ok(h) = n.show() {
                h.wait_for_action(|a| {
                    if a == "default" || a == "reply" {
                        crate::show(&app);
                        let _ = app.emit("hub", open);
                    }
                });
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (n.show(), app, open);
        }
    });
}

fn call(app: &AppHandle, hub: &Arc<Hub>, v: &Value) {
    let who = ["name", "number"].iter().filter_map(|k| v[*k].as_str()).find(|s| !s.is_empty()).unwrap_or("Unknown number").to_string();
    let (app, hub, state) = (app.clone(), hub.clone(), v["state"].as_str().unwrap_or("").to_string());
    std::thread::spawn(move || {
        let mut n = Notification::new();
        n.appname("Tether Link").icon("tether-link");
        let id = CALL_ID.load(Ordering::SeqCst);
        if state != "ringing" {
            // Replace the ringing notification so it does not linger with dead buttons.
            if id != 0 {
                CALL_ID.store(0, Ordering::SeqCst);
                #[cfg(target_os = "linux")]
                n.id(id);
                let _ = n.summary(if state == "active" { "Call answered" } else { "Call ended" }).timeout(3000).show();
            }
            return;
        }
        n.summary("Incoming call").body(&plain(&who)).timeout(0);
        #[cfg(target_os = "linux")]
        {
            n.action("answer", "Answer on phone").action("decline", "Decline").action("mute", "Silence").action("default", "Open");
            n.urgency(notify_rust::Urgency::Critical);
            if id != 0 {
                n.id(id);
            }
            if let Ok(h) = n.show() {
                CALL_ID.store(h.id(), Ordering::SeqCst);
                h.wait_for_action(|a| match a {
                    "answer" | "decline" | "mute" => {
                        hub.request(json!({"t":"call.action","action":a}));
                    }
                    "default" => crate::show(&app),
                    _ => {}
                });
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (n.show(), app, hub);
        }
    });
}
