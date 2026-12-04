# iPhone

**An iPhone version is coming.** It is not built yet and has no date. This page says what iOS
allows, and so what the iPhone version can and cannot do compared with Android.

Until it exists, iPhone users cannot use Tether Link at all, including video calls: a call needs
Tether Link at both ends.

## What iOS does not allow

Tether Link's phone side reads texts, the call log and other apps' notifications, sends texts, and
answers calls. iOS gives none of these to third-party apps:

| Feature | Android | iOS |
| --- | --- | --- |
| Read SMS/MMS | Yes, with permission | No API. Messages are closed to apps. |
| Send SMS without the user tapping Send | Yes | No. `MFMessageComposeViewController` opens a sheet the user must send. |
| Call log | Yes | No API. |
| Answer or decline the phone's calls | Yes | No. CallKit is for an app's own VoIP calls only. |
| Other apps' notifications | Notification listener | No. Only Bluetooth accessories get them, through ANCS. |
| Run in the background to keep a connection | Foreground service | Strictly limited; suspended within seconds. |
| Contacts | Yes | Yes (Contacts framework). |

## How others do it

Products that show iPhone texts and notifications on a computer (Microsoft Phone Link for iPhone,
Intel Unison, macOS itself) do it from the **computer**, which poses as a Bluetooth accessory:

- **ANCS** (Apple Notification Center Service) sends every notification to a paired accessory,
  including the sender and text of incoming messages. No message history.
- **MAP** (Bluetooth Message Access Profile) lets an accessory send texts, which iOS shows to the
  user to confirm. Limited and not always available.
- **HFP** (hands-free) carries calls, as for a car: answer, decline, dial and call audio. Tether
  Link's desktop side already uses HFP for Android calls.

## What the iPhone version can be

A desktop-only mode with no iPhone app: pair the computer with the iPhone by Bluetooth, then
notifications and incoming texts through ANCS, replies through MAP where iOS allows, and calls
through HFP. No message history, no group or picture messages, no contacts editing. On Linux this
needs BlueZ GATT client work for ANCS and a MAP client; macOS and Windows have their own stacks.

It is a separate project of its own size, not a port of the Android app.

## Video calls and screen sharing

These are different: they are the app's **own** calls, not the phone's. A future iOS app could do
app-to-app video and audio calls with Tether Link users (WebRTC runs on iOS, and CallKit is meant
for an app's own VoIP calls), and could share the iPhone's screen with ReplayKit's broadcast
extension. It would still need a running app or a push service to ring (iOS suspends background
apps; VoIP push needs Apple's push service), and would reuse the same contact pairing, call
handshake and frame encryption as the Android app, so iPhone and Android users could call each
other once it exists. That is a separate project; nothing for it is built yet.
