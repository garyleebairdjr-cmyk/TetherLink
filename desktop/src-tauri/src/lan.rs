//! Wi-Fi listener and mDNS announcement.
use mdns_sd::{ServiceDaemon, ServiceInfo};
use std::{net::IpAddr, sync::Arc};
use tetherlink_core::{hub::Hub, pairing};
use tokio::net::TcpListener;

pub async fn bind(port: u16) -> Result<TcpListener, String> {
    TcpListener::bind(("0.0.0.0", port)).await.map_err(|e| match e.kind() {
        std::io::ErrorKind::AddrInUse => format!("Port {port} is used by another program. Choose a different port."),
        std::io::ErrorKind::PermissionDenied => format!("This system does not allow Tether Link to use port {port}. Choose a different port."),
        _ => format!("Could not listen on port {port}: {e}"),
    })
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
    announce_as("_tetherlink._tcp.local.", port)
}
/// Video-call contacts announce themselves only while their pairing window is open.
pub const PEER_SERVICE: &str = "_tetherlink-peer._tcp.local.";
pub fn announce_as(ty: &str, port: u16) -> Option<ServiceDaemon> {
    let d = ServiceDaemon::new().ok()?;
    // A random name each start: nothing identifying is broadcast.
    let id = pairing::b64(&pairing::random32()[..9]).replace(['-', '_'], "x").to_lowercase();
    let s = ServiceInfo::new(ty, &id, &format!("{id}.local."), "", port, None::<std::collections::HashMap<String, String>>)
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

/// Addresses of Tether Link installs nearby with their pairing window open, found for `secs`.
pub async fn browse_peers(secs: u64) -> Vec<String> {
    let Ok(d) = ServiceDaemon::new() else { return vec![] };
    let Ok(rx) = d.browse(PEER_SERVICE) else { return vec![] };
    let mut found = Vec::new();
    let end = tokio::time::Instant::now() + std::time::Duration::from_secs(secs);
    while let Ok(Ok(ev)) = tokio::time::timeout_at(end, rx.recv_async()).await {
        if let mdns_sd::ServiceEvent::ServiceResolved(info) = ev {
            for ip in info.get_addresses_v4() {
                let a = format!("{ip}:{}", info.get_port());
                if !found.contains(&a) { found.push(a); }
            }
        }
    }
    let _ = d.shutdown();
    found
}
