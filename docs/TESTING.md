# Testing on Ubuntu with an Android phone

## 1. Automated tests
    ./scripts/test.sh
Needs Rust, Node, a JDK (17+) and the Android SDK. No phone needed.

Optional, on a connected phone (reports counts only, sends nothing). Install the debug app
and the test APK, grant `READ_SMS` and `READ_CONTACTS`, then:

    adb shell am instrument -w link.tether.app.test/androidx.test.runner.AndroidJUnitRunner

The pairing test is skipped unless you pass it a running interop server.

Video calls and screen sharing, each also run by `test.sh` unless noted (details in §7 to §11):

| Command | What it does | Section |
|---|---|---|
| `scripts/video-loopback.sh` | two copies on this computer pair, call and share (hidden display, needs Xephyr); `--show` on this desktop; `--internet` through a local signaling server and TURN relay | §7, §8, §9 |
| `scripts/video-measure.sh` | the Phase 5 numbers: loopback clean, with loss and with bandwidth caps (about 6 minutes; not in `test.sh`) | §11 |
| `scripts/video-soak.sh` | a 10-minute call with a share over a shaped network, then the no-media check (`SKIP_SOAK=1 ./scripts/test.sh` skips it) | §11 |
| `cargo test --workspace` | the core, the desktop's video engine and `tetherlink-signal` (signaling and group-call server); 8 people through the server is an ignored test that `test.sh` runs alone, as it needs the whole CPU | §7, §9, §10 |
| `./gradlew :protocol:test` | the phone's protocol against the desktop's (interop tests need the variables `test.sh` sets) | §7, §10 |

`test.sh` ends with a list of what passed and what was skipped, and why (coturn and a real phone
are always skipped: they need you).

### Echo test vectors
`testvectors/audio/` holds three synthetic speech-like recordings (16 kHz mono, made by
`cargo test write_test_vectors -- --ignored`; no real voices). `echo_reduction_on_test_vectors`
plays them through a simulated room (echo at about -3 dB after 35 ms or 2 ms, four reflections)
and the gate, and fails if a mode falls short. It measures the gate alone; on a real call the
WebRTC canceller runs first, so the total is higher. Last run (dB):

| Room delay | Echo reduction | Ducking | Look-ahead | Echo cut, caller alone | Your voice lost, you alone | Your voice lost, both | Echo cut, both |
|---|---|---|---|---|---|---|---|
| 35 ms | normal | on | 0 ms | 53.7 | 0.0 | 0.7 | 9.1 |
| 35 ms | normal | on | 40 ms | 53.7 | 0.0 | 0.5 | 9.3 |
| 35 ms | strong | on | 40 ms | 73.4 | 0.0 | 2.7 | 15.0 |
| 35 ms | normal | off | 40 ms | 29.7 | 0.0 | 0.4 | 8.4 |
| 35 ms | off | on | 40 ms | 24.0 | 0.0 | 0.2 | 0.7 |
| 35 ms | off | off | 40 ms | 0.0 | 0.0 | 0.0 | 0.0 |
| 2 ms | normal | on | 0 ms | 57.6 | 0.0 | 0.6 | 6.5 |
| 2 ms | normal | on | 40 ms | 57.6 | 0.0 | 0.7 | 9.2 |
| 2 ms | strong | on | 40 ms | 73.4 | 0.0 | 2.3 | 15.3 |
| 35 ms, mic 40 dB quieter | normal | on | 40 ms | 53.7 | 0.0 | 2.2 | 12.4 |
| 35 ms, mic 40 dB quieter | strong | on | 40 ms | 73.4 | 0.0 | 4.9 | 17.9 |

The quiet-microphone rows matter: a laptop's own microphone at a low level is what real calls
showed. Before the gate learned the speaker's leak, such a microphone lost 24 dB talking alone,
and on Strong was silenced entirely when both people talked. In this simulation the 40 ms
look-ahead no longer adds measurable echo reduction, because the gate now reacts within one
10 ms block; it is kept because real speakers and rooms can be slower, and it never made
results worse here.

Run `cargo test -p tetherlink echo_reduction -- --nocapture` to print the table again.

## 2. Install
Computer:

    ./scripts/build-deb.sh
    sudo apt install ./dist/tether-link_0.6.0_amd64.deb
Start **Tether Link** from the applications menu, not from a VS Code (snap) terminal, whose
environment makes GTK programs abort.

The installer asks how to connect and which port to use, and offers to open the port if ufw or
firewalld is on. Ask again with `sudo dpkg-reconfigure tether-link`. Later changes are under
Settings → Connection, which also writes a request for an administrator if the app cannot
change the firewall itself. Bluetooth needs no port.

Phone (USB debugging on):

    cd android
    ANDROID_HOME=~/Android/Sdk ./gradlew :app:assembleDebug
    adb install -r app/build/outputs/apk/debug/app-debug.apk

## 3. Set up the phone
Open Tether Link and tap **Allow** on each row. If Android says a setting is restricted:
App info → ⋮ → **Allow restricted settings**, then try again. On Samsung also check
Settings → Battery → Background usage limits → **Never sleeping apps**.

For **speaker on/off** during calls, Android has no settings screen. Once, over USB:

    adb shell appops set link.tether.app MANAGE_ONGOING_CALLS allow

This lets Tether Link see and control calls in progress; it uses that only for the speaker.
Undo with `default` in place of `allow`. Uninstalling also removes it.

## 4. Pair
On the computer choose **Show pairing code**; on the phone **Scan code**. Both must be on the same
Wi-Fi. Without a camera, type the address shown under the code and compare six digits.

## 5. Check
| # | Do | Expect |
|---|---|---|
| 1 | Wait after pairing | Chats appear within about 30 seconds the first time |
| 2 | Open the family RCS group | Text and the right sender names |
| 3 | Have someone text you | Desktop notification, badge and tray dot |
| 3b | Settings → Notifications → turn on Mute sounds, then get another text | The notification still appears, and this computer stays quiet |
| 4 | Answer with **Reply via Messages** | Google Messages sends it; check it says RCS there |
| 5 | Dismiss that notification on the phone, reply again | May work or fail; either way it must not go out as SMS |
| 6 | Open a chat with no notification | Button says **Send as SMS** |
| 7 | Group RCS chat with no notification | Cannot send, and says why |
| 8 | WhatsApp message | Under Notifications; Reply works |
| 9 | Call the phone | Banner with caller; try Silence, Decline, Answer on phone; during the call, **Turn speaker on** and **off** |
| 9b | **Calls**: pick a recent call or contact, or use the dial pad, then **Call** | The phone places the call; the call bar appears |
| 9c | During a call: Mute, Keypad, Speaker, Hold | Each works and the panel follows the phone |
| 9d | Settings → Connection: change the port while connected | The phone reconnects on the new port |
| 9q | Settings → Calls → This computer, Reduce echo Normal, speakers, then call someone | While the caller talks and you stay quiet, they do not hear themselves. When you talk, they hear you, including the ends of words. Settings → Calls shows headset-head-unit, 16000 Hz, 1 channel, headset=false, gate=normal, and state moving between open and gated |
| 9r | Open an RCS chat that says it cannot send; tap Open on phone | The phone shows a notification that opens that chat |
| 9p | Phone app → Call audio on the computer → Open Bluetooth settings | Opens the computer's own page with Calls and Audio (Samsung); elsewhere the list |
| 9q | Repeat that call with headphones plugged in before it starts | You still hear each other. The same line shows headset=true and gate=skip |
| 9g | Settings → Calls: choose This computer; answer a call from the computer | You hear the caller on the computer and they hear you |
| 9i | Delete a message and try Undo. Delete a chat, and several chats (Select) | The message can be undone. Chats disappear here with no follow-up note, and stay on the phone |
| 9j | New chat: type part of a name or number; add a new number; Choose people with checkboxes | Each becomes a recipient; two or more send as group MMS |
| 9k | Click a picture in a chat, the call bar or a call | Its contact card opens and can be edited |
| 9l | Right-click a chat: Mark as read, Mark as unread, Delete | Badge and list update |
| 9m | Contacts → ⋯ → Export (vCard and CSV) | File in Downloads; imports elsewhere |
| 9n | Contacts filter: Google, Phone, Apps | Counts match the phone |
| 9o | Find duplicates on two test contacts; Copy to phone and Move to Google on a test contact | One card; saved where chosen |
| 9h | Notifications → Dismiss all | Cleared on the phone too; ongoing ones stay |
| 9e | Contacts: add a test contact, edit it, give it a picture, delete it | Each change shows on the phone |
| 9f | Import pictures named after a contact or number | Matched; nothing is saved until you press Save |
| 10 | Turn the phone's Wi-Fi off and on | Reconnects without duplicate messages |
| 11 | Settings → Connection → **Pair by Bluetooth**, compare codes, then turn the phone's Wi-Fi off | "Connected by Bluetooth" within about two minutes |
| 12 | Settings → Unpair | Messages are gone from the computer |

For 4 to 6, use a contact who knows you are testing.

Logs: `adb logcat -s TetherLink` on the phone; run `tetherlink` in a normal terminal on the
computer. Neither logs message content.

## 6. Answering calls (manual)
Needs the phone paired by Bluetooth with Calls on, and "Manage ongoing calls" granted. Call the
phone from another phone each time. After each step, Settings → Calls → Recent call steps should
list what happened; `journalctl -t tetherlink` has the same lines.

1. Settings → Calls → When a call comes in: **Ask every time**. Call in. The call bar and the
   Calls screen show Decline, Answer on computer, Answer on phone, Answer on phone speaker. The
   desktop notification shows the answers and Decline.
2. Click **Answer on computer**. You talk through this computer. The Calls screen shows the audio
   switch on Computer and the meter: Caller and Your mic move, "Microphone lowered" shows while
   the caller talks, and "Delay added here" is under 150 ms in all. Hang up.
3. Call in, click **Answer on phone**. Audio is on the phone earpiece, not this computer. Hang up.
4. Call in, click **Answer on phone speaker**. The phone's speaker is on. Hang up.
5. During a call, use the switch: Computer → Phone → Phone speaker → Computer. Each move takes
   effect within about two seconds.
6. Call in and answer from the **notification** (Answer on computer). Same as step 2.
7. Call in and click **Decline**. The call ends and the caller goes to voicemail.
8. Set the default to **Phone speaker**. Call in: that button is highlighted. Set it back to Ask.
9. Turn Calls off for this computer in the phone's Bluetooth settings. Call in: Answer on
   computer is greyed out, saying Bluetooth calls are off, and is missing from the notification.
   Turn Calls back on.
10. With nobody on a call, Settings → Calls → **Find best delay**. It plays a short sound and
    reports the speaker-to-microphone delay and the delay it chose.
11. Settings → Calls → **Test microphones**. Stay quiet for a second, then count. Each microphone
    is listed best first with a verdict; Play replays it; Use for calls picks it.
12. On a call on computer speakers, try Echo reduction Off, Normal and Strong, and Noise
    suppression Low and High (each applies from the next call). Ask the caller whether they
    hear themselves.


## 7. Video calls (Phase 1)

Video calls go between Tether Link installs (computers and Android phones) that were paired as
**video contacts**. They do not need a phone link. Linux is the only desktop that was run.

### Automated
`./scripts/test.sh` runs them all; nothing real is captured:

- `core`: handshake, envelope, binding and safety number against `testvectors/video-v1.json`;
  pairing and call signaling between two installs over real TLS (`core/tests/vlink.rs`).
- `desktop` (`cargo test video::`): two str0m sessions carry numbered frames; two full installs
  pair, call, and carry pictures and a test tone both ways; a description whose DTLS fingerprint
  was changed after signing ends the call with "could not be verified"; DTLS refuses a certificate
  that is not the one in the offer; the jitter buffer; Opus at 16 kHz.
- `android/protocol` `PeerInteropTest`: the phone's Kotlin against the desktop's Rust
  (`core/examples/vpeer`): pairing by link both ways and by code, calls both ways with bound
  descriptions, a stranger never rings.
- `VideoCryptoTest`: the Kotlin crypto against the same vectors.

### Two copies on this computer (Linux)
Each copy has its own identity, contacts and settings (in a folder next to the normal one, named
after the copy), leaves the phone to the normal copy, and is not stopped by the single-copy rule.
`TETHERLINK_FAKE_MEDIA=1` sends a moving test pattern with a time stamp and a test tone instead
of the camera and microphone.

    cargo build -p tetherlink --features custom-protocol
    TETHERLINK_INSTANCE=a TETHERLINK_PEER_PORT=47121 TETHERLINK_FAKE_MEDIA=1 ./target/debug/tetherlink &
    TETHERLINK_INSTANCE=b TETHERLINK_PEER_PORT=47122 TETHERLINK_FAKE_MEDIA=1 ./target/debug/tetherlink &

In b: Video → Add contact. In a: Video → Add contact → Enter link or address → `127.0.0.1:47122`,
compare the codes, confirm in both. Then call.

**Self-test** (debug builds with the test pattern only): with `TETHERLINK_SELFTEST=callee` on b
and `TETHERLINK_SELFTEST=caller:127.0.0.1:47122` on a, the windows pair, call, answer and hang up
by themselves, and print a `SELFTEST {…}` line with call setup time, first picture, frames per
second and picture delay (the time stamp in the pattern, read back from the decoded picture).
Measured on this laptop (debug build, 1280×720 test pattern, loopback, three runs): call set up
231 to 307 ms after pressing call (this includes up to 200 ms of the self-test's own polling
before it answers), first picture 253 to 408 ms, picture delay median 21 to 23 ms and 90th
percentile 26 to 31 ms, 28 frames per second. These are loopback numbers: no Wi-Fi, no camera,
no real sound devices.

### Manual matrix (needs you)
Pair each pair of devices once (Video → Add contact; phone: main screen → Video calls). Then, for
each of **laptop ↔ phone**, **laptop ↔ another Linux computer**, **phone ↔ another Android phone**:

1. Video call A → B. B rings: full screen (phone, also over the lock screen) or the incoming-call
   screen and a notification (computer). Answer. Both see and hear each other; the lock shows;
   the time counts. Talk with speakers on: the other side should not hear themselves.
2. Mute, camera off and on, Flip (phone), Speaker/Earpiece (phone), Devices → speaker and
   microphone (computer), Full screen (computer), drag the self-view. The other side shows
   "is muted" and "camera is off".
3. Audio-only answer, and an audio call. No camera light on either side.
4. Decline; let it ring out (45 s, "No answer"); call a device that is off ("Not online"); call
   while already in a call ("Busy").
5. Hang up from each side. The call log on both shows it.
6. Rename a contact, compare the safety number on both screens, tick "match", remove a contact
   (asks first). After removal, calls between them do not ring.
7. Keyboard (computer): M mute, V camera, F full screen, Ctrl+Shift+H hang up; Enter answers,
   Shift+Enter answers without camera, Esc declines.

### Phone calls and video calls (manual)
1. During a video call on the phone, receive a phone call: answering it puts the video call on
   hold. The phone shows "On hold during a phone call" and stops sending sound; the other side
   only hears silence. Hang up the phone call: the video call continues.
2. While a phone call is ringing or active, a video call to the phone or to the paired computer
   gets "Busy".
3. During a video call on the computer, a phone call through the phone link still rings there as
   before; once it is answered, the video call is on hold (microphone off) until it ends.

### Not tested yet
- Windows and macOS: the window's own WebRTC is used there. Written, but in Phase 1 not even
  compiled (no Windows or macOS toolchain here; CI builds them when pushed).
- A real camera on this laptop, and the AppImage (which bundles no GStreamer plugins for capture).
- Any phone: no phone was connected while Phase 1 was built, so the Android side has only been
  compiled and its signaling tested on the JVM against the desktop.

## 8. Screen sharing (Phase 2)

Either side of a call can share: computer → phone, phone → computer, computer → computer, phone →
phone. Only one picker ever chooses what is shared (the system's), and nothing is captured
before it. Nobody can control a shared screen; that is not built.

### Automated
`./scripts/test.sh` runs these; nothing real is captured:

- `desktop/src/share.test.js`: the share steps (a cancelled picker sends `cancelled` and captures
  nothing; stop ends every track and sends `off`), the size cap and the viewer's words.
- `cargo test video::`: the screen is a third media line, camera and screen frames arrive apart in
  both directions; a share stops and starts again without a new offer.
- `PeerInteropTest`: share states both ways between the phone's Kotlin and the desktop's Rust.
- `scripts/video-loopback.sh` (below), skipped with a note when Xephyr is missing.

### Two copies, one command
    scripts/video-loopback.sh          # in a hidden nested display (Xephyr), about a minute
    scripts/video-loopback.sh --show   # the same, with the two windows on this desktop

Two copies with new identities in temporary folders pair, call, and the caller shares a
fictional desktop (drawn windows and text; no real screen): first the picker is cancelled, then
a share of 8 s, a stop, and a share of 4 s. It prints frames per second and picture delay, and
checks: the call connected; a cancelled picker sent nothing and the viewer was told; both shares
arrived; the second share started after the stop; the picture was cleared after each stop.

Measured on this laptop (debug build, 1920×1080 share at 15 fps, loopback, five runs): sent 14.5
fps, received 14.2 to 14.5 fps; picture delay median 39 to 46 ms. The 90th percentile is 570 to
640 ms because of the first one or two seconds of each share (median about 400 ms there, while
the bandwidth estimate catches up with the large first pictures); after that the median is 38 ms
and the 90th percentile 48 ms.

### Self-test plan (needs you for the steps marked "you")
Result for each step: pass, fail, or not run. Status at the end of Phase 2:

| # | Step | Result |
|---|------|--------|
| 1 | Computer → computer, two copies (`video-loopback.sh`): cancel, share, stop, share again | **pass** (synthetic) |
| 2 | Phone → computer (Android emulator): consent Cancel → computer sees "cancelled sharing", nothing projected | **pass** (emulator) |
| 3 | Phone → computer: consent "entire screen" → the computer receives the phone's screen; phone shows "You are sharing", notification "Sharing your screen with …" with Stop sharing | **pass** (emulator) |
| 4 | Phone: rotate while sharing; switch to another app and back | **pass** (emulator; rotation changed the capture to landscape) |
| 5 | Phone: Stop sharing from the notification, and from the banner in the call → projection gone, service back to camera and microphone | **pass** (emulator) |
| 6 | Phone: an incoming phone call (fictional 555-0100) while sharing → share stops at once, computer sees "paused" | **pass** (emulator) |
| 7 | Computer → phone: the phone shows the shared screen, Fit to screen, Fit to width, Stop viewing; "stopped sharing" after the stop | **partly**: picture and buttons seen on the emulator; the "stopped sharing" words on the phone were not checked |
| 8 | Phone pinch-zoom and pan | not run (needs two fingers; emulator taps only) |
| 9 | Ubuntu on Wayland: Share → the system picker; choose a **window**; cancel once | not run (you) |
| 10 | Ubuntu on Xorg: the same | not run (you) |
| 11 | "Show the pointer" on and off; 5 and 30 fps; 720p and 1440p | not run (you) |
| 12 | The small "You are sharing" bar is visible above other windows; its Stop works; tray Stop sharing; notification Stop sharing | not run (you; the bar window is black in the nested display) |
| 13 | A real phone: steps 2 to 8, plus Android stopping the share itself (the status-bar chip's Stop) | not run (no phone connected) |
| 14 | Phone → phone | not run (one emulator) |
| 15 | Windows, macOS | not run (compiles in CI only; never run) |

For steps 9 to 12, share only a window or screen without anything private on it, and do not save
screenshots of the real desktop.

Emulator measurement (Android 16 emulator, software rendering, through its network address
translation): phone → computer 196 pictures in about 100 s, so 1.9 fps on average. Android only
sends a picture when the screen changes, and this emulator draws its own screen slowly (its
camera ran at 8 fps), so this says nothing about a real phone. Delay could not be measured: the
phone's clock and the computer's are different.

## 9. Calls across the internet (Phase 3)

Nothing in this section talks to a server on the internet: every server runs on this computer.
Where the servers come from and what they learn: docs/VIDEO_SELFHOST.md, docs/VIDEO_PRIVACY.md.

### Automated
`./scripts/test.sh` runs these:

- `core/tests/signal.rs`, against the real signaling server in the same process: a call set up
  only through the server; a changed envelope is refused by the receiver (the call ends with
  `verify`); a contact not on the server is "not online" in under 5 s; a stranger never rings and a
  room stays with its two identities; too many messages are slowed down and big ones refused; the
  Test button's failures in words (nothing answers, name not found, different certificate).
- `core/tests/vlink.rs`: a dead address next to a live one does not hold up a call.
- `cargo test video::` (desktop): the STUN/TURN messages against RFC 5769's sample; STUN finds the
  mapped address and says when a server does not answer; a call forced through a TURN relay
  carries camera and screen frames both ways; a wrong TURN password is said in words; the TURN
  password never appears in debug output.
- `PeerInteropTest` (the phone's Kotlin against the desktop's Rust and the real
  `tetherlink-signal`): a call each way through the server only (with a share state), a contact
  not on the server is "not online", a server with another certificate is refused in words.
  `SignalUrlTest`: addresses, local addresses, failures in words.
- `desktop/src/netvideo.test.js`: server lists, ICE servers, path words.
- `scripts/video-loopback.sh` and `scripts/video-loopback.sh --internet` (below).

### Two copies, one command

    scripts/video-loopback.sh              # same network: found by mDNS, direct
    scripts/video-loopback.sh --internet   # a local signaling server and TURN relay, relay only

Both runs: the copies find each other through Add contact > Nearby (mDNS), pair, call and share
(the Phase 2 steps). The default run checks both sides say "Connected over your Wi-Fi". The
`--internet` run starts `tetherlink-signal` and a test TURN server
(`desktop/src-tauri/examples/turn-test-server.rs`, the `turn` crate, not coturn) on this computer,
sets the call up only through the server and sends the media only through the relay, then
checks: both sides say "Connected through a relay"; the server relayed the setup; its output has
no IP address. `KEEP=1` keeps the logs (synthetic content only).

Measured on this laptop (debug build, December 2026): same network, set up in 232 ms, first
picture 332 ms; through the server and relay, set up in 430 ms, camera 28 fps, picture delay
median 21 ms, share 14.4 fps received.

### Self-test plan (needs you for the steps marked "you")
Status at the end of Phase 3:

| # | Step | Result |
|---|------|--------|
| 1 | Two copies, same network, no server: found nearby, call, share, "Connected over your Wi-Fi" | **pass** (synthetic) |
| 2 | Two copies through a local signaling server only, relay only; share; server output without addresses | **pass** (synthetic) |
| 3 | Android emulator, Settings: TURN Test "TURN relay allocated", STUN Test "STUN reached", signaling Test "Signaling server reachable" (servers on this computer) | **pass** (emulator) |
| 4 | Android emulator → computer with "Calls only through the relay": "Connected through a relay" on both; the computer's synthetic screen share arrives on the phone | **pass** (emulator) |
| 5 | Phone → computer share through the relay | not run (the emulator's share was run in Phase 2, not through a relay) |
| 6 | Computer → computer across two real networks (for example home Wi-Fi and a phone hotspot) with your own STUN server: "Connected over the internet" | not run (you) |
| 7 | The same with a strict network or "Calls only through the relay" and your own coturn | not run (you; coturn is not installed here) |
| 8 | A real phone on mobile data calling a computer at home, through your signaling server and relay; share each way | not run (you) |
| 9 | Unreachable servers: wrong STUN port, wrong TURN password, signaling server stopped → each Test button and a call say what is wrong in words, and a call to someone offline says "not online" | **pass** (automated: the same functions the computer's Test buttons call); the buttons themselves not pressed on the computer; phone: signaling words automated, TURN words seen in the emulator |
| 10 | "Local network only" on: no server is contacted; contacts at internet addresses are not dialled | partly: the local-address check is tested; that no server is contacted was checked by reading the code only |
| 11 | `tetherlink-signal` in Docker | not run (Docker's service is off; building would download images) |
| 12 | Windows, macOS | not run |

For steps 6 to 8, use servers you run, keep their real passwords out of the repository, and share
test content only.

## 10. Group calls (Phase 4)

Everything here runs on this computer with synthetic pictures and sound. What a group call can
and cannot do: [LIMITS.md](LIMITS.md); who learns what: [VIDEO_PRIVACY.md](VIDEO_PRIVACY.md); running
the group-call server: [VIDEO_SELFHOST.md](VIDEO_SELFHOST.md) §1b.

### Automated
`./scripts/test.sh` runs these:

- `core/src/conf.rs` and `core/tests/conf.rs` (the room rules, and real installs in one process):
  four people in a mesh and a fifth refused; a guest waits until let in, is shown as a guest, and
  a removed guest gets no new key and cannot knock again; only the host can change the room, and
  a locked room refuses knocks; changed or expired invite links are refused before anything is
  sent; a guest on another network joins through the signaling server; a one-to-one call becomes
  a group call; a roster entry whose certificate does not match its fingerprint is dropped.
- `core/src/sframe.rs`: a frame round trip, a changed frame refused, a new key locks out whoever
  only had the old one, join tokens (refused when another device's, expired, changed, or checked with another secret).
- `cargo test video::` (desktop), real str0m sessions on loopback:
  - **four in a mesh**: everyone gets everyone's numbered pictures and test tone on that person's
    leg; one shares a synthetic screen, the others get it as a screen, nothing after Stop; the host
    removes one: a new key for the rest, the removed one receives nothing more;
  - **three through the group-call server** (`tetherlink-signal`'s SFU in process): everyone gets
    everyone on their seat; every frame the server forwarded is recorded there and checked: none
    shows the picture in clear, none opens with another key, all open with the call's key; after a
    removal, frames under the new key do not open with the removed person's key;
  - **eight through the server** (the tested maximum) and a ninth refused. Sixteen media
    sessions need the whole CPU, so `test.sh` runs this one on its own after the rest; it allows
    at most two late pictures out of 25 per person (seen once right after the other heavy tests;
    alone it has been 25 of 25 every run).
- `tools/tetherlink-signal/tests/binary.rs`: the real binary refuses a `CHANGE_ME` secret, and
  with `--sfu` answers the Settings test with the right secret and refuses another.
- Kotlin: `ConfTest` (the same room rules on the phone) and `ConfInteropTest` (the phone's Kotlin
  against the desktop's Rust): the desktop invites the phone with one tap and they chat; the phone
  hosts and the desktop joins with a link through the waiting room, as a guest; the phone refuses
  room changes from anyone but the host, and a removed desktop gets no new key; a phone stays in a
  call moved to a real `tetherlink-signal --sfu` (throwaway secret), gets its token and frame key,
  and the server accepts the token.
- By hand, with an emulator (not in `test.sh`: it needs the emulator and a display): a desktop copy
  with `TETHERLINK_SELFTEST=host-sfu`, `TETHERLINK_FAKE_MEDIA=1` and its own data folder holding
  `config.json` (`sfu_server`, `signal_server`) and `sfu-secret`; the emulator set to the same
  signaling server, pairs through Nearby and answers. December 2026: the phone was seated about
  2.2 s after the move in 5 of 7 runs, the computer showed the phone's camera at 6 to 8 pictures a
  second (translated ARM code on an x86 emulator), the phone showed the computer's test pattern,
  every encryptor and decryptor reported OK, and the phone left about 20 s after the host quit.
  In 2 runs, right after the phone had left a stale call, the computer never showed the call as
  connected to the server; not understood yet, not seen again in 5 later runs.
- `desktop/src/demo/demo.test.js`: demo mode answers every group-call command.

Measured on this laptop (debug build, December 2026, loopback): eight through the server, 25
numbered pictures each, 200 frames forwarded, every one of the 56 sender/receiver pairs got 25 of
25, in about 3 s including set-up.

### Self-test plan (needs you for the steps marked "you")
Status at the end of Phase 4:

| # | Step | Result |
|---|------|--------|
| 1 | Four installs in a mesh, a fifth refused, a guest in the waiting room, a removal with a new key, a share | **pass** (automated, loopback, synthetic) |
| 2 | Three installs through the group-call server with frame encryption; a frame recorded on the server does not open without the key | **pass** (automated, loopback, synthetic) |
| 3 | Eight through the server, a ninth refused | **pass** (automated, loopback, alone on the CPU) |
| 4 | Two computers and your phone in a mesh: invite with one tap, the phone's grid, chat, raise hand, mute-all, remove; a share from a computer and, if possible, from the phone | not run (you) |
| 5 | The group-call server on another computer and two computers through it across real networks | not run (you) |
| 6 | A phone in a call through the server (Phase 5: it joins as a member; an older phone app declines and says why) | **pass** (automated, Kotlin against the desktop core; by hand on an emulator, see above); not seen on a real phone |
| 7 | Screen readers (Orca, TalkBack) in the group-call window | not run |
| 8 | Windows, macOS | not run (they have no group calls) |

## 11. Picture quality, Call details and long calls (Phase 5)

Synthetic pictures, tone and screens only. The measured numbers and what they mean are in
[VIDEO_DESIGN.md](VIDEO_DESIGN.md), "Phase 5 status".

### Automated
`./scripts/test.sh` runs these and ends with a list of what passed and what it skipped, and why:

- `desktop/src/adapt.test.js`, `desktop/src/details.test.js` and the Kotlin `QualityTest`: the
  same rules on both platforms (Settings limits, data saver, a share keeps its size and drops
  pictures a second first, sound-only fallback with its hold and retry times, the Call details
  lines, relay addresses shown only in part).
- **No media left behind**: `scripts/check-no-media.py` after every loopback and soak run (no
  session descriptions, ICE candidates, long encoded blobs or media files in the logs or the data
  folders, and no app file changed elsewhere), and `LogWatch` in the Kotlin interop tests (every
  line the phone's protocol logs).
- **Soak** (`scripts/video-soak.sh`, about 12 minutes; `SKIP_SOAK=1` leaves it out, listed as
  skipped): two copies in a 10-minute call over the app's own shaper (3% loss, 40 ms delay each
  way, no sudo), with a two-minute share in the middle.
- Skipped and said so: the loopback and soak runs without Xephyr or a desktop session; a real
  coturn relay (needs Docker); anything on a phone (below).

### By hand on an emulator (not in `test.sh`)
- Sound-only fallback on the phone: a debug build reads an estimate from
  `files/test-bwe` (`run-as link.tether.app sh -c 'echo 100000 > /data/data/link.tether.app/files/test-bwe'`).
  December 2026: the camera paused about 6 s later with the note on the call screen, the computer
  showed "pictures are paused", and the camera came back about 9 s after the file was removed.
  The emulator's own network shaping does not reach its Wi-Fi, so this was not tried with a
  real slow network.
- Call details on the phone in a call with a desktop copy: local network, about 12 ms round
  trip, the phone's camera 270×480 to 360×640 at 5 to 7 pictures a second (translated ARM code
  on an x86 emulator), software encoder, receiving 1280×720.
- Demo scenes and screenshots: `scripts/screenshots.sh` (desktop in Playwright, Android on the
  emulator), then `scripts/scrub-check.py` on every picture.

### Self-test plan (needs you for the steps marked "you")

| # | Step | Result |
|---|------|--------|
| 1 | 10-minute call with a share over 3% loss and 40 ms delay: stays up, no creeping delay, no growing memory | **pass** (automated, loopback) |
| 2 | 5% and 15% loss, 500 kbit/s and 2 Mbit/s caps: what happens, and whether shared text stays readable | measured, see VIDEO_DESIGN.md |
| 3 | Nothing about a call in logs or on disk | **pass** (automated, desktop and the phone's protocol) |
| 4 | Call details on both, numbers plausible | desktop: loopback; phone: emulator |
| 5 | Phone: a slow real network pauses the camera and sound continues; Picture quality choices take effect | fallback only with the debug override; you, on a real phone |
| 6 | Phone: hardware encoder chosen (Call details says "hardware") | not run: the emulator has only software (you, on a real phone) |
| 7 | Phone battery over 10 minutes: a video call, and a share to the computer | not run (you, on a real phone) |
| 8 | Latency with a real camera and microphone (a clock filmed, a clap recorded) | not run (you) |


## 12. The phone app's own Chats (phone UI, Phase 1)

Plan and status: [PHONE_UI.md](PHONE_UI.md). The phone is a companion: Google Messages stays the
default texting app.

### Automated
- `UiTest` (in `./gradlew :protocol:test`, so in `test.sh`): the phone's chat rules (links, send
  choices, grouping by day and sender, phone formatting, recipient suggestions, colours) with the
  desktop's own cases from `lib.test.js`.

### On the emulator (run, December 2026; not in `test.sh`)
Texts from test numbers with `adb emu sms send 5550123 "…"`, permissions granted with `pm grant`:
- the chats appear in the list, live, with unread counts; a link is underlined and opens;
- a reply is sent as SMS and Android stores it in the chat; a new chat to a new number (555-0188,
  555-0199) is sent, stored, and opens;
- opening a chat clears its unread count and a newer message brings it back (1, then 0 after
  opening, then 1 again);
- hiding a chat removes it; a new message brings it back showing only that message;
- demo scenes (`--es demo chats|chat|chat-picture|chat-group|chat-rcs|chats-select|chat-new`) in
  light and dark, in `scripts/screenshots-android.sh`.

### Self-test plan (you, on your phone)

| # | Step | Status |
|---|---|---|
| 1 | Chats lists your real chats with names and pictures; search finds one by name and by text | not run (you) |
| 2 | Send an SMS to yourself or a friend who agreed; it shows as sent, and in Google Messages too | not run (you) |
| 3 | An RCS chat with a fresh notification: "Reply via Messages" sends it; after dismissing the notification the chat says so | not run (you) |
| 4 | A group MMS chat: the sender's name shows on each message; "Send as group MMS" works | not run (you) |
| 5 | A picture message: it shows; tap opens it large; long-press saves it to Downloads | not run (you) |
| 6 | Mark read: the Google Messages notification for that chat is cleared | not run (you) |
| 7 | With the computer connected, texts sent from the computer still work (the shared send path) | not run (you) |

## 13. The phone app's own Calls and Contacts (phone UI, Phase 2)

### Automated
- `UiTest`: contact search, the checks before saving, duplicates and list letters, with the
  desktop's own cases from `lib.test.js`.

### On the emulator (run, December 2026; not in `test.sh`)
Fictional numbers only; the test contacts and picture were removed afterwards:
- a missed call (`adb emu gsm call 5550111`, then `gsm cancel`) shows in Recent and Missed;
  "Add to contacts" from it saves a contact that Android stores, and the call then shows its name;
- favorite, edit (adding an e-mail), and delete change Android's contacts;
- the dial pad places a call through the Phone app; the call log shows it as outgoing;
- two contacts with the same full name are found as duplicates and merged into one;
- a picture chosen in the photo picker is saved to the contact and shown;
- Message on a contact opens a new chat to that person;
- demo scenes `calls`, `calls-missed`, `calls-dial`, `contacts`, `contact`, `contact-edit`,
  `contact-new`, `contacts-duplicates`, light and dark.

### Self-test plan (you, on your phone)

| # | Step | Status |
|---|---|---|
| 1 | Calls lists your recent calls with names and pictures; Missed shows only missed ones | not run (you) |
| 2 | Call back from Calls, and from the dial pad; the Phone app takes the call | not run (you) |
| 3 | Contacts lists Google and phone contacts; the chips count them; search finds by number | not run (you) |
| 4 | Edit a test contact you made: change, favorite, picture; Google Contacts on the web shows it | not run (you) |
| 5 | Move a test contact from Google to the phone and back | not run (you) |
| 6 | Find duplicates on your real list: check the groups make sense before merging any | not run (you) |
| 7 | A video contact with the same name as a phone contact shows Video on its page | not run (you) |

## 14. The phone app's own Notifications (phone UI, Phase 3)

### Automated
- `NotifsTest`: kinds, sign-in codes, rules (most specific wins, keep), the sweeper, links, what
  is learned and the suggestions, with the cases of `kinds.rs`, `patterns.rs` and `lib.test.js`.
  The new case "Your code is 482913." is in `kinds.rs` too.

### On the emulator (run, December 2026; not in `test.sh`)
Test notifications posted with `adb shell cmd notification post`, and a test text:
- they appear, sorted ("Your code is 482913." as Sign-in codes), with the kind filters;
- Reply on a Google Messages notification sent the text; Android stored it as sent to 555-0177;
- Dismiss clears it from the phone's shade; History shows "Dismissed in Tether Link";
- a rule "Everything from Shell, right away" cleared the ones showing and each new one within a
  few seconds, and still did after the app was restarted;
- Open chat opened the matching chat; Open in Messages brought Google Messages forward;
- History keeps a code's kind but not the code;
- demo scenes `notifs`, `notifs-rule`, `notifs-rules`, `notifs-history`, light and dark.

### Self-test plan (you, on your phone)

| # | Step | Status |
|---|---|---|
| 1 | Your real notifications are listed and sorted sensibly; note any kind that is wrong | not run (you) |
| 2 | Reply to a WhatsApp or Messages notification from the tab | not run (you) |
| 3 | Open in the app opens the right screen of that app | not run (you) |
| 4 | A rule for a noisy app clears it while the computer is off | not run (you) |
| 5 | After a few days, Suggestions offers something sensible (or nothing) | not run (you) |
| 6 | History: turning it off deletes it; Clear deletes it | not run (you) |

## 15. Phone app accessibility (phone UI, Phase 4)

Run on the emulator, December 2026; not in `test.sh`:
- every demo scene of the four tabs and the video screens was read from the accessibility tree
  (`uiautomator dump`): no tappable or switchable control without a label, and each switch reads
  with the words beside it;
- tap targets are at least 48 dp, except buttons cut off at the screen's edge in a screenshot;
- at text size 200% (`settings put system font_scale 2.0`): Chats, a chat, Calls, the dial pad,
  a contact, the edit form, Notifications and Auto-dismiss stay readable, nothing overlaps, and
  the tab bar names its icons.

Not run: TalkBack driven by hand, Switch Access, and a real phone.
