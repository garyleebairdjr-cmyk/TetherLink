# Video calls: who can see what

Tether Link video calls, audio calls and screen shares are encrypted end to end between the two
devices: DTLS-SRTP for the media, with keys bound to the identities you paired, and signed,
encrypted envelopes for the call setup. No server we run takes part. By default no server of
anyone's takes part either: on the same network, calls go directly between the devices.

The servers you can add yourself (STUN, a TURN relay, a signaling server; see
[VIDEO_SELFHOST.md](VIDEO_SELFHOST.md)) never get the keys. They still learn things *about* a
call, and that is what this table is for. It describes the app as it is at the end of Phase 3
(two-person calls). Group calls (an SFU) and invite links are not built yet; their rows say what
the design intends.

| Who | Can learn | Cannot learn |
| --- | --- | --- |
| **Someone on the network path** (your Wi-Fi, your provider, anyone in between) | the IP addresses and ports of both ends (or of you and the relay), when a call starts and ends, how much is sent, and from the port numbers that it is probably Tether Link | what is said or shown, who the contacts are by name, the call setup (TLS 1.3 and DTLS-SRTP), what is on a shared screen |
| **Someone on the same Wi-Fi**, additionally | while you have **Add contact** open: that a Tether Link device is there (a random mDNS name) and the device name you chose | anything when Add contact is closed: nothing is announced |
| **Your signaling server** (if you set one) | the IP address of every device connected to it, which Tether Link identities (key fingerprints) are online and when, which identity calls which and when, and how big the setup messages are | the call setup's contents: the SDP, the network addresses inside it, names, media. It cannot change or forge setup messages: they are signed and encrypted, and a changed one is refused. It can drop or delay them, so it can stop a call from starting |
| **A STUN server** (if you set one) | your public IP address and port, and the time each call starts | who you call, anything in the call |
| **A TURN relay** (if you set one) | the IP addresses of both ends as it sees them, when calls happen, how long, how much is sent, and the relay login | what is said or shown: media stays DTLS-SRTP encrypted end to end through it |
| **A group-call server (SFU)**, Phase 4, not built | as designed, with frame encryption on: who is in a group call, when, and how much each sends | the content, with frame encryption on. Without frame encryption an SFU would see all audio, video and shared screens; the design does not allow that mode |
| **The other person in the call** | your picture, voice and anything you share; your device name and key fingerprint; **your IP addresses** (your local ones and your public one) — unless you turn on **Calls only through the relay**, then only the relay's address | your other contacts, anything outside the call |
| **Someone with a leaked pairing link or code** | while your Add contact window is open (up to 5 minutes, 3 wrong codes at most): they can try to pair; the 6-digit code shown on both screens must match, and you confirm it | nothing once the window has closed; a pairing link works only while it is shown. Invite links for group calls (Phase 4) do not exist yet |
| **Someone you share your screen with** | everything in the window or screen you picked, for as long as you share, including notifications that appear on a whole-screen share | other windows (if you share one window), anything before you pressed Share or after Stop. Nobody can control your screen: that does not exist |

## The servers in more detail

**Signaling server.** The program in this repository (`tools/tetherlink-signal`) does not write
IP addresses or keys to its output; it prints only counts. That is a property of the program as
published: whoever runs a server can change it, or watch its network traffic, and then would
see the addresses above. It keeps nothing on disk unless started with `--key-dir`, and then only
its own key. It forgets an idle call after 30 minutes and a quiet client after 90 seconds.

**TURN relay.** coturn writes client addresses to its log by default; VIDEO_SELFHOST.md shows how
to turn that off. "Calls only through the relay" hides your address from the other person, not
from the relay.

**STUN.** The app fills in public STUN servers only if you press "Use public STUN servers…", and
it names who runs them before it does.

## What the app keeps on your device

The TURN user name and password are in a file only your account can read (on Android, only the
app), kept out of settings backups and never written to logs. On Android, no Tether Link file is
in any backup. Call history (who, when, how long, how it ended) stays on the device.

## Honest limits

- None of this has been checked by an outside reviewer.
- The port numbers make Tether Link traffic recognisable to someone watching the network.
- A signaling server learns your social graph among Tether Link users who use that server: who
  calls whom and when. Use one you run yourself, or none.
- Only the cases listed in [TESTING.md](TESTING.md) §9 were run.
