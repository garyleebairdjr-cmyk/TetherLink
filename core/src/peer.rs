//! Video-call contacts ("peers"): the call handshake, encrypted envelopes, the binding of the
//! WebRTC DTLS fingerprint to a pinned identity, and safety numbers. See docs/VIDEO_DESIGN.md
//! sections 3 and 4, docs/PROTOCOL.md, and testvectors/video-v1.json.
//!
//! Only signatures are made with the long-term identity key (Android keeps it in its Keystore,
//! where it can sign but not do key agreement). Each call agrees fresh ephemeral keys, signed by
//! both identities, so recording a call's signaling and stealing a key later reveals nothing.
use crate::{identity::{fingerprint, Fingerprint, Identity}, pairing::{b64, unb64_32}, proto, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use ring::{
    aead::{self, LessSafeKey, Nonce, UnboundKey, AES_256_GCM},
    agreement::{self, EphemeralPrivateKey, UnparsedPublicKey as AgreePub, ECDH_P256},
    hkdf,
    rand::SystemRandom,
    signature::{self, EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1, ECDSA_P256_SHA256_ASN1_SIGNING},
};
use serde_json::{json, Value};
use sha2::{Digest, Sha512};
use std::collections::HashMap;

pub type Room = [u8; 16];
/// How far a signed time may be from ours.
pub const SKEW_MS: i64 = 120_000;
const HS: &[u8] = b"tl-video-hs-v1\0";
const ENV: &[u8] = b"tl-video-env-v1\0";
const BIND: &[u8] = b"tl-video-bind-v1\0";
/// Largest envelope body we accept (an SDP with many candidates fits easily).
pub const MAX_BODY: usize = 64 * 1024;

pub fn random_room() -> Room {
    rand::random()
}
fn unb64(s: &Value) -> Result<Vec<u8>> {
    B64.decode(s.as_str().unwrap_or("")).map_err(|_| proto("bad base64"))
}
fn unb64_n<const N: usize>(s: &Value) -> Result<[u8; N]> {
    unb64(s)?.try_into().map_err(|_| proto(format!("expected {N} bytes")))
}

/// The P-256 public key (uncompressed, 65 bytes) inside a certificate. Our certificates (rcgen and
/// Android's Keystore) carry it in the one standard SubjectPublicKeyInfo form, found by its prefix.
pub fn cert_key(cert: &[u8]) -> Option<[u8; 65]> {
    const SPKI: [u8; 26] = [
        0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86, 0x48,
        0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
    ];
    let i = cert.windows(SPKI.len()).position(|w| w == SPKI)? + SPKI.len();
    cert.get(i..i + 65)?.try_into().ok().filter(|k: &[u8; 65]| k[0] == 4)
}
pub fn sign(id: &Identity, msg: &[u8]) -> Result<Vec<u8>> {
    let rng = SystemRandom::new();
    let k = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &id.key, &rng).map_err(|_| proto("bad identity key"))?;
    Ok(k.sign(&rng, msg).map_err(|_| proto("could not sign"))?.as_ref().to_vec())
}
pub fn verify(cert: &[u8], msg: &[u8], sig: &[u8]) -> bool {
    cert_key(cert).is_some_and(|k| signature::UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, k).verify(msg, sig).is_ok())
}
/// The public half of an identity, for tests and for checking our own certificate.
pub fn identity_key(id: &Identity) -> Option<Vec<u8>> {
    EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &id.key, &SystemRandom::new()).ok().map(|k| k.public_key().as_ref().to_vec())
}

pub fn hs_blob(room: &Room, from: &Fingerprint, to: &Fingerprint, role: u8, ts: i64, eph: &[u8; 65], peer_eph: &[u8; 65]) -> Vec<u8> {
    [HS, room, from, to, &[role], &(ts as u64).to_be_bytes(), eph, peer_eph].concat()
}
/// (key A→B, key B→A), where A started the call.
pub fn derive(z: &[u8], room: &Room, a: &Fingerprint, b: &Fingerprint, eph_a: &[u8; 65], eph_b: &[u8; 65]) -> ([u8; 32], [u8; 32]) {
    struct Len(usize);
    impl hkdf::KeyType for Len {
        fn len(&self) -> usize {
            self.0
        }
    }
    let info = [ENV, a, b, eph_a, eph_b].concat();
    let mut okm = [0u8; 64];
    hkdf::Salt::new(hkdf::HKDF_SHA256, room).extract(z).expand(&[&info], Len(64)).and_then(|o| o.fill(&mut okm)).expect("64 bytes is a valid HKDF length");
    (okm[..32].try_into().unwrap(), okm[32..].try_into().unwrap())
}
pub fn env_header(from: &Fingerprint, to: &Fingerprint, room: &Room, seq: u64) -> Vec<u8> {
    [ENV, from, to, room, &seq.to_be_bytes()].concat()
}
fn nonce(seq: u64) -> Nonce {
    let mut n = [0u8; 12];
    n[4..].copy_from_slice(&seq.to_be_bytes());
    Nonce::assume_unique_for_key(n)
}
fn aead_key(k: &[u8; 32]) -> LessSafeKey {
    LessSafeKey::new(UnboundKey::new(&AES_256_GCM, k).expect("32-byte key"))
}
pub fn seal(key: &[u8; 32], from: &Fingerprint, to: &Fingerprint, room: &Room, seq: u64, plain: &[u8]) -> Vec<u8> {
    let mut b = plain.to_vec();
    aead_key(key).seal_in_place_append_tag(nonce(seq), aead::Aad::from(env_header(from, to, room, seq)), &mut b).expect("seal");
    b
}
pub fn open(key: &[u8; 32], from: &Fingerprint, to: &Fingerprint, room: &Room, seq: u64, ct: &[u8]) -> Option<Vec<u8>> {
    let mut b = ct.to_vec();
    let n = aead_key(key).open_in_place(nonce(seq), aead::Aad::from(env_header(from, to, room, seq)), &mut b).ok()?.len();
    b.truncate(n);
    Some(b)
}

pub fn bind_blob(room: &Room, from: &Fingerprint, to: &Fingerprint, role: u8, ts: i64, nonce: &[u8; 16], dtls: &str) -> Vec<u8> {
    [BIND, room, from, to, &[role], &(ts as u64).to_be_bytes(), nonce, &(dtls.len() as u16).to_be_bytes(), dtls.as_bytes()].concat()
}
/// The value of an SDP's `a=fingerprint:` line ("sha-256 AB:CD:…"). All of them must agree.
pub fn sdp_fingerprint(sdp: &str) -> Option<String> {
    let mut found: Option<String> = None;
    for l in sdp.lines() {
        if let Some(v) = l.trim().strip_prefix("a=fingerprint:") {
            let v = v.trim();
            let (alg, hex) = v.split_once(' ')?;
            let v = format!("{} {}", alg.to_ascii_lowercase(), hex.trim().to_ascii_uppercase());
            match &found {
                Some(f) if *f != v => return None,
                _ => found = Some(v),
            }
        }
    }
    found.filter(|f| f.starts_with("sha-256 "))
}

/// Twelve groups of five digits, the same on both sides, to compare in person or on a call.
pub fn safety_number(a: &Fingerprint, b: &Fingerprint) -> String {
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    let h = Sha512::new().chain_update(b"tl-safety-v1\0").chain_update(lo).chain_update(hi).finalize();
    (0..12)
        .map(|i| {
            let n = h[i * 5..i * 5 + 5].iter().fold(0u64, |a, b| (a << 8) | *b as u64);
            format!("{:05}", n % 100_000)
        })
        .collect::<Vec<_>>()
        .join(" ")
}
/// What the user sees next to a contact's name: the first 8 bytes of its fingerprint, in hex.
pub fn short_fp(fp: &Fingerprint) -> String {
    fp[..8].chunks(2).map(|c| format!("{:02X}{:02X}", c[0], c[1])).collect::<Vec<_>>().join(" ")
}

/// Signed messages seen recently, so a replayed one is refused.
#[derive(Default)]
pub struct Replay(HashMap<Vec<u8>, i64>);
impl Replay {
    /// True the first time `id` is seen with a time inside the window; false when replayed or stale.
    pub fn fresh(&mut self, id: &[u8], ts: i64, now: i64) -> bool {
        self.0.retain(|_, t| now - *t <= 2 * SKEW_MS);
        if (now - ts).abs() > SKEW_MS || self.0.contains_key(id) {
            return false;
        }
        self.0.insert(id.to_vec(), now);
        true
    }
}

/// Why a call setup message was refused. The UI turns these into plain words.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    Malformed,
    NotForMe,
    BadSignature,
    Stale,
    Replayed,
    FingerprintMismatch,
}
impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Refused::Malformed => "malformed message",
            Refused::NotForMe => "not addressed to this device",
            Refused::BadSignature => "signature does not match the contact",
            Refused::Stale => "too old or from the future",
            Refused::Replayed => "replayed",
            Refused::FingerprintMismatch => "encryption key does not match the signed one",
        })
    }
}

/// The caller's side of the handshake, until the answer arrives.
pub struct Started {
    room: Room,
    me: Fingerprint,
    peer: Fingerprint,
    eph: EphemeralPrivateKey,
    eph_pub: [u8; 65],
}
fn new_eph() -> Result<(EphemeralPrivateKey, [u8; 65])> {
    let k = EphemeralPrivateKey::generate(&ECDH_P256, &SystemRandom::new()).map_err(|_| proto("no randomness"))?;
    let p = k.compute_public_key().map_err(|_| proto("no public key"))?.as_ref().try_into().map_err(|_| proto("bad key"))?;
    Ok((k, p))
}
fn hello_msg(t: &str, room: &Room, me: &Fingerprint, peer: &Fingerprint, ts: i64, eph: &[u8; 65], sig: &[u8]) -> Value {
    json!({"t": t, "v": 1, "room": b64(room), "from": b64(me), "to": b64(peer), "ts": ts, "eph": b64(eph), "sig": b64(sig)})
}
/// The fields of a hello, checked for shape only.
pub struct Hello {
    pub room: Room,
    pub from: Fingerprint,
    pub to: Fingerprint,
    pub ts: i64,
    pub eph: [u8; 65],
    pub sig: Vec<u8>,
}
impl Hello {
    pub fn parse(v: &Value) -> std::result::Result<Self, Refused> {
        let f = || -> Result<Hello> {
            if v["v"] != 1 {
                return Err(proto("version"));
            }
            Ok(Hello {
                room: unb64_n(&v["room"])?,
                from: unb64_32(v["from"].as_str().unwrap_or(""))?,
                to: unb64_32(v["to"].as_str().unwrap_or(""))?,
                ts: v["ts"].as_i64().ok_or_else(|| proto("ts"))?,
                eph: unb64_n(&v["eph"])?,
                sig: unb64(&v["sig"])?,
            })
        };
        f().map_err(|_| Refused::Malformed)
    }
}

impl Started {
    /// Starts a call to `peer`: returns the state to keep and the `vc.hello` to send.
    pub fn new(id: &Identity, peer: &Fingerprint, room: Room, now: i64) -> Result<(Self, Value)> {
        let me = id.fingerprint();
        let (eph, eph_pub) = new_eph()?;
        let sig = sign(id, &hs_blob(&room, &me, peer, 0, now, &eph_pub, &[0; 65]))?;
        let v = hello_msg("vc.hello", &room, &me, peer, now, &eph_pub, &sig);
        Ok((Self { room, me, peer: *peer, eph, eph_pub }, v))
    }
    pub fn room(&self) -> Room {
        self.room
    }
    /// Checks the callee's `vc.hello2` against its pinned certificate and opens the channel.
    pub fn finish(self, reply: &Value, peer_cert: &[u8], replay: &mut Replay, now: i64) -> std::result::Result<Channel, Refused> {
        let h = Hello::parse(reply)?;
        if reply["t"] != "vc.hello2" || h.room != self.room || h.to != self.me || h.from != self.peer || fingerprint(peer_cert) != self.peer {
            return Err(Refused::NotForMe);
        }
        if !verify(peer_cert, &hs_blob(&h.room, &h.from, &h.to, 1, h.ts, &h.eph, &self.eph_pub), &h.sig) {
            return Err(Refused::BadSignature);
        }
        if !replay.fresh(&[&h.from[..], &h.eph].concat(), h.ts, now) {
            return Err(if (now - h.ts).abs() > SKEW_MS { Refused::Stale } else { Refused::Replayed });
        }
        let z = agreement::agree_ephemeral(self.eph, &AgreePub::new(&ECDH_P256, h.eph), |z| z.to_vec()).map_err(|_| Refused::Malformed)?;
        let (ab, ba) = derive(&z, &self.room, &self.me, &self.peer, &self.eph_pub, &h.eph);
        Ok(Channel::new(self.room, self.me, self.peer, ab, ba))
    }
}

/// The callee's side: checks a `vc.hello` from a pinned contact and returns the channel and the reply.
pub fn accept(id: &Identity, hello: &Value, peer_cert: &[u8], replay: &mut Replay, now: i64) -> std::result::Result<(Channel, Value), Refused> {
    let me = id.fingerprint();
    let h = Hello::parse(hello)?;
    if hello["t"] != "vc.hello" || h.to != me || fingerprint(peer_cert) != h.from {
        return Err(Refused::NotForMe);
    }
    if !verify(peer_cert, &hs_blob(&h.room, &h.from, &h.to, 0, h.ts, &h.eph, &[0; 65]), &h.sig) {
        return Err(Refused::BadSignature);
    }
    if !replay.fresh(&[&h.from[..], &h.eph].concat(), h.ts, now) {
        return Err(if (now - h.ts).abs() > SKEW_MS { Refused::Stale } else { Refused::Replayed });
    }
    let (eph, eph_pub) = new_eph().map_err(|_| Refused::Malformed)?;
    let sig = sign(id, &hs_blob(&h.room, &me, &h.from, 1, now, &eph_pub, &h.eph)).map_err(|_| Refused::Malformed)?;
    let z = agreement::agree_ephemeral(eph, &AgreePub::new(&ECDH_P256, h.eph), |z| z.to_vec()).map_err(|_| Refused::Malformed)?;
    let (ab, ba) = derive(&z, &h.room, &h.from, &me, &h.eph, &eph_pub);
    Ok((Channel::new(h.room, me, h.from, ba, ab), hello_msg("vc.hello2", &h.room, &me, &h.from, now, &eph_pub, &sig)))
}

/// An open, encrypted, two-way signaling channel for one call.
pub struct Channel {
    pub room: Room,
    pub me: Fingerprint,
    pub peer: Fingerprint,
    tx: [u8; 32],
    rx: [u8; 32],
    tx_seq: u64,
    /// The highest number received, and which of the 64 before it were received too.
    rx_seq: Option<u64>,
    rx_seen: u64,
}
/// How far back an envelope may arrive late. Two threads can send on one call at once, and the
/// host's forwarding adds another path, so envelopes can overtake each other.
const REPLAY_WINDOW: u64 = 64;
impl Channel {
    fn new(room: Room, me: Fingerprint, peer: Fingerprint, tx: [u8; 32], rx: [u8; 32]) -> Self {
        Self { room, me, peer, tx, rx, tx_seq: 0, rx_seq: None, rx_seen: 0 }
    }
    pub fn seal(&mut self, body: &Value) -> Value {
        let seq = self.tx_seq;
        self.tx_seq += 1;
        let ct = seal(&self.tx, &self.me, &self.peer, &self.room, seq, body.to_string().as_bytes());
        json!({"t":"vc.env","room":b64(&self.room),"from":b64(&self.me),"to":b64(&self.peer),"seq":seq,"ct":b64(&ct)})
    }
    /// Opens an envelope; refuses tampering, other rooms, any number seen before, and anything older
    /// than the window. One that arrives a little late, after a newer one, is still opened.
    pub fn open(&mut self, env: &Value) -> std::result::Result<Value, Refused> {
        let room: Room = unb64_n(&env["room"]).map_err(|_| Refused::Malformed)?;
        let from = unb64_32(env["from"].as_str().unwrap_or("")).map_err(|_| Refused::Malformed)?;
        let to = unb64_32(env["to"].as_str().unwrap_or("")).map_err(|_| Refused::Malformed)?;
        if room != self.room || from != self.peer || to != self.me {
            return Err(Refused::NotForMe);
        }
        let seq = env["seq"].as_u64().ok_or(Refused::Malformed)?;
        if let Some(top) = self.rx_seq {
            if seq == top || (seq < top && (top - seq > REPLAY_WINDOW || self.rx_seen >> (top - seq - 1) & 1 == 1)) {
                return Err(Refused::Replayed);
            }
        }
        let ct = unb64(&env["ct"]).map_err(|_| Refused::Malformed)?;
        if ct.len() > MAX_BODY {
            return Err(Refused::Malformed);
        }
        let plain = open(&self.rx, &from, &to, &room, seq, &ct).ok_or(Refused::BadSignature)?;
        // Only now, once it opened: a forged envelope must not mark a number as seen.
        match self.rx_seq {
            Some(top) if seq < top => self.rx_seen |= 1 << (top - seq - 1),
            Some(top) => {
                let up = seq - top;
                self.rx_seen = if up > REPLAY_WINDOW { 0 } else { (self.rx_seen << (up - 1) << 1) | 1 << (up - 1) };
                self.rx_seq = Some(seq);
            }
            None => self.rx_seq = Some(seq),
        }
        serde_json::from_slice(&plain).map_err(|_| Refused::Malformed)
    }

    /// Signs our SDP's DTLS fingerprint. `role` 0 = offer, 1 = answer.
    pub fn bind(&self, id: &Identity, role: u8, sdp: &str, now: i64) -> Result<Value> {
        let dtls = sdp_fingerprint(sdp).ok_or_else(|| proto("the SDP has no single sha-256 fingerprint"))?;
        let n: [u8; 16] = rand::random();
        let sig = sign(id, &bind_blob(&self.room, &self.me, &self.peer, role, now, &n, &dtls))?;
        Ok(json!({"ts": now, "nonce": b64(&n), "sig": b64(&sig)}))
    }
    /// Checks the peer's binding of the DTLS fingerprint in `sdp`. Media must not start without it.
    pub fn check_bind(&self, peer_cert: &[u8], role: u8, sdp: &str, bind: &Value, replay: &mut Replay, now: i64) -> std::result::Result<(), Refused> {
        let dtls = sdp_fingerprint(sdp).ok_or(Refused::FingerprintMismatch)?;
        let ts = bind["ts"].as_i64().ok_or(Refused::Malformed)?;
        let n: [u8; 16] = unb64_n(&bind["nonce"]).map_err(|_| Refused::Malformed)?;
        let sig = unb64(&bind["sig"]).map_err(|_| Refused::Malformed)?;
        if fingerprint(peer_cert) != self.peer {
            return Err(Refused::NotForMe);
        }
        if !verify(peer_cert, &bind_blob(&self.room, &self.peer, &self.me, role, ts, &n, &dtls), &sig) {
            return Err(Refused::BadSignature);
        }
        if !replay.fresh(&[&self.peer[..], &n].concat(), ts, now) {
            return Err(if (now - ts).abs() > SKEW_MS { Refused::Stale } else { Refused::Replayed });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn v() -> Value {
        serde_json::from_str(include_str!("../../testvectors/video-v1.json")).unwrap()
    }
    fn d(v: &Value) -> Vec<u8> {
        unb64(v).unwrap()
    }
    fn id(v: &Value, k: &str, c: &str) -> Identity {
        Identity { key: d(&v[k]), cert: d(&v[c]) }
    }
    fn fp32(v: &Value) -> Fingerprint {
        d(v).try_into().unwrap()
    }

    #[test]
    fn vectors_handshake_and_keys() {
        let v = v();
        let (h, room) = (&v["handshake"], unb64_n::<16>(&v["room"]).unwrap());
        let (fa, fb) = (fp32(&v["fpA"]), fp32(&v["fpB"]));
        assert_eq!(fingerprint(&d(&v["certA"])), fa);
        let (ea, eb): ([u8; 65], [u8; 65]) = (unb64_n(&h["ephA"]).unwrap(), unb64_n(&h["ephB"]).unwrap());
        let ts = v["ts"].as_i64().unwrap();
        assert_eq!(hs_blob(&room, &fa, &fb, 0, ts, &ea, &[0; 65]), d(&h["blobA"]));
        assert_eq!(hs_blob(&room, &fb, &fa, 1, h["tsB"].as_i64().unwrap(), &eb, &ea), d(&h["blobB"]));
        assert!(verify(&d(&v["certA"]), &d(&h["blobA"]), &d(&h["sigA"])));
        assert!(verify(&d(&v["certB"]), &d(&h["blobB"]), &d(&h["sigB"])));
        assert!(!verify(&d(&v["certB"]), &d(&h["blobA"]), &d(&h["sigA"])), "wrong key");
        let (ab, ba) = derive(&d(&h["ecdh"]), &room, &fa, &fb, &ea, &eb);
        assert_eq!((ab.to_vec(), ba.to_vec()), (d(&h["keyAB"]), d(&h["keyBA"])));
        // Our signatures verify too.
        let a = id(&v, "keyA_pkcs8", "certA");
        assert_eq!(identity_key(&a).unwrap(), cert_key(&a.cert).unwrap().to_vec());
        assert!(verify(&a.cert, b"x", &sign(&a, b"x").unwrap()));
    }

    #[test]
    fn vectors_envelope() {
        let v = v();
        let (e, room) = (&v["envelope"], unb64_n::<16>(&v["room"]).unwrap());
        let (fa, fb) = (fp32(&v["fpA"]), fp32(&v["fpB"]));
        let k: [u8; 32] = d(&v["handshake"]["keyAB"]).try_into().unwrap();
        let seq = e["seq"].as_u64().unwrap();
        assert_eq!(env_header(&fa, &fb, &room, seq), d(&e["header"]));
        assert_eq!(seal(&k, &fa, &fb, &room, seq, e["plaintext"].as_str().unwrap().as_bytes()), d(&e["ciphertext"]));
        assert_eq!(open(&k, &fa, &fb, &room, seq, &d(&e["ciphertext"])).unwrap(), e["plaintext"].as_str().unwrap().as_bytes());
        assert!(open(&k, &fa, &fb, &room, seq, &d(&e["tamperedCiphertext"])).is_none(), "tampered");
        assert!(open(&k, &fa, &fb, &room, seq + 1, &d(&e["ciphertext"])).is_none(), "other seq");
        assert!(open(&k, &fb, &fa, &room, seq, &d(&e["ciphertext"])).is_none(), "other direction");
    }

    #[test]
    fn vectors_binding_and_safety() {
        let v = v();
        let b = &v["bind"];
        let room = unb64_n::<16>(&v["room"]).unwrap();
        let (fa, fb) = (fp32(&v["fpA"]), fp32(&v["fpB"]));
        let blob = bind_blob(&room, &fa, &fb, 0, b["ts"].as_i64().unwrap(), &unb64_n(&b["nonce"]).unwrap(), b["dtls"].as_str().unwrap());
        assert_eq!(blob, d(&b["blob"]));
        assert!(verify(&d(&v["certA"]), &blob, &d(&b["sig"])));
        assert_eq!(safety_number(&fa, &fb).replace(' ', ""), v["safetyNumber"].as_str().unwrap());
        assert_eq!(safety_number(&fa, &fb), safety_number(&fb, &fa));
    }

    /// A full call setup between two fresh identities, and every way it must fail.
    #[test]
    fn handshake_channel_and_binding() {
        let (a, b, c) = (Identity::generate().unwrap(), Identity::generate().unwrap(), Identity::generate().unwrap());
        let (fa, fb) = (a.fingerprint(), b.fingerprint());
        let now = 1_800_000_000_000;
        let (mut ra, mut rb) = (Replay::default(), Replay::default());

        let (st, hello) = Started::new(&a, &fb, random_room(), now).unwrap();
        // The hello is checked against the pinned certificate of who it claims to be from.
        assert_eq!(accept(&b, &hello, &c.cert, &mut rb, now).err(), Some(Refused::NotForMe));
        assert_eq!(accept(&c, &hello, &a.cert, &mut rb, now).err(), Some(Refused::NotForMe), "not for c");
        let mut forged = hello.clone();
        forged["ts"] = json!(now + 1);
        assert_eq!(accept(&b, &forged, &a.cert, &mut rb, now).err(), Some(Refused::BadSignature));
        assert_eq!(accept(&b, &hello, &a.cert, &mut Replay::default(), now + SKEW_MS + 1).err(), Some(Refused::Stale));
        let (mut cb, reply) = accept(&b, &hello, &a.cert, &mut rb, now).unwrap();
        assert_eq!(accept(&b, &hello, &a.cert, &mut rb, now).err(), Some(Refused::Replayed));
        let mut ca = st.finish(&reply, &b.cert, &mut ra, now).unwrap();

        let env = ca.seal(&json!({"t":"video.ring"}));
        let mut bad = env.clone();
        bad["ct"] = json!(b64(&[0u8; 40]));
        assert_eq!(cb.open(&bad), Err(Refused::BadSignature));
        assert_eq!(cb.open(&env).unwrap()["t"], "video.ring");
        assert_eq!(cb.open(&env), Err(Refused::Replayed));
        assert_eq!(ca.open(&cb.seal(&json!({"t":"video.accept"}))).unwrap()["t"], "video.accept");
        assert_eq!(ca.open(&env), Err(Refused::NotForMe), "our own envelope reflected back");

        // Envelopes that overtake each other are all opened, each once; none older than the window.
        let (e1, e2, e3) = (ca.seal(&json!({"n":1})), ca.seal(&json!({"n":2})), ca.seal(&json!({"n":3})));
        assert_eq!(cb.open(&e3).unwrap()["n"], 3);
        assert_eq!(cb.open(&e1).unwrap()["n"], 1, "a late one still opens");
        assert_eq!(cb.open(&e1), Err(Refused::Replayed), "but only once");
        assert_eq!(cb.open(&e3), Err(Refused::Replayed));
        assert_eq!(cb.open(&e2).unwrap()["n"], 2);
        assert_eq!(cb.open(&e2), Err(Refused::Replayed));
        let old = ca.seal(&json!({"n":"old"}));
        for _ in 0..REPLAY_WINDOW { ca.seal(&json!({})); }
        assert!(cb.open(&ca.seal(&json!({}))).is_ok());
        assert_eq!(cb.open(&old), Err(Refused::Replayed), "older than the window");
        let mut forged = ca.seal(&json!({}));
        forged["ct"] = json!(b64(&[0u8; 40]));
        let real = ca.seal(&json!({"n":"real"}));
        assert_eq!(cb.open(&forged), Err(Refused::BadSignature));
        assert_eq!(cb.open(&real).unwrap()["n"], "real", "a forged envelope does not use up its number");

        // Binding: the answer's DTLS fingerprint signed by b, checked by a against b's pinned cert.
        let sdp = "v=0\r\na=fingerprint:sha-256 AA:BB\r\nm=video\r\na=fingerprint:sha-256 aa:bb\r\n";
        let bind = cb.bind(&b, 1, sdp, now).unwrap();
        assert_eq!(ca.check_bind(&c.cert, 1, sdp, &bind, &mut ra, now), Err(Refused::NotForMe), "wrong cert");
        assert_eq!(ca.check_bind(&b.cert, 0, sdp, &bind, &mut ra, now), Err(Refused::BadSignature), "wrong role");
        let swapped = sdp.replace("AA:BB", "AA:CC").replace("aa:bb", "aa:cc");
        assert_eq!(ca.check_bind(&b.cert, 1, &swapped, &bind, &mut ra, now), Err(Refused::BadSignature), "swapped DTLS key");
        assert_eq!(ca.check_bind(&b.cert, 1, sdp, &bind, &mut Replay::default(), now + SKEW_MS + 1), Err(Refused::Stale));
        let other = Channel::new(random_room(), fa, fb, [0; 32], [0; 32]);
        assert_eq!(other.check_bind(&b.cert, 1, sdp, &bind, &mut Replay::default(), now), Err(Refused::BadSignature), "wrong room");
        assert_eq!(ca.check_bind(&b.cert, 1, sdp, &bind, &mut ra, now), Ok(()));
        assert_eq!(ca.check_bind(&b.cert, 1, sdp, &bind, &mut ra, now), Err(Refused::Replayed));
        // An SDP whose sections disagree, or with no fingerprint, is never accepted.
        assert_eq!(sdp_fingerprint("a=fingerprint:sha-256 AA\r\na=fingerprint:sha-256 BB"), None);
        assert_eq!(sdp_fingerprint("v=0"), None);
    }

    #[test]
    fn cert_key_matches_generated_identities() {
        let a = Identity::generate().unwrap();
        assert_eq!(cert_key(&a.cert).map(|k| k.to_vec()), identity_key(&a));
        assert_eq!(short_fp(&[0xAB; 32]), "ABAB ABAB ABAB ABAB");
    }
}
