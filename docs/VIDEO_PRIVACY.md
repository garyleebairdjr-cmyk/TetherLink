# Video calls: who can see what

Tether Link video calls, audio calls and screen shares are encrypted end to end between the two
devices: DTLS-SRTP for the media, with keys bound to the identities you paired, and signed,
encrypted envelopes for the call setup. No server we run takes part. By default no server of
anyone's takes part either: on the same network, calls go directly between the devices.

The servers you can add yourself (STUN, a TURN relay, a signaling server; see
[VIDEO_SELFHOST.md](VIDEO_SELFHOST.md)) never get the keys. They still learn things *about* a
call, and that is what this table is for. It describes the app as it is at the end of Phase 5
(two-person calls, group calls, invite links and the optional group-call server, which phones
join as members).

| Who | Can learn | Cannot learn |
| --- | --- | --- |
| **Someone on the network path** (your Wi-Fi, your provider, anyone in between) | the IP addresses and ports of both ends (or of you and the relay), when a call starts and ends, how much is sent, and from the port numbers that it is probably Tether Link | what is said or shown, who the contacts are by name, the call setup (TLS 1.3 and DTLS-SRTP), what is on a shared screen |
| **Someone on the same Wi-Fi**, additionally | while you have **Add contact** open: that a Tether Link device is there (a random mDNS name) and the device name you chose | anything when Add contact is closed: nothing is announced |
| **Your signaling server** (if you set one) | the IP address of every device connected to it, which Tether Link identities (key fingerprints) are online and when, which identity calls which and when, and how big the setup messages are | the call setup's contents: the SDP, the network addresses inside it, names, media. It cannot change or forge setup messages: they are signed and encrypted, and a changed one is refused. It can drop or delay them, so it can stop a call from starting |
| **A STUN server** (if you set one) | your public IP address and port, and the time each call starts | who you call, anything in the call |
| **A TURN relay** (if you set one) | the IP addresses of both ends as it sees them, when calls happen, how long, how much is sent, and the relay login | what is said or shown: media stays DTLS-SRTP encrypted end to end through it |
| **A group-call server (SFU)** (if the host set one and moved the call to it) | everyone's IP address, which keys are in which call, when, how much each person sends and when they talk (packet sizes and timing), whether a frame is a keyframe and its first bytes (the codec header) | the pictures, sound and shared screens: every frame is encrypted on the sender's device with the call's key, which the server never gets. There is no mode without that encryption, so the app has no "the server can see this call" state; phones join with the same frame encryption (an older phone app declines such calls) |
| **The host of a group call** | who is in the call and their key fingerprints, names and local addresses; every member's chat, raised hands and share notices when the call goes through a server (the host passes them on); who knocked with a link | your media in a mesh call is sent to each person directly; the host can remove you, end the call, mute everyone (you unmute yourself) and lock the room, nothing more |
| **Another member of a group call** | your picture, voice, shares and chat; your name and key fingerprint (from the host's list, also if you are not their contact); in a mesh call, your IP addresses | your contacts, anything outside the call |
| **Someone with an invite link** (if it leaks) | until it expires or the host revokes it: that a call exists, the host's key fingerprint, the signaling server and the host's local addresses written in it; they can ask to join and wait in the waiting room under any name they choose | the call itself: the link does not hold the call's key; the host sees "guest" and the name they typed and decides. With the waiting room off, anyone with the link is let in at once |
| **The other person in the call** | your picture, voice and anything you share; your device name and key fingerprint; **your IP addresses** (your local ones and your public one) — unless you turn on **Calls only through the relay**, then only the relay's address | your other contacts, anything outside the call |
| **Someone with a leaked pairing link or code** | while your Add contact window is open (up to 5 minutes, 3 wrong codes at most): they can try to pair; the 6-digit code shown on both screens must match, and you confirm it | nothing once the window has closed; a pairing link works only while it is shown |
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

Group-call chat is kept in memory for that call only; it is saved only if you press **Save
the chat as a text file** (on the computer; the phone has no such button). The group-call server's secret (host only) is kept
like the TURN password. The TURN user name and password are in a file only your account can read (on Android, only the
app), kept out of settings backups and never written to logs. On Android, no Tether Link file is
in any backup. Call history (who, when, how long, how it ended) stays on the device.

## Honest limits

- None of this has been checked by an outside reviewer.
- The port numbers make Tether Link traffic recognisable to someone watching the network.
- A signaling server learns your social graph among Tether Link users who use that server: who
  calls whom and when. Use one you run yourself, or none.
- In a group call through a server, the host's device passes chat between members: a host
  running a changed app could read or alter it. Media does not go through the host.
- A removed member keeps whatever they received before; the new key protects only what comes
  after.
- Only the cases listed in [TESTING.md](TESTING.md) §9 and §10 were run.
