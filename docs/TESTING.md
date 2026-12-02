# Testing on Ubuntu with an Android phone

## 1. Automated tests
    ./scripts/test.sh
Needs Rust, Node, a JDK (17+) and the Android SDK. No phone needed.

Optional, on a connected phone (reports counts only, sends nothing). Install the debug app
and the test APK, grant `READ_SMS` and `READ_CONTACTS`, then:

    adb shell am instrument -w link.tether.app.test/androidx.test.runner.AndroidJUnitRunner

The pairing test is skipped unless you pass it a running interop server.

## 2. Install
Computer:

    ./scripts/build-deb.sh
    sudo apt install ./dist/tether-link_0.5.7_amd64.deb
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
