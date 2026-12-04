//! Runs the media of video calls on Linux. core::vlink says who is calling and carries the bound
//! offer and answer; this starts a str0m session for each leg of the call (one in a two-person
//! call, one per other person in a group call), feeds every leg the webview's encoded video and
//! our own Opus audio, and hands what arrives back, marked with the leg it came from.
use super::{audio, rtc};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{atomic::{AtomicU32, AtomicU64, Ordering}, mpsc, Arc, Mutex, RwLock};
use tetherlink_core::sframe::{self, FrameCrypt};
use std::time::{Duration, Instant};
use tetherlink_core::{pairing::b64, peer::Room, vlink::{room_from, Peers}};

/// Where sound comes from: the real microphone and speaker, or a test tone (tests, two copies on
/// one computer, demo mode) so nothing real is ever captured.
#[derive(Clone)]
pub enum Sound {
    Real(crate::voice::CallOpts),
    Synthetic,
    None,
}

pub type Ui = Arc<dyn Fn(Value) + Send + Sync>;
/// Encoded video for the webview: one byte of flags (1 = keyframe, 2 = shared screen rather than
/// camera), 4 bytes the leg's number (big-endian), 8 bytes RTP time at 90 kHz, the frame.
pub type Sink = Arc<dyn Fn(Vec<u8>) + Send + Sync>;

/// One leg: the network side of the call with one other person.
struct Live {
    leg: u32,
    net: rtc::Session,
    started: Instant,
    /// When the first picture or sound arrived, for the setup time in the report.
    first_media: Option<Duration>,
    up: bool,
    /** The other side does not show our camera now ("video.view"): send it no camera frames. */
    cam_paused: bool,
}
/// A group call through a group-call server: one session for everyone, frames encrypted end to end.
struct SfuLive {
    gen: u64,
    net: rtc::Session,
    /// Our number in the sound fan-out.
    leg: u32,
    up: bool,
    crypt: Arc<RwLock<FrameCrypt>>,
    epoch: Option<u32>,
    /// Seat on the server -> the leg number the window knows that person's media by.
    seat_legs: HashMap<u32, u32>,
    /// Seat -> whose it is (from the room's seating plan).
    seat_fp: HashMap<u32, String>,
    shown: std::collections::HashSet<u32>,
}
/// The call's sound, shared by every leg: started with the first leg, stopped with the last.
#[derive(Default)]
struct SoundNow {
    audio: Option<audio::Audio>,
    tone: Option<audio::Tone>,
}

pub struct Engine {
    peers: Arc<Peers>,
    ui: Ui,
    sink: Mutex<Option<Sink>>,
    live: Arc<Mutex<HashMap<Room, Live>>>,
    fan: audio::Fan,
    snd: Mutex<SoundNow>,
    next_leg: AtomicU32,
    sfu: Mutex<Option<SfuLive>>,
    sfu_gen: AtomicU64,
    /// Ports, STUN, TURN and the relay-only policy for the next call (from Settings).
    pub net: Mutex<rtc::NetCfg>,
    pub sound: Mutex<Sound>,
}
fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the call window says about the path: "lan", "internet" or "relay".
pub fn path_words(path: &str) -> &'static str {
    match path {
        "lan" => "Connected over your Wi-Fi",
        "relay" => "Connected through a relay",
        _ => "Connected over the internet",
    }
}

impl Engine {
    pub fn new(peers: Arc<Peers>, ui: Ui) -> Arc<Self> {
        Arc::new(Self { peers, ui, sink: Mutex::new(None), live: Arc::new(Mutex::new(HashMap::new())), fan: Default::default(), snd: Default::default(),
            next_leg: AtomicU32::new(1), sfu: Mutex::new(None), sfu_gen: AtomicU64::new(1), net: Mutex::new(rtc::NetCfg { ports: (47200, 47299), ..Default::default() }), sound: Mutex::new(Sound::None) })
    }
    pub fn set_sink(&self, s: Option<Sink>) {
        *lock(&self.sink) = s;
    }
    /// Follows the call's signaling. Call for every event from `Peers::events`.
    pub fn on_event(self: &Arc<Self>, v: &Value) {
        let room = v["room"].as_str().and_then(room_from);
        match (v["t"].as_str().unwrap_or(""), room) {
            // Caller: the other side picked up, so make the offer.
            ("vcall.accepted", Some(room)) => {
                if let Err(e) = self.start(room).and_then(|_| self.offer(&room)) {
                    self.fail(&room, &e);
                }
            }
            // Callee: the offer arrived after we accepted (or, in a group call, the leg was taken
            // at once because the other person is in the room).
            ("vcall.offer", Some(room)) => {
                let sdp = v["sdp"].as_str().unwrap_or("").to_string();
                let r = self.start(room).and_then(|_| self.ask(&room, |tx| rtc::Cmd::Answer(sdp, tx)));
                match r.and_then(|answer| self.peers.send_sdp(&room, &answer).map_err(|e| e.to_string())) {
                    Ok(()) => {}
                    Err(e) => self.fail(&room, &e),
                }
            }
            ("vcall.answer", Some(room)) => {
                let sdp = v["sdp"].as_str().unwrap_or("").to_string();
                if let Err(e) = self.ask(&room, |tx| rtc::Cmd::Remote(sdp, tx)) {
                    self.fail(&room, &e);
                }
            }
            ("vcall.ended", Some(room)) => self.stop(&room),
            ("vconf", _) => self.conf_changed(&v["state"]),
            ("vcall.view", Some(room)) => {
                let on = v["cam"] != false;
                if let Some(l) = lock(&self.live).get_mut(&room) {
                    l.cam_paused = !on;
                    // Resuming needs a keyframe there.
                    if on { (self.ui)(json!({"t":"vcall.keyframe","room":v["room"],"screen":false,"leg":l.leg})); }
                }
            }
            _ => {}
        }
    }
    fn fail(&self, room: &Room, why: &str) {
        eprintln!("video: the call could not start: {why}");
        (self.ui)(json!({"t":"vcall.problem","room":b64(room),"words":"The call could not connect."}));
        self.peers.hangup(room);
        self.stop(room);
    }
    fn offer(&self, room: &Room) -> Result<(), String> {
        let sdp = self.ask(room, rtc::Cmd::Offer)?;
        self.peers.send_sdp(room, &sdp).map_err(|e| e.to_string())
    }
    fn ask<T>(&self, room: &Room, make: impl FnOnce(mpsc::Sender<Result<T, String>>) -> rtc::Cmd) -> Result<T, String> {
        let (tx, rx) = mpsc::channel();
        {
            let l = lock(&self.live);
            let live = l.get(room).ok_or("the call is over")?;
            live.net.tx.send(make(tx)).map_err(|_| "the call is over")?;
        }
        rx.recv_timeout(Duration::from_secs(3)).map_err(|_| "the network side did not answer".to_string())?
    }
    /// Starts a leg's network side if it is not running yet.
    fn start(self: &Arc<Self>, room: Room) -> Result<(), String> {
        let mut l = lock(&self.live);
        if l.contains_key(&room) {
            return Ok(());
        }
        let (tx, rx) = mpsc::channel();
        let cfg = lock(&self.net).clone();
        let net = rtc::start(&cfg, tx)?;
        let leg = self.next_leg.fetch_add(1, Ordering::Relaxed);
        l.insert(room, Live { leg, net, started: Instant::now(), first_media: None, up: false, cam_paused: false });
        drop(l);
        (self.ui)(json!({"t":"vcall.leg.id","room":b64(&room),"leg":leg}));
        let me = self.clone();
        std::thread::Builder::new().name("tl-video-ev".into()).spawn(move || me.pump(room, leg, rx)).map_err(|e| e.to_string())?;
        Ok(())
    }
    /// What a leg's network side reports, until it closes.
    fn pump(self: Arc<Self>, room: Room, leg: u32, rx: mpsc::Receiver<rtc::Ev>) {
        let r = b64(&room);
        let mut path = String::new();
        let mut up = false;
        // Since when the connection is gone; the leg ends after 30 seconds of that.
        let mut lost: Option<Instant> = None;
        while let Ok(ev) = rx.recv() {
            match ev {
                rtc::Ev::Connected(p) => {
                    if !up {
                        up = true;
                        self.peers.media_up(&room);
                        self.leg_up(&room, leg);
                        let ms = lock(&self.live).get(&room).map(|l| l.started.elapsed().as_millis() as u64).unwrap_or(0);
                        eprintln!("video: connected in {ms} ms");
                        (self.ui)(json!({"t":"vcall.media","room":r,"connectMs":ms,"leg":leg}));
                    }
                    if !p.is_empty() && p != path {
                        path = p;
                        (self.ui)(json!({"t":"vcall.path","room":r,"path":path,"words":path_words(&path)}));
                    }
                }
                rtc::Ev::Video { data, key, ts90, screen, .. } => {
                    self.first(&room);
                    if let Some(s) = lock(&self.sink).clone() {
                        let mut f = Vec::with_capacity(data.len() + 13);
                        f.push(key as u8 | (screen as u8) << 1);
                        f.extend_from_slice(&leg.to_be_bytes());
                        f.extend_from_slice(&ts90.to_be_bytes());
                        f.extend_from_slice(&data);
                        s(f);
                    }
                }
                rtc::Ev::Audio { data, ts48, .. } => {
                    self.first(&room);
                    let s = lock(&self.snd);
                    if let Some(a) = &s.audio { a.received(leg, ts48, data); } else if let Some(t) = &s.tone { t.received(leg, ts48, data); }
                }
                rtc::Ev::KeyframeWanted(screen) => (self.ui)(json!({"t":"vcall.keyframe","room":r,"screen":screen,"leg":leg})),
                rtc::Ev::Bitrate(b) => (self.ui)(json!({"t":"vcall.bitrate","room":r,"bps":b,"leg":leg})),
                rtc::Ev::Stats(mut s) => {
                    if lost.is_some_and(|t| t.elapsed() > Duration::from_secs(30)) {
                        eprintln!("video: no connection for 30 seconds, ending the call");
                        (self.ui)(json!({"t":"vcall.problem","room":r,"words":"The connection was lost."}));
                        self.peers.hangup(&room);
                        self.stop(&room);
                        continue;
                    }
                    if let Some(a) = &lock(&self.snd).audio {
                        s["jitterMs"] = json!(a.jitter_ms.load(Ordering::Relaxed));
                        s["audioLost"] = json!(a.lost.load(Ordering::Relaxed));
                    }
                    if let Some(t) = &lock(&self.snd).tone { s["toneDelayMs"] = json!(t.delay_ms()); }
                    if let Some(live) = lock(&self.live).get(&room) {
                        s["firstMediaMs"] = json!(live.first_media.map(|d| d.as_millis() as u64));
                    }
                    s["t"] = json!("vcall.stats");
                    s["room"] = json!(r);
                    s["leg"] = json!(leg);
                    (self.ui)(s);
                }
                rtc::Ev::Note(w) => (self.ui)(json!({"t":"vcall.note","room":r,"words":w})),
                rtc::Ev::State(s) => {
                    match s.as_str() {
                        "disconnected" | "reconnecting" => { lost.get_or_insert_with(Instant::now); }
                        "connected" | "completed" => lost = None,
                        _ => {}
                    }
                    let words = match s.as_str() {
                        "checking" => "Connecting…",
                        "reconnecting" | "disconnected" => "Reconnecting…",
                        _ => continue,
                    };
                    (self.ui)(json!({"t":"vcall.net","room":r,"words":words}));
                }
                rtc::Ev::Closed(why) => {
                    let ours = lock(&self.live).get(&room).is_some_and(|l| l.leg == leg);
                    if ours && why != "stopped" {
                        eprintln!("video: the call's network side closed: {why}");
                        self.peers.hangup(&room);
                        self.stop(&room);
                    }
                    break;
                }
            }
        }
    }
    fn first(&self, room: &Room) {
        if let Some(l) = lock(&self.live).get_mut(room) {
            if l.first_media.is_none() {
                l.first_media = Some(l.started.elapsed());
            }
        }
    }
    /// A leg connected: it gets our sound from now on (the sound starts with the first leg).
    fn leg_up(&self, room: &Room, leg: u32) {
        let tx = {
            let mut l = lock(&self.live);
            let Some(live) = l.get_mut(room) else { return };
            live.up = true;
            live.net.tx.clone()
        };
        // Through a group-call server, the legs carry only the call's messages.
        if lock(&self.sfu).as_ref().is_some_and(|s| s.up) { return }
        lock(&self.fan).push((leg, tx));
        self.ensure_sound(room);
    }
    fn ensure_sound(&self, room: &Room) {
        let sound = lock(&self.sound).clone();
        let mut s = lock(&self.snd);
        if s.audio.is_some() || s.tone.is_some() { return }
        match sound {
            Sound::Real(o) => match audio::start(&o, self.fan.clone()) {
                Ok(a) => {
                    eprintln!("{}", a.label);
                    s.audio = Some(a);
                }
                Err(e) => {
                    eprintln!("video: no sound: {e}");
                    (self.ui)(json!({"t":"vcall.problem","room":b64(room),"words":format!("No sound on this computer: {e}")}));
                }
            },
            Sound::Synthetic => s.tone = Some(audio::Tone::start(self.fan.clone())),
            Sound::None => {}
        }
    }
    /// Ends one leg; the sound stops with the last one.
    pub fn stop(&self, room: &Room) {
        let (old, empty) = {
            let mut l = lock(&self.live);
            let old = l.remove(room);
            (old, l.is_empty())
        };
        if let Some(o) = &old {
            lock(&self.fan).retain(|(leg, _)| *leg != o.leg);
            let s = lock(&self.snd);
            if let Some(a) = &s.audio { a.forget(o.leg); a.gains.lock().unwrap_or_else(|e| e.into_inner()).remove(&o.leg); }
        }
        drop(old); // stops that leg's network thread
        if empty && lock(&self.sfu).is_none() {
            let s = std::mem::take(&mut *lock(&self.snd));
            drop(s); // stops the microphone and the speaker
        }
    }
    /// The callee pressed Answer: start listening before the offer arrives.
    pub fn accept(self: &Arc<Self>, room: Room, audio_only: bool) -> Result<(), String> {
        self.start(room)?;
        if self.peers.accept(&room, audio_only) { Ok(()) } else { self.stop(&room); Err("The call is no longer there.".into()) }
    }
    /// One encoded frame from the webview's camera or screen encoder: to every leg that is up.
    pub fn frame(&self, data: Vec<u8>, ts_us: u64, screen: bool) {
        if let Some(s) = lock(&self.sfu).as_ref().filter(|s| s.up) {
            let _ = s.net.tx.send(rtc::Cmd::Video { data, ts_us, screen });
            return;
        }
        let l = lock(&self.live);
        for live in l.values().filter(|l| l.up && (screen || !l.cam_paused)) {
            let _ = live.net.tx.send(rtc::Cmd::Video { data: data.clone(), ts_us, screen });
        }
    }
    /// Ask for a keyframe from one leg (`leg`), or from all.
    pub fn want_keyframe(&self, screen: bool, leg: Option<u32>) {
        if let Some(s) = lock(&self.sfu).as_ref() {
            for (seat, l) in &s.seat_legs {
                if leg.is_none_or(|x| x == *l) { let _ = s.net.tx.send(rtc::Cmd::WantKeyframeFrom { seat: *seat, screen }); }
            }
        }
        for live in lock(&self.live).values().filter(|l| leg.is_none_or(|x| x == l.leg)) {
            let _ = live.net.tx.send(rtc::Cmd::WantKeyframe(screen));
        }
    }
    pub fn mute(&self, on: bool) {
        let s = lock(&self.snd);
        if let Some(a) = &s.audio { a.muted.store(on, Ordering::Relaxed); }
        if let Some(t) = &s.tone { t.muted.store(on, Ordering::Relaxed); }
    }
    /// The volume of one person on this computer only (0 mutes them here, 1 is normal, up to 2).
    pub fn set_volume(&self, leg: u32, gain: f32) {
        if let Some(a) = &lock(&self.snd).audio {
            a.gains.lock().unwrap_or_else(|e| e.into_inner()).insert(leg, gain.clamp(0.0, 2.0));
        }
    }
    /// How loud each person is now (dBFS by leg), for the active speaker.
    pub fn levels(&self) -> HashMap<u32, f32> {
        lock(&self.snd).audio.as_ref().map(|a| a.levels.lock().unwrap_or_else(|e| e.into_inner()).clone()).unwrap_or_default()
    }
    pub fn mic_db(&self) -> Option<f32> {
        lock(&self.snd).audio.as_ref().map(|a| audio::level_db(&a.mic_level))
    }
    /// The microphone or speaker was changed during the call: open the new ones.
    pub fn sound_again(&self) {
        let (muted, gains) = {
            let mut s = lock(&self.snd);
            let m = s.audio.as_ref().map(|a| (a.muted.load(Ordering::Relaxed), a.gains.lock().unwrap_or_else(|e| e.into_inner()).clone()));
            drop(s.audio.take());
            m.unzip()
        };
        let Some(room) = lock(&self.live).keys().next().copied() else { return };
        self.ensure_sound(&room);
        if let Some(a) = &lock(&self.snd).audio {
            if let Some(m) = muted { a.muted.store(m, Ordering::Relaxed); }
            if let Some(g) = gains { *a.gains.lock().unwrap_or_else(|e| e.into_inner()) = g; }
        }
    }
    // ---- group calls through a group-call server ----

    /// The room changed: join or leave the server, take the room's new key, follow the seats.
    fn conf_changed(self: &Arc<Self>, st: &Value) {
        if st.is_null() || st["mode"] != "sfu" || st["ended"] == true {
            self.sfu_stop();
            return;
        }
        if st["sfuReady"] == true && lock(&self.sfu).is_none() {
            if let Err(e) = self.sfu_start() {
                eprintln!("video: the group-call server could not be used: {e}");
                (self.ui)(json!({"t":"vconf.note","words":format!("The group-call server could not be used: {e}")}));
            }
        }
        self.sfu_key();
        // Who sits where: each seated person is a "leg" for the window ("s:" and their key).
        let seats: HashMap<u32, String> = st["seats"].as_object().map(|m| m.iter().filter_map(|(f, n)| Some((n.as_u64()? as u32, f.clone()))).collect()).unwrap_or_default();
        let mut news = vec![];
        let mut gone = vec![];
        if let Some(s) = lock(&self.sfu).as_mut() {
            for (seat, fp) in &seats {
                if s.seat_fp.get(seat) != Some(fp) {
                    if let Some(old) = s.seat_legs.remove(seat) { gone.push(old); }
                    let leg = self.next_leg.fetch_add(1, Ordering::Relaxed);
                    s.seat_legs.insert(*seat, leg);
                    s.seat_fp.insert(*seat, fp.clone());
                    news.push((fp.clone(), leg));
                }
            }
            let left: Vec<u32> = s.seat_fp.keys().filter(|k| !seats.contains_key(k)).copied().collect();
            for k in left {
                s.seat_fp.remove(&k);
                if let Some(old) = s.seat_legs.remove(&k) { gone.push(old); s.shown.remove(&old); }
            }
        }
        let snd = lock(&self.snd);
        for leg in gone { if let Some(a) = &snd.audio { a.forget(leg); } }
        drop(snd);
        for (fp, leg) in news { (self.ui)(json!({"t":"vcall.leg.id","room":format!("s:{fp}"),"leg":leg})); }
    }
    /// The room's current media key, for the frames' end-to-end encryption.
    fn sfu_key(&self) {
        let Some((id, epoch, key)) = self.peers.conf_key() else { return };
        let crypt = {
            let g = lock(&self.sfu);
            match g.as_ref() { Some(s) if s.epoch != Some(epoch) => s.crypt.clone(), _ => return }
        };
        let k = sframe::frame_key(&key, &id, epoch);
        crypt.write().unwrap_or_else(|e| e.into_inner()).set_key(epoch, &k);
        if let Some(s) = lock(&self.sfu).as_mut() { s.epoch = Some(epoch); }
    }
    fn sfu_start(self: &Arc<Self>) -> Result<(), String> {
        // Called from the app's command threads, which have no Tokio runtime of their own (tests
        // run inside one): join through the app's runtime then.
        let handle = tokio::runtime::Handle::try_current().ok();
        let (tx, rx) = mpsc::channel();
        let cfg = lock(&self.net).clone();
        let net = rtc::start(&cfg, tx)?;
        let crypt = Arc::new(RwLock::new(FrameCrypt::new()));
        net.tx.send(rtc::Cmd::Crypt(crypt.clone())).map_err(|_| "the call is over")?;
        let (otx, orx) = mpsc::channel();
        net.tx.send(rtc::Cmd::SfuOffer(otx)).map_err(|_| "the call is over")?;
        let gen = self.sfu_gen.fetch_add(1, Ordering::Relaxed);
        let leg = self.next_leg.fetch_add(1, Ordering::Relaxed);
        let ntx = net.tx.clone();
        *lock(&self.sfu) = Some(SfuLive { gen, net, leg, up: false, crypt, epoch: None, seat_legs: HashMap::new(), seat_fp: HashMap::new(), shown: Default::default() });
        let me = self.clone();
        std::thread::Builder::new().name("tl-sfu-ev".into()).spawn(move || me.pump_sfu(gen, rx)).map_err(|e| e.to_string())?;
        let me = self.clone();
        std::thread::Builder::new().name("tl-sfu-join".into()).spawn(move || {
            let r = orx.recv_timeout(Duration::from_secs(3)).map_err(|_| "the network side did not answer".to_string()).and_then(|r| r)
                .and_then(|offer| match &handle {
                    Some(h) => h.block_on(me.peers.sfu_join(offer)),
                    None => tauri::async_runtime::block_on(me.peers.sfu_join(offer)),
                }.map_err(|e| e.to_string()))
                .and_then(|answer| {
                    let (t, r) = mpsc::channel();
                    ntx.send(rtc::Cmd::Remote(answer, t)).map_err(|_| "the call is over".to_string())?;
                    r.recv_timeout(Duration::from_secs(3)).map_err(|_| "the network side did not answer".to_string())?
                });
            if let Err(e) = r {
                eprintln!("video: could not join the group-call server: {e}");
                (me.ui)(json!({"t":"vconf.note","words":format!("Could not join the group-call server: {e}")}));
                if lock(&me.sfu).as_ref().is_some_and(|s| s.gen == gen) { me.sfu_stop(); }
            }
        }).map_err(|e| e.to_string())?;
        Ok(())
    }
    fn sfu_stop(&self) {
        let Some(old) = lock(&self.sfu).take() else { return };
        lock(&self.fan).retain(|(l, _)| *l != old.leg);
        {
            let s = lock(&self.snd);
            if let Some(a) = &s.audio { for l in old.seat_legs.values() { a.forget(*l); } }
        }
        drop(old);
        if lock(&self.live).is_empty() {
            let s = std::mem::take(&mut *lock(&self.snd));
            drop(s);
        } else {
            // Back to the legs (a call that left the server keeps going person to person).
            let legs: Vec<(u32, mpsc::Sender<rtc::Cmd>)> = lock(&self.live).values().filter(|l| l.up).map(|l| (l.leg, l.net.tx.clone())).collect();
            let mut f = lock(&self.fan);
            for (l, tx) in legs { if !f.iter().any(|(x, _)| *x == l) { f.push((l, tx)); } }
        }
    }
    fn pump_sfu(self: Arc<Self>, gen: u64, rx: mpsc::Receiver<rtc::Ev>) {
        let ours = |me: &Self| lock(&me.sfu).as_ref().is_some_and(|s| s.gen == gen);
        let conf = self.peers.conf_key().map(|k| k.0).unwrap_or_default();
        let r = b64(&conf);
        while let Ok(ev) = rx.recv() {
            if !ours(&self) { break }
            match ev {
                rtc::Ev::Connected(_) => {
                    let (leg, tx, first) = {
                        let mut g = lock(&self.sfu);
                        let Some(s) = g.as_mut() else { break };
                        let first = !s.up;
                        s.up = true;
                        (s.leg, s.net.tx.clone(), first)
                    };
                    if first {
                        eprintln!("video: connected to the group-call server");
                        // Media now goes only to the server.
                        let mut f = lock(&self.fan);
                        f.clear();
                        f.push((leg, tx));
                        drop(f);
                        self.ensure_sound(&conf);
                        (self.ui)(json!({"t":"vconf.sfu","state":"up","words":"Connected to the group-call server"}));
                    }
                }
                rtc::Ev::Video { data, key, ts90, screen, seat: Some(seat) } => {
                    let Some(leg) = self.seat_leg(seat) else { continue };
                    if let Some(sink) = lock(&self.sink).clone() {
                        let mut f = Vec::with_capacity(data.len() + 13);
                        f.push(key as u8 | (screen as u8) << 1);
                        f.extend_from_slice(&leg.to_be_bytes());
                        f.extend_from_slice(&ts90.to_be_bytes());
                        f.extend_from_slice(&data);
                        sink(f);
                    }
                }
                rtc::Ev::Audio { data, ts48, seat: Some(seat) } => {
                    let Some(leg) = self.seat_leg(seat) else { continue };
                    let s = lock(&self.snd);
                    if let Some(a) = &s.audio { a.received(leg, ts48, data); } else if let Some(t) = &s.tone { t.received(leg, ts48, data); }
                }
                rtc::Ev::KeyframeWanted(screen) => (self.ui)(json!({"t":"vcall.keyframe","room":r,"conf":true,"screen":screen,"leg":0})),
                rtc::Ev::Bitrate(b) => {
                    let leg = lock(&self.sfu).as_ref().map(|s| s.leg).unwrap_or(0);
                    (self.ui)(json!({"t":"vcall.bitrate","room":r,"conf":true,"bps":b,"leg":leg}));
                }
                rtc::Ev::Closed(why) => {
                    if why != "stopped" {
                        eprintln!("video: the group-call server connection closed: {why}");
                        (self.ui)(json!({"t":"vconf.note","words":"The connection to the group-call server was lost."}));
                        self.sfu_stop();
                    }
                    break;
                }
                _ => {}
            }
        }
    }
    /// The window's leg number for a seat; the first media from it tells the window it is connected.
    fn seat_leg(&self, seat: u32) -> Option<u32> {
        let (leg, fp, first) = {
            let mut g = lock(&self.sfu);
            let s = g.as_mut()?;
            let leg = *s.seat_legs.get(&seat)?;
            let first = s.shown.insert(leg);
            (leg, s.seat_fp.get(&seat).cloned().unwrap_or_default(), first)
        };
        if first { (self.ui)(json!({"t":"vcall.media","room":format!("s:{fp}"),"leg":leg,"connectMs":0})); }
        Some(leg)
    }
    /// Whether media goes through a group-call server now.
    #[cfg(test)]
    pub fn via_server(&self) -> bool {
        lock(&self.sfu).as_ref().is_some_and(|s| s.up)
    }
    #[cfg(test)]
    pub fn seat_legs(&self) -> HashMap<String, u32> {
        lock(&self.sfu).as_ref().map(|s| s.seat_legs.iter().filter_map(|(seat, l)| Some((s.seat_fp.get(seat)?.clone(), *l))).collect()).unwrap_or_default()
    }

    #[cfg(test)]
    pub fn in_call(&self) -> bool {
        !lock(&self.live).is_empty()
    }
    /// For tests: Opus packets the synthetic sound heard.
    #[cfg(test)]
    pub fn tone_heard(&self) -> u32 {
        lock(&self.snd).tone.as_ref().map(|t| t.heard.load(Ordering::Relaxed)).unwrap_or(0)
    }
    /// For tests: Opus packets heard from each leg.
    #[cfg(test)]
    pub fn tone_heard_from(&self) -> HashMap<u32, u32> {
        lock(&self.snd).tone.as_ref().map(|t| t.heard_from.lock().unwrap().clone()).unwrap_or_default()
    }
    #[cfg(test)]
    pub fn legs(&self) -> HashMap<Room, u32> {
        lock(&self.live).iter().map(|(r, l)| (*r, l.leg)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use tetherlink_core::hub::Hub;
    use tokio::{net::TcpListener, sync::broadcast::Receiver};

    struct Side {
        _dir: std::path::PathBuf,
        peers: Arc<Peers>,
        engine: Arc<Engine>,
        ui: mpsc::Receiver<Value>,
        frames: mpsc::Receiver<Vec<u8>>,
    }
    async fn side(name: &str) -> Side {
        let dir = std::env::temp_dir().join(format!("tl-vengine-{}-{name}-{}", std::process::id(), rand_tag()));
        std::fs::create_dir_all(&dir).unwrap();
        let peers = Peers::new(Hub::new(&dir, name).unwrap());
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        *peers.addrs.lock().unwrap() = vec![l.local_addr().unwrap().to_string()];
        tokio::spawn(peers.clone().run(l));
        let (ui_tx, ui) = mpsc::channel();
        let ui_tx = Mutex::new(ui_tx);
        let engine = Engine::new(peers.clone(), Arc::new(move |v| { let _ = lock(&ui_tx).send(v); }));
        *lock(&engine.sound) = Sound::Synthetic;
        lock(&engine.net).ports = (47280, 47299);
        let (f_tx, frames) = mpsc::channel();
        let f_tx = Mutex::new(f_tx);
        engine.set_sink(Some(Arc::new(move |f| { let _ = lock(&f_tx).send(f); })));
        // What the app does: every signaling event goes to the engine.
        let (mut ev, e2) = (peers.events(), engine.clone());
        tokio::spawn(async move { while let Ok(v) = ev.recv().await { e2.on_event(&v); } });
        Side { _dir: dir, peers, engine, ui, frames }
    }
    fn rand_tag() -> String {
        b64(&tetherlink_core::pairing::random32()[..6])
    }
    async fn until(rx: &mut Receiver<Value>, t: &str) -> Value {
        tokio::time::timeout(Duration::from_secs(10), async { loop { let v = rx.recv().await.unwrap(); if v["t"] == t { return v; } } })
            .await.unwrap_or_else(|_| panic!("no {t}"))
    }
    async fn ui_until(rx: &mpsc::Receiver<Value>, t: &str) -> Value {
        let end = Instant::now() + Duration::from_secs(10);
        while Instant::now() < end {
            while let Ok(v) = rx.try_recv() { if v["t"] == t { return v; } }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("no {t} for the screen")
    }
    async fn pair() -> (Side, Side) {
        let a = side("Laptop A").await;
        let b = side("Laptop B").await;
        let q = a.peers.open_pairing();
        assert_eq!(b.peers.pair_qr(&q).await.unwrap(), "Laptop A");
        (a, b)
    }
    /// Synthetic VP8-shaped frames (a test pattern's bytes, not a camera's).
    fn frame(n: u8, key: bool) -> Vec<u8> {
        let mut f = vec![if key { 0x10 } else { 0x11 }, 0, 0, 0x9d, 0x01, 0x2a, 0x40, 0x01, 0xf0, 0x00];
        f.extend(std::iter::repeat_n(n, 2500));
        f
    }

    #[tokio::test]
    async fn a_call_between_two_installs_carries_pictures_and_sound() {
        let (a, b) = pair().await;
        let (mut ea, mut eb) = (a.peers.events(), b.peers.events());
        let fp_b = b.peers.hub.identity.fingerprint();
        let t0 = Instant::now();
        let room = room_from(&a.peers.call(&fp_b, "video").await.unwrap()).unwrap();
        until(&mut eb, "vcall.incoming").await;
        b.engine.accept(room, false).unwrap();
        ui_until(&a.ui, "vcall.media").await;
        ui_until(&b.ui, "vcall.media").await;
        let setup = t0.elapsed();
        for n in 1..=30u8 {
            a.engine.frame(frame(n, n == 1), n as u64 * 33_333, false);
            b.engine.frame(frame(100 + n, n == 1), n as u64 * 33_333, false);
            tokio::time::sleep(Duration::from_millis(33)).await;
        }
        let got_b: Vec<Vec<u8>> = b.frames.try_iter().collect();
        let got_a: Vec<Vec<u8>> = a.frames.try_iter().collect();
        assert!(got_b.len() >= 20 && got_a.len() >= 20, "pictures both ways: {} and {}", got_b.len(), got_a.len());
        assert_eq!((got_b[0][0], got_b[0][24]), (1, 1), "the first picture is the keyframe, intact");
        assert!(a.engine.tone_heard() > 20 && b.engine.tone_heard() > 20, "sound both ways");
        eprintln!("call setup (ring answered at once, until media flows): {} ms", setup.as_millis());
        a.peers.hangup(&room);
        let end = until(&mut eb, "vcall.ended").await;
        assert_eq!(end["reason"], "hangup");
        until(&mut ea, "vcall.ended").await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!a.engine.in_call() && !b.engine.in_call(), "both sides let go of the network");
    }

    /// A shared screen (a synthetic pattern's frames, numbered) travels beside the camera on its own
    /// track, ends when the sharer stops, and a second share can start in the same call.
    #[tokio::test]
    async fn a_shared_screen_arrives_apart_from_the_camera_stops_and_starts_again() {
        let (a, b) = pair().await;
        let (mut ea, mut eb) = (a.peers.events(), b.peers.events());
        let fp_b = b.peers.hub.identity.fingerprint();
        let room = room_from(&a.peers.call(&fp_b, "video").await.unwrap()).unwrap();
        until(&mut eb, "vcall.incoming").await;
        b.engine.accept(room, false).unwrap();
        ui_until(&a.ui, "vcall.media").await;
        ui_until(&b.ui, "vcall.media").await;
        let flags = |f: &Vec<u8>| (f[0] & 1 == 1, f[0] & 2 == 2);
        // Asking first, as the window does while the system picker is open.
        assert!(a.peers.send_extra(&room, json!({"t":"video.share","state":"asking"})));
        assert_eq!(until(&mut eb, "vcall.share").await["state"], "asking");
        for round in 0..2u8 {
            assert!(a.peers.send_extra(&room, json!({"t":"video.share","state":"on","w":1280,"h":720})));
            assert_eq!(until(&mut eb, "vcall.share").await["state"], "on");
            let base = 50 * round;
            for n in 1..=20u8 {
                a.engine.frame(frame(n, n % 10 == 1), n as u64 * 66_666, false);
                a.engine.frame(frame(100 + base + n, n == 1), n as u64 * 66_666, true);
                tokio::time::sleep(Duration::from_millis(33)).await;
            }
            // Everything sent, including what the pacer still holds, until 400 ms pass with nothing.
            let mut got: Vec<Vec<u8>> = Vec::new();
            let mut quiet = Instant::now();
            while quiet.elapsed() < Duration::from_millis(400) {
                let more: Vec<Vec<u8>> = b.frames.try_iter().collect();
                if !more.is_empty() { quiet = Instant::now(); got.extend(more); }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            let screen: Vec<u8> = got.iter().filter(|f| flags(f).1).map(|f| f[24]).collect();
            let camera: Vec<u8> = got.iter().filter(|f| !flags(f).1).map(|f| f[24]).collect();
            assert!(screen.len() >= 15, "share {round}: screen frames arrived: {screen:?}");
            assert_eq!(screen[0], 101 + base, "share {round} starts with its first frame");
            assert!(flags(got.iter().find(|f| flags(f).1).unwrap()).0, "share {round} starts with a keyframe");
            assert!(screen.windows(2).all(|w| w[1] > w[0]), "in order: {screen:?}");
            assert!(camera.iter().all(|&n| n <= 20) && camera.len() >= 15, "the camera is separate: {camera:?}");
            // Stop: the window stops sending and says so; nothing more arrives on the screen track.
            assert!(a.peers.send_extra(&room, json!({"t":"video.share","state":"off"})));
            assert_eq!(until(&mut eb, "vcall.share").await["state"], "off");
            tokio::time::sleep(Duration::from_millis(300)).await;
            assert!(b.frames.try_iter().all(|f| !flags(&f).1), "no screen frames after the stop");
        }
        a.peers.hangup(&room);
        until(&mut ea, "vcall.ended").await;
    }

    /// Waits until `f` holds, polling.
    /// The tests that run many installs at once take turns, so they do not starve each other's
    /// media threads on a small machine.
    static HEAVY: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    async fn eventually(what: &str, f: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while Instant::now() < end {
            if f() { return }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("never: {what}");
    }
    fn conf_legs(s: &Side) -> HashMap<String, u32> {
        // fingerprint of the other person -> the number of our leg with them
        let st = s.peers.conf_state();
        let legs = s.engine.legs();
        st["legs"].as_object().map(|m| m.iter().filter_map(|(fp, r)| Some((fp.clone(), *legs.get(&room_from(r.as_str()?)?)?))).collect()).unwrap_or_default()
    }

    /// Acceptance test (Phase 4, loopback): four installs in one group call, a mesh of real str0m
    /// sessions on this computer. Every one sends numbered synthetic pictures and a test tone, and
    /// every one gets them from all three others, each on its own leg. One shares a synthetic
    /// screen; the others get it as a screen; after Stop no more screen frames come. The host then
    /// removes one: its legs end everywhere and it receives nothing more.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn four_in_a_group_call_get_everyones_media_and_a_removed_one_gets_nothing_more() {
        // A call that never completes fails the test instead of stalling the suite. (The 25-minute hang
        // seen once was a deadlock between two locks in vlink.rs, now fixed; a time limit cannot catch that.)
        tokio::time::timeout(Duration::from_secs(120), four_in_a_group_call()).await.expect("the group-of-four test took over 2 minutes");
    }
    async fn four_in_a_group_call() {
        let _turn = HEAVY.lock().await;
        let h = side("Host laptop").await;
        let mut others = vec![side("Laptop A").await, side("Laptop B").await, side("Laptop C").await];
        for o in &others {
            let q = h.peers.open_pairing();
            o.peers.pair_qr(&q).await.unwrap();
        }
        h.peers.conf_start(None).unwrap();
        for o in &mut others {
            let mut ev = o.peers.events();
            h.peers.conf_invite(&o.peers.hub.identity.fingerprint()).await.unwrap();
            let ring = until(&mut ev, "vcall.incoming").await;
            assert!(ring["conf"].is_object());
            o.engine.accept(room_from(ring["room"].as_str().unwrap()).unwrap(), false).unwrap();
        }
        let all: Vec<&Side> = std::iter::once(&h).chain(others.iter()).collect();
        for s in &all {
            eventually("every leg of the mesh connected", || conf_legs(s).len() == 3 && s.engine.legs().len() == 3).await;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        for s in &all { while s.frames.try_recv().is_ok() {} }
        // Pictures: install i sends frames carrying 10*i + n.
        for n in 1..=25u8 {
            for (i, s) in all.iter().enumerate() {
                s.engine.frame(frame(10 * (i as u8 + 1) + (n % 10), n == 1), n as u64 * 40_000, false);
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
        let fps: Vec<String> = all.iter().map(|s| b64(&s.peers.hub.identity.fingerprint())).collect();
        for (i, s) in all.iter().enumerate() {
            let got: Vec<Vec<u8>> = s.frames.try_iter().collect();
            let legs = conf_legs(s);
            for (j, fp) in fps.iter().enumerate().filter(|(j, _)| *j != i) {
                let leg = legs[fp];
                let from: Vec<u8> = got.iter().filter(|f| u32::from_be_bytes(f[1..5].try_into().unwrap()) == leg).map(|f| f[24]).collect();
                assert!(from.len() >= 15, "install {i} got {} pictures from install {j}", from.len());
                assert!(from.iter().all(|&x| x / 10 == j as u8 + 1), "each leg carries only its own person's pictures: {from:?}");
            }
            let heard = s.engine.tone_heard_from();
            assert_eq!(heard.len(), 3, "install {i} hears three people: {heard:?}");
            assert!(heard.values().all(|&n| n > 20), "install {i}: {heard:?}");
        }
        // A shares a synthetic screen: B, C and the host see it on A's leg, as a screen.
        let a = &others[0];
        assert!(a.peers.send_extra_all(json!({"t":"video.share","state":"on","w":1280,"h":720})));
        for n in 1..=15u8 {
            a.engine.frame(frame(200 + n, n == 1), n as u64 * 66_666, true);
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
        let afp = b64(&a.peers.hub.identity.fingerprint());
        for s in all.iter().filter(|s| !Arc::ptr_eq(&s.peers, &a.peers)) {
            let leg = conf_legs(s)[&afp];
            let screen: Vec<u8> = s.frames.try_iter().filter(|f| f[0] & 2 == 2 && u32::from_be_bytes(f[1..5].try_into().unwrap()) == leg).map(|f| f[24]).collect();
            assert!(screen.len() >= 10 && screen.iter().all(|&x| x > 200), "the share arrived as a screen from A: {screen:?}");
        }
        assert!(a.peers.send_extra_all(json!({"t":"video.share","state":"off"})));
        tokio::time::sleep(Duration::from_millis(300)).await;
        for s in &all { while s.frames.try_recv().is_ok() {} }
        tokio::time::sleep(Duration::from_millis(300)).await;
        for s in &all { assert!(s.frames.try_iter().all(|f| f[0] & 2 == 0), "no screen frames after Stop"); }
        // The host removes C.
        let c = &others[2];
        let cfp = c.peers.hub.identity.fingerprint();
        let epoch = h.peers.conf_key().unwrap().1;
        h.peers.conf_remove(&cfp).unwrap();
        eventually("C's legs all ended", || !c.engine.in_call()).await;
        for s in all.iter().take(3) {
            eventually("the others dropped their leg with C", || s.engine.legs().len() == 2 && conf_legs(s).len() == 2).await;
            // The new key follows the removal in a message of its own, so it can come a moment later.
            eventually("a new key for those still in", || s.peers.conf_key().map(|k| k.1) == Some(epoch + 1)).await;
        }
        assert!(c.peers.conf_key().is_none());
        while c.frames.try_recv().is_ok() {}
        for n in 1..=10u8 {
            for s in all.iter().take(3) { s.engine.frame(frame(n, n == 1), n as u64 * 40_000, false); }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(c.frames.try_iter().count(), 0, "the removed one receives no media");
        assert_eq!(c.engine.tone_heard(), 0, "and hears nothing");
        h.peers.conf_end().unwrap();
        for s in all.iter().take(3) { eventually("everyone let go", || !s.engine.in_call()).await; }
    }

    /// A group-call server on this computer: the signaling server with `--sfu`, in process.
    async fn sfu_server(secret: &[u8]) -> (String, Arc<tetherlink_signal::sfu::Sfu>) {
        use tetherlink_core::signal::{Server, ServerOptions};
        let srv = Server::new(tetherlink_core::identity::Identity::generate().unwrap(), ServerOptions::default());
        let sfu = tetherlink_signal::sfu::Sfu::start("127.0.0.1:0", None, secret.to_vec()).unwrap();
        *srv.sfu.lock().unwrap() = Some(sfu.clone());
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("127.0.0.1:{}/{}", l.local_addr().unwrap().port(), b64(&srv.fingerprint()));
        tokio::spawn(srv.run(l));
        (url, sfu)
    }
    /// Sets up a group call of `n` installs hosted by the first, through a group-call server.
    async fn sfu_call(n: usize, secret: &[u8]) -> (Vec<Side>, Arc<tetherlink_signal::sfu::Sfu>) {
        let (url, sfu) = sfu_server(secret).await;
        let mut all = vec![side("Host laptop").await];
        for i in 1..n { all.push(side(&format!("Laptop {i}")).await); }
        for o in &all[1..] {
            let q = all[0].peers.open_pairing();
            o.peers.pair_qr(&q).await.unwrap();
        }
        let h = &all[0];
        h.peers.set_sfu(Some((url, secret.to_vec())));
        h.peers.conf_start(None).unwrap();
        // Straight to the server, before anyone joins: nobody sets up legs with anyone but the host.
        h.peers.conf_use_sfu().unwrap();
        for o in &all[1..] {
            let mut ev = o.peers.events();
            h.peers.conf_invite(&o.peers.hub.identity.fingerprint()).await.unwrap();
            let ring = until(&mut ev, "vcall.incoming").await;
            o.engine.accept(room_from(ring["room"].as_str().unwrap()).unwrap(), false).unwrap();
        }
        for s in &all {
            eventually("everyone is on the group-call server and sees everyone else", || s.engine.via_server() && s.engine.seat_legs().len() == n - 1).await;
        }
        (all, sfu)
    }
    /// Sends `rounds` numbered synthetic pictures from everyone in `who`; install i's carry 10*(i+1)+k.
    async fn send_round(all: &[&Side], rounds: u8) {
        for k in 1..=rounds {
            for (i, s) in all.iter().enumerate() {
                s.engine.frame(frame(10 * (i as u8 + 1) + (k % 10), k == 1), k as u64 * 40_000, false);
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        // Frames still queued on a busy machine arrive a little later.
        tokio::time::sleep(Duration::from_millis(1200)).await;
    }

    /// Acceptance test (Phase 4, group-call server): three installs through the SFU with frame
    /// encryption. Everyone gets everyone's pictures and sound on that person's seat. Every frame
    /// the server forwards is recorded there: none carries the picture in clear, none opens with
    /// another key, and they open with the room's key (so it is the real thing). The host removes
    /// one: the room gets a new key, the server drops them, and frames under the new key do not
    /// open with the key they had.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn three_through_the_group_call_server_and_the_server_cannot_read_the_frames() {
        let _turn = HEAVY.lock().await;
        let secret = b"CHANGE_ME-not-a-real-secret-only-for-tests";
        let (all, sfu) = sfu_call(3, secret).await;
        let (rec_tx, rec) = std::sync::mpsc::channel();
        *sfu.record.lock().unwrap() = Some(rec_tx);
        let sides: Vec<&Side> = all.iter().collect();
        for s in &sides { while s.frames.try_recv().is_ok() {} }
        send_round(&sides, 25).await;
        let fps: Vec<String> = sides.iter().map(|s| b64(&s.peers.hub.identity.fingerprint())).collect();
        for (i, s) in sides.iter().enumerate() {
            let got: Vec<Vec<u8>> = s.frames.try_iter().collect();
            let legs = s.engine.seat_legs();
            for (j, fp) in fps.iter().enumerate().filter(|(j, _)| *j != i) {
                let leg = legs[fp];
                let from: Vec<u8> = got.iter().filter(|f| u32::from_be_bytes(f[1..5].try_into().unwrap()) == leg).map(|f| f[24]).collect();
                assert!(from.len() >= 15, "install {i} got {} pictures from install {j}", from.len());
                assert!(from.iter().all(|&x| x / 10 == j as u8 + 1), "each seat carries only its own person's pictures: {from:?}");
            }
            let heard = s.engine.tone_heard_from();
            assert_eq!(heard.values().filter(|&&n| n > 20).count(), 2, "install {i} hears two people: {heard:?}");
        }
        // What the server saw.
        let seen: Vec<Vec<u8>> = rec.try_iter().collect();
        assert!(seen.len() >= 3 * 20, "the server forwarded {} pictures", seen.len());
        let (id, epoch, key) = all[0].peers.conf_key().unwrap();
        let mut right = FrameCrypt::new();
        right.set_key(epoch, &sframe::frame_key(&key, &id, epoch));
        let mut wrong = FrameCrypt::new();
        wrong.set_key(epoch, &sframe::frame_key(&[0x5a; 32], &id, epoch));
        let mut opened = 0;
        for f in &seen {
            // The picture's bytes (2500 copies of one number) never appear in clear.
            assert!(!f.windows(16).any(|w| w.iter().all(|&b| b == w[0]) && (11..=39).contains(&w[0])), "a frame on the server carries the picture in clear");
            assert!(wrong.decrypt(sframe::Kind::Video, f).is_none(), "a frame opens with a key that is not the room's");
            if let Some(p) = right.decrypt(sframe::Kind::Video, f) {
                assert_eq!(p.len(), 2510);
                opened += 1;
            }
        }
        assert_eq!(opened, seen.len(), "every frame opens with the room's key");
        // The host removes install 2.
        let gone = &all[2];
        let gone_fp = gone.peers.hub.identity.fingerprint();
        let old = right;
        all[0].peers.conf_remove(&gone_fp).unwrap();
        eventually("the removed one is out of the call", || gone.peers.conf_key().is_none()).await;
        for s in &sides[..2] {
            eventually("a new key and one other person left", || s.peers.conf_key().is_some_and(|k| k.1 == epoch + 1) && s.engine.seat_legs().len() == 1).await;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        while rec.try_recv().is_ok() {}
        for s in &sides { while s.frames.try_recv().is_ok() {} }
        send_round(&sides[..2], 15).await;
        let after: Vec<Vec<u8>> = rec.try_iter().collect();
        assert!(after.len() >= 2 * 10, "still forwarding for the two left: {}", after.len());
        assert!(after.iter().all(|f| old.decrypt(sframe::Kind::Video, f).is_none()), "the removed one's key opens nothing sent after the removal");
        assert!(after.iter().all(|f| *f.last().unwrap() == ((epoch + 1) % 256) as u8), "all under the new key");
        assert_eq!(gone.frames.try_iter().count(), 0, "the removed one receives nothing");
        for (i, s) in sides[..2].iter().enumerate() {
            let n = s.frames.try_iter().filter(|f| f[24] / 10 == (1 - i) as u8 + 1).count();
            assert!(n >= 10, "install {i} still gets the other's pictures: {n}");
        }
        all[0].peers.conf_end().unwrap();
    }

    /// The tested maximum (docs/LIMITS.md): eight installs, every seat of the server taken, all
    /// sending pictures and sound at once on this one computer; a ninth is refused by the room.
    /// Sixteen media sessions need the whole CPU, so scripts/test.sh runs this one on its own
    /// after the rest (`cargo test -p tetherlink -- --ignored eight_through`); next to the other
    /// tests the synthetic senders, which ignore the bandwidth estimate, fall behind.
    #[tokio::test(flavor = "multi_thread", worker_threads = 8)]
    #[ignore = "needs the whole CPU: scripts/test.sh runs it on its own"]
    async fn eight_through_the_group_call_server_is_the_most_and_a_ninth_is_refused() {
        let _turn = HEAVY.lock().await;
        let (all, sfu) = sfu_call(8, b"CHANGE_ME-not-a-real-secret-only-for-tests").await;
        let sides: Vec<&Side> = all.iter().collect();
        for s in &sides { while s.frames.try_recv().is_ok() {} }
        send_round(&sides, 25).await;
        let fps: Vec<String> = sides.iter().map(|s| b64(&s.peers.hub.identity.fingerprint())).collect();
        let mut least = usize::MAX;
        for (i, s) in sides.iter().enumerate() {
            let got: Vec<Vec<u8>> = s.frames.try_iter().collect();
            let legs = s.engine.seat_legs();
            for (j, fp) in fps.iter().enumerate().filter(|(j, _)| *j != i) {
                let from: Vec<u8> = got.iter().filter(|f| u32::from_be_bytes(f[1..5].try_into().unwrap()) == legs[fp]).map(|f| f[24]).collect();
                assert!(from.iter().all(|&x| x / 10 == j as u8 + 1));
                if from.len() < 25 {
                    let by_leg: std::collections::BTreeMap<u32, usize> = got.iter().fold(Default::default(), |mut m, f| { *m.entry(u32::from_be_bytes(f[1..5].try_into().unwrap())).or_default() += 1; m });
                    eprintln!("install {i} got {} of 25 from install {j} (its leg {}; frames by leg {by_leg:?})", from.len(), legs[fp]);
                }
                least = least.min(from.len());
            }
            // (A few packets may come on the leg to the host before the server takes over.)
            let heard = s.engine.tone_heard_from().values().filter(|&&n| n > 20).count();
            assert_eq!(heard, 7, "install {i} hears seven people: {:?}", s.engine.tone_heard_from());
        }
        eprintln!("eight through the server: the fewest pictures any install got from any other was {least} of 25; {} forwarded",
            sfu.counters.frames.load(Ordering::Relaxed));
        // Alone it is usually 25 of 25; right after the other heavy tests the last picture of one
        // sender is sometimes still on its way when the count is taken.
        assert!(least >= 23, "at most two pictures missing from any person: {least} of 25");
        let ninth = side("Laptop 9").await;
        let q = all[0].peers.open_pairing();
        ninth.peers.pair_qr(&q).await.unwrap();
        let e = all[0].peers.conf_invite(&ninth.peers.hub.identity.fingerprint()).await.unwrap_err().to_string();
        assert!(e.contains("full"), "{e}");
        all[0].peers.conf_end().unwrap();
    }

    #[tokio::test]
    async fn a_changed_dtls_fingerprint_is_refused() {
        let (a, b) = pair().await;
        let (mut ea, mut eb) = (a.peers.events(), b.peers.events());
        let fp_b = b.peers.hub.identity.fingerprint();
        let room = room_from(&a.peers.call(&fp_b, "video").await.unwrap()).unwrap();
        until(&mut eb, "vcall.incoming").await;
        b.peers.accept(&room, false);
        // A's engine offers on "vcall.accepted"; take that offer, then send it again with another fingerprint.
        until(&mut ea, "vcall.accepted").await;
        let offer_sent = until(&mut eb, "vcall.offer").await; // A's engine already sent a good one
        let good = offer_sent["sdp"].as_str().unwrap().to_string();
        let fake_fp = "a=fingerprint:sha-256 00:11:22:33:44:55:66:77:88:99:AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99:AA:BB:CC:DD:EE:FF";
        let bad: String = good.lines().map(|l| if l.starts_with("a=fingerprint:") { fake_fp } else { l }).collect::<Vec<_>>().join("\r\n") + "\r\n";
        assert_ne!(good, bad);
        // Signed for the real fingerprint, sent with the other one.
        a.peers.send_sdp_as(&room, &good, &bad).unwrap();
        let end = until(&mut eb, "vcall.ended").await;
        assert_eq!(end["reason"], "verify", "B refused the changed description and ended the call");
        assert_eq!(until(&mut ea, "vcall.ended").await["reason"], "verify");
    }

    /// Below the signaling: even if a changed fingerprint got through, DTLS would not connect.
    #[test]
    fn dtls_refuses_a_certificate_that_is_not_the_one_in_the_offer() {
        let (ea_tx, _ea) = mpsc::channel();
        let (eb_tx, eb) = mpsc::channel();
        let a = rtc::start(&rtc::NetCfg { ports: (47280, 47299), ..Default::default() }, ea_tx).unwrap();
        let c = rtc::start(&rtc::NetCfg { ports: (47280, 47299), ..Default::default() }, mpsc::channel().0).unwrap(); // someone else's certificate
        let b = rtc::start(&rtc::NetCfg { ports: (47280, 47299), ..Default::default() }, eb_tx).unwrap();
        let ask = |s: &rtc::Session, f: &dyn Fn(mpsc::Sender<Result<String, String>>) -> rtc::Cmd| { let (t, r) = mpsc::channel(); s.tx.send(f(t)).unwrap(); r.recv_timeout(Duration::from_secs(3)).unwrap() };
        let offer = ask(&a, &|t| rtc::Cmd::Offer(t)).unwrap();
        let other = ask(&c, &|t| rtc::Cmd::Offer(t)).unwrap();
        let fp_line = |s: &str| s.lines().find(|l| l.starts_with("a=fingerprint:")).unwrap().to_string();
        let swapped = offer.replace(&fp_line(&offer), &fp_line(&other));
        let answer = ask(&b, &|t| rtc::Cmd::Answer(swapped.clone(), t)).unwrap();
        let (t, r) = mpsc::channel();
        a.tx.send(rtc::Cmd::Remote(answer, t)).unwrap();
        r.recv_timeout(Duration::from_secs(3)).unwrap().unwrap();
        let end = Instant::now() + Duration::from_secs(4);
        while Instant::now() < end {
            if let Ok(rtc::Ev::Connected(_)) = eb.recv_timeout(Duration::from_millis(100)) {
                panic!("connected to a certificate the offer did not name");
            }
        }
    }
}
