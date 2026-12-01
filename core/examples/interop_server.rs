//! Test helper for the Kotlin interop test: a real desktop core on a loopback port.
//! Commands on stdin: pair | yes | no | send <mode> <text> | page | part | unpair | dump | quit
use std::io::{BufRead, Write};
use serde_json::json;
use tetherlink_core::hub::{now_ms, Hub};

fn say(s: String) {
    println!("{s}");
    std::io::stdout().flush().unwrap();
}

#[tokio::main]
async fn main() {
    let dir = std::env::args().nth(1).expect("data directory");
    let h = Hub::new(dir.as_ref(), "Interop").unwrap();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    say(format!("PORT {}", l.local_addr().unwrap().port()));
    let mut ev = h.events();
    tokio::spawn(async move { while let Ok(e) = ev.recv().await { say(format!("EVENT {e}")) } });
    let h2 = h.clone();
    tokio::spawn(async move {
        while let Ok((s, _)) = l.accept().await {
            let h = h2.clone();
            tokio::spawn(async move { if let Err(e) = h.serve(s, "lan").await { say(format!("END {e}")) } });
        }
    });
    tokio::task::spawn_blocking(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            let mut w = line.splitn(3, ' ');
            match w.next().unwrap_or("") {
                "pair" => say(format!("QR {}", h.open_pairing(&["127.0.0.1:1".into()]))),
                "yes" => h.answer_code(true),
                "no" => h.answer_code(false),
                "send" => { let m = w.next().unwrap().to_string(); h.send_text(1, &["+15550100".into()], w.next().unwrap(), &m).unwrap(); }
                "page" => { h.request(json!({"t":"thread.get","thread":1,"before":now_ms(),"limit":50})); }
                "call" => { let a = w.next().unwrap(); h.request(json!({"t":"call.action","action":a})); }
                "addrs" => { h.request(json!({"t":"addrs","addrs":[w.next().unwrap()]})); }
                "btpair" => { h.request(json!({"t":"bt.pair","addr":w.next().unwrap()})); }
                "raw" => { let r = format!("{} {}", w.next().unwrap(), w.next().unwrap_or("")); h.request(serde_json::from_str(r.trim()).unwrap()); }
                "calls" => { h.request(json!({"t":"calls.get","contacts":true})); }
                "dial" => { let c = w.next().unwrap().to_string(); h.request(json!({"t":"call.dial","cid":c,"number":w.next().unwrap()})); }
                "part" => { h.request(json!({"t":"part.get","part":7})); }
                "dump" => { let m = serde_json::to_string(&h.store().messages(1, 99).unwrap()).unwrap(); say(format!("DUMP {m}")) }
                "unpair" => { h.request(json!({"t":"unpair"})); }
                _ => std::process::exit(0),
            }
        }
        std::process::exit(0);
    }).await.unwrap();
}
