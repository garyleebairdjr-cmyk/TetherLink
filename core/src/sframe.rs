//! End-to-end encryption of media frames for group calls through a group-call server (SFU), and
//! the server's join tokens. See docs/VIDEO_DESIGN.md §8 and docs/PROTOCOL.md ("Group-call server").
//!
//! With a group-call server, the DTLS-SRTP of each connection ends at the server, so it could see
//! the media. Each frame is therefore encrypted again, end to end, before it is sent, with a key
//! only the people in the room have (the room's media key, replaced when anyone leaves or is
//! removed). The server forwards frames it cannot read.
//!
//! The frame layout follows LiveKit's frame encryption (the one libwebrtc's FrameCryptor writes):
//!
//! ```text
//! [clear header][AES-GCM ciphertext + 16-byte tag][IV, 12 bytes][IV length = 12][key index]
//! ```
//!
//! The clear header is what a forwarding server or a packetizer needs to read: for VP8, 10 bytes
//! of a keyframe and 3 of any other frame; for Opus, 1 byte. It is authenticated as additional
//! data, so it cannot be changed either. The key index is the key's epoch modulo 16 (libwebrtc's
//! key ring holds 16). The AES-128
//! key is PBKDF2-HMAC-SHA256 of the room's per-epoch media key, with LiveKit's salt and 100 000
//! rounds, as libwebrtc's key provider derives it.
use crate::{conf::{self, ConfId}, pairing::b64};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use hmac::{Hmac, Mac};
use ring::aead::{self, LessSafeKey, Nonce, UnboundKey, AES_128_GCM};
use serde_json::{json, Value};
use sha2::Sha256;
use std::{collections::HashMap, num::NonZeroU32, sync::atomic::{AtomicU64, Ordering}};

pub const SALT: &[u8] = b"LKFrameEncryptionKey";
/// People in one room on a group-call server; every client's offer carries this many receiving
/// groups (sound, camera, screen).
pub const SFU_SEATS: usize = 8;
const ROUNDS: u32 = 100_000;
const IV_LEN: usize = 12;
const TRAILER: usize = IV_LEN + 2;
/// Keys a receiver can hold by index, as libwebrtc's key provider (its key ring size).
pub const KEY_RING: u32 = 16;

/// What a frame carries, which decides how many bytes stay in clear.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Audio,
    Video,
}
fn clear_len(kind: Kind, frame: &[u8]) -> usize {
    let n = match kind {
        Kind::Audio => 1,
        // VP8: bit 0 of the first byte is 0 for a keyframe.
        Kind::Video => if frame.first().is_some_and(|b| b & 1 == 0) { 10 } else { 3 },
    };
    n.min(frame.len())
}

/// The AES key of one epoch.
pub fn frame_key(room_key: &[u8; 32], conf: &ConfId, epoch: u32) -> [u8; 16] {
    let material = conf::media_key(room_key, conf, epoch);
    let mut out = [0u8; 16];
    ring::pbkdf2::derive(ring::pbkdf2::PBKDF2_HMAC_SHA256, NonZeroU32::new(ROUNDS).expect("rounds"), SALT, &material, &mut out);
    out
}

/// Encrypts and decrypts one sender's frames. Holds the current key and the one before it, so
/// frames in flight when the key changes still play.
pub struct FrameCrypt {
    keys: HashMap<u8, LessSafeKey>,
    current: Option<u8>,
    order: Vec<u8>,
    /// Random per sender and key, then a counter: never the same IV twice under one key.
    salt: [u8; 4],
    counter: AtomicU64,
}
impl Default for FrameCrypt {
    fn default() -> Self { Self::new() }
}
impl FrameCrypt {
    pub fn new() -> Self {
        Self { keys: HashMap::new(), current: None, order: vec![], salt: rand::random(), counter: AtomicU64::new(0) }
    }
    /// The current key's epoch, if any.
    pub fn epoch_index(&self) -> Option<u8> {
        self.current
    }
    /// A new key for `epoch`; the previous one is kept for frames still on their way.
    pub fn set_key(&mut self, epoch: u32, key: &[u8; 16]) {
        let i = (epoch % KEY_RING) as u8;
        self.keys.insert(i, LessSafeKey::new(UnboundKey::new(&AES_128_GCM, key).expect("16-byte key")));
        self.order.retain(|x| *x != i);
        self.order.push(i);
        while self.order.len() > 2 {
            let old = self.order.remove(0);
            self.keys.remove(&old);
        }
        if self.current != Some(i) {
            self.current = Some(i);
            self.salt = rand::random();
            self.counter.store(0, Ordering::Relaxed);
        }
    }
    /// Forget every key (this device left the room).
    pub fn clear(&mut self) {
        self.keys.clear();
        self.order.clear();
        self.current = None;
    }
    pub fn encrypt(&self, kind: Kind, frame: &[u8]) -> Option<Vec<u8>> {
        let i = self.current?;
        let key = self.keys.get(&i)?;
        let h = clear_len(kind, frame);
        let mut iv = [0u8; IV_LEN];
        iv[..4].copy_from_slice(&self.salt);
        iv[4..].copy_from_slice(&self.counter.fetch_add(1, Ordering::Relaxed).to_be_bytes());
        let mut body = frame[h..].to_vec();
        key.seal_in_place_append_tag(Nonce::assume_unique_for_key(iv), aead::Aad::from(&frame[..h]), &mut body).ok()?;
        let mut out = Vec::with_capacity(h + body.len() + TRAILER);
        out.extend_from_slice(&frame[..h]);
        out.extend_from_slice(&body);
        out.extend_from_slice(&iv);
        out.push(IV_LEN as u8);
        out.push(i);
        Some(out)
    }
    /// None when the frame is not one of ours, was changed, or its key is unknown here.
    pub fn decrypt(&self, kind: Kind, data: &[u8]) -> Option<Vec<u8>> {
        if data.len() < TRAILER + 16 { return None }
        let i = data[data.len() - 1];
        if data[data.len() - 2] as usize != IV_LEN { return None }
        let key = self.keys.get(&i)?;
        let iv: [u8; IV_LEN] = data[data.len() - TRAILER..data.len() - 2].try_into().ok()?;
        let body = &data[..data.len() - TRAILER];
        let h = clear_len(kind, body).min(body.len().saturating_sub(16));
        let mut ct = body[h..].to_vec();
        let n = key.open_in_place(Nonce::assume_unique_for_key(iv), aead::Aad::from(&body[..h]), &mut ct).ok()?.len();
        ct.truncate(n);
        let mut out = body[..h].to_vec();
        out.extend_from_slice(&ct);
        Some(out)
    }
}

// ---------------------------------------------------------------------------------------------
// Join tokens

/// What a join token allows: one identity into one room until `expires` (ms since 1970); `host`
/// may also remove people from the server's room.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub room: ConfId,
    pub fp: [u8; 32],
    pub expires: i64,
    pub host: bool,
}
/// Tokens live this long: enough to join, too short to be worth keeping.
pub const TOKEN_MS: i64 = 10 * 60 * 1000;

fn tag(secret: &[u8], payload: &str) -> [u8; 32] {
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(secret).expect("any key length");
    m.update(b"tl-sfu-token-v1\0");
    m.update(payload.as_bytes());
    m.finalize().into_bytes().into()
}
impl Token {
    /// Made by the host with the server's secret (kept in a file outside any repository).
    pub fn sign(&self, secret: &[u8]) -> String {
        let p = json!({"r": b64(&self.room), "f": b64(&self.fp), "x": self.expires, "h": self.host}).to_string();
        let p = B64.encode(p);
        format!("{p}.{}", B64.encode(tag(secret, &p)))
    }
    /// Checked by the server: the tag, the expiry, and that it names the identity on the TLS
    /// connection.
    pub fn verify(text: &str, secret: &[u8], tls_fp: &[u8; 32], now_ms: i64) -> Result<Token, &'static str> {
        let (p, t) = text.split_once('.').ok_or("not a join token")?;
        let t = B64.decode(t).map_err(|_| "not a join token")?;
        if !bool::from(subtle::ConstantTimeEq::ct_eq(&tag(secret, p)[..], &t[..])) { return Err("the join token was not made with this server's secret") }
        let v: Value = serde_json::from_slice(&B64.decode(p).map_err(|_| "not a join token")?).map_err(|_| "not a join token")?;
        let room = v["r"].as_str().and_then(conf::conf_from).ok_or("not a join token")?;
        let fp: [u8; 32] = v["f"].as_str().and_then(|s| B64.decode(s).ok()).and_then(|b| b.try_into().ok()).ok_or("not a join token")?;
        let expires = v["x"].as_i64().ok_or("not a join token")?;
        if fp != *tls_fp { return Err("the join token is for someone else") }
        if expires <= now_ms { return Err("the join token has expired") }
        Ok(Token { room, fp, expires, host: v["h"] == true })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(epoch: u32) -> (FrameCrypt, FrameCrypt) {
        let k = frame_key(&[7; 32], &[1; 16], epoch);
        let (mut a, mut b) = (FrameCrypt::new(), FrameCrypt::new());
        a.set_key(epoch, &k);
        b.set_key(epoch, &k);
        (a, b)
    }

    #[test]
    fn frames_round_trip_keep_their_header_and_refuse_changes() {
        let (a, b) = pair(0);
        let key_frame: Vec<u8> = (0..200u8).map(|i| if i == 0 { 0x10 } else { i }).collect();
        let e = a.encrypt(Kind::Video, &key_frame).unwrap();
        assert_eq!(&e[..10], &key_frame[..10], "a keyframe's first 10 bytes stay readable for the packetizer");
        assert!(!e.windows(20).any(|w| w == &key_frame[50..70]), "the rest is not");
        assert_eq!(b.decrypt(Kind::Video, &e).unwrap(), key_frame);
        let delta = vec![0x11u8; 80];
        let e2 = a.encrypt(Kind::Video, &delta).unwrap();
        assert_eq!(&e2[..3], &delta[..3]);
        assert_eq!(b.decrypt(Kind::Video, &e2).unwrap(), delta);
        let opus = vec![0xf8u8, 1, 2, 3, 4];
        assert_eq!(b.decrypt(Kind::Audio, &a.encrypt(Kind::Audio, &opus).unwrap()).unwrap(), opus);
        // Any changed byte, the clear header included: refused.
        for at in [0, 5, 40, e.len() - 3] {
            let mut x = e.clone();
            x[at] ^= 1;
            assert!(b.decrypt(Kind::Video, &x).is_none(), "byte {at} changed");
        }
    }

    #[test]
    fn a_new_key_locks_out_whoever_only_had_the_old_one() {
        let (mut a, mut b) = pair(0);
        let (_, removed) = pair(0);
        let f = vec![0x11u8; 64];
        let k1 = frame_key(&[7; 32], &[1; 16], 1);
        a.set_key(1, &k1);
        b.set_key(1, &k1);
        let e = a.encrypt(Kind::Video, &f).unwrap();
        assert_eq!(*e.last().unwrap(), 1, "the key index is the epoch");
        assert_eq!(b.decrypt(Kind::Video, &e).unwrap(), f);
        assert!(removed.decrypt(Kind::Video, &e).is_none(), "the old key does not open frames under the new one");
        // Frames still in flight under the old key play for those who had it.
        let (old_sender, _) = pair(0);
        assert!(b.decrypt(Kind::Video, &old_sender.encrypt(Kind::Video, &f).unwrap()).is_some());
    }

    #[test]
    fn join_tokens_are_checked_for_secret_identity_and_expiry() {
        let t = Token { room: [3; 16], fp: [4; 32], expires: 2_000_000_000_000, host: false };
        let s = t.sign(b"CHANGE_ME-test-secret");
        assert_eq!(Token::verify(&s, b"CHANGE_ME-test-secret", &[4; 32], 1_900_000_000_000).unwrap(), t);
        assert!(Token::verify(&s, b"another secret", &[4; 32], 1_900_000_000_000).is_err());
        assert!(Token::verify(&s, b"CHANGE_ME-test-secret", &[5; 32], 1_900_000_000_000).is_err(), "someone else's token");
        assert!(Token::verify(&s, b"CHANGE_ME-test-secret", &[4; 32], 2_000_000_000_001).is_err(), "expired");
        let host = Token { host: true, ..t.clone() }.sign(b"CHANGE_ME-test-secret");
        // Turning a member's token into a host's breaks its tag.
        let forged = format!("{}.{}", host.split('.').next().unwrap(), s.split('.').nth(1).unwrap());
        assert!(Token::verify(&forged, b"CHANGE_ME-test-secret", &[4; 32], 1_900_000_000_000).is_err());
    }
}
