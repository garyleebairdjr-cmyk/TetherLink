# Tether Link

Read and answer your Android phone's texts, notifications, and calls from your computer.
Free software ([GPL-3.0](LICENSE)). No account, no cloud server, no tracking, and no ads.
The phone and the computer talk to each other directly, and the connection is encrypted.

[![Watch the 1-minute introduction video](docs/media/tether-link-intro-poster.jpg)](docs/media/tether-link-intro.mp4)

Version 0.6.0. Developed and tested on Ubuntu with an Android phone. Windows and macOS builds compile but are untested.

| Chats | Incoming call | Notifications |
|---|---|---|
| ![A chat with a picture message](docs/screenshots/desktop/desktop-13-chat-mms-picture.png) | ![Incoming call with Answer on computer, on phone, or on phone speaker](docs/screenshots/desktop/desktop-24-call-incoming.png) | ![Phone notifications sorted by kind](docs/screenshots/desktop/desktop-19-notifications.png) |

More in [docs/screenshots](docs/screenshots/INDEX.md). Every name, number and message in them is made up.

## Platforms

| | Texts and notifications | Calls (answer, decline, dial) | Call audio on the computer | Bluetooth connection | Status |
|---|---|---|---|---|---|
| Ubuntu / Debian (.deb) | Yes | Yes | Yes | Yes | Tested |
| Fedora and other Linux (.rpm, AppImage) | Yes | Yes | Yes | Yes | Built, not tested |
| Windows 10/11 (.msi, .exe) | Yes | Yes | No | No | Compiles, not tested |
| macOS 11+ (.dmg) | Yes | Yes | No | No | Compiles, not tested |
| Android 10+ (phone) | | | | | Tested; no store listing yet |
| iPhone | No: iOS gives apps no access to texts, calls or notifications. See [docs/IOS.md](docs/IOS.md). | | | | |

## What it does

- Shows your text messages and lets you reply. SMS and MMS send from the computer. RCS can be read when Google Messages has copied it into Android's message store. Replying to RCS goes through the Google Messages notification, or the app says when it cannot.
- Mirrors notifications, including replies where Android allows them. Each one links to its chat, a call back, or the app on the phone where it can. Auto-dismiss rules clear kinds of notifications, such as sign-in codes or promotions, and the app can suggest rules from how you handle them.
- Backs up its settings as a JSON file, a password-encrypted JSON file, or a CSV, and imports any of these from any version.
- Places and answers calls. An incoming call offers Answer on computer, Answer on phone and Answer on phone speaker, and you can switch during the call. On Linux the call can use this computer's microphone and speakers over Bluetooth, like a car kit, with echo reduction, noise suppression (RNNoise on High), mic ducking and automatic voice level. A microphone test ranks every microphone on the computer.
- Edits contacts that live on the phone. Pictures you keep only on the computer stay on the computer.
- Pairs with a QR code, or with a short code you compare on both screens. Pairing is one time. After that, each side checks the other's identity.
- Video calls, audio calls and screen sharing with other people who use Tether Link on a computer or an Android phone (beta). No account; encrypted end to end. On the same network they need nothing else; across the internet they use STUN, TURN or signaling servers you run yourself ([docs/VIDEO_SELFHOST.md](docs/VIDEO_SELFHOST.md)), and none by default. Who can see what: [docs/VIDEO_PRIVACY.md](docs/VIDEO_PRIVACY.md).

Details and hard limits are in [docs/LIMITS.md](docs/LIMITS.md). The wire format is in [docs/PROTOCOL.md](docs/PROTOCOL.md).

## Known issue: echo on computer calls

On a call through the computer's own speakers and microphone, the other person may still hear some echo of themselves, mostly when both people talk at once. Headphones do not have this problem and are the reliable way to talk through the computer.

What the app does about it: PipeWire's WebRTC echo canceller, then a gate that learns how much of the speaker reaches the microphone and quiets the microphone only while the caller's voice would leak. In the repository's simulated room the gate alone cuts the echo by about 54 dB (Normal) or 73 dB (Strong) while only the caller talks, and loses under 1 dB (Normal) or about 3 dB (Strong) of your voice when both talk; see [docs/TESTING.md](docs/TESTING.md). Real rooms, speakers and microphones do worse than the simulation. If callers hear themselves, try Echo reduction Strong, turn the speakers down, or use headphones.

Call audio needs Calls turned on for this computer in the phone's Bluetooth settings. The phone's own echo control stays on. PipeWire 1.0 does not send the command that would turn it off.

## Install

**Computer (Ubuntu or Debian, 64-bit).** Download `tether-link_0.6.0_amd64.deb` from the [releases](https://github.com/garyleebairdjr-cmyk/TetherLink/releases) page, then:

```bash
sudo apt install ./tether-link_0.6.0_amd64.deb
```

**Fedora, openSUSE and others.** `sudo dnf install ./Tether.Link-0.6.0-1.x86_64.rpm`, or make the AppImage executable and run it. The AppImage cannot open the firewall port for you; Settings → Connection says what to allow.

**Windows and macOS.** Installers are built by the *Release build* workflow (Actions tab). They are untested and, unless signing secrets are set up, unsigned, so Windows SmartScreen and macOS Gatekeeper warn before the first start. Bluetooth and call audio are Linux-only for now.

Start **Tether Link** from the applications menu. A terminal from a snap, such as VS Code's, can make the window abort.

The installer asks how to connect and which port to use, and can open that port in ufw or firewalld. Change it later under Settings → Connection, or with `sudo dpkg-reconfigure tether-link`. Bluetooth does not need a port.

**Phone.** There is no store listing yet. Build the debug app and install it over USB. The steps, including the one-time permission for the speaker button, are in [docs/TESTING.md](docs/TESTING.md).

## Privacy

Messages and call audio are not uploaded anywhere by this app. The desktop keeps a local cache that is not encrypted on disk. It is readable by your user account. Contact export files are not encrypted either. Neither are the notification patterns (app names and counts, never text) or the automatic daily copies of the settings, which are kept next to the settings. A settings backup is encrypted only when you choose Encrypted backup. Contact edits you save to a Google account are synced by the phone, the same way they would be from the phone itself.

## Build and test

```bash
./scripts/test.sh          # Rust, Node, and the Android protocol tests
./scripts/build-deb.sh     # Ubuntu package in dist/
./scripts/build-linux.sh   # .deb, AppImage and .rpm
./scripts/screenshots.sh   # every screenshot, from demo mode, then the scrub check
```

`test.sh` needs Rust, Node, a JDK 17 or newer, and the Android SDK. No phone is required.

The Android app:

```bash
cd android
ANDROID_HOME=~/Android/Sdk ./gradlew :app:assembleDebug
adb install -r app/build/outputs/apk/debug/app-debug.apk
```

A full pass on a real phone is written out in [docs/TESTING.md](docs/TESTING.md).

### Demo mode

Demo mode shows a fictional phone from [demo/fixture.json](demo/fixture.json) and touches nothing real: no network, no Bluetooth, no cache.

- Desktop: `tetherlink --demo` (or `TETHERLINK_DEMO=1`), or open `http://localhost:5183/?demo` while `npm run dev` runs in `desktop/`.
- Android, debug builds only: `adb shell am start -S -n link.tether.app/.MainActivity --es demo connected` (scenes: `unpaired`, `unpaired-bt`, `code`, `connected`, `setup`, `unpair`).

## Layout

| Folder | What it is |
|---|---|
| `core/` | Rust library: identity, TLS, pairing, message sync, local store |
| `desktop/` | Tauri desktop app |
| `android/` | Kotlin phone app. `:protocol` is plain JVM code. `:app` is the Android app |
| `docs/` | Protocol, test guide, known limits, screenshots, store and iPhone notes |
| `demo/` | Fictional data for demo mode and screenshots |
| `packaging/linux/` | Debian and RPM installer scripts |
| `testvectors/` | Values both implementations must reproduce |

## License

[GNU General Public License v3.0 only](LICENSE). You can run, study, share, and change this program. If you distribute your changes, you share them under the same license.
