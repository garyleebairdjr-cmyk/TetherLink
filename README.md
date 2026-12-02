# Tether Link

Read and answer your Android phone's texts, notifications, and calls from your computer.
Free software ([GPL-3.0](LICENSE)). No account, no cloud server, no tracking, and no ads.
The phone and the computer talk to each other directly, and the connection is encrypted.

Version 0.5.7. Developed on Ubuntu with an Android phone. Windows and macOS builds are not ready.

## What it does

- Shows your text messages and lets you reply. SMS and MMS send from the computer. RCS can be read when Google Messages has copied it into Android's message store. Replying to RCS goes through the Google Messages notification, or the app says when it cannot.
- Mirrors notifications, including replies where Android allows them. Each one links to its chat, a call back, or the app on the phone where it can. Auto-dismiss rules clear kinds of notifications, such as sign-in codes or promotions, and the app can suggest rules from how you handle them.
- Backs up its settings as a JSON file, a password-encrypted JSON file, or a CSV, and imports any of these from any version.
- Places and answers calls. On Linux the call can use this computer's microphone and speakers over Bluetooth, like a car kit. Headphones are the reliable way to do that.
- Edits contacts that live on the phone. Pictures you keep only on the computer stay on the computer.
- Pairs with a QR code, or with a short code you compare on both screens. Pairing is one time. After that, each side checks the other's identity.

Details and hard limits are in [docs/LIMITS.md](docs/LIMITS.md). The wire format is in [docs/PROTOCOL.md](docs/PROTOCOL.md).

## Known issue: echo on computer calls

Speakerphone calls through the computer still have an echo. The other person can hear themselves. Turning the microphone down makes it quieter, and the app already lowers the microphone and tries to cancel and gate that echo, but it is not gone. Headphones do not have this problem. This release ships with that bug.

Call audio needs Calls turned on for this computer in the phone's Bluetooth settings. The phone's own echo control stays on. PipeWire 1.0 does not send the command that would turn it off.

## Install

**Computer (Ubuntu or Debian, 64-bit).** Download `tether-link_0.5.7_amd64.deb` from the [releases](https://github.com/garyleebairdjr-cmyk/TetherLink/releases) page, then:

```bash
sudo apt install ./tether-link_0.5.7_amd64.deb
```

Start **Tether Link** from the applications menu. A terminal from a snap, such as VS Code's, can make the window abort.

The installer asks how to connect and which port to use, and can open that port in ufw or firewalld. Change it later under Settings → Connection, or with `sudo dpkg-reconfigure tether-link`. Bluetooth does not need a port.

**Phone.** There is no store listing yet. Build the debug app and install it over USB. The steps, including the one-time permission for the speaker button, are in [docs/TESTING.md](docs/TESTING.md).

## Privacy

Messages and call audio are not uploaded anywhere by this app. The desktop keeps a local cache that is not encrypted on disk. It is readable by your user account. Contact export files are not encrypted either. Neither are the notification patterns (app names and counts, never text) or the automatic daily copies of the settings, which are kept next to the settings. A settings backup is encrypted only when you choose Encrypted backup. Contact edits you save to a Google account are synced by the phone, the same way they would be from the phone itself.

## Build and test

```bash
./scripts/test.sh          # Rust, Node, and the Android protocol tests
./scripts/build-deb.sh     # Ubuntu package in dist/
```

`test.sh` needs Rust, Node, a JDK 17 or newer, and the Android SDK. No phone is required.

The Android app:

```bash
cd android
ANDROID_HOME=~/Android/Sdk ./gradlew :app:assembleDebug
adb install -r app/build/outputs/apk/debug/app-debug.apk
```

A full pass on a real phone is written out in [docs/TESTING.md](docs/TESTING.md).

## Layout

| Folder | What it is |
|---|---|
| `core/` | Rust library: identity, TLS, pairing, message sync, local store |
| `desktop/` | Tauri desktop app |
| `android/` | Kotlin phone app. `:protocol` is plain JVM code. `:app` is the Android app |
| `docs/` | Protocol, test guide, known limits |
| `packaging/linux/` | Debian installer scripts |
| `testvectors/` | Values both implementations must reproduce |

## License

[GNU General Public License v3.0 only](LICENSE). You can run, study, share, and change this program. If you distribute your changes, you share them under the same license.
