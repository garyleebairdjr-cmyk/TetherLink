//! A TURN (and STUN) server for tests on this computer only: webrtc-rs's `turn` crate, listening
//! on this computer's own network address (so the other side's candidates match). Not shipped. Used by scripts/video-loopback.sh --relay and docs/TESTING.md.
//!   cargo run -p tetherlink --example turn-test-server -- [PORT] [USER] [PASSWORD]
use std::{collections::HashMap, net::SocketAddr, sync::Arc};
use turn::{auth::{generate_auth_key, AuthHandler}, relay::relay_static::RelayAddressGeneratorStatic, server::{config::{ConnConfig, ServerConfig}, Server}};

struct Users(HashMap<String, Vec<u8>>);
impl AuthHandler for Users {
    fn auth_handle(&self, user: &str, _realm: &str, _from: SocketAddr) -> Result<Vec<u8>, turn::Error> {
        self.0.get(user).cloned().ok_or(turn::Error::ErrFakeErr)
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let port: u16 = a.first().and_then(|p| p.parse().ok()).unwrap_or(3478);
    let (user, pass) = (a.get(1).cloned().unwrap_or("test".into()), a.get(2).cloned().unwrap_or("CHANGE_ME".into()));
    let realm = "example.test";
    let ip = local_ip();
    let conn = Arc::new(tokio::net::UdpSocket::bind((ip, port)).await.expect("TURN port"));
    println!("turn-test-server listening on {}", conn.local_addr().unwrap());
    let users = Users(HashMap::from([(user.clone(), generate_auth_key(&user, realm, &pass))]));
    let server = Server::new(ServerConfig {
        conn_configs: vec![ConnConfig {
            conn,
            relay_addr_generator: Box::new(RelayAddressGeneratorStatic {
                relay_address: ip,
                address: ip.to_string(),
                net: Arc::new(webrtc_util::vnet::net::Net::new(None)),
            }),
        }],
        realm: realm.into(),
        auth_handler: Arc::new(users),
        channel_bind_timeout: std::time::Duration::from_secs(0),
        alloc_close_notify: None,
    })
    .await
    .expect("TURN server");
    std::future::pending::<()>().await;
    drop(server);
}

/// The address the system would use toward the internet (no packet is sent), else loopback.
fn local_ip() -> std::net::IpAddr {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
    if s.connect("192.0.2.1:9").is_ok() {
        if let Ok(a) = s.local_addr() { return a.ip() }
    }
    "127.0.0.1".parse().unwrap()
}
