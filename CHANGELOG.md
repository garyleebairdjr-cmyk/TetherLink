# Changelog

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
