//! Video-call contacts and call signaling between Tether Link installs. See docs/VIDEO_DESIGN.md.
//!
//! This listener is separate from the phone link's ([`crate::hub::Hub`]): its own port, its own
//! table (`contacts_v`), its own messages. A contact can never be taken for the phone, and the
//! phone link never accepts a contact. Media is not handled here: an engine (str0m on Linux, the
//! webview elsewhere, libwebrtc on Android) makes and takes SDP through [`Peers`]'s events and calls.
use crate::{
    frame,
    hub::{now_ms, Hub},
    identity::{fingerprint, Fingerprint},
    pairing::{b64, random32, same, unb64_32},
    peer::{self, Channel, Refused, Replay, Room, Started},
    proto, signal::{self, SignalUrl}, tls, Result,
};
use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{atomic::{AtomicBool, AtomicU64, Ordering}, Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::{TcpListener, TcpStream},
    sync::{broadcast, mpsc, oneshot, Semaphore},
    task::{AbortHandle, JoinSet},
    time::timeout,
};
use tokio_rustls::{TlsAcceptor, TlsConnector};

pub const DEFAULT_PEER_PORT: u16 = 47111;
const STEP: Duration = Duration::from_secs(10);
const PRE_AUTH_FRAME: usize = 16 * 1024;
const FRAME: usize = 128 * 1024;
const WINDOW: Duration = Duration::from_secs(300);
const IDLE: Duration = Duration::from_secs(60);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
fn clean_name(v: &Value) -> String {
    let s: String = v.as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(60).collect();
    if s.trim().is_empty() { "Tether Link".into() } else { s.trim().into() }
}
/// Only host:port pairs, at most 8; anything else a contact sends is dropped.
pub fn clean_addrs(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|a| a.as_str())
        .filter(|a| a.len() < 80 && a.parse::<std::net::SocketAddr>().is_ok())
        .take(8).map(String::from).collect()
}

// ---- contact pairing (same ideas as the phone's, other labels) ----
pub fn pair_proof(secret: &[u8; 32], label: &str, a: &Fingerprint, b: &Fingerprint) -> [u8; 32] {
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(secret).expect("any key length");
    m.update(label.as_bytes());
    m.update(a);
    m.update(b);
    m.finalize().into_bytes().into()
}
pub fn pair_commit(n: &[u8; 32]) -> [u8; 32] {
    Sha256::new().chain_update("tl1-peer-commit").chain_update(n).finalize().into()
}
/// `a` is the device that listened, `b` the one that connected.
pub fn pair_code(a: &Fingerprint, b: &Fingerprint, na: &[u8; 32], nb: &[u8; 32]) -> String {
    let h = Sha256::new().chain_update("tl1-peer-code").chain_update(a).chain_update(b).chain_update(na).chain_update(nb).finalize();
    format!("{:06}", u32::from_be_bytes([h[0], h[1], h[2], h[3]]) % 1_000_000)
}
fn percent(s: &str) -> String {
    s.bytes().map(|b| match b {
        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (b as char).to_string(),
        _ => format!("%{b:02X}"),
    }).collect()
}
fn unpercent(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(x) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(x);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into()
}
/// What a contact's pairing QR (or its copied text) says.
pub struct PeerQr {
    pub fp: Fingerprint,
    pub secret: [u8; 32],
    pub name: String,
    pub addrs: Vec<String>,
}
impl PeerQr {
    pub fn parse(t: &str) -> Result<Self> {
        let q = t.trim().strip_prefix("tetherlink://peer?").ok_or_else(|| proto("This is not a Tether Link contact code."))?;
        let kv: HashMap<&str, String> = q.split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (k, unpercent(v))).collect();
        if kv.get("v").map(String::as_str) != Some("1") {
            return Err(proto("This contact code needs a newer Tether Link."));
        }
        let g = |k: &str| kv.get(k).cloned().unwrap_or_default();
        Ok(Self {
            fp: unb64_32(&g("fp"))?,
            secret: unb64_32(&g("s"))?,
            name: clean_name(&json!(g("n"))),
            addrs: clean_addrs(&json!(g("a").split(',').collect::<Vec<_>>())),
        })
    }
}

struct Window {
    secret: [u8; 32],
    opened: Instant,
    wrong: u8,
    code_used: bool,
}
impl Window {
    fn open(&self) -> bool {
        self.wrong < 3 && self.opened.elapsed() < WINDOW
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    /// Caller: hello sent. Callee: hello answered, waiting for the ring.
    Setup,
    Ringing,
    Connecting,
    Active,
}
struct Call {
    peer: Fingerprint,
    outgoing: bool,
    kind: String,
    phase: Phase,
    started: Option<Started>,
    chan: Option<Channel>,
    since: i64,
    answered: i64,
    gen: u64,
}
struct Link {
    gen: u64,
    tx: mpsc::Sender<Value>,
    /// Through the signaling server, not a direct connection.
    via_signal: bool,
}
/// The connection to the signaling server, while it is up.
struct SignalConn {
    tx: mpsc::Sender<Value>,
}

pub struct Peers {
    pub hub: Arc<Hub>,
    window: Mutex<Option<Window>>,
    code_answer: Mutex<Option<oneshot::Sender<bool>>>,
    links: Mutex<HashMap<Fingerprint, Link>>,
    calls: Mutex<HashMap<Room, Call>>,
    replay: Mutex<Replay>,
    events: broadcast::Sender<Value>,
    slots: Semaphore,
    gen: AtomicU64,
    /// Where this device can be reached directly; told to contacts.
    pub addrs: Mutex<Vec<String>>,
    /// Something else holds the user's attention (a phone call): new calls get "busy".
    pub busy_elsewhere: AtomicBool,
    /// Note "unknown caller, ignored" in the log for strangers (on by default).
    pub log_unknown: AtomicBool,
    /// How long an outgoing call rings before "no answer".
    pub ring_for: Mutex<Duration>,
    signal: Mutex<Option<SignalConn>>,
    signal_task: Mutex<Option<AbortHandle>>,
    signal_state: Mutex<Value>,
    asks: Mutex<HashMap<Fingerprint, Vec<oneshot::Sender<bool>>>>,
    /// Tests and the self-test only: never dial a contact directly, always use the server.
    #[doc(hidden)]
    pub signal_only: AtomicBool,
    /// Dial contacts only at local-network addresses (Settings: local network only).
    pub lan_only: AtomicBool,
}

/// Why a call ended, in words for the user.
pub fn reason_words(r: &str) -> &'static str {
    match r {
        "declined" => "Declined",
        "busy" => "Busy",
        "no-answer" => "No answer",
        "hangup" => "Call ended",
        "offline" => "Not online",
        "lost" => "Connection lost",
        "verify" => "This call could not be verified, so it was ended.",
        "cancelled" => "Cancelled",
        _ => "Call ended",
    }
}

impl Peers {
    pub fn new(hub: Arc<Hub>) -> Arc<Self> {
        Arc::new(Self {
            hub,
            window: Default::default(),
            code_answer: Default::default(),
            links: Default::default(),
            calls: Default::default(),
            replay: Default::default(),
            events: broadcast::channel(256).0,
            slots: Semaphore::new(16),
            gen: Default::default(),
            addrs: Default::default(),
            busy_elsewhere: AtomicBool::new(false),
            log_unknown: AtomicBool::new(true),
            ring_for: Mutex::new(Duration::from_secs(45)),
            signal: Default::default(),
            signal_task: Default::default(),
            signal_state: Mutex::new(json!({"state":"off"})),
            asks: Default::default(),
            signal_only: AtomicBool::new(false),
            lan_only: AtomicBool::new(false),
        })
    }
    pub fn events(&self) -> broadcast::Receiver<Value> {
        self.events.subscribe()
    }
    fn emit(&self, v: Value) {
        let _ = self.events.send(v);
    }
    fn me(&self) -> Fingerprint {
        self.hub.identity.fingerprint()
    }
    fn cert_of(&self, fp: &Fingerprint) -> Option<Vec<u8>> {
        self.hub.store().vcontact(fp).ok().flatten().map(|c| c.cert)
    }
    fn name_of(&self, fp: &Fingerprint) -> String {
        self.hub.store().vcontact(fp).ok().flatten().map(|c| c.name).unwrap_or_else(|| "Unknown".into())
    }
    pub fn contacts(&self) -> Value {
        let me = self.me();
        let list = self.hub.store().vcontacts().unwrap_or_default();
        let online: Vec<String> = lock(&self.links).keys().map(|k| b64(k)).collect();
        json!(list.iter().map(|c| {
            let fp = unb64_32(&c.fp).unwrap_or([0; 32]);
            json!({"fp": c.fp, "name": c.name, "short": peer::short_fp(&fp), "safety": peer::safety_number(&me, &fp),
                   "verified": c.verified, "added": c.added, "linked": online.contains(&c.fp)})
        }).collect::<Vec<_>>())
    }
    pub fn rename(&self, fp: &Fingerprint, name: &str) -> Result<()> {
        let n = clean_name(&json!(name));
        self.hub.store().vcontact_rename(fp, &n)?;
        self.emit(json!({"t":"vcontacts"}));
        Ok(())
    }
    pub fn set_verified(&self, fp: &Fingerprint, yes: bool) -> Result<()> {
        self.hub.store().vcontact_verified(fp, yes)?;
        self.emit(json!({"t":"vcontacts"}));
        Ok(())
    }
    /// Removes a contact (the user confirmed): ends its calls and drops its connection.
    pub fn remove(&self, fp: &Fingerprint) -> Result<()> {
        let rooms: Vec<Room> = lock(&self.calls).iter().filter(|(_, c)| c.peer == *fp).map(|(r, _)| *r).collect();
        for r in rooms {
            self.hangup(&r);
        }
        lock(&self.links).remove(fp);
        self.hub.store().vcontact_remove(fp)?;
        self.emit(json!({"t":"vcontacts"}));
        Ok(())
    }

    // ---- pairing ----
    /// Opens contact pairing for five minutes and returns the QR text.
    pub fn open_pairing(&self) -> String {
        let w = Window { secret: random32(), opened: Instant::now(), wrong: 0, code_used: false };
        let q = format!("tetherlink://peer?v=1&fp={}&s={}&n={}&a={}", b64(&self.me()), b64(&w.secret),
            percent(&self.hub.name), percent(&lock(&self.addrs).join(",")));
        *lock(&self.window) = Some(w);
        q
    }
    pub fn close_pairing(&self) {
        *lock(&self.window) = None;
        lock(&self.code_answer).take();
    }
    pub fn pairing_open(&self) -> bool {
        lock(&self.window).as_ref().is_some_and(|w| w.open())
    }
    pub fn answer_code(&self, yes: bool) {
        if let Some(tx) = lock(&self.code_answer).take() {
            let _ = tx.send(yes);
        }
    }
    fn added(&self, cert: &[u8], name: &str, addrs: &[String]) -> Result<()> {
        self.hub.store().vcontact_add(cert, name, addrs, now_ms())?;
        self.emit(json!({"t":"vpair.done","name":name,"fp":b64(&fingerprint(cert))}));
        self.emit(json!({"t":"vcontacts"}));
        Ok(())
    }
    async fn ask_user(&self, name: &str, code: String) -> bool {
        let (tx, rx) = oneshot::channel();
        *lock(&self.code_answer) = Some(tx);
        self.emit(json!({"t":"vpair.code","name":name,"code":code}));
        let yes = timeout(WINDOW, rx).await.ok().and_then(|r| r.ok()).unwrap_or(false);
        lock(&self.code_answer).take();
        yes
    }

    /// The listening side of contact pairing.
    async fn pair_in<S: AsyncRead + AsyncWrite + Unpin>(&self, first: Value, cert: Vec<u8>, s: &mut S) -> Result<()> {
        let (me, them) = (self.me(), fingerprint(&cert));
        let name = clean_name(&first["name"]);
        let addrs = clean_addrs(&first["addrs"]);
        let get = |v: &Value, k: &str| unb64_32(v[k].as_str().unwrap_or(""));
        match first["t"].as_str() {
            Some("peer.who") => {
                // Says our name only while pairing is open, so strangers cannot list people nearby.
                let open = self.pairing_open();
                frame::write(s, &json!({"t":"peer.who","name": if open { json!(self.hub.name) } else { Value::Null }})).await
            }
            Some("peer.pair.qr") => {
                let got = get(&first, "proof")?;
                let ok = {
                    let mut g = lock(&self.window);
                    let ok = g.as_mut().filter(|w| w.open()).map(|w| {
                        let good = same(&pair_proof(&w.secret, "tl1-peer-b", &me, &them), &got);
                        if !good { w.wrong += 1; }
                        (good, w.secret)
                    });
                    if ok.is_some_and(|o| o.0) { *g = None; }
                    ok
                };
                let Some((true, secret)) = ok else {
                    frame::write(s, &json!({"t":"peer.pair.failed"})).await?;
                    return Err(proto("wrong or expired contact pairing proof"));
                };
                self.added(&cert, &name, &addrs)?;
                frame::write(s, &json!({"t":"peer.pair.ok","name":self.hub.name,"addrs":*lock(&self.addrs),
                    "proof":b64(&pair_proof(&secret, "tl1-peer-a", &me, &them))})).await
            }
            Some("peer.pair.code") => {
                let commit = get(&first, "commit")?;
                let ok = lock(&self.window).as_mut().is_some_and(|w| w.open() && !std::mem::replace(&mut w.code_used, true));
                if !ok {
                    frame::write(s, &json!({"t":"peer.pair.failed"})).await?;
                    return Err(proto("contact pairing is not open"));
                }
                let na = random32();
                frame::write(s, &json!({"t":"peer.pair.nonce","name":self.hub.name,"nonce":b64(&na),"addrs":*lock(&self.addrs)})).await?;
                let reveal = timeout(STEP, frame::read_max(s, PRE_AUTH_FRAME)).await.map_err(|_| proto("timeout"))??;
                let nb = get(&reveal, "nonce")?;
                if reveal["t"] != "peer.pair.reveal" || !same(&pair_commit(&nb), &commit) {
                    return Err(proto("the other device broke its commitment"));
                }
                let both = async {
                    if !self.ask_user(&name, pair_code(&me, &them, &na, &nb)).await {
                        return Err(proto("the codes did not match"));
                    }
                    frame::write(s, &json!({"t":"peer.pair.confirm"})).await?;
                    let c = timeout(WINDOW, frame::read_max(s, PRE_AUTH_FRAME)).await.map_err(|_| proto("timeout"))??;
                    if c["t"] == "peer.pair.confirm" { Ok(()) } else { Err(proto("the other device did not confirm")) }
                }.await;
                if let Err(e) = both {
                    *lock(&self.window) = None;
                    self.emit(json!({"t":"vpair.ended"}));
                    return Err(e);
                }
                *lock(&self.window) = None;
                self.added(&cert, &name, &addrs)?;
                frame::write(s, &json!({"t":"peer.pair.done"})).await
            }
            _ => Err(proto("unknown pairing message")),
        }
    }

    async fn dial(&self, addr: &str, pin: Option<Fingerprint>) -> Result<(tokio_rustls::client::TlsStream<TcpStream>, Vec<u8>)> {
        let tcp = timeout(Duration::from_secs(4), TcpStream::connect(addr)).await.map_err(|_| proto("no answer"))??;
        let _ = tcp.set_nodelay(true);
        let c = timeout(STEP, TlsConnector::from(tls::client_config(&self.hub.identity, pin)?).connect("x".try_into().expect("name"), tcp))
            .await.map_err(|_| proto("TLS timeout"))??;
        let cert = c.get_ref().1.peer_certificates().and_then(|c| c.first()).map(|c| c.to_vec()).ok_or_else(|| proto("no certificate"))?;
        Ok((c, cert))
    }
    /// Asks the device at `addr` for its name; answered only while its contact pairing is open.
    pub async fn who(&self, addr: &str) -> Option<String> {
        let (mut c, _) = self.dial(addr, None).await.ok()?;
        frame::write(&mut c, &json!({"t":"peer.who","name":self.hub.name})).await.ok()?;
        let r = timeout(Duration::from_secs(3), frame::read_max(&mut c, PRE_AUTH_FRAME)).await.ok()?.ok()?;
        r["name"].as_str().map(|n| clean_name(&json!(n)))
    }
    /// Adds a contact from its QR text. Returns its name.
    pub async fn pair_qr(&self, text: &str) -> Result<String> {
        let q = PeerQr::parse(text)?;
        let (me, mut last) = (self.me(), proto("The other device did not answer. Check that it is on the same network and showing its code."));
        for a in &q.addrs {
            let (mut c, cert) = match self.dial(a, Some(q.fp)).await { Ok(x) => x, Err(e) => { last = e; continue } };
            frame::write(&mut c, &json!({"t":"peer.pair.qr","name":self.hub.name,"addrs":*lock(&self.addrs),
                "proof":b64(&pair_proof(&q.secret, "tl1-peer-b", &q.fp, &me))})).await?;
            let r = timeout(STEP, frame::read_max(&mut c, PRE_AUTH_FRAME)).await.map_err(|_| proto("timeout"))??;
            if r["t"] != "peer.pair.ok" || !same(&unb64_32(r["proof"].as_str().unwrap_or(""))?, &pair_proof(&q.secret, "tl1-peer-a", &q.fp, &me)) {
                return Err(proto("The other device refused. Ask it to show a new code."));
            }
            let name = clean_name(&r["name"]);
            let mut addrs = clean_addrs(&r["addrs"]);
            if addrs.is_empty() { addrs = q.addrs.clone(); }
            self.added(&cert, &name, &addrs)?;
            return Ok(name);
        }
        Err(last)
    }
    /// Adds a contact by comparing six digits; `addr` is the other device's host:port.
    pub async fn pair_code_with(&self, addr: &str) -> Result<String> {
        let (mut c, cert) = self.dial(addr, None).await?;
        let (them, me) = (fingerprint(&cert), self.me());
        let nb = random32();
        frame::write(&mut c, &json!({"t":"peer.pair.code","name":self.hub.name,"commit":b64(&pair_commit(&nb)),"addrs":*lock(&self.addrs)})).await?;
        let r = timeout(STEP, frame::read_max(&mut c, PRE_AUTH_FRAME)).await.map_err(|_| proto("timeout"))??;
        if r["t"] != "peer.pair.nonce" {
            return Err(proto("Contact pairing is not open on the other device."));
        }
        let na = unb64_32(r["nonce"].as_str().unwrap_or(""))?;
        let name = clean_name(&r["name"]);
        frame::write(&mut c, &json!({"t":"peer.pair.reveal","nonce":b64(&nb)})).await?;
        if !self.ask_user(&name, pair_code(&them, &me, &na, &nb)).await {
            self.emit(json!({"t":"vpair.ended"}));
            return Err(proto("Cancelled"));
        }
        frame::write(&mut c, &json!({"t":"peer.pair.confirm"})).await?;
        let wait = async {
            if frame::read_max(&mut c, PRE_AUTH_FRAME).await?["t"] != "peer.pair.confirm" { return Err(proto("The other device did not confirm.")) }
            if frame::read_max(&mut c, PRE_AUTH_FRAME).await?["t"] != "peer.pair.done" { return Err(proto("Pairing did not finish.")) }
            Ok(())
        };
        timeout(WINDOW, wait).await.map_err(|_| proto("timeout"))??;
        self.added(&cert, &name, &clean_addrs(&r["addrs"]).into_iter().chain([addr.to_string()]).take(8).collect::<Vec<_>>())?;
        Ok(name)
    }

    // ---- connections ----
    /// Accepts contact connections on `l` until it fails.
    pub async fn run(self: Arc<Self>, l: TcpListener) {
        loop {
            let Ok((s, _)) = l.accept().await else { continue };
            let _ = s.set_nodelay(true);
            let me = self.clone();
            tokio::spawn(async move { let _ = me.serve(s).await; });
        }
    }
    pub async fn serve<S: AsyncRead + AsyncWrite + Unpin + Send + 'static>(self: &Arc<Self>, stream: S) -> Result<()> {
        let slot = self.slots.try_acquire().map_err(|_| proto("too many connections"))?;
        let tls = timeout(STEP, TlsAcceptor::from(tls::server_config(&self.hub.identity)?).accept(stream)).await.map_err(|_| proto("TLS timeout"))??;
        let cert = tls.get_ref().1.peer_certificates().and_then(|c| c.first()).map(|c| c.to_vec()).ok_or_else(|| proto("no certificate"))?;
        let fp = fingerprint(&cert);
        let mut tls = tls;
        let first = timeout(STEP, frame::read_max(&mut tls, PRE_AUTH_FRAME)).await.map_err(|_| proto("timeout"))??;
        if first["t"].as_str().is_some_and(|t| t.starts_with("peer.pair.") || t == "peer.who") {
            return self.pair_in(first, cert, &mut tls).await;
        }
        // A stranger, or a known key with a different certificate: never a call.
        if self.cert_of(&fp).is_none_or(|c| c != cert) {
            if self.log_unknown.load(Ordering::Relaxed) {
                eprintln!("video: unknown caller, ignored");
            }
            self.emit(json!({"t":"vcall.unknown"}));
            return Err(proto("not a contact"));
        }
        drop(slot);
        self.link(fp, tls, Some(first)).await
    }
    /// Makes sure there is a connection to this contact: directly to its last known addresses
    /// (all at once), else through the signaling server when one is set and the contact is on it.
    pub async fn connect(self: &Arc<Self>, fp: &Fingerprint) -> Result<()> {
        if lock(&self.links).contains_key(fp) {
            return Ok(());
        }
        let c = self.hub.store().vcontact(fp)?.ok_or_else(|| proto("not a contact"))?;
        let server = lock(&self.signal).as_ref().map(|s| s.tx.clone());
        let lan_only = self.lan_only.load(Ordering::Relaxed);
        let addrs: Vec<String> = c.addrs.iter().filter(|a| !lan_only || is_local_addr(a)).cloned().collect();
        if !self.signal_only.load(Ordering::Relaxed) && !addrs.is_empty() {
            let mut set = JoinSet::new();
            for a in addrs {
                let me = self.clone();
                let fp = *fp;
                set.spawn(async move { me.dial(&a, Some(fp)).await });
            }
            // With a server to fall back on, do not wait long for addresses that lead nowhere.
            let wait = if server.is_some() { Duration::from_secs(3) } else { Duration::from_secs(8) };
            let first = timeout(wait, async {
                while let Some(r) = set.join_next().await {
                    match r {
                        Ok(Ok((s, cert))) if cert == c.cert => return Some(s),
                        Ok(Ok(_)) => eprintln!("video: a contact's old address now answers with another key"),
                        Ok(Err(e)) => eprintln!("video: a contact's address did not answer: {e}"),
                        Err(_) => {}
                    }
                }
                None
            }).await.ok().flatten();
            set.abort_all();
            if let Some(s) = first {
                let me = self.clone();
                let fp = *fp;
                let (ready_tx, ready_rx) = oneshot::channel();
                tokio::spawn(async move { let _ = me.link_with(fp, s, None, Some(ready_tx)).await; });
                let _ = ready_rx.await;
                return Ok(());
            }
        }
        if let Some(stx) = server {
            let (tx, rx) = oneshot::channel();
            lock(&self.asks).entry(*fp).or_default().push(tx);
            if stx.send(json!({"t":"sig.ask","fp":b64(fp)})).await.is_ok() && matches!(timeout(Duration::from_secs(5), rx).await, Ok(Ok(true))) {
                self.via_server(*fp, stx);
                return Ok(());
            }
        }
        Err(proto("offline"))
    }

    // ---- the signaling server ----
    /// Uses this signaling server from now on (`None`: no server). Keeps a connection open and
    /// reconnects when it drops; tells the window through `vsignal` events.
    pub fn set_signal(self: &Arc<Self>, url: Option<SignalUrl>) {
        if let Some(t) = lock(&self.signal_task).take() { t.abort(); }
        self.signal_down();
        let Some(url) = url else {
            self.signal_status(json!({"state":"off"}));
            return;
        };
        let me = self.clone();
        let task = tokio::spawn(async move {
            let mut wait = Duration::from_secs(2);
            loop {
                me.signal_status(json!({"state":"connecting"}));
                match signal::connect(&me.hub.identity, &url).await {
                    Ok(c) => {
                        wait = Duration::from_secs(2);
                        me.signal_status(json!({"state":"connected","words":"Signaling server reachable"}));
                        let r = me.clone().signal_session(c).await;
                        me.signal_down();
                        if let Err(e) = r {
                            if e.to_string().contains("replaced") {
                                me.signal_status(json!({"state":"error","words":"Another copy of Tether Link with the same identity uses this signaling server."}));
                                tokio::time::sleep(Duration::from_secs(300)).await;
                                continue;
                            }
                        }
                    }
                    Err(e) => me.signal_status(json!({"state":"error","words":e.to_string().trim_start_matches("protocol: ").to_string()})),
                }
                tokio::time::sleep(wait).await;
                wait = (wait * 2).min(Duration::from_secs(60));
            }
        });
        *lock(&self.signal_task) = Some(task.abort_handle());
    }
    /// What the signaling server connection is doing: `state` off, connecting, connected or error.
    pub fn signal_state(&self) -> Value {
        lock(&self.signal_state).clone()
    }
    fn signal_status(&self, v: Value) {
        *lock(&self.signal_state) = v.clone();
        let mut e = v;
        e["t"] = json!("vsignal");
        self.emit(e);
    }
    /// The server is gone: so are the links through it, and calls still being set up over them.
    fn signal_down(&self) {
        *lock(&self.signal) = None;
        lock(&self.asks).clear();
        let gone: Vec<Fingerprint> = { let mut l = lock(&self.links); let v: Vec<_> = l.iter().filter(|(_, k)| k.via_signal).map(|(f, _)| *f).collect(); for f in &v { l.remove(f); } v };
        if gone.is_empty() { return }
        self.emit(json!({"t":"vcontacts"}));
        let rooms: Vec<Room> = lock(&self.calls).iter().filter(|(_, c)| gone.contains(&c.peer) && c.phase != Phase::Active).map(|(r, _)| *r).collect();
        for r in rooms { self.end(&r, "lost", false); }
    }
    /// A link to this contact through the server, unless there is a link already.
    fn via_server(&self, fp: Fingerprint, server: mpsc::Sender<Value>) {
        let mut links = lock(&self.links);
        if links.contains_key(&fp) { return }
        let (tx, mut rx) = mpsc::channel::<Value>(64);
        let gen = self.gen.fetch_add(1, Ordering::SeqCst);
        links.insert(fp, Link { gen, tx, via_signal: true });
        drop(links);
        tokio::spawn(async move {
            while let Some(v) = rx.recv().await {
                // Only call setup: never this device's addresses, never keep-alives.
                if matches!(v["t"].as_str(), Some("vc.hello" | "vc.hello2" | "vc.env"))
                    && server.send(json!({"t":"sig.to","to":b64(&fp),"m":v})).await.is_err() {
                    break;
                }
            }
        });
        self.emit(json!({"t":"vcontacts"}));
    }
    async fn signal_session(self: Arc<Self>, c: tokio_rustls::client::TlsStream<TcpStream>) -> Result<()> {
        let (tx, mut rx) = mpsc::channel::<Value>(128);
        *lock(&self.signal) = Some(SignalConn { tx: tx.clone() });
        let (mut r, mut w) = tokio::io::split(c);
        let writer = async {
            while let Some(v) = rx.recv().await {
                frame::write(&mut w, &v).await?;
            }
            Ok::<_, crate::Error>(())
        };
        let reader = async {
            let mut last = Instant::now();
            loop {
                match timeout(Duration::from_secs(20), frame::read_max(&mut r, signal::MAX_MESSAGE)).await {
                    Err(_) => {
                        if last.elapsed() > Duration::from_secs(60) { return Err(proto("the signaling server stopped answering")) }
                        let _ = tx.try_send(json!({"t":"ping"}));
                        continue;
                    }
                    Ok(v) => {
                        let v = v?;
                        last = Instant::now();
                        match v["t"].as_str().unwrap_or("") {
                            "sig.from" => {
                                let Ok(fp) = unb64_32(v["from"].as_str().unwrap_or("")) else { continue };
                                let m = v["m"].clone();
                                if !matches!(m["t"].as_str(), Some("vc.hello" | "vc.hello2" | "vc.env")) { continue }
                                if self.cert_of(&fp).is_none() {
                                    if self.log_unknown.load(Ordering::Relaxed) { eprintln!("video: unknown caller through the signaling server, ignored"); }
                                    self.emit(json!({"t":"vcall.unknown"}));
                                    continue;
                                }
                                self.via_server(fp, tx.clone());
                                self.handle(&fp, m);
                            }
                            "sig.here" => {
                                let Ok(fp) = unb64_32(v["fp"].as_str().unwrap_or("")) else { continue };
                                for a in lock(&self.asks).remove(&fp).unwrap_or_default() { let _ = a.send(v["on"] == true); }
                            }
                            "sig.gone" => {
                                // The contact left the server: calls being set up with it cannot go on.
                                let Ok(fp) = unb64_32(v["to"].as_str().unwrap_or("")) else { continue };
                                let ours = lock(&self.links).get(&fp).is_some_and(|l| l.via_signal);
                                if ours {
                                    lock(&self.links).remove(&fp);
                                    let rooms: Vec<Room> = lock(&self.calls).iter().filter(|(_, c)| c.peer == fp && c.phase != Phase::Active).map(|(r, _)| *r).collect();
                                    for r in rooms { self.end(&r, "offline", false); }
                                }
                            }
                            "sig.refused" => eprintln!("video: the signaling server refused a message: {}", v["why"].as_str().unwrap_or("")),
                            "sig.replaced" => return Err(proto("replaced")),
                            _ => {}
                        }
                    }
                }
            }
        };
        tokio::select! { r = writer => r, r = reader => r }
    }

    async fn link<S: AsyncRead + AsyncWrite + Unpin + Send + 'static>(self: &Arc<Self>, fp: Fingerprint, s: S, first: Option<Value>) -> Result<()> {
        self.link_with(fp, s, first, None).await
    }
    async fn link_with<S: AsyncRead + AsyncWrite + Unpin + Send + 'static>(
        self: &Arc<Self>, fp: Fingerprint, s: S, first: Option<Value>, ready: Option<oneshot::Sender<()>>,
    ) -> Result<()> {
        let gen = self.gen.fetch_add(1, Ordering::SeqCst);
        let (tx, mut rx) = mpsc::channel::<Value>(64);
        lock(&self.links).insert(fp, Link { gen, tx: tx.clone(), via_signal: false });
        let (mut r, mut w) = tokio::io::split(s);
        let _ = tx.try_send(json!({"t":"peer.hello","v":1,"addrs":*lock(&self.addrs)}));
        if let Some(rd) = ready { let _ = rd.send(()); }
        self.emit(json!({"t":"vcontacts"}));
        if let Some(f) = first {
            self.handle(&fp, f);
        }
        let writer = async {
            while let Some(v) = rx.recv().await {
                frame::write(&mut w, &v).await?;
            }
            Ok::<_, crate::Error>(())
        };
        let reader = async {
            let mut last = Instant::now();
            loop {
                match timeout(Duration::from_secs(20), frame::read_max(&mut r, FRAME)).await {
                    Ok(v) => {
                        last = Instant::now();
                        let v = v?;
                        if v["t"] == "ping" { let _ = tx.try_send(json!({"t":"pong"})); }
                        self.handle(&fp, v);
                    }
                    Err(_) => {
                        let idle = !lock(&self.calls).values().any(|c| c.peer == fp);
                        if last.elapsed() > Duration::from_secs(60) || (idle && last.elapsed() > IDLE) {
                            return Err(proto("idle"));
                        }
                        let _ = tx.try_send(json!({"t":"ping"}));
                    }
                }
            }
        };
        let res: Result<()> = tokio::select! { r = writer => r, r = reader => r };
        let mine = { let mut l = lock(&self.links); if l.get(&fp).is_some_and(|k| k.gen == gen) { l.remove(&fp); true } else { false } };
        if mine {
            self.emit(json!({"t":"vcontacts"}));
            // A call still being set up cannot go on without signaling; an active call keeps its media.
            let gone: Vec<Room> = lock(&self.calls).iter().filter(|(_, c)| c.peer == fp && c.phase != Phase::Active).map(|(r, _)| *r).collect();
            for r in gone { self.end(&r, "lost", false); }
        }
        res
    }
    fn send_raw(&self, fp: &Fingerprint, v: Value) -> bool {
        lock(&self.links).get(fp).is_some_and(|l| l.tx.try_send(v).is_ok())
    }
    fn send_body(&self, room: &Room, body: Value) -> bool {
        let (fp, env) = {
            let mut calls = lock(&self.calls);
            let Some(c) = calls.get_mut(room) else { return false };
            let Some(ch) = c.chan.as_mut() else { return false };
            (c.peer, ch.seal(&body))
        };
        self.send_raw(&fp, env)
    }

    // ---- calls ----
    fn busy(&self) -> bool {
        self.busy_elsewhere.load(Ordering::SeqCst) || lock(&self.calls).values().any(|c| matches!(c.phase, Phase::Ringing | Phase::Connecting | Phase::Active) && c.chan.is_some())
    }
    /// Starts a call. `kind` is "video" or "audio". Returns the room id.
    pub async fn call(self: &Arc<Self>, fp: &Fingerprint, kind: &str) -> Result<String> {
        if self.cert_of(fp).is_none() {
            return Err(proto("not a contact"));
        }
        if self.busy() {
            return Err(proto("You are already in a call."));
        }
        let room = peer::random_room();
        let gen = self.gen.fetch_add(1, Ordering::SeqCst);
        lock(&self.calls).insert(room, Call { peer: *fp, outgoing: true, kind: if kind == "audio" { "audio".into() } else { "video".into() },
            phase: Phase::Setup, started: None, chan: None, since: now_ms(), answered: 0, gen });
        self.emit(json!({"t":"vcall.progress","room":b64(&room),"fp":b64(fp),"name":self.name_of(fp),"state":"connecting","outgoing":true,"kind":kind}));
        if self.connect(fp).await.is_err() {
            self.end(&room, "offline", false);
            return Err(proto("not online"));
        }
        let (st, hello) = Started::new(&self.hub.identity, fp, room, now_ms())?;
        if let Some(c) = lock(&self.calls).get_mut(&room) { c.started = Some(st); } else { return Err(proto("cancelled")) }
        self.send_raw(fp, hello);
        // No answer to the handshake, or nobody picks up: give up.
        let me = self.clone();
        let ring = *lock(&self.ring_for);
        tokio::spawn(async move {
            tokio::time::sleep(ring).await;
            let waiting = lock(&me.calls).get(&room).is_some_and(|c| c.gen == gen && matches!(c.phase, Phase::Setup | Phase::Ringing));
            if waiting { me.end(&room, "no-answer", true); }
        });
        Ok(b64(&room))
    }
    pub fn accept(&self, room: &Room, audio_only: bool) -> bool {
        let ok = lock(&self.calls).get_mut(room).filter(|c| !c.outgoing && c.phase == Phase::Ringing).map(|c| { c.phase = Phase::Connecting; c.answered = now_ms(); }).is_some();
        ok && self.send_body(room, json!({"t":"video.accept","audioOnly":audio_only}))
    }
    pub fn decline(&self, room: &Room) {
        self.end(room, "declined", true);
    }
    pub fn hangup(&self, room: &Room) {
        self.end(room, "hangup", true);
    }
    /// The engine made our offer (caller) or answer (callee): binds its DTLS fingerprint and sends it.
    pub fn send_sdp(&self, room: &Room, sdp: &str) -> Result<()> {
        self.send_sdp_as(room, sdp, sdp)
    }
    /// For tests: binds `bound` but sends `sent`, as someone changing the description on the way would.
    #[doc(hidden)]
    pub fn send_sdp_as(&self, room: &Room, bound: &str, sent: &str) -> Result<()> {
        let body = {
            let calls = lock(&self.calls);
            let c = calls.get(room).ok_or_else(|| proto("no such call"))?;
            let ch = c.chan.as_ref().ok_or_else(|| proto("not connected"))?;
            let role = if c.outgoing { 0 } else { 1 };
            let bind = ch.bind(&self.hub.identity, role, bound, now_ms())?;
            json!({"t": if c.outgoing { "video.offer" } else { "video.answer" }, "sdp": sent, "bind": bind})
        };
        if self.send_body(room, body) { Ok(()) } else { Err(proto("connection lost")) }
    }
    /// Trickled ICE candidates and media state ("video.ice", "video.state", "video.share").
    pub fn send_extra(&self, room: &Room, mut body: Value) -> bool {
        let t = body["t"].as_str().unwrap_or("");
        if !["video.ice", "video.state", "video.share"].contains(&t) { return false }
        body["t"] = json!(t);
        self.send_body(room, body)
    }
    /// The engine says media flows (or the user saw it connect).
    pub fn media_up(&self, room: &Room) {
        if let Some(c) = lock(&self.calls).get_mut(room) {
            if c.phase == Phase::Connecting { c.phase = Phase::Active; if c.answered == 0 { c.answered = now_ms(); } }
        }
    }
    pub fn active_rooms(&self) -> Vec<String> {
        lock(&self.calls).keys().map(|r| b64(r)).collect()
    }
    fn end(&self, room: &Room, reason: &str, tell: bool) {
        if tell {
            let body = match reason { "declined" => "video.decline", "busy" => "video.busy", _ => "video.hangup" };
            self.send_body(room, json!({"t": body, "reason": reason}));
        }
        let Some(c) = lock(&self.calls).remove(room) else { return };
        let now = now_ms();
        let result = if c.answered > 0 { "answered" } else { reason };
        let _ = self.hub.store().vcall_log(&c.peer, c.since, now, if c.outgoing { "out" } else { "in" }, &c.kind, result);
        self.emit(json!({"t":"vcall.ended","room":b64(room),"fp":b64(&c.peer),"reason":reason,"words":reason_words(reason),
                         "secs": if c.answered > 0 { (now - c.answered) / 1000 } else { 0 }}));
    }
    fn refuse(&self, room: &Room, why: Refused) {
        eprintln!("video: refused a call message: {why}");
        if matches!(why, Refused::BadSignature | Refused::FingerprintMismatch | Refused::NotForMe) {
            self.end(room, "verify", true);
        }
    }

    /// One message from a connected contact.
    fn handle(&self, fp: &Fingerprint, v: Value) {
        let room_of = |v: &Value| -> Option<Room> { base64_room(&v["room"]) };
        match v["t"].as_str().unwrap_or("") {
            "peer.hello" => {
                let addrs = clean_addrs(&v["addrs"]);
                if !addrs.is_empty() { let _ = self.hub.store().vcontact_addrs(fp, &addrs); }
            }
            "vc.hello" => {
                let Some(cert) = self.cert_of(fp) else { return };
                let r = peer::accept(&self.hub.identity, &v, &cert, &mut lock(&self.replay), now_ms());
                match r {
                    Ok((ch, reply)) => {
                        let room = ch.room;
                        if lock(&self.calls).contains_key(&room) { return }
                        let gen = self.gen.fetch_add(1, Ordering::SeqCst);
                        lock(&self.calls).insert(room, Call { peer: *fp, outgoing: false, kind: "video".into(), phase: Phase::Setup,
                            started: None, chan: Some(ch), since: now_ms(), answered: 0, gen });
                        self.send_raw(fp, reply);
                    }
                    Err(e) => eprintln!("video: refused a call from a contact: {e}"),
                }
            }
            "vc.hello2" => {
                let Some(room) = room_of(&v) else { return };
                let Some(cert) = self.cert_of(fp) else { return };
                let st = lock(&self.calls).get_mut(&room).filter(|c| c.peer == *fp).and_then(|c| c.started.take());
                let Some(st) = st else { return };
                match st.finish(&v, &cert, &mut lock(&self.replay), now_ms()) {
                    Ok(ch) => {
                        let kind = {
                            let mut calls = lock(&self.calls);
                            let Some(c) = calls.get_mut(&room) else { return };
                            c.chan = Some(ch);
                            c.phase = Phase::Ringing;
                            c.kind.clone()
                        };
                        self.send_body(&room, json!({"t":"video.ring","kind":kind,"name":self.hub.name}));
                        self.emit(json!({"t":"vcall.progress","room":b64(&room),"fp":b64(fp),"name":self.name_of(fp),"state":"ringing","outgoing":true,"kind":kind}));
                    }
                    Err(e) => { self.refuse(&room, e); self.end(&room, "verify", false); }
                }
            }
            "vc.env" => {
                let Some(room) = room_of(&v) else { return };
                let body = {
                    let mut calls = lock(&self.calls);
                    let Some(c) = calls.get_mut(&room).filter(|c| c.peer == *fp) else { return };
                    let Some(ch) = c.chan.as_mut() else { return };
                    ch.open(&v)
                };
                match body {
                    Ok(b) => self.body(fp, &room, b),
                    Err(e) => self.refuse(&room, e),
                }
            }
            _ => {}
        }
    }
    fn body(&self, fp: &Fingerprint, room: &Room, b: Value) {
        let r = b64(room);
        let name = self.name_of(fp);
        match b["t"].as_str().unwrap_or("") {
            "video.ring" => {
                let kind = if b["kind"] == "audio" { "audio" } else { "video" };
                let busy = self.busy_elsewhere.load(Ordering::SeqCst)
                    || lock(&self.calls).iter().any(|(k, c)| k != room && c.chan.is_some() && matches!(c.phase, Phase::Ringing | Phase::Connecting | Phase::Active));
                if busy {
                    self.end(room, "busy", true);
                    return;
                }
                if let Some(c) = lock(&self.calls).get_mut(room) { c.phase = Phase::Ringing; c.kind = kind.into(); }
                self.emit(json!({"t":"vcall.incoming","room":r,"fp":b64(fp),"name":name,"kind":kind}));
            }
            "video.accept" => {
                let ok = lock(&self.calls).get_mut(room).filter(|c| c.outgoing && c.phase == Phase::Ringing)
                    .map(|c| { c.phase = Phase::Connecting; c.answered = now_ms(); }).is_some();
                if ok {
                    self.emit(json!({"t":"vcall.accepted","room":r,"fp":b64(fp),"name":name,"audioOnly":b["audioOnly"] == true}));
                }
            }
            "video.decline" | "video.busy" | "video.hangup" => {
                let reason = match b["t"].as_str() { Some("video.decline") => "declined", Some("video.busy") => "busy", _ => "hangup" };
                let reason = if b["reason"] == "verify" { "verify" } else { reason };
                self.end(room, reason, false);
            }
            t @ ("video.offer" | "video.answer") => {
                let Some(cert) = self.cert_of(fp) else { return };
                let sdp = b["sdp"].as_str().unwrap_or("");
                let role = if t == "video.offer" { 0 } else { 1 };
                let check = {
                    let calls = lock(&self.calls);
                    let Some(c) = calls.get(room) else { return };
                    // Offers come from the caller, answers from the callee, and only after the answer to the ring.
                    if (role == 0) == c.outgoing || c.phase != Phase::Connecting { return }
                    c.chan.as_ref().map(|ch| ch.check_bind(&cert, role, sdp, &b["bind"], &mut lock(&self.replay), now_ms()))
                };
                match check {
                    Some(Ok(())) => self.emit(json!({"t": if role == 0 { "vcall.offer" } else { "vcall.answer" }, "room": r, "sdp": sdp})),
                    Some(Err(e)) => { eprintln!("video: refused the {t}: {e}"); self.end(room, "verify", true); }
                    None => {}
                }
            }
            "video.ice" | "video.state" | "video.share" => {
                let mut e = b.clone();
                e["t"] = json!(format!("vcall.{}", &b["t"].as_str().unwrap_or("")[6..]));
                e["room"] = json!(r);
                self.emit(e);
            }
            _ => {}
        }
    }
    /// For tests: a message as if it came from this contact's connection.
    #[doc(hidden)]
    pub fn inject(&self, fp: &Fingerprint, v: Value) {
        self.handle(fp, v)
    }
}

/// host:port on a local network: private, loopback, link-local or carrier-grade NAT addresses.
pub fn is_local_addr(a: &str) -> bool {
    use std::net::{IpAddr, SocketAddr};
    match a.parse::<SocketAddr>().map(|s| s.ip()) {
        Ok(IpAddr::V4(v)) => v.is_private() || v.is_loopback() || v.is_link_local() || (v.octets()[0] == 100 && (v.octets()[1] & 0xc0) == 64),
        Ok(IpAddr::V6(v)) => v.is_loopback() || (v.segments()[0] & 0xfe00) == 0xfc00 || (v.segments()[0] & 0xffc0) == 0xfe80,
        Err(_) => false,
    }
}

fn base64_room(v: &Value) -> Option<Room> {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
    B64.decode(v.as_str()?).ok()?.try_into().ok()
}
pub fn room_from(s: &str) -> Option<Room> {
    base64_room(&json!(s))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pairing_vectors() {
        let v: Value = serde_json::from_str(include_str!("../../testvectors/video-v1.json")).unwrap();
        let p = &v["peerPairing"];
        let g = |k: &str| unb64_32(p[k].as_str().unwrap()).unwrap();
        let (fa, fb) = (unb64_32(v["fpA"].as_str().unwrap()).unwrap(), unb64_32(v["fpB"].as_str().unwrap()).unwrap());
        let s = g("secret");
        assert_eq!(pair_proof(&s, "tl1-peer-b", &fa, &fb), g("proofB"));
        assert_eq!(pair_proof(&s, "tl1-peer-a", &fa, &fb), g("proofA"));
        assert_eq!(pair_commit(&g("nonceB")), g("commitB"));
        assert_eq!(pair_code(&fa, &fb, &g("nonceA"), &g("nonceB")), p["code"].as_str().unwrap());
    }
    #[test]
    fn local_addresses() {
        for a in ["192.168.1.4:47111", "10.0.0.2:1", "127.0.0.1:5", "100.64.1.1:9", "[fe80::1]:4", "[fd00::2]:4"] { assert!(is_local_addr(a), "{a}"); }
        for a in ["203.0.113.4:47111", "[2001:db8::1]:4", "laptop.example.test:47111"] { assert!(!is_local_addr(a), "{a}"); }
    }
    #[test]
    fn qr_round_trip_and_bad_codes() {
        let q = format!("tetherlink://peer?v=1&fp={}&s={}&n={}&a={}", b64(&[1; 32]), b64(&[2; 32]), percent("Sam's laptop"), percent("192.0.2.4:47111,junk"));
        let p = PeerQr::parse(&q).unwrap();
        assert_eq!((p.fp, p.secret, p.name.as_str(), p.addrs), ([1; 32], [2; 32], "Sam's laptop", vec!["192.0.2.4:47111".to_string()]));
        assert!(PeerQr::parse("tetherlink://pair?v=1").is_err(), "a phone pairing code is not a contact code");
        assert!(PeerQr::parse(&q.replace("v=1", "v=2")).is_err());
    }
}
