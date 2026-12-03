//! The optional, self-hostable signaling server for video calls, and the client side of it.
//! See docs/PROTOCOL.md ("Signaling server") and docs/VIDEO_SELFHOST.md.
//!
//! The server only passes call-setup messages between two Tether Link installs that cannot reach
//! each other directly. Each client proves its identity key with a TLS client certificate; the
//! server learns the key's fingerprint and nothing else about who it is. Messages are the same
//! `vc.hello`, `vc.hello2` and `vc.env` that go over a direct connection: signed by their sender
//! and (`vc.env`) encrypted end to end, so the server can neither read call setup nor forge it.
//! It keeps everything in memory, caps each message at 64 KiB, limits how fast each client may
//! send, forgets idle rooms, and never logs or stores IP addresses.
use crate::{
    frame,
    identity::{fingerprint, Fingerprint, Identity},
    pairing::{b64, unb64_32},
    proto, tls, Result,
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{atomic::{AtomicU64, Ordering}, Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::{TcpListener, TcpStream},
    sync::mpsc,
    time::timeout,
};
use tokio_rustls::{TlsAcceptor, TlsConnector};

pub const DEFAULT_SIGNAL_PORT: u16 = 47300;
/// The largest message a client may send through the server.
pub const MAX_MESSAGE: usize = 64 * 1024;
/// Only call setup goes through the server (with knocks to join a group call).
const RELAYED: [&str; 5] = ["vc.hello", "vc.hello2", "vc.env", "vc.knock", "vc.knock2"];

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Where a signaling server is and which certificate it must show: `host:port/FINGERPRINT`, the
/// line the server prints when it starts. The fingerprint is base64url of SHA-256 of its
/// certificate, so a server name alone (or a certificate authority) is never trusted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignalUrl {
    pub addr: String,
    pub fp: Fingerprint,
}
impl SignalUrl {
    pub fn parse(s: &str) -> Result<Self> {
        let s = s.trim().trim_start_matches("tls://").trim_start_matches("tetherlink-signal://");
        let (addr, fp) = s.rsplit_once('/').ok_or_else(|| proto("The address must end with /, then the server's fingerprint (shown when it starts)."))?;
        let fp = unb64_32(fp.trim()).map_err(|_| proto("The server's fingerprint after / is not valid."))?;
        let addr = addr.trim();
        if addr.is_empty() || addr.contains(char::is_whitespace) {
            return Err(proto("The server address is empty."));
        }
        let addr = if addr.rsplit_once(':').is_some_and(|(_, p)| p.parse::<u16>().is_ok()) && !addr.ends_with(']') {
            addr.to_string()
        } else {
            format!("{addr}:{DEFAULT_SIGNAL_PORT}")
        };
        Ok(Self { addr, fp })
    }
}
impl std::fmt::Display for SignalUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.addr, b64(&self.fp))
    }
}

/// Opens a connection to a signaling server as `id`. Fails unless the server shows the pinned
/// certificate.
pub async fn connect(id: &Identity, url: &SignalUrl) -> Result<tokio_rustls::client::TlsStream<TcpStream>> {
    let tcp = timeout(Duration::from_secs(5), TcpStream::connect(&url.addr)).await
        .map_err(|_| proto("The signaling server did not answer."))?
        .map_err(|e| proto(match e.kind() {
            std::io::ErrorKind::ConnectionRefused => "The signaling server could not be reached: nothing answers at that address and port.".to_string(),
            std::io::ErrorKind::NotFound => "The signaling server's name was not found.".to_string(),
            _ if e.to_string().contains("lookup") || e.to_string().contains("resolve") || e.to_string().contains("not known") => "The signaling server's name was not found.".to_string(),
            _ => "The signaling server could not be reached from this network.".to_string(),
        }))?;
    let _ = tcp.set_nodelay(true);
    let c = timeout(Duration::from_secs(10), TlsConnector::from(tls::client_config(id, Some(url.fp))?).connect("x".try_into().expect("name"), tcp))
        .await.map_err(|_| proto("The signaling server did not finish the secure connection."))?
        .map_err(|e| if e.to_string().contains("certificate") { proto("The signaling server showed a different certificate than its fingerprint says.") } else { proto(format!("The secure connection to the signaling server failed: {e}")) })?;
    Ok(c)
}

/// Connects, sends a ping and waits for the answer: for the Settings test button.
/// Settings' Test button for a group-call server: it answers as one, and a token made with this
/// secret is accepted. Says in words what worked.
pub async fn probe_sfu(id: &Identity, url: &SignalUrl, secret: &[u8]) -> Result<String> {
    let t = Instant::now();
    let mut c = timeout(Duration::from_secs(5), connect(id, url)).await.map_err(|_| proto("The server did not answer within 5 seconds."))??;
    let token = crate::sframe::Token { room: rand::random(), fp: id.fingerprint(), expires: crate::hub::now_ms() + 60_000, host: false }.sign(secret);
    frame::write(&mut c, &json!({"t":"sfu.check","token":token})).await?;
    let v = timeout(Duration::from_secs(5), frame::read_max(&mut c, MAX_MESSAGE)).await.map_err(|_| proto("The server did not answer within 5 seconds."))??;
    match v["t"].as_str() {
        Some("sfu.ok") => Ok(format!("The group-call server answered in {} ms and accepts this secret. It takes {} people per call.", t.elapsed().as_millis(), v["seats"])),
        _ => Err(proto(v["words"].as_str().unwrap_or("The server did not answer as a group-call server."))),
    }
}

pub async fn probe(id: &Identity, url: &SignalUrl) -> Result<Duration> {
    let t = Instant::now();
    let mut c = connect(id, url).await?;
    frame::write(&mut c, &json!({"t":"ping"})).await?;
    let v = timeout(Duration::from_secs(5), frame::read_max(&mut c, MAX_MESSAGE)).await.map_err(|_| proto("The signaling server did not answer."))??;
    if v["t"] != "pong" {
        return Err(proto("That is not a Tether Link signaling server."));
    }
    Ok(t.elapsed())
}

// ---------------------------------------------------------------------------------------------
// Server

#[derive(Clone, Debug)]
pub struct ServerOptions {
    /// Connected clients at most.
    pub max_clients: usize,
    /// Connections from one IP address at most (the address is kept in memory only, never logged).
    pub per_ip: usize,
    /// Messages per second a client may send on average, and in a burst.
    pub rate: f64,
    pub burst: f64,
    /// A room nobody sent anything to for this long is forgotten.
    pub room_idle: Duration,
    /// A client that sends nothing (not even a ping) for this long is dropped.
    pub client_idle: Duration,
    /// Tests only: change one byte of every `vc.env`, to check that receivers refuse it.
    #[doc(hidden)]
    pub tamper: bool,
}
impl Default for ServerOptions {
    fn default() -> Self {
        Self { max_clients: 5000, per_ip: 16, rate: 20.0, burst: 60.0, room_idle: Duration::from_secs(30 * 60), client_idle: Duration::from_secs(90), tamper: false }
    }
}

struct Client {
    gen: u64,
    tx: mpsc::Sender<Value>,
}
struct RoomEntry {
    a: Fingerprint,
    b: Fingerprint,
    last: Instant,
}

/// Counters, without addresses or fingerprints: what `--stats` prints.
#[derive(Default)]
pub struct Counters {
    pub connections: AtomicU64,
    pub relayed: AtomicU64,
    pub refused: AtomicU64,
    pub limited: AtomicU64,
}

/// A group-call server (SFU) in the same binary: connections whose first message starts with
/// `sfu.` go to it instead of the call-setup relay. Such a connection does not replace the same
/// identity's signaling connection.
pub trait SfuHook: Send + Sync {
    /// A message on SFU connection `conn` from the identity `fp`; answers go to `tx`.
    fn message(&self, conn: u64, fp: &Fingerprint, tx: &mpsc::Sender<Value>, v: Value);
    /// The connection closed.
    fn gone(&self, conn: u64);
}

pub struct Server {
    /// The group-call server, when started with `--sfu`.
    pub sfu: Mutex<Option<Arc<dyn SfuHook>>>,
    id: Identity,
    opts: ServerOptions,
    clients: Mutex<HashMap<Fingerprint, Client>>,
    rooms: Mutex<HashMap<String, RoomEntry>>,
    per_ip: Mutex<HashMap<IpAddr, usize>>,
    gen: AtomicU64,
    pub counters: Counters,
}

impl Server {
    pub fn new(id: Identity, opts: ServerOptions) -> Arc<Self> {
        Arc::new(Self { sfu: Mutex::new(None), id, opts, clients: Default::default(), rooms: Default::default(), per_ip: Default::default(), gen: Default::default(), counters: Default::default() })
    }
    pub fn fingerprint(&self) -> Fingerprint {
        self.id.fingerprint()
    }
    pub fn clients(&self) -> usize {
        lock(&self.clients).len()
    }
    pub fn rooms(&self) -> usize {
        lock(&self.rooms).len()
    }

    /// Accepts clients on `l` until the task is dropped.
    pub async fn run(self: Arc<Self>, l: TcpListener) {
        let me = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(60)).await;
                me.expire(Instant::now());
            }
        });
        loop {
            let Ok((s, peer)) = l.accept().await else { continue };
            let ip = peer.ip();
            {
                let mut m = lock(&self.per_ip);
                let n = m.entry(ip).or_default();
                if *n >= self.opts.per_ip || self.clients() >= self.opts.max_clients {
                    self.counters.refused.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
                *n += 1;
            }
            let _ = s.set_nodelay(true);
            let me = self.clone();
            tokio::spawn(async move {
                let _ = me.serve(s).await;
                let mut m = lock(&me.per_ip);
                if let Some(n) = m.get_mut(&ip) {
                    *n -= 1;
                    if *n == 0 { m.remove(&ip); }
                }
            });
        }
    }

    fn expire(&self, now: Instant) {
        lock(&self.rooms).retain(|_, r| now.duration_since(r.last) < self.opts.room_idle);
    }

    /// One client connection, already accepted.
    pub async fn serve<S: AsyncRead + AsyncWrite + Unpin + Send + 'static>(self: &Arc<Self>, stream: S) -> Result<()> {
        let tls = timeout(Duration::from_secs(10), TlsAcceptor::from(tls::server_config(&self.id)?).accept(stream)).await.map_err(|_| proto("TLS timeout"))??;
        let cert = tls.get_ref().1.peer_certificates().and_then(|c| c.first()).map(|c| c.to_vec()).ok_or_else(|| proto("no certificate"))?;
        let me_fp = fingerprint(&cert);
        self.counters.connections.fetch_add(1, Ordering::Relaxed);
        let gen = self.gen.fetch_add(1, Ordering::SeqCst);
        let (tx, mut rx) = mpsc::channel::<Value>(128);
        let (mut r, mut w) = tokio::io::split(tls);
        // Clients say something at once (a ping); one that stays quiet is taken as a signaling
        // client after 2 seconds.
        let first = match timeout(Duration::from_secs(2), frame::read_max(&mut r, MAX_MESSAGE)).await {
            Ok(v) => Some(v?),
            Err(_) => None,
        };
        if let Some(first) = first.as_ref().filter(|f| f["t"].as_str().is_some_and(|t| t.starts_with("sfu."))).cloned() {
            let Some(hook) = lock(&self.sfu).clone() else {
                frame::write(&mut w, &json!({"t":"sfu.error","words":"This server is not a group-call server."})).await?;
                return Ok(());
            };
            return self.serve_sfu(hook, gen, me_fp, first, r, w, tx, rx).await;
        }
        // A newer connection with the same key replaces the old one.
        if let Some(old) = lock(&self.clients).insert(me_fp, Client { gen, tx: tx.clone() }) {
            let _ = old.tx.try_send(json!({"t":"sig.replaced"}));
        }
        // The first message counts against the rate like any other.
        let spent = if first.is_some() { 1.0 } else { 0.0 };
        if let Some(f) = first { self.message(&me_fp, &tx, f); }
        let writer = async {
            while let Some(v) = rx.recv().await {
                let last = v["t"] == "sig.replaced";
                frame::write(&mut w, &v).await?;
                if last { break }
            }
            Ok::<_, crate::Error>(())
        };
        let reader = async {
            let (mut tokens, mut at) = (self.opts.burst - spent, Instant::now());
            loop {
                let v = timeout(self.opts.client_idle, frame::read_max(&mut r, MAX_MESSAGE)).await.map_err(|_| proto("idle"))??;
                let now = Instant::now();
                tokens = (tokens + now.duration_since(at).as_secs_f64() * self.opts.rate).min(self.opts.burst);
                at = now;
                if tokens < 1.0 {
                    self.counters.limited.fetch_add(1, Ordering::Relaxed);
                    let _ = tx.try_send(json!({"t":"sig.slow"}));
                    continue;
                }
                tokens -= 1.0;
                self.message(&me_fp, &tx, v);
            }
            #[allow(unreachable_code)]
            Ok::<_, crate::Error>(())
        };
        let res = tokio::select! { r = writer => r, r = reader => r };
        let mut c = lock(&self.clients);
        if c.get(&me_fp).is_some_and(|c| c.gen == gen) {
            c.remove(&me_fp);
        }
        res
    }

    #[allow(clippy::too_many_arguments)]
    async fn serve_sfu<R: AsyncRead + Unpin, W: AsyncWrite + Unpin>(&self, hook: Arc<dyn SfuHook>, conn: u64, fp: Fingerprint, first: Value,
        mut r: R, mut w: W, tx: mpsc::Sender<Value>, mut rx: mpsc::Receiver<Value>) -> Result<()> {
        hook.message(conn, &fp, &tx, first);
        let writer = async {
            while let Some(v) = rx.recv().await {
                let last = v["t"] == "sfu.kicked";
                frame::write(&mut w, &v).await?;
                if last { break }
            }
            Ok::<_, crate::Error>(())
        };
        let reader = async {
            let (mut tokens, mut at) = (self.opts.burst, Instant::now());
            loop {
                let v = timeout(self.opts.client_idle, frame::read_max(&mut r, MAX_MESSAGE)).await.map_err(|_| proto("idle"))??;
                let now = Instant::now();
                tokens = (tokens + now.duration_since(at).as_secs_f64() * self.opts.rate).min(self.opts.burst);
                at = now;
                if tokens < 1.0 { continue }
                tokens -= 1.0;
                if v["t"] == "ping" { let _ = tx.try_send(json!({"t":"pong"})); continue }
                hook.message(conn, &fp, &tx, v);
            }
            #[allow(unreachable_code)]
            Ok::<_, crate::Error>(())
        };
        let res = tokio::select! { r = writer => r, r = reader => r };
        hook.gone(conn);
        res
    }

    fn message(&self, from: &Fingerprint, tx: &mpsc::Sender<Value>, v: Value) {
        match v["t"].as_str().unwrap_or("") {
            "ping" => { let _ = tx.try_send(json!({"t":"pong"})); }
            "sig.ask" => {
                let Ok(fp) = unb64_32(v["fp"].as_str().unwrap_or("")) else { return };
                let on = lock(&self.clients).contains_key(&fp);
                let _ = tx.try_send(json!({"t":"sig.here","fp":b64(&fp),"on":on}));
            }
            "sig.to" => {
                let Ok(to) = unb64_32(v["to"].as_str().unwrap_or("")) else { return };
                let mut m = v["m"].clone();
                let refuse = |why: &str| {
                    self.counters.refused.fetch_add(1, Ordering::Relaxed);
                    let _ = tx.try_send(json!({"t":"sig.refused","to":b64(&to),"why":why}));
                };
                if !RELAYED.contains(&m["t"].as_str().unwrap_or("")) {
                    return refuse("only call setup goes through this server");
                }
                // The sender must be who its certificate says, and the message for whom it says.
                if m["from"].as_str() != Some(&b64(from)) || m["to"].as_str() != Some(&b64(&to)) || to == *from {
                    return refuse("from or to does not match");
                }
                let Some(room) = m["room"].as_str().filter(|r| !r.is_empty() && r.len() <= 64).map(String::from) else {
                    return refuse("no room");
                };
                {
                    let mut rooms = lock(&self.rooms);
                    let now = Instant::now();
                    let e = rooms.entry(room).or_insert(RoomEntry { a: *from, b: to, last: now });
                    // A room belongs to the two keys that first used it.
                    if !((e.a == *from && e.b == to) || (e.a == to && e.b == *from)) {
                        drop(rooms);
                        return refuse("that room belongs to others");
                    }
                    e.last = now;
                }
                if self.opts.tamper && m["t"] == "vc.env" {
                    if let Some(ct) = m["ct"].as_str() {
                        let mut b = ct.as_bytes().to_vec();
                        let i = b.len() / 2;
                        b[i] = if b[i] == b'A' { b'B' } else { b'A' };
                        m["ct"] = json!(String::from_utf8(b).unwrap_or_default());
                    }
                }
                let dest = lock(&self.clients).get(&to).map(|c| c.tx.clone());
                match dest {
                    Some(d) if d.try_send(json!({"t":"sig.from","from":b64(from),"m":m})).is_ok() => {
                        self.counters.relayed.fetch_add(1, Ordering::Relaxed);
                    }
                    _ => { let _ = tx.try_send(json!({"t":"sig.gone","to":b64(&to)})); }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn urls() {
        let fp = [7u8; 32];
        let u = SignalUrl::parse(&format!("signal.example.test:4000/{}", b64(&fp))).unwrap();
        assert_eq!((u.addr.as_str(), u.fp), ("signal.example.test:4000", fp));
        assert_eq!(SignalUrl::parse(&format!(" tls://203.0.113.5/{} ", b64(&fp))).unwrap().addr, "203.0.113.5:47300");
        assert_eq!(SignalUrl::parse(&u.to_string()).unwrap(), u);
        assert!(SignalUrl::parse("signal.example.test:4000").is_err(), "the fingerprint is required");
        assert!(SignalUrl::parse("signal.example.test/abc").is_err());
    }
}
