//! Bluetooth RFCOMM listener (Linux). Pair the phone in the system's Bluetooth settings first.
use bluer::rfcomm::{Profile, ReqError, Role};
use futures_util::StreamExt;
use serde_json::{json, Value};
use std::{sync::{atomic::{AtomicBool, AtomicU64, Ordering}, Arc, Mutex}, time::Duration};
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
    /// A phone the user picked from the list.
    pick: Mutex<Option<tokio::sync::mpsc::Sender<bluer::Address>>>,
}
fn held<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
impl Pairing {
    pub fn stop(&self) {
        held(&self.stop).take();
        held(&self.answer).take();
        held(&self.pick).take();
    }
    pub fn pick(&self, addr: &str) -> Result<(), String> {
        let a = addr.parse().map_err(|_| "That device cannot be used".to_string())?;
        let tx = held(&self.pick).clone().ok_or("Bluetooth pairing is no longer on. Start it again.")?;
        tx.try_send(a).map_err(|_| "Already connecting".to_string())
    }
    pub fn answer(&self, yes: bool) {
        if let Some(tx) = held(&self.answer).take() {
            let _ = tx.send(yes);
        }
    }
}

static GEN: AtomicU64 = AtomicU64::new(0);
const WINDOW: Duration = Duration::from_secs(180);

/// This computer's Bluetooth address, turning Bluetooth on if needed.
pub async fn address() -> Result<String, String> {
    let none = |_| "No Bluetooth adapter was found".to_string();
    let a = bluer::Session::new().await.map_err(none)?.default_adapter().await.map_err(none)?;
    if !a.is_powered().await.unwrap_or(false) {
        a.set_powered(true).await.map_err(|_| "Bluetooth is off and could not be turned on".to_string())?;
    }
    a.address().await.map(|x| x.to_string()).map_err(|e| e.to_string())
}

/// Adapter state for the setup guide.
pub async fn state() -> Value {
    let Ok(s) = bluer::Session::new().await else { return json!({"adapter": false, "on": false, "name": ""}) };
    let Ok(a) = s.default_adapter().await else { return json!({"adapter": false, "on": false, "name": ""}) };
    json!({"adapter": true, "on": a.is_powered().await.unwrap_or(false), "name": a.alias().await.unwrap_or_default(), "addr": a.address().await.map(|x| x.to_string()).unwrap_or_default()})
}

/// Accepts Bluetooth pairing for a few minutes. Every request needs the user to confirm the code.
/// `look` also searches for phones; searching is left out while a phone is connecting.
pub fn start(app: AppHandle, look: bool) {
    let gen = GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let (tx, rx) = oneshot::channel();
    let state = app.state::<Pairing>();
    state.stop();
    *held(&state.stop) = Some(tx);
    let (ptx, prx) = tokio::sync::mpsc::channel(1);
    *held(&state.pick) = Some(ptx);
    tauri::async_runtime::spawn(async move {
        let say = |v: Value| { let _ = app.emit("hub", v); };
        let end = tokio::select! {
            r = window(app.clone(), prx, look) => r,
            _ = rx => Ok(()),
            _ = tokio::time::sleep(WINDOW) => Ok(()),
        };
        if GEN.load(Ordering::SeqCst) != gen {
            return; // replaced by a newer pairing mode
        }
        app.state::<Pairing>().stop();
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

async fn window(app: AppHandle, mut picks: tokio::sync::mpsc::Receiver<bluer::Address>, look: bool) -> Result<(), String> {
    let e = |x: bluer::Error| x.to_string();
    // Let an earlier pairing mode finish restoring the adapter first.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let session = bluer::Session::new().await.map_err(e)?;
    let a = session.default_adapter().await.map_err(|_| "No Bluetooth adapter was found".to_string())?;
    let _restore = Restore(a.clone(), a.is_discoverable().await.unwrap_or(false), a.is_pairable().await.unwrap_or(false));
    // True while this computer runs the pairing. Only its own call knows when that is finished;
    // "paired" turns true earlier, and stopping then would cancel it and lose the key.
    let ours = Arc::new(AtomicBool::new(false));
    let (ask, own, busy) = (app.clone(), a.clone(), ours.clone());
    let agent = bluer::agent::Agent {
        request_default: true,
        request_confirmation: Some(Box::new(move |r| {
            let (app, a, busy) = (ask.clone(), own.clone(), busy.clone());
            Box::pin(async move {
                let dev = a.device(r.device).map_err(|_| bluer::agent::ReqError::Rejected)?;
                let name: String = dev.alias().await.unwrap_or_default().chars().filter(|c| !c.is_control()).take(60).collect();
                let (tx, rx) = oneshot::channel();
                *held(&app.state::<Pairing>().answer) = Some(tx);
                let _ = app.emit("hub", json!({"t":"bt.code","name":name,"code":format!("{:06}", r.passkey)}));
                if !matches!(rx.await, Ok(true)) {
                    return Err(bluer::agent::ReqError::Rejected);
                }
                if busy.load(Ordering::SeqCst) {
                    return Ok(());
                }
                // Started by the phone: wait until it has also finished reading our services.
                tauri::async_runtime::spawn(async move {
                    for _ in 0..40 {
                        tokio::time::sleep(Duration::from_millis(250)).await;
                        if dev.is_paired().await.unwrap_or(false) {
                            tokio::time::sleep(Duration::from_secs(4)).await;
                            if dev.is_paired().await.unwrap_or(false) {
                                bonded(&app, &dev).await;
                            }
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
    loop {
        // Look for phones until the user picks one; searching would slow pairing down.
        let addr = tokio::select! {
            a = picks.recv() => match a { Some(a) => a, None => return std::future::pending().await },
            x = search(&app, &a), if look => { x?; continue }
        };
        let dev = a.device(addr).map_err(e)?;
        let name = label(&dev).await;
        if !dev.is_paired().await.unwrap_or(false) {
            let _ = app.emit("hub", json!({"t":"bt.connecting","name":name}));
            ours.store(true, Ordering::SeqCst);
            let done = dev.pair().await;
            ours.store(false, Ordering::SeqCst);
            if let Err(x) = done {
                let why = match x.kind {
                    bluer::ErrorKind::AuthenticationCanceled | bluer::ErrorKind::AuthenticationRejected | bluer::ErrorKind::AuthenticationFailed => "the code was not confirmed on both devices".to_string(),
                    bluer::ErrorKind::AuthenticationTimeout => "nobody confirmed the code in time".into(),
                    bluer::ErrorKind::ConnectionAttemptFailed => "the phone did not answer. Keep its Bluetooth settings page open".into(),
                    _ => x.message,
                };
                let _ = app.emit("hub", json!({"t":"bt.failed","error":format!("{name} was not paired: {why}.")}));
                continue;
            }
        }
        bonded(&app, &dev).await;
    }
}

async fn label(d: &bluer::Device) -> String {
    d.alias().await.unwrap_or_default().chars().filter(|c| !c.is_control()).take(60).collect()
}
/// Removes a pairing from this computer, for when the two sides no longer agree.
pub async fn forget(addr: &str) -> Result<(), String> {
    let e = |x: bluer::Error| x.message;
    let addr = addr.parse().map_err(|_| "That device cannot be used".to_string())?;
    let a = bluer::Session::new().await.map_err(e)?.default_adapter().await.map_err(e)?;
    a.remove_device(addr).await.map_err(e)
}
async fn bonded(app: &AppHandle, d: &bluer::Device) {
    let _ = d.set_trusted(true).await;
    let _ = app.emit("hub", json!({"t":"bt.paired","name":label(d).await}));
}
/// Lists phones: the ones already paired and the ones nearby that can be seen right now.
async fn search(app: &AppHandle, a: &bluer::Adapter) -> Result<(), String> {
    let mut found = a.discover_devices().await.map_err(|e| e.to_string())?;
    let mut shown = Value::Null;
    loop {
        let tick = tokio::time::sleep(Duration::from_millis(1200));
        tokio::pin!(tick);
        loop {
            tokio::select! { _ = &mut tick => break, x = found.next() => if x.is_none() { tick.as_mut().await; break } }
        }
        let mut list = vec![];
        for addr in a.device_addresses().await.unwrap_or_default() {
            let Ok(d) = a.device(addr) else { continue };
            let class = d.class().await.ok().flatten().unwrap_or(0);
            let phone = (class >> 8) & 0x1f == 2 || d.icon().await.ok().flatten().as_deref() == Some("phone");
            let paired = d.is_paired().await.unwrap_or(false);
            // BlueZ remembers devices for a while; a signal reading means it is here now.
            let here = d.rssi().await.ok().flatten().is_some();
            if phone && (paired || here) {
                list.push(json!({"addr":addr.to_string(),"name":label(&d).await,"paired":paired}));
            }
        }
        list.sort_by_key(|d| (d["paired"] != true, d["name"].as_str().unwrap_or("").to_lowercase()));
        let now = Value::from(list);
        if now != shown {
            let _ = app.emit("hub", json!({"t":"bt.devices","devices":now}));
            shown = now;
        }
    }
}
