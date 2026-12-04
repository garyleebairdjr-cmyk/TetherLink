//! Video-call contacts and call signaling between Tether Link installs. See docs/VIDEO_DESIGN.md.
//!
//! This listener is separate from the phone link's ([`crate::hub::Hub`]): its own port, its own
//! table (`contacts_v`), its own messages. A contact can never be taken for the phone, and the
//! phone link never accepts a contact. Media is not handled here: an engine (str0m on Linux, the
//! webview elsewhere, libwebrtc on Android) makes and takes SDP through [`Peers`]'s events and calls.
use crate::{
    conf::{self, Applied, Conf, ConfId, Invite, KnockOutcome, Mode},
    frame,
    hub::{now_ms, Hub},
    identity::{fingerprint, Fingerprint},
    pairing::{b64, random32, same, unb64_32},
    peer::{self, Channel, Refused, Replay, Room, Started},
    proto, sframe, signal::{self, SignalUrl}, tls, Result,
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
    /// The group call this leg belongs to (or, while it rings, the one it invites to).
    conf: Option<ConfId>,
    conf_mode: Mode,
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
/// This device's connection to the group-call server (SFU), while the call uses one.
struct SfuConn {
    gen: u64,
    tx: mpsc::Sender<Value>,
    /// Who sits in which seat on the server (the seat decides where their media arrives).
    seats: HashMap<Fingerprint, u32>,
    /// The host was seen on the server; `host_gone` counts its seat's absences (see `watch_host`).
    host_seen: bool,
    host_gone: Option<u64>,
}
/// How long the host's seat on a group-call server may stay empty before the host counts as gone.
pub const HOST_GONE: Duration = Duration::from_secs(20);
/// This device joining someone's group call with a link, until it is let in.
struct Joining {
    invite: Invite,
    /// The knock's id and key.
    room: [u8; 16],
    key: [u8; 32],
    /// The host's certificate, once the host let us in.
    host_cert: Option<Vec<u8>>,
    /// The signaling server to go back to after the call, if the link's one replaced it.
    restore_signal: Option<Option<SignalUrl>>,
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
    /// The group call this device is in (one at a time).
    conf: Mutex<Option<Conf>>,
    joining: Mutex<Option<Joining>>,
    signal_url: Mutex<Option<SignalUrl>>,
    /// The signaling server to go back to when a group call joined with a link ends.
    signal_restore: Mutex<Option<Option<SignalUrl>>>,
    /// The group-call server connection, this device's join token for it, and (host) the server
    /// set in Settings with its secret.
    sfu: Mutex<Option<SfuConn>>,
    sfu_token: Mutex<Option<String>>,
    sfu_cfg: Mutex<Option<(String, Vec<u8>)>>,
    this: std::sync::Weak<Peers>,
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
        "removed" => "The host removed you from the call.",
        "ended" => "The host ended the call for everyone.",
        _ => "Call ended",
    }
}

impl Peers {
    pub fn new(hub: Arc<Hub>) -> Arc<Self> {
        Arc::new_cyclic(|this| Self {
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
            conf: Default::default(),
            joining: Default::default(),
            signal_url: Default::default(),
            signal_restore: Default::default(),
            sfu: Default::default(),
            sfu_token: Default::default(),
            sfu_cfg: Default::default(),
            this: this.clone(),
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
    /// The certificate to check this key against: a contact's, or one the current group call
    /// vouches for (its host's roster, guests waiting at this host, the host we are joining).
    fn cert_of(&self, fp: &Fingerprint) -> Option<Vec<u8>> {
        if let Some(c) = self.hub.store().vcontact(fp).ok().flatten() { return Some(c.cert) }
        if let Some(c) = lock(&self.conf).as_ref().and_then(|c| c.cert_of(fp)) { return Some(c) }
        lock(&self.joining).as_ref().filter(|j| j.invite.host == *fp).and_then(|j| j.host_cert.clone())
    }
    fn is_contact(&self, fp: &Fingerprint) -> bool {
        self.hub.store().vcontact(fp).ok().flatten().is_some()
    }
    fn name_of(&self, fp: &Fingerprint) -> String {
        if let Some(c) = self.hub.store().vcontact(fp).ok().flatten() { return c.name }
        let g = lock(&self.conf);
        if let Some(m) = g.as_ref().and_then(|c| c.member(fp)) { return m.name.clone() }
        if let Some(w) = g.as_ref().and_then(|c| c.waiting.iter().find(|w| w.fp == *fp)) { return w.name.clone() }
        drop(g);
        if lock(&self.joining).as_ref().is_some_and(|j| j.invite.host == *fp) { return "Host".into() }
        "Unknown".into()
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
        // A guest with an invite to the group call this device hosts: keep the connection for the
        // knock and the call, but only when the knock names an invite that still works.
        if first["t"] == "vc.knock" && self.knock_plausible(&first, &fp) {
            drop(slot);
            return self.link(fp, tls, Some(first)).await;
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
        *lock(&self.signal_url) = url.clone();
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
                if matches!(v["t"].as_str(), Some("vc.hello" | "vc.hello2" | "vc.env" | "vc.knock" | "vc.knock2"))
                    && server.send(json!({"t":"sig.to","to":b64(&fp),"m":v})).await.is_err() {
                    break;
                }
            }
        });
        self.emit(json!({"t":"vcontacts"}));
    }
    async fn signal_session(self: Arc<Self>, c: tokio_rustls::client::TlsStream<TcpStream>) -> Result<()> {
        let (tx, mut rx) = mpsc::channel::<Value>(128);
        // At once, so the server counts us as here without waiting.
        let _ = tx.try_send(json!({"t":"ping"}));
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
                                if !matches!(m["t"].as_str(), Some("vc.hello" | "vc.hello2" | "vc.env" | "vc.knock" | "vc.knock2")) { continue }
                                let knock = (m["t"] == "vc.knock" && self.knock_plausible(&m, &fp))
                                    || (m["t"] == "vc.knock2" && lock(&self.joining).as_ref().is_some_and(|j| j.invite.host == fp));
                                if !knock && self.cert_of(&fp).is_none() {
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
        // Our addresses only to contacts, not to a guest or a host we are only in a call with.
        if self.is_contact(&fp) {
            let _ = tx.try_send(json!({"t":"peer.hello","v":1,"addrs":*lock(&self.addrs)}));
        }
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
        if let Some(l) = lock(&self.links).get(fp) {
            return l.tx.try_send(v).is_ok();
        }
        // A member of our group call we have no connection to: the host passes it on. It stays
        // signed and encrypted between the two of us; the host only sees that it goes by.
        let host = {
            let g = lock(&self.conf);
            match g.as_ref() {
                Some(c) if !c.is_host() && c.has(fp) && matches!(v["t"].as_str(), Some("vc.hello" | "vc.hello2" | "vc.env")) => c.host,
                _ => return false,
            }
        };
        match self.leg_with(&host) {
            Some(r) => self.send_body(&r, json!({"t":"conf.fwd","to":b64(fp),"m":v})),
            None => false,
        }
    }
    /// The room of this device's leg with `fp` in the current group call.
    fn leg_with(&self, fp: &Fingerprint) -> Option<Room> {
        let id = lock(&self.conf).as_ref().map(|c| c.id)?;
        lock(&self.calls).iter().find(|(_, c)| c.peer == *fp && c.conf == Some(id) && c.chan.is_some()).map(|(r, _)| *r)
    }
    /// Every leg of the current group call that is set up, with whom.
    fn legs(&self) -> Vec<(Room, Fingerprint)> {
        let Some(id) = lock(&self.conf).as_ref().map(|c| c.id) else { return vec![] };
        lock(&self.calls).iter().filter(|(_, c)| c.conf == Some(id) && c.chan.is_some()).map(|(r, c)| (*r, c.peer)).collect()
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
        self.busy_elsewhere.load(Ordering::SeqCst) || lock(&self.conf).is_some()
            || lock(&self.calls).values().any(|c| matches!(c.phase, Phase::Ringing | Phase::Connecting | Phase::Active) && c.chan.is_some())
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
            phase: Phase::Setup, started: None, chan: None, since: now_ms(), answered: 0, gen, conf: None, conf_mode: Mode::Mesh });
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
        // An invite to a contact's group call: this device joins that room.
        let invite = lock(&self.calls).get(room).filter(|c| !c.outgoing && c.phase == Phase::Ringing).and_then(|c| c.conf.map(|id| (id, c.peer, c.conf_mode)));
        if let Some((id, host, mode)) = invite {
            let mut g = lock(&self.conf);
            if g.is_some() { return false }
            *g = Some(Conf::joined(id, host, self.me(), mode));
        }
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
    /// Trickled ICE candidates and media state ("video.ice", "video.state", "video.share"), and
    /// "video.view": pause or resume sending this leg our camera (its tile is off the other screen).
    pub fn send_extra(&self, room: &Room, mut body: Value) -> bool {
        let t = body["t"].as_str().unwrap_or("");
        if !["video.ice", "video.state", "video.share", "video.view"].contains(&t) { return false }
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
        // A group call is one line in the history, from the leg with its host (or, for the host, none).
        let in_conf = c.conf.is_some_and(|id| lock(&self.conf).as_ref().is_some_and(|k| k.id == id));
        let log = c.conf.is_none() || !in_conf || lock(&self.conf).as_ref().is_some_and(|k| !k.is_host() && k.host == c.peer);
        if log {
            let kind = if c.conf.is_some() { "group" } else { c.kind.as_str() };
            let _ = self.hub.store().vcall_log(&c.peer, c.since, now, if c.outgoing { "out" } else { "in" }, kind, result);
        }
        self.emit(json!({"t":"vcall.ended","room":b64(room),"fp":b64(&c.peer),"reason":reason,"words":reason_words(reason),
                         "secs": if c.answered > 0 { (now - c.answered) / 1000 } else { 0 }, "conf": c.conf.map(|k| b64(&k))}));
        if let Some(id) = c.conf.filter(|_| in_conf) {
            self.leg_ended(&id, &c.peer);
        }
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
                            started: None, chan: Some(ch), since: now_ms(), answered: 0, gen, conf: None, conf_mode: Mode::Mesh });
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
                // The replay lock is let go before the calls lock is taken: elsewhere they are taken the other
                // way round, and holding both here deadlocked when two legs of a group call set up at once.
                let done = st.finish(&v, &cert, &mut lock(&self.replay), now_ms());
                match done {
                    Ok(ch) => {
                        let (kind, conf) = {
                            let mut calls = lock(&self.calls);
                            let Some(c) = calls.get_mut(&room) else { return };
                            c.chan = Some(ch);
                            c.phase = Phase::Ringing;
                            (c.kind.clone(), c.conf)
                        };
                        let mut ring = json!({"t":"video.ring","kind":kind,"name":self.hub.name});
                        if let Some(info) = conf.and_then(|id| self.ring_info(&id)) { ring["conf"] = info; }
                        self.send_body(&room, ring);
                        self.emit(json!({"t":"vcall.progress","room":b64(&room),"fp":b64(fp),"name":self.name_of(fp),"state":"ringing","outgoing":true,"kind":kind,"conf":conf.map(|c| b64(&c))}));
                    }
                    Err(e) => { self.refuse(&room, e); self.end(&room, "verify", false); }
                }
            }
            "vc.knock" => self.on_knock(fp, &v),
            "vc.knock2" => self.on_knock_answer(fp, &v),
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
            "video.ring" if b["conf"].is_object() => self.on_conf_ring(fp, room, &b),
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
                    let conf = lock(&self.calls).get(room).and_then(|c| c.conf);
                    self.emit(json!({"t":"vcall.accepted","room":r,"fp":b64(fp),"name":name,"audioOnly":b["audioOnly"] == true,"conf":conf.map(|c| b64(&c))}));
                    if let Some(id) = conf { self.conf_leg_accepted(&id, fp, room); self.emit_conf(); }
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
            t if t.starts_with("conf.") => self.on_conf_body(fp, room, &b),
            "video.ice" | "video.state" | "video.share" | "video.view" => {
                let mut e = b.clone();
                e["t"] = json!(format!("vcall.{}", &b["t"].as_str().unwrap_or("")[6..]));
                e["room"] = json!(r);
                if self.sfu_leg(room) {
                    e["room"] = json!(format!("s:{}", b64(fp)));
                    if matches!(b["t"].as_str(), Some("video.share" | "video.state")) { self.relay(fp, &b); }
                }
                self.emit(e);
            }
            _ => {}
        }
    }
    /// For tests: sends any body on a call's encrypted channel, as a misbehaving install could.
    #[doc(hidden)]
    pub fn send_body_for_tests(&self, room: &Room, body: Value) -> bool {
        self.send_body(room, body)
    }
    /// For tests: a message as if it came from this contact's connection.
    #[doc(hidden)]
    pub fn inject(&self, fp: &Fingerprint, v: Value) {
        self.handle(fp, v)
    }
}

// ---- group calls ----
/// How long a group call's leg between two members may take to answer before it is given up.
const LEG_SETUP: Duration = Duration::from_secs(20);
fn short_words(v: &Value) -> String {
    v.as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(200).collect()
}

impl Peers {
    fn arc(&self) -> Option<Arc<Self>> {
        self.this.upgrade()
    }
    fn me_member(&self) -> conf::Member {
        conf::Member { fp: self.me(), cert: self.hub.identity.cert.clone(), name: self.hub.name.clone(), guest: false, addrs: lock(&self.addrs).clone(), order: 0 }
    }
    /// What the window shows about the group call (no keys, no certificates), with each person's leg.
    pub fn conf_state(&self) -> Value {
        let mut legs: HashMap<String, String> = self.legs().into_iter().map(|(r, f)| (b64(&f), b64(&r))).collect();
        let g = lock(&self.conf);
        let Some(c) = g.as_ref() else { return Value::Null };
        let mut v = c.state(now_ms());
        if c.mode == Mode::Sfu {
            // Through the server, each person's media arrives on their seat ("s:" and their key).
            let seats: HashMap<String, u32> = lock(&self.sfu).as_ref().map(|s| s.seats.iter().filter(|(f, _)| **f != c.me && c.has(f)).map(|(f, n)| (b64(f), *n)).collect()).unwrap_or_default();
            if lock(&self.sfu).is_some() { legs = seats.keys().map(|f| (f.clone(), format!("s:{f}"))).collect(); }
            v["seats"] = json!(seats);
            v["sfuReady"] = json!(lock(&self.sfu_token).is_some());
            v["sfuUp"] = json!(lock(&self.sfu).is_some());
        }
        v["sfuSet"] = json!(lock(&self.sfu_cfg).is_some());
        v["legs"] = json!(legs);
        v
    }
    fn emit_conf(&self) {
        let s = self.conf_state();
        self.emit(json!({"t":"vconf","state":s}));
    }
    /// The room's media key and its number (for frame encryption with a group-call server).
    pub fn conf_key(&self) -> Option<(ConfId, u32, [u8; 32])> {
        lock(&self.conf).as_ref().and_then(|c| c.key.map(|k| (c.id, c.epoch, k)))
    }
    /// What a ring says about the group call it invites to, or that it is a leg of.
    fn ring_info(&self, id: &ConfId) -> Option<Value> {
        let g = lock(&self.conf);
        let c = g.as_ref().filter(|c| c.id == *id)?;
        Some(json!({"id": b64(&c.id), "host": b64(&c.host), "mode": c.mode.as_str(), "count": c.members.len(),
                    "names": c.members.iter().take(6).map(|m| m.name.clone()).collect::<Vec<_>>()}))
    }

    /// Starts a group call hosted here. With `from`, the 1:1 call in progress becomes its first leg.
    pub fn conf_start(&self, from: Option<&Room>) -> Result<String> {
        let mut g = lock(&self.conf);
        if g.is_some() { return Err(proto("You are already in a group call.")) }
        let mut c = Conf::host_new(self.me_member(), Mode::Mesh);
        let id = c.id;
        let first = match from {
            Some(r) => {
                let calls = lock(&self.calls);
                let call = calls.get(r).filter(|k| k.chan.is_some() && k.conf.is_none()).ok_or_else(|| proto("That call is over."))?;
                let peer = call.peer;
                drop(calls);
                let cert = self.cert_of(&peer).ok_or_else(|| proto("not a contact"))?;
                let addrs = self.hub.store().vcontact(&peer).ok().flatten().map(|k| k.addrs).unwrap_or_default();
                c.add_contact(peer, cert, self.name_of(&peer), addrs).map_err(conf::words)?;
                Some(*r)
            }
            None => None,
        };
        *g = Some(c);
        drop(g);
        if let Some(r) = first {
            if let Some(k) = lock(&self.calls).get_mut(&r) { k.conf = Some(id); }
            self.broadcast_room();
        }
        self.emit_conf();
        Ok(b64(&id))
    }
    /// The host invites a contact with one tap: it rings there like a call.
    pub async fn conf_invite(self: &Arc<Self>, fp: &Fingerprint) -> Result<()> {
        let id = {
            let g = lock(&self.conf);
            let c = g.as_ref().ok_or_else(|| proto("No group call is in progress."))?;
            if !c.is_host() { return Err(proto("Only the host can add people.")) }
            if c.has(fp) { return Err(proto("Already in the call.")) }
            c.can_add().map_err(conf::words)?;
            c.id
        };
        if !self.is_contact(fp) { return Err(proto("not a contact")) }
        self.call_leg(*fp, id, true).await.map(|_| ())
    }
    /// Sets up a leg of the group call to `fp`: the host inviting someone (`invite`), or a member
    /// connecting to another member.
    async fn call_leg(self: &Arc<Self>, fp: Fingerprint, id: ConfId, invite: bool) -> Result<Room> {
        let room = peer::random_room();
        let gen = self.gen.fetch_add(1, Ordering::SeqCst);
        let host = lock(&self.conf).as_ref().is_some_and(|c| c.is_host());
        lock(&self.calls).insert(room, Call { peer: fp, outgoing: true, kind: "video".into(), phase: Phase::Setup, started: None, chan: None,
            since: now_ms(), answered: 0, gen, conf: Some(id), conf_mode: Mode::Mesh });
        let linked = lock(&self.links).contains_key(&fp);
        // A contact can be dialled directly; anyone else in the call is reached through its host.
        if !linked && (host || invite) && (!self.is_contact(&fp) || self.connect(&fp).await.is_err()) {
            self.end(&room, "offline", false);
            return Err(proto("not online"));
        }
        let (st, hello) = Started::new(&self.hub.identity, &fp, room, now_ms())?;
        if let Some(c) = lock(&self.calls).get_mut(&room) { c.started = Some(st); } else { return Err(proto("cancelled")) }
        if !self.send_raw(&fp, hello) {
            self.end(&room, "offline", false);
            return Err(proto("not online"));
        }
        let me = self.clone();
        let wait = if invite { *lock(&self.ring_for) } else { LEG_SETUP };
        tokio::spawn(async move {
            tokio::time::sleep(wait).await;
            let waiting = lock(&me.calls).get(&room).is_some_and(|c| c.gen == gen && matches!(c.phase, Phase::Setup | Phase::Ringing));
            if waiting { me.end(&room, "no-answer", true); }
        });
        Ok(room)
    }
    /// A ring that names a group call.
    fn on_conf_ring(&self, fp: &Fingerprint, room: &Room, b: &Value) {
        let info = &b["conf"];
        let Some(id) = info["id"].as_str().and_then(conf::conf_from) else { return };
        let mode = Mode::parse(info["mode"].as_str().unwrap_or(""));
        let member_leg = lock(&self.conf).as_ref().is_some_and(|c| c.id == id && c.has(fp) && !c.ended);
        let host_leg = !member_leg && lock(&self.joining).as_ref().is_some_and(|j| j.invite.conf == id && j.invite.host == *fp && j.host_cert.is_some());
        if member_leg || host_leg {
            if host_leg {
                let mut g = lock(&self.conf);
                if g.is_some() { drop(g); self.end(room, "busy", true); return }
                let j = lock(&self.joining).take();
                let mut c = Conf::joined(id, *fp, self.me(), mode);
                c.host_cert = j.as_ref().and_then(|j| j.host_cert.clone());
                *g = Some(c);
                drop(g);
                if let Some(r) = j.and_then(|j| j.restore_signal) { *lock(&self.signal_restore) = Some(r); }
            }
            // Someone already in our call: no ringing, the leg just connects.
            if let Some(c) = lock(&self.calls).get_mut(room) { c.conf = Some(id); c.conf_mode = mode; c.phase = Phase::Connecting; c.answered = now_ms(); }
            self.send_body(room, json!({"t":"video.accept","audioOnly":false}));
            self.emit(json!({"t":"vcall.leg","room":b64(room),"fp":b64(fp),"name":self.name_of(fp),"conf":b64(&id)}));
            self.emit_conf();
            return;
        }
        let busy = self.busy_elsewhere.load(Ordering::SeqCst) || lock(&self.conf).is_some()
            || lock(&self.calls).iter().any(|(k, c)| k != room && c.chan.is_some() && matches!(c.phase, Phase::Ringing | Phase::Connecting | Phase::Active));
        if busy || !self.is_contact(fp) {
            self.end(room, "busy", true);
            return;
        }
        // A contact invites us to their group call: it rings, and the user decides.
        if let Some(c) = lock(&self.calls).get_mut(room) { c.phase = Phase::Ringing; c.conf = Some(id); c.conf_mode = mode; }
        let names: Vec<String> = info["names"].as_array().map(|a| a.iter().take(6).map(short_words).collect()).unwrap_or_default();
        self.emit(json!({"t":"vcall.incoming","room":b64(room),"fp":b64(fp),"name":self.name_of(fp),"kind":"video",
                         "conf":{"id":b64(&id),"count":info["count"].as_u64().unwrap_or(0),"names":names,"mode":mode.as_str()}}));
    }
    /// The host: an invited contact answered, or a guest's leg connected.
    fn conf_leg_accepted(&self, id: &ConfId, fp: &Fingerprint, room: &Room) {
        let added = {
            let mut g = lock(&self.conf);
            let Some(c) = g.as_mut().filter(|c| c.id == *id && c.is_host()) else { return };
            if c.has(fp) { Ok(()) } else {
                let cert = self.hub.store().vcontact(fp).ok().flatten();
                match cert {
                    Some(k) => c.add_contact(*fp, k.cert, k.name, k.addrs).map(|_| ()),
                    None => Err("not a contact"),
                }
            }
        };
        if let Err(why) = added {
            self.emit(json!({"t":"vconf.note","words":why}));
            self.end(room, "busy", true);
            return;
        }
        self.broadcast_room();
        self.emit_conf();
    }
    /// The host tells every member who is in and the current media key.
    fn broadcast_room(&self) {
        let (roster, key, members, sfu) = {
            let g = lock(&self.conf);
            let Some(c) = g.as_ref().filter(|c| c.is_host()) else { return };
            let sfu = (c.mode == Mode::Sfu).then(|| lock(&self.sfu_cfg).clone()).flatten().map(|(_, secret)| (c.id, secret));
            (c.roster(), c.key_msg(), c.members.iter().map(|m| m.fp).collect::<Vec<_>>(), sfu)
        };
        // Through a group-call server: everyone gets a join token for their own key, made here.
        let token = |fp: Fingerprint, host: bool| sfu.as_ref().map(|(id, secret)| {
            sframe::Token { room: *id, fp, expires: now_ms() + sframe::TOKEN_MS, host }.sign(secret)
        });
        if let Some(t) = token(self.me(), true) { *lock(&self.sfu_token) = Some(t); }
        for (room, fp) in self.legs() {
            if members.contains(&fp) {
                self.send_body(&room, roster.clone());
                if let Some(k) = &key { self.send_body(&room, k.clone()); }
                if let (Some(t), Some((id, _))) = (token(fp, false), &sfu) { self.send_body(&room, json!({"t":"conf.token","conf":b64(id),"token":t})); }
            }
        }
    }
    fn to_all_legs(&self, body: &Value) {
        for (room, _) in self.legs() { self.send_body(&room, body.clone()); }
    }
    /// In a call through the server, the link to the host carries no media, so nothing else
    /// notices a host that vanished (its app quit, its network went): when the host's seat on the
    /// server has been empty for HOST_GONE, its link is taken as ended.
    fn watch_host(self: &Arc<Self>, gen: u64) {
        let Some(host) = lock(&self.conf).as_ref().filter(|c| !c.is_host()).map(|c| c.host) else { return };
        let mark = {
            let mut g = lock(&self.sfu);
            let Some(c) = g.as_mut().filter(|c| c.gen == gen) else { return };
            if c.seats.contains_key(&host) { c.host_seen = true; c.host_gone = None; return }
            if !c.host_seen || c.host_gone.is_some() { return }
            let m = rand::random::<u64>();
            c.host_gone = Some(m);
            m
        };
        let me = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(HOST_GONE).await;
            if !lock(&me.sfu).as_ref().is_some_and(|c| c.gen == gen && c.host_gone == Some(mark)) { return }
            eprintln!("video: the host left the group-call server and did not come back");
            let rooms: Vec<Room> = me.legs().into_iter().filter(|(_, f)| *f == host).map(|(r, _)| r).collect();
            for r in rooms { me.end(&r, "offline", false); }
        });
    }
    /// A leg of the group call ended.
    fn leg_ended(&self, id: &ConfId, fp: &Fingerprint) {
        let (host, gone_host) = {
            let mut g = lock(&self.conf);
            let Some(c) = g.as_mut().filter(|c| c.id == *id) else { return };
            if c.is_host() { (c.left(fp), false) } else {
                if *fp == c.host { c.host_left = true; }
                (false, *fp == c.host)
            }
        };
        if host { self.broadcast_room(); }
        let _ = gone_host;
        // A member with no legs left is alone: the call is over for it.
        let alone = lock(&self.conf).as_ref().is_some_and(|c| !c.is_host()) && self.legs().is_empty()
            && !lock(&self.calls).values().any(|c| c.conf == Some(*id));
        if alone { self.conf_over("hangup"); } else { self.emit_conf(); }
    }
    /// This device is out of the group call: its legs end, the room is forgotten.
    fn conf_over(&self, reason: &str) {
        let legs: Vec<Room> = { let id = lock(&self.conf).as_ref().map(|c| c.id); lock(&self.calls).iter().filter(|(_, c)| c.conf.is_some() && c.conf == id).map(|(r, _)| *r).collect() };
        let was = lock(&self.conf).take().is_some();
        self.sfu_close();
        for r in legs { self.end(&r, "hangup", true); }
        self.restore_signal();
        if was {
            self.emit(json!({"t":"vconf.ended","reason":reason,"words":reason_words(reason)}));
            self.emit_conf();
        }
    }
    fn restore_signal(&self) {
        let back = lock(&self.joining).take().and_then(|j| j.restore_signal);
        let back = back.or_else(|| lock(&self.signal_restore).take());
        if let (Some(url), Some(me)) = (back, self.arc()) { me.set_signal(url); }
    }

    /// Messages about the group call on a leg: from the host (checked), or chat, hands and passing on.
    fn on_conf_body(&self, fp: &Fingerprint, room: &Room, b: &Value) {
        let mut leg_conf = lock(&self.calls).get(room).and_then(|c| c.conf);
        match b["t"].as_str().unwrap_or("") {
            "conf.chat" => {
                let text: String = b["text"].as_str().unwrap_or("").chars().filter(|c| !c.is_control() || *c == '\n').take(2000).collect();
                if text.trim().is_empty() { return }
                self.emit(json!({"t":"vconf.chat","room":b64(room),"from":b64(fp),"name":self.name_of(fp),"text":text,"ts":now_ms(),"id":short_words(&b["id"])}));
                self.relay(fp, b);
            }
            "conf.hand" => if leg_conf.is_some() { self.emit(json!({"t":"vconf.hand","from":b64(fp),"up":b["up"] == true})); self.relay(fp, b); },
            "conf.relay" => self.on_relay(fp, b),
            "conf.token" => {
                let ok = lock(&self.conf).as_ref().is_some_and(|c| leg_conf == Some(c.id) && c.host == *fp && !c.is_host() && b["conf"].as_str() == Some(&b64(&c.id)));
                let t: String = b["token"].as_str().unwrap_or("").chars().take(2000).collect();
                if ok && !t.is_empty() {
                    let first = lock(&self.sfu_token).replace(t).is_none();
                    if first { self.emit_conf(); }
                }
            }
            "conf.fwd" => self.on_forward(fp, b),
            "conf.leave" => {}
            _ => {
                // The other side of a 1:1 call made it a group call: this device joins that room.
                if b["t"] == "conf.roster" && leg_conf.is_none() && lock(&self.conf).is_none() {
                    let Some(id) = b["conf"].as_str().and_then(conf::conf_from) else { return };
                    if b["host"].as_str() != Some(&b64(fp)) { return }
                    *lock(&self.conf) = Some(Conf::joined(id, *fp, self.me(), Mode::parse(b["mode"].as_str().unwrap_or(""))));
                    if let Some(c) = lock(&self.calls).get_mut(room) { c.conf = Some(id); }
                    leg_conf = Some(id);
                }
                let r = {
                    let mut g = lock(&self.conf);
                    match g.as_mut() { Some(c) if leg_conf == Some(c.id) => c.apply(fp, b), _ => return }
                };
                match r {
                    Err(e) => eprintln!("video: refused a group call message that only the host may send: {e}"),
                    Ok(Applied::Roster { left, .. }) => {
                        for f in left {
                            if let Some(r) = self.leg_with(&f) { self.end(&r, "hangup", false); }
                        }
                        self.dial_members();
                        self.emit_conf();
                    }
                    Ok(Applied::Removed(f)) => {
                        if let Some(r) = self.leg_with(&f) { self.end(&r, "hangup", true); }
                        self.emit_conf();
                    }
                    Ok(Applied::RemovedMe) => self.conf_over("removed"),
                    Ok(Applied::Ended) => self.conf_over("ended"),
                    Ok(Applied::MuteAll) => self.emit(json!({"t":"vconf.muteall","words":"The host muted everyone. Unmute when you want to talk."})),
                    Ok(Applied::Mode(Mode::Sfu)) => {
                        // Media now goes through the server: the legs to other members are not needed.
                        let host = lock(&self.conf).as_ref().map(|c| c.host);
                        for (r, f) in self.legs() { if Some(f) != host { self.end(&r, "hangup", true); } }
                        self.emit_conf();
                    }
                    Ok(Applied::Key(_) | Applied::Locked(_) | Applied::Mode(_)) => self.emit_conf(),
                }
            }
        }
    }
    /// After a roster: set up the legs to the members who joined before this device.
    fn dial_members(&self) {
        let (id, list) = {
            let g = lock(&self.conf);
            let Some(c) = g.as_ref().filter(|c| !c.ended) else { return };
            (c.id, c.to_dial())
        };
        let have: Vec<Fingerprint> = lock(&self.calls).values().filter(|c| c.conf == Some(id)).map(|c| c.peer).collect();
        let Some(me) = self.arc() else { return };
        for m in list.into_iter().filter(|m| !have.contains(&m.fp)) {
            let me = me.clone();
            tokio::spawn(async move {
                if let Err(e) = me.call_leg(m.fp, id, false).await { eprintln!("video: a group call leg did not start: {e}"); }
            });
        }
    }
    /// `conf.fwd`: the host passes call setup between two members; a member receives it.
    fn on_forward(&self, fp: &Fingerprint, b: &Value) {
        let m = b["m"].clone();
        if !matches!(m["t"].as_str(), Some("vc.hello" | "vc.hello2" | "vc.env")) { return }
        let (host, ok_to, from) = {
            let g = lock(&self.conf);
            let Some(c) = g.as_ref() else { return };
            if c.is_host() {
                let Ok(to) = unb64_32(b["to"].as_str().unwrap_or("")) else { return };
                // Only between two members, and only as the one it says it is from.
                let ok = c.has(fp) && c.has(&to) && m["from"].as_str() == Some(&b64(fp)) && m["to"].as_str() == Some(&b64(&to));
                (true, ok.then_some(to), *fp)
            } else {
                let Ok(from) = unb64_32(b["from"].as_str().unwrap_or("")) else { return };
                let ok = *fp == c.host && c.has(&from) && m["from"].as_str() == Some(&b64(&from)) && m["to"].as_str() == Some(&b64(&c.me));
                (false, ok.then_some(c.me), from)
            }
        };
        let Some(to) = ok_to else { return };
        if host {
            if let Some(r) = self.leg_with(&to) { self.send_body(&r, json!({"t":"conf.fwd","from":b64(&from),"m":m})); }
        } else {
            self.handle(&from, m);
        }
    }

    // ---- what the host can do ----
    fn host_conf<T>(&self, f: impl FnOnce(&mut Conf) -> std::result::Result<T, &'static str>) -> Result<T> {
        let mut g = lock(&self.conf);
        let c = g.as_mut().ok_or_else(|| proto("No group call is in progress."))?;
        if !c.is_host() { return Err(proto("Only the host can do that.")) }
        f(c).map_err(conf::words)
    }
    // ---- the group-call server (SFU) ----

    /// Settings: the group-call server's address (HOST:PORT/FINGERPRINT) and the secret its
    /// owner gave (read from a file outside any repository). None: no server.
    pub fn set_sfu(&self, cfg: Option<(String, Vec<u8>)>) {
        *lock(&self.sfu_cfg) = cfg;
    }
    pub fn sfu_configured(&self) -> bool {
        lock(&self.sfu_cfg).is_some()
    }
    /// The host moves the call to the group-call server: everyone gets the address and a join
    /// token of their own, and from then on sends media there, encrypted end to end.
    pub fn conf_use_sfu(&self) -> Result<()> {
        let (url, _) = lock(&self.sfu_cfg).clone().ok_or_else(|| proto("No group-call server is set up in Settings > Connection."))?;
        SignalUrl::parse(&url)?;
        let msg = self.host_conf(|c| {
            if c.mode == Mode::Sfu { return Err("The call already uses the group-call server.") }
            c.mode = Mode::Sfu;
            c.sfu = url.clone();
            Ok(c.control("conf.mode", json!({"mode":"sfu","sfu":url})))
        })?;
        self.to_all_legs(&msg);
        self.broadcast_room();
        self.emit_conf();
        Ok(())
    }
    /// Whether a leg is part of a group call that goes through a server.
    fn sfu_leg(&self, room: &Room) -> bool {
        let id = lock(&self.calls).get(room).and_then(|c| c.conf);
        id.is_some() && lock(&self.conf).as_ref().is_some_and(|c| Some(c.id) == id && c.mode == Mode::Sfu)
    }
    /// Through a server, members have a leg to the host only: the host passes chat, hands and
    /// share notices on to everyone else (each leg still encrypted end to end).
    fn relay(&self, from: &Fingerprint, b: &Value) {
        let others: Vec<Room> = {
            let g = lock(&self.conf);
            let Some(c) = g.as_ref().filter(|c| c.is_host() && c.mode == Mode::Sfu && c.has(from)) else { return };
            self.legs().into_iter().filter(|(_, f)| f != from && c.has(f)).map(|(r, _)| r).collect()
        };
        for r in others { self.send_body(&r, json!({"t":"conf.relay","from":b64(from),"m":b})); }
    }
    fn on_relay(&self, fp: &Fingerprint, b: &Value) {
        let from = {
            let g = lock(&self.conf);
            let Some(c) = g.as_ref().filter(|c| c.host == *fp && !c.is_host()) else { return };
            let Ok(from) = unb64_32(b["from"].as_str().unwrap_or("")) else { return };
            if !c.has(&from) || from == c.me { return }
            from
        };
        let m = &b["m"];
        match m["t"].as_str().unwrap_or("") {
            "conf.chat" => {
                let text: String = m["text"].as_str().unwrap_or("").chars().filter(|c| !c.is_control() || *c == '\n').take(2000).collect();
                if text.trim().is_empty() { return }
                self.emit(json!({"t":"vconf.chat","from":b64(&from),"name":self.name_of(&from),"text":text,"ts":now_ms(),"id":short_words(&m["id"])}));
            }
            "conf.hand" => self.emit(json!({"t":"vconf.hand","from":b64(&from),"up":m["up"] == true})),
            t @ ("video.share" | "video.state") => {
                let mut e = m.clone();
                e["t"] = json!(format!("vcall.{}", &t[6..]));
                e["room"] = json!(format!("s:{}", b64(&from)));
                self.emit(e);
            }
            _ => {}
        }
    }
    /// Joins the group-call server with this device's token and the media session's offer;
    /// returns the server's answer. The connection stays open for the seating plan.
    pub async fn sfu_join(self: &Arc<Self>, offer: String) -> Result<String> {
        let url = lock(&self.conf).as_ref().filter(|c| c.mode == Mode::Sfu).map(|c| c.sfu.clone()).ok_or_else(|| proto("The call does not use a group-call server."))?;
        let token = lock(&self.sfu_token).clone().ok_or_else(|| proto("No join token for the group-call server yet."))?;
        let url = SignalUrl::parse(&url)?;
        let mut s = timeout(Duration::from_secs(10), signal::connect(&self.hub.identity, &url)).await.map_err(|_| proto("The group-call server did not answer."))??;
        frame::write(&mut s, &json!({"t":"sfu.join","token":token,"sdp":offer})).await?;
        let answer = timeout(Duration::from_secs(10), async {
            loop {
                let v = frame::read_max(&mut s, signal::MAX_MESSAGE).await?;
                match v["t"].as_str() {
                    Some("sfu.answer") => return Ok(v["sdp"].as_str().unwrap_or("").to_string()),
                    Some("sfu.error") => return Err(proto(format!("The group-call server refused: {}", v["words"].as_str().unwrap_or("no reason")))),
                    _ => {}
                }
            }
        }).await.map_err(|_| proto("The group-call server did not answer."))??;
        let gen = self.gen.fetch_add(1, Ordering::SeqCst);
        let (tx, mut rx) = mpsc::channel::<Value>(32);
        *lock(&self.sfu) = Some(SfuConn { gen, tx, seats: HashMap::new(), host_seen: false, host_gone: None });
        let me = self.clone();
        tokio::spawn(async move {
            let (mut r, mut w) = tokio::io::split(s);
            let writer = async {
                loop {
                    match timeout(Duration::from_secs(20), rx.recv()).await {
                        Ok(Some(v)) => frame::write(&mut w, &v).await?,
                        Ok(None) => { let _ = frame::write(&mut w, &json!({"t":"sfu.leave"})).await; break }
                        Err(_) => frame::write(&mut w, &json!({"t":"ping"})).await?,
                    }
                }
                Ok::<_, crate::Error>(())
            };
            let reader = async {
                loop {
                    let v = frame::read_max(&mut r, signal::MAX_MESSAGE).await?;
                    match v["t"].as_str() {
                        Some("sfu.seats") => {
                            let seats: HashMap<Fingerprint, u32> = v["seats"].as_object().map(|m| m.iter().filter_map(|(f, n)| Some((unb64_32(f).ok()?, n.as_u64()? as u32))).collect()).unwrap_or_default();
                            if let Some(c) = lock(&me.sfu).as_mut().filter(|c| c.gen == gen) { c.seats = seats; }
                            me.watch_host(gen);
                            me.emit_conf();
                        }
                        Some("sfu.kicked") => return Ok(()),
                        _ => {}
                    }
                }
                #[allow(unreachable_code)]
                Ok::<_, crate::Error>(())
            };
            let _ = tokio::select! { r = writer => r, r = reader => r };
            let ours = { let mut g = lock(&me.sfu); if g.as_ref().is_some_and(|c| c.gen == gen) { *g = None; true } else { false } };
            if ours {
                me.emit(json!({"t":"vconf.sfu","state":"closed","words":"The connection to the group-call server closed."}));
                me.emit_conf();
            }
        });
        Ok(answer)
    }
    /// The host takes someone out of the server's room at once (they also miss the next key).
    fn sfu_kick(&self, fp: &Fingerprint) {
        if let Some(c) = lock(&self.sfu).as_ref() { let _ = c.tx.try_send(json!({"t":"sfu.kick","fp":b64(fp)})); }
    }
    fn sfu_close(&self) {
        lock(&self.sfu).take();
        lock(&self.sfu_token).take();
    }

    /// A new invite link (also shown as a QR code), valid for `minutes`.
    pub fn conf_link(&self, minutes: u32) -> Result<String> {
        let signal = lock(&self.signal_url).as_ref().map(|u| u.to_string()).unwrap_or_default();
        let addrs: Vec<String> = lock(&self.addrs).clone();
        self.host_conf(|c| Ok(c.make_invite(now_ms(), minutes as i64 * 60_000, &signal, &addrs).link()))
            .inspect(|_| self.emit_conf())
    }
    pub fn conf_revoke(&self, inv: Option<&str>) -> Result<()> {
        self.host_conf(|c| {
            match inv.and_then(conf::unb64_inv) {
                Some(i) => { c.revoke(&i); }
                None => c.revoke_all(),
            }
            Ok(())
        })?;
        self.emit_conf();
        Ok(())
    }
    pub fn conf_admit(&self, fp: &Fingerprint) -> Result<()> {
        let (m, w, key, id) = self.host_conf(|c| {
            let (m, w) = c.admit(fp)?;
            let key = c.any_invite_key(&w.inv).ok_or("That invite is gone.")?;
            Ok((m, w, key, c.id))
        })?;
        let me = self.me();
        self.send_raw(fp, conf::knock_msg("vc.knock2", &key, &w.room, &id, &w.inv, &me, fp, now_ms(),
            &json!({"state":"ok","cert":b64(&self.hub.identity.cert)})));
        self.emit_conf();
        let Some(arc) = self.arc() else { return Ok(()) };
        let fp = m.fp;
        tokio::spawn(async move {
            if let Err(e) = arc.call_leg(fp, id, false).await { eprintln!("video: could not reach the guest: {e}"); }
        });
        Ok(())
    }
    pub fn conf_refuse(&self, fp: &Fingerprint) -> Result<()> {
        let (w, id, key) = self.host_conf(|c| {
            let w = c.refuse_waiting(fp).ok_or("That person is no longer waiting.")?;
            Ok((w.clone(), c.id, c.any_invite_key(&w.inv)))
        })?;
        if let Some(key) = key {
            let me = self.me();
            self.send_raw(fp, conf::knock_msg("vc.knock2", &key, &w.room, &id, &w.inv, &me, fp, now_ms(), &json!({"state":"no","why":"The host did not let you in."})));
        }
        self.emit_conf();
        Ok(())
    }
    pub fn conf_remove(&self, fp: &Fingerprint) -> Result<()> {
        let msg = self.host_conf(|c| { c.remove(fp)?; Ok(c.control("conf.remove", json!({"fp": b64(fp)}))) })?;
        // Everyone hears it (the one removed too), then the others get the new key.
        self.to_all_legs(&msg);
        self.sfu_kick(fp);
        if let Some(r) = self.leg_with(fp) { self.end(&r, "hangup", false); }
        self.broadcast_room();
        self.emit_conf();
        Ok(())
    }
    pub fn conf_lock(&self, on: bool) -> Result<()> {
        self.host_conf(|c| { c.locked = on; Ok(()) })?;
        self.broadcast_room();
        self.emit_conf();
        Ok(())
    }
    pub fn conf_waiting_room(&self, on: bool) -> Result<()> {
        self.host_conf(|c| { c.waiting_room = on; Ok(()) })?;
        self.emit_conf();
        Ok(())
    }
    pub fn conf_mute_all(&self) -> Result<()> {
        let msg = self.host_conf(|c| Ok(c.control("conf.muteall", json!({}))))?;
        self.to_all_legs(&msg);
        Ok(())
    }
    /// The host ends the call for everyone.
    pub fn conf_end(&self) -> Result<()> {
        let msg = self.host_conf(|c| { c.ended = true; c.revoke_all(); Ok(c.control("conf.end", json!({}))) })?;
        self.to_all_legs(&msg);
        self.conf_over("hangup");
        Ok(())
    }
    /// Leave the group call. When the host leaves, the others stay together, but nobody can join.
    pub fn conf_leave(&self) {
        self.conf_over("hangup");
        let j = lock(&self.joining).take();
        if j.is_some() {
            if let Some(url) = j.and_then(|j| j.restore_signal) { if let Some(me) = self.arc() { me.set_signal(url); } }
            self.emit(json!({"t":"vconf.join","state":"cancelled","words":"Cancelled"}));
        }
    }
    /// A chat message to everyone in the call (each leg is encrypted end to end). Not stored.
    pub fn chat(&self, text: &str) -> Result<()> {
        let text: String = text.chars().take(2000).collect();
        if text.trim().is_empty() { return Ok(()) }
        let body = json!({"t":"conf.chat","text":text,"id":b64(&rand::random::<[u8; 8]>())});
        let mut rooms: Vec<Room> = self.legs().into_iter().map(|(r, _)| r).collect();
        if rooms.is_empty() {
            rooms = lock(&self.calls).iter().filter(|(_, c)| c.chan.is_some() && matches!(c.phase, Phase::Connecting | Phase::Active)).map(|(r, _)| *r).collect();
        }
        if rooms.is_empty() { return Err(proto("The call is over.")) }
        for r in rooms { self.send_body(&r, body.clone()); }
        Ok(())
    }
    /// Camera, microphone and sharing state to everyone in the call: every leg of the group call,
    /// or the one call in progress.
    pub fn send_extra_all(&self, body: Value) -> bool {
        let mut rooms: Vec<Room> = self.legs().into_iter().map(|(r, _)| r).collect();
        if rooms.is_empty() {
            rooms = lock(&self.calls).iter().filter(|(_, c)| c.chan.is_some() && c.conf.is_none()).map(|(r, _)| *r).collect();
        }
        let mut any = false;
        for r in rooms { any |= self.send_extra(&r, body.clone()); }
        any
    }
    pub fn conf_hand(&self, up: bool) {
        self.to_all_legs(&json!({"t":"conf.hand","up":up}));
    }

    // ---- knocks ----
    /// Whether a knock is worth keeping a connection open for: our room, a known invite.
    fn knock_plausible(&self, v: &Value, fp: &Fingerprint) -> bool {
        let Ok(k) = conf::Knock::parse(v) else { return false };
        let g = lock(&self.conf);
        g.as_ref().is_some_and(|c| c.is_host() && k.t == "vc.knock" && k.conf == c.id && k.to == c.me && k.from == *fp && c.any_invite_key(&k.inv).is_some())
    }
    /// The host: a guest knocks.
    fn on_knock(&self, fp: &Fingerprint, v: &Value) {
        let now = now_ms();
        let out = {
            let mut g = lock(&self.conf);
            let Some(c) = g.as_mut() else { return };
            let out = c.knock(v, fp, &mut lock(&self.replay), now);
            (out, c.id)
        };
        let Ok(k) = conf::Knock::parse(v) else { return };
        let me = self.me();
        let answer = |key: &[u8; 32], body: Value| conf::knock_msg("vc.knock2", key, &k.room, &out.1, &k.inv, &me, fp, now, &body);
        match out.0 {
            KnockOutcome::Refuse { why, key: None } => eprintln!("video: ignored a knock: {why}"),
            KnockOutcome::Refuse { why, key: Some(key) } => { self.send_raw(fp, answer(&key, json!({"state":"no","why":why}))); }
            KnockOutcome::Wait { key } => {
                self.send_raw(fp, answer(&key, json!({"state":"wait"})));
                let name = self.name_of(fp);
                self.emit(json!({"t":"vconf.knock","fp":b64(fp),"name":name}));
                self.emit_conf();
            }
            KnockOutcome::Admit { key, member } => {
                self.send_raw(fp, answer(&key, json!({"state":"ok","cert":b64(&self.hub.identity.cert)})));
                self.emit_conf();
                if let Some(arc) = self.arc() {
                    let id = out.1;
                    tokio::spawn(async move { let _ = arc.call_leg(member.fp, id, false).await; });
                }
            }
        }
    }
    /// The guest: the host answered our knock.
    fn on_knock_answer(&self, fp: &Fingerprint, v: &Value) {
        let Ok(k) = conf::Knock::parse(v) else { return };
        let body = {
            let g = lock(&self.joining);
            let Some(j) = g.as_ref() else { return };
            if k.t != "vc.knock2" || j.invite.host != *fp || k.from != *fp || k.to != self.me() || k.room != j.room || k.conf != j.invite.conf { return }
            match k.open(&j.key) { Ok(b) => b, Err(_) => return }
        };
        if !lock(&self.replay).fresh(&k.replay_id(), k.ts, now_ms()) { return }
        match body["state"].as_str().unwrap_or("") {
            "wait" => self.emit(json!({"t":"vconf.join","state":"waiting","words":"Waiting for the host to let you in…"})),
            "ok" => {
                let Some(cert) = body["cert"].as_str().and_then(conf::unb64_cert).filter(|c| fingerprint(c) == *fp) else { return };
                if let Some(j) = lock(&self.joining).as_mut() { j.host_cert = Some(cert); }
                self.emit(json!({"t":"vconf.join","state":"admitted","words":"Joining…"}));
            }
            _ => {
                let words = short_words(&body["why"]);
                let restore = lock(&self.joining).take().and_then(|j| j.restore_signal);
                if let (Some(url), Some(me)) = (restore, self.arc()) { me.set_signal(url); }
                self.emit(json!({"t":"vconf.join","state":"refused","words": if words.is_empty() { "The host did not let you in.".to_string() } else { words }}));
            }
        }
    }
    /// Joins a group call with its invite link, as a guest: knocks, then waits to be let in.
    pub async fn conf_join(self: &Arc<Self>, link: &str, name: &str) -> Result<()> {
        let inv = Invite::parse(link, now_ms()).map_err(|e| proto(e.to_string()))?;
        if inv.host == self.me() { return Err(proto("This is the link to your own call.")) }
        if self.busy() || lock(&self.joining).is_some() { return Err(proto("You are already in a call.")) }
        let key = conf::knock_key(&inv.key, &inv.conf, &inv.inv);
        let room: [u8; 16] = rand::random();
        *lock(&self.joining) = Some(Joining { invite: inv.clone(), room, key, host_cert: None, restore_signal: None });
        self.emit(json!({"t":"vconf.join","state":"knocking","words":"Reaching the host…"}));
        let name: String = name.chars().filter(|c| !c.is_control()).take(60).collect();
        let name = if name.trim().is_empty() { self.hub.name.clone() } else { name.trim().to_string() };
        let knock = conf::knock_msg("vc.knock", &key, &room, &inv.conf, &inv.inv, &self.me(), &inv.host, now_ms(), &json!({"name": name, "cert": b64(&self.hub.identity.cert)}));
        let reached = self.reach_host(&inv, &knock).await;
        if reached == Some(false) && !self.send_raw(&inv.host, knock) {
            return Err(proto("The host could not be reached."));
        }
        if reached.is_none() {
            let restore = lock(&self.joining).take().and_then(|j| j.restore_signal);
            if let Some(url) = restore { self.set_signal(url); }
            self.emit(json!({"t":"vconf.join","state":"refused","words":"The host could not be reached."}));
            return Err(proto("The host could not be reached. Check that the host is still in the call and that the link is complete."));
        }
        Ok(())
    }
    /// Opens a connection to the host of an invite: at its addresses first, then through the
    /// link's signaling server (used for this call only, if it is not the one in Settings).
    /// Some(true): reached directly, the knock already sent first; Some(false): reached, send
    /// the knock; None: not reached.
    async fn reach_host(self: &Arc<Self>, inv: &Invite, knock: &Value) -> Option<bool> {
        if lock(&self.links).contains_key(&inv.host) { return Some(false) }
        let lan_only = self.lan_only.load(Ordering::Relaxed);
        let addrs: Vec<String> = inv.addrs.iter().filter(|a| !lan_only || is_local_addr(a)).cloned().collect();
        if !addrs.is_empty() && !self.signal_only.load(Ordering::Relaxed) {
            let mut set = JoinSet::new();
            for a in addrs {
                let me = self.clone();
                let fp = inv.host;
                set.spawn(async move { me.dial(&a, Some(fp)).await });
            }
            let wait = if inv.signal.is_empty() { Duration::from_secs(6) } else { Duration::from_secs(3) };
            let first = timeout(wait, async {
                while let Some(r) = set.join_next().await {
                    if let Ok(Ok((s, cert))) = r { if fingerprint(&cert) == inv.host { return Some(s) } }
                }
                None
            }).await.ok().flatten();
            set.abort_all();
            if let Some(mut s) = first {
                // The host only keeps a stranger's connection whose first message is a knock.
                if frame::write(&mut s, knock).await.is_ok() {
                    let me = self.clone();
                    let fp = inv.host;
                    let (tx, rx) = oneshot::channel();
                    tokio::spawn(async move { let _ = me.link_with(fp, s, None, Some(tx)).await; });
                    let _ = rx.await;
                    return Some(true);
                }
            }
        }
        if inv.signal.is_empty() || lan_only { return None }
        let Ok(url) = SignalUrl::parse(&inv.signal) else { return None };
        let current = lock(&self.signal_url).clone();
        if current.as_ref() != Some(&url) {
            if let Some(j) = lock(&self.joining).as_mut() { j.restore_signal = Some(current); }
            self.set_signal(Some(url));
        }
        // Wait for the server connection, then ask whether the host is there.
        let end = Instant::now() + Duration::from_secs(8);
        let stx = loop {
            if let Some(s) = lock(&self.signal).as_ref().map(|s| s.tx.clone()) { break Some(s) }
            if Instant::now() > end { break None }
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        let stx = stx?;
        let (tx, rx) = oneshot::channel();
        lock(&self.asks).entry(inv.host).or_default().push(tx);
        if stx.send(json!({"t":"sig.ask","fp":b64(&inv.host)})).await.is_ok() && matches!(timeout(Duration::from_secs(5), rx).await, Ok(Ok(true))) {
            self.via_server(inv.host, stx);
            return Some(false);
        }
        None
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
