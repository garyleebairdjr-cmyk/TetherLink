//! One video call's network side on Linux: str0m (ICE, DTLS-SRTP, RTP, NACK, bandwidth estimate)
//! on its own thread with its own UDP socket. Encoded frames go in and come out through channels;
//! nothing here encodes, decodes, plays or stores media.
//!
//! Every call has three media lines from the start, in this order: sound, camera, shared screen.
//! The screen line sends nothing until someone shares, so starting and stopping a share needs no
//! new offer. Android's libwebrtc uses the same order.
use serde_json::{json, Value};
use std::{
    net::{IpAddr, SocketAddr, UdpSocket},
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
    time::{Duration, Instant},
};
use str0m::{
    bwe::{Bitrate, BweKind},
    change::{SdpAnswer, SdpOffer, SdpPendingOffer},
    format::Codec,
    media::{Direction, Frequency, KeyframeRequestKind, MediaKind, MediaTime, Mid},
    net::{Protocol, Receive},
    rtp::Extension,
    Candidate, Event, IceConnectionState, Input, Output, Rtc, RtcConfig,
};

pub enum Cmd {
    /// Caller: make the offer.
    Offer(Sender<Result<String, String>>),
    /// Callee: take the offer, make the answer.
    Answer(String, Sender<Result<String, String>>),
    /// Caller: take the answer.
    Remote(String, Sender<Result<(), String>>),
    /// One encoded VP8 frame of the camera, or of the shared screen; `ts_us` is its capture time in
    /// microseconds.
    Video { data: Vec<u8>, ts_us: u64, screen: bool },
    /// One Opus packet; `samples` counts 48 kHz samples since the call began (RTP clock).
    Audio { data: Vec<u8>, samples: u64 },
    /// Ask the other side for a keyframe of the camera or the screen (our decoder lost one).
    WantKeyframe(bool),
    Stop,
}
pub enum Ev {
    /// ICE and DTLS are up; the words say over what ("Wi-Fi" or "internet").
    Connected(String),
    Video { data: Vec<u8>, key: bool, ts90: u64, screen: bool },
    Audio { data: Vec<u8>, ts48: u64 },
    /// The other side lost a frame of the camera (false) or the screen (true): send a keyframe.
    KeyframeWanted(bool),
    /// How fast we may send, bits per second.
    Bitrate(u64),
    Stats(Value),
    State(String),
    Closed(String),
}

pub struct Session {
    pub tx: Sender<Cmd>,
    /// The UDP port this call uses (for tests and the log).
    #[cfg_attr(not(test), allow(dead_code))]
    pub port: u16,
}
impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Stop);
    }
}

/// Binds a UDP port in `range` (inclusive) and starts the call's network thread.
pub fn start(range: (u16, u16), events: Sender<Ev>) -> Result<Session, String> {
    let sock = (range.0..=range.1.max(range.0))
        .find_map(|p| UdpSocket::bind(("0.0.0.0", p)).ok())
        .or_else(|| UdpSocket::bind(("0.0.0.0", 0)).ok())
        .ok_or("no UDP port is free for the call")?;
    let port = sock.local_addr().map_err(|e| e.to_string())?.port();
    let mut rtc = RtcConfig::new()
        .clear_codecs()
        .enable_opus(true, false)
        .enable_vp8(true)
        .enable_bwe(Some(Bitrate::kbps(1500)))
        // Without the orientation extension, a phone turns its own pictures upright before sending.
        .clear_extension_map()
        .set_extension(1, Extension::AudioLevel)
        .set_extension(2, Extension::AbsoluteSendTime)
        .set_extension(3, Extension::TransportSequenceNumber)
        .set_extension(4, Extension::RtpMid)
        .set_stats_interval(Some(Duration::from_secs(1)))
        .build(Instant::now());
    let mut n = 0;
    for ip in local_ips() {
        if let Ok(c) = Candidate::host(SocketAddr::new(ip, port), "udp") {
            if rtc.add_local_candidate(c).is_some() {
                n += 1;
            }
        }
    }
    if n == 0 {
        return Err("this computer has no network address".into());
    }
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new().name("tl-video-net".into()).spawn(move || run(rtc, sock, rx, events)).map_err(|e| e.to_string())?;
    Ok(Session { tx, port })
}

/// Addresses to offer: every IPv4 and IPv6 address of an interface that is up, except loopback and
/// IPv6 link-local. Loopback only when there is nothing else (two copies on one computer, offline).
fn local_ips() -> Vec<IpAddr> {
    let mut v: Vec<IpAddr> = if_addrs::get_if_addrs().unwrap_or_default().into_iter()
        // Container and VM bridges lead nowhere the other side can reach.
        .filter(|i| !["docker", "br-", "veth", "virbr", "vmnet", "lxc"].iter().any(|p| i.name.starts_with(p)))
        .map(|i| i.ip())
        .filter(|ip| !ip.is_loopback() && !matches!(ip, IpAddr::V6(a) if (a.segments()[0] & 0xffc0) == 0xfe80))
        .collect();
    if v.is_empty() {
        v.push(IpAddr::from([127, 0, 0, 1]));
    }
    v.truncate(6);
    v
}
/// "Wi-Fi" when the other side's address is private, else "internet".
pub fn path_words(remote: IpAddr) -> &'static str {
    let private = match remote {
        IpAddr::V4(a) => a.is_private() || a.is_loopback() || a.is_link_local() || (a.octets()[0] == 100 && (a.octets()[1] & 0xc0) == 64),
        IpAddr::V6(a) => a.is_loopback() || (a.segments()[0] & 0xfe00) == 0xfc00 || (a.segments()[0] & 0xffc0) == 0xfe80,
    };
    if private { "your Wi-Fi" } else { "the internet" }
}

#[derive(Default)]
struct Mids {
    audio: Option<Mid>,
    video: Option<Mid>,
    screen: Option<Mid>,
}
impl Mids {
    /// The answerer learns which line is which from the offer: the first audio line, the first
    /// video line (camera) and the second video line (screen).
    fn from_offer(sdp: &str) -> Self {
        let mut m = Mids::default();
        let mut kind = "";
        for line in sdp.lines() {
            if let Some(rest) = line.strip_prefix("m=") {
                kind = if rest.starts_with("audio") { "audio" } else if rest.starts_with("video") { "video" } else { "" };
            } else if let Some(mid) = line.strip_prefix("a=mid:") {
                let mid = Mid::from(mid.trim());
                match kind {
                    "audio" if m.audio.is_none() => m.audio = Some(mid),
                    "video" if m.video.is_none() => m.video = Some(mid),
                    "video" if m.screen.is_none() => m.screen = Some(mid),
                    _ => {}
                }
                kind = "";
            }
        }
        m
    }
    fn video_for(&self, screen: bool) -> Option<Mid> {
        if screen { self.screen } else { self.video }
    }
}

fn run(mut rtc: Rtc, sock: UdpSocket, rx: Receiver<Cmd>, ev: Sender<Ev>) {
    let local = sock.local_addr().ok();
    let mut buf = vec![0u8; 2000];
    let mut mids = Mids::default();
    let mut pending: Option<SdpPendingOffer> = None;
    let mut connected = false;
    let start = Instant::now();
    let reason;
    'outer: loop {
        // Commands first, so frames go out as soon as they are encoded.
        loop {
            match rx.try_recv() {
                Ok(Cmd::Stop) | Err(TryRecvError::Disconnected) => { reason = "stopped".to_string(); break 'outer; }
                Err(TryRecvError::Empty) => break,
                Ok(Cmd::Offer(reply)) => {
                    let mut api = rtc.sdp_api();
                    mids.audio = Some(api.add_media(MediaKind::Audio, Direction::SendRecv, Some("tl".into()), Some("tl-a".into()), None));
                    mids.video = Some(api.add_media(MediaKind::Video, Direction::SendRecv, Some("tl".into()), Some("tl-v".into()), None));
                    mids.screen = Some(api.add_media(MediaKind::Video, Direction::SendRecv, Some("tl-screen".into()), Some("tl-s".into()), None));
                    match api.apply() {
                        Some((offer, p)) => { pending = Some(p); let _ = reply.send(Ok(offer.to_sdp_string())); }
                        None => { let _ = reply.send(Err("could not make an offer".into())); }
                    }
                }
                Ok(Cmd::Answer(sdp, reply)) => {
                    mids = Mids::from_offer(&sdp);
                    let r = SdpOffer::from_sdp_string(&sdp).map_err(|e| format!("the other side's offer is not valid: {e}"))
                        .and_then(|o| rtc.sdp_api().accept_offer(o).map_err(|e| e.to_string()))
                        .map(|a| a.to_sdp_string());
                    let _ = reply.send(r);
                }
                Ok(Cmd::Remote(sdp, reply)) => {
                    let r = match (pending.take(), SdpAnswer::from_sdp_string(&sdp)) {
                        (Some(p), Ok(a)) => rtc.sdp_api().accept_answer(p, a).map_err(|e| e.to_string()),
                        (None, _) => Err("no offer is waiting for an answer".into()),
                        (_, Err(e)) => Err(format!("the other side's answer is not valid: {e}")),
                    };
                    let _ = reply.send(r);
                }
                Ok(Cmd::Video { data, ts_us, screen }) => {
                    if let Some(w) = mids.video_for(screen).and_then(|m| rtc.writer(m)) {
                        let pt = w.payload_params().find(|p| p.spec().codec == Codec::Vp8).map(|p| p.pt());
                        if let Some(pt) = pt {
                            let _ = w.write(pt, Instant::now(), MediaTime::new(ts_us * 9 / 100, Frequency::NINETY_KHZ), data);
                        }
                    }
                }
                Ok(Cmd::Audio { data, samples }) => {
                    if let Some(w) = mids.audio.and_then(|m| rtc.writer(m)) {
                        let pt = w.payload_params().find(|p| p.spec().codec == Codec::Opus).map(|p| p.pt());
                        if let Some(pt) = pt {
                            let _ = w.write(pt, Instant::now(), MediaTime::new(samples, Frequency::FORTY_EIGHT_KHZ), data);
                        }
                    }
                }
                Ok(Cmd::WantKeyframe(screen)) => {
                    if let Some(mut w) = mids.video_for(screen).and_then(|m| rtc.writer(m)) {
                        let _ = w.request_keyframe(None, KeyframeRequestKind::Pli);
                    }
                }
            }
        }
        let timeout = match rtc.poll_output() {
            Ok(Output::Timeout(t)) => t,
            Ok(Output::Transmit(t)) => { let _ = sock.send_to(&t.contents, t.destination); continue; }
            Ok(Output::Event(e)) => {
                match e {
                    Event::IceConnectionStateChange(s) => {
                        let _ = ev.send(Ev::State(format!("{s:?}").to_lowercase()));
                        if s == IceConnectionState::Disconnected && connected {
                            let _ = ev.send(Ev::State("reconnecting".into()));
                        }
                    }
                    Event::Connected => {
                        connected = true;
                        let _ = ev.send(Ev::Connected("".into()));
                    }
                    Event::MediaAdded(m) => match m.kind {
                        MediaKind::Audio => { mids.audio.get_or_insert(m.mid); }
                        MediaKind::Video => {
                            if mids.video.is_none() { mids.video = Some(m.mid) }
                            else if mids.screen.is_none() && mids.video != Some(m.mid) { mids.screen = Some(m.mid) }
                        }
                    },
                    Event::MediaData(d) => {
                        if Some(d.mid) == mids.video || Some(d.mid) == mids.screen {
                            let key = d.is_keyframe();
                            let screen = Some(d.mid) == mids.screen;
                            let _ = ev.send(Ev::Video { data: d.data.to_vec(), key, ts90: d.time.rebase(Frequency::NINETY_KHZ).numer(), screen });
                        } else if Some(d.mid) == mids.audio {
                            let _ = ev.send(Ev::Audio { data: d.data.to_vec(), ts48: d.time.rebase(Frequency::FORTY_EIGHT_KHZ).numer() });
                        }
                    }
                    Event::KeyframeRequest(k) => { let _ = ev.send(Ev::KeyframeWanted(Some(k.mid) == mids.screen)); }
                    Event::EgressBitrateEstimate(BweKind::Twcc { estimate, .. }) | Event::EgressBitrateEstimate(BweKind::Remb { estimate, .. }) => {
                        let _ = ev.send(Ev::Bitrate(estimate.as_u64()));
                    }
                    Event::PeerStats(s) => {
                        let path = s.selected_candidate_pair.as_ref().map(|p| path_words(p.remote.addr.ip()));
                        if let Some(p) = path { let _ = ev.send(Ev::Connected(p.into())); }
                        let _ = ev.send(Ev::Stats(json!({
                            "rttMs": s.rtt.map(|d| d.as_millis() as u64), "lossIn": s.ingress_loss_fraction, "lossOut": s.egress_loss_fraction,
                            "bytesIn": s.peer_bytes_rx, "bytesOut": s.peer_bytes_tx, "bweKbps": s.bwe_tx.map(|b| b.as_u64() / 1000),
                            "secs": start.elapsed().as_secs(),
                        })));
                    }
                    _ => {}
                }
                continue;
            }
            Err(e) => { reason = format!("network error: {e}"); break; }
        };
        let wait = timeout.saturating_duration_since(Instant::now());
        if wait.is_zero() {
            if rtc.handle_input(Input::Timeout(Instant::now())).is_err() { reason = "network error".into(); break; }
            continue;
        }
        // Short reads, so encoded frames waiting in the channel go out within 2 ms.
        let _ = sock.set_read_timeout(Some(wait.clamp(Duration::from_micros(500), Duration::from_millis(2))));
        buf.resize(2000, 0);
        let input = match sock.recv_from(&mut buf) {
            Ok((n, source)) => {
                buf.truncate(n);
                let Some(dest) = local else { continue };
                match buf.as_slice().try_into() {
                    Ok(contents) => Input::Receive(Instant::now(), Receive { proto: Protocol::Udp, source, destination: SocketAddr::new(dest_ip(&rtc_hint(&source), dest), dest.port()), contents }),
                    Err(_) => continue,
                }
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => Input::Timeout(Instant::now()),
            Err(e) => { reason = format!("network error: {e}"); break; }
        };
        if rtc.handle_input(input).is_err() {
            // A bad packet from someone else is not a reason to drop the call.
            continue;
        }
    }
    let _ = ev.send(Ev::Closed(reason));
}

/// The socket is bound to 0.0.0.0, but str0m matches packets to a local candidate by destination.
/// The destination is the local address on the route to the sender, which the OS picks; asking
/// it once per sender with a connected throwaway socket gives the same answer.
fn rtc_hint(source: &SocketAddr) -> Option<IpAddr> {
    thread_local!(static CACHE: std::cell::RefCell<std::collections::HashMap<SocketAddr, Option<IpAddr>>> = Default::default());
    CACHE.with(|c| {
        *c.borrow_mut().entry(*source).or_insert_with(|| {
            let any: SocketAddr = if source.is_ipv4() { "0.0.0.0:0".parse().unwrap() } else { "[::]:0".parse().unwrap() };
            let s = UdpSocket::bind(any).ok()?;
            s.connect(source).ok()?;
            s.local_addr().ok().map(|a| a.ip())
        })
    })
}
fn dest_ip(hint: &Option<IpAddr>, bound: SocketAddr) -> IpAddr {
    hint.unwrap_or(bound.ip())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn wait<T>(rx: &Receiver<T>) -> T {
        rx.recv_timeout(Duration::from_secs(5)).expect("timeout")
    }
    /// Two sessions on this computer: offer, answer, connect, and numbered fake frames both ways.
    #[test]
    fn two_sessions_connect_and_carry_frames() {
        let (ea_tx, ea) = mpsc::channel();
        let (eb_tx, eb) = mpsc::channel();
        let a = start((47290, 47299), ea_tx).unwrap();
        let b = start((47290, 47299), eb_tx).unwrap();
        assert_ne!(a.port, b.port);
        let (r, rr) = mpsc::channel();
        a.tx.send(Cmd::Offer(r)).unwrap();
        let offer = wait(&rr).unwrap();
        assert_eq!(offer.matches("m=video").count(), 2, "camera and screen lines");
        assert!(!offer.contains("video-orientation"), "phones must turn their own pictures");
        let (r, rr) = mpsc::channel();
        b.tx.send(Cmd::Answer(offer, r)).unwrap();
        let answer = wait(&rr).unwrap();
        let (r, rr) = mpsc::channel();
        a.tx.send(Cmd::Remote(answer, r)).unwrap();
        wait(&rr).unwrap();
        let connected = |rx: &Receiver<Ev>| loop { if let Ev::Connected(_) = wait(rx) { break } };
        connected(&ea);
        connected(&eb);
        // A VP8 keyframe starts with a frame tag whose lowest bit is 0, then the start code 9d 01 2a.
        let frame = |n: u8, key: bool| { let mut f = vec![if key { 0x10 } else { 0x11 }, 0, 0, 0x9d, 0x01, 0x2a, 0x40, 0x01, 0xf0, 0x00]; f.extend(std::iter::repeat_n(n, 3000)); f };
        // Camera frames carry 1, 2, 3…; screen frames (from the answerer, the other way) 101, 102…
        let (mut cam, mut scr) = (Vec::new(), Vec::new());
        let mut audio = 0;
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut n = 0u8;
        while (cam.len() < 5 || scr.len() < 5) && Instant::now() < deadline {
            n = n.wrapping_add(1);
            let key = n == 1 || n.is_multiple_of(10);
            a.tx.send(Cmd::Video { data: frame(n, key), ts_us: n as u64 * 33_000, screen: false }).unwrap();
            b.tx.send(Cmd::Video { data: frame(100 + n, key), ts_us: n as u64 * 33_000, screen: true }).unwrap();
            b.tx.send(Cmd::Audio { data: vec![0xf8, n, n], samples: n as u64 * 960 }).unwrap();
            std::thread::sleep(Duration::from_millis(33));
            while let Ok(e) = eb.try_recv() {
                if let Ev::Video { data, screen, .. } = e { assert!(!screen, "camera frames arrive as camera"); cam.push(data[20]); }
            }
            while let Ok(e) = ea.try_recv() {
                match e {
                    Ev::Audio { .. } => audio += 1,
                    Ev::Video { data, screen, .. } => { assert!(screen, "screen frames arrive as screen"); scr.push(data[20]); }
                    _ => {}
                }
            }
        }
        assert!(cam.len() >= 5, "camera frames arrived: {cam:?}");
        assert!(cam.windows(2).all(|w| w[1] > w[0]) && cam[0] < 100, "in order: {cam:?}");
        assert!(scr.len() >= 5 && scr.iter().all(|&x| x > 100), "screen frames arrived: {scr:?}");
        assert!(audio > 0, "audio arrived");
    }
}
