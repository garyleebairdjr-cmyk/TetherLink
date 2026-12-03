# Google Play: declarations and data safety (draft)

A draft for the Play Console forms. Nothing has been submitted. Check each answer against the
current forms before sending: Google changes the wording and the rules.

## Before the first upload

- **Signing key.** Play needs an upload key. Release builds read it from `~/.gradle/gradle.properties`
  or the environment (`TETHERLINK_STORE_FILE`, `TETHERLINK_STORE_PASSWORD`, `TETHERLINK_KEY_ALIAS`,
  `TETHERLINK_KEY_PASSWORD`); see `android/app/build.gradle.kts`. No release key exists yet. Make it
  once, keep it backed up outside the repository, and use Play App Signing. Every later update must
  be signed with the same upload key.
- **Debug installs.** Phones running a debug build (signed with the debug key) must uninstall it
  before installing the Play version. That deletes nothing the computer keeps; pair again afterwards.
- **Target SDK.** `targetSdk = 36` (Android 16), above Play's current minimum for new apps and updates.
- **App bundle.** `cd android && ./gradlew bundleRelease` writes `app/build/outputs/bundle/release/app-release.aab`.

## Restricted permissions

### SMS and Call Log (Permissions Declaration Form)

Tether Link is not the default SMS or phone app, so it needs the policy exception for
**"Connected device companion apps" / "Cross-device synchronization or transfer of SMS or calls"**:
the user reads and sends texts and handles calls from their own computer.

| Permission | Why |
| --- | --- |
| `READ_SMS`, `RECEIVE_SMS`, `RECEIVE_MMS` | Show the user's texts and pictures on their paired computer as they arrive. |
| `SEND_SMS` | Send the replies the user types on the computer. |
| `READ_CALL_LOG` | Show recent and missed calls on the computer, with call back. |
| `READ_PHONE_STATE`, `ANSWER_PHONE_CALLS`, `CALL_PHONE` | Show who is calling, answer or decline from the computer, and place calls the user dials there. |

Core functionality to describe: "Reads and sends SMS/MMS and shows calls on the user's own paired
computer over their local Wi-Fi or Bluetooth. Data goes only to that computer, encrypted, and never to
a server." Include a short video: pairing, a text arriving on the computer, a reply, an incoming
call answered from the computer.

### Foreground service

`FOREGROUND_SERVICE_CONNECTED_DEVICE`, type `connectedDevice`: keeps the encrypted connection to
the paired computer open so texts, notifications and calls arrive while the phone is locked. The
user sees a persistent notification with a Quit button. Video: the notification, and the computer
still receiving a text with the phone screen off.

### Other declarations

| Item | Answer |
| --- | --- |
| Notification listener (`BIND_NOTIFICATION_LISTENER_SERVICE`) | Mirrors the phone's notifications to the paired computer and lets the user reply or dismiss there. Turned on by the user in Android settings. |
| `REQUEST_IGNORE_BATTERY_OPTIMIZATIONS` | Companion app whose core function (receiving texts and calls on the computer) fails when Android stops the connection. Asked once in Setup; optional. |
| `MANAGE_ONGOING_CALLS` | Optional; granted by the user over USB (see `docs/TESTING.md`). Enables mute, hold, speaker and keypad from the computer. Not requested from the store build's UI. |
| `CAMERA` | Scans the pairing QR code shown on the computer. No pictures are kept. |
| `WRITE_CONTACTS` | Lets the user add and edit phone contacts from the computer. Optional. |
| Accessibility, location, ads ID | Not used. |

## Data safety form (draft answers)

**Does the app collect or share user data?** No. Google's definition of "collect" means sending
data off the device to the developer or a third party. Tether Link sends data only to the user's
own computer, chosen and paired by the user, over an end-to-end encrypted link (TLS 1.3 with
pinned keys). There is no server, account, analytics, crash reporting or advertising.

If the reviewer counts the paired computer as "off the device", answer as below, all **not shared**,
**processed ephemerally where possible**, **required for the app to work**, purpose **App
functionality**:

| Data type | Collected | Notes |
| --- | --- | --- |
| Messages: SMS or MMS | Yes | Shown and stored on the user's computer only. |
| Contacts | Yes | Names and pictures to label chats and calls. |
| Phone calls: call logs and call state | Yes | Recent calls and the current call. |
| App activity: other in-app content (notifications from other apps) | Yes | Only when the user turns on notification access. |
| Photos | Yes | MMS pictures and contact pictures. |
| Device or other IDs | No | A random key pair per device identifies the pairing; it is not an Android ID. |
| Location, financial, health, web history, audio files | No | Call audio is routed by Bluetooth by Android itself and never passes through the app. |

- **Is data encrypted in transit?** Yes.
- **Can users request deletion?** Yes: Unpair deletes the computer's copy; uninstalling removes
  everything on the phone. No data exists anywhere else.
- **Independent security review:** No.

## Store listing notes

- Screenshots: `docs/screenshots/android/` (phone) and `docs/screenshots/desktop/` (the computer
  side, for the feature graphic and description). All data in them is fictional.
- Privacy policy URL: required. A short page saying the above (no collection, no server, data only
  on the user's paired computer) is enough; it is not written yet.
