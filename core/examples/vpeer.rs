//! Test helper for the Kotlin video-call interop test: a real core::vlink on a loopback port.
//! Prints PORT, FP, then EVENT lines. Commands on stdin, one per line:
//! link | yes | no | pairlink <text> | paircode <addr> | call <fp> <kind> | accept <room> | hangup <room> | sdp <room> <base64 sdp> |
//! share <room> <state> | contacts | signal <HOST:PORT/FP> | signalonly | quit
//! Group calls: confstart | confinvite <fp> | conflink <minutes> | confjoin <link> | confadmit <fp> | confremove <fp> | confend |
//! confkey | confstate | chat <text> | rawbody <room> <json>
use base64::{engine::general_purpose::STANDARD, Engine};
use std::io::{BufRead, Write};
use tetherlink_core::{hub::Hub, pairing::{b64, unb64_32}, vlink::{room_from, Peers}};

fn say(s: String) {
    println!("{s}");
    std::io::stdout().flush().unwrap();
}

#[tokio::main]
async fn main() {
    let dir = std::env::args().nth(1).expect("data directory");
    let p = Peers::new(Hub::new(dir.as_ref(), "Desktop test").unwrap());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    *p.addrs.lock().unwrap() = vec![addr.clone()];
    say(format!("PORT {}", l.local_addr().unwrap().port()));
    say(format!("FP {}", b64(&p.hub.identity.fingerprint())));
    tokio::spawn(p.clone().run(l));
    let mut ev = p.events();
    tokio::spawn(async move { while let Ok(e) = ev.recv().await { say(format!("EVENT {e}")) } });
    let rt = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            let w: Vec<&str> = line.splitn(3, ' ').collect();
            let arg = |i: usize| w.get(i).copied().unwrap_or("").to_string();
            let p = p.clone();
            match w[0] {
                "link" => say(format!("LINK {}", p.open_pairing())),
                "yes" => p.answer_code(true),
                "no" => p.answer_code(false),
                "pairlink" => { let t = arg(1); rt.spawn(async move { say(match p.pair_qr(&t).await { Ok(n) => format!("PAIRED {n}"), Err(e) => format!("ERR {e}") }) }); }
                "paircode" => { let a = arg(1); rt.spawn(async move { say(match p.pair_code_with(&a).await { Ok(n) => format!("PAIRED {n}"), Err(e) => format!("ERR {e}") }) }); }
                "call" => {
                    let (fp, kind) = (unb64_32(&arg(1)).unwrap(), arg(2));
                    rt.spawn(async move { say(match p.call(&fp, &kind).await { Ok(r) => format!("ROOM {r}"), Err(e) => format!("ERR {e}") }) });
                }
                "accept" => say(format!("ACCEPTED {}", p.accept(&room_from(&arg(1)).unwrap(), false))),
                "hangup" => p.hangup(&room_from(&arg(1)).unwrap()),
                "sdp" => {
                    let sdp = String::from_utf8(STANDARD.decode(arg(2)).unwrap()).unwrap();
                    say(match p.send_sdp(&room_from(&arg(1)).unwrap(), &sdp) { Ok(()) => "SDP sent".into(), Err(e) => format!("ERR {e}") });
                }
                "share" => say(format!("SHARE {}", p.send_extra(&room_from(&arg(1)).unwrap(), serde_json::json!({"t":"video.share","state":arg(2)})))),
                "contacts" => say(format!("CONTACTS {}", p.contacts())),
                // Group calls
                "confstart" => say(match p.conf_start(None) { Ok(id) => format!("CONF {id}"), Err(e) => format!("ERR {e}") }),
                "confinvite" => { let fp = unb64_32(&arg(1)).unwrap(); rt.spawn(async move { say(match p.conf_invite(&fp).await { Ok(()) => "INVITED".into(), Err(e) => format!("ERR {e}") }) }); }
                "conflink" => say(match p.conf_link(arg(1).parse().unwrap_or(60)) { Ok(l) => format!("CLINK {l}"), Err(e) => format!("ERR {e}") }),
                "confjoin" => { let l = arg(1); rt.spawn(async move { say(match p.conf_join(&l, "Desktop guest").await { Ok(()) => "KNOCKED".into(), Err(e) => format!("ERR {e}") }) }); }
                "confadmit" => say(match p.conf_admit(&unb64_32(&arg(1)).unwrap()) { Ok(()) => "ADMITTED".into(), Err(e) => format!("ERR {e}") }),
                "confremove" => say(match p.conf_remove(&unb64_32(&arg(1)).unwrap()) { Ok(()) => "REMOVED".into(), Err(e) => format!("ERR {e}") }),
                "confend" => say(match p.conf_end() { Ok(()) => "ENDED".into(), Err(e) => format!("ERR {e}") }),
                // A group-call server's address and a test secret (nothing listens there; the
                // switch only tells everyone in the call).
                "confsfu" => {
                    // confsfu URL [SECRET]: a test run passes the throwaway secret it started the server with.
                    let secret = if arg(2).is_empty() { "CHANGE_ME-test-secret-not-real".to_string() } else { arg(2) };
                    p.set_sfu(Some((arg(1), secret.into_bytes())));
                    say(match p.conf_use_sfu() { Ok(()) => "SFU".into(), Err(e) => format!("ERR {e}") })
                }
                "confkey" => say(format!("KEY {}", p.conf_key().map(|k| k.1 as i64).unwrap_or(-1))),
                "confstate" => say(format!("STATE {}", p.conf_state())),
                "chat" => say(match p.chat(format!("{} {}", arg(1), arg(2)).trim()) { Ok(()) => "CHATTED".into(), Err(e) => format!("ERR {e}") }),
                // A message on a leg as a misbehaving install would send it.
                "rawbody" => say(format!("RAW {}", p.send_body_for_tests(&room_from(&arg(1)).unwrap(), serde_json::from_str(&arg(2)).unwrap()))),
                "signal" => { let u = tetherlink_core::signal::SignalUrl::parse(&arg(1)).ok(); let _g = rt.enter(); p.set_signal(u); }
                "signalonly" => p.signal_only.store(true, std::sync::atomic::Ordering::SeqCst),
                _ => std::process::exit(0),
            }
        }
        std::process::exit(0);
    }).await.unwrap();
}
