# Video calls, conferences and screen sharing: design (Phase 0)

Status: **built through Phase 5, beta, not released**, on branch `feature/video-calls`. The status
sections just below say what was built and measured in each phase; sections 1 to 16 are the Phase 0
design they started from, kept as written where it still holds. What is out of scope is in
section 17. The experiments behind the Phase 0 claims are in `spikes/` (throwaway, synthetic media
only). Where a statement is reasoned rather than measured, it says so.


## Phase 1 status (what was built)

Built and tested on Linux and the JVM; see docs/TESTING.md §7 for what was run and what was not.

- Contacts: `core/src/vlink.rs` and `android/protocol/.../PeerLink.kt`, same messages
  (docs/PROTOCOL.md, "Video-call contacts"). The mDNS service is `_tetherlink-peer._tcp`,
  announced only while Add contact is open. `contacts_v` also keeps each contact's last addresses
  (`addrs`). The local call-setup event is `vcall.progress`; `vcall.state` is the other side's
  camera and microphone.
- Linux engine: `desktop/src-tauri/src/video/` — `rtc.rs` (str0m, one UDP port per call from
  47200–47299, host candidates, no trickle), `audio.rs` (PipeWire echo canceller, RNNoise and the
  level control from `voice.rs`, Opus 16 kHz 20 ms with in-band FEC, a jitter buffer of 40 ms that
  conceals a lost packet and drops the oldest past 200 ms), `engine.rs` (follows the signaling),
  `cmds.rs` (window commands; video frames as raw IPC bytes, no JSON). The camera is captured,
  drawn on a canvas and encoded to VP8 by WebCodecs in the window; received frames are decoded
  there. The window may use the camera, never the microphone.
- Windows and macOS: `browserMedia()` in `desktop/src/video.svelte.js`, the window's
  RTCPeerConnection; descriptions still go through `vc_sdp` and are bound. Not compiled or run.
- Android: `CallEngine.kt` (libwebrtc 150.7871.09, hardware echo canceller, front camera at
  720p30), `Video.kt` (listener, contacts, ringing), `VideoActivity.kt`, `VideoCallActivity.kt`,
  `VideoCallService.kt` (foreground, camera and microphone). Compiled, not run on a phone.
- Two copies on one computer: `TETHERLINK_INSTANCE`, `TETHERLINK_PEER_PORT`,
  `TETHERLINK_FAKE_MEDIA` (replaces the `--instance` options planned in §15).
- Not done in Phase 1: per-frame end-to-end encryption (DTLS-SRTP bound to the identities already
  makes two-party calls end to end; the setting is kept for group calls), STUN/TURN, simulcast,
  screen sharing (done in Phase 2, below).

## Phase 2 status (screen sharing)

Every call carries three media lines, in this order: sound, camera, screen. The screen line sends
nothing until a share starts, so starting and stopping a share needs no new offer. The side that
answers learns which video line is the screen from the offer (the second `m=video`). Share states
travel as `video.share` (`asking`, `on`, `cancelled`, `off`, `paused`); see docs/PROTOCOL.md.

- Linux: `getDisplayMedia` in the window, so the system picker (the portal on Wayland) always
  chooses; WebKit's display-capture request is allowed only right after the Share button asked
  for it (`vc_share_asking`). The picture is scaled to the resolution cap, encoded to VP8 by
  WebCodecs at the share frame rate and sent on the screen line. While sharing: a red "You are
  sharing" bar in the call window, a small always-on-top bar window, a tray item and a persistent
  notification, each with Stop sharing. Settings → Screen sharing: 5/10/15/30 fps (15 by
  default), 720p/1080p/1440p (1080p by default), show the pointer.
- Android: MediaProjection only after the system consent sheet; the foreground service adds the
  `mediaProjection` type only after consent and drops it after Stop. `ScreenCapturerAndroid` at
  15 fps, the phone's own size capped at 1080 lines, "maintain resolution". The notification has
  Stop sharing. A ringing or answered phone call stops the share (state `paused`), so the phone's
  call screen is never shared. Rotation changes the capture size. Video only: no system sound.
  The frame rate and the cap are fixed on the phone (no setting yet).
- Viewing: phone, pinch-zoom up to 5×, pan, double-tap, Fit to screen, Fit to width, Stop
  viewing; desktop, a letterboxed tile that follows the picture's shape, Stop viewing and View.
  A stopped share shows "<name> stopped sharing" and the last picture is cleared.
- Remote control of a shared screen is **not** part of this; it stays a possible later phase
  (§12), with no code and no settings.
- What was run and what was not: docs/TESTING.md §8.

## Phase 3 status (calls across the internet, no cloud account)

- Same network first: Add contact > Nearby finds devices by mDNS under a random name, announced
  only while Add contact is open; calls go directly and say "Connected over your Wi-Fi".
- Across the internet, only with servers the user sets (all empty by default): STUN and a TURN
  relay (UDP, long-term credentials) on both platforms. The desktop has its own small STUN/TURN
  client (`video/turn.rs`) feeding str0m; Android passes them to libwebrtc. "Calls only through
  the relay" uses relay candidates only. The call screen says "over your Wi-Fi", "over the
  internet" or "through a relay", from the selected candidate pair.
- An optional signaling server, `tools/tetherlink-signal` (about 400 lines with its core module,
  one static binary of 3.5 MB, a Dockerfile): it passes only the signed, encrypted `vc.*` setup
  messages between connected identities, with rate limits, a 64 KiB cap, room expiry and no
  addresses in its output; no disk state unless told to keep its key. Clients dial known
  addresses first and fall back to it. Protocol: docs/PROTOCOL.md.
- Settings: computer, Settings > Connection > Video calls and the internet; phone, Video calls >
  Video calls and the internet. STUN, TURN with user name and password, the signaling server, the
  UDP port range (computer only), local network only, relay only; Test buttons; public STUN only
  by an explicit choice that names the operators. TURN logins are 0600 files outside backups.
- Who can see what: docs/VIDEO_PRIVACY.md (supersedes the table in §13 for two-person calls).
  Running the servers: docs/VIDEO_SELFHOST.md. What was run: docs/TESTING.md §9.
- Not done: ICE restart on a network change; TURN over TCP/TLS; time-limited TURN credentials;
  opening firewall ports for calls (proposed, not applied).

## Phase 4 status (group calls)

- **Mesh, up to 4** (`core/src/conf.rs`, `Conf.kt`): a group call is a set of ordinary 1:1 legs,
  one per pair, each with its own handshake and DTLS binding; the room (roster with certificates,
  key, lock, waiting room, invites) is kept by the host, and only the host's messages change it,
  checked by every receiver. The member who joined later dials; members who are not contacts
  reach each other through the host (`conf.fwd`), still end to end. Warning with the upload cost
  past 3; a fifth is refused.
- **Invites**: one tap for paired contacts (it rings like a call); links and QR codes for anyone
  (fragment only: room, invite id and secret, host key, expiry, signaling server, host addresses,
  tag). Guests knock with an AEAD message under the invite's key, wait in the waiting room (on by
  default), appear as "guest". The host lets in or refuses, removes anyone (a new key; the
  removed cannot knock again), locks, ends for all, mutes all, revokes links.
- **Desktop engine**: one str0m session per leg, one microphone and speaker for the whole call
  (a jitter buffer and decoder per person, per-person volume on this computer only), every frame
  to the window tagged with its leg. **Window**: adaptive grid, active speaker (loudest level),
  speaker view, pin, full-screen share, raise hand, chat (not stored unless saved), people panel
  with the host's controls, join and leave chimes (can be turned off), keyboard M, V, S, H.
- **Android**: one PeerConnection per leg sharing the local camera, microphone and screen tracks;
  a grid of at most 2 × 2 or a stage with a strip; tiles off the screen ask the sender to pause
  their camera (`video.view`, which the desktop honours too); the share tile takes the stage when
  space is short; the foreground service adds `mediaProjection` while sharing.
- **Group-call server** (`tetherlink-signal --sfu`, `tools/tetherlink-signal/src/sfu.rs`, about 300
  lines on str0m): the recommendation in §8, built. One UDP port, ICE-lite, a fixed offer layout
  of 8 seats so nothing is renegotiated, frame forwarding with keyframe requests passed to the
  sender. Join tokens are made by the host from the server's secret (Settings, a 0600 file) for
  each member's own key, valid 10 minutes; the host can kick. **Frame encryption**
  (`core/src/sframe.rs`): LiveKit's frame layout and key derivation (PBKDF2 with
  "LKFrameEncryptionKey"), so libwebrtc's FrameCryptor could interoperate later; key per call and
  epoch, replaced on leave or remove; nothing is sent before a key is known. In server mode
  members keep only their leg to the host, which passes chat, hands and share notices on.
- **Not done** (at the end of Phase 4; Android joins server calls since Phase 5): Windows and macOS group calls; simulcast
  (everyone gets the sender's one quality, so the slowest link limits nobody but itself, but a
  slow receiver gets frames it cannot keep up with); a `tetherlink://` link handler; handing the
  host role over.
- Tests and what was run: docs/TESTING.md §10. Who learns what: docs/VIDEO_PRIVACY.md.

## Phase 5 status (quality, latency, Call details, tests)

- **Adapting to the connection.** One-to-one and mesh calls: the network side's congestion
  control (str0m on the computer, libwebrtc's on the phone) gives an estimate; the same rules on
  both (`desktop/src/adapt.js`, `Quality.kt`) take sound off it first, cap the camera at the
  Settings' largest picture and pictures per second, apply data saver, and pause the camera
  (sound continues, the other side is told) when too little is left, trying again every 20 s.
  A shared screen keeps its size and sends fewer pictures a second first. Phone: libwebrtc's
  default encoder factory, hardware first with software fallback (only software was seen: the
  emulator has no hardware encoder), sound with high network priority.
- **Not done: simulcast or SVC through the group-call server.** Each sender sends one quality,
  limited by its own connection to the server; a slow receiver is not given a smaller copy. With
  at most 8 people and the Settings caps this was judged acceptable for now; it is the next step
  if server calls with slow members matter.
- **Call details** (off until opened, both platforms): connection type, round trip, loss each
  way, jitter, sending and receiving rates with the estimate, size and pictures a second of each
  camera and share separately, codecs (and on the phone hardware or software encoder), the
  encryption, and a relay's address only in part (`203.0.113.x:3478`). Nothing is logged or stored.
- **The 40 ms speaker delay is not used by video calls.** It is the phone-call (Bluetooth) audio
  path's look-ahead for its echo gate (`callaudio.rs`); video calls use their own sound path with
  no added delay, and the numbers below include none.
- **Tests added**: the soak test, the no-media check after every desktop run and `LogWatch` on the
  phone's protocol, the quality rules on both platforms, demo scenes for every video screen
  (`demo/fixture.json`, `desktop/src/demo/video-demo.js`, `VideoDemo.kt`). docs/TESTING.md §11.

### Measured (December 2026, this laptop, debug builds, synthetic pictures, tone and screen)

Two copies of the desktop app on one computer (`scripts/video-loopback.sh`,
`scripts/video-measure.sh`, `scripts/video-soak.sh`); shaping by the app's own test shaper, applied
by each copy to what it sends, so "5% loss" is 5% each way. **Mouth-to-ear** is the test tone from
the sender's encoder to the receiver's playback buffer: it leaves out the microphone, the sound
card and the speaker (typically 10 to 40 ms more; not measured here). **Picture delay** is from the
sender's capture of a numbered frame to the receiver's drawing of it, the nearest thing measured to
glass-to-glass: it leaves out the camera sensor and the display (typically 30 to 60 ms more; not measured here).

| | Clean, local network | Through a relay (local signaling + TURN) | 5% loss | 15% loss | 2 Mbit/s cap | 500 kbit/s cap | 5% loss, +40 ms, 2 Mbit/s |
|---|---|---|---|---|---|---|---|
| Call set up (answer to connected) | 133 ms | 427 ms | 525 ms | 524 ms | 226 ms | 330 ms | 431 ms |
| Camera received | 26 a second | 28 | 28 | 26 | 28 | **4** | 27 |
| Picture delay, median / 90% | 40 / 152 ms | 27 / 48 ms | 43 / 107 ms | 148 ms / **4.2 s** | 40 / 89 ms | 143 ms / **1.9 s** | 104 / 212 ms |
| Mouth-to-ear (tone) | 76 ms | 76 ms | 76 ms | 76 ms | 80–92 ms | 112–120 ms | 113–119 ms |
| Share received, a second | 12 | 14 | 14 | 3–10 | 6–7 | 2.7 | 4–5 |
| Share delay, median / 90% | 271 / 514 ms | 51 / 235 ms | 105 / 326 ms | 1.1 / 1.7 s | 145 ms / 1.1 s | 206 / 482 ms | 322 ms / 1.1 s |
| Shared text readable (OCR, 26 px text) | yes, 100% | yes | yes | yes | yes | yes | yes |
| CPU, caller / callee (% of one core, whole run) | 43 / 35 | 34 / 28 | 42 / 35 | 29 / 24 | 35 / 28 | 18 / 15 | 29 / 23 |

- **Targets**: under 300 ms on a local network and under 500 ms across the internet. Sound meets
  both in every case measured (76 to 120 ms plus the hardware). Pictures meet them in the median
  everywhere, and at the 90th percentile except at 15% loss (stalls of up to about 4 s while a
  lost keyframe is asked for again) and at 500 kbit/s (about 2 s). A share at 15% loss takes 1 to
  2 s. These are loopback numbers: across a real network add its own delay.
- **500 kbit/s**: sound stays clear; the camera drops to about 4 pictures a second rather than
  pausing (the estimate stayed above the pause threshold); a share drops to under 3 a second and
  stays sharp.
- **Soak, 10 minutes** (3% loss, 40 ms delay, 2-minute share): the call stayed up; 26 to 28
  pictures a second in every 10 s window; picture delay 71 ms median at the start and at the end;
  sound 96 to 116 ms; the share arrived (1725 of 1726 pictures); memory of each copy with its web
  views grew about 30 MB (537 to 564 MB, 543 to 576 MB), not checked over longer calls.
- **Not measured**: a real camera and microphone (glass-to-glass with a filmed clock, a recorded
  clap); release builds (debug builds use more CPU); a real network between two computers; the
  phone's CPU and **battery** (no real phone was connected: TESTING.md §11 step 7). The emulator
  runs the phone's ARM code translated, so its numbers (5 to 8 pictures a second) say nothing
  about a phone.

### Known issues (to come back to)

- **A server call sometimes never shows as connected on the computer.** In 2 of 7 runs of the
  emulator test in docs/TESTING.md §10 (desktop `TETHERLINK_SELFTEST=host-sfu`, the emulator
  answering), the desktop host never reached `sfuUp` after the call moved to the group-call
  server; the self-test waits 60 s for it (`desktop/src/video.svelte.js`, `until(() =>
  vc.conf?.sfuUp ...)`). Both failures came right after the phone had left a stale call; not seen
  again in the 5 runs after that, and not tried on a real phone. Cause unknown. Places to look:
  the server still holding the old call's seat or join token, the host's move to the server racing
  the phone's leave, and the host's leg to the server not retrying ICE. Reproduce first: repeat
  the run several times with the phone leaving a call just before each.

## 1. What the spikes found

| Question | Result | Evidence |
| --- | --- | --- |
| `RTCPeerConnection` in the Linux webview (WebKitGTK 2.52, Ubuntu 24.04) | **Absent.** `RTCPeerConnection`, `RTCRtpSender`, insertable streams all undefined, even with `enable-webrtc` on. WebKit's GTK port turns WebRTC on only with its experimental features (`ENABLE_WEB_RTC` follows `ENABLE_EXPERIMENTAL_FEATURES` in `OptionsGTK.cmake`); Debian/Ubuntu's `debian/rules` does not override it, and the library links no `libgstwebrtc`/`libgstsdp`. | `spikes/webview/probe.py`, `spikes/tauri` (same result in a real Tauri 2 window serving embedded assets over `tauri://`) |
| Same in the real Tauri window | Same library, same result. `tauri://` is a secure context (wry registers it as secure). The app receives every capture permission request itself (`permission-request` signal), so no raw browser prompt is ever shown. | `spikes/tauri` |
| `getUserMedia` (camera, microphone) | **Works** once the app turns on `enable-media-stream` and answers the permission request. Tested with WebKit's mock (synthetic) devices only: video 640×480, audio with `echoCancellation: true` reported. `noiseSuppression` and `autoGainControl` are **not** supported constraints in WebKitGTK. | probe, `--mock` |
| `getDisplayMedia` | **Works** when started from the app (a Tauri command counts as a user gesture; a timer does not). Mock screen: 1920×1080, `displaySurface: monitor`. The real Wayland portal picker was **not** run: it needs a person to click (self-test step S-1). | probe, `--mock --display` |
| WebCodecs in the Linux webview | **Works.** `VideoEncoder`/`VideoDecoder` VP8 (encode and decode), VP9 (encode only), H.264 and HEVC (decode only), **no AV1**; `AudioEncoder`/`AudioDecoder` Opus. Synthetic 1280×720: 90/90 frames encoded and decoded, median 10 ms encode+decode; mock camera 10 ms; mock 1080p screen downscaled to 720p 16 ms. `VideoFrame` straight from a camera or screen `<video>` failed; drawing it to an `OffscreenCanvas` first works. | probe |
| A Rust WebRTC stack talking to libwebrtc | **Works.** str0m 0.26 (pure Rust, `rust-crypto` backend) answered Chromium's offer (Playwright's Chromium = libwebrtc, the same engine as Android's), received its fake camera and microphone and echoed them back: ICE 8 ms, DTLS 10 ms, browser "connected" 168 ms after the offer, first video frame at 98 ms, 159 VP8 frames + 401 Opus frames each way, Chromium decoded 158 frames 640×480. DTLS 1.2 ECDSA, SRTP AEAD-AES-256-GCM. | `spikes/str0m` (`node spikes/str0m/interop.mjs`) |
| AppImage | Bundles `libwebkit2gtk-4.1` and GStreamer's core libraries but **no GStreamer plugins** (`bundleMediaFramework: false`). WebKit's capture and WebCodecs need plugins (`pipewiresrc`, `vp8enc`/`vp8dec`, `opusenc`…), so on a host whose plugins do not match the bundled core, capture and encoding will likely fail. **Not run** with the CI-built AppImage yet (the local one was built on this laptop, so it proves nothing). | `--appimage-extract` of `target/release/bundle/appimage` |
| GStreamer on this laptop | 1.24, with `vp8enc`, `vp9enc`, `x264enc`, `vaapih264enc`, `pipewiresrc`. **Not** installed: `gstreamer1.0-plugins-bad`, so no `webrtcbin`, `nicesrc`, `dtlssrtpenc` (the brief assumed they were). | `gst-inspect-1.0` |
| Android WebRTC libraries | `io.github.webrtc-sdk:android` 150.7871.09 (BSD-3-Clause, LiveKit's build, updated 2026-11-26): `libjingle_peerconnection_so.so` arm64 12.3 MB (5.9 MB compressed), armeabi-v7a 6.8 MB, x86_64 16.2 MB, x86 12.8 MB; minSdk 21; includes `FrameCryptor` (E2EE), `ScreenCapturerAndroid`, hardware codec factories; no consumer R8 rules. `io.getstream:stream-webrtc-android` 1.3.10 (Apache-2.0): arm64 11.5 MB (5.4 MB compressed), last release 2025-09, looks unmaintained. Today's release APK is 2.86 MB. | Maven Central, sizes measured from the AARs |

### Corrections to the brief's "What I found" list

- **The phone link's paired table is literally named `peers`** (`core/src/store.rs`, `peers(fp, name)`),
  and `Store::wipe` (called when a different phone pairs, or on unpair) empties it with everything
  else. Video contacts therefore go in a **new table with a different name, `contacts_v`**, which
  `wipe` must not touch, and `Hub::serve` keeps checking only `peers`.
- **GStreamer `webrtc` and `nice` plugins are not installed** on this laptop (see above). It does not
  matter for the recommended design, which does not use them.
- **The CSP** is `connect-src ipc: http://ipc.localhost` (not only `ipc:`). The rest matches.
- **Port 47110 is the real default** (`core/src/hub.rs` `DEFAULT_PORT`, the docs and Android all agree).
  The `50000` in `desktop/src-tauri/src/config.rs` and `backup.rs` tests is a sample value that a
  test config *sets* to check that loading works; it is not a default. Nothing to fix.
- Everything else checked out: identity and fingerprints (`identity.rs`), the two pairing ceremonies
  (`pairing.rs`), framed JSON up to 4 MiB, unknown types ignored, random mDNS name (`lan.rs`),
  CAMERA comment, no RECORD_AUDIO, no MediaProjection, `LinkService` is `connectedDevice` only,
  `CallService` is an `InCallService`, minSdk 29 / targetSdk 36 / R8 on, the echo canceller is
  PipeWire's `module-echo-cancel` with `aec_method=webrtc` loaded by `callaudio.rs`.

## 2. Recommended architecture

**One wire protocol (standard WebRTC: ICE, DTLS-SRTP, VP8 + Opus), three engines:**

- **Linux desktop ("hybrid" engine):** the network side in Rust with **str0m** (ICE, DTLS, SRTP, RTP,
  NACK/RTX, bandwidth estimation). Video capture, encoding, decoding and drawing in the webview with
  `getUserMedia`/`getDisplayMedia` + **WebCodecs** (VP8). Encoded frames cross the Tauri IPC (a few
  hundred kB/s, not raw pixels). **Audio entirely in Rust**: PipeWire capture → the existing
  `module-echo-cancel` + `voice.rs` chain → Opus → str0m, and back. The webview never touches audio.
- **Windows and macOS desktop ("browser" engine):** the webview's own `RTCPeerConnection` (WebView2
  is Chromium; WKWebView has WebRTC), with the same signaling, identity binding and frame encryption.
  "Compiles, not tested" until someone runs it.
- **Android:** libwebrtc from `io.github.webrtc-sdk:android` (needs your approval).

Why not one engine everywhere: the Linux webview cannot do WebRTC, and Windows/macOS have no
equivalent of the PipeWire echo canceller the Linux path reuses; their webviews do echo
cancellation well. Why not GStreamer `webrtcbin`: it would add `gstreamer1.0-plugins-bad` and `nice`
as package dependencies and still leave rendering to solve. Why not LiveKit's Rust SDK or
webrtc-rs with libwebrtc: a 20–30 MB native library per platform for what str0m does in pure Rust.

```
            Linux desktop                                    Android (libwebrtc)
 +--------------------------------------+          +-------------------------------+
 | webview (Svelte)                     |          | Compose UI                    |
 |  camera/screen -> canvas -> WebCodecs|          |  Camera2 / MediaProjection    |
 |  VP8 enc --+         +-- VP8 dec ->  |          |  -> PeerConnection            |
 |  <canvas>  |  IPC    |   <canvas>    |          |  FrameCryptor (E2EE)          |
 +------------|---------|---------------+          +---------------^---------------+
 | Rust       v         ^               |   DTLS-SRTP (UDP)       |
 |  frame encrypt / decrypt (E2EE)      |<==== ICE: LAN / STUN / TURN =====>|
 |  str0m: ICE DTLS SRTP RTP BWE        |                         |
 |  audio: PipeWire -> AEC (webrtc)     |                         |
 |   -> voice.rs (RNNoise, AGC) -> Opus |                         |
 |  signaling: pinned mTLS (LAN/direct) |<== signed, encrypted envelopes ==>|
 |   or optional signaling server       |   (direct TLS or via server)      |
 +--------------------------------------+                         |
        ^                                                          |
        |  Windows/macOS: webview RTCPeerConnection + RTCRtpScriptTransform,
        |  same envelopes and binding, audio by the webview (its own AEC)
```

**Effort and risk of the Linux engine.** str0m gives transport but no jitter buffer, lip sync or
packet-loss concealment: Rust needs an Opus jitter buffer with PLC (Opus has built-in PLC/FEC), and
video frames are drawn as they decode (no lip sync beyond "both as soon as possible"; with both
streams under 150 ms apart that is acceptable, and measured in Phase 5). Keyframe requests (PLI) and
the encoder's bitrate follow str0m's estimate through IPC. Risk: WebKitGTK's WebCodecs encoder
performance with real cameras is untested (only mock); fallback is encoding VP8 in Rust with
`vp8enc` through GStreamer (already a dependency of WebKitGTK), which would need the `gstreamer` crate.

### Users on each Linux package

- **.deb / .rpm** use the system WebKitGTK and GStreamer: capture and WebCodecs work if
  `gstreamer1.0-plugins-good` (VP8, `pipewiresrc` is in `gstreamer1.0-pipewire`) is installed, which
  Ubuntu desktops have. Proposed (not applied) extra package dependencies: `gstreamer1.0-plugins-good`,
  `gstreamer1.0-pipewire`, `xdg-desktop-portal` and a portal backend (Recommends:
  `xdg-desktop-portal-gnome | xdg-desktop-portal-kde | xdg-desktop-portal-gtk`). RPM equivalents:
  `gstreamer1-plugins-good`, `pipewire-gstreamer`, `xdg-desktop-portal`.
- **AppImage**: likely needs `bundleMediaFramework: true` (bundles GStreamer plugins, makes the
  AppImage much larger) or the call UI must detect "no encoder" and say video is unavailable in
  this package. Decision after testing the CI-built AppImage in Phase 1.

## 3. Identity binding (question 3)

One identity per install: the existing ECDSA P-256 key and certificate (`device.key`, `device.crt`).
A video contact is pinned by its certificate fingerprint (SHA-256 of the DER), and its certificate is
stored so its public key is at hand.

**Binding blob**, signed by each side with its identity key (ECDSA P-256, SHA-256, DER signature):

```
"tl-video-bind-v1\0" ‖ room(16) ‖ fpFrom(32) ‖ fpTo(32) ‖ role(1: 0 offer, 1 answer)
  ‖ ts(8, big-endian ms) ‖ nonce(16) ‖ len(2, big-endian) ‖ dtls (ASCII, e.g. "sha-256 BE:CE:…")
```

- `dtls` is the `a=fingerprint` line value of the signer's own SDP. The receiver checks: the
  signature against the **pinned** certificate of `fpFrom`; `fpTo` is itself; `room` is the call's;
  `|now − ts| ≤ 120 s`; `(fpFrom, nonce)` not seen in the last 10 minutes (replay cache); and the
  `a=fingerprint` in the SDP equals `dtls` exactly. Then the WebRTC stack itself refuses a DTLS peer
  whose certificate does not match the SDP fingerprint (str0m `fingerprint_verification`, on by
  default; libwebrtc always). Any mismatch ends the call with "This call could not be verified as
  <name>. It was ended." before media is shown or played.
- A signaling server or relay cannot swap the DTLS fingerprint: it would need the contact's identity
  key to re-sign the blob.
- Test vectors: `testvectors/video-v1.json` (`bind`), made by `spikes/vectors/gen_video_vectors.py`.

## 4. Call handshake and signaling envelope (questions 3 and 4)

**Changed in Phase 1:** the phone's identity key lives in Android's Keystore with `PURPOSE_SIGN`
only, so it cannot do key agreement (and changing it would break the existing phone pairing). The
envelope therefore no longer uses static-key ECDH. Each call starts with a signed exchange of
**ephemeral** P-256 keys, which also gives the signaling forward secrecy.

```
vc.hello  (A→B, in clear): room, fpA, fpB, ts, ephA, sigA over
          "tl-video-hs-v1\0" ‖ room ‖ fpA ‖ fpB ‖ 0 ‖ ts ‖ ephA ‖ 0^65
vc.hello2 (B→A, in clear): room, fpB, fpA, ts, ephB, sigB over
          "tl-video-hs-v1\0" ‖ room ‖ fpB ‖ fpA ‖ 1 ‖ ts ‖ ephB ‖ ephA
z = ECDH(ephA, ephB)
kAB ‖ kBA = HKDF-SHA256(ikm = z, salt = room, info = "tl-video-env-v1\0" ‖ fpA ‖ fpB ‖ ephA ‖ ephB, 64 bytes)
vc.env: {room, from, to, seq, ct}, ct = AES-256-GCM(k_direction, nonce = 0^4 ‖ seq(8), body JSON,
        aad = "tl-video-env-v1\0" ‖ from ‖ to ‖ room ‖ seq(8))
```

- Each hello is checked against the **pinned** certificate of the contact it claims to be from;
  a hello from a non-contact is never shown as a call. `|now − ts| ≤ 120 s`; `(from, eph)` must be
  new (replay cache). B's signature covers A's ephemeral key, so the two halves cannot be mixed.
- Envelope `seq` must increase strictly per direction; keys are per direction.
- What travels in clear: the two fingerprints, the room id, times and ephemeral public keys. SDP, ICE
  candidates (IP addresses), names and every call-control message are inside envelopes.
- Bodies: `video.ring`, `video.accept`, `video.decline`, `video.busy`, `video.offer`,
  `video.answer`, `video.ice`, `video.hangup`, `video.state`, `video.share` (Phase 2).
- Rust uses `ring` only (ECDSA, ephemeral ECDH, HKDF, AES-GCM): the `p256` crate is not needed.
  Kotlin uses the JCA. `testvectors/video-v1.json` and `spikes/vectors/gen_video_vectors.py` hold the
  vectors; `core/src/peer.rs` and `android/protocol/.../VideoCrypto.kt` both check them.

### Transports for envelopes

1. **Direct, pinned mutual TLS** (LAN, or internet when one side is reachable): a **separate
   listener** (`PeerHub`, its own port, default 47111, mDNS service `_tlpeer._tcp` with a random
   instance name) that accepts only fingerprints in `contacts_v`, and only `peer.*`/`env` messages.
   The phone link's `Hub::serve` and its `peers` table are untouched, so a contact can never be taken
   for the phone. Framing and TLS are the core's existing `frame.rs`/`tls.rs`.
2. **Optional self-hosted signaling server** (`tools/tetherlink-signal`, Rust, a few hundred lines):
   a client authenticates to it with its identity key (TLS client certificate), joins
   `room = random 16 bytes` and receives envelopes addressed to its fingerprint. It relays opaque
   envelopes and join/leave events, stores nothing on disk, rate-limits, caps messages at 64 KiB,
   expires rooms, does not log IP addresses by default.

**Later "remote link" (not built):** the same pieces — identity-authenticated rendezvous on the
signaling server, ICE with STUN/TURN, DTLS bound to the pinned identity — can carry the phone link
itself between a paired phone and computer over the internet: a WebRTC data channel (str0m supports
SCTP data channels) bound with the same blob, carrying the existing framed JSON. Nothing for it is
built in this project.

## 5. Contacts (peer pairing)

Reuses the two pairing ceremonies with new labels so a phone-pairing proof can never be replayed
as a contact pairing: QR `tetherlink://peer?v=1&fp=…&s=…&n=…&a=…` with
HMAC-SHA256(secret, `"tl1-peer-a"`/`"tl1-peer-b"` ‖ fpA ‖ fpB), and the six-digit code compare with
`"tl1-peer-commit"`/`"tl1-peer-code"`. Both sides exchange certificates over the pinned TLS
connection of the new listener. Stored in `contacts_v(fp TEXT PRIMARY KEY, cert BLOB, name TEXT,
added INTEGER, verified INTEGER)`; the name is editable. Safety number: 12 groups of 5 digits from
SHA-512 of the two fingerprints in sorted order (like Signal), shown on both sides.

## 6. Audio settings (question 5)

| Setting (Settings → Calls) | Linux video call (Rust audio) | Windows/macOS (webview) | Android (libwebrtc) |
| --- | --- | --- | --- |
| Echo reduction off/normal/strong | `module-echo-cancel` (webrtc AEC3) on for Normal/Strong, plus the existing gate on Strong only | `echoCancellation` on unless Off | libwebrtc AEC (+ hardware AEC) on unless Off |
| Noise off/low/high | Off; Low = AEC module's webrtc noise suppression; High = + RNNoise (`voice.rs`) | `noiseSuppression` on for Low/High (WebView2); High = same as Low (no RNNoise; a WASM RNNoise needs approval) | libwebrtc NS on for Low/High |
| Even out my voice level | the existing `voice.rs` AGC | `autoGainControl` | libwebrtc AGC |
| Microphone ducking | does not apply to video calls | — | — |
| Speaker delay (0–250 ms) | **does not apply** to video calls (no look-ahead delay; measured in Phase 5: none is added) | — | — |
| Mic / speaker | the same PipeWire node names (Rust plays and records itself) | device ids matched by label | system routing |

Only one echo canceller runs on any call: on Linux the PipeWire one (the webview does no audio); on
Windows/macOS the webview's; on Android libwebrtc's. The Bluetooth phone-call chain is unchanged. A
cellular call over Bluetooth and a video call cannot run at the same time (Section 9).

## 7. End-to-end media encryption beyond DTLS (question 6)

Feasible on every engine, with **LiveKit's frame format** (AES-GCM per frame, key index and IV in a
trailer, the first bytes of each VP8 frame (10 key / 3 delta) and Opus TOC byte left clear so
packetizers work), because Android's `FrameCryptor` speaks it:

- Linux: Rust has every encoded frame before str0m packetizes it — encrypt/decrypt there.
- Windows/macOS: `RTCRtpScriptTransform` (Safari/WKWebView) or `createEncodedStreams` (WebView2).
- Android: `FrameCryptor` with a shared key provider.

In 1:1 and mesh this adds protection only against a broken DTLS; it matters with an SFU, where it is
the only thing that keeps the server from seeing media. Key: HKDF of a per-room secret (from the
invite or, 1:1, from the envelope exchange), rotated on leave. It is not RFC 9605 SFrame; the docs
will say "LiveKit-compatible frame encryption".

## 8. Group calls (question 7)

- **Mesh up to 4**, each pair a normal 1:1 connection with its own binding. Warning past 3 (upload
  cost: 3 × ~1 Mbit/s at 720p), refuse a fifth.
- **SFU for more, optional, self-hosted.** Recommended: **a small Rust SFU on str0m**, shipped as the
  same binary as the signaling server (`tetherlink-signal --sfu`), GPL-3.0, one static binary and a
  one-line Docker command. str0m's own `chat` example is already a minimal forwarding SFU. E2EE is
  client-side (Section 7), so the SFU forwards ciphertext. Credentials: none in the app or repo —
  the room host's invite carries a room key; the server only needs the participants' identity
  certificates (it admits fingerprints the host's signed room record lists, plus waiting-room
  guests).

| | LiveKit server | mediasoup | Rust SFU on str0m |
| --- | --- | --- | --- |
| License | Apache-2.0 (GPL-3.0-compatible) | ISC | ours, GPL-3.0 |
| Self-host | one Docker command | a Node app you write | one Docker command / one binary |
| Clients | JS, Android, Rust (libwebrtc) SDKs — the JS SDK cannot run in the Linux webview (no RTCPeerConnection), so Linux would reimplement its protocol | app-defined signaling; no Android SDK maintained | our own protocol on all three engines |
| E2EE | yes (its frame format) | client-side only | client-side, same format |
| Credentials | API key + secret → JWT join tokens (a key file outside the repo) | app-defined | identity certificates, no shared secret |
| Effort for us | High on Linux | High | Medium (simulcast layer choice is the hard part) |

Decision for you: str0m SFU (recommended) vs LiveKit.

## 9. Android: service, battery, calls (questions 8 and 10)

- **Incoming calls without push.** `LinkService` (already a foreground service) holds the signaling
  connection: the direct TLS link to the computer's peer listener when on the same network, or a
  TLS connection to the signaling server with a 25-minute-or-shorter keepalive (TCP keepalive ~
  every 4–9 minutes is what NAT mappings typically need). A held, idle TLS socket costs little on
  Wi-Fi (reasoned, ~1–2 %/day; measured in Phase 5) and more on mobile data. With no service
  running, nothing rings. No Google/Firebase push; UnifiedPush noted as a later option.
- **Ringing on a locked screen:** a high-priority notification with a full-screen intent
  (`USE_FULL_SCREEN_INTENT`, which on Android 14+ is granted by default only to calling/alarm apps;
  otherwise the user must allow it in Settings → Special app access, and the app falls back to a
  heads-up notification with a ring and flash). `CallStyle.forIncomingCall` notification with
  Answer/Decline.
- **Service types:** while in a video call, `LinkService` adds `camera|microphone` (with
  `FOREGROUND_SERVICE_CAMERA`, `FOREGROUND_SERVICE_MICROPHONE`, `CAMERA`, `RECORD_AUDIO`); while
  sharing, `mediaProjection` (`FOREGROUND_SERVICE_MEDIA_PROJECTION`), started only after the
  consent result arrives, and the `MediaProjection` obtained right away (Android 14 makes the
  consent token single-use).
- **Cellular calls:** `CallService` already sees cellular calls. A ringing or active cellular call
  makes a new video call answer "busy"; a cellular call arriving during a video call puts the
  video call on hold (mute both directions, show "On a phone call") and a share pauses with a
  message; ending the cellular call offers Resume. Audio mode returns to `MODE_NORMAL` and focus is
  abandoned when the video call ends.
- **Screen capture:** `MediaProjectionManager.createScreenCaptureIntent()` → `ScreenCapturerAndroid`
  (libwebrtc) feeds a `VideoTrack` from a `VirtualDisplay`; `onStop` callback (user stops from the
  system UI) ends the track and sends `video.share {state: stopped}`; rotation: the capturer is
  resized on configuration change; Android 14+ `MediaProjection.Callback.onCapturedContentResize`
  handles size; Android 14 QPR2+/15 lets the user pick a single app in the system sheet (no extra
  code beyond `createScreenCaptureIntent(MediaProjectionConfig…)` defaults). System audio
  (`AudioPlaybackCaptureConfiguration`) works only for apps that allow capture and not for calls;
  **recommend video-only shares** in the first version.

## 10. Desktop screen capture (question 9)

- **Ubuntu Wayland:** `getDisplayMedia` in WebKitGTK goes through xdg-desktop-portal ScreenCast and
  PipeWire; the system picker chooses a screen or a window. Mock path verified; real portal path to
  be run by you (S-1). Cursor: WebKitGTK passes the portal's cursor mode (embedded) by default;
  hiding it depends on WebKit honoring `cursor: 'never'` (to test). Region share: no (portal offers
  screen/window only). System audio: no.
- **X11:** WebKitGTK uses the same portal on X11 sessions (xdg-desktop-portal-gnome/-gtk support
  ScreenCast on X11 via PipeWire). A nested X server is available (`Xephyr` is installed), but the
  portal belongs to the outer session, so the result would not mean much; **left as manual step S-2**
  (log in to "Ubuntu on Xorg").
- **Fallback if the real portal path fails in the webview:** capture in Rust with `ashpd` (portal
  client, MIT) + PipeWire (GStreamer `pipewiresrc` or the `pipewire` crate), encode in Rust, same
  str0m track. Only if needed.
- **Never** the call window by default: the portal picker shows all windows; the app cannot
  pre-exclude itself on Wayland. Stated in the UI hint.
- "You are sharing" bar: a small always-on-top Tauri window plus the tray item "Stop sharing".
  GNOME also shows its own screen-sharing indicator.

## 11. Viewing a share (question 11)

- Phone viewing a desktop share: its own full-screen view, pinch-zoom (to 5×), pan, double-tap
  toggles fit-to-screen / fit-to-width; landscape follows the phone's rotation; a Stop viewing button.
- Desktop viewing a phone share: letterboxed in its own tile, follows the stream's aspect ratio as
  it rotates, Full screen, Stop viewing.
- Encoding: `contentHint = 'detail'` (webview) / screencast mode (libwebrtc): default **15 fps**,
  resolution cap **1920×1080** (desktop share) and the phone's native size capped at 1080p,
  degradation preference "maintain resolution". Settings → Calls → Video calls → "Screen share:
  frame rate (5–30), resolution cap (720p/1080p/1440p)".
- A stopped share shows "<name> stopped sharing", never a frozen frame.

## 12. Remote control

Out of scope for this project. Remote control of a shared screen is only listed as a possible
later phase (section 17); there is no code, no stub and no setting for it.

## 13. Threat model (who can see what)

| Party | Can see | Cannot see |
| --- | --- | --- |
| Network eavesdropper | that two IP addresses exchange UDP/TLS traffic, timing, volume | SDP, media, names (TLS + DTLS-SRTP) |
| Signaling server | IP addresses of clients connected to it, identity fingerprints of both parties, room ids, timing, envelope sizes | SDP, ICE candidates (other IPs), media, names; cannot forge or alter call setup |
| STUN server | your public IP address and port, time of each call setup | who you call, anything else |
| TURN relay | both parties' IP addresses (as seen by it), timing, volume | media (DTLS-SRTP keys are end to end) |
| SFU without frame encryption | **all audio and video, including shared screens** | — |
| SFU with frame encryption | who is in the room, timing, sizes, which tracks | media content |
| Other participants | your audio/video, your name, your fingerprint, your IP address in a direct (non-relayed) connection | your other contacts |
| Holder of a leaked invite | that the room exists; can knock (waiting room, on by default) | anything until the host admits them |
| Person watching a share | everything in the shared window or screen, including notifications on a whole-screen share | other windows (window share) |

Stealing an identity key later does not reveal recorded calls or their signaling: both use ephemeral
keys (Section 4). It does let the thief pose as that device until the contact is removed.

## 14. New things, listed

- **Settings** (config.rs, Settings → Calls → Video calls): `video_camera` (device id/label),
  `video_start_camera` (bool), `video_max_res` (360/720/1080), `share_fps` (5–30, default 15),
  `share_max_res` (720/1080/1440), `video_e2ee` (bool, on). Settings → Connection → "Video calls and
  the internet" (Phase 3): `stun` (list, empty by default), `turn_url`, `turn_user`, `turn_pass`
  (kept in a 0600 file, never logged, out of plain backups), `signal_url`, `ice_ports`
  (default 47200–47299), `lan_only`, `log_unknown_callers`. Phase 4: `sfu_url`.
- **Message types**: on the new peer listener only: `peer.pair.*`, `peer.hello`, `env`. Inside
  envelopes: `video.ring/offer/answer/ice/hangup/busy/decline/hold/share/chat` (Phase 4 adds room
  messages). The phone link gets none.
- **Store**: `contacts_v` (above) and `call_log_v(id, fp, start, end, dir, kind)` — created with
  `CREATE TABLE IF NOT EXISTS`, so an old database opens unchanged; `wipe` leaves them alone; a test
  opens a 0.6.0 database file and checks nothing is lost.
- **Android permissions**: `RECORD_AUDIO`, `FOREGROUND_SERVICE_CAMERA`,
  `FOREGROUND_SERVICE_MICROPHONE`, `FOREGROUND_SERVICE_MEDIA_PROJECTION`, `USE_FULL_SCREEN_INTENT`,
  `MODIFY_AUDIO_SETTINGS`; CAMERA comment updated; `LinkService` types
  `connectedDevice|camera|microphone|mediaProjection` (only the needed ones passed to
  `startForeground` at each moment).
- **Dependencies** (approval needed where marked):

| Dependency | Where | License | Size | Approval |
| --- | --- | --- | --- | --- |
| `str0m` 0.26 (`rust-crypto` feature) | desktop | MIT/Apache-2.0 | pure Rust; ~150 crates in its tree; but it pulls **`aws-lc-rs`/`aws-lc-sys`** (C, statically linked, +~2–3 MB binary, ISC/Apache-2.0/OpenSSL) through `dimpl`'s certificate generation | **yes** (native code) |
| Opus: `audiopus_sys` building libopus from source (BSD-3, ~400 kB static) **or** Opus through the webview's WebCodecs (no new library, PCM over IPC) | desktop | ISC / BSD-3 | small native | **yes** if libopus |
| `io.github.webrtc-sdk:android` 150.x | Android | BSD-3-Clause | +5.9 MB download per ABI on Play (AAB splits); a universal APK with all four ABIs +~23 MB compressed. Proposal: arm64-v8a + armeabi-v7a only, so the release APK goes from 2.9 MB to about 15 MB | **yes** |
| coturn (Docker image, Phase 3, optional, never bundled) | server | BSD-3 | — | **yes** before pulling |
| `ashpd` + `pipewire` (only if the webview portal path fails) | desktop | MIT | small, links libpipewire (already on the system) | yes, if needed |

## 15. Test plan

- **Unit (Rust core, Kotlin `:protocol`)**: binding (valid, wrong key, wrong fingerprint, wrong room,
  replayed nonce, expired ts), envelope (round trip, tamper, wrong recipient, replayed seq), both
  checked against `testvectors/video-v1.json`; `contacts_v` migration from a 0.6.0 database; config
  parse/reject.
- **Loopback, automated**: (a) Rust: two str0m peers in one process with a synthetic VP8 source
  (frames numbered); (b) Linux engine end to end in the real webview: the Tauri app with
  `--video-test` and WebKit mock devices; (c) interop: Playwright Chromium (fake devices) ↔ the
  Rust engine, as in `spikes/str0m` — stands in for Android's libwebrtc in CI; (d) Android
  instrumented test on the emulator with libwebrtc's `FileVideoCapturer`/synthetic frames.
  Assertions: frames arrive with the expected numbers, a tampered DTLS fingerprint is refused, a
  non-contact is ignored, stop ends the track, cancelled consent starts nothing.
- **Two desktop instances on this laptop**: `TETHERLINK_DIR=<tmp> tetherlink --instance b --port
  47120 --peer-port 47121` (a new debug/test option), each with its own identity.
- **Self-test plan** (you, alone, laptop + phone) and **beta checklist**: in docs/TESTING.md and
  docs/VIDEO_BETA_CHECKLIST.md, written in Phases 1–2. Steps that need you now: S-1 real Wayland
  portal picker, S-2 X11 session, S-3 a real camera on the laptop.

## 16. Effort estimate (working sessions like tonight's)

| Phase | Estimate | Main risk |
| --- | --- | --- |
| 1. 1:1 calls (contacts, signaling, binding, Linux engine, Android libwebrtc, UI) | 4–6 | Linux audio path (jitter buffer, Opus), Android call UI and services |
| 2. Screen sharing both ways | 2–3 | real portal behavior, MediaProjection timing rules |
| 3. Internet: STUN/TURN, signaling server | 2–3 | NAT types we cannot reproduce here |
| 4. Group: mesh, invites, waiting room, SFU | 4–6 | SFU and simulcast |
| 5. Quality, stats, soak, demo, screenshots | 2–3 | measurements on the phone |
| 6. Docs | 1 | — |

## 17. Out of scope

Written down so nobody mistakes these for missing work. The same list, shorter, is in the README
and docs/LIMITS.md.

- **Carrier video calls** (the phone's own Duo, VoLTE or ViLTE video). Android gives ordinary apps
  no API to place, answer or capture them. Not possible; not attempted.
- **Calling real phone numbers** (PSTN) through a provider such as Twilio or Telnyx. A later step:
  it needs an account and costs money, so it would be optional and set up by the user. The identity
  and rendezvous layer was kept general (any identity can be reached by fingerprint through a
  signaling server) so a gateway could become one more reachable identity.
- **Answering the phone's calls from a laptop when the phone is far away** (a remote link). Later.
  The new connection layer could carry it as described in section 4 ("Later remote link"): the
  phone and computer already trust each other's identity, so they would meet on the signaling
  server like two video contacts, connect with ICE (STUN, TURN when needed) and DTLS bound to the
  pinned identities, and run the existing phone-link messages over a data channel; call audio
  would go as an Opus track instead of Bluetooth. Nothing for it is built.
- **Remote control of a shared screen** (mouse, keyboard or touch on the other device). A possible
  later phase, not started. A share is view-only; no message lets one side act on the other's
  screen, and no Android AccessibilityService or desktop input injection is used.
- **iPhone.** An iPhone version is coming (not built, no date), with the limits in docs/IOS.md.
  It can do app-to-app video and ReplayKit screen sharing, because WebRTC and CallKit work for an
  app's own VoIP calls; a separate project from this one. Until then iPhone users cannot be called.
- **Ringing when the app is not running.** There is no push service: a phone rings only while
  Tether Link's service runs there (paired with a computer, or the Video calls screen open), and a
  computer only while the app runs (it can start at login). UnifiedPush is a possible later option.
- **Protected content.** Some Android apps (banking, paid video) and some desktop players mark
  their windows secure; a share then shows a black rectangle for them. That is the system's rule,
  not a Tether Link bug. A whole-screen share also shows notifications and every other window:
  prefer a single window on the computer when the picker offers it.
