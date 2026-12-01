//! Development helper: a pretend phone with made-up messages.
//! fake_phone <dir> pair <qr text>      pairs and remembers its key in <dir>
//! fake_phone <dir> run <port> <qr text or fp>   connects and serves sample data
use serde_json::{json, Value};
use tetherlink_core::{frame, hub::now_ms, identity::Identity, pairing::*, tls};
use tokio::net::TcpStream;
use tokio_rustls::{client::TlsStream, TlsConnector};

async fn connect(id: &Identity, port: u16, fp: [u8; 32]) -> TlsStream<TcpStream> {
    let s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    TlsConnector::from(tls::client_config(id, Some(fp)).unwrap()).connect("x".try_into().unwrap(), s).await.unwrap()
}
fn field(q: &str, k: &str) -> [u8; 32] {
    unb64_32(q.split(&format!("{k}=")).nth(1).unwrap().split('&').next().unwrap()).unwrap()
}
fn msg(id: i64, thread: i64, ago: i64, out: bool, sender: &str, body: &str) -> Value {
    json!({"kind":"mms","id":id,"thread":thread,"date":now_ms()-ago*1000,"out":out,"sender":sender,"body":body,"rcs":true,"read":false,"parts":[]})
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let id = Identity::load_or_create(a[1].as_ref()).unwrap();
    let (port, q) = (a[3].parse().unwrap(), &a[4]);
    let fp = field(q, "fp");
    let mut c = connect(&id, port, fp).await;
    if a[2] == "pair" {
        let p = phone_proof(&field(q, "s"), &fp, &id.fingerprint());
        frame::write(&mut c, &json!({"t":"pair.qr","name":"Sample phone","proof":b64(&p)})).await.unwrap();
        println!("{}", frame::read(&mut c).await.unwrap());
        return;
    }
    frame::write(&mut c, &json!({"t":"hello","v":1,"name":"Sample phone"})).await.unwrap();
    let (mut r, mut w) = tokio::io::split(c);
    let th = |id: i64, t: &str, g: bool, u: i64, sms: bool| json!({"id":id,"title":t,"addresses":if sms {vec!["+15550100"]} else {vec![]},"group":g,"snippet":"","date":now_ms()-id*1000,"unread":u,"sms":sms});
    frame::write(&mut w, &json!({"t":"sync.threads","threads":[th(1,"Family",true,2,false),th(2,"Sample Contact",false,0,true)]})).await.unwrap();
    frame::write(&mut w, &json!({"t":"routes","threads":[{"thread":1,"live":true}]})).await.unwrap();
    frame::write(&mut w, &json!({"t":"notif.posted","key":"k","app":"WhatsApp","title":"Sample","text":"Made-up notification","time":now_ms(),"reply":true,"thread":null})).await.unwrap();
    while let Ok(m) = frame::read(&mut r).await {
        println!("{m}");
        match m["t"].as_str().unwrap() {
            "sync.pull" => frame::write(&mut w, &json!({"t":"sync.batch","messages":[
                msg(1,1,300,false,"Ana","Dinner at 6? Menu: https://example.com/menu."),
                msg(2,1,200,true,"","I'll be there <b>not bold</b>"),
                msg(3,1,60,false,"Luis","Me too 👋"), msg(4,2,90,false,"Sample Contact","Hi")],
                "sms":0,"mms":4,"epoch":"x","reset":m["epoch"]!="x","more":false})).await.unwrap(),
            "thread.get" => frame::write(&mut w, &json!({"t":"thread.page","thread":m["thread"],"before":0,"messages":[],"end":true})).await.unwrap(),
            "send" => frame::write(&mut w, &json!({"t":"send.result","cid":m["cid"],"state":"failed","error":"made-up failure"})).await.unwrap(),
            "ping" => frame::write(&mut w, &json!({"t":"call","state":"ringing","number":"+15550100","name":"Sample Contact"})).await.unwrap(),
            _ => {}
        }
    }
}
