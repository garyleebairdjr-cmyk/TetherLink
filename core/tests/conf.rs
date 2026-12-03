//! Group calls between several installs on this machine, over real TCP and TLS: the room, the
//! mesh of legs (members who are not each other's contacts reach each other through the host),
//! guests with invite links and the waiting room, removal, host-only controls, chat. No media here;
//! the media of group calls is tested in the desktop engine and scripts/video-group.sh.
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};
use tetherlink_core::{
    hub::Hub,
    identity::Identity,
    pairing::b64,
    signal::{Server, ServerOptions, SignalUrl},
    vlink::{room_from, Peers},
};
use tokio::{net::TcpListener, sync::broadcast::Receiver, time::timeout};

struct Install {
    _dir: tempfile::TempDir,
    p: Arc<Peers>,
    ev: Receiver<Value>,
}
async fn install(name: &str) -> Install {
    let d = tempfile::tempdir().unwrap();
    let p = Peers::new(Hub::new(d.path(), name).unwrap());
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    *p.addrs.lock().unwrap() = vec![l.local_addr().unwrap().to_string()];
    tokio::spawn(p.clone().run(l));
    let ev = p.events();
    Install { _dir: d, p, ev }
}
fn fp(p: &Peers) -> [u8; 32] {
    p.hub.identity.fingerprint()
}
async fn until(rx: &mut Receiver<Value>, f: impl Fn(&Value) -> bool) -> Value {
    timeout(Duration::from_secs(15), async {
        loop {
            match rx.recv().await {
                Ok(v) if f(&v) => return v,
                Ok(_) => {}
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(e) => panic!("{e}"),
            }
        }
    }).await.expect("timed out waiting for an event")
}
async fn t(rx: &mut Receiver<Value>, ty: &str) -> Value {
    let ty = ty.to_string();
    until(rx, move |v| v["t"] == ty.as_str()).await
}
/// Waits until this install's view of the room satisfies `f`.
async fn room_until(i: &Install, f: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..300 {
        let s = i.p.conf_state();
        if f(&s) { return s }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the room never got there: {}", i.p.conf_state())
}
fn members(s: &Value) -> usize {
    s["members"].as_array().map_or(0, |a| a.len())
}
fn legs(s: &Value) -> usize {
    s["legs"].as_object().map_or(0, |a| a.len())
}
/// `host` pairs with each of `others` (who are not each other's contacts).
async fn pair_all(host: &Install, others: &[&Install]) {
    for o in others {
        let q = host.p.open_pairing();
        o.p.pair_qr(&q).await.unwrap();
    }
}
/// The host invites a contact with one tap; the contact answers.
async fn invite_and_answer(host: &Install, who: &mut Install) {
    host.p.conf_invite(&fp(&who.p)).await.unwrap();
    let ring = t(&mut who.ev, "vcall.incoming").await;
    assert_eq!(ring["conf"]["id"].as_str(), host.p.conf_state()["conf"].as_str(), "the ring says which group call");
    assert!(who.p.accept(&room_from(ring["room"].as_str().unwrap()).unwrap(), false));
}

#[tokio::test]
async fn four_people_in_a_mesh_and_a_fifth_is_refused() {
    let h = install("Host laptop").await;
    let mut a = install("Phone A").await;
    let mut b = install("Laptop B").await;
    let mut c = install("Laptop C").await;
    let d = install("Laptop D").await;
    pair_all(&h, &[&a, &b, &c, &d]).await;
    h.p.conf_start(None).unwrap();
    for x in [&mut a, &mut b, &mut c] {
        invite_and_answer(&h, x).await;
    }
    // Everyone ends up with the same four people and a leg to each of the three others, though
    // A, B and C are not each other's contacts: their legs were set up through the host.
    for x in [&h, &a, &b, &c] {
        let s = room_until(x, |s| members(s) == 4 && legs(s) == 3).await;
        assert_eq!(s["conf"], h.p.conf_state()["conf"]);
        assert_eq!(s["host"].as_str(), Some(b64(&fp(&h.p)).as_str()));
        assert!(s["members"].as_array().unwrap().iter().all(|m| m["guest"] == false));
    }
    assert_eq!(a.p.conf_state()["isHost"], false);
    let e = h.p.conf_invite(&fp(&d.p)).await.unwrap_err().to_string();
    assert!(e.contains("holds 4"), "a fifth is refused in a mesh, in words: {e}");
    // Everyone has the same media key.
    let keys: Vec<_> = [&h, &a, &b, &c].iter().map(|x| x.p.conf_key().unwrap()).collect();
    assert!(keys.windows(2).all(|w| w[0] == w[1]));
    // Chat reaches everyone; a raised hand too.
    a.p.chat("Hello from A").unwrap();
    for x in [&mut b, &mut c] {
        let m = t(&mut x.ev, "vconf.chat").await;
        assert_eq!((m["text"].as_str(), m["name"].as_str()), (Some("Hello from A"), Some("Phone A")));
    }
    b.p.conf_hand(true);
    assert_eq!(t(&mut c.ev, "vconf.hand").await["up"], true);
    // A member leaves: the others keep their legs, the host moves the key on.
    let epoch = h.p.conf_state()["epoch"].as_u64().unwrap();
    c.p.conf_leave();
    for x in [&h, &a, &b] {
        room_until(x, |s| members(s) == 3 && legs(s) == 2 && s["epoch"].as_u64() == Some(epoch + 1)).await;
    }
    assert_eq!(c.p.conf_state(), Value::Null);
    // The host ends it for everyone.
    h.p.conf_end().unwrap();
    for x in [&mut a, &mut b] {
        let e = t(&mut x.ev, "vconf.ended").await;
        assert_eq!(e["reason"], "ended");
        assert!(e["words"].as_str().unwrap().contains("ended the call for everyone"));
        room_until(x, |s| s.is_null()).await;
    }
}

#[tokio::test]
async fn a_guest_waits_until_let_in_and_a_removed_guest_gets_no_new_key() {
    let h = install("Host laptop").await;
    let mut a = install("Laptop A").await;
    let mut g = install("Guest laptop").await;
    pair_all(&h, &[&a]).await;
    h.p.conf_start(None).unwrap();
    invite_and_answer(&h, &mut a).await;
    room_until(&a, |s| members(s) == 2 && legs(s) == 1).await;
    let link = h.p.conf_link(30).unwrap();
    assert!(link.starts_with("tetherlink://join#"));
    // The guest is not anyone's contact. It knocks, and waits.
    g.p.conf_join(&link, "Sam (visiting)").await.unwrap();
    assert_eq!(t(&mut g.ev, "vconf.join").await["state"], "knocking");
    let w = until(&mut g.ev, |v| v["t"] == "vconf.join" && v["state"] != "knocking").await;
    assert_eq!(w["state"], "waiting");
    let hs = room_until(&h, |s| s["waiting"].as_array().is_some_and(|w| w.len() == 1)).await;
    assert_eq!(hs["waiting"][0]["name"], "Sam (visiting)");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(members(&a.p.conf_state()), 2, "nobody sees or hears a guest who is still waiting");
    assert!(g.p.conf_state().is_null());
    // Only the host can let someone in.
    assert!(a.p.conf_admit(&fp(&g.p)).is_err());
    h.p.conf_admit(&fp(&g.p)).unwrap();
    assert_eq!(until(&mut g.ev, |v| v["t"] == "vconf.join" && v["state"] == "admitted").await["state"], "admitted");
    for x in [&h, &a, &g] {
        let s = room_until(x, |s| members(s) == 3 && legs(s) == 2).await;
        let guest = s["members"].as_array().unwrap().iter().find(|m| m["fp"] == b64(&fp(&g.p))).unwrap().clone();
        assert_eq!(guest["guest"], true, "labelled guest for everyone");
    }
    let before = h.p.conf_key().unwrap();
    assert_eq!(g.p.conf_key().unwrap(), before);
    // The host removes the guest: its legs end everywhere, and the key moves on without it.
    h.p.conf_remove(&fp(&g.p)).unwrap();
    let e = t(&mut g.ev, "vconf.ended").await;
    assert_eq!(e["reason"], "removed");
    for x in [&h, &a] {
        room_until(x, |s| members(s) == 2 && legs(s) == 1 && s["epoch"].as_u64() == Some(before.1 as u64 + 1)).await;
    }
    let after = a.p.conf_key().unwrap();
    assert_eq!(after, h.p.conf_key().unwrap());
    assert_ne!(after.2, before.2, "a new key");
    assert!(g.p.conf_key().is_none(), "the removed guest has no key at all now, and never had the new one");
    // The same link does not bring them back.
    g.p.conf_join(&link, "Sam again").await.unwrap();
    let r = until(&mut g.ev, |v| v["t"] == "vconf.join" && (v["state"] == "refused" || v["state"] == "waiting")).await;
    assert_eq!(r["state"], "refused");
    assert!(r["words"].as_str().unwrap().contains("removed"), "{r}");
}

#[tokio::test]
async fn only_the_host_can_change_the_room_and_a_locked_room_refuses_knocks() {
    let h = install("Host laptop").await;
    let mut a = install("Laptop A").await;
    let mut b = install("Laptop B").await;
    let g = install("Guest").await;
    pair_all(&h, &[&a, &b]).await;
    h.p.conf_start(None).unwrap();
    invite_and_answer(&h, &mut a).await;
    invite_and_answer(&h, &mut b).await;
    let s = room_until(&b, |s| members(s) == 3 && legs(s) == 2).await;
    let conf = s["conf"].as_str().unwrap().to_string();
    // A sends B the messages only the host may send, on their own leg: B refuses every one.
    let leg_ab = room_from(s["legs"][b64(&fp(&a.p))].as_str().unwrap()).unwrap();
    let leg_ba = room_from(a.p.conf_state()["legs"][b64(&fp(&b.p))].as_str().unwrap()).unwrap();
    let _ = leg_ab;
    for body in [json!({"t":"conf.end","conf":conf}), json!({"t":"conf.remove","conf":conf,"fp":b64(&fp(&b.p))}),
                 json!({"t":"conf.roster","conf":conf,"host":b64(&fp(&a.p)),"members":[]}), json!({"t":"conf.muteall","conf":conf})] {
        assert!(a.p.send_body_for_tests(&leg_ba, body));
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    let now = b.p.conf_state();
    assert_eq!((members(&now), legs(&now), now["ended"].as_bool()), (3, 2, Some(false)), "B ignored a member pretending to be the host");
    while let Ok(v) = b.ev.try_recv() { assert_ne!(v["t"], "vconf.muteall"); assert_ne!(v["t"], "vconf.ended"); }
    // The host's own mute-all does arrive.
    h.p.conf_mute_all().unwrap();
    t(&mut b.ev, "vconf.muteall").await;
    // Members cannot use the host's commands either.
    assert!(a.p.conf_lock(true).is_err() && a.p.conf_remove(&fp(&b.p)).is_err() && a.p.conf_link(5).is_err() && a.p.conf_end().is_err());
    // Locked: a guest with a valid link is turned away, in words.
    let link = h.p.conf_link(30).unwrap();
    h.p.conf_lock(true).unwrap();
    room_until(&a, |s| s["locked"] == true).await;
    let mut gev = g.p.events();
    g.p.conf_join(&link, "Late").await.unwrap();
    let r = until(&mut gev, |v| v["t"] == "vconf.join" && (v["state"] == "refused" || v["state"] == "waiting")).await;
    assert!(r["words"].as_str().unwrap().contains("locked"), "{r}");
    // A revoked link is refused too.
    h.p.conf_lock(false).unwrap();
    h.p.conf_revoke(None).unwrap();
    g.p.conf_join(&link, "Late").await.unwrap();
    let r = until(&mut gev, |v| v["t"] == "vconf.join" && (v["state"] == "refused" || v["state"] == "waiting")).await;
    assert!(r["words"].as_str().unwrap().contains("withdrawn"), "{r}");
}

#[tokio::test]
async fn links_that_were_changed_or_expired_are_refused_before_anything_is_sent() {
    let h = install("Host laptop").await;
    let g = install("Guest").await;
    h.p.conf_start(None).unwrap();
    let link = h.p.conf_link(30).unwrap();
    let changed = link.replace("&x=", "&x=9");
    let e = g.p.conf_join(&changed, "G").await.unwrap_err().to_string();
    assert!(e.contains("damaged or was changed"), "{e}");
    assert!(g.p.conf_join("tetherlink://join#v=1", "G").await.is_err());
    // The host's own link.
    assert!(h.p.conf_join(&link, "Me").await.unwrap_err().to_string().contains("your own"));
    assert!(h.p.conf_state()["waiting"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn a_guest_on_another_network_joins_through_the_signaling_server() {
    let srv = Server::new(Identity::generate().unwrap(), ServerOptions::default());
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = SignalUrl { addr: l.local_addr().unwrap().to_string(), fp: srv.fingerprint() };
    tokio::spawn(srv.clone().run(l));
    let h = install("Host laptop").await;
    let mut a = install("Laptop A").await;
    let mut g = install("Guest").await;
    pair_all(&h, &[&a]).await;
    let mut hev = h.p.events();
    h.p.set_signal(Some(url.clone()));
    until(&mut hev, |v| v["t"] == "vsignal" && v["state"] == "connected").await;
    h.p.conf_start(None).unwrap();
    invite_and_answer(&h, &mut a).await;
    let link = h.p.conf_link(30).unwrap();
    assert!(link.contains("&s="), "the link names the signaling server");
    // The guest cannot reach the host directly and has no server of its own: the link's is used.
    g.p.signal_only.store(true, std::sync::atomic::Ordering::Relaxed);
    g.p.conf_join(&link, "Remote guest").await.unwrap();
    until(&mut g.ev, |v| v["t"] == "vconf.join" && v["state"] == "waiting").await;
    h.p.conf_admit(&fp(&g.p)).unwrap();
    for x in [&h, &a, &g] {
        room_until(x, |s| members(s) == 3 && legs(s) == 2).await;
    }
    assert!(srv.counters.relayed.load(std::sync::atomic::Ordering::Relaxed) > 0);
    // Leaving puts the guest's own (empty) server setting back.
    g.p.conf_leave();
    for _ in 0..100 {
        if g.p.signal_state()["state"] == "off" { break }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(g.p.signal_state()["state"], "off");
    let _ = &mut g.ev;
}

#[tokio::test]
async fn a_one_to_one_call_becomes_a_group_call() {
    let h = install("Host laptop").await;
    let mut a = install("Laptop A").await;
    let mut b = install("Laptop B").await;
    pair_all(&h, &[&a, &b]).await;
    let room = h.p.call(&fp(&a.p), "video").await.unwrap();
    let ring = t(&mut a.ev, "vcall.incoming").await;
    assert!(ring["conf"].is_null());
    let r = room_from(&room).unwrap();
    assert!(a.p.accept(&r, false));
    tokio::time::sleep(Duration::from_millis(200)).await;
    h.p.conf_start(Some(&r)).unwrap();
    room_until(&a, |s| members(s) == 2 && legs(s) == 1).await;
    invite_and_answer(&h, &mut b).await;
    for x in [&h, &a, &b] {
        room_until(x, |s| members(s) == 3 && legs(s) == 2).await;
    }
    let _ = &mut a.ev;
}
