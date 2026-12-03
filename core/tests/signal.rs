//! Calls set up through the signaling server only (no direct connection), over real TCP and TLS.
use serde_json::{json, Value};
use std::{sync::Arc, time::{Duration, Instant}};
use tetherlink_core::{
    hub::Hub,
    identity::Identity,
    signal::{probe, Server, ServerOptions, SignalUrl},
    vlink::{room_from, Peers},
};
use tokio::{net::TcpListener, sync::broadcast::Receiver, time::timeout};

async fn until(rx: &mut Receiver<Value>, t: &str) -> Value {
    timeout(Duration::from_secs(10), async { loop { let v = rx.recv().await.unwrap(); if v["t"] == t { return v } } })
        .await.unwrap_or_else(|_| panic!("no {t}"))
}
fn fp(p: &Peers) -> [u8; 32] {
    p.hub.identity.fingerprint()
}
async fn server(opts: ServerOptions) -> (Arc<Server>, SignalUrl) {
    let s = Server::new(Identity::generate().unwrap(), opts);
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = SignalUrl { addr: l.local_addr().unwrap().to_string(), fp: s.fingerprint() };
    tokio::spawn(s.clone().run(l));
    (s, url)
}
/// Two installs that paired earlier, started again with no listener and only dead addresses for
/// each other, both on the server.
async fn pair_on(url: &SignalUrl) -> (Vec<tempfile::TempDir>, Arc<Peers>, Arc<Peers>) {
    let (da, db) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    {
        let a = Peers::new(Hub::new(da.path(), "Laptop A").unwrap());
        let b = Peers::new(Hub::new(db.path(), "Laptop B").unwrap());
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        *a.addrs.lock().unwrap() = vec![l.local_addr().unwrap().to_string()];
        tokio::spawn(a.clone().run(l));
        b.pair_qr(&a.open_pairing()).await.unwrap();
    }
    let a = Peers::new(Hub::new(da.path(), "Laptop A").unwrap());
    let b = Peers::new(Hub::new(db.path(), "Laptop B").unwrap());
    a.hub.store().vcontact_addrs(&fp(&b), &["127.0.0.1:9".into()]).unwrap();
    b.hub.store().vcontact_addrs(&fp(&a), &["127.0.0.1:9".into()]).unwrap();
    let (mut ea, mut eb) = (a.events(), b.events());
    a.set_signal(Some(url.clone()));
    b.set_signal(Some(url.clone()));
    for e in [&mut ea, &mut eb] {
        timeout(Duration::from_secs(10), async { loop { let v = e.recv().await.unwrap(); if v["t"] == "vsignal" && v["state"] == "connected" { return } } }).await.expect("on the server");
    }
    (vec![da, db], a, b)
}

#[tokio::test]
async fn a_call_through_the_server_only() {
    let (srv, url) = server(ServerOptions::default()).await;
    assert!(probe(&Identity::generate().unwrap(), &url).await.is_ok(), "the test button reaches it");
    let (_d, a, b) = pair_on(&url).await;
    let (mut ea, mut eb) = (a.events(), b.events());
    let room = b.call(&fp(&a), "video").await.unwrap();
    until(&mut ea, "vcall.incoming").await;
    let r = room_from(&room).unwrap();
    assert!(a.accept(&r, false));
    until(&mut eb, "vcall.accepted").await;
    let offer = "v=0\r\na=fingerprint:sha-256 0A:0B\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\n";
    b.send_sdp(&r, offer).unwrap();
    assert_eq!(until(&mut ea, "vcall.offer").await["sdp"], offer);
    a.send_sdp(&r, "v=0\r\na=fingerprint:sha-256 0C:0D\r\n").unwrap();
    until(&mut eb, "vcall.answer").await;
    assert!(a.send_extra(&r, json!({"t":"video.share","state":"on"})));
    assert_eq!(until(&mut eb, "vcall.share").await["state"], "on");
    b.hangup(&r);
    assert_eq!(until(&mut ea, "vcall.ended").await["reason"], "hangup");
    assert!(srv.counters.relayed.load(std::sync::atomic::Ordering::Relaxed) >= 8);
    assert_eq!(srv.rooms(), 1);
}

#[tokio::test]
async fn a_changed_envelope_is_refused_by_the_receiver() {
    let (_srv, url) = server(ServerOptions { tamper: true, ..Default::default() }).await;
    let (_d, a, b) = pair_on(&url).await;
    let (mut ea, mut eb) = (a.events(), b.events());
    b.call(&fp(&a), "video").await.unwrap();
    // The first envelope (the ring) arrives changed: A must not ring, and the call ends unverified.
    let ended = until(&mut eb, "vcall.ended").await;
    assert_eq!(ended["reason"], "verify", "{ended}");
    let rang = timeout(Duration::from_millis(500), async { loop { if ea.recv().await.unwrap()["t"] == "vcall.incoming" { return } } }).await;
    assert!(rang.is_err(), "a changed envelope rang");
}

#[tokio::test]
async fn offline_on_the_server_says_not_online_quickly() {
    let (_srv, url) = server(ServerOptions::default()).await;
    let (_d, a, b) = pair_on(&url).await;
    a.set_signal(None);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let t = Instant::now();
    let e = b.call(&fp(&a), "video").await.unwrap_err().to_string();
    assert!(e.contains("not online"), "{e}");
    assert!(t.elapsed() < Duration::from_secs(5), "took {:?}", t.elapsed());
}

#[tokio::test]
async fn a_stranger_on_the_server_never_rings_and_rooms_stay_with_their_pair() {
    let (srv, url) = server(ServerOptions::default()).await;
    let (_d, a, _b) = pair_on(&url).await;
    let mut ea = a.events();
    let stranger = Identity::generate().unwrap();
    let mut c = tetherlink_core::signal::connect(&stranger, &url).await.unwrap();
    let (_, hello) = tetherlink_core::peer::Started::new(&stranger, &fp(&a), [7; 16], tetherlink_core::hub::now_ms()).unwrap();
    let to = tetherlink_core::pairing::b64(&fp(&a));
    tetherlink_core::frame::write(&mut c, &json!({"t":"sig.to","to":to,"m":hello})).await.unwrap();
    until(&mut ea, "vcall.unknown").await;
    // Claiming to be someone else is refused by the server itself.
    let mut forged = hello.clone();
    forged["from"] = json!(tetherlink_core::pairing::b64(&[1; 32]));
    tetherlink_core::frame::write(&mut c, &json!({"t":"sig.to","to":to,"m":forged})).await.unwrap();
    let v = tetherlink_core::frame::read(&mut c).await.unwrap();
    assert_eq!(v["t"], "sig.refused");
    // Only call setup goes through.
    tetherlink_core::frame::write(&mut c, &json!({"t":"sig.to","to":to,"m":{"t":"peer.hello","addrs":["192.0.2.1:1"]}})).await.unwrap();
    assert_eq!(tetherlink_core::frame::read(&mut c).await.unwrap()["t"], "sig.refused");
    assert_eq!(srv.rooms(), 1, "the stranger's room");
}

#[tokio::test]
async fn too_many_messages_are_slowed_down_and_big_ones_refused() {
    let (srv, url) = server(ServerOptions { rate: 1.0, burst: 3.0, ..Default::default() }).await;
    let mut c = tetherlink_core::signal::connect(&Identity::generate().unwrap(), &url).await.unwrap();
    for _ in 0..6 {
        tetherlink_core::frame::write(&mut c, &json!({"t":"ping"})).await.unwrap();
    }
    let mut got = vec![];
    for _ in 0..6 { got.push(tetherlink_core::frame::read(&mut c).await.unwrap()["t"].as_str().unwrap().to_string()); }
    assert_eq!(got.iter().filter(|t| *t == "pong").count(), 3, "{got:?}");
    assert_eq!(got.iter().filter(|t| *t == "sig.slow").count(), 3);
    assert_eq!(srv.counters.limited.load(std::sync::atomic::Ordering::Relaxed), 3);
    tokio::time::sleep(Duration::from_millis(1100)).await;
    tetherlink_core::frame::write(&mut c, &json!({"t":"ping","pad":"x".repeat(70 * 1024)})).await.unwrap();
    let r = timeout(Duration::from_secs(3), tetherlink_core::frame::read(&mut c)).await.unwrap();
    assert!(r.is_err(), "a message over 64 KiB closes the connection");
}

#[tokio::test]
async fn the_test_button_says_plainly_what_is_wrong() {
    let me = Identity::generate().unwrap();
    let (_srv, url) = server(ServerOptions::default()).await;
    let closed = SignalUrl { addr: "127.0.0.1:9".into(), fp: url.fp };
    assert!(probe(&me, &closed).await.unwrap_err().to_string().contains("nothing answers at that address"));
    let other = SignalUrl { fp: [9; 32], ..url.clone() };
    assert!(probe(&me, &other).await.unwrap_err().to_string().contains("different certificate"));
    let unknown = SignalUrl { addr: "signal.invalid:47300".into(), fp: url.fp };
    assert!(probe(&me, &unknown).await.unwrap_err().to_string().contains("name was not found"));
}
