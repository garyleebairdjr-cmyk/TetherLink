//! THROWAWAY spike: does str0m (pure Rust WebRTC, rust-crypto backend) interoperate with libwebrtc?
//! Serves interop.html on 127.0.0.1, answers the browser's offer, and echoes every audio and video
//! frame back. Run by interop.mjs with Playwright's Chromium and its fake (synthetic) camera.
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{TcpListener, UdpSocket};
use std::time::{Duration, Instant};
use str0m::change::SdpOffer;
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, IceConnectionState, Input, Output, Rtc};

fn main() {
    str0m::crypto::from_feature_flags().install_process_default();
    let http = TcpListener::bind("127.0.0.1:0").unwrap();
    println!("URL http://{}/", http.local_addr().unwrap());
    for s in http.incoming() {
        let mut s = s.unwrap();
        let mut r = BufReader::new(s.try_clone().unwrap());
        let mut line = String::new();
        r.read_line(&mut line).unwrap();
        let mut len = 0;
        loop {
            let mut h = String::new();
            r.read_line(&mut h).unwrap();
            if h.trim().is_empty() {
                break;
            }
            if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                len = v.trim().parse().unwrap();
            }
        }
        if line.starts_with("GET") {
            let b = include_str!("../interop.html");
            write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{b}", b.len()).unwrap();
            continue;
        }
        let mut body = vec![0; len];
        r.read_exact(&mut body).unwrap();
        let offer: SdpOffer = serde_json::from_slice(&body).unwrap();
        let mut rtc = Rtc::new(Instant::now());
        let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        rtc.add_local_candidate(Candidate::host(sock.local_addr().unwrap(), "udp").unwrap()).unwrap();
        let t0 = Instant::now();
        let answer = rtc.sdp_api().accept_offer(offer).unwrap();
        let sdp = answer.to_sdp_string();
        println!("ANSWER_FINGERPRINT {}", sdp.lines().find(|l| l.starts_with("a=fingerprint")).unwrap_or(""));
        let b = serde_json::to_vec(&answer).unwrap();
        write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n", b.len()).unwrap();
        s.write_all(&b).unwrap();
        drop(s);
        run(rtc, sock, t0);
        return;
    }
}

fn run(mut rtc: Rtc, sock: UdpSocket, t0: Instant) {
    let (mut vf, mut af, mut keys, mut bytes) = (0u32, 0u32, 0u32, 0usize);
    let mut buf = vec![0; 2000];
    let end = Instant::now() + Duration::from_secs(15);
    while Instant::now() < end {
        let timeout = match rtc.poll_output().unwrap() {
            Output::Timeout(t) => t,
            Output::Transmit(t) => {
                sock.send_to(&t.contents, t.destination).unwrap();
                continue;
            }
            Output::Event(e) => {
                match e {
                    Event::IceConnectionStateChange(s) => {
                        println!("ICE {s:?} at {} ms", t0.elapsed().as_millis());
                        if s == IceConnectionState::Disconnected {
                            break;
                        }
                    }
                    Event::Connected => println!("DTLS_CONNECTED at {} ms", t0.elapsed().as_millis()),
                    Event::MediaAdded(m) => println!("MEDIA_ADDED {:?} {:?} {:?}", m.mid, m.kind, m.direction),
                    Event::MediaData(d) => {
                        let video = d.params.spec().codec.is_video();
                        if video {
                            vf += 1;
                            if d.is_keyframe() {
                                keys += 1;
                            }
                            if vf == 1 {
                                println!("FIRST_VIDEO_FRAME at {} ms codec {:?}", t0.elapsed().as_millis(), d.params.spec().codec);
                            }
                        } else {
                            af += 1;
                        }
                        bytes += d.data.len();
                        if let Some(w) = rtc.writer(d.mid) {
                            if let Some(pt) = w.match_params(d.params) {
                                let _ = w.write(pt, d.network_time, d.time, d.data);
                            }
                        }
                    }
                    Event::KeyframeRequest(k) => {
                        // The browser asks the echo for a keyframe: pass it on to the browser's sender.
                        if let Some(mut w) = rtc.writer(k.mid) {
                            let _ = w.request_keyframe(k.rid, k.kind);
                        }
                    }
                    _ => {}
                }
                continue;
            }
        };
        let wait = timeout.saturating_duration_since(Instant::now());
        if wait.is_zero() {
            rtc.handle_input(Input::Timeout(Instant::now())).unwrap();
            continue;
        }
        sock.set_read_timeout(Some(wait.min(Duration::from_millis(50)))).unwrap();
        buf.resize(2000, 0);
        let input = match sock.recv_from(&mut buf) {
            Ok((n, source)) => {
                buf.truncate(n);
                Input::Receive(
                    Instant::now(),
                    Receive {
                        proto: Protocol::Udp,
                        source,
                        destination: sock.local_addr().unwrap(),
                        contents: buf.as_slice().try_into().unwrap(),
                    },
                )
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => Input::Timeout(Instant::now()),
            Err(e) => panic!("{e}"),
        };
        rtc.handle_input(input).unwrap();
    }
    println!("RESULT video_frames={vf} keyframes={keys} audio_frames={af} bytes={bytes}");
}
