//! Desktop notifications. Linux supports action buttons; elsewhere they are plain.
use notify_rust::Notification;
use serde_json::{json, Value};
use std::sync::{atomic::{AtomicU32, Ordering}, Arc};
#[cfg(target_os = "linux")]
use tauri::Emitter;
use tauri::{AppHandle, Manager};
use tetherlink_core::hub::{now_ms, Hub};

static CALL_ID: AtomicU32 = AtomicU32::new(0);

pub fn event(app: &AppHandle, hub: &Arc<Hub>, v: &Value) {
    let cfg = app.state::<crate::Settings>().cfg.borrow().clone();
    if !cfg.popups { return }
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
            toast(app, head, hide(body.into(), "New message"), json!({"t":"open","thread":thread}), cfg.mute_sounds);
        }
        // Texts already matched to a chat are announced by "incoming".
        // Ones an auto-dismiss rule clears right away never alert.
        "notif.posted" if cfg.notify_apps && v["thread"].is_null() && now_ms() - v["time"].as_i64().unwrap_or(0) < 60_000
            && !crate::kinds::due(&cfg.auto_dismiss, v).is_some_and(|d| d <= now_ms()) => {
            let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
            toast(app, if cfg.hide_content { s("app") } else { format!("{}: {}", s("app"), s("title")) }, hide(s("text"), "New notification"), json!({"t":"open","thread":-1,"key":v["key"]}), cfg.mute_sounds);
        }
        // An old ringing notification must still be cleared when calls are turned off.
        "call" if cfg.notify_calls || v["state"] != "ringing" => call(app, hub, v, cfg.mute_sounds),
        _ => {}
    }
}

/// Notification servers may interpret a little markup; message text must stay text.
fn plain(s: &str) -> String {
    let s: String = s.chars().take(400).collect();
    if cfg!(target_os = "linux") { s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;") } else { s }
}

fn toast(app: &AppHandle, title: String, body: String, open: Value, mute: bool) {
    let app = app.clone();
    std::thread::spawn(move || {
        let mut n = Notification::new();
        n.appname("Tether Link").summary(&title).body(&plain(&body)).icon("tether-link");
        sound(&mut n, alert_sound(mute, "message"));
        #[cfg(target_os = "linux")]
        {
            n.action("default", "Open").action("reply", "Reply").action("quit", "Quit Tether Link");
            if let Ok(h) = n.show() {
                h.wait_for_action(|a| {
                    if a == "default" || a == "reply" {
                        crate::show(&app);
                        let _ = app.emit("hub", open);
                    } else if a == "quit" {
                        crate::quit(app.clone());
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

static VCALL_ID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// A video or audio call from a contact: a notification that rings until it is answered or ends.
pub fn video(app: &AppHandle, v: &Value) {
    let t = v["t"].as_str().unwrap_or("").to_string();
    // Self-test copies run in a hidden display; their notifications would reach the real desktop.
    if !["vcall.incoming", "vcall.ended", "vcall.media"].contains(&t.as_str()) || crate::video::cmds::selftest().is_some() {
        return;
    }
    let cfg = app.state::<crate::Settings>().cfg.borrow().clone();
    if !cfg.popups { return }
    let (app, v) = (app.clone(), v.clone());
    std::thread::spawn(move || {
        let mut n = Notification::new();
        n.appname("Tether Link").icon("tether-link");
        let id = VCALL_ID.load(Ordering::SeqCst);
        if t != "vcall.incoming" {
            if id != 0 {
                VCALL_ID.store(0, Ordering::SeqCst);
                #[cfg(target_os = "linux")]
                n.id(id);
                sound(&mut n, alert_sound(true, "ended"));
                let _ = n.summary(if t == "vcall.media" { "Call answered" } else { v["words"].as_str().unwrap_or("Call ended") }).timeout(3000).show();
            }
            return;
        }
        let who = if cfg.hide_content { "A contact".to_string() } else { plain(v["name"].as_str().unwrap_or("A contact")) };
        let video = v["kind"] != "audio";
        n.summary(if video { "Incoming video call" } else { "Incoming audio call" }).body(&who).timeout(0);
        sound(&mut n, alert_sound(cfg.mute_sounds, "ringing"));
        #[cfg(target_os = "linux")]
        {
            if video { n.action("video", "Answer"); }
            n.action("audio", if video { "Answer audio only" } else { "Answer" }).action("decline", "Decline").action("default", "Open");
            n.urgency(notify_rust::Urgency::Critical);
            if let Ok(h) = n.show() {
                let mine = h.id();
                VCALL_ID.store(mine, Ordering::SeqCst);
                let room = v["room"].as_str().unwrap_or("").to_string();
                h.wait_for_action(|a| {
                    if VCALL_ID.load(Ordering::SeqCst) != mine && a != "default" { return }
                    crate::show(&app);
                    // The window takes it from here, so the camera starts where the user can see it.
                    if a == "video" || a == "audio" || a == "decline" {
                        let _ = app.emit("hub", json!({"t":"vcall.answer.ui","room":room,"how":a}));
                    }
                });
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (n.show(), app);
        }
    });
}

fn call(app: &AppHandle, hub: &Arc<Hub>, v: &Value, mute: bool) {
    let who = ["name", "number"].iter().filter_map(|k| v[*k].as_str()).find(|s| !s.is_empty()).unwrap_or("Unknown number").to_string();
    let (app, hub, state) = (app.clone(), hub.clone(), v["state"].as_str().unwrap_or("").to_string());
    let v_controls = v["controls"] != false;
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
                // A call ending is not a new alert, so it never rings again.
                sound(&mut n, alert_sound(true, "ended"));
                let _ = n.summary(if state == "active" { "Call answered" } else { "Call ended" }).timeout(3000).show();
            }
            return;
        }
        n.summary("Incoming call").body(&plain(&who)).timeout(0);
        sound(&mut n, alert_sound(mute, "ringing"));
        #[cfg(target_os = "linux")]
        {
            // Answering here needs Bluetooth calls from the phone and its in-call controls; otherwise
            // the button is left out, and the app's incoming-call screen says why.
            let here = v_controls && crate::callaudio::devices()["phone"] == true;
            if here { n.action("computer", "Answer on computer"); }
            // Some desktops show only the first three buttons, so Decline comes before the speaker.
            n.action("phone", "Answer on phone").action("decline", "Decline").action("speaker", "Answer on phone speaker").action("default", "Open");
            n.urgency(notify_rust::Urgency::Critical);
            if id != 0 {
                n.id(id);
            }
            if let Ok(h) = n.show() {
                let mine = h.id();
                CALL_ID.store(mine, Ordering::SeqCst);
                h.wait_for_action(|a| match a {
                    // The desktop keeps old notifications with their buttons. Once this call stopped
                    // ringing (the id is cleared then), its buttons do nothing.
                    "computer" | "phone" | "speaker" | "decline" if CALL_ID.load(Ordering::SeqCst) != mine => {
                        crate::step("ignored a button on an old call notification");
                    }
                    "computer" | "phone" | "speaker" => {
                        crate::answer(&hub, a);
                    }
                    "decline" => {
                        crate::step("declined from the notification");
                        hub.request(json!({"t":"call.action","action":"decline"}));
                    }
                    "default" => crate::show(&app),
                    _ => {}
                });
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (n.show(), app, hub, v_controls);
        }
    });
}

/// Freedesktop sound name for this alert. `None` stays quiet.
/// This desktop plays a sound only when the notification names one.
pub fn alert_sound(mute: bool, kind: &str) -> Option<&'static str> {
    if mute {
        return None;
    }
    match kind {
        "message" => Some("message-new-instant"),
        "ringing" => Some("phone-incoming-call"),
        _ => None,
    }
}

fn sound(n: &mut Notification, name: Option<&str>) {
    // GNOME ignores suppress-sound when a sound name is also set, so silence means no name.
    #[cfg(all(unix, not(target_os = "macos")))]
    match name {
        Some(name) => { n.hint(notify_rust::Hint::SoundName(name.to_owned())); }
        None => { n.hint(notify_rust::Hint::SuppressSound(true)); }
    }
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    { let _ = (n, name); }
}

static SHARE_ID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// While this computer shares its screen: a notification that stays, with Stop sharing. Linux only.
pub fn sharing(app: &AppHandle, on: bool) {
    #[cfg(target_os = "linux")]
    if crate::video::cmds::selftest().is_none() {
        let app = app.clone();
        std::thread::spawn(move || {
            let mut n = Notification::new();
            n.appname("Tether Link").icon("tether-link");
            let id = SHARE_ID.swap(0, Ordering::SeqCst);
            if !on {
                if id != 0 {
                    n.id(id);
                    let _ = n.summary("You stopped sharing your screen").timeout(2000).show();
                }
                return;
            }
            n.summary("You are sharing your screen").body("The other person in the call can see it.").timeout(0)
                .hint(notify_rust::Hint::Resident(true)).action("stop", "Stop sharing").action("default", "Open");
            if let Ok(h) = n.show() {
                let mine = h.id();
                SHARE_ID.store(mine, Ordering::SeqCst);
                h.wait_for_action(|a| {
                    if SHARE_ID.load(Ordering::SeqCst) != mine { return }
                    if a == "stop" { let _ = app.emit("hub", json!({"t":"vcall.share.stop"})); } else { crate::show(&app); }
                });
            }
        });
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (app, on);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mute_keeps_every_alert_quiet() {
        assert_eq!(alert_sound(true, "message"), None);
        assert_eq!(alert_sound(true, "ringing"), None);
    }

    #[test]
    fn sounds_match_the_kind_of_alert() {
        assert_eq!(alert_sound(false, "message"), Some("message-new-instant"));
        assert_eq!(alert_sound(false, "ringing"), Some("phone-incoming-call"));
        assert_eq!(alert_sound(false, "ended"), None);
    }
}
