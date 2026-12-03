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
use super::turn::{self, Relay};
use std::sync::{Arc, RwLock};
use tetherlink_core::sframe::{FrameCrypt, Kind, SFU_SEATS};
pub use super::turn::{NetCfg, TurnCfg};

/// Where the bandwidth estimate starts; probing finds more within a few seconds.
const START_KBPS: u64 = 800;
/// What a call would like to send at most (camera and a shared screen at their best, and sound):
/// the estimator probes up toward it, so pictures come back after the connection recovers.
const DESIRED_KBPS: u64 = 4500;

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
    /// Group-call server: make the offer with the fixed layout (our sound, camera and screen, then
    /// a sound, camera and screen to receive for every seat).
    SfuOffer(Sender<Result<String, String>>),
    /// Group-call server: ask for a keyframe from the person in `seat`.
    WantKeyframeFrom { seat: u32, screen: bool },
    /// Encrypt every frame sent and decrypt every frame received with these keys (end to end
    /// through a group-call server); frames that do not decrypt are dropped.
    Crypt(Arc<RwLock<FrameCrypt>>),
    Stop,
}
pub enum Ev {
    /// ICE and DTLS are up; then, once known, the path: "lan", "internet" or "relay".
    Connected(String),
    /// Something about STUN or TURN that did not work, in words (the call may still connect).
    Note(String),
    /// `seat`: through a group-call server, whose media it is; None in a direct call.
    Video { data: Vec<u8>, key: bool, ts90: u64, screen: bool, seat: Option<u32> },
    Audio { data: Vec<u8>, ts48: u64, seat: Option<u32> },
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

/// Binds a UDP port from `cfg.ports`, asks the STUN and TURN servers (at most 2.5 s, blocking),
/// and starts the call's network thread.
pub fn start(cfg: &NetCfg, events: Sender<Ev>) -> Result<Session, String> {
    let range = cfg.ports;
    let sock = (range.0..=range.1.max(range.0))
        .find_map(|p| UdpSocket::bind(("0.0.0.0", p)).ok())
        .or_else(|| UdpSocket::bind(("0.0.0.0", 0)).ok())
        .ok_or("no UDP port is free for the call")?;
    let port = sock.local_addr().map_err(|e| e.to_string())?.port();
    let mut rtc = RtcConfig::new()
        .clear_codecs()
        .enable_opus(true, false)
        .enable_vp8(true)
        .enable_bwe(Some(Bitrate::kbps(START_KBPS)))
        // Sound goes out of str0m as it arrives: the jitter buffer (audio.rs) puts it in order.
        // str0m's own hold for a missing packet (15 packets, 300 ms) added that much delay at
        // every loss.
        .set_reordering_size_audio(0)
        // Without the orientation extension, a phone turns its own pictures upright before sending.
        .clear_extension_map()
        .set_extension(1, Extension::AudioLevel)
        .set_extension(2, Extension::AbsoluteSendTime)
        .set_extension(3, Extension::TransportSequenceNumber)
        .set_extension(4, Extension::RtpMid)
        .set_stats_interval(Some(Duration::from_secs(1)))
        .build(Instant::now());
    let g = if cfg.stun.is_empty() && cfg.turn.is_none() { turn::Gathered::default() } else { turn::gather(&sock, cfg, Duration::from_millis(2500)) };
    for p in &g.problems {
        eprintln!("video: {p}");
        let _ = events.send(Ev::Note(p.clone()));
    }
    let mut n = 0;
    if !cfg.relay_only {
        for ip in local_ips() {
            if let Ok(c) = Candidate::host(SocketAddr::new(ip, port), "udp") {
                if rtc.add_local_candidate(c).is_some() { n += 1; }
            }
        }
        if let Some((mapped, base)) = g.mapped {
            if let Ok(c) = Candidate::server_reflexive(mapped, base, "udp") {
                if rtc.add_local_candidate(c).is_some() { n += 1; }
            }
        }
    }
    let relay = g.relay;
    let shaper = cfg.shape.clone().or_else(super::shape::Shape::from_env).map(|sh| super::shape::Shaper::new(sh, port as u64));
    if let Some(r) = &relay {
        if let Ok(c) = Candidate::relayed(r.addr, r.local, "udp") {
            if rtc.add_local_candidate(c).is_some() { n += 1; }
        }
    }
    if n == 0 {
        return Err(if cfg.relay_only { "no relay: the TURN server could not be used".into() } else { "this computer has no network address".into() });
    }
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new().name("tl-video-net".into()).spawn(move || run(rtc, sock, relay, shaper, rx, events)).map_err(|e| e.to_string())?;
    Ok(Session { tx, port })
}

/// Addresses to offer: every IPv4 and IPv6 address of an interface that is up, except loopback and
/// IPv6 link-local. Loopback only when there is nothing else (two copies on one computer, offline).
pub fn local_ips() -> Vec<IpAddr> {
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
/// A local-network address: private, loopback, link-local or carrier-grade NAT.
pub fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => a.is_private() || a.is_loopback() || a.is_link_local() || (a.octets()[0] == 100 && (a.octets()[1] & 0xc0) == 64),
        IpAddr::V6(a) => a.is_loopback() || (a.segments()[0] & 0xfe00) == 0xfc00 || (a.segments()[0] & 0xffc0) == 0xfe80,
    }
}
/// The path of the chosen pair: "relay" when either side uses a relay, "lan" when the other side's
/// address is local, else "internet".
fn path_of(local: SocketAddr, remote: SocketAddr, relay: Option<SocketAddr>, remote_relays: &[SocketAddr]) -> &'static str {
    if Some(local) == relay || remote_relays.contains(&remote) { "relay" } else if is_local(remote.ip()) { "lan" } else { "internet" }
}
/// The other side's relayed candidates, from its description.
fn relays_in(sdp: &str) -> Vec<SocketAddr> {
    sdp.lines().filter(|l| l.contains(" typ relay")).filter_map(|l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        let ip: IpAddr = f.get(4)?.parse().ok()?;
        Some(SocketAddr::new(ip, f.get(5)?.parse().ok()?))
    }).collect()
}

#[derive(Default)]
struct Mids {
    audio: Option<Mid>,
    video: Option<Mid>,
    screen: Option<Mid>,
    /// Group-call server: each seat's sound, camera and screen.
    seats: Vec<[Mid; 3]>,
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
    /// Which seat, and which of its lines (0 sound, 1 camera, 2 screen), a mid is.
    /// What a media line carries, for the statistics: ("audio" | "camera" | "screen", seat).
    fn label(&self, mid: Mid) -> (&'static str, Option<u32>) {
        let k = |i: usize| ["audio", "camera", "screen"][i.min(2)];
        if let Some((seat, i)) = self.seat_of(mid) { return (k(i), Some(seat)); }
        if Some(mid) == self.audio { ("audio", None) } else if Some(mid) == self.screen { ("screen", None) } else { ("camera", None) }
    }
    fn seat_of(&self, mid: Mid) -> Option<(u32, usize)> {
        self.seats.iter().enumerate().find_map(|(s, g)| g.iter().position(|m| *m == mid).map(|k| (s as u32, k)))
    }
}

fn run(mut rtc: Rtc, sock: UdpSocket, mut relay: Option<Relay>, mut shaper: Option<super::shape::Shaper>, rx: Receiver<Cmd>, ev: Sender<Ev>) {
    let mut streams = Streams::default();
    let local = sock.local_addr().ok();
    let mut remote_relays: Vec<SocketAddr> = vec![];
    let mut buf = vec![0u8; 2000];
    let mut mids = Mids::default();
    let mut pending: Option<SdpPendingOffer> = None;
    let mut connected = false;
    let mut crypt: Option<Arc<RwLock<FrameCrypt>>> = None;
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
                    remote_relays = relays_in(&sdp);
                    let r = SdpOffer::from_sdp_string(&sdp).map_err(|e| format!("the other side's offer is not valid: {e}"))
                        .and_then(|o| rtc.sdp_api().accept_offer(o).map_err(|e| e.to_string()))
                        .map(|a| a.to_sdp_string());
                    let _ = reply.send(r);
                }
                Ok(Cmd::Remote(sdp, reply)) => {
                    remote_relays = relays_in(&sdp);
                    let r = match (pending.take(), SdpAnswer::from_sdp_string(&sdp)) {
                        (Some(p), Ok(a)) => rtc.sdp_api().accept_answer(p, a).map_err(|e| e.to_string()),
                        (None, _) => Err("no offer is waiting for an answer".into()),
                        (_, Err(e)) => Err(format!("the other side's answer is not valid: {e}")),
                    };
                    let _ = reply.send(r);
                }
                Ok(Cmd::SfuOffer(reply)) => {
                    let mut api = rtc.sdp_api();
                    mids.audio = Some(api.add_media(MediaKind::Audio, Direction::SendOnly, Some("tl".into()), Some("tl-a".into()), None));
                    mids.video = Some(api.add_media(MediaKind::Video, Direction::SendOnly, Some("tl".into()), Some("tl-v".into()), None));
                    mids.screen = Some(api.add_media(MediaKind::Video, Direction::SendOnly, Some("tl-screen".into()), Some("tl-s".into()), None));
                    mids.seats = (0..SFU_SEATS).map(|_| [
                        api.add_media(MediaKind::Audio, Direction::RecvOnly, None, None, None),
                        api.add_media(MediaKind::Video, Direction::RecvOnly, None, None, None),
                        api.add_media(MediaKind::Video, Direction::RecvOnly, None, None, None),
                    ]).collect();
                    match api.apply() {
                        Some((offer, p)) => { pending = Some(p); let _ = reply.send(Ok(offer.to_sdp_string())); }
                        None => { let _ = reply.send(Err("could not make an offer".into())); }
                    }
                }
                Ok(Cmd::WantKeyframeFrom { seat, screen }) => {
                    let mid = mids.seats.get(seat as usize).map(|g| g[if screen { 2 } else { 1 }]);
                    if let Some(mut w) = mid.and_then(|m| rtc.writer(m)) {
                        let _ = w.request_keyframe(None, KeyframeRequestKind::Pli);
                    }
                }
                Ok(Cmd::Crypt(c)) => crypt = Some(c),
                Ok(Cmd::Video { data, ts_us, screen }) => {
                    let data = match &crypt {
                        Some(c) => match c.read().unwrap_or_else(|e| e.into_inner()).encrypt(Kind::Video, &data) { Some(d) => d, None => continue },
                        None => data,
                    };
                    if let Some(w) = mids.video_for(screen).and_then(|m| rtc.writer(m)) {
                        let pt = w.payload_params().find(|p| p.spec().codec == Codec::Vp8).map(|p| p.pt());
                        if let Some(pt) = pt {
                            let _ = w.write(pt, Instant::now(), MediaTime::new(ts_us * 9 / 100, Frequency::NINETY_KHZ), data);
                        }
                    }
                }
                Ok(Cmd::Audio { data, samples }) => {
                    let data = match &crypt {
                        Some(c) => match c.read().unwrap_or_else(|e| e.into_inner()).encrypt(Kind::Audio, &data) { Some(d) => d, None => continue },
                        None => data,
                    };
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
            Ok(Output::Transmit(t)) => {
                match relay.as_mut() {
                    Some(r) if t.source == r.addr => r.send(&sock, t.destination, &t.contents),
                    _ => match shaper.as_mut() {
                        Some(sh) => sh.push(Instant::now(), t.destination, &t.contents),
                        None => { let _ = sock.send_to(&t.contents, t.destination); }
                    },
                }
                continue;
            }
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
                        rtc.bwe().set_bitrate(Bitrate::kbps(0), Bitrate::kbps(DESIRED_KBPS));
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
                        let open = |kind: Kind, data: &[u8]| -> Option<Vec<u8>> {
                            match &crypt { Some(c) => c.read().unwrap_or_else(|e| e.into_inner()).decrypt(kind, data), None => Some(data.to_vec()) }
                        };
                        if let Some((seat, k)) = mids.seat_of(d.mid) {
                            if k == 0 {
                                if let Some(data) = open(Kind::Audio, &d.data) { let _ = ev.send(Ev::Audio { data, ts48: d.time.rebase(Frequency::FORTY_EIGHT_KHZ).numer(), seat: Some(seat) }); }
                            } else if let Some(data) = open(Kind::Video, &d.data) {
                                let _ = ev.send(Ev::Video { data, key: d.is_keyframe(), ts90: d.time.rebase(Frequency::NINETY_KHZ).numer(), screen: k == 2, seat: Some(seat) });
                            }
                        } else if Some(d.mid) == mids.video || Some(d.mid) == mids.screen {
                            let key = d.is_keyframe();
                            let screen = Some(d.mid) == mids.screen;
                            if let Some(data) = open(Kind::Video, &d.data) { let _ = ev.send(Ev::Video { data, key, ts90: d.time.rebase(Frequency::NINETY_KHZ).numer(), screen, seat: None }); }
                        } else if Some(d.mid) == mids.audio {
                            if let Some(data) = open(Kind::Audio, &d.data) { let _ = ev.send(Ev::Audio { data, ts48: d.time.rebase(Frequency::FORTY_EIGHT_KHZ).numer(), seat: None }); }
                        }
                    }
                    Event::KeyframeRequest(k) => { let _ = ev.send(Ev::KeyframeWanted(Some(k.mid) == mids.screen)); }
                    Event::EgressBitrateEstimate(BweKind::Twcc { estimate, .. }) | Event::EgressBitrateEstimate(BweKind::Remb { estimate, .. }) => {
                        let _ = ev.send(Ev::Bitrate(estimate.as_u64()));
                    }
                    Event::MediaIngressStats(m) => {
                        let (kind, seat) = mids.label(m.mid);
                        let clock = if kind == "audio" { 48.0 } else { 90.0 };
                        streams.saw(true, kind, seat, m.bytes, m.timestamp, m.loss, Some(m.jitter as f64 / clock), m.nacks);
                    }
                    Event::MediaEgressStats(m) => {
                        let (kind, seat) = mids.label(m.mid);
                        streams.saw(false, kind, seat, m.bytes, m.timestamp, m.loss, None, m.nacks);
                    }
                    Event::PeerStats(s) => {
                        let path = s.selected_candidate_pair.as_ref().map(|p| path_of(p.local.addr, p.remote.addr, relay.as_ref().map(|r| r.addr), &remote_relays));
                        if let Some(p) = path { let _ = ev.send(Ev::Connected(p.into())); }
                        let _ = ev.send(Ev::Stats(json!({
                            "rttMs": s.rtt.map(|d| d.as_millis() as u64), "lossIn": s.ingress_loss_fraction, "lossOut": s.egress_loss_fraction,
                            "bytesIn": s.peer_bytes_rx, "bytesOut": s.peer_bytes_tx, "bweKbps": s.bwe_tx.map(|b| b.as_u64() / 1000),
                            "secs": start.elapsed().as_secs(), "streams": streams.json(),
                            // Which relay, never in full: the first part of its address only.
                            "relay": relay.as_ref().map(|r| redact(r.server)),
                            "frameE2ee": crypt.is_some(),
                            "shaped": shaper.as_ref().map(|sh| sh.dropped),
                        })));
                    }
                    _ => {}
                }
                continue;
            }
            Err(e) => { reason = format!("network error: {e}"); break; }
        };
        if let Some(r) = relay.as_mut() { r.tick(&sock); }
        let mut timeout = timeout;
        if let Some(sh) = shaper.as_mut() {
            for (to, d) in sh.due(Instant::now()) { let _ = sock.send_to(&d, to); }
            if let Some(n) = sh.next() { timeout = timeout.min(n); }
        }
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
                if let Some(r) = relay.as_mut().filter(|r| r.server == source) {
                    // From the TURN server: the other side's packet, or an answer to our requests.
                    let Some((peer, data)) = r.receive(&sock, &buf) else { continue };
                    let Ok(contents) = data.as_slice().try_into() else { continue };
                    let _ = rtc.handle_input(Input::Receive(Instant::now(), Receive { proto: Protocol::Udp, source: peer, destination: r.addr, contents }));
                    continue;
                }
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
    if let Some(r) = relay.as_mut() { r.close(&sock); }
    let _ = ev.send(Ev::Closed(reason));
}

/// Bytes, rate, loss and jitter of each stream, for Call details.
#[derive(Default)]
struct Streams(Vec<Stream>);
struct Stream { inbound: bool, kind: &'static str, seat: Option<u32>, bytes: u64, at: Instant, kbps: u64, loss: Option<f32>, jitter_ms: Option<f64>, nacks: u64 }
impl Streams {
    #[allow(clippy::too_many_arguments)]
    fn saw(&mut self, inbound: bool, kind: &'static str, seat: Option<u32>, bytes: u64, at: Instant, loss: Option<f32>, jitter_ms: Option<f64>, nacks: u64) {
        match self.0.iter_mut().find(|s| s.inbound == inbound && s.kind == kind && s.seat == seat) {
            Some(s) => {
                let secs = at.saturating_duration_since(s.at).as_secs_f64();
                if secs > 0.2 { s.kbps = (bytes.saturating_sub(s.bytes) as f64 * 8.0 / secs / 1000.0) as u64; s.bytes = bytes; s.at = at; }
                s.loss = loss.or(s.loss); s.jitter_ms = jitter_ms; s.nacks = nacks;
            }
            None => self.0.push(Stream { inbound, kind, seat, bytes, at, kbps: 0, loss, jitter_ms, nacks }),
        }
    }
    fn json(&self) -> Value {
        Value::Array(self.0.iter().filter(|s| s.bytes > 0).map(|s| json!({
            "dir": if s.inbound { "in" } else { "out" }, "kind": s.kind, "seat": s.seat, "kbps": s.kbps,
            "loss": s.loss, "jitterMs": s.jitter_ms.map(|j| (j * 10.0).round() / 10.0), "nacks": s.nacks,
        })).collect())
    }
}

/// An address shown without most of it: "203.0.x.x:3478", "2001:db8:…:3478".
pub fn redact(a: SocketAddr) -> String {
    match a.ip() {
        IpAddr::V4(v) => { let o = v.octets(); format!("{}.{}.x.x:{}", o[0], o[1], a.port()) }
        IpAddr::V6(v) => { let s = v.segments(); format!("{:x}:{:x}:…:{}", s[0], s[1], a.port()) }
    }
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
    /// A TURN server for tests (webrtc-rs's, independent of ours) on 127.0.0.1, on its own thread.
    pub(crate) fn test_turn_server(port: u16) -> TurnCfg {
        use ::turn::{auth::{generate_auth_key, AuthHandler}, relay::relay_static::RelayAddressGeneratorStatic, server::{config::{ConnConfig, ServerConfig}, Server}};
        struct Users(Vec<u8>);
        impl AuthHandler for Users {
            fn auth_handle(&self, u: &str, _: &str, _: SocketAddr) -> Result<Vec<u8>, ::turn::Error> {
                if u == "test" { Ok(self.0.clone()) } else { Err(::turn::Error::ErrFakeErr) }
            }
        }
        // On an address the other side offers as a candidate, as a real relay's would be reachable.
        let ip = local_ips().into_iter().find(|i| i.is_ipv4()).unwrap();
        let (ready_tx, ready) = mpsc::channel();
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
            rt.block_on(async move {
                let conn = std::sync::Arc::new(tokio::net::UdpSocket::bind((ip, port)).await.unwrap());
                let _server = Server::new(ServerConfig {
                    conn_configs: vec![ConnConfig { conn, relay_addr_generator: Box::new(RelayAddressGeneratorStatic {
                        relay_address: ip, address: ip.to_string(), net: std::sync::Arc::new(webrtc_util::vnet::net::Net::new(None)) }) }],
                    realm: "example.test".into(),
                    auth_handler: std::sync::Arc::new(Users(generate_auth_key("test", "example.test", "CHANGE_ME"))),
                    channel_bind_timeout: Duration::from_secs(0),
                    alloc_close_notify: None,
                }).await.unwrap();
                ready_tx.send(()).unwrap();
                std::future::pending::<()>().await;
            });
        });
        ready.recv().unwrap();
        TurnCfg { server: SocketAddr::new(ip, port).to_string(), user: "test".into(), pass: "CHANGE_ME".into() }
    }

    /// Offer, answer, and the events of both sides until both are connected; returns the paths.
    fn connect_pair(a: &Session, b: &Session, ea: &Receiver<Ev>, eb: &Receiver<Ev>) -> (String, String) {
        let (r, rr) = mpsc::channel();
        a.tx.send(Cmd::Offer(r)).unwrap();
        let offer = wait(&rr).unwrap();
        let (r, rr) = mpsc::channel();
        b.tx.send(Cmd::Answer(offer, r)).unwrap();
        let answer = wait(&rr).unwrap();
        let (r, rr) = mpsc::channel();
        a.tx.send(Cmd::Remote(answer, r)).unwrap();
        wait(&rr).unwrap();
        // The path comes with the first statistics after connecting.
        let path = |rx: &Receiver<Ev>| loop { match wait(rx) { Ev::Connected(p) if !p.is_empty() => break p, Ev::Closed(w) => panic!("closed: {w}"), Ev::Note(w) => eprintln!("note: {w}"), Ev::State(s) => eprintln!("state: {s}"), _ => {} } };
        (path(ea), path(eb))
    }

    /// Forced relay: one side may only use the TURN relay. The call connects through it, says so,
    /// and carries camera and screen frames both ways. A wrong password says so in words.
    #[test]
    fn a_call_forced_through_a_turn_relay() {
        let turn = test_turn_server(47311);
        let (ea_tx, ea) = mpsc::channel();
        let (eb_tx, eb) = mpsc::channel();
        let a = start(&NetCfg { ports: (47280, 47289), stun: vec![turn.server.clone()], turn: Some(turn.clone()), relay_only: true, shape: None }, ea_tx).unwrap();
        let b = start(&NetCfg { ports: (47280, 47289), ..Default::default() }, eb_tx).unwrap();
        let (pa, pb) = connect_pair(&a, &b, &ea, &eb);
        assert_eq!((pa.as_str(), pb.as_str()), ("relay", "relay"), "both sides see the relay");
        let frame = |n: u8| { let mut f = vec![0x10, 0, 0, 0x9d, 0x01, 0x2a, 0x40, 0x01, 0xf0, 0x00]; f.extend(std::iter::repeat_n(n, 1200)); f };
        let (mut got_b, mut got_a) = (0, 0);
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut n = 0u8;
        while (got_b < 3 || got_a < 3) && Instant::now() < deadline {
            n = n.wrapping_add(1);
            a.tx.send(Cmd::Video { data: frame(n), ts_us: n as u64 * 66_000, screen: true }).unwrap();
            b.tx.send(Cmd::Video { data: frame(n), ts_us: n as u64 * 66_000, screen: false }).unwrap();
            std::thread::sleep(Duration::from_millis(66));
            while let Ok(e) = eb.try_recv() { if let Ev::Video { screen: true, .. } = e { got_b += 1 } }
            while let Ok(e) = ea.try_recv() { if let Ev::Video { screen: false, .. } = e { got_a += 1 } }
        }
        assert!(got_b >= 3 && got_a >= 3, "through the relay: screen {got_b}, camera {got_a}");

        let (e_tx, e) = mpsc::channel();
        let bad = TurnCfg { pass: "wrong".into(), ..turn };
        let r = start(&NetCfg { ports: (47280, 47289), stun: vec![], turn: Some(bad), relay_only: true, shape: None }, e_tx);
        assert!(r.is_err(), "no relay, no call");
        let note = e.try_iter().find_map(|e| if let Ev::Note(w) = e { Some(w) } else { None }).unwrap();
        assert!(note.contains("password was not accepted"), "{note}");
    }

    #[test]
    fn stun_finds_the_mapped_address_and_says_when_a_server_does_not_answer() {
        let turn = test_turn_server(47312);
        let sock = UdpSocket::bind("0.0.0.0:0").unwrap();
        let g = turn::gather(&sock, &NetCfg { stun: vec![turn.server.clone(), "127.0.0.1:9".into()], ..Default::default() }, Duration::from_millis(1500));
        let ip: SocketAddr = turn.server.parse().unwrap();
        assert_eq!(g.mapped.map(|m| m.0), Some(SocketAddr::new(ip.ip(), sock.local_addr().unwrap().port())), "on this computer the mapped address is the socket's own");
        assert_eq!(g.stun_ok, vec![turn.server.clone()]);
        assert_eq!(g.problems, vec!["STUN server 127.0.0.1:9: no answer".to_string()]);
    }

    /// Two sessions on this computer: offer, answer, connect, and numbered fake frames both ways.
    #[test]
    fn two_sessions_connect_and_carry_frames() {
        let (ea_tx, ea) = mpsc::channel();
        let (eb_tx, eb) = mpsc::channel();
        let cfg = NetCfg { ports: (47290, 47299), ..Default::default() };
        let a = start(&cfg, ea_tx).unwrap();
        let b = start(&cfg, eb_tx).unwrap();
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
