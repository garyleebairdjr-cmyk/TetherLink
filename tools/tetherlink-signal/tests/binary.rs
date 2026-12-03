//! The built `tetherlink-signal --sfu` binary: it starts, refuses a placeholder secret, and
//! answers the Settings test (accepts a token made with its secret, refuses any other).
use std::{io::{BufRead, BufReader}, process::{Command, Stdio}, time::Duration};
use tetherlink_core::{identity::Identity, signal::{probe_sfu, SignalUrl}};

fn temp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("tl-sfu-bin-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn a_placeholder_secret_is_refused() {
    let d = temp("placeholder");
    let f = d.join("secret");
    std::fs::write(&f, "CHANGE_ME-put-a-real-secret-here").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_tetherlink-signal"))
        .args(["--listen", "127.0.0.1:0", "--sfu", "--sfu-udp", "127.0.0.1:0", "--sfu-secret-file"]).arg(&f)
        .output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("placeholder"));
}

#[tokio::test]
async fn the_server_answers_the_settings_test() {
    let d = temp("run");
    let f = d.join("secret");
    // A throwaway secret made for this test run only.
    let secret = format!("test-{}", tetherlink_core::pairing::b64(&tetherlink_core::pairing::random32()));
    std::fs::write(&f, &secret).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_tetherlink-signal"))
        .args(["--listen", "127.0.0.1:0", "--name", "127.0.0.1", "--sfu", "--sfu-udp", "127.0.0.1:0", "--sfu-secret-file"]).arg(&f)
        .stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut addr = None;
    let mut sfu_line = false;
    for _ in 0..6 {
        let Some(Ok(l)) = lines.next() else { break };
        if let Some(a) = l.strip_prefix("Address for clients: ") { addr = Some(a.to_string()); }
        if l.starts_with("Group-call server: media on UDP port") && l.contains("at most 8 people") { sfu_line = true; }
        if addr.is_some() && sfu_line { break }
    }
    let url = SignalUrl::parse(&addr.expect("the address line")).unwrap();
    assert!(sfu_line, "says it is a group-call server");
    let me = Identity::generate().unwrap();
    let ok = tokio::time::timeout(Duration::from_secs(10), probe_sfu(&me, &url, secret.as_bytes())).await.unwrap().unwrap();
    assert!(ok.contains("accepts this secret") && ok.contains("8 people"), "{ok}");
    let bad = probe_sfu(&me, &url, b"some-other-secret-0123456789").await.unwrap_err().to_string();
    assert!(bad.contains("secret"), "{bad}");
    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&d);
}
