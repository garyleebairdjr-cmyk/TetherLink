# Known limits

- **Sending RCS.** Android gives other apps no way to send RCS. Replies go through Google
  Messages' notification; otherwise it is SMS/MMS, and the button says so.
- **Reading RCS** relies on Google Messages copying chats into Android's message database.
  That is not a documented promise.
- **Reply routing is strict.** A notification is tied to a chat only when text, time and
  sender all match one conversation. If unsure, the chat offers no reply; use Notifications.
- **"Handed"** means Google Messages accepted the reply, not that it was delivered.
- **Read state.** Reading on the computer does not mark messages read on the phone.
- **Deletions and edits** on the phone appear when that chat is opened or reconnects.
- **Attachments** can be viewed and saved, not sent.
- **One-time codes.** Android 15+ hides them from notification mirroring, and Android 17 can
  delay them. Registering as a companion device may exempt the app; not verified.
- **Calls.** Audio stays on the phone. Answer/decline use deprecated Android APIs.
- **Local cache** is not encrypted on disk; it is readable only by your user account.
- **Code pairing** trusts you to compare the digits. QR pairing does not need that.
- **GNOME** has no inline reply, and tray clicks open a menu.
- **Windows and macOS** are untested. Bluetooth is Linux-only.

# Later (v2)
- **Call audio** by Bluetooth hands-free. Linux: needs a newer PipeWire than Ubuntu 24.04 has.
  Windows: needs a packaged app with a restricted capability; developers report failures.
  macOS: needs a prototype. Normal Android apps cannot capture cellular call audio.
- **Clipboard and files** over the existing connection. Android blocks background clipboard
  reads, so phone to computer needs a tap.
