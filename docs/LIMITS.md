# Known limits

- **Sending RCS.** Android gives other apps no way to send RCS. Replies go through Google
  Messages' notification; otherwise it is SMS/MMS, and the button says so.
- **Reading RCS** relies on Google Messages copying chats into Android's message database.
  That is not a documented promise.
- **RCS chats stored without phone numbers** (all RCS groups, and some one-to-one chats) can only be
  answered through their Google Messages notification. Without one, the chat offers Open on phone
  (a notification to tap) and, when one person is known, a separate SMS chat with them.
- **Reply routing is strict.** A notification is tied to a chat only when text, time and
  sender all match one conversation. If unsure, the chat offers no reply; use Notifications.
- **"Handed"** means Google Messages accepted the reply, not that it was delivered.
- **Read state.** Reading on the computer does not mark messages read on the phone.
- **Deleting from the computer** hides messages and chats there only. Android lets only the default
  texting app delete messages, and RCS chats live inside Google Messages. A new message brings a
  deleted chat back, showing only what came after.
- **Marking read** is kept on this computer. It also presses Mark as read on the chat's phone
  notification when there is one, which Google Messages honors; otherwise the phone stays unread.
- **Contact export** files are not encrypted.
- **New group chats** are sent as group MMS; only Google Messages can start an RCS group.
- **Deletions and edits** on the phone appear when that chat is opened or reconnects.
- **Attachments** can be viewed and saved, not sent.
- **One-time codes.** Android 15+ hides them from notification mirroring, and Android 17 can
  delay them. Self-managed companion registration is not open
  to ordinary apps, so it was removed.
- **Calls.** Audio stays on the phone unless you choose this computer (Linux only): the phone then
  sends the call over Bluetooth hands-free, which needs Calls turned on for this computer in the
  phone's Bluetooth settings. Bluetooth call audio is narrowband (8 kHz) or wideband (16 kHz), one
  channel. This computer runs the echo canceller at 16 kHz mono. During a speakerphone call it
  also caps the speaker, because a loud speaker overloads the microphone and clipped echo cannot
  be removed. On speakers, Reduce echo (Settings → Calls, default Normal) mutes the microphone
  when what it hears is a copy of the other person, even if that copy is loud, and it lowers the
  microphone for the call. Headphones skip the
  canceller and that gate. The caller is played up to 250 ms late (Speaker delay, default 40 ms)
  so the gate can act before their voice reaches the microphone; this adds to the call's delay.
  In the test vectors it no longer measurably helps (the gate reacts within 10 ms); set it to 0
  to save the delay if callers do not hear themselves. With PipeWire in the hands-free role, the
  phone's call arrives as two streams; Tether Link moves them onto two private devices for the
  call and the streams go back to the default speaker and microphone when it ends.
  Echo reduction is a gate, not a full-duplex canceller after the WebRTC one: when both people
  talk at once, some echo gets through (about 9 dB cut on Normal, 15 dB on Strong, in the test
  vectors) and Strong can clip this end's first syllable. High noise suppression (RNNoise) adds
  about 11 ms. On GNOME the call notification shows at most three buttons, so "Answer on phone
  speaker" may only be in the app's incoming-call screen. The phone's own echo control stays on: PipeWire 1.0
  does not send the Bluetooth command that would turn it off. Speaker on/off needs the special
  access "Manage ongoing calls", which can only be granted over USB (see TESTING.md). Answer/decline
  use deprecated Android APIs.
- **Placing calls.** Emergency numbers and `*`/`#` codes are refused. With two SIMs the phone may ask which to use.
- **Contacts** are stored on the phone, so edits to Google contacts sync to Google. Parts that come
  from read-only apps are never edited. Not shown: addresses, notes, birthdays, groups. Contact
  details are not stored on the computer; pictures chosen as "only this computer" are, unencrypted.
- **Local cache** is not encrypted on disk; it is readable only by your user account.
- **Code pairing** trusts you to compare the digits. QR pairing does not need that.
- **GNOME** has no inline reply, and tray clicks open a menu.
- **Windows and macOS** are untested, including firewall detection there, and have no installer
  yet. Bluetooth and start at login are Linux-only.
- **Firewall on Linux.** Only ufw and firewalld are recognized. Rules made by hand cannot be read
  without administrator rights, so the app may say a port is closed when it is open.

- **The phone's own Chats tab** (phone UI, beta) has the same limits as the computer, because
  Tether Link is not the default texting app: RCS is answered only through Google Messages'
  notification; new groups go as group MMS; read and hidden marks are Tether Link's own (Mark as
  read also presses the chat's notification), so Google Messages keeps its own unread state;
  pictures can be viewed and saved, not sent. The Calls tab places calls through the Phone app,
  which keeps the in-call screen. Auto-dismiss rules made on the phone and on the computer are
  two separate lists; both apply. Replying to a notification works only while its app still
  offers a reply.

# Later (v2)
- **Call audio on Windows and macOS** through Bluetooth hands-free. Windows needs a packaged app
  with a restricted capability; macOS needs a prototype. Normal Android apps cannot capture
  cellular call audio, so Bluetooth is the only way.
- **Clipboard and files** over the existing connection. Android blocks background clipboard
  reads, so phone to computer needs a tap.

## Packages and platforms

- **AppImage** cannot install the firewall helper or its polkit rule, so it cannot open the Wi-Fi
  port by itself. Settings → Connection still checks the firewall and writes the change for an
  administrator. The `.deb` and `.rpm` install the helper.
- **RPM** asks no questions at install (RPM has no debconf); choose Wi-Fi or Bluetooth and the port
  in the app.
- **Windows and macOS** builds compile but have not been tested. Bluetooth pairing, the Bluetooth
  connection and call audio on the computer are Linux-only: they use BlueZ and PipeWire. Texts,
  notifications, contacts and answering or declining calls (with the audio on the phone) go over
  Wi-Fi on every platform. Clickable buttons on desktop notifications are Linux-only too.
- **iPhone** is not supported yet. An iPhone version is coming but is not built and has no date;
  iOS limits what it can do ([IOS.md](IOS.md)).
- **Video and audio calls need Tether Link at both ends.** Both people must have Tether Link
  installed: on both Android phones for a phone-to-phone call, or on a computer. It does not call
  ordinary phone numbers or other apps, and iPhone users cannot be called until the iPhone version
  exists.
- **Video calls (Phase 1).** Without servers set up (Phase 3, below), calls go directly between
  devices, so both must be on the same network or reachable from each other. Others reach a
  computer on TCP 47111 and UDP 47200 to 47299, which a firewall can block. A phone can receive calls while Tether
  Link runs there: when it is paired with a computer, or while its Video calls screen is open.
  Calls are encrypted end to end by DTLS-SRTP, whose keys are bound to the paired identities.
  One call (two-person or group) at a time.
  On Linux, sound goes through this computer's echo canceller and the camera through the window;
  Windows and macOS use the window's own WebRTC and are not tested. The Android app grows from
  about 3 MB to about 22 MB because of the WebRTC library.
- **Screen sharing (Phase 2).** One share per side at a time, in a two-person call. On the phone it
  is video only (no system or app sound), at a fixed 15 frames per second and at most 1080 lines;
  the computer's frame rate and size are in Settings. A ringing or answered phone call stops the
  phone's share, and it has to be started again afterwards. On Wayland the system picker cannot
  leave out Tether Link's own call window, and GNOME may ignore "always on top" for the small
  "You are sharing" bar; the bar in the call window, the tray item and the notification also stop
  a share. The first one or two seconds of a share can lag (up to about 0.8 s on this laptop)
  while the connection's bandwidth estimate catches up with the large first pictures. Only Linux
  and the Android emulator were run: the real Wayland and X11 pickers, a real phone, Windows and
  macOS were not. Nobody can control a shared screen; that is not built.
- **Video calls across the internet (Phase 3).** Needs servers you set up: a STUN server, a TURN
  relay, a signaling server ([VIDEO_SELFHOST.md](VIDEO_SELFHOST.md)); none is set by default.
  TURN works over UDP only (no TURN over TCP or TLS), with a fixed user name and password (no
  time-limited credentials), so a network that blocks UDP blocks calls. Asking the STUN and TURN
  servers adds up to 2.5 s to the start of a call on the computer and up to 3 s on the phone. Both
  devices must use the same signaling server to find each other through it; a second copy with the
  same identity on one server replaces the first. A call does not survive a change of network
  (Wi-Fi to mobile data): there is no ICE restart yet. On the phone the UDP port range cannot be
  set. Windows and macOS pass the servers to the window's own WebRTC, untested. Only this laptop
  and the Android emulator were run, against a test TURN server (not coturn) and a signaling
  server on the same machine: no real home router, carrier NAT, mobile network, IPv6 relay or
  real phone. Who learns what: [VIDEO_PRIVACY.md](VIDEO_PRIVACY.md).
- **Group calls (Phase 4).** Without a group-call server, at most **4 people** (everyone sends to
  everyone; a warning with the upload cost past 3; a fifth is refused, with a button to move the
  call to the server when one is set). With your own server (`tetherlink-signal --sfu`), at most
  **8**: the tested maximum is 8 installs at once **on one computer over loopback**, with
  synthetic pictures and sound; not across real networks. Through a server every frame is
  encrypted end to end (frame encryption in LiveKit's layout, a key per call, replaced when
  anyone leaves or is removed); the server sees who, when and how much, not the content.
  **Android phones join server calls as members** (frame encryption with libwebrtc's
  FrameCryptor, the same layout as the computer); a phone **cannot host** a call through a server
  (it has no place for the server's secret). Tested only with one phone emulator and one computer
  on one local network, not on a real phone; an older phone app still declines such calls and
  says why. Through a server, a member whose host vanishes (app quit, network gone, without
  hanging up) leaves about 20 s later. Windows and macOS
  (the window's own WebRTC) have **no group calls at all**. When the host leaves a mesh call, the
  others keep talking but nobody can be added, removed or let in ("The host left"); through a
  server, the call ends for everyone when the host leaves. Nobody takes over as host. Invite links open nothing by themselves
  (there is no `tetherlink://` handler yet): paste the link in Video calls > Join with a link, or
  scan its QR code with the phone. On the phone the host's own picture appears when the first
  person connects; tiles scrolled off the screen ask that person to pause sending their camera;
  the share tile takes the screen when space is short. Chat is not stored unless you save
  it, and only the computer can save it. Through a server, chat passes through the host's
  device. Only Linux and the phone listed in [TESTING.md](TESTING.md) §10 were run.
- **Picture quality (Phase 5).** Pictures adapt to the connection in two-person and mesh calls;
  through a group-call server each sender sends **one quality** (no simulcast), so a member on a
  slow link gets pictures it may not keep up with. At 15% packet loss pictures stall for up to
  about 4 s at times; at 500 kbit/s the camera drops to about 4 pictures a second; sound stayed
  clear in every case measured, and shared text stayed readable (numbers: VIDEO_DESIGN.md, Phase 5
  status, all on one computer with synthetic media). On the phone, the sound-only fallback was
  tried only with a debug override, the hardware encoder only on paper (the emulator has none),
  and battery use was not measured. Call details are shown only when opened and never stored.
- **Ringing needs the app running.** There is no push service. A phone rings for a video call only
  while Tether Link's service runs there (paired with a computer, or the Video calls screen open);
  a computer only while the app runs.
- **Shares are view-only** and show what the system lets them: apps that mark their screens
  secure (banking, paid video) appear as a black rectangle; that is Android's or the desktop's
  protected-content rule. A whole-screen share includes notifications and every other window;
  on the computer, prefer sharing a single window. Sharing needs the system's consent each time
  (the desktop portal picker on Wayland, Android's MediaProjection sheet).
- **Packages for video.** Video calls and screen sharing were run only from the `.deb` and debug
  builds on Ubuntu, with synthetic pictures in a nested X server (Xephyr); the real Wayland and
  X11 pickers were not driven by hand. The AppImage and `.rpm` were built but not run with video; whether the AppImage can reach
  the screen-capture portal and PipeWire from its sandbox is not known.

## Out of scope for video calls

Not built, and not planned in this project (details: [VIDEO_DESIGN.md](VIDEO_DESIGN.md) section 17):
carrier video calls (Android gives apps no access to Duo, VoLTE or ViLTE video); calling real phone
numbers through a provider such as Twilio or Telnyx (later, optional, needs an account); answering
the phone's calls from a computer when the phone is far away (a later "remote link"); remote
control of a shared screen. (An iPhone app is coming, separately: [IOS.md](IOS.md).)
