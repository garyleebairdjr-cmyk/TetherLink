//! User settings. Defaults can come from the installer (/etc/tether-link/config.json on Linux).
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tetherlink_core::hub::DEFAULT_PORT;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub port: u16,
    pub wifi: bool,
    pub bluetooth: bool,
    /// system, light or dark
    pub theme: String,
    pub notify_messages: bool,
    pub notify_calls: bool,
    pub notify_apps: bool,
    /// Pop-ups from Tether Link on this computer at all (messages, calls, phone apps, video calls).
    /// Off: none, whatever the switches above say; the app's own window still shows everything.
    pub popups: bool,
    /// Desktop notifications stay visible, but this computer plays no sound for them.
    pub mute_sounds: bool,
    /// Show only who, not what, in desktop notifications.
    pub hide_content: bool,
    pub close_to_tray: bool,
    pub start_hidden: bool,
    /// For calls placed from this computer: speaker, phone or computer.
    pub call_audio: String,
    /// For incoming calls: ask (show every choice), computer, phone or speaker.
    pub answer_with: String,
    /// Empty means the system default.
    pub call_mic: String,
    pub call_speaker: String,
    /// Off when false. Otherwise `noise_level` says how much.
    pub noise_suppression: bool,
    /// low (WebRTC's suppressor) or high (that plus RNNoise).
    pub noise_level: String,
    /// Lower the microphone while the caller talks. Speakers only.
    pub mic_ducking: bool,
    /// Bring this end's voice to a steady level for the caller, after the echo gate.
    pub auto_gain: bool,
    /// Plays the caller this many milliseconds later, so the microphone can be lowered before their voice reaches it.
    pub call_delay_ms: u32,
    /// Microphone level for calls, found by the echo test; 0 leaves it alone.
    pub call_mic_volume: u32,
    /// off, normal or strong. Speakers only; headphones skip it.
    pub echo_reduce: String,
    /// Phone notifications this computer clears by itself.
    pub auto_dismiss: Vec<DismissRule>,
    /// Count how notifications are handled, to suggest auto-dismiss rules. Counts only, never content.
    pub learn_patterns: bool,
    // ---- video calls (docs/VIDEO_DESIGN.md) ----
    /// Where other Tether Link installs reach this computer for video calls. Never the phone's port.
    pub peer_port: u16,
    /// The UDP ports a call may use, inclusive. Keep it small to open in a firewall.
    pub ice_port_min: u16,
    pub ice_port_max: u16,
    /// The camera's name as the system shows it; empty is the first camera.
    pub video_camera: String,
    /// Turn the camera on when a video call starts.
    pub video_start_camera: bool,
    /// Largest picture this computer sends: 360, 540, 720 or 1080 lines.
    pub video_max_res: u32,
    /// Most camera pictures per second sent: 15, 24 or 30.
    pub video_max_fps: u32,
    /// Data saver: the camera at most 360p and 15 pictures a second and a few hundred kbit/s, a
    /// shared screen at 5 pictures a second. For metered or slow connections.
    pub video_data_saver: bool,
    /// Stop sending pictures (sound continues) while the connection is too slow for them.
    pub video_audio_fallback: bool,
    /// Encrypt each audio and video frame end to end as well as the call's own encryption.
    pub video_e2ee: bool,
    /// Note "unknown caller, ignored" in the system log when a stranger tries to call.
    pub log_unknown_callers: bool,
    /// Screen sharing: pictures per second (5 to 30).
    pub share_fps: u32,
    /// Screen sharing: largest picture sent, 720, 1080 or 1440 lines.
    pub share_max_res: u32,
    /// Screen sharing: show the mouse pointer in the shared picture.
    pub share_cursor: bool,
    // ---- video calls and the internet (empty by default: no server is used unless chosen) ----
    /// STUN servers, host or host:port. Each one learns this computer's public address and when
    /// calls start.
    pub stun_servers: Vec<String>,
    /// A TURN relay, host or host:port (UDP). Its user name and password are kept apart, in
    /// turn-credentials.json (mode 0600), never here, so they never reach a settings backup.
    pub turn_server: String,
    /// The self-hosted signaling server, HOST:PORT/FINGERPRINT as it prints at start.
    pub signal_server: String,
    /// An optional group-call server (tetherlink-signal --sfu), HOST:PORT/FINGERPRINT. Its secret
    /// is kept apart, in sfu-secret (mode 0600), never here.
    pub sfu_server: String,
    /// Video calls only on the local network: no STUN, TURN or signaling server is used, and
    /// contacts are only dialled at local addresses.
    pub lan_only: bool,
    /// Calls only through the TURN relay; the other side never learns this computer's address.
    pub relay_only: bool,
}

/// Clears matching phone notifications. The most specific rule wins: app and kind, then app, then kind.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DismissRule {
    /// One of [`crate::kinds::KINDS`]; empty means every kind from `pkg`.
    pub kind: String,
    /// Android package name; empty means every app.
    pub pkg: String,
    /// The app's name, for display.
    pub app: String,
    /// Minutes after the notification arrived. 0 is right away, -1 keeps it (an exception).
    pub after: i32,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            port: DEFAULT_PORT, wifi: true, bluetooth: false, theme: "system".into(), notify_messages: true,
            notify_calls: true, notify_apps: true, popups: true, mute_sounds: false, hide_content: false, close_to_tray: true, start_hidden: false,
            call_audio: "speaker".into(), call_mic: String::new(), call_speaker: String::new(), noise_suppression: true, call_mic_volume: 0,
            echo_reduce: "normal".into(), answer_with: "ask".into(), noise_level: "low".into(), mic_ducking: true, auto_gain: true, call_delay_ms: 40, auto_dismiss: vec![], learn_patterns: true,
            peer_port: tetherlink_core::vlink::DEFAULT_PEER_PORT, ice_port_min: 47200, ice_port_max: 47299, video_camera: String::new(),
            video_start_camera: true, video_max_res: 720, video_max_fps: 30, video_data_saver: false, video_audio_fallback: true, video_e2ee: true, log_unknown_callers: true,
            share_fps: 15, share_max_res: 1080, share_cursor: true,
            stun_servers: vec![], turn_server: String::new(), signal_server: String::new(), sfu_server: String::new(), lan_only: false, relay_only: false,
        }
    }
}

impl Config {
    /// off, low or high.
    pub fn noise(&self) -> &str {
        if self.noise_suppression { &self.noise_level } else { "off" }
    }
    pub fn check(&self) -> Result<(), String> {
        if self.port < 1024 {
            return Err("Choose a port between 1024 and 65535".into());
        }
        if !self.wifi && !self.bluetooth {
            return Err("Turn on Wi-Fi or Bluetooth so the phone can connect".into());
        }
        if !["speaker", "phone", "computer"].contains(&self.call_audio.as_str()) {
            return Err("Unknown call audio choice".into());
        }
        // Device names go to the sound system as arguments, so only plain names are allowed.
        if [&self.call_mic, &self.call_speaker].iter().any(|d| d.len() > 200 || !d.chars().all(|c| c.is_ascii_alphanumeric() || "._-:@+".contains(c))) {
            return Err("Unknown sound device".into());
        }
        if self.call_mic_volume > 150 {
            return Err("Microphone level out of range".into());
        }
        if !["off", "normal", "strong"].contains(&self.echo_reduce.as_str()) {
            return Err("Unknown echo reduction".into());
        }
        if !["ask", "computer", "phone", "speaker"].contains(&self.answer_with.as_str()) {
            return Err("Unknown answer choice".into());
        }
        if !["low", "high"].contains(&self.noise_level.as_str()) {
            return Err("Unknown noise suppression".into());
        }
        if self.call_delay_ms > 250 {
            return Err("Choose a delay up to 250 ms".into());
        }
        if !["system", "light", "dark"].contains(&self.theme.as_str()) {
            return Err("Unknown theme".into());
        }
        if self.peer_port < 1024 || self.peer_port == self.port {
            return Err("Choose a video call port between 1024 and 65535, not the phone's".into());
        }
        if self.ice_port_min < 1024 || self.ice_port_max < self.ice_port_min || self.ice_port_max - self.ice_port_min > 1000 {
            return Err("Choose a call port range above 1024, at most 1000 ports wide".into());
        }
        if self.video_camera.chars().count() > 200 || self.video_camera.chars().any(char::is_control) {
            return Err("Unknown camera".into());
        }
        if ![360, 540, 720, 1080].contains(&self.video_max_res) || ![720, 1080, 1440].contains(&self.share_max_res) {
            return Err("Unknown picture size".into());
        }
        if ![15, 24, 30].contains(&self.video_max_fps) {
            return Err("Choose 15, 24 or 30 camera pictures per second".into());
        }
        if !(5..=30).contains(&self.share_fps) {
            return Err("Choose 5 to 30 pictures per second for screen sharing".into());
        }
        let server_ok = |h: &str| h.len() <= 255 && !h.is_empty() && h.chars().all(|c| c.is_ascii_alphanumeric() || ".-:[]_".contains(c));
        let bare = |h: &str| h.trim().trim_start_matches("stun:").trim_start_matches("turn:").to_string();
        if self.stun_servers.len() > 5 || self.stun_servers.iter().any(|h| !server_ok(&bare(h))) {
            return Err("STUN servers: at most 5, each a host name or address with an optional :port".into());
        }
        if !self.turn_server.is_empty() && !server_ok(&bare(&self.turn_server)) {
            return Err("TURN server: a host name or address with an optional :port".into());
        }
        if !self.signal_server.is_empty() && tetherlink_core::signal::SignalUrl::parse(&self.signal_server).is_err() {
            return Err("Signaling server: paste the address the server printed, HOST:PORT/FINGERPRINT".into());
        }
        if !self.sfu_server.is_empty() && tetherlink_core::signal::SignalUrl::parse(&self.sfu_server).is_err() {
            return Err("Group-call server: paste the address the server printed, HOST:PORT/FINGERPRINT".into());
        }
        if self.relay_only && (self.turn_server.is_empty() || self.lan_only) {
            return Err("Calls only through a relay need a TURN server, and do not go with local network only".into());
        }
        if self.auto_dismiss.len() > 300 {
            return Err("Too many auto-dismiss rules".into());
        }
        let mut seen = std::collections::HashSet::new();
        for r in &self.auto_dismiss {
            if !r.kind.is_empty() && !crate::kinds::KINDS.iter().any(|k| k.0 == r.kind) {
                return Err("Unknown kind of notification".into());
            }
            if r.pkg.len() > 200 || !r.pkg.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_') || r.app.chars().count() > 100 {
                return Err("Unknown app".into());
            }
            if r.kind.is_empty() && r.pkg.is_empty() {
                return Err("A rule needs a kind or an app".into());
            }
            if !(-1..=10080).contains(&r.after) {
                return Err("Choose a time up to a week".into());
            }
            if !seen.insert((r.kind.as_str(), r.pkg.as_str())) {
                return Err("That rule is already there".into());
            }
        }
        Ok(())
    }
    /// Later layers win key by key; an unreadable or invalid layer is ignored.
    pub fn load(layers: &[PathBuf]) -> Self {
        let mut c = serde_json::to_value(Self::default()).unwrap_or_default();
        for p in layers {
            let Some(serde_json::Value::Object(o)) = std::fs::read(p).ok().and_then(|b| serde_json::from_slice(&b).ok()) else { continue };
            let mut next = c.clone();
            if let Some(m) = next.as_object_mut() {
                m.extend(o);
            }
            if serde_json::from_value::<Self>(next.clone()).is_ok_and(|x| x.check().is_ok()) {
                c = next;
            }
        }
        serde_json::from_value(c).unwrap_or_default()
    }
    pub fn layers(dir: &Path) -> Vec<PathBuf> {
        let mut v = vec![];
        if cfg!(target_os = "linux") {
            v.push("/etc/tether-link/config.json".into());
        }
        v.push(dir.join("config.json"));
        v
    }
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        let tmp = dir.join("config.json.new");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(tmp, dir.join("config.json"))
    }
}

/// Start at login. Linux only for now; elsewhere the setting is not offered.
pub mod autostart {
    use std::path::PathBuf;
    pub fn supported() -> bool {
        cfg!(target_os = "linux")
    }
    fn file() -> Option<PathBuf> {
        let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")))?;
        Some(base.join("autostart/tether-link.desktop"))
    }
    pub fn enabled() -> bool {
        supported() && file().is_some_and(|f| f.exists())
    }
    pub fn set(on: bool) -> Result<(), String> {
        if !supported() {
            return Err("Not available on this system yet".into());
        }
        let f = file().ok_or("no home folder")?;
        if !on {
            return if f.exists() { std::fs::remove_file(f).map_err(|e| e.to_string()) } else { Ok(()) };
        }
        let text = "[Desktop Entry]\nType=Application\nName=Tether Link\nExec=tetherlink --hidden\nIcon=tether-link\nX-GNOME-Autostart-enabled=true\n";
        f.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(&f, text)).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn layers_override_and_bad_ones_are_ignored() {
        let d = std::env::temp_dir().join(format!("tl-conf-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let w = |n: &str, s: &str| { let p = d.join(n); std::fs::write(&p, s).unwrap(); p };
        let sys = w("sys", r#"{"port": 50000, "wifi": true, "bluetooth": false}"#);
        let user = w("user", r#"{"theme": "dark"}"#);
        let c = Config::load(&[sys.clone(), user]);
        assert_eq!((c.port, c.bluetooth, c.theme.as_str(), c.notify_calls, c.mute_sounds, c.echo_reduce.as_str()), (50000, false, "dark", true, false, "normal"));
        assert!(Config::load(&[sys.clone(), w("quiet", r#"{"mute_sounds": true}"#)]).mute_sounds);
        assert_eq!(Config::load(&[sys.clone(), w("echo", r#"{"echo_reduce": "strong"}"#)]).echo_reduce, "strong");
        // Settings from before these existed keep working, with calls asking how to answer.
        let old = Config::load(&[sys.clone(), w("old", r#"{"noise_suppression": false, "call_audio": "computer"}"#)]);
        assert_eq!((old.answer_with.as_str(), old.noise(), old.mic_ducking, old.auto_gain, old.call_delay_ms), ("ask", "off", true, true, 40));
        let high = Config::load(&[sys.clone(), w("high", r#"{"noise_level": "high", "call_delay_ms": 250, "answer_with": "speaker"}"#)]);
        assert_eq!((high.noise(), high.call_delay_ms, high.answer_with.as_str()), ("high", 250, "speaker"));
        let rules = Config::load(&[sys.clone(), w("rules", r#"{"auto_dismiss": [{"kind": "promotions", "after": 0}, {"pkg": "com.shop", "app": "Shop", "after": -1}]}"#)]);
        assert_eq!(rules.auto_dismiss.len(), 2);
        assert!(rules.learn_patterns);
        for bad in [r#"{"auto_dismiss": [{"kind": "spam"}]}"#, r#"{"auto_dismiss": [{"after": 5}]}"#, r#"{"auto_dismiss": [{"kind": "news", "after": 99999}]}"#,
                    r#"{"auto_dismiss": [{"pkg": "a b", "after": 0}]}"#, r#"{"auto_dismiss": [{"kind": "news"}, {"kind": "news", "after": 5}]}"#] {
            assert!(Config::load(&[sys.clone(), w("bad", bad)]).auto_dismiss.is_empty(), "{bad}");
        }
        for bad in [r#"{"call_mic": "x mic; rm"}"#, r#"{"call_audio": "loud"}"#, r#"{"port": 80}"#, r#"{"port": 99999}"#, r#"{"wifi": false}"#, r#"{"echo_reduce": "max"}"#, r#"{"answer_with": "both"}"#, r#"{"noise_level": "max"}"#, r#"{"call_delay_ms": 251}"#, "junk", "[]"] {
            assert_eq!(Config::load(&[sys.clone(), w("bad", bad)]).port, 50000, "{bad}");
        }
        let v = Config::load(&[sys.clone(), w("video", r#"{"video_max_res": 1080, "video_camera": "Front Camera (2)", "ice_port_min": 50100, "ice_port_max": 50199}"#)]);
        assert_eq!((v.video_max_res, v.video_camera.as_str(), v.peer_port, v.video_e2ee, v.video_start_camera), (1080, "Front Camera (2)", 47111, true, true));
        assert_eq!((v.share_fps, v.share_max_res, v.share_cursor), (15, 1080, true));
        assert!(v.stun_servers.is_empty() && v.turn_server.is_empty() && v.signal_server.is_empty(), "no server unless chosen");
        let n = Config::load(&[sys.clone(), w("net", r#"{"stun_servers": ["stun.example.test", "198.51.100.7:3478"], "turn_server": "turn:turn.example.test:3478", "relay_only": true}"#)]);
        assert_eq!((n.stun_servers.len(), n.relay_only), (2, true));
        for bad in [r#"{"peer_port": 50000}"#, r#"{"peer_port": 22}"#, r#"{"video_max_res": 4320}"#, r#"{"ice_port_min": 47300, "ice_port_max": 47200}"#,
                    r#"{"ice_port_min": 2000, "ice_port_max": 9000}"#, r#"{"video_camera": "a\nb"}"#,
                    r#"{"share_fps": 60}"#, r#"{"share_fps": 2}"#, r#"{"share_max_res": 2160}"#,
                    r#"{"stun_servers": ["a b"]}"#, r#"{"turn_server": "turn.example.test; rm"}"#, r#"{"signal_server": "signal.example.test:47300"}"#,
                    r#"{"relay_only": true}"#] {
            assert_eq!(Config::load(&[sys.clone(), w("bad", bad)]).video_max_res, 720, "{bad}");
        }
        c.save(&d).unwrap();
        assert_eq!(Config::load(&[d.join("config.json")]), c);
        std::fs::remove_dir_all(d).unwrap();
    }
}
