//! Group calls ("conferences"). See docs/VIDEO_DESIGN.md §8 and docs/PROTOCOL.md ("Group calls").
//!
//! A group call is made of ordinary two-person call legs ([`crate::vlink`]), one between every two
//! people in a mesh. Each leg keeps its own handshake, envelopes and DTLS binding. What this module
//! adds is the room around them, kept by the person who started it (the host):
//!
//! - who is in it (the roster, with each person's certificate, so members who are not each
//!   other's contacts can still check each other's identity), who waits to be let in, whether the
//!   room is locked, and the invites that are still valid;
//! - invite links, which carry the room id, an invite secret and an expiry in the link's fragment
//!   (the part after `#`, which is never sent to a server), with a tag so a changed link is refused;
//! - knocks: a guest proves it holds an invite's secret, and waits until the host lets it in;
//! - the room's media key, replaced whenever someone leaves or is removed, so they cannot decrypt
//!   what is sent after (with a group-call server; in a mesh their legs are closed as well);
//! - the rule that only the host may change the room: every member checks that control messages
//!   arrive on its leg with the host, whatever the sender's window shows.
//!
//! Nothing here touches the network; [`crate::vlink::Peers`] carries the messages.
use crate::{
    identity::{fingerprint, Fingerprint},
    pairing::{b64, random32, unb64_32},
    peer::{Refused, Replay},
    proto,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use hmac::{Hmac, Mac};
use ring::{
    aead::{self, LessSafeKey, Nonce, UnboundKey, AES_256_GCM},
    hkdf,
};
use serde_json::{json, Value};
use sha2::Sha256;
use std::collections::HashMap;

pub type ConfId = [u8; 16];
pub type InviteId = [u8; 8];
/// A mesh holds this many people at most: everyone sends to everyone, so each one's upload grows
/// with every person who joins.
pub const MESH_MAX: usize = 4;
/// People in a call through a group-call server at most (its seats; see core::sframe::SFU_SEATS).
pub const SFU_MAX: usize = crate::sframe::SFU_SEATS;
/// Past this many, the window warns about the upload a mesh needs.
pub const MESH_WARN: usize = 3;
/// An invite is valid for at most a week.
pub const INVITE_MAX_MS: i64 = 7 * 24 * 3600 * 1000;
const INVITE_LABEL: &[u8] = b"tl-conf-invite-v1\0";
const KNOCK_LABEL: &[u8] = b"tl-conf-knock-v1\0";
const MEDIA_LABEL: &[u8] = b"tl-conf-media-v1\0";

fn unb64v(s: &str) -> Option<Vec<u8>> {
    B64.decode(s).ok()
}
fn unb64n<const N: usize>(s: &str) -> Option<[u8; N]> {
    unb64v(s)?.try_into().ok()
}
pub fn conf_from(s: &str) -> Option<ConfId> {
    unb64n(s)
}
pub fn unb64_inv(s: &str) -> Option<InviteId> {
    unb64n(s)
}
pub fn unb64_cert(s: &str) -> Option<Vec<u8>> {
    unb64v(s).filter(|c| c.len() < 4096)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// Everyone connects to everyone (up to [`MESH_MAX`]).
    Mesh,
    /// Everyone sends once to a group-call server, which forwards; media is encrypted per frame
    /// with the room's key, so the server forwards only ciphertext.
    Sfu,
}
impl Mode {
    pub fn as_str(self) -> &'static str {
        match self { Mode::Mesh => "mesh", Mode::Sfu => "sfu" }
    }
    pub fn parse(s: &str) -> Mode {
        if s == "sfu" { Mode::Sfu } else { Mode::Mesh }
    }
}

// ---------------------------------------------------------------------------------------------
// Invite links

/// What an invite link says. The link is `tetherlink://join#v=1&c=…&i=…&k=…&h=…&x=…&s=…&a=…&t=…`:
/// room id, invite id, invite secret, the host's fingerprint, the expiry (seconds since 1970), the
/// signaling server, the host's local addresses, and a tag over all of it made with the secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invite {
    pub conf: ConfId,
    pub inv: InviteId,
    pub key: [u8; 32],
    pub host: Fingerprint,
    /// Milliseconds since 1970; the link carries whole seconds.
    pub expires: i64,
    /// `HOST:PORT/FINGERPRINT`, or empty for an invite that works on the same network only.
    pub signal: String,
    pub addrs: Vec<String>,
}

/// Why a link was not accepted, in words for the user.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum InviteError {
    NotInvite,
    Version,
    Damaged,
    Expired,
}
impl std::fmt::Display for InviteError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            InviteError::NotInvite => "This is not a Tether Link group call link.",
            InviteError::Version => "This link needs a newer version of Tether Link.",
            InviteError::Damaged => "This link is damaged or was changed. Ask for a new one.",
            InviteError::Expired => "This link has expired. Ask for a new one.",
        })
    }
}

fn percent(s: &str) -> String {
    s.bytes().map(|b| match b {
        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b':' | b'/' | b'[' | b']' => (b as char).to_string(),
        _ => format!("%{b:02X}"),
    }).collect()
}
fn unpercent(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            out.push(u8::from_str_radix(s.get(i + 1..i + 3)?, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

impl Invite {
    fn tag(&self) -> [u8; 16] {
        let mut m = <Hmac<Sha256> as Mac>::new_from_slice(&self.key).expect("any key length");
        let addrs = self.addrs.join(",");
        m.update(INVITE_LABEL);
        m.update(&self.conf);
        m.update(&self.inv);
        m.update(&self.host);
        m.update(&((self.expires / 1000) as u64).to_be_bytes());
        m.update(&(self.signal.len() as u16).to_be_bytes());
        m.update(self.signal.as_bytes());
        m.update(&(addrs.len() as u16).to_be_bytes());
        m.update(addrs.as_bytes());
        m.finalize().into_bytes()[..16].try_into().expect("16 of 32 bytes")
    }
    pub fn link(&self) -> String {
        format!("tetherlink://join#v=1&c={}&i={}&k={}&h={}&x={}&s={}&a={}&t={}", b64(&self.conf), b64(&self.inv), b64(&self.key), b64(&self.host),
            self.expires / 1000, percent(&self.signal), percent(&self.addrs.join(",")), b64(&self.tag()))
    }
    /// Reads a link (or the text of its QR code). Refuses links that are not ours, damaged,
    /// changed (the tag no longer matches) or past their expiry.
    pub fn parse(text: &str, now_ms: i64) -> std::result::Result<Invite, InviteError> {
        let t = text.trim();
        let frag = t.strip_prefix("tetherlink://join#").ok_or(InviteError::NotInvite)?;
        let mut kv: HashMap<&str, &str> = HashMap::new();
        for p in frag.split('&') {
            let (k, v) = p.split_once('=').ok_or(InviteError::Damaged)?;
            if kv.insert(k, v).is_some() {
                return Err(InviteError::Damaged);
            }
        }
        match kv.get("v") {
            Some(&"1") => {}
            Some(_) => return Err(InviteError::Version),
            None => return Err(InviteError::Damaged),
        }
        let g = |k: &str| kv.get(k).copied().ok_or(InviteError::Damaged);
        let d = InviteError::Damaged;
        let addrs_s = unpercent(g("a")?).ok_or(d)?;
        let addrs: Vec<String> = if addrs_s.is_empty() { vec![] } else { addrs_s.split(',').map(String::from).collect() };
        if addrs.len() > 8 || addrs.iter().any(|a| a.len() > 80 || a.parse::<std::net::SocketAddr>().is_err()) {
            return Err(d);
        }
        let signal = unpercent(g("s")?).ok_or(d)?;
        if signal.len() > 300 || (!signal.is_empty() && crate::signal::SignalUrl::parse(&signal).is_err()) {
            return Err(d);
        }
        let secs: i64 = g("x")?.parse().map_err(|_| d)?;
        let inv = Invite {
            conf: unb64n(g("c")?).ok_or(d)?,
            inv: unb64n(g("i")?).ok_or(d)?,
            key: unb64n(g("k")?).ok_or(d)?,
            host: unb64n(g("h")?).ok_or(d)?,
            expires: secs.checked_mul(1000).ok_or(d)?,
            signal,
            addrs,
        };
        let tag: [u8; 16] = unb64n(g("t")?).ok_or(d)?;
        if !bool::from(subtle::ConstantTimeEq::ct_eq(&inv.tag()[..], &tag[..])) {
            return Err(InviteError::Damaged);
        }
        if inv.expires <= now_ms {
            return Err(InviteError::Expired);
        }
        Ok(inv)
    }
}

// ---------------------------------------------------------------------------------------------
// Knocks: a guest with an invite asks the host to be let in.

fn hkdf32(ikm: &[u8], salt: &[u8], info: &[&[u8]]) -> [u8; 32] {
    struct Len;
    impl hkdf::KeyType for Len {
        fn len(&self) -> usize { 32 }
    }
    let mut out = [0u8; 32];
    hkdf::Salt::new(hkdf::HKDF_SHA256, salt).extract(ikm).expand(info, Len).and_then(|o| o.fill(&mut out)).expect("32-byte HKDF");
    out
}
/// The key knocks and the host's answers to them are encrypted with: only holders of the invite
/// have it, so the server in between learns neither the guest's name nor the answer.
pub fn knock_key(invite_key: &[u8; 32], conf: &ConfId, inv: &InviteId) -> [u8; 32] {
    hkdf32(invite_key, conf, &[KNOCK_LABEL, inv])
}
fn knock_aad(t: &str, room: &[u8; 16], conf: &ConfId, inv: &InviteId, from: &Fingerprint, to: &Fingerprint, ts: i64) -> Vec<u8> {
    [KNOCK_LABEL, t.as_bytes(), b"\0", room, conf, inv, from, to, &(ts as u64).to_be_bytes()].concat()
}
fn aead(k: &[u8; 32]) -> LessSafeKey {
    LessSafeKey::new(UnboundKey::new(&AES_256_GCM, k).expect("32-byte key"))
}

/// A knock or an answer to one. `t` is "vc.knock" (guest to host) or "vc.knock2" (host to guest);
/// `room` is a random id for this knock, so a signaling server pairs the two messages.
#[allow(clippy::too_many_arguments)]
pub fn knock_msg(t: &str, key: &[u8; 32], room: &[u8; 16], conf: &ConfId, inv: &InviteId, from: &Fingerprint, to: &Fingerprint, ts: i64, body: &Value) -> Value {
    let n: [u8; 12] = rand::random();
    let mut b = body.to_string().into_bytes();
    aead(key).seal_in_place_append_tag(Nonce::assume_unique_for_key(n), aead::Aad::from(knock_aad(t, room, conf, inv, from, to, ts)), &mut b).expect("seal");
    json!({"t": t, "v": 1, "room": b64(room), "conf": b64(conf), "inv": b64(inv), "from": b64(from), "to": b64(to), "ts": ts, "n": b64(&n), "ct": b64(&b)})
}
/// The fields of a knock (or an answer) that travel in clear.
pub struct Knock {
    pub t: String,
    pub room: [u8; 16],
    pub conf: ConfId,
    pub inv: InviteId,
    pub from: Fingerprint,
    pub to: Fingerprint,
    pub ts: i64,
    n: [u8; 12],
    ct: Vec<u8>,
}
impl Knock {
    pub fn parse(v: &Value) -> std::result::Result<Knock, Refused> {
        let s = |k: &str| v[k].as_str().unwrap_or("");
        let f = || -> Option<Knock> {
            if v["v"] != 1 { return None }
            let ct = unb64v(s("ct"))?;
            if ct.len() > 16 * 1024 { return None }
            Some(Knock { t: s("t").to_string(), room: unb64n(s("room"))?, conf: unb64n(s("conf"))?, inv: unb64n(s("inv"))?, from: unb64n(s("from"))?,
                to: unb64n(s("to"))?, ts: v["ts"].as_i64()?, n: unb64n(s("n"))?, ct })
        };
        f().filter(|k| k.t == "vc.knock" || k.t == "vc.knock2").ok_or(Refused::Malformed)
    }
    /// Decrypts with the invite's knock key; a wrong key or any changed field is refused.
    pub fn open(&self, key: &[u8; 32]) -> std::result::Result<Value, Refused> {
        let mut b = self.ct.clone();
        let n = aead(key).open_in_place(Nonce::assume_unique_for_key(self.n), aead::Aad::from(knock_aad(&self.t, &self.room, &self.conf, &self.inv, &self.from, &self.to, self.ts)), &mut b)
            .map_err(|_| Refused::BadSignature)?.len();
        b.truncate(n);
        serde_json::from_slice(&b).map_err(|_| Refused::Malformed)
    }
    pub fn replay_id(&self) -> Vec<u8> {
        [&self.from[..], &self.n].concat()
    }
}

// ---------------------------------------------------------------------------------------------
// The room

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub fp: Fingerprint,
    pub cert: Vec<u8>,
    pub name: String,
    /// Joined with a link, not as one of the host's contacts: shown as "guest" to everyone.
    pub guest: bool,
    /// Where the host last reached it directly (contacts only; empty for guests).
    pub addrs: Vec<String>,
    /// Joining order: the host is 0. Of two members, the one who joined later sets up their leg.
    pub order: u32,
}
impl Member {
    fn json(&self) -> Value {
        json!({"fp": b64(&self.fp), "cert": b64(&self.cert), "name": self.name, "guest": self.guest, "addrs": self.addrs, "order": self.order})
    }
    fn from_json(v: &Value) -> Option<Member> {
        let cert = unb64v(v["cert"].as_str()?)?;
        let fp: Fingerprint = unb64_32(v["fp"].as_str()?).ok()?;
        if fingerprint(&cert) != fp || cert.len() > 4096 { return None }
        let name: String = v["name"].as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(60).collect();
        Some(Member { fp, cert, name: if name.trim().is_empty() { "Guest".into() } else { name.trim().into() }, guest: v["guest"] == true,
            addrs: crate::vlink::clean_addrs(&v["addrs"]), order: v["order"].as_u64()? as u32 })
    }
}
#[derive(Clone, Debug)]
pub struct Waiting {
    pub fp: Fingerprint,
    pub cert: Vec<u8>,
    pub name: String,
    pub since: i64,
    /// The knock's id and key, to answer it.
    pub room: [u8; 16],
    pub inv: InviteId,
}
#[derive(Clone, Debug)]
struct InviteRec {
    key: [u8; 32],
    expires: i64,
    revoked: bool,
}

/// What the host does with a knock.
#[derive(Debug)]
pub enum KnockOutcome {
    /// Refused, with words for the guest; `key` answers it (None: not even worth an answer).
    Refuse { why: &'static str, key: Option<[u8; 32]> },
    /// In the waiting room until the host decides.
    Wait { key: [u8; 32] },
    /// Let in at once (the waiting room is off).
    Admit { key: [u8; 32], member: Member },
}

/// A change the host made, as each member applies it.
#[derive(Debug, PartialEq, Eq)]
pub enum Applied {
    Roster { joined: Vec<Member>, left: Vec<Fingerprint> },
    Key(u32),
    Removed(Fingerprint),
    RemovedMe,
    Locked(bool),
    Ended,
    MuteAll,
    Mode(Mode),
}

pub struct Conf {
    pub id: ConfId,
    pub host: Fingerprint,
    pub me: Fingerprint,
    pub mode: Mode,
    pub members: Vec<Member>,
    pub waiting: Vec<Waiting>,
    pub locked: bool,
    /// Guests with a valid link wait until the host lets them in (on unless the host turns it off).
    pub waiting_room: bool,
    invites: HashMap<InviteId, InviteRec>,
    pub removed: Vec<Fingerprint>,
    /// The room's media key and its number; a new one whenever someone leaves or is removed.
    pub epoch: u32,
    pub key: Option<[u8; 32]>,
    next_order: u32,
    pub ended: bool,
    /// The host left without ending the call: the others go on, but nobody can join or be removed.
    pub host_left: bool,
    /// The group-call server's address, in SFU mode.
    pub sfu: String,
    /// The host's certificate, known before the first roster (a guest learns it when let in).
    pub host_cert: Option<Vec<u8>>,
}

impl Conf {
    /// A new room, with this device as its host.
    pub fn host_new(me: Member, mode: Mode) -> Conf {
        let fp = me.fp;
        let mut m = me;
        m.order = 0;
        m.guest = false;
        Conf { id: rand::random(), host: fp, me: fp, mode, members: vec![m], waiting: vec![], locked: false, waiting_room: true, invites: HashMap::new(),
            removed: vec![], epoch: 0, key: Some(random32()), next_order: 1, ended: false, host_left: false, sfu: String::new(), host_cert: None }
    }
    /// A room someone else hosts, as it looks before its first roster arrives.
    pub fn joined(id: ConfId, host: Fingerprint, me: Fingerprint, mode: Mode) -> Conf {
        Conf { id, host, me, mode, members: vec![], waiting: vec![], locked: false, waiting_room: true, invites: HashMap::new(), removed: vec![], epoch: 0,
            key: None, next_order: 0, ended: false, host_left: false, sfu: String::new(), host_cert: None }
    }
    pub fn is_host(&self) -> bool {
        self.host == self.me
    }
    pub fn member(&self, fp: &Fingerprint) -> Option<&Member> {
        self.members.iter().find(|m| m.fp == *fp)
    }
    pub fn has(&self, fp: &Fingerprint) -> bool {
        self.member(fp).is_some()
    }
    /// A certificate this room vouches for: members, and (for the host) guests waiting or let in.
    pub fn cert_of(&self, fp: &Fingerprint) -> Option<Vec<u8>> {
        self.member(fp).map(|m| m.cert.clone()).or_else(|| self.waiting.iter().find(|w| w.fp == *fp).map(|w| w.cert.clone()))
            .or_else(|| self.host_cert.clone().filter(|_| *fp == self.host))
    }
    pub fn my_order(&self) -> Option<u32> {
        self.member(&self.me).map(|m| m.order)
    }
    /// The members this device sets up a leg to: those who joined before it.
    pub fn to_dial(&self) -> Vec<Member> {
        // Through a group-call server, members only need their connection to the host.
        if self.mode == Mode::Sfu { return vec![] }
        let Some(mine) = self.my_order() else { return vec![] };
        self.members.iter().filter(|m| m.fp != self.me && m.order < mine).cloned().collect()
    }

    /// Whether one more person may join, and in words why not.
    pub fn can_add(&self) -> std::result::Result<(), &'static str> {
        if self.ended { return Err("The call has ended.") }
        if self.locked { return Err("The call is locked: nobody new can join.") }
        if self.mode == Mode::Mesh && self.members.len() >= MESH_MAX {
            return Err("A call without a group-call server holds 4 people. Switch to the group-call server to add more.");
        }
        if self.mode == Mode::Sfu && self.members.len() >= SFU_MAX {
            return Err("The call is full: the group-call server takes 8 people.");
        }
        Ok(())
    }
    fn add(&mut self, fp: Fingerprint, cert: Vec<u8>, name: String, guest: bool, addrs: Vec<String>) -> std::result::Result<Member, &'static str> {
        if let Some(m) = self.member(&fp) { return Ok(m.clone()) }
        self.can_add()?;
        let m = Member { fp, cert, name, guest, addrs, order: self.next_order };
        self.next_order += 1;
        self.removed.retain(|r| *r != fp);
        self.members.push(m.clone());
        Ok(m)
    }
    /// The host adds one of its contacts (invited with one tap; they still have to answer).
    pub fn add_contact(&mut self, fp: Fingerprint, cert: Vec<u8>, name: String, addrs: Vec<String>) -> std::result::Result<Member, &'static str> {
        if !self.is_host() { return Err("Only the host can add people.") }
        self.add(fp, cert, name, false, addrs)
    }

    // ---- invites (host) ----
    pub fn make_invite(&mut self, now: i64, ttl_ms: i64, signal: &str, addrs: &[String]) -> Invite {
        let i = Invite { conf: self.id, inv: rand::random(), key: random32(), host: self.host, expires: now + ttl_ms.clamp(60_000, INVITE_MAX_MS),
            signal: signal.to_string(), addrs: addrs.iter().take(8).cloned().collect() };
        // The link carries whole seconds.
        let i = Invite { expires: i.expires / 1000 * 1000, ..i };
        self.invites.insert(i.inv, InviteRec { key: i.key, expires: i.expires, revoked: false });
        i
    }
    pub fn revoke(&mut self, inv: &InviteId) -> bool {
        self.invites.get_mut(inv).map(|r| r.revoked = true).is_some()
    }
    pub fn revoke_all(&mut self) {
        self.invites.values_mut().for_each(|r| r.revoked = true);
    }
    /// The invites that still work: (id, expiry).
    pub fn live_invites(&self, now: i64) -> Vec<(InviteId, i64)> {
        self.invites.iter().filter(|(_, r)| !r.revoked && r.expires > now).map(|(k, r)| (*k, r.expires)).collect()
    }
    /// The knock key for an invite, valid or not (to answer a guest who knocked with it).
    pub fn any_invite_key(&self, inv: &InviteId) -> Option<[u8; 32]> {
        self.invites.get(inv).map(|r| knock_key(&r.key, &self.id, inv))
    }
    /// The knock key for an invite that is still valid.
    pub fn invite_key(&self, inv: &InviteId, now: i64) -> Option<[u8; 32]> {
        self.invites.get(inv).filter(|r| !r.revoked && r.expires > now).map(|r| knock_key(&r.key, &self.id, inv))
    }

    /// A guest's knock (host). `tls_fp` is who the connection or the server says sent it.
    pub fn knock(&mut self, v: &Value, tls_fp: &Fingerprint, replay: &mut Replay, now: i64) -> KnockOutcome {
        let refuse = |why| KnockOutcome::Refuse { why, key: None };
        let Ok(k) = Knock::parse(v) else { return refuse("malformed") };
        if k.t != "vc.knock" || k.conf != self.id || k.to != self.me || k.from != *tls_fp || !self.is_host() {
            return refuse("not for this call");
        }
        // An unknown, expired or revoked invite gets no answer it could learn anything from.
        let Some(key) = self.invites.get(&k.inv).map(|r| knock_key(&r.key, &self.id, &k.inv)) else { return refuse("no such invite") };
        let Ok(body) = k.open(&key) else { return refuse("wrong invite secret") };
        if !replay.fresh(&k.replay_id(), k.ts, now) {
            return refuse("stale or replayed");
        }
        let rec = &self.invites[&k.inv];
        if rec.revoked { return KnockOutcome::Refuse { why: "This link was withdrawn by the host.", key: Some(key) } }
        if rec.expires <= now { return KnockOutcome::Refuse { why: "This link has expired. Ask for a new one.", key: Some(key) } }
        let Some(cert) = body["cert"].as_str().and_then(unb64v).filter(|c| fingerprint(c) == k.from && c.len() < 4096) else { return refuse("certificate does not match") };
        if self.removed.contains(&k.from) {
            return KnockOutcome::Refuse { why: "The host removed you from this call.", key: Some(key) };
        }
        if let Err(why) = self.can_add() { return KnockOutcome::Refuse { why, key: Some(key) } }
        let name: String = body["name"].as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(60).collect();
        let name = if name.trim().is_empty() { "Guest".to_string() } else { name.trim().to_string() };
        if !self.waiting_room {
            return match self.add(k.from, cert, name, true, vec![]) {
                Ok(member) => KnockOutcome::Admit { key, member },
                Err(why) => KnockOutcome::Refuse { why, key: Some(key) },
            };
        }
        self.waiting.retain(|w| w.fp != k.from);
        self.waiting.push(Waiting { fp: k.from, cert, name, since: now, room: k.room, inv: k.inv });
        KnockOutcome::Wait { key }
    }
    /// The host lets a waiting guest in.
    pub fn admit(&mut self, fp: &Fingerprint) -> std::result::Result<(Member, Waiting), &'static str> {
        if !self.is_host() { return Err("Only the host can let people in.") }
        let w = self.waiting.iter().find(|w| w.fp == *fp).cloned().ok_or("That person is no longer waiting.")?;
        let m = self.add(w.fp, w.cert.clone(), w.name.clone(), true, vec![])?;
        self.waiting.retain(|x| x.fp != *fp);
        Ok((m, w))
    }
    /// The host turns a waiting guest away.
    pub fn refuse_waiting(&mut self, fp: &Fingerprint) -> Option<Waiting> {
        let w = self.waiting.iter().find(|w| w.fp == *fp).cloned();
        self.waiting.retain(|x| x.fp != *fp);
        w
    }
    /// A new media key; the people still in the room get it, nobody who left does.
    pub fn rotate(&mut self) {
        self.epoch += 1;
        self.key = Some(random32());
    }
    /// Someone left (or their leg with the host ended). Returns whether they were in.
    pub fn left(&mut self, fp: &Fingerprint) -> bool {
        let was = self.has(fp) && *fp != self.host;
        self.members.retain(|m| m.fp != *fp || m.fp == self.host);
        if was && self.is_host() { self.rotate(); }
        was
    }
    /// The host removes someone: they cannot come back with the same link.
    pub fn remove(&mut self, fp: &Fingerprint) -> std::result::Result<(), &'static str> {
        if !self.is_host() { return Err("Only the host can remove people.") }
        if *fp == self.host { return Err("The host cannot remove themselves; leave or end the call instead.") }
        if !self.has(fp) && !self.waiting.iter().any(|w| w.fp == *fp) { return Err("That person is not in the call.") }
        self.waiting.retain(|w| w.fp != *fp);
        self.members.retain(|m| m.fp != *fp);
        if !self.removed.contains(fp) { self.removed.push(*fp); }
        self.rotate();
        Ok(())
    }

    // ---- what the host sends ----
    pub fn roster(&self) -> Value {
        json!({"t": "conf.roster", "conf": b64(&self.id), "host": b64(&self.host), "mode": self.mode.as_str(), "locked": self.locked,
               "sfu": self.sfu, "members": self.members.iter().map(Member::json).collect::<Vec<_>>()})
    }
    pub fn key_msg(&self) -> Option<Value> {
        self.key.map(|k| json!({"t": "conf.key", "conf": b64(&self.id), "epoch": self.epoch, "key": b64(&k)}))
    }
    pub fn control(&self, t: &str, extra: Value) -> Value {
        let mut v = json!({"t": t, "conf": b64(&self.id)});
        if let (Some(o), Value::Object(e)) = (v.as_object_mut(), extra) { o.extend(e); }
        v
    }

    // ---- what each member accepts ----
    /// A control message that arrived on the leg with `from`. Only the host may send these; from
    /// anyone else, or for another room, it is refused, whatever it says.
    pub fn apply(&mut self, from: &Fingerprint, b: &Value) -> std::result::Result<Applied, Refused> {
        if b["conf"].as_str().and_then(conf_from) != Some(self.id) { return Err(Refused::NotForMe) }
        if *from != self.host || self.is_host() { return Err(Refused::NotForMe) }
        match b["t"].as_str().unwrap_or("") {
            "conf.roster" => {
                let list: Vec<Member> = b["members"].as_array().ok_or(Refused::Malformed)?.iter().take(256).filter_map(Member::from_json).collect();
                if !list.iter().any(|m| m.fp == self.host) { return Err(Refused::Malformed) }
                let joined: Vec<Member> = list.iter().filter(|m| !self.has(&m.fp)).cloned().collect();
                let left: Vec<Fingerprint> = self.members.iter().filter(|m| !list.iter().any(|n| n.fp == m.fp)).map(|m| m.fp).collect();
                self.members = list;
                self.locked = b["locked"] == true;
                self.mode = Mode::parse(b["mode"].as_str().unwrap_or(""));
                self.sfu = b["sfu"].as_str().unwrap_or("").chars().take(300).collect();
                Ok(Applied::Roster { joined, left })
            }
            "conf.key" => {
                let epoch = b["epoch"].as_u64().ok_or(Refused::Malformed)? as u32;
                let key: [u8; 32] = b["key"].as_str().and_then(unb64n).ok_or(Refused::Malformed)?;
                // Keys only move forward: an old one replayed by anyone is ignored.
                if self.key.is_some() && epoch == self.epoch && self.key == Some(key) { return Ok(Applied::Key(epoch)) }
                if self.key.is_some() && epoch <= self.epoch { return Err(Refused::Replayed) }
                self.epoch = epoch;
                self.key = Some(key);
                Ok(Applied::Key(epoch))
            }
            "conf.remove" => {
                let fp: Fingerprint = b["fp"].as_str().and_then(unb64n).ok_or(Refused::Malformed)?;
                if fp == self.me { self.ended = true; return Ok(Applied::RemovedMe) }
                self.members.retain(|m| m.fp != fp);
                Ok(Applied::Removed(fp))
            }
            "conf.lock" => { self.locked = b["on"] == true; Ok(Applied::Locked(self.locked)) }
            "conf.end" => { self.ended = true; Ok(Applied::Ended) }
            "conf.muteall" => Ok(Applied::MuteAll),
            "conf.mode" => { self.mode = Mode::parse(b["mode"].as_str().unwrap_or("")); self.sfu = b["sfu"].as_str().unwrap_or("").chars().take(300).collect(); Ok(Applied::Mode(self.mode)) }
            _ => Err(Refused::Malformed),
        }
    }

    /// The window's view: who is in, who waits, the lock, the key's number. No keys or certificates.
    pub fn state(&self, now: i64) -> Value {
        json!({"conf": b64(&self.id), "host": b64(&self.host), "me": b64(&self.me), "isHost": self.is_host(), "mode": self.mode.as_str(),
               "locked": self.locked, "waitingRoom": self.waiting_room, "epoch": self.epoch, "ended": self.ended, "hostLeft": self.host_left, "sfu": self.sfu,
               "max": if self.mode == Mode::Mesh { MESH_MAX } else { SFU_MAX }, "warnAt": MESH_WARN,
               "members": self.members.iter().map(|m| json!({"fp": b64(&m.fp), "name": m.name, "guest": m.guest, "host": m.fp == self.host, "me": m.fp == self.me, "order": m.order})).collect::<Vec<_>>(),
               "waiting": self.waiting.iter().map(|w| json!({"fp": b64(&w.fp), "name": w.name, "since": w.since})).collect::<Vec<_>>(),
               "invites": self.live_invites(now).iter().map(|(i, x)| json!({"id": b64(i), "expires": x})).collect::<Vec<_>>()})
    }
}

/// The per-frame media key of one epoch, for a group-call server room: HKDF of the room key, so the
/// raw room key itself never reaches a frame encryptor.
pub fn media_key(room_key: &[u8; 32], conf: &ConfId, epoch: u32) -> [u8; 32] {
    hkdf32(room_key, conf, &[MEDIA_LABEL, &epoch.to_be_bytes()])
}

/// A short words-only error for the window.
pub fn words(e: &'static str) -> crate::Error {
    proto(e)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{identity::Identity, hub::now_ms};

    fn member(id: &Identity, name: &str) -> Member {
        Member { fp: id.fingerprint(), cert: id.cert.clone(), name: name.into(), guest: false, addrs: vec![], order: 0 }
    }
    fn knock(guest: &Identity, i: &Invite, name: &str, ts: i64) -> Value {
        let k = knock_key(&i.key, &i.conf, &i.inv);
        knock_msg("vc.knock", &k, &rand::random(), &i.conf, &i.inv, &guest.fingerprint(), &i.host, ts, &json!({"name": name, "cert": b64(&guest.cert)}))
    }

    #[test]
    fn invite_links_round_trip_and_refuse_changes_and_expiry() {
        let host = Identity::generate().unwrap();
        let mut c = Conf::host_new(member(&host, "Host"), Mode::Mesh);
        let now = 1_900_000_000_000;
        let fp = [9u8; 32];
        let i = c.make_invite(now, 3_600_000, &format!("signal.example.test:47300/{}", b64(&fp)), &["192.0.2.10:47111".into()]);
        let link = i.link();
        assert!(link.starts_with("tetherlink://join#"), "the secret is in the fragment: {link}");
        assert!(!link.split('#').next().unwrap().contains("k="));
        assert_eq!(Invite::parse(&link, now).unwrap(), i);
        assert_eq!(Invite::parse(&format!("  {link}\n"), now).unwrap(), i);
        // Every field is covered by the tag: change any one and the link is refused.
        for (k, v) in [("x", (i.expires / 1000 + 86400).to_string()), ("h", b64(&[1u8; 32])), ("c", b64(&[2u8; 16])), ("i", b64(&[3u8; 8])),
                       ("s", "".into()), ("a", "198.51.100.7:47111".into()), ("k", b64(&[4u8; 32]))] {
            let changed: String = link.split('&').map(|p| if p.starts_with(&format!("{k}=")) { format!("{k}={v}") } else { p.to_string() }).collect::<Vec<_>>().join("&");
            assert_ne!(changed, link);
            assert_eq!(Invite::parse(&changed, now), Err(InviteError::Damaged), "changed {k}");
        }
        assert_eq!(Invite::parse(&link, i.expires), Err(InviteError::Expired));
        assert_eq!(Invite::parse(&link, i.expires + 1), Err(InviteError::Expired));
        assert_eq!(Invite::parse(&link.replace("#v=1", "#v=2"), now), Err(InviteError::Version));
        assert_eq!(Invite::parse(&link.replace('#', "?"), now), Err(InviteError::NotInvite), "a link with the secret in the query is not ours");
        assert_eq!(Invite::parse("tetherlink://peer?v=1", now), Err(InviteError::NotInvite));
        assert_eq!(Invite::parse(&link[..link.len() - 5], now), Err(InviteError::Damaged));
        assert_eq!(Invite::parse(&format!("{link}&x=1"), now), Err(InviteError::Damaged), "a field twice");
        assert_eq!(Invite::parse("tetherlink://join#v=1&c=AAAA", now), Err(InviteError::Damaged));
        assert!(InviteError::Expired.to_string().contains("expired"));
    }

    #[test]
    fn a_guest_waits_until_admitted_and_bad_knocks_are_refused() {
        let (host, guest, other) = (Identity::generate().unwrap(), Identity::generate().unwrap(), Identity::generate().unwrap());
        let mut c = Conf::host_new(member(&host, "Host"), Mode::Mesh);
        let now = now_ms();
        let i = c.make_invite(now, 600_000, "", &[]);
        let mut r = Replay::default();
        let k = knock(&guest, &i, "Avery (guest)", now);
        // The connection must belong to the key the knock names.
        assert!(matches!(c.knock(&k, &other.fingerprint(), &mut r, now), KnockOutcome::Refuse { key: None, .. }));
        assert!(matches!(c.knock(&k, &guest.fingerprint(), &mut r, now), KnockOutcome::Wait { .. }));
        assert!(matches!(c.knock(&k, &guest.fingerprint(), &mut r, now), KnockOutcome::Refuse { key: None, .. }), "a replayed knock");
        assert_eq!(c.waiting.len(), 1);
        assert_eq!(c.waiting[0].name, "Avery (guest)");
        assert!(!c.has(&guest.fingerprint()), "waiting is not in");
        // A knock with the wrong secret (a guessed or changed link) is not answered at all.
        let mut wrong = i.clone();
        wrong.key = [7; 32];
        assert!(matches!(c.knock(&knock(&other, &wrong, "X", now), &other.fingerprint(), &mut r, now), KnockOutcome::Refuse { key: None, .. }));
        let mut tampered = knock(&other, &i, "X", now);
        tampered["ts"] = json!(now + 1);
        assert!(matches!(c.knock(&tampered, &other.fingerprint(), &mut r, now), KnockOutcome::Refuse { key: None, .. }), "a changed clear field breaks the encryption");
        let (m, _) = c.admit(&guest.fingerprint()).unwrap();
        assert!(m.guest && m.order == 1 && c.waiting.is_empty() && c.has(&guest.fingerprint()));
        // Revoked and expired invites are refused, in words.
        c.revoke(&i.inv);
        match c.knock(&knock(&other, &i, "Late", now), &other.fingerprint(), &mut r, now) {
            KnockOutcome::Refuse { why, key: Some(_) } => assert!(why.contains("withdrawn")),
            o => panic!("{o:?}"),
        }
        let j = c.make_invite(now, 60_000, "", &[]);
        match c.knock(&knock(&other, &j, "Late", now + 120_000 - 1000), &other.fingerprint(), &mut r, now + 120_000) {
            KnockOutcome::Refuse { why, .. } => assert!(why.contains("expired"), "{why}"),
            o => panic!("{o:?}"),
        }
        // With the waiting room off, a valid knock gets straight in, still as a guest.
        let late = Identity::generate().unwrap();
        c.waiting_room = false;
        let l = c.make_invite(now, 600_000, "", &[]);
        assert!(matches!(c.knock(&knock(&late, &l, "Kai", now), &late.fingerprint(), &mut r, now), KnockOutcome::Admit { member: Member { guest: true, .. }, .. }));
    }

    #[test]
    fn a_mesh_holds_four_and_a_locked_room_takes_nobody() {
        let ids: Vec<Identity> = (0..6).map(|_| Identity::generate().unwrap()).collect();
        let mut c = Conf::host_new(member(&ids[0], "Host"), Mode::Mesh);
        for (n, id) in ids[1..4].iter().enumerate() {
            let m = c.add_contact(id.fingerprint(), id.cert.clone(), format!("P{n}"), vec![]).unwrap();
            assert_eq!(m.order, n as u32 + 1);
        }
        let e = c.add_contact(ids[4].fingerprint(), ids[4].cert.clone(), "Fifth".into(), vec![]).unwrap_err();
        assert!(e.contains("holds 4"), "{e}");
        let now = now_ms();
        let i = c.make_invite(now, 600_000, "", &[]);
        match c.knock(&knock(&ids[5], &i, "Fifth guest", now), &ids[5].fingerprint(), &mut Replay::default(), now) {
            KnockOutcome::Refuse { why, key: Some(_) } => assert!(why.contains("holds 4")),
            o => panic!("{o:?}"),
        }
        c.mode = Mode::Sfu;
        assert!(c.can_add().is_ok(), "with a group-call server there is room");
        c.locked = true;
        assert!(c.can_add().unwrap_err().contains("locked"));
        // Through a server, members dial nobody but keep their leg to the host.
        let mut view = Conf::joined(c.id, c.host, ids[2].fingerprint(), Mode::Mesh);
        view.apply(&c.host, &c.roster()).unwrap();
        assert!(view.to_dial().is_empty());
        // In a mesh, who dials whom: the later one.
        c.mode = Mode::Mesh;
        view.apply(&c.host, &c.roster()).unwrap();
        let dial: Vec<u32> = view.to_dial().iter().map(|m| m.order).collect();
        assert_eq!(dial, vec![0, 1]);
    }

    #[test]
    fn only_the_host_controls_the_room_and_keys_move_on_when_someone_leaves() {
        let (h, a, b, x) = (Identity::generate().unwrap(), Identity::generate().unwrap(), Identity::generate().unwrap(), Identity::generate().unwrap());
        let mut host = Conf::host_new(member(&h, "Host"), Mode::Sfu);
        host.add_contact(a.fingerprint(), a.cert.clone(), "A".into(), vec![]).unwrap();
        host.add_contact(b.fingerprint(), b.cert.clone(), "B".into(), vec![]).unwrap();
        let mut va = Conf::joined(host.id, host.host, a.fingerprint(), Mode::Sfu);
        let mut vb = Conf::joined(host.id, host.host, b.fingerprint(), Mode::Sfu);
        for v in [&mut va, &mut vb] {
            assert!(matches!(v.apply(&host.host, &host.roster()).unwrap(), Applied::Roster { .. }));
            assert_eq!(v.apply(&host.host, &host.key_msg().unwrap()).unwrap(), Applied::Key(0));
        }
        let k0 = host.key.unwrap();
        assert_eq!((va.key, vb.key), (Some(k0), Some(k0)));
        // A member (or anyone) sending host messages is refused on the receiving side.
        let fake_remove = host.control("conf.remove", json!({"fp": b64(&b.fingerprint())}));
        assert_eq!(vb.apply(&a.fingerprint(), &fake_remove), Err(Refused::NotForMe));
        assert_eq!(vb.apply(&a.fingerprint(), &host.control("conf.end", json!({}))), Err(Refused::NotForMe));
        let mut forged = host.roster();
        forged["members"] = json!([]);
        assert_eq!(vb.apply(&x.fingerprint(), &forged), Err(Refused::NotForMe));
        assert!(!vb.ended && vb.has(&b.fingerprint()));
        // Another room's message is refused even from its host.
        let other = Conf::host_new(member(&h, "Host"), Mode::Mesh);
        assert_eq!(vb.apply(&host.host, &other.control("conf.end", json!({}))), Err(Refused::NotForMe));
        // The host removes B: a new key that B never gets; B learns it was removed.
        host.remove(&b.fingerprint()).unwrap();
        let k1 = host.key.unwrap();
        assert_ne!(k0, k1);
        assert_eq!(host.epoch, 1);
        assert_eq!(va.apply(&host.host, &host.key_msg().unwrap()).unwrap(), Applied::Key(1));
        assert_eq!(va.apply(&host.host, &fake_remove).unwrap(), Applied::Removed(b.fingerprint()));
        assert_eq!(vb.apply(&host.host, &fake_remove).unwrap(), Applied::RemovedMe);
        assert_eq!(va.key, Some(k1));
        assert_eq!(vb.key, Some(k0), "the removed member still has only the old key");
        assert_ne!(media_key(&k0, &host.id, 0), media_key(&k1, &host.id, 1));
        // An old key replayed later is ignored.
        let mut old = host.key_msg().unwrap();
        old["epoch"] = json!(0);
        old["key"] = json!(b64(&k0));
        assert_eq!(va.apply(&host.host, &old), Err(Refused::Replayed));
        assert_eq!(va.key, Some(k1));
        // Removed people cannot come back with the same link.
        let now = now_ms();
        let i = host.make_invite(now, 600_000, "", &[]);
        match host.knock(&knock(&b, &i, "B again", now), &b.fingerprint(), &mut Replay::default(), now) {
            KnockOutcome::Refuse { why, .. } => assert!(why.contains("removed")),
            o => panic!("{o:?}"),
        }
        // Someone leaving also moves the key on.
        assert!(host.left(&a.fingerprint()));
        assert_eq!(host.epoch, 2);
        assert!(!host.left(&a.fingerprint()), "only once");
        // Members cannot change the room themselves.
        assert!(va.remove(&h.fingerprint()).is_err());
        assert!(va.admit(&x.fingerprint()).is_err());
        assert!(va.add_contact(x.fingerprint(), x.cert.clone(), "X".into(), vec![]).is_err());
    }

    #[test]
    fn a_roster_with_a_certificate_that_does_not_match_its_fingerprint_is_dropped() {
        let (h, a, x) = (Identity::generate().unwrap(), Identity::generate().unwrap(), Identity::generate().unwrap());
        let mut host = Conf::host_new(member(&h, "Host"), Mode::Mesh);
        host.add_contact(a.fingerprint(), a.cert.clone(), "A".into(), vec![]).unwrap();
        let mut r = host.roster();
        r["members"][1]["cert"] = json!(b64(&x.cert));
        let mut v = Conf::joined(host.id, host.host, x.fingerprint(), Mode::Mesh);
        v.apply(&host.host, &r).unwrap();
        assert!(!v.has(&a.fingerprint()), "A's entry with someone else's certificate was dropped");
        assert_eq!(v.cert_of(&a.fingerprint()), None);
    }
}
