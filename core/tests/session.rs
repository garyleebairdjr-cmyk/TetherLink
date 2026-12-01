//! End-to-end over real TLS: pairing, refusal of strangers, sync and reconnects.
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};
use tetherlink_core::{frame, hub::Hub, identity::*, pairing::*, tls};
use tokio::{io::DuplexStream, time::timeout};
use tokio_rustls::{client::TlsStream, TlsConnector};

type C = TlsStream<DuplexStream>;

async fn connect(h: &Arc<Hub>, id: &Identity, pin: Option<Fingerprint>) -> std::io::Result<C> {
    let (a, b) = tokio::io::duplex(1 << 20);
    let h = h.clone();
    tokio::spawn(async move { h.serve(b, "test").await });
    TlsConnector::from(tls::client_config(id, pin).unwrap()).connect("x".try_into().unwrap(), a).await
}
async fn rd(c: &mut C) -> Value {
    timeout(Duration::from_secs(5), frame::read(c)).await.expect("timeout").expect("read")
}
async fn until(c: &mut C, t: &str) -> Value {
    loop {
        let v = rd(c).await;
        if v["t"] == t {
            return v;
        }
    }
}
fn hub() -> (tempfile::TempDir, Arc<Hub>) {
    let d = tempfile::tempdir().unwrap();
    let h = Hub::new(d.path(), "Laptop").unwrap();
    (d, h)
}
fn secret(h: &Hub) -> [u8; 32] {
    let q = h.open_pairing(&["127.0.0.1:1".into()]);
    unb64_32(q.split("&s=").nth(1).unwrap().split('&').next().unwrap()).unwrap()
}
async fn qr(h: &Arc<Hub>, id: &Identity, s: &[u8; 32]) -> Value {
    let d = h.identity.fingerprint();
    let mut c = connect(h, id, Some(d)).await.unwrap();
    let p = phone_proof(s, &d, &id.fingerprint());
    frame::write(&mut c, &json!({"t":"pair.qr","name":"Pixel","proof":b64(&p)})).await.unwrap();
    rd(&mut c).await
}
async fn paired() -> (tempfile::TempDir, Arc<Hub>, Identity) {
    let (d, h) = hub();
    let id = Identity::generate().unwrap();
    let s = secret(&h);
    assert_eq!(qr(&h, &id, &s).await["t"], "pair.ok");
    (d, h, id)
}
async fn session(h: &Arc<Hub>, id: &Identity) -> C {
    let mut c = connect(h, id, Some(h.identity.fingerprint())).await.unwrap();
    frame::write(&mut c, &json!({"t":"hello","v":1,"name":"Pixel"})).await.unwrap();
    until(&mut c, "hello").await;
    c
}
async fn eventually(f: impl Fn() -> bool) {
    for _ in 0..200 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("condition never became true");
}

#[tokio::test]
async fn qr_pairing_authenticates_both_sides_and_is_one_time() {
    let (_d, h) = hub();
    let (id, other) = (Identity::generate().unwrap(), Identity::generate().unwrap());
    let s = secret(&h);
    let ok = qr(&h, &id, &s).await;
    let d = h.identity.fingerprint();
    assert_eq!(ok["proof"], b64(&desktop_proof(&s, &d, &id.fingerprint())));
    // Replaying the secret from another device fails and does not replace the phone.
    assert_eq!(qr(&h, &other, &s).await["t"], "pair.failed");
    assert!(h.store().is_paired(&id.fingerprint()).unwrap());
    assert!(!h.store().is_paired(&other.fingerprint()).unwrap());
}
#[tokio::test]
async fn pairing_needs_an_open_window() {
    let (_d, h) = hub();
    let id = Identity::generate().unwrap();
    let s = secret(&h);
    h.close_pairing();
    assert_eq!(qr(&h, &id, &s).await["t"], "pair.failed");
}
#[tokio::test]
async fn wrong_desktop_certificate_is_refused_before_any_data() {
    let (_d, h) = hub();
    assert!(connect(&h, &Identity::generate().unwrap(), Some([9; 32])).await.is_err());
}
#[tokio::test]
async fn stranger_gets_no_session() {
    let (_d, h, _id) = paired().await;
    let mut c = connect(&h, &Identity::generate().unwrap(), None).await.unwrap();
    frame::write(&mut c, &json!({"t":"hello","v":1})).await.unwrap();
    assert_eq!(rd(&mut c).await["t"], "unpaired");
    assert!(frame::read(&mut c).await.is_err());
    assert!(h.status()["via"].is_null());
}
#[tokio::test]
async fn stolen_certificate_without_its_key_is_refused() {
    let (_d, h, id) = paired().await;
    let mallory = Identity::generate().unwrap();
    let forged = Identity { cert: id.cert.clone(), key: mallory.key };
    // Either our own TLS stack refuses the mismatch or the server does.
    let Ok(cfg) = std::panic::catch_unwind(|| tls::client_config(&forged, None)) else { return };
    let Ok(cfg) = cfg else { return };
    let (a, b) = tokio::io::duplex(1 << 20);
    let h2 = h.clone();
    let srv = tokio::spawn(async move { h2.serve(b, "test").await });
    let _ = TlsConnector::from(cfg).connect("x".try_into().unwrap(), a).await;
    assert!(srv.await.unwrap().is_err());
    assert!(h.status()["via"].is_null());
}
#[tokio::test]
async fn code_pairing_needs_both_users() {
    for (desktop_yes, phone_yes) in [(true, true), (false, true), (true, false)] {
        let (_d, h) = hub();
        let mut ev = h.events();
        h.open_pairing(&[]);
        let id = Identity::generate().unwrap();
        let mut c = connect(&h, &id, None).await.unwrap();
        let nonce = random32();
        frame::write(&mut c, &json!({"t":"pair.code","name":"P","commit":b64(&commit(&nonce))})).await.unwrap();
        let n = unb64_32(rd(&mut c).await["nonce"].as_str().unwrap()).unwrap();
        frame::write(&mut c, &json!({"t":"pair.reveal","nonce":b64(&nonce)})).await.unwrap();
        let e = timeout(Duration::from_secs(5), ev.recv()).await.unwrap().unwrap();
        assert_eq!(e["code"], code(&h.identity.fingerprint(), &id.fingerprint(), &n, &nonce));
        if phone_yes {
            frame::write(&mut c, &json!({"t":"pair.confirm"})).await.unwrap();
        } else {
            drop(c);
        }
        h.answer_code(desktop_yes);
        let want = desktop_yes && phone_yes;
        if want {
            eventually(|| h.store().is_paired(&id.fingerprint()).unwrap()).await;
        } else {
            loop {
                if timeout(Duration::from_secs(5), ev.recv()).await.unwrap().unwrap()["t"] == "pair.ended" {
                    break;
                }
            }
            assert!(!h.store().is_paired(&id.fingerprint()).unwrap());
        }
    }
}
#[tokio::test]
async fn changed_nonce_is_caught() {
    let (_d, h) = hub();
    h.open_pairing(&[]);
    let id = Identity::generate().unwrap();
    let mut c = connect(&h, &id, None).await.unwrap();
    frame::write(&mut c, &json!({"t":"pair.code","commit":b64(&commit(&[1; 32]))})).await.unwrap();
    rd(&mut c).await;
    frame::write(&mut c, &json!({"t":"pair.reveal","nonce":b64(&[2; 32])})).await.unwrap();
    assert!(frame::read(&mut c).await.is_err());
    assert!(!h.store().is_paired(&id.fingerprint()).unwrap());
}
#[tokio::test]
async fn sync_resumes_after_a_dropped_connection() {
    let (_d, h, id) = paired().await;
    let msg = |i: i64| json!({"kind":"mms","id":i,"thread":1,"date":i,"body":format!("m{i}"),"rcs":true,"sender":"+1555"});
    let mut c = session(&h, &id).await;
    assert_eq!(until(&mut c, "sync.pull").await["mms"], 0);
    frame::write(&mut c, &json!({"t":"sync.batch","messages":[msg(1),msg(2)],"sms":0,"mms":2,"more":true,"epoch":"e"})).await.unwrap();
    assert_eq!(until(&mut c, "sync.pull").await["mms"], 2);
    drop(c);
    let mut c = session(&h, &id).await;
    let pull = until(&mut c, "sync.pull").await;
    assert_eq!((pull["mms"].as_i64(), pull["epoch"].as_str()), (Some(2), Some("e")));
    // The phone repeats message 2; it must not be duplicated.
    frame::write(&mut c, &json!({"t":"sync.batch","messages":[msg(2),msg(3)],"sms":0,"mms":3,"epoch":"e"})).await.unwrap();
    eventually(|| h.store().messages(1, 9).unwrap().len() == 3).await;
}
#[tokio::test]
async fn uncertain_send_is_asked_about_and_never_resent() {
    let (_d, h, id) = paired().await;
    let mut c = session(&h, &id).await;
    let cid = h.send_text(1, &["+1".into()], "hi", "sms").unwrap();
    assert_eq!(until(&mut c, "send").await["cid"], cid);
    drop(c); // result lost
    eventually(|| h.status()["via"].is_null()).await;
    let mut c = session(&h, &id).await;
    until(&mut c, "sync.pull").await;
    assert_eq!(until(&mut c, "send.status").await["cids"], json!([cid]));
    frame::write(&mut c, &json!({"t":"send.result","cid":cid,"state":"sent"})).await.unwrap();
    eventually(|| h.store().outbox_pending().unwrap().is_empty()).await;
    assert!(timeout(Duration::from_millis(200), until(&mut c, "send")).await.is_err());
}
#[tokio::test]
async fn new_connection_replaces_the_old_one() {
    let (_d, h, id) = paired().await;
    let mut old = session(&h, &id).await;
    until(&mut old, "sync.pull").await;
    let mut new = session(&h, &id).await;
    until(&mut new, "sync.pull").await;
    let closed = async { while frame::read(&mut old).await.is_ok() {} };
    timeout(Duration::from_secs(5), closed).await.unwrap();
    assert!(h.request(json!({"t":"x"})));
    until(&mut new, "x").await;
}
#[tokio::test]
async fn unpair_wipes_everything() {
    let (_d, h, id) = paired().await;
    let mut c = session(&h, &id).await;
    frame::write(&mut c, &json!({"t":"sync.batch","messages":[{"kind":"sms","id":1,"thread":1}],"sms":1,"mms":0})).await.unwrap();
    eventually(|| h.store().messages(1, 9).unwrap().len() == 1).await;
    frame::write(&mut c, &json!({"t":"unpair"})).await.unwrap();
    eventually(|| h.store().peer().unwrap().is_none()).await;
    assert!(h.store().messages(1, 9).unwrap().is_empty());
}
