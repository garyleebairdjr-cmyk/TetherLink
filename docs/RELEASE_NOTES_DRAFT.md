# Tether Link 0.6.0 (draft release notes)

Answer calls where you want them. When the phone rings, Tether Link now asks: **Answer on computer**,
**Answer on phone**, or **Answer on phone speaker**, and you can switch at any time during the call.

![Incoming call](screenshots/desktop/desktop-24-call-incoming.png)

## What's new

- **Calls on the computer** sound better: echo reduction that no longer cuts off a quiet laptop
  microphone, noise suppression with an optional neural filter (RNNoise), automatic voice level,
  mic ducking, and a live level meter.
- **Test microphones** ranks every microphone on the computer so you can pick the best one.
- **Notifications** are sorted by kind, can be cleared automatically by rule, and each one links to
  its chat, a call back, or the app on the phone.
- **Settings backups** as JSON, password-encrypted JSON or CSV, and daily automatic copies.
- **More Linux packages**: `.rpm` and AppImage next to the `.deb`.

The full list is in [CHANGELOG.md](../CHANGELOG.md).

## Downloads

| File | For |
|---|---|
| `tether-link_0.6.0_amd64.deb` | Ubuntu, Debian and derivatives (tested) |
| `Tether.Link-0.6.0-1.x86_64.rpm` | Fedora, openSUSE (not tested) |
| `Tether.Link_0.6.0_amd64.AppImage` | Other Linux (not tested; cannot open the firewall port for you) |

Windows and macOS installers are not part of this release. They compile and can be built with the
*Release build* workflow, but have not been tested and have no Bluetooth or call audio yet.

The phone app is still installed from a debug build over USB; see `docs/TESTING.md`.

## Known issues

- **Echo on speaker calls.** On a call through the computer's own speakers, the caller may still
  hear some echo, mostly when you both talk at once. Headphones avoid it. Try Echo reduction Strong
  or lower the speakers.
- **Call delay.** The caller's voice is held back 40 ms by default (Settings → Calls → Speaker
  delay) so echo reduction can act in time. **Find best delay** measures your speakers.
- **Bluetooth Calls must be on** for this computer in the phone's Bluetooth settings; the app warns
  when it is off.
- GNOME shows at most three buttons on a notification, so the ringing notification shows the three
  most useful answers; all of them are on the call screen.

## Upgrading

Install over 0.5.7; settings, pairing and messages are kept. Update the phone app to 0.6.0 as well:
answering and switching calls from the computer needs it. Pairing stays as it is.

---

# Tether Link 0.7.0 (proposed; draft section, not published)

**Video calls and screen sharing, free, with no account (beta).** Call other people who use
Tether Link on a computer or an Android phone, share your screen with them, or hold a group call.
Everything is encrypted end to end; on the same network nothing else is needed, and across the
internet you use servers you run yourself.

## What's new

- **Video and audio calls** with contacts you pair once by QR code or a 6-digit code. Both people
  must have Tether Link: on both Android phones for a phone-to-phone call, or on a computer.
- **The phone app as a full app**: Chats, Calls, Contacts, Video and Notifications on the phone
  itself, with Settings behind the gear (beta, run on the Android emulator).
- **Screen sharing both ways**: a window or the whole screen from the computer, the phone's screen
  from Android. View-only.
- **Group calls**: up to 4 people directly, up to 8 through your own group-call server; invite
  links, a waiting room, chat, raised hands. Phones join server calls.
- **Calls across the internet** with your own STUN, TURN and signaling servers
  ([VIDEO_SELFHOST.md](VIDEO_SELFHOST.md)); what each can see: [VIDEO_PRIVACY.md](VIDEO_PRIVACY.md).
- **Picture quality** that adapts to the connection, and **Call details** for the numbers.

## Known issues

- Only Ubuntu (`.deb`) and the Android emulator were run with video. Windows and macOS have
  two-person calls only, written but not compiled with video or run; no group calls there.
- On a poor connection (15% loss) pictures can stall for a few seconds; on 500 kbit/s the camera
  drops to a few pictures a second. Sound stays clear.
- Through a group-call server each sender sends one quality (no simulcast).
- A call rings only while Tether Link runs on the device called (no push service).
- No iPhone version yet: it is coming, not built, and has no date, so iPhone users cannot be
  called ([IOS.md](IOS.md)).
- Occasionally a computer hosting a server group call never shows it as connected (seen in 2 of 7
  test runs); hang up and call again.

## Upgrading

Install over 0.6.0; settings, pairing and messages are kept. Both people need this version for
video calls; an older phone app declines group calls through a server and says why.
