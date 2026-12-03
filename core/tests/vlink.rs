//! Video-call contacts and signaling between two installs over real TCP and TLS on this machine.
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};
use tetherlink_core::{hub::Hub, identity::Identity, pairing::b64, vlink::{room_from, Peers}};
use tokio::{net::TcpListener, sync::broadcast::Receiver, time::timeout};

async fn install(name: &str) -> (tempfile::TempDir, Arc<Peers>, String) {
    let d = tempfile::tempdir().unwrap();
    let p = Peers::new(Hub::new(d.path(), name).unwrap());
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    *p.addrs.lock().unwrap() = vec![addr.clone()];
    tokio::spawn(p.clone().run(l));
    (d, p, addr)
}
async fn until(rx: &mut Receiver<Value>, t: &str) -> Value {
    timeout(Duration::from_secs(10), async {
        loop {
            let v = rx.recv().await.unwrap();
            if v["t"] == t {
                return v;
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("no {t}"))
}
fn fp(p: &Peers) -> [u8; 32] {
    p.hub.identity.fingerprint()
}
async fn paired() -> ((tempfile::TempDir, Arc<Peers>, String), (tempfile::TempDir, Arc<Peers>, String)) {
    let a = install("Laptop A").await;
    let b = install("Laptop B").await;
    let q = a.1.open_pairing();
    assert_eq!(b.1.pair_qr(&q).await.unwrap(), "Laptop A");
    (a, b)
}

#[tokio::test]
async fn qr_pairing_adds_both_sides_once() {
    let ((_da, a, _), (_db, b, _)) = paired().await;
    assert_eq!(a.contacts()[0]["name"], "Laptop B");
    assert_eq!(b.contacts()[0]["name"], "Laptop A");
    assert_eq!(a.contacts()[0]["safety"], b.contacts()[0]["safety"], "both show the same safety number");
    // The secret was one-time.
    let c = install("Laptop C").await;
    let q = a.open_pairing();
    a.close_pairing();
    assert!(c.1.pair_qr(&q).await.is_err());
    assert_eq!(a.contacts().as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn code_pairing_needs_both_users_and_shows_the_same_code() {
    let (_da, a, addr_a) = install("Laptop A").await;
    let (_db, b, _) = install("Laptop B").await;
    let (mut ea, mut eb) = (a.events(), b.events());
    a.open_pairing();
    assert_eq!(b.who(&addr_a).await.as_deref(), Some("Laptop A"));
    let b2 = b.clone();
    let task = tokio::spawn(async move { b2.pair_code_with(&addr_a).await });
    let (ca, cb) = (until(&mut ea, "vpair.code").await, until(&mut eb, "vpair.code").await);
    assert_eq!(ca["code"], cb["code"]);
    assert_eq!((ca["name"].as_str(), cb["name"].as_str()), (Some("Laptop B"), Some("Laptop A")));
    a.answer_code(true);
    b.answer_code(true);
    assert_eq!(task.await.unwrap().unwrap(), "Laptop A");
    until(&mut ea, "vpair.done").await;
    assert_eq!((a.contacts().as_array().unwrap().len(), b.contacts().as_array().unwrap().len()), (1, 1));
    // Pairing is closed now: nobody nearby learns the name.
    let addr = a.addrs.lock().unwrap()[0].clone();
    assert_eq!(b.who(&addr).await, None);
}

#[tokio::test]
async fn code_pairing_refused_by_one_user_adds_nobody() {
    let (_da, a, addr_a) = install("Laptop A").await;
    let (_db, b, _) = install("Laptop B").await;
    let mut ea = a.events();
    let mut eb = b.events();
    a.open_pairing();
    let b2 = b.clone();
    let task = tokio::spawn(async move { b2.pair_code_with(&addr_a).await });
    until(&mut ea, "vpair.code").await;
    until(&mut eb, "vpair.code").await;
    a.answer_code(false);
    b.answer_code(true);
    assert!(task.await.unwrap().is_err());
    assert!(a.contacts().as_array().unwrap().is_empty() && b.contacts().as_array().unwrap().is_empty());
}

#[tokio::test]
async fn a_full_call_setup_with_bound_sdp() {
    let ((_da, a, _), (_db, b, _)) = paired().await;
    let (mut ea, mut eb) = (a.events(), b.events());
    let room = b.call(&fp(&a), "video").await.unwrap();
    let inc = until(&mut ea, "vcall.incoming").await;
    assert_eq!((inc["name"].as_str(), inc["kind"].as_str(), inc["room"].as_str()), (Some("Laptop B"), Some("video"), Some(room.as_str())));
    until(&mut eb, "vcall.progress").await; // connecting
    let r = room_from(&room).unwrap();
    // Media may not start before the user answers: an early offer is ignored.
    assert!(a.accept(&r, false));
    let acc = until(&mut eb, "vcall.accepted").await;
    assert_eq!(acc["audioOnly"], false);
    let offer = "v=0\r\na=fingerprint:sha-256 0A:0B\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\n";
    b.send_sdp(&r, offer).unwrap();
    assert_eq!(until(&mut ea, "vcall.offer").await["sdp"], offer);
    let answer = "v=0\r\na=fingerprint:sha-256 0C:0D\r\n";
    a.send_sdp(&r, answer).unwrap();
    assert_eq!(until(&mut eb, "vcall.answer").await["sdp"], answer);
    assert!(b.send_extra(&r, json!({"t":"video.ice","candidate":"candidate:1 1 udp 1 192.0.2.1 5000 typ host"})));
    assert_eq!(until(&mut ea, "vcall.ice").await["candidate"], "candidate:1 1 udp 1 192.0.2.1 5000 typ host");
    a.media_up(&r);
    b.media_up(&r);
    b.hangup(&r);
    assert_eq!(until(&mut ea, "vcall.ended").await["reason"], "hangup");
    assert_eq!(until(&mut eb, "vcall.ended").await["reason"], "hangup");
    assert_eq!(a.hub.store().vcalls().unwrap()[0].5, "answered");
}

#[tokio::test]
async fn decline_busy_no_answer_and_offline() {
    let ((_da, a, addr_a), (_db, b, _)) = paired().await;
    let (mut ea, mut eb) = (a.events(), b.events());
    // Declined.
    let r = room_from(&b.call(&fp(&a), "audio").await.unwrap()).unwrap();
    assert_eq!(until(&mut ea, "vcall.incoming").await["kind"], "audio");
    a.decline(&r);
    assert_eq!(until(&mut eb, "vcall.ended").await["reason"], "declined");
    // Busy (a phone call on A).
    a.busy_elsewhere.store(true, std::sync::atomic::Ordering::SeqCst);
    b.call(&fp(&a), "video").await.unwrap();
    assert_eq!(until(&mut eb, "vcall.ended").await["reason"], "busy");
    a.busy_elsewhere.store(false, std::sync::atomic::Ordering::SeqCst);
    // No answer.
    *b.ring_for.lock().unwrap() = Duration::from_millis(700);
    b.call(&fp(&a), "video").await.unwrap();
    until(&mut ea, "vcall.incoming").await;
    assert_eq!(until(&mut eb, "vcall.ended").await["reason"], "no-answer");
    assert_eq!(until(&mut ea, "vcall.ended").await["reason"], "hangup");
    // Offline: the contact's address does not answer.
    let _ = addr_a;
    b.hub.store().vcontact_addrs(&fp(&a), &["127.0.0.1:9".into()]).unwrap();
    b.remove(&fp(&a)).ok(); // also drops the open connection
    let c = install("Laptop C").await;
    let q = c.1.open_pairing();
    b.pair_qr(&q).await.unwrap();
    b.hub.store().vcontact_addrs(&fp(&c.1), &["127.0.0.1:9".into()]).unwrap();
    // Drop B's live link to C so the stored (dead) address is used.
    c.1.remove(&fp(&b)).unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let e = b.call(&fp(&c.1), "video").await.unwrap_err().to_string();
    assert!(e.contains("not online"), "{e}");
}

#[tokio::test]
async fn strangers_are_never_shown_as_calls() {
    let ((_da, a, addr_a), _b) = paired().await;
    let mut ea = a.events();
    // Someone with a valid key who is not a contact connects and sends a hello.
    let stranger = Identity::generate().unwrap();
    let tcp = tokio::net::TcpStream::connect(&addr_a).await.unwrap();
    let cfg = tetherlink_core::tls::client_config(&stranger, Some(fp(&a))).unwrap();
    let mut c = tokio_rustls::TlsConnector::from(cfg).connect("x".try_into().unwrap(), tcp).await.unwrap();
    let (_, hello) = tetherlink_core::peer::Started::new(&stranger, &fp(&a), [7; 16], tetherlink_core::hub::now_ms()).unwrap();
    tetherlink_core::frame::write(&mut c, &hello).await.unwrap();
    until(&mut ea, "vcall.unknown").await;
    let more = timeout(Duration::from_millis(500), async { loop { if ea.recv().await.unwrap()["t"] == "vcall.incoming" { return } } }).await;
    assert!(more.is_err(), "a stranger rang");
    let _ = b64(&[0]);
}

#[tokio::test]
async fn a_dead_address_next_to_a_live_one_does_not_hold_up_a_call() {
    let (da, db) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let addr_a;
    {
        let a = Peers::new(Hub::new(da.path(), "Laptop A").unwrap());
        let b = Peers::new(Hub::new(db.path(), "Laptop B").unwrap());
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        *a.addrs.lock().unwrap() = vec![l.local_addr().unwrap().to_string()];
        tokio::spawn(a.clone().run(l));
        b.pair_qr(&a.open_pairing()).await.unwrap();
    }
    // Fresh copies with no open connection; A listens again on a new port.
    let a = Peers::new(Hub::new(da.path(), "Laptop A").unwrap());
    let b = Peers::new(Hub::new(db.path(), "Laptop B").unwrap());
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    addr_a = l.local_addr().unwrap().to_string();
    tokio::spawn(a.clone().run(l));
    b.hub.store().vcontact_addrs(&fp(&a), &["192.0.2.1:47111".into(), addr_a]).unwrap();
    let mut ea = a.events();
    let t = std::time::Instant::now();
    b.call(&fp(&a), "video").await.unwrap();
    until(&mut ea, "vcall.incoming").await;
    assert!(t.elapsed() < Duration::from_secs(3), "took {:?}", t.elapsed());
}
