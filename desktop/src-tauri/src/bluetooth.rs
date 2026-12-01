//! Bluetooth RFCOMM listener (Linux). Pair the phone in the system's Bluetooth settings first.
use bluer::rfcomm::{Profile, ReqError, Role};
use futures_util::StreamExt;
use std::{sync::Arc, time::Duration};
use tetherlink_core::hub::{Hub, BT_UUID};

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
