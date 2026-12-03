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
                         [--sfu --sfu-secret-file FILE [--sfu-udp ADDRESS:PORT] [--sfu-public IP[:PORT]]]

  --listen   where to accept clients (default 0.0.0.0:47300, TCP)
  --key-dir  keep the server's key in DIR (device.key, device.crt; created if missing, mode 0600).
             Without it, a new key is made at every start and clients must be given the new
             fingerprint each time.
  --name     the host name or address clients use, only for the line printed at start
  --stats    every MINUTES, print counts of connections and messages (no addresses, no keys)

Group-call server (optional, for calls of more than 4 people):
  --sfu              also forward group-call media (end-to-end encrypted frames only)
  --sfu-secret-file  a file holding the secret hosts make join tokens with (at least 16
                     characters; keep it outside any repository, readable only by this user)
  --sfu-udp          the UDP port for media (default 0.0.0.0:47400)
  --sfu-public       the address clients reach that UDP port at, when it is not the bound one

Clients put the printed address, HOST:PORT/FINGERPRINT, in Settings > Connection >
\"Video calls and the internet\" > Signaling server.
";

#[tokio::main]
async fn main() {
    let mut listen = format!("0.0.0.0:{DEFAULT_SIGNAL_PORT}");
    let (mut key_dir, mut name, mut stats): (Option<PathBuf>, Option<String>, u64) = (None, None, 0);
    let (mut sfu, mut sfu_secret, mut sfu_udp, mut sfu_public): (bool, Option<PathBuf>, String, Option<String>) = (false, None, "0.0.0.0:47400".into(), None);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut val = || args.next().unwrap_or_else(|| { eprintln!("{a} needs a value\n\n{HELP}"); exit(2) });
        match a.as_str() {
            "--listen" => listen = val(),
            "--key-dir" => key_dir = Some(val().into()),
            "--name" => name = Some(val()),
            "--sfu" => sfu = true,
            "--sfu-secret-file" => sfu_secret = Some(val().into()),
            "--sfu-udp" => sfu_udp = val(),
            "--sfu-public" => sfu_public = Some(val()),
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
    let sfu = if sfu {
        let path = sfu_secret.unwrap_or_else(|| { eprintln!("--sfu needs --sfu-secret-file\n\n{HELP}"); exit(2) });
        let secret = std::fs::read_to_string(&path).unwrap_or_else(|e| { eprintln!("cannot read the SFU secret file: {e}"); exit(1) });
        let secret = secret.trim().as_bytes().to_vec();
        if secret.len() < 16 || secret.starts_with(b"CHANGE_ME") { eprintln!("the SFU secret must be at least 16 characters and not the placeholder"); exit(1) }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if std::fs::metadata(&path).map(|m| m.permissions().mode() & 0o077 != 0).unwrap_or(false) {
                eprintln!("warning: the SFU secret file can be read by other users; chmod 600 it");
            }
        }
        let public = sfu_public.map(|p| p.parse::<std::net::SocketAddr>().or_else(|_| p.parse::<std::net::IpAddr>().map(|ip| std::net::SocketAddr::new(ip, 0))))
            .transpose().unwrap_or_else(|_| { eprintln!("--sfu-public takes an IP address, with an optional :port"); exit(2) });
        let s = tetherlink_signal::sfu::Sfu::start(&sfu_udp, public, secret).unwrap_or_else(|e| { eprintln!("cannot use UDP {sfu_udp}: {e}"); exit(1) });
        if s.addr.ip().is_unspecified() { eprintln!("warning: give --sfu-public the address clients reach this machine at"); }
        *server.sfu.lock().unwrap() = Some(s.clone());
        Some(s)
    } else { None };
    let port = l.local_addr().map(|a| a.port()).unwrap_or(DEFAULT_SIGNAL_PORT);
    // No address in the log, not even our own: only the port.
    println!("tetherlink-signal {} listening on TCP port {port}", env!("CARGO_PKG_VERSION"));
    println!("Address for clients: {}:{port}/{}", name.as_deref().unwrap_or("HOST"), b64(&server.fingerprint()));
    if let Some(s) = &sfu {
        println!("Group-call server: media on UDP port {} (at most {} people per call)", s.addr.port(), tetherlink_signal::sfu::SEATS);
    }
    if key_dir.is_none() {
        println!("(a new key for this run only; use --key-dir to keep it)");
    }
    if stats > 0 {
        let s = server.clone();
        let sfu_counts = sfu.as_ref().map(|x| x.counters.clone());
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(stats * 60)).await;
                let c = &s.counters;
                println!("stats: {} connected, {} rooms; since start {} connections, {} messages relayed, {} refused, {} slowed down",
                    s.clients(), s.rooms(), c.connections.load(Ordering::Relaxed), c.relayed.load(Ordering::Relaxed),
                    c.refused.load(Ordering::Relaxed), c.limited.load(Ordering::Relaxed));
                if let Some(f) = &sfu_counts {
                    println!("group calls: {} joins, {} frames forwarded, {} joins refused", f.joined.load(Ordering::Relaxed), f.frames.load(Ordering::Relaxed), f.refused.load(Ordering::Relaxed));
                }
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
