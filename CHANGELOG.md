# Changelog

## Next version (proposed 0.7.0, not released yet)

### Video calls and screen sharing (beta)
- **Video and audio calls** between Tether Link users on a computer or an Android phone, with no
  account. Contacts pair once with a QR code or a 6-digit code; calls are encrypted end to end
  (DTLS-SRTP bound to the paired identities). Mute, camera off, audio only, camera and microphone
  pickers, front and back camera on the phone, call log.
- **Screen sharing both ways**: a window or the whole screen from the computer (the system's
  picker), the phone's screen from Android; zoom and pan on the phone; view-only.
- **Across the internet** with servers you run yourself: STUN, a TURN relay, and the new
  `tetherlink-signal` signaling server; none by default. "Calls only through the relay" hides
  your address from the other person.
- **Group calls**: up to 4 people directly, up to 8 through `tetherlink-signal --sfu` with every
  frame encrypted end to end; invite links and QR codes, a waiting room, chat, raised hands, mute
  everyone, remove, lock. Phones join server calls as members.
- **Picture quality** adapts to the connection (sound first; a share keeps its sharpness and
  drops pictures a second; the camera pauses on a very slow link), with limits in Settings and
  on the phone's Picture quality screen. **Call details** on both.
- Settings → Video calls and Video calls and the internet; a switch to turn off all pop-ups.

### The phone app as a full app (beta)
- Tabs as on the computer: **Chats, Calls, Contacts, Video, Notifications**; pairing,
  permissions and call audio move to **Settings** (the gear). Tether Link stays a companion:
  Google Messages and the Phone app remain the defaults.
- **Chats**: the phone's texts with search, unread, pictures, links, group MMS, replies through
  Google Messages' notification for RCS, new chats, mark read or unread, hide.
- **Calls**: the call log with filters, call back, text, video, add to contacts, a dial pad.
- **Contacts**: favorites and A to Z, details, add, edit, delete, pictures, copy or move between
  the phone and Google, find and merge duplicates.
- **Notifications**: sorted by kind, reply, open, dismiss, auto-dismiss rules kept on the phone
  (they work without the computer), suggestions from how you handle each app, a week's history.

### Fixes
- A sign-in code at the end of a sentence ("Your code is 482913.") is now sorted as a sign-in
  code on the computer too; before, the full stop hid it.
- Group calls: the computer could freeze when two people's connections in a group call were set
  up at the same moment (two locks taken in opposite orders). Found as a test that hung for 25
  minutes on a busy machine.
- Group calls: two members could end up never seeing or hearing each other. A call-setup
  message that arrived just after a newer one was thrown away as a replay; it is now accepted,
  once, if it is at most 64 messages late, on the computer and the phone.

### Development
- Two-copy loopback, measurement and 10-minute soak scripts (`scripts/video-*.sh`), a check that
  no media, session descriptions or addresses reach logs or disk, and `test.sh` lists what it
  skipped and why.
- Demo scenes and screenshots for every video screen, with drawn test pictures.

## 0.6.0 (not released yet)

### Calls
- An incoming call offers **Answer on computer**, **Answer on phone** and **Answer on phone speaker**,
  on the call screen, the call bar and the desktop notification. Settings → Calls can make one of them
  the default instead of asking.
- During a call, switch between Computer, Phone and Phone speaker at any time.
- Call audio on the computer works when PipeWire gives the phone's call as streams (the hands-free
  role), not only as a Bluetooth card profile.
- Echo: a gate after the WebRTC canceller learns how much of the speaker reaches the microphone and
  quiets the microphone only while the caller's voice would leak, so a quiet laptop microphone is no
  longer cut off. Echo reduction Off, Normal or Strong; Mic ducking; Speaker delay with **Find best
  delay**.
- Noise suppression Off, Low or High; High adds RNNoise.
- **Even out my voice level** (automatic gain, on by default).
- **Test microphones** records every microphone at once and ranks them, with playback.
- A live level meter on the call screen, and **Recent call steps** in Settings → Calls for when a call
  does not go as expected (times only, never numbers or addresses).
- The app no longer stops responding while call audio starts.

### Notifications
- Phone notifications are sorted into kinds (sign-in codes, messages, calls, deliveries, promotions
  and more) with a filter per kind.
- Auto-dismiss rules per kind or per app, from Settings or from any notification, and suggestions
  learned from how you handle each app's notifications.
- Each notification links to its chat, a call back, or the app on the phone.

### Settings and app
- Back up settings as JSON, password-encrypted JSON or CSV, and import any of them. A copy of the
  settings is kept each day for the last ten days, and can be restored.
- A warning when Calls is off for this computer in the phone's Bluetooth settings.
- Quit Tether Link from the window, the tray, the desktop entry and the phone.

### Release and development
- Demo mode with fictional data (`--demo`, `TETHERLINK_DEMO=1`, `?demo`; debug Android builds with
  `--es demo <scene>`).
- `scripts/screenshots.sh`: every desktop and Android screenshot from demo mode, checked by
  `scripts/scrub-check.py` for anything that looks like real personal data.
- `.rpm` and AppImage packages; a manual GitHub workflow builds Linux, Windows (MSI, NSIS) and macOS
  (universal DMG) installers as artifacts, signed when signing secrets are set.
- Windows and macOS builds compile (Bluetooth and call audio stay Linux-only).
- Android release builds read their signing key from `~/.gradle/gradle.properties` or the
  environment.

## 0.5.7 and earlier

See the [releases page](https://github.com/garyleebairdjr-cmyk/TetherLink/releases) and the git history.
