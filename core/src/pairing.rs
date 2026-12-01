use crate::{identity::Fingerprint, proto, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;

pub const LIFETIME: Duration = Duration::from_secs(120);
const MAX_WRONG: u8 = 3;

pub fn b64(b: &[u8]) -> String {
    B64.encode(b)
}
pub fn unb64_32(s: &str) -> Result<[u8; 32]> {
    B64.decode(s).ok().and_then(|v| v.try_into().ok()).ok_or_else(|| proto("expected 32 base64url bytes"))
}
pub fn random32() -> [u8; 32] {
    rand::random()
}

fn proof(secret: &[u8; 32], label: &str, d: &Fingerprint, p: &Fingerprint) -> [u8; 32] {
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(secret).expect("any key length works");
    m.update(label.as_bytes());
    m.update(d);
    m.update(p);
    m.finalize().into_bytes().into()
}
pub fn phone_proof(s: &[u8; 32], d: &Fingerprint, p: &Fingerprint) -> [u8; 32] {
    proof(s, "tl1-qr-phone", d, p)
}
pub fn desktop_proof(s: &[u8; 32], d: &Fingerprint, p: &Fingerprint) -> [u8; 32] {
    proof(s, "tl1-qr-desktop", d, p)
}
pub fn commit(nonce: &[u8; 32]) -> [u8; 32] {
    Sha256::new().chain_update("tl1-commit").chain_update(nonce).finalize().into()
}
pub fn code(d: &Fingerprint, p: &Fingerprint, nonce_d: &[u8; 32], nonce_p: &[u8; 32]) -> String {
    let h = Sha256::new()
        .chain_update("tl1-code").chain_update(d).chain_update(p).chain_update(nonce_d).chain_update(nonce_p)
        .finalize();
    format!("{:06}", u32::from_be_bytes([h[0], h[1], h[2], h[3]]) % 1_000_000)
}
pub fn same(a: &[u8; 32], b: &[u8; 32]) -> bool {
    a.ct_eq(b).into()
}

/// An open pairing window on the desktop.
pub struct Window {
    pub secret: [u8; 32],
    opened: Instant,
    wrong: u8,
    code_used: bool,
}
impl Default for Window {
    fn default() -> Self {
        Self::new()
    }
}
impl Window {
    pub fn new() -> Self {
        Self { secret: random32(), opened: Instant::now(), wrong: 0, code_used: false }
    }
    pub fn open(&self) -> bool {
        self.wrong < MAX_WRONG && self.opened.elapsed() < LIFETIME
    }
    /// Checks a phone's QR proof; returns our proof when it is right. The caller must drop
    /// the window after success, which makes the secret one-time.
    pub fn check_qr(&mut self, d: &Fingerprint, p: &Fingerprint, got: &[u8; 32]) -> Option<[u8; 32]> {
        if !self.open() {
            return None;
        }
        if !same(&phone_proof(&self.secret, d, p), got) {
            self.wrong += 1;
            return None;
        }
        Some(desktop_proof(&self.secret, d, p))
    }
    /// Only one code-pairing attempt per window, so guesses cannot be repeated unseen.
    pub fn begin_code(&mut self) -> bool {
        self.open() && !std::mem::replace(&mut self.code_used, true)
    }
    pub fn qr(&self, d: &Fingerprint, name: &str, addrs: &[String]) -> String {
        format!(
            "tetherlink://pair?v=1&fp={}&s={}&n={}&a={}",
            b64(d), b64(&self.secret), percent(name), percent(&addrs.join(","))
        )
    }
}

fn percent(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn shared_vectors() {
        let v: Value = serde_json::from_str(include_str!("../../testvectors/pairing.json")).unwrap();
        let g = |k: &str| unb64_32(v[k].as_str().unwrap()).unwrap();
        let (s, d, p, nd, np) = (g("secret"), g("fpD"), g("fpP"), g("nonceD"), g("nonceP"));
        assert_eq!(phone_proof(&s, &d, &p), g("phoneProof"));
        assert_eq!(desktop_proof(&s, &d, &p), g("desktopProof"));
        assert_eq!(commit(&np), g("commit"));
        assert_eq!(code(&d, &p, &nd, &np), v["code"].as_str().unwrap());
    }
    #[test]
    fn proof_is_bound_to_both_devices() {
        let (d, p, other) = ([1; 32], [2; 32], [3; 32]);
        let mut w = Window::new();
        let good = phone_proof(&w.secret, &d, &p);
        assert!(w.check_qr(&d, &other, &good).is_none());
        assert!(w.check_qr(&other, &p, &good).is_none());
        assert!(w.check_qr(&d, &p, &good).is_some());
    }
    #[test]
    fn closes_after_three_wrong_proofs() {
        let (d, p) = ([1; 32], [2; 32]);
        let mut w = Window::new();
        for _ in 0..3 {
            assert!(w.check_qr(&d, &p, &[0; 32]).is_none());
        }
        let good = phone_proof(&w.secret, &d, &p);
        assert!(w.check_qr(&d, &p, &good).is_none());
    }
    #[test]
    fn expires() {
        let mut w = Window::new();
        let Some(past) = Instant::now().checked_sub(LIFETIME) else { return };
        w.opened = past;
        let good = phone_proof(&w.secret, &[1; 32], &[2; 32]);
        assert!(w.check_qr(&[1; 32], &[2; 32], &good).is_none());
        assert!(!w.begin_code());
    }
    #[test]
    fn one_code_attempt() {
        let mut w = Window::new();
        assert!(w.begin_code());
        assert!(!w.begin_code());
    }
    #[test]
    fn qr_escapes() {
        let q = Window::new().qr(&[0; 32], "Gär's & PC", &["10.0.0.2:47110".into()]);
        assert!(q.contains("n=G%C3%A4r%27s%20%26%20PC&a=10.0.0.2%3A47110"), "{q}");
    }
}
