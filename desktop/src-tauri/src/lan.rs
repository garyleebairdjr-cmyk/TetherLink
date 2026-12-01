//! Wi-Fi listener and mDNS announcement.
use mdns_sd::{ServiceDaemon, ServiceInfo};
use std::{net::IpAddr, sync::Arc};
use tetherlink_core::{hub::{Hub, DEFAULT_PORT}, pairing};
use tokio::net::TcpListener;

/// Uses the default port, or any free one if it is taken.
pub async fn bind() -> std::io::Result<TcpListener> {
    match TcpListener::bind(("0.0.0.0", DEFAULT_PORT)).await {
        Ok(l) => Ok(l),
        Err(_) => TcpListener::bind(("0.0.0.0", 0)).await,
    }
}

pub fn addresses(port: u16) -> Vec<String> {
    let mut v: Vec<_> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        // Container and VM bridges are not reachable from a phone.
        .filter(|i| !i.is_loopback() && !["docker", "br-", "veth", "virbr", "vmnet", "lxc"].iter().any(|p| i.name.starts_with(p)))
        .filter_map(|i| match i.ip() { IpAddr::V4(a) if !a.is_link_local() => Some(format!("{a}:{port}")), _ => None })
        .collect();
    v.truncate(6);
    v
}

pub fn announce(port: u16) -> Option<ServiceDaemon> {
    let d = ServiceDaemon::new().ok()?;
    // A random name each start: nothing identifying is broadcast.
    let id = pairing::b64(&pairing::random32()[..9]).replace(['-', '_'], "x").to_lowercase();
    let s = ServiceInfo::new("_tetherlink._tcp.local.", &id, &format!("{id}.local."), "", port, None::<std::collections::HashMap<String, String>>)
        .ok()?
        .enable_addr_auto();
    d.register(s).ok()?;
    Some(d)
}

pub async fn run(hub: Arc<Hub>, l: TcpListener) {
    loop {
        match l.accept().await {
            Ok((s, _)) => {
                let _ = s.set_nodelay(true);
                let hub = hub.clone();
                tokio::spawn(async move {
                    if let Err(e) = hub.serve(s, "wifi").await {
                        eprintln!("connection ended: {e}");
                    }
                });
            }
            Err(_) => tokio::time::sleep(std::time::Duration::from_millis(500)).await,
        }
    }
}
