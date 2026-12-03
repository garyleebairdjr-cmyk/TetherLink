//! tetherlink-signal: passes video-call setup between Tether Link installs that cannot reach each
//! other directly. It cannot read or change call setup (signed and encrypted end to end), keeps
//! nothing on disk except its own key if you ask it to, and never logs IP addresses.
//! See docs/VIDEO_SELFHOST.md.
use std::{path::PathBuf, process::exit, sync::atomic::Ordering, time::Duration};
use tetherlink_core::{
    identity::Identity,
    pairing::b64,
    signal::{Server, ServerOptions, DEFAULT_SIGNAL_PORT},
};

const HELP: &str = "tetherlink-signal: optional signaling server for Tether Link video calls

Usage: tetherlink-signal [--listen ADDRESS:PORT] [--key-dir DIR] [--name HOST] [--stats MINUTES]

  --listen   where to accept clients (default 0.0.0.0:47300, TCP)
  --key-dir  keep the server's key in DIR (device.key, device.crt; created if missing, mode 0600).
             Without it, a new key is made at every start and clients must be given the new
             fingerprint each time.
  --name     the host name or address clients use, only for the line printed at start
  --stats    every MINUTES, print counts of connections and messages (no addresses, no keys)

Clients put the printed address, HOST:PORT/FINGERPRINT, in Settings > Connection >
\"Video calls and the internet\" > Signaling server.
";

#[tokio::main]
async fn main() {
    let mut listen = format!("0.0.0.0:{DEFAULT_SIGNAL_PORT}");
    let (mut key_dir, mut name, mut stats): (Option<PathBuf>, Option<String>, u64) = (None, None, 0);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut val = || args.next().unwrap_or_else(|| { eprintln!("{a} needs a value\n\n{HELP}"); exit(2) });
        match a.as_str() {
            "--listen" => listen = val(),
            "--key-dir" => key_dir = Some(val().into()),
            "--name" => name = Some(val()),
            "--stats" => stats = val().parse().unwrap_or_else(|_| { eprintln!("--stats takes minutes"); exit(2) }),
            "-h" | "--help" => { print!("{HELP}"); return }
            _ => { eprintln!("unknown option {a}\n\n{HELP}"); exit(2) }
        }
    }
    let id = match &key_dir {
        Some(d) => Identity::load_or_create(d),
        None => Identity::generate(),
    }
    .unwrap_or_else(|e| { eprintln!("could not load or make the server key: {e}"); exit(1) });
    let l = tokio::net::TcpListener::bind(&listen).await.unwrap_or_else(|e| { eprintln!("cannot listen on {listen}: {e}"); exit(1) });
    let server = Server::new(id, ServerOptions::default());
    let port = l.local_addr().map(|a| a.port()).unwrap_or(DEFAULT_SIGNAL_PORT);
    // No address in the log, not even our own: only the port.
    println!("tetherlink-signal {} listening on TCP port {port}", env!("CARGO_PKG_VERSION"));
    println!("Address for clients: {}:{port}/{}", name.as_deref().unwrap_or("HOST"), b64(&server.fingerprint()));
    if key_dir.is_none() {
        println!("(a new key for this run only; use --key-dir to keep it)");
    }
    if stats > 0 {
        let s = server.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(stats * 60)).await;
                let c = &s.counters;
                println!("stats: {} connected, {} rooms; since start {} connections, {} messages relayed, {} refused, {} slowed down",
                    s.clients(), s.rooms(), c.connections.load(Ordering::Relaxed), c.relayed.load(Ordering::Relaxed),
                    c.refused.load(Ordering::Relaxed), c.limited.load(Ordering::Relaxed));
            }
        });
    }
    tokio::select! {
        _ = server.clone().run(l) => {}
        _ = tokio::signal::ctrl_c() => {}
        _ = async { if let Ok(mut t) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) { t.recv().await; } else { std::future::pending::<()>().await } } => {}
    }
    let c = &server.counters;
    println!("stopped after {} connections and {} messages relayed ({} refused, {} slowed down)",
        c.connections.load(Ordering::Relaxed), c.relayed.load(Ordering::Relaxed), c.refused.load(Ordering::Relaxed), c.limited.load(Ordering::Relaxed));
}
