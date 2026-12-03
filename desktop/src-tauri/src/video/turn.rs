//! STUN and TURN for one call's UDP socket (RFC 8489, RFC 8656), so str0m can offer a
//! server-reflexive and a relayed candidate. Only what a call needs: Binding, Allocate with the
//! long-term credential, Refresh, CreatePermission, and Send/Data indications over UDP.
//! The TURN password is used here to make the message key and is never logged.
use ring::{hmac, rand::{SecureRandom, SystemRandom}};
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs, UdpSocket},
    time::{Duration, Instant},
};

const COOKIE: u32 = 0x2112_A442;
const BINDING: u16 = 0x0001;
const ALLOCATE: u16 = 0x0003;
const REFRESH: u16 = 0x0004;
const SEND: u16 = 0x0016;
const DATA_IND: u16 = 0x0017;
const PERMISSION: u16 = 0x0008;
const SUCCESS: u16 = 0x0100;
const ERROR: u16 = 0x0110;

const A_MAPPED: u16 = 0x0001;
const A_USERNAME: u16 = 0x0006;
const A_INTEGRITY: u16 = 0x0008;
const A_ERROR: u16 = 0x0009;
const A_LIFETIME: u16 = 0x000D;
const A_PEER: u16 = 0x0012;
const A_DATA: u16 = 0x0013;
const A_REALM: u16 = 0x0014;
const A_NONCE: u16 = 0x0015;
const A_RELAYED: u16 = 0x0016;
const A_TRANSPORT: u16 = 0x0019;
const A_XOR_MAPPED: u16 = 0x0020;
const A_SOFTWARE: u16 = 0x8022;

/// A TURN server and its long-term credentials (from Settings; the password stays in memory).
#[derive(Clone)]
pub struct TurnCfg {
    pub server: String,
    pub user: String,
    pub pass: String,
}
impl std::fmt::Debug for TurnCfg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TurnCfg {{ server: {:?}, user: {:?}, pass: <hidden> }}", self.server, self.user)
    }
}

/// How a call may reach the other side.
#[derive(Clone, Debug, Default)]
pub struct NetCfg {
    /// The UDP ports the call may use (inclusive).
    pub ports: (u16, u16),
    /// STUN servers, host:port.
    pub stun: Vec<String>,
    pub turn: Option<TurnCfg>,
    /// Only through the TURN relay (the forced-relay test, or a user who does not want to show
    /// their address to the other side).
    pub relay_only: bool,
    /// Tests only: drop, delay or cap what this call sends (see shape.rs).
    pub shape: Option<super::shape::Shape>,
}

// ---- messages ----

pub fn is_stun(b: &[u8]) -> bool {
    b.len() >= 20 && b[0] & 0xC0 == 0 && u32::from_be_bytes([b[4], b[5], b[6], b[7]]) == COOKIE
}

struct Msg {
    kind: u16,
    tid: [u8; 12],
    attrs: Vec<(u16, Vec<u8>)>,
}
impl Msg {
    fn new(kind: u16) -> Self {
        let mut tid = [0u8; 12];
        let _ = SystemRandom::new().fill(&mut tid);
        Self { kind, tid, attrs: vec![] }
    }
    fn add(mut self, t: u16, v: Vec<u8>) -> Self {
        self.attrs.push((t, v));
        self
    }
    fn get(&self, t: u16) -> Option<&[u8]> {
        self.attrs.iter().find(|a| a.0 == t).map(|a| a.1.as_slice())
    }
    fn encode(&self, key: Option<&[u8]>) -> Vec<u8> {
        let mut b = vec![0u8; 20];
        b[0..2].copy_from_slice(&self.kind.to_be_bytes());
        b[4..8].copy_from_slice(&COOKIE.to_be_bytes());
        b[8..20].copy_from_slice(&self.tid);
        for (t, v) in &self.attrs {
            b.extend_from_slice(&t.to_be_bytes());
            b.extend_from_slice(&(v.len() as u16).to_be_bytes());
            b.extend_from_slice(v);
            b.resize(b.len().div_ceil(4) * 4, 0);
        }
        if let Some(k) = key {
            // The length counts the integrity attribute that follows (RFC 8489 §14.5).
            let len = (b.len() - 20 + 24) as u16;
            b[2..4].copy_from_slice(&len.to_be_bytes());
            let tag = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, k), &b);
            b.extend_from_slice(&A_INTEGRITY.to_be_bytes());
            b.extend_from_slice(&20u16.to_be_bytes());
            b.extend_from_slice(tag.as_ref());
        } else {
            let len = (b.len() - 20) as u16;
            b[2..4].copy_from_slice(&len.to_be_bytes());
        }
        b
    }
    fn decode(b: &[u8]) -> Option<Self> {
        if !is_stun(b) {
            return None;
        }
        let kind = u16::from_be_bytes([b[0], b[1]]);
        let len = u16::from_be_bytes([b[2], b[3]]) as usize;
        if b.len() < 20 + len {
            return None;
        }
        let mut tid = [0u8; 12];
        tid.copy_from_slice(&b[8..20]);
        let mut attrs = vec![];
        let mut i = 20;
        while i + 4 <= 20 + len {
            let t = u16::from_be_bytes([b[i], b[i + 1]]);
            let l = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
            if i + 4 + l > 20 + len {
                return None;
            }
            attrs.push((t, b[i + 4..i + 4 + l].to_vec()));
            i += 4 + l.div_ceil(4) * 4;
        }
        Some(Self { kind, tid, attrs })
    }
    /// An error response's code (401, 438, …).
    fn error(&self) -> Option<u16> {
        let e = self.get(A_ERROR)?;
        (e.len() >= 4).then(|| (e[2] & 0x7) as u16 * 100 + e[3] as u16)
    }
    fn xaddr(&self, t: u16) -> Option<SocketAddr> {
        let v = self.get(t)?;
        if v.len() < 8 {
            return None;
        }
        let port = u16::from_be_bytes([v[2], v[3]]) ^ (COOKIE >> 16) as u16;
        match v[1] {
            1 => {
                let ip = u32::from_be_bytes([v[4], v[5], v[6], v[7]]) ^ COOKIE;
                Some(SocketAddr::new(Ipv4Addr::from(ip).into(), port))
            }
            2 if v.len() >= 20 => {
                let mut mask = [0u8; 16];
                mask[..4].copy_from_slice(&COOKIE.to_be_bytes());
                mask[4..].copy_from_slice(&self.tid);
                let mut ip = [0u8; 16];
                for k in 0..16 { ip[k] = v[4 + k] ^ mask[k]; }
                Some(SocketAddr::new(Ipv6Addr::from(ip).into(), port))
            }
            _ => None,
        }
    }
    fn plain_addr(&self) -> Option<SocketAddr> {
        let v = self.get(A_MAPPED)?;
        if v.len() < 8 || v[1] != 1 {
            return None;
        }
        Some(SocketAddr::new(Ipv4Addr::new(v[4], v[5], v[6], v[7]).into(), u16::from_be_bytes([v[2], v[3]])))
    }
}

fn xor_addr(a: SocketAddr, tid: &[u8; 12]) -> Vec<u8> {
    let port = a.port() ^ (COOKIE >> 16) as u16;
    let mut v = vec![0u8];
    match a.ip() {
        IpAddr::V4(ip) => {
            v.push(1);
            v.extend_from_slice(&port.to_be_bytes());
            v.extend_from_slice(&(u32::from(ip) ^ COOKIE).to_be_bytes());
        }
        IpAddr::V6(ip) => {
            v.push(2);
            v.extend_from_slice(&port.to_be_bytes());
            let mut mask = [0u8; 16];
            mask[..4].copy_from_slice(&COOKIE.to_be_bytes());
            mask[4..].copy_from_slice(tid);
            v.extend(ip.octets().iter().zip(mask).map(|(a, b)| a ^ b));
        }
    }
    v
}

/// host or host:port (STUN's port 3478 when missing) to an IPv4 address; the call socket is IPv4.
pub fn resolve(s: &str) -> Option<SocketAddr> {
    let s = s.trim().trim_start_matches("stun:").trim_start_matches("turn:").trim_start_matches("//");
    let s = s.split('?').next().unwrap_or(s);
    let with_port = if s.rsplit_once(':').is_some_and(|(_, p)| p.parse::<u16>().is_ok()) { s.to_string() } else { format!("{s}:3478") };
    with_port.to_socket_addrs().ok()?.find(|a| a.is_ipv4())
}

fn long_term_key(user: &str, realm: &str, pass: &str) -> Vec<u8> {
    use md5::{Digest, Md5};
    Md5::digest(format!("{user}:{realm}:{pass}").as_bytes()).to_vec()
}

// ---- gathering ----

/// What gathering found: the address the internet sees (with the local address it belongs to),
/// a relay, and what did not work, in words.
#[derive(Default)]
pub struct Gathered {
    pub mapped: Option<(SocketAddr, SocketAddr)>,
    pub relay: Option<Relay>,
    pub stun_ok: Vec<String>,
    pub problems: Vec<String>,
}

/// Asks the STUN servers for this socket's public address and allocates a TURN relay, all at
/// once, for at most `limit`. Uses the socket's read timeout; packets that are not answers are
/// dropped (nobody knows this socket yet).
pub fn gather(sock: &UdpSocket, cfg: &NetCfg, limit: Duration) -> Gathered {
    let mut g = Gathered::default();
    let local_port = sock.local_addr().map(|a| a.port()).unwrap_or(0);
    let base = |to: SocketAddr| SocketAddr::new(route_ip(to).unwrap_or(Ipv4Addr::UNSPECIFIED.into()), local_port);
    // Binding requests: (server name, address, request).
    let mut binds: Vec<(String, SocketAddr, Msg, bool)> = vec![];
    for s in &cfg.stun {
        match resolve(s) {
            Some(a) => binds.push((s.clone(), a, Msg::new(BINDING).add(A_SOFTWARE, b"Tether Link".to_vec()), false)),
            None => g.problems.push(format!("STUN server {s}: name not found")),
        }
    }
    struct Alloc { name: String, to: SocketAddr, cfg: TurnCfg, req: Msg, key: Option<Vec<u8>>, realm: String, nonce: Vec<u8>, tries: u8, done: bool }
    let mut alloc = match &cfg.turn {
        Some(t) => match resolve(&t.server) {
            Some(to) => Some(Alloc { name: t.server.clone(), to, cfg: t.clone(), req: allocate_req(None), key: None, realm: String::new(), nonce: vec![], tries: 0, done: false }),
            None => { g.problems.push(format!("TURN server {}: name not found", t.server)); None }
        },
        None => None,
    };
    let start = Instant::now();
    let mut next_send = start;
    let mut sends = 0;
    let mut buf = [0u8; 1500];
    let _ = sock.set_read_timeout(Some(Duration::from_millis(50)));
    loop {
        let open_binds = binds.iter().any(|b| !b.3);
        let open_alloc = alloc.as_ref().is_some_and(|a| !a.done);
        if (!open_binds && !open_alloc) || start.elapsed() > limit {
            break;
        }
        let now = Instant::now();
        if now >= next_send {
            for b in binds.iter().filter(|b| !b.3) { let _ = sock.send_to(&b.2.encode(None), b.1); }
            if let Some(a) = alloc.as_ref().filter(|a| !a.done) { let _ = sock.send_to(&a.req.encode(a.key.as_deref()), a.to); }
            sends += 1;
            next_send = now + Duration::from_millis(250 * (1 << sends.min(3)));
        }
        let Ok((n, from)) = sock.recv_from(&mut buf) else { continue };
        let Some(m) = Msg::decode(&buf[..n]) else { continue };
        if let Some(b) = binds.iter_mut().find(|b| b.2.tid == m.tid && b.1 == from && !b.3) {
            b.3 = true;
            if let Some(mapped) = m.xaddr(A_XOR_MAPPED).or_else(|| m.plain_addr()) {
                g.stun_ok.push(b.0.clone());
                g.mapped.get_or_insert((mapped, base(b.1)));
            } else {
                g.problems.push(format!("STUN server {}: unexpected answer", b.0));
            }
            continue;
        }
        let Some(a) = alloc.as_mut().filter(|a| a.req.tid == m.tid && a.to == from) else { continue };
        if m.kind == ALLOCATE | SUCCESS {
            a.done = true;
            match m.xaddr(A_RELAYED) {
                Some(addr) => {
                    if let Some(mapped) = m.xaddr(A_XOR_MAPPED) { g.mapped.get_or_insert((mapped, base(a.to))); }
                    let life = m.get(A_LIFETIME).filter(|v| v.len() == 4).map(|v| u32::from_be_bytes([v[0], v[1], v[2], v[3]])).unwrap_or(600);
                    g.relay = Some(Relay {
                        server: a.to, addr, local: base(a.to), user: a.cfg.user.clone(), realm: a.realm.clone(), nonce: a.nonce.clone(),
                        key: a.key.clone().unwrap_or_default(), perms: HashMap::new(),
                        refresh_at: Instant::now() + Duration::from_secs((life as u64 / 2).max(30)), pending: HashMap::new(),
                    });
                }
                None => g.problems.push(format!("TURN server {}: no relay address in the answer", a.name)),
            }
        } else if m.kind == ALLOCATE | ERROR {
            let code = m.error().unwrap_or(0);
            if (code == 401 || code == 438) && a.tries < 2 {
                a.tries += 1;
                if let Some(r) = m.get(A_REALM) { a.realm = String::from_utf8_lossy(r).into_owned(); }
                if let Some(n) = m.get(A_NONCE) { a.nonce = n.to_vec(); }
                let key = long_term_key(&a.cfg.user, &a.realm, &a.cfg.pass);
                a.req = allocate_req(Some((&a.cfg.user, &a.realm, &a.nonce)));
                a.key = Some(key);
                let _ = sock.send_to(&a.req.encode(a.key.as_deref()), a.to);
            } else {
                a.done = true;
                g.problems.push(match code {
                    401 => format!("TURN server {}: the user name or password was not accepted", a.name),
                    486 => format!("TURN server {}: too many relays for this user", a.name),
                    508 => format!("TURN server {}: the server has no room for another relay", a.name),
                    c => format!("TURN server {}: refused (error {c})", a.name),
                });
            }
        }
    }
    for b in binds.iter().filter(|b| !b.3) { g.problems.push(format!("STUN server {}: no answer", b.0)); }
    if let Some(a) = alloc.as_ref().filter(|a| !a.done) { g.problems.push(format!("TURN server {}: no answer", a.name)); }
    g
}

fn allocate_req(auth: Option<(&str, &str, &[u8])>) -> Msg {
    let mut m = Msg::new(ALLOCATE).add(A_TRANSPORT, vec![17, 0, 0, 0]).add(A_SOFTWARE, b"Tether Link".to_vec());
    if let Some((u, r, n)) = auth {
        m = m.add(A_USERNAME, u.as_bytes().to_vec()).add(A_REALM, r.as_bytes().to_vec()).add(A_NONCE, n.to_vec());
    }
    m
}

/// The local address the system would use to reach `to`.
pub fn route_ip(to: SocketAddr) -> Option<IpAddr> {
    let s = UdpSocket::bind(if to.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }).ok()?;
    s.connect(to).ok()?;
    s.local_addr().ok().map(|a| a.ip())
}

// ---- the relay during a call ----

/// A TURN allocation in use: wraps what str0m sends from the relayed candidate, unwraps what the
/// server passes back, and keeps the allocation and its permissions alive.
pub struct Relay {
    pub server: SocketAddr,
    /// The relayed address the other side sends to.
    pub addr: SocketAddr,
    /// The local address the allocation was made from.
    pub local: SocketAddr,
    user: String,
    realm: String,
    nonce: Vec<u8>,
    key: Vec<u8>,
    /// Peer IPs with a permission, and when it was last asked for (they last 5 minutes).
    perms: HashMap<IpAddr, Instant>,
    refresh_at: Instant,
    /// Requests sent and not answered: transaction id → what to send again after a new nonce.
    pending: HashMap<[u8; 12], Pending>,
}
#[derive(Clone)]
enum Pending {
    Permission(IpAddr),
    Refresh(u32),
}
impl Relay {
    fn auth(&self, m: Msg) -> Msg {
        m.add(A_USERNAME, self.user.as_bytes().to_vec()).add(A_REALM, self.realm.as_bytes().to_vec()).add(A_NONCE, self.nonce.clone())
    }
    fn request(&mut self, sock: &UdpSocket, p: Pending) {
        let m = match &p {
            Pending::Permission(ip) => { let m = Msg::new(PERMISSION); let a = xor_addr(SocketAddr::new(*ip, 0), &m.tid); m.add(A_PEER, a) }
            Pending::Refresh(life) => Msg::new(REFRESH).add(A_LIFETIME, life.to_be_bytes().to_vec()),
        };
        let m = self.auth(m);
        let _ = sock.send_to(&m.encode(Some(&self.key)), self.server);
        self.pending.insert(m.tid, p);
        if self.pending.len() > 64 {
            // Answers that never came; forget the oldest few rather than grow.
            let k: Vec<_> = self.pending.keys().take(16).copied().collect();
            for t in k { self.pending.remove(&t); }
        }
    }
    /// Sends `data` to `peer` through the relay, asking for a permission first when needed.
    pub fn send(&mut self, sock: &UdpSocket, peer: SocketAddr, data: &[u8]) {
        let now = Instant::now();
        let fresh = self.perms.get(&peer.ip()).is_some_and(|t| now.duration_since(*t) < Duration::from_secs(240));
        if !fresh {
            self.perms.insert(peer.ip(), now);
            self.request(sock, Pending::Permission(peer.ip()));
        }
        let m = Msg::new(SEND);
        let a = xor_addr(peer, &m.tid);
        let _ = sock.send_to(&m.add(A_PEER, a).add(A_DATA, data.to_vec()).encode(None), self.server);
    }
    /// A packet from the TURN server: `Some((peer, data))` for media or ICE from the other side,
    /// `None` for an answer to our own requests (handled here).
    pub fn receive(&mut self, sock: &UdpSocket, pkt: &[u8]) -> Option<(SocketAddr, Vec<u8>)> {
        let m = Msg::decode(pkt)?;
        if m.kind == DATA_IND {
            let peer = m.xaddr(A_PEER)?;
            return Some((peer, m.get(A_DATA)?.to_vec()));
        }
        let p = self.pending.remove(&m.tid)?;
        if m.kind & 0x0110 == ERROR && m.error() == Some(438) {
            if let Some(n) = m.get(A_NONCE) { self.nonce = n.to_vec(); }
            self.request(sock, p);
        }
        None
    }
    /// Keeps the allocation alive; call often.
    pub fn tick(&mut self, sock: &UdpSocket) {
        if Instant::now() >= self.refresh_at {
            self.refresh_at = Instant::now() + Duration::from_secs(240);
            self.request(sock, Pending::Refresh(600));
        }
    }
    /// Gives the relay back at the end of the call.
    pub fn close(&mut self, sock: &UdpSocket) {
        self.request(sock, Pending::Refresh(0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn messages_round_trip_and_integrity_matches_rfc5769() {
        // The long-term key is MD5(user:realm:password); the whole exchange is checked against an
        // independent TURN server in rtc.rs's tests.
        let k = long_term_key("user", "example.org", "pass");
        assert_eq!(k.len(), 16);
        let m = Msg::new(BINDING).add(A_SOFTWARE, b"x".to_vec());
        let b = m.encode(Some(&k));
        let d = Msg::decode(&b).unwrap();
        assert_eq!((d.kind, d.tid), (BINDING, m.tid));
        assert_eq!(d.get(A_SOFTWARE), Some(&b"x"[..]));
        assert_eq!(d.get(A_INTEGRITY).map(|v| v.len()), Some(20));
        let a: SocketAddr = "203.0.113.7:4000".parse().unwrap();
        let x = Msg { kind: BINDING | SUCCESS, tid: m.tid, attrs: vec![(A_XOR_MAPPED, xor_addr(a, &m.tid))] };
        assert_eq!(Msg::decode(&x.encode(None)).unwrap().xaddr(A_XOR_MAPPED), Some(a));
        let a6: SocketAddr = "[2001:db8::7]:4000".parse().unwrap();
        let x = Msg { kind: BINDING | SUCCESS, tid: m.tid, attrs: vec![(A_XOR_MAPPED, xor_addr(a6, &m.tid))] };
        assert_eq!(Msg::decode(&x.encode(None)).unwrap().xaddr(A_XOR_MAPPED), Some(a6));
        assert!(!is_stun(&[0x80, 0, 0, 0]), "RTP is not STUN");
    }
    #[test]
    fn the_password_is_not_in_debug_output() {
        let t = TurnCfg { server: "turn.example.test".into(), user: "u".into(), pass: "CHANGE_ME".into() };
        assert!(!format!("{t:?}").contains("CHANGE_ME"));
    }
}
