//! Connections from the phone, pairing state and events for the UI.
use crate::{
    frame,
    identity::{Fingerprint, Identity},
    pairing::{self, b64, unb64_32, Window},
    proto,
    store::{Batch, Message, Store, Thread},
    tls, Result,
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadHalf, WriteHalf},
    sync::{broadcast, mpsc, oneshot, Semaphore},
    time::timeout,
};
use tokio_rustls::{server::TlsStream, TlsAcceptor};

pub const DEFAULT_PORT: u16 = 47110;
pub const BT_UUID: u128 = 0x6b1f6f2e_7c0d_4f5e_9d0a_546574684c6b;
const STEP: Duration = Duration::from_secs(10);
const SILENCE: Duration = Duration::from_secs(60);
const MAX_PART: usize = 32 * 1024 * 1024;
const PRE_AUTH_FRAME: usize = 16 * 1024;

struct Conn {
    gen: u64,
    tx: mpsc::Sender<Value>,
    via: String,
}
#[derive(Default)]
struct Live {
    notifs: HashMap<String, Value>,
    routes: Value,
    call: Value,
    parts: HashMap<i64, (i64, Vec<u8>)>,
}

pub struct Hub {
    pub identity: Identity,
    pub name: String,
    dir: PathBuf,
    store: Mutex<Store>,
    window: Mutex<Option<Window>>,
    code_answer: Mutex<Option<oneshot::Sender<bool>>>,
    conn: Mutex<Option<Conn>>,
    live: Mutex<Live>,
    gen: std::sync::atomic::AtomicU64,
    slots: Semaphore,
    events: broadcast::Sender<Value>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}
fn clean_name(v: &Value) -> String {
    let s: String = v.as_str().unwrap_or("Phone").chars().filter(|c| !c.is_control()).take(60).collect();
    if s.trim().is_empty() { "Phone".into() } else { s }
}

type R<S> = ReadHalf<TlsStream<S>>;
type W<S> = WriteHalf<TlsStream<S>>;

impl Hub {
    pub fn new(dir: &Path, name: &str) -> Result<Arc<Self>> {
        let identity = Identity::load_or_create(dir)?;
        std::fs::create_dir_all(dir.join("parts"))?;
        Ok(Arc::new(Self {
            identity,
            name: name.into(),
            dir: dir.into(),
            store: Mutex::new(Store::open(&dir.join("cache.db"))?),
            window: Default::default(),
            code_answer: Default::default(),
            conn: Default::default(),
            live: Default::default(),
            gen: Default::default(),
            slots: Semaphore::new(16),
            events: broadcast::channel(1024).0,
        }))
    }
    pub fn events(&self) -> broadcast::Receiver<Value> {
        self.events.subscribe()
    }
    pub fn store(&self) -> MutexGuard<'_, Store> {
        lock(&self.store)
    }
    fn emit(&self, v: Value) {
        let _ = self.events.send(v);
    }
    pub fn status(&self) -> Value {
        let peer = self.store().peer().ok().flatten().map(|p| p.1);
        let via = lock(&self.conn).as_ref().map(|c| c.via.clone());
        let l = lock(&self.live);
        json!({"peer": peer, "via": via, "routes": l.routes, "call": l.call,
               "notifs": l.notifs.values().collect::<Vec<_>>()})
    }

    // ---- pairing ----
    /// Opens a pairing window and returns the QR text.
    pub fn open_pairing(&self, addrs: &[String]) -> String {
        let w = Window::new();
        let q = w.qr(&self.identity.fingerprint(), &self.name, addrs);
        *lock(&self.window) = Some(w);
        q
    }
    pub fn close_pairing(&self) {
        *lock(&self.window) = None;
        lock(&self.code_answer).take();
    }
    /// The user's answer to "do the codes match?"
    pub fn answer_code(&self, yes: bool) {
        if let Some(tx) = lock(&self.code_answer).take() {
            let _ = tx.send(yes);
        }
    }
    fn paired(&self, fp: &Fingerprint, name: &str) -> Result<()> {
        // Pairing replaces any previous phone.
        lock(&self.conn).take();
        self.store().pair(fp, name)?;
        *lock(&self.window) = None;
        self.emit(json!({"t":"paired","name":name}));
        Ok(())
    }

    async fn pair<S: AsyncRead + AsyncWrite + Unpin>(
        &self, first: Value, fp: Fingerprint, r: &mut R<S>, w: &mut W<S>,
    ) -> Result<()> {
        let me = self.identity.fingerprint();
        let name = clean_name(&first["name"]);
        let get = |v: &Value, k: &str| unb64_32(v[k].as_str().unwrap_or(""));
        match first["t"].as_str() {
            Some("pair.qr") => {
                let got = get(&first, "proof")?;
                let ours = {
                    let mut g = lock(&self.window);
                    let ours = g.as_mut().and_then(|win| win.check_qr(&me, &fp, &got));
                    if ours.is_some() {
                        *g = None; // one-time: no second phone can use this secret
                    }
                    ours
                };
                let Some(ours) = ours else {
                    frame::write(w, &json!({"t":"pair.failed"})).await?;
                    return Err(proto("wrong or expired pairing proof"));
                };
                self.paired(&fp, &name)?;
                frame::write(w, &json!({"t":"pair.ok","name":self.name,"proof":b64(&ours)})).await
            }
            Some("pair.code") => {
                let commit = get(&first, "commit")?;
                if !lock(&self.window).as_mut().is_some_and(|win| win.begin_code()) {
                    frame::write(w, &json!({"t":"pair.failed"})).await?;
                    return Err(proto("pairing is not open"));
                }
                let nonce_d = pairing::random32();
                frame::write(w, &json!({"t":"pair.nonce","name":self.name,"nonce":b64(&nonce_d)})).await?;
                let reveal = timeout(STEP, frame::read_max(r, PRE_AUTH_FRAME)).await.map_err(|_| proto("timeout"))??;
                let nonce_p = get(&reveal, "nonce")?;
                if reveal["t"] != "pair.reveal" || !pairing::same(&pairing::commit(&nonce_p), &commit) {
                    return Err(proto("phone broke its commitment"));
                }
                let (tx, rx) = oneshot::channel();
                *lock(&self.code_answer) = Some(tx);
                self.emit(json!({"t":"pair.code","name":name,"code":pairing::code(&me, &fp, &nonce_d, &nonce_p)}));
                let both = timeout(pairing::LIFETIME, async {
                    if !rx.await.unwrap_or(false) {
                        return Err(proto("user said the codes differ"));
                    }
                    frame::write(w, &json!({"t":"pair.confirm"})).await?;
                    let c = frame::read_max(r, PRE_AUTH_FRAME).await?;
                    if c["t"] == "pair.confirm" { Ok(()) } else { Err(proto("phone did not confirm")) }
                })
                .await
                .unwrap_or_else(|_| Err(proto("pairing timed out")));
                lock(&self.code_answer).take();
                if let Err(e) = both {
                    *lock(&self.window) = None;
                    self.emit(json!({"t":"pair.ended"}));
                    return Err(e);
                }
                self.paired(&fp, &name)?;
                frame::write(w, &json!({"t":"pair.done"})).await
            }
            _ => Err(proto("unknown pairing message")),
        }
    }

    // ---- connections ----
    pub async fn serve<S>(self: &Arc<Self>, stream: S, via: &str) -> Result<()>
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        // Bounds how many strangers can hold unauthenticated connections.
        let slot = self.slots.try_acquire().map_err(|_| proto("too many connections"))?;
        let acceptor = TlsAcceptor::from(tls::server_config(&self.identity)?);
        let tls = timeout(STEP, acceptor.accept(stream)).await.map_err(|_| proto("TLS timeout"))??;
        let fp = tls::peer_fingerprint(tls.get_ref().1.peer_certificates())?;
        let (mut r, mut w) = tokio::io::split(tls);
        let first =
            timeout(STEP, frame::read_max(&mut r, PRE_AUTH_FRAME)).await.map_err(|_| proto("timeout"))??;
        if first["t"].as_str().is_some_and(|t| t.starts_with("pair.")) {
            return self.pair(first, fp, &mut r, &mut w).await;
        }
        if !self.store().is_paired(&fp)? {
            frame::write(&mut w, &json!({"t":"unpaired"})).await?;
            return Err(proto("device is not paired"));
        }
        if first["t"] != "hello" || first["v"] != 1 {
            return Err(proto("expected hello, version 1"));
        }
        drop(slot);
        self.session(r, w, via).await
    }

    async fn session<S>(self: &Arc<Self>, mut r: R<S>, mut w: W<S>, via: &str) -> Result<()>
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let gen = self.gen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let (tx, mut rx) = mpsc::channel::<Value>(256);
        // Replacing the old entry drops its sender, which ends the old session.
        *lock(&self.conn) = Some(Conn { gen, tx, via: via.into() });
        *lock(&self.live) = Live::default();
        self.emit(json!({"t":"status"}));
        frame::write(&mut w, &json!({"t":"hello","v":1,"name":self.name})).await?;
        self.pull(&mut w).await?;
        let pending = self.store().outbox_pending()?;
        if !pending.is_empty() {
            frame::write(&mut w, &json!({"t":"send.status","cids":pending})).await?;
        }

        // frame::read is not cancel-safe, so it gets its own task.
        let (in_tx, mut in_rx) = mpsc::channel::<Result<Value>>(16);
        let reader = tokio::spawn(async move {
            loop {
                let m = frame::read(&mut r).await;
                let stop = m.is_err();
                if in_tx.send(m).await.is_err() || stop {
                    break;
                }
            }
        });
        let mut ping = tokio::time::interval(Duration::from_secs(20));
        let mut heard = tokio::time::Instant::now();
        let end = loop {
            tokio::select! {
                m = in_rx.recv() => match m {
                    Some(Ok(v)) => {
                        heard = tokio::time::Instant::now();
                        // A superseded session must not write another phone's data.
                        if lock(&self.conn).as_ref().map(|c| c.gen) != Some(gen) { break Ok(()); }
                        match self.handle(v, &mut w).await { Ok(true) => {}, Ok(false) => break Ok(()), Err(e) => break Err(e) }
                    }
                    Some(Err(e)) => break Err(e),
                    None => break Ok(()),
                },
                m = rx.recv() => match m {
                    Some(v) => if let Err(e) = frame::write(&mut w, &v).await { break Err(e) },
                    None => break Ok(()),
                },
                _ = ping.tick() => {
                    if heard.elapsed() > SILENCE { break Err(proto("phone went silent")); }
                    if let Err(e) = frame::write(&mut w, &json!({"t":"ping"})).await { break Err(e) }
                }
            }
        };
        reader.abort();
        let mut c = lock(&self.conn);
        if c.as_ref().is_some_and(|c| c.gen == gen) {
            *c = None;
            drop(c);
            *lock(&self.live) = Live::default();
        } else {
            drop(c);
        }
        self.emit(json!({"t":"status"}));
        end
    }

    async fn pull<T: AsyncWrite + Unpin>(&self, w: &mut T) -> Result<()> {
        let (sms, mms, epoch) = self.store().cursors()?;
        frame::write(w, &json!({"t":"sync.pull","sms":sms,"mms":mms,"epoch":epoch})).await
    }

    /// Returns false when the session should end.
    async fn handle<T: AsyncWrite + Unpin>(&self, v: Value, w: &mut T) -> Result<bool> {
        let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
        let n = |k: &str| v[k].as_i64().unwrap_or(0);
        match v["t"].as_str().unwrap_or("") {
            "ping" => frame::write(w, &json!({"t":"pong"})).await?,
            "sync.batch" => {
                let b: Batch = serde_json::from_value(v)?;
                let first_sync = b.reset || self.store().cursors()? == (0, 0, String::new());
                let fresh = self.store().apply(&b)?;
                self.emit(json!({"t":"messages","threads":threads_of(&fresh)}));
                if !first_sync {
                    let recent = now_ms() - 10 * 60 * 1000;
                    for m in fresh.iter().filter(|m| !m.out && !m.read && m.date > recent) {
                        self.emit(json!({"t":"incoming","message":m}));
                    }
                }
                if b.more {
                    self.pull(w).await?;
                }
            }
            "sync.threads" => {
                let ts: Vec<Thread> = serde_json::from_value(v["threads"].clone())?;
                self.store().set_threads(&ts)?;
                self.emit(json!({"t":"threads"}));
            }
            "thread.page" => {
                let ms: Vec<Message> = serde_json::from_value(v["messages"].clone())?;
                self.store().apply_page(n("thread"), n("before"), &ms, v["end"] == true)?;
                self.emit(json!({"t":"page","thread":n("thread"),"end":v["end"]}));
            }
            "part.data" => self.part(&v)?,
            "send.result" => {
                let state = s("state");
                if !["handed", "sent", "failed", "unknown"].contains(&state.as_str()) {
                    return Err(proto("bad send state"));
                }
                self.store().outbox_set(&s("cid"), &state, &s("error"))?;
                self.emit(v);
            }
            "routes" => {
                lock(&self.live).routes = v["threads"].clone();
                self.emit(json!({"t":"routes"}));
            }
            "notif.posted" => {
                let mut l = lock(&self.live);
                if l.notifs.len() < 500 {
                    l.notifs.insert(s("key"), v.clone());
                }
                drop(l);
                self.emit(v);
            }
            "notif.removed" => {
                // What was removed goes along, so the desktop can learn how notifications are handled.
                let was = lock(&self.live).notifs.remove(&s("key"));
                let mut e = v.clone();
                e["was"] = was.unwrap_or(Value::Null);
                self.emit(e);
            }
            "call" => {
                lock(&self.live).call = v.clone();
                self.emit(v);
            }
            "call.result" | "calls" | "bt.result" | "contacts" | "contacts.changed" | "contact.result" | "contact.photo" => self.emit(v),
            "unpair" => {
                self.forget()?;
                return Ok(false);
            }
            _ => {}
        }
        Ok(true)
    }

    fn part(&self, v: &Value) -> Result<()> {
        use base64::{engine::general_purpose::STANDARD, Engine};
        let (id, seq) = (v["part"].as_i64().unwrap_or(-1), v["seq"].as_i64().unwrap_or(-1));
        if let Some(e) = v["error"].as_str() {
            lock(&self.live).parts.remove(&id);
            self.emit(json!({"t":"part","part":id,"error":e}));
            return Ok(());
        }
        let data = STANDARD.decode(v["data"].as_str().unwrap_or("")).map_err(|_| proto("bad part data"))?;
        let done = {
            let mut l = lock(&self.live);
            if seq == 0 {
                l.parts.insert(id, (0, vec![]));
            }
            // Parts we did not ask for, or chunks out of order, are dropped.
            let Some(p) = l.parts.get_mut(&id).filter(|p| p.0 == seq) else { return Ok(()) };
            p.0 += 1;
            p.1.extend_from_slice(&data);
            if p.1.len() > MAX_PART {
                l.parts.remove(&id);
                return Ok(());
            }
            if v["last"] == true { l.parts.remove(&id).map(|p| p.1) } else { None }
        };
        if let Some(bytes) = done {
            crate::identity::write_private(&self.part_path(id), &bytes)?;
            self.emit(json!({"t":"part","part":id}));
        }
        Ok(())
    }
    pub fn part_path(&self, id: i64) -> PathBuf {
        self.dir.join("parts").join(id.to_string())
    }

    // ---- requests from the UI ----
    /// Queues a message to the phone; false if it is not connected.
    pub fn request(&self, v: Value) -> bool {
        lock(&self.conn).as_ref().is_some_and(|c| c.tx.try_send(v).is_ok())
    }
    /// Sends a text. The outbox row is written first so the result is never lost.
    pub fn send_text(&self, thread: i64, addresses: &[String], text: &str, mode: &str) -> Result<String> {
        if !["reply", "sms"].contains(&mode) || text.trim().is_empty() {
            return Err(proto("nothing to send"));
        }
        let cid = b64(&pairing::random32()[..16]);
        self.store().outbox_add(&cid, thread, text, mode, now_ms())?;
        let m = json!({"t":"send","cid":cid,"thread":thread,"addresses":addresses,"text":text,"mode":mode});
        if !self.request(m) {
            self.store().outbox_set(&cid, "failed", "Phone is not connected")?;
        }
        Ok(cid)
    }
    /// Ends the current connection if it uses this kind of link.
    pub fn disconnect(&self, via: &str) {
        lock(&self.conn).take_if(|c| c.via == via);
        self.emit(json!({"t":"status"}));
    }
    /// Removes the pairing and all cached data from this computer.
    pub fn forget(&self) -> Result<()> {
        lock(&self.conn).take();
        self.store().wipe()?;
        let parts = self.dir.join("parts");
        std::fs::remove_dir_all(&parts)?;
        std::fs::create_dir_all(&parts)?;
        *lock(&self.live) = Live::default();
        self.emit(json!({"t":"status"}));
        Ok(())
    }
}

fn threads_of(ms: &[Message]) -> Vec<i64> {
    let mut v: Vec<i64> = ms.iter().map(|m| m.thread).collect();
    v.sort_unstable();
    v.dedup();
    v
}
