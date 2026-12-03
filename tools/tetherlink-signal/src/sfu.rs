//! The optional group-call server (SFU): `tetherlink-signal --sfu`. Each person in a room sends
//! their media once, here; it forwards each frame to everyone else in the room. Every frame is
//! encrypted end to end by the sender (core::sframe) with a key the server never gets, so what
//! passes through here is ciphertext with a few bytes of codec header in clear.
//!
//! Joining: on the same TLS port as the signaling server, a client sends
//! `{"t":"sfu.join","token":…,"sdp":…}`. The token is made by the room's host with this server's
//! secret (`--sfu-secret-file`), names the client's own identity and the room, and expires within
//! minutes. The offer has a fixed layout so nothing is ever renegotiated: the client's own sound,
//! camera and screen (send only), then [`SEATS`] groups of sound, camera and screen (receive only),
//! one per seat in the room. The server tells everyone who sits where (`sfu.seats`); a client's
//! own seat stays silent.
//!
//! One thread and one UDP socket serve every room (ICE-lite: the server only answers).
use serde_json::{json, Value};
use std::{
    net::{SocketAddr, UdpSocket},
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};
use str0m::{
    change::SdpOffer,
    media::{KeyframeRequestKind, MediaKind, Mid},
    net::{Protocol, Receive},
    rtp::Extension,
    Candidate, Event, Input, Output, Rtc, RtcConfig,
};
use tetherlink_core::{conf::ConfId, pairing::b64, sframe::Token, signal::SfuHook};
use tokio::sync::mpsc as tmpsc;

/// People in one room at most; every offer carries this many receiving groups.
pub const SEATS: usize = tetherlink_core::sframe::SFU_SEATS;

enum Cmd {
    Join { conn: u64, fp: [u8; 32], token: Token, offer: String, tx: tmpsc::Sender<Value> },
    Leave { conn: u64 },
    Kick { conn: u64, fp: [u8; 32] },
}

/// Counts for `--stats`: no addresses, no identities.
#[derive(Default)]
pub struct SfuCounters {
    pub joined: std::sync::atomic::AtomicU64,
    pub frames: std::sync::atomic::AtomicU64,
    pub refused: std::sync::atomic::AtomicU64,
}

pub struct Sfu {
    tx: Mutex<mpsc::Sender<Cmd>>,
    secret: Vec<u8>,
    pub counters: Arc<SfuCounters>,
    /// Tests only: a copy of every video frame as this server sees it, to show it cannot read them.
    #[doc(hidden)]
    pub record: Arc<Mutex<Option<mpsc::Sender<Vec<u8>>>>>,
    pub addr: SocketAddr,
}

impl Sfu {
    /// Binds `udp` and starts the media thread. `public` is the address clients reach the UDP
    /// port at (the bound one when it is not a wildcard).
    pub fn start(udp: &str, public: Option<SocketAddr>, secret: Vec<u8>) -> std::io::Result<Arc<Sfu>> {
        let sock = UdpSocket::bind(udp)?;
        let bound = sock.local_addr()?;
        let addr = public.map(|p| SocketAddr::new(p.ip(), if p.port() == 0 { bound.port() } else { p.port() })).unwrap_or(bound);
        let (tx, rx) = mpsc::channel();
        let counters = Arc::new(SfuCounters::default());
        let record: Arc<Mutex<Option<mpsc::Sender<Vec<u8>>>>> = Default::default();
        let (c, r) = (counters.clone(), record.clone());
        std::thread::Builder::new().name("tl-sfu".into()).spawn(move || Media::new(sock, addr, c, r).run(rx))?;
        Ok(Arc::new(Sfu { tx: Mutex::new(tx), secret, counters, record, addr }))
    }
    fn send(&self, c: Cmd) {
        let _ = self.tx.lock().unwrap_or_else(|e| e.into_inner()).send(c);
    }
}

impl SfuHook for Sfu {
    fn message(&self, conn: u64, fp: &[u8; 32], tx: &tmpsc::Sender<Value>, v: Value) {
        let refuse = |words: &str| { let _ = tx.try_send(json!({"t":"sfu.error","words":words})); };
        match v["t"].as_str().unwrap_or("") {
            "sfu.join" => {
                let now = tetherlink_core::hub::now_ms();
                match Token::verify(v["token"].as_str().unwrap_or(""), &self.secret, fp, now) {
                    Ok(token) => {
                        let offer = v["sdp"].as_str().unwrap_or("").to_string();
                        if offer.len() > 60_000 { return refuse("The offer is too large.") }
                        self.send(Cmd::Join { conn, fp: *fp, token, offer, tx: tx.clone() });
                    }
                    Err(why) => {
                        self.counters.refused.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        refuse(why)
                    }
                }
            }
            "sfu.check" => {
                let now = tetherlink_core::hub::now_ms();
                match Token::verify(v["token"].as_str().unwrap_or(""), &self.secret, fp, now) {
                    Ok(_) => { let _ = tx.try_send(json!({"t":"sfu.ok","seats":SEATS})); }
                    Err(why) => refuse(why),
                }
            }
            "sfu.kick" => {
                if let Some(t) = v["fp"].as_str().and_then(|s| tetherlink_core::pairing::unb64_32(s).ok()) { self.send(Cmd::Kick { conn, fp: t }) }
            }
            "sfu.leave" => self.send(Cmd::Leave { conn }),
            _ => {}
        }
    }
    fn gone(&self, conn: u64) {
        self.send(Cmd::Leave { conn });
    }
}

struct Client {
    conn: u64,
    fp: [u8; 32],
    room: ConfId,
    host: bool,
    expires: i64,
    seat: usize,
    rtc: Rtc,
    /// What the client sends: sound, camera, screen.
    send: [Option<Mid>; 3],
    /// Where it receives each seat's sound, camera and screen.
    recv: Vec<[Option<Mid>; 3]>,
    tx: tmpsc::Sender<Value>,
}

struct Media {
    sock: UdpSocket,
    addr: SocketAddr,
    clients: Vec<Client>,
    counters: Arc<SfuCounters>,
    record: Arc<Mutex<Option<mpsc::Sender<Vec<u8>>>>>,
}

/// The media lines of an offer in order: (kind, mid).
fn lines(sdp: &str) -> Vec<(MediaKind, Mid)> {
    let mut out = vec![];
    let mut kind = None;
    for l in sdp.lines() {
        if let Some(rest) = l.strip_prefix("m=") {
            kind = if rest.starts_with("audio") { Some(MediaKind::Audio) } else if rest.starts_with("video") { Some(MediaKind::Video) } else { None };
        } else if let (Some(mid), Some(k)) = (l.strip_prefix("a=mid:"), kind) {
            out.push((k, Mid::from(mid.trim())));
            kind = None;
        }
    }
    out
}
/// The fixed layout: 3 sending lines, then SEATS groups of 3 receiving lines, each (audio, video, video).
type Group = [Option<Mid>; 3];
fn layout(sdp: &str) -> Option<(Group, Vec<Group>)> {
    let l = lines(sdp);
    if l.len() != 3 * (SEATS + 1) { return None }
    let group = |g: &[(MediaKind, Mid)]| -> Option<Group> {
        (g[0].0 == MediaKind::Audio && g[1].0 == MediaKind::Video && g[2].0 == MediaKind::Video).then(|| [Some(g[0].1), Some(g[1].1), Some(g[2].1)])
    };
    let send = group(&l[..3])?;
    let recv = l[3..].chunks(3).map(group).collect::<Option<Vec<_>>>()?;
    Some((send, recv))
}

impl Media {
    fn new(sock: UdpSocket, addr: SocketAddr, counters: Arc<SfuCounters>, record: Arc<Mutex<Option<mpsc::Sender<Vec<u8>>>>>) -> Self {
        Media { sock, addr, clients: vec![], counters, record }
    }
    fn seats(&self, room: &ConfId) {
        let seats: serde_json::Map<String, Value> = self.clients.iter().filter(|c| c.room == *room).map(|c| (b64(&c.fp), json!(c.seat))).collect();
        for c in self.clients.iter().filter(|c| c.room == *room) {
            let _ = c.tx.try_send(json!({"t":"sfu.seats","seats":seats}));
        }
    }
    fn join(&mut self, conn: u64, fp: [u8; 32], token: Token, offer: String, tx: tmpsc::Sender<Value>) {
        let err = |w: &str| { let _ = tx.try_send(json!({"t":"sfu.error","words":w})); };
        let Some((send, recv)) = layout(&offer) else { return err("The offer does not have the group-call layout.") };
        // The same identity joining again replaces its old connection.
        self.clients.retain(|c| !(c.room == token.room && c.fp == fp));
        let taken: Vec<usize> = self.clients.iter().filter(|c| c.room == token.room).map(|c| c.seat).collect();
        let Some(seat) = (0..SEATS).find(|s| !taken.contains(s)) else { return err("The group call is full on this server.") };
        let mut rtc = RtcConfig::new().set_ice_lite(true).set_reordering_size_audio(0).clear_codecs().enable_opus(true, false).enable_vp8(true)
            .clear_extension_map()
            .set_extension(1, Extension::AudioLevel).set_extension(2, Extension::AbsoluteSendTime)
            .set_extension(3, Extension::TransportSequenceNumber).set_extension(4, Extension::RtpMid)
            .build(Instant::now());
        if let Ok(c) = Candidate::host(self.addr, "udp") { rtc.add_local_candidate(c); }
        let answer = match SdpOffer::from_sdp_string(&offer).map_err(|e| e.to_string()).and_then(|o| rtc.sdp_api().accept_offer(o).map_err(|e| e.to_string())) {
            Ok(a) => a,
            Err(_) => return err("The offer could not be used."),
        };
        let _ = tx.try_send(json!({"t":"sfu.answer","sdp":answer.to_sdp_string(),"seat":seat}));
        self.counters.joined.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let room = token.room;
        self.clients.push(Client { conn, fp, room, host: token.host, expires: token.expires, seat, rtc, send, recv, tx });
        self.seats(&room);
    }
    fn leave(&mut self, conn: u64) {
        let rooms: Vec<ConfId> = self.clients.iter().filter(|c| c.conn == conn).map(|c| c.room).collect();
        self.clients.retain(|c| c.conn != conn);
        for r in rooms { self.seats(&r); }
    }
    /// The room's host takes someone out of the server's room; they get no more frames.
    fn kick(&mut self, by: u64, fp: [u8; 32]) {
        let Some(room) = self.clients.iter().find(|c| c.conn == by && c.host).map(|c| c.room) else { return };
        for c in self.clients.iter().filter(|c| c.room == room && c.fp == fp) { let _ = c.tx.try_send(json!({"t":"sfu.kicked"})); }
        self.clients.retain(|c| !(c.room == room && c.fp == fp));
        self.seats(&room);
    }

    /// One packet from the socket to the connection it belongs to; false when none came.
    fn receive(&mut self, buf: &mut Vec<u8>) -> bool {
        buf.resize(2000, 0);
        let Ok((n, source)) = self.sock.recv_from(buf) else { return false };
        if let Ok(contents) = buf[..n].try_into() {
            let input = Input::Receive(Instant::now(), Receive { proto: Protocol::Udp, source, destination: self.addr, contents });
            if let Some(c) = self.clients.iter_mut().find(|c| c.rtc.accepts(&input)) { let _ = c.rtc.handle_input(input); }
        }
        true
    }

    fn run(mut self, rx: mpsc::Receiver<Cmd>) {
        let mut buf = vec![0u8; 2000];
        loop {
            loop {
                match rx.try_recv() {
                    Ok(Cmd::Join { conn, fp, token, offer, tx }) => self.join(conn, fp, token, offer, tx),
                    Ok(Cmd::Leave { conn }) => self.leave(conn),
                    Ok(Cmd::Kick { conn, fp }) => self.kick(conn, fp),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => return,
                }
            }
            let now = Instant::now();
            let mut next = now + Duration::from_millis(100);
            // (from client index, kind 0..3, data)
            let mut out: Vec<(usize, usize, str0m::media::MediaData)> = vec![];
            let mut wants: Vec<(usize, Mid, KeyframeRequestKind)> = vec![];
            for (i, c) in self.clients.iter_mut().enumerate() {
                loop {
                    match c.rtc.poll_output() {
                        Ok(Output::Timeout(t)) => { next = next.min(t); break }
                        Ok(Output::Transmit(t)) => { let _ = self.sock.send_to(&t.contents, t.destination); }
                        Ok(Output::Event(Event::MediaData(d))) => {
                            if let Some(k) = c.send.iter().position(|m| *m == Some(d.mid)) { out.push((i, k, d)); }
                        }
                        Ok(Output::Event(Event::KeyframeRequest(r))) => wants.push((i, r.mid, r.kind)),
                        Ok(Output::Event(_)) => {}
                        Err(_) => { c.rtc.disconnect(); break }
                    }
                }
            }
            for (i, k, d) in out {
                let (room, seat) = (self.clients[i].room, self.clients[i].seat);
                if k > 0 {
                    self.counters.frames.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if let Some(r) = self.record.lock().unwrap_or_else(|e| e.into_inner()).as_ref() { let _ = r.send(d.data.to_vec()); }
                }
                for (j, c) in self.clients.iter_mut().enumerate() {
                    if j == i || c.room != room { continue }
                    let Some(mid) = c.recv.get(seat).and_then(|g| g[k]) else { continue };
                    let Some(w) = c.rtc.writer(mid) else { continue };
                    let Some(pt) = w.match_params(d.params) else { continue };
                    let _ = w.write(pt, d.network_time, d.time, d.data.clone());
                }
            }
            // Someone lost a frame from seat s: ask that seat's sender for a keyframe.
            for (j, mid, kind) in wants {
                let (room, groups) = (self.clients[j].room, self.clients[j].recv.clone());
                let Some((seat, k)) = groups.iter().enumerate().find_map(|(s, g)| g.iter().position(|m| *m == Some(mid)).map(|k| (s, k))) else { continue };
                if let Some(src) = self.clients.iter_mut().find(|c| c.room == room && c.seat == seat) {
                    if let Some(mut w) = src.send[k].and_then(|m| src.rtc.writer(m)) { let _ = w.request_keyframe(None, kind); }
                }
            }
            // Closed connections and expired tokens leave the room.
            let now_ms = tetherlink_core::hub::now_ms();
            let gone: Vec<ConfId> = self.clients.iter().filter(|c| !c.rtc.is_alive() || c.expires + 12 * 3600 * 1000 < now_ms).map(|c| c.room).collect();
            if !gone.is_empty() {
                self.clients.retain(|c| c.rtc.is_alive() && c.expires + 12 * 3600 * 1000 >= now_ms);
                for r in gone { self.seats(&r); }
            }
            let wait = next.saturating_duration_since(Instant::now()).clamp(Duration::from_micros(500), Duration::from_millis(5));
            let _ = self.sock.set_read_timeout(Some(wait));
            // The first packet is waited for; then everything already queued is read in one go,
            // so a busy machine does not let the socket's buffer overflow.
            if self.receive(&mut buf) {
                let _ = self.sock.set_nonblocking(true);
                for _ in 0..512 {
                    if !self.receive(&mut buf) { break }
                }
                let _ = self.sock.set_nonblocking(false);
            }
            // Timers run whether or not packets arrive.
            let t = Instant::now();
            for c in self.clients.iter_mut() { let _ = c.rtc.handle_input(Input::Timeout(t)); }
        }
    }
}
