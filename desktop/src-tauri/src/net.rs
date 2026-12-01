//! Starts and restarts the listeners whenever the settings change.
use crate::{config::Config, lan, Settings, PORT};
use serde_json::json;
use std::sync::{atomic::Ordering, Arc};
use tauri::{AppHandle, Emitter, Manager};
use tetherlink_core::hub::Hub;
use tokio::sync::watch;

pub async fn run(app: AppHandle, hub: Arc<Hub>, rx: watch::Receiver<Config>) {
    tokio::join!(wifi(app, hub.clone(), rx.clone()), bluetooth(hub, rx));
}

async fn wifi(app: AppHandle, hub: Arc<Hub>, mut rx: watch::Receiver<Config>) {
    loop {
        let (on, port) = { let c = rx.borrow_and_update(); (c.wifi, c.port) };
        let mut error = String::new();
        let mut live = None;
        if on {
            match lan::bind(port).await {
                Ok(l) => live = Some((l, lan::announce(port))),
                Err(x) => error = x,
            }
        } else {
            hub.disconnect("wifi");
        }
        PORT.store(if live.is_some() { port } else { 0 }, Ordering::SeqCst);
        *app.state::<Settings>().net_error.lock().unwrap_or_else(|x| x.into_inner()) = error.clone();
        let _ = app.emit("hub", json!({"t":"net"}));
        let changed = async {
            while rx.changed().await.is_ok() {
                let c = rx.borrow_and_update();
                if (c.wifi, c.port) != (on, port) { return }
            }
            std::future::pending::<()>().await
        };
        match live {
            Some((l, mdns)) => {
                tokio::select! { _ = lan::run(hub.clone(), l) => {}, _ = changed => {} }
                if let Some(d) = mdns { let _ = d.shutdown(); }
            }
            // The port may become free again.
            None if on => tokio::select! { _ = tokio::time::sleep(std::time::Duration::from_secs(20)) => {}, _ = changed => {} },
            None => changed.await,
        }
    }
}

#[cfg(target_os = "linux")]
async fn bluetooth(hub: Arc<Hub>, mut rx: watch::Receiver<Config>) {
    loop {
        let on = rx.borrow_and_update().bluetooth;
        let changed = async {
            while rx.changed().await.is_ok() {
                if rx.borrow_and_update().bluetooth != on { return }
            }
            std::future::pending::<()>().await
        };
        if on {
            tokio::select! { _ = crate::bluetooth::run(hub.clone()) => {}, _ = changed => {} }
        } else {
            hub.disconnect("bluetooth");
            changed.await;
        }
    }
}
#[cfg(not(target_os = "linux"))]
async fn bluetooth(_: Arc<Hub>, _: watch::Receiver<Config>) {}
