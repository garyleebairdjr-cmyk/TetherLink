//! Bluetooth RFCOMM listener (Linux). Pair the phone in the system's Bluetooth settings first.
use bluer::rfcomm::{Profile, ReqError, Role};
use futures_util::StreamExt;
use serde_json::{json, Value};
use std::{sync::{Arc, Mutex}, time::Duration};
use tauri::{AppHandle, Emitter, Manager};
use tetherlink_core::hub::{Hub, BT_UUID};
use tokio::sync::oneshot;

pub async fn run(hub: Arc<Hub>) {
    loop {
        if let Err(e) = listen(&hub).await {
            eprintln!("bluetooth unavailable: {e}");
        }
        tokio::time::sleep(Duration::from_secs(60)).await;
    }
}

async fn listen(hub: &Arc<Hub>) -> bluer::Result<()> {
    let session = bluer::Session::new().await?;
    let profile = Profile {
        uuid: bluer::Uuid::from_u128(BT_UUID),
        name: Some("Tether Link".into()),
        role: Some(Role::Server),
        channel: Some(0),
        require_authentication: Some(true),
        require_authorization: Some(false),
        auto_connect: Some(false),
        ..Default::default()
    };
    let mut handle = session.register_profile(profile).await?;
    while let Some(req) = handle.next().await {
        // Only devices the user paired at the system level; TLS then proves which phone it is.
        let known = match session.default_adapter().await {
            Ok(a) => match a.device(req.device()) { Ok(d) => d.is_paired().await.unwrap_or(false), Err(_) => false },
            Err(_) => false,
        };
        if !known {
            req.reject(ReqError::Rejected);
            continue;
        }
        if let Ok(stream) = req.accept() {
            let hub = hub.clone();
            tokio::spawn(async move {
                if let Err(e) = hub.serve(stream, "bluetooth").await {
                    eprintln!("bluetooth connection ended: {e}");
                }
            });
        }
    }
    Ok(())
}

// ---- pairing from inside the app ----
/// While pairing mode is on, this holds what ends it and the question on screen.
#[derive(Default)]
pub struct Pairing {
    stop: Mutex<Option<oneshot::Sender<()>>>,
    answer: Mutex<Option<oneshot::Sender<bool>>>,
}
fn held<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
impl Pairing {
    pub fn stop(&self) {
        held(&self.stop).take();
        held(&self.answer).take();
    }
    pub fn answer(&self, yes: bool) {
        if let Some(tx) = held(&self.answer).take() {
            let _ = tx.send(yes);
        }
    }
}

const WINDOW: Duration = Duration::from_secs(120);

/// This computer's Bluetooth address, turning Bluetooth on if needed.
pub async fn address() -> Result<String, String> {
    let none = |_| "No Bluetooth adapter was found".to_string();
    let a = bluer::Session::new().await.map_err(none)?.default_adapter().await.map_err(none)?;
    if !a.is_powered().await.unwrap_or(false) {
        a.set_powered(true).await.map_err(|_| "Bluetooth is off and could not be turned on".to_string())?;
    }
    a.address().await.map(|x| x.to_string()).map_err(|e| e.to_string())
}

/// Accepts Bluetooth pairing for two minutes. Every request needs the user to confirm the code.
pub fn start(app: AppHandle) {
    let (tx, rx) = oneshot::channel();
    let state = app.state::<Pairing>();
    state.stop();
    *held(&state.stop) = Some(tx);
    tauri::async_runtime::spawn(async move {
        let say = |v: Value| { let _ = app.emit("hub", v); };
        let end = tokio::select! {
            r = window(app.clone()) => r,
            _ = rx => Ok(()),
            _ = tokio::time::sleep(WINDOW) => Ok(()),
        };
        held(&app.state::<Pairing>().answer).take();
        say(json!({"t":"bt.ended","error":end.err().unwrap_or_default()}));
    });
}

/// Puts the adapter back as it was, however pairing mode ends.
struct Restore(bluer::Adapter, bool, bool);
impl Drop for Restore {
    fn drop(&mut self) {
        let (a, d, p) = (self.0.clone(), self.1, self.2);
        tauri::async_runtime::spawn(async move {
            let _ = a.set_discoverable(d).await;
            let _ = a.set_pairable(p).await;
        });
    }
}

async fn window(app: AppHandle) -> Result<(), String> {
    let e = |x: bluer::Error| x.to_string();
    let session = bluer::Session::new().await.map_err(e)?;
    let a = session.default_adapter().await.map_err(|_| "No Bluetooth adapter was found".to_string())?;
    let _restore = Restore(a.clone(), a.is_discoverable().await.unwrap_or(false), a.is_pairable().await.unwrap_or(false));
    let (ask, own) = (app.clone(), a.clone());
    let agent = bluer::agent::Agent {
        request_default: true,
        request_confirmation: Some(Box::new(move |r| {
            let (app, a) = (ask.clone(), own.clone());
            Box::pin(async move {
                let dev = a.device(r.device).map_err(|_| bluer::agent::ReqError::Rejected)?;
                let name: String = dev.alias().await.unwrap_or_default().chars().filter(|c| !c.is_control()).take(60).collect();
                let (tx, rx) = oneshot::channel();
                *held(&app.state::<Pairing>().answer) = Some(tx);
                let _ = app.emit("hub", json!({"t":"bt.code","name":name,"code":format!("{:06}", r.passkey)}));
                if !matches!(rx.await, Ok(true)) {
                    return Err(bluer::agent::ReqError::Rejected);
                }
                // Bonding finishes just after this returns.
                tauri::async_runtime::spawn(async move {
                    for _ in 0..40 {
                        tokio::time::sleep(Duration::from_millis(250)).await;
                        if dev.is_paired().await.unwrap_or(false) {
                            let _ = dev.set_trusted(true).await;
                            let _ = app.emit("hub", json!({"t":"bt.paired","name":name}));
                            app.state::<Pairing>().stop();
                            return;
                        }
                    }
                });
                Ok(())
            })
        })),
        // Pairing without a code to compare is refused.
        ..Default::default()
    };
    let _agent = session.register_agent(agent).await.map_err(e)?;
    a.set_pairable(true).await.map_err(e)?;
    a.set_discoverable_timeout(WINDOW.as_secs() as u32).await.map_err(e)?;
    a.set_discoverable(true).await.map_err(e)?;
    let _ = app.emit("hub", json!({"t":"bt.waiting"}));
    std::future::pending().await
}
