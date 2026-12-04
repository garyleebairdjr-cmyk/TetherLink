# Tether Link protocol, version 1

## Transport
The **desktop listens, the phone connects**, over TCP (default port 47110, announced
by mDNS as `_tetherlink._tcp`) or Bluetooth RFCOMM
(service UUID `6b1f6f2e-7c0d-4f5e-9d0a-546574684c6b`).
The same TLS stream runs over both.

## Encryption
Mutual TLS 1.3 only. Each device has a self-signed ECDSA P-256 certificate. A device's
identity is its *fingerprint*: SHA-256 of the DER certificate.
Both sides always prove possession of their key (TLS CertificateVerify).
The phone only continues if the desktop's fingerprint is the pinned one (except in code
pairing, below). The desktop accepts any certificate at the TLS level, but a phone whose
fingerprint is not paired may only send `pair.*` messages, and only while the user has
pairing mode open.

## Framing
4-byte big-endian length, then that many bytes of UTF-8 JSON. Maximum 4 MiB.
Each message is an object with a string field `t` (type). Unknown types and unknown
fields are ignored.

## Pairing by QR
QR text: `tetherlink://pair?v=1&fp=<fpD>&s=<secret>&n=<name>&a=<ip:port,...>`, optionally `&b=<Bluetooth address>`, used when no address in `a` answers
`fp` and `s` are unpadded base64url of 32 bytes. The secret is one-time, expires after
two minutes, and is discarded after three wrong proofs.

1. Phone connects, requiring fingerprint `fpD`.
2. Phone: `pair.qr {name, proof}`, proof = HMAC-SHA256(secret, "tl1-qr-phone" ‖ fpD ‖ fpP)
3. Desktop: `pair.ok {name, proof}`, proof = HMAC-SHA256(secret, "tl1-qr-desktop" ‖ fpD ‖ fpP)

The desktop stores fpP; the phone checks the proof, then stores fpD.

## Pairing by code (no camera)
1. Phone: `pair.code {name, commit}`, commit = SHA-256("tl1-commit" ‖ nonceP), 32-byte nonce
2. Desktop: `pair.nonce {name, nonce: nonceD}`
3. Phone: `pair.reveal {nonce: nonceP}`; desktop checks the commitment
4. Both show: first 4 bytes of SHA-256("tl1-code" ‖ fpD ‖ fpP ‖ nonceD ‖ nonceP) as a
   big-endian integer, modulo 1 000 000, six digits
5. Each side sends `pair.confirm` when its user says the codes match. A side stores the
   other only after its own user agreed **and** the other side confirmed.

The commitment stops an attacker in the middle from searching for nonces that produce
matching codes; they get one 1-in-a-million guess per attempt.

Binary values in JSON are unpadded base64url.

## Session
Both send `hello {v, name}` first. `ping`/`pong` every 20 s; 60 s of silence closes.

| Type | From | Fields |
|---|---|---|
| `sync.pull` | D | `sms`, `mms`: highest row ids stored (0 = nothing), `epoch` |
| `sync.batch` | P | `messages`, `sms`, `mms` (new cursors), `more`, `reset`, `epoch` |
| `sync.threads` | P | `threads` (complete list, newest first) |
| `thread.get` | D | `thread`, `before` (ms), `limit` |
| `thread.page` | P | `thread`, `before`, `messages` (newest first), `end` |
| `part.get` | D | `part` |
| `part.data` | P | `part`, `seq`, `data` (base64), `last`, `error` |
| `send` | D | `cid`, `thread`, `addresses`, `text`, `mode` = `reply` or `sms` |
| `send.result` | P | `cid`, `state` = `handed`/`sent`/`failed`/`unknown`, `error` |
| `send.status` | D | `cids` |
| `routes` | P | `threads`: [{`thread`, `live`}] that can be answered through Google Messages |
| `notif.posted` / `notif.removed` | P | `key`, `pkg`, `app`, `title`, `text`, `time`, `reply`, `thread`, `category` (Android's, or empty), `channel` (channel id), `number` (sender's number from a `tel:` person, or empty), `open` (the phone can open it). Removed sends only `key`. Older phones leave the newer fields out |
| `notif.reply` / `notif.dismiss` | D | `key`, (`cid`, `text`) |
| `notif.dismissAll` | D | clears what the phone's Clear all would |
| `call` | P | `state` = `ringing`/`active`/`idle`, `number`, `name`, `speaker` (only while active), `ctl` = {`phase` `dialing`/`active`/`held`, `since` ms, `muted`, `canHold`, `route`, `btAddr`} when the phone allows in-call control |
| `call.action` | D | `action` = `answer`/`decline`/`mute`/`speaker.on`/`speaker.off`/`mic.on`/`mic.off`/`hold.on`/`hold.off`/`audio.bt:<address>`/`audio.phone`/`tone.` + one of `0-9*#` |
| `contacts.get` | D | |
| `contacts` | P | `seq`, `last`, `contacts`, `error`; first piece also `accounts`, `canEdit` |
| `contacts.changed` | P | |
| `contact.save` | D | `cid`, `id` (0 = new), `rev`, `first`, `last`, `company`, `starred`, `phones`, `emails`, `accountType`, `accountName` |
| `contact.delete` | D | `cid`, `id`, `rev` |
| `contact.photo.set` | D | `cid`, `id`, `rev`, `data` (base64 JPEG, empty removes) |
| `contact.result` | P | `cid`, `ok`, `error`, `id`. A stale `rev` is refused |
| `contact.merge` | D | `cid`, `ids`, `revs` (2 to 10 contacts shown as one; nothing deleted) |
| `contact.copy` | D | `cid`, `id`, `rev`, `accountType`, `accountName`, `move` |
| `notif.markRead` | D | `key`: presses that notification's Mark as read button |
| `contact.photo.get` / `contact.photo` | D / P | `ids` / `id`, `data` |
| `bt.pair` | D | `addr`: ask the phone to bond with this Bluetooth address |
| `bt.result` | P | `ok`, `error` |
| `chat.open` | D | `thread`: a notification on the phone that opens that chat in the texting app |
| `bt.settings` | D | a notification on the phone that opens this computer's page in Bluetooth settings, for turning on Calls |
| `notif.open` | D | `key`: a notification on the phone that opens what that notification opens, or else its app |
| `computer` | D | `bt`: this computer's Bluetooth address, for the phone's call audio setup |
| `addrs` | D | `addrs`: where the computer will listen from now on |
| `calls.get` | D | `contacts` (also send contacts) |
| `calls` | P | `calls` (up to 100, newest first), `contacts` if asked, `error`. Not stored by the computer |
| `call.dial` | D | `cid` (a repeat is ignored), `number`. No `*`/`#` codes or emergency numbers |
| `call.result` | P | `action` (or `dial`), `ok`, `error` |
| `unpair` | both | |

**At most once:** the phone records a `cid` durably *before* sending and never sends the
same `cid` twice. The desktop never resends automatically; after a dropped connection it
asks with `send.status`.

**Message object:** `kind` (`sms`/`mms`), `id`, `thread`, `date` (ms), `out`, `sender`,
`body`, `rcs`, `read`, `status`, `parts` [{`id`, `mime`, `name`}].
**Thread object:** `id`, `title`, `addresses`, `group`, `snippet`, `date`, `unread`, `sms`
(whether SMS/MMS sending is possible).

`epoch` identifies the phone's message database. If it changes, or a cursor is beyond the
phone's highest id, the phone sets `reset` and the desktop clears its cache.
`kind=mms` includes RCS chats that Google Messages copies into the MMS table. Group RCS
threads have one synthetic recipient, so `sender` always comes from the message's own
address rows.

## Video-call contacts (a separate listener)

Video calls between Tether Link installs use their own listener, never the phone link's: TCP port
47111 by default (`peer_port`), pinned mutual TLS 1.3 with each install's identity certificate,
the same 4-byte length + JSON framing (16 KiB before a contact is recognised, 128 KiB after). Only
certificates in the separate `contacts_v` list can make calls; the phone link's `peers` table is
never consulted, so a contact is never taken for the phone, nor the phone for a contact. Full
design, key schedule and threat model: [VIDEO_DESIGN.md](VIDEO_DESIGN.md) sections 3 to 5 and 13;
test vectors: `testvectors/video-v1.json`. Implementations: `core/src/vlink.rs` (desktop) and
`android/protocol/.../PeerLink.kt` (phone), tested against each other by `PeerInteropTest`.

**Pairing** (first message on a new connection, any certificate accepted, `a` = the install that
showed its code or listened, `b` = the one that connected):

| Message | From | Fields |
|---|---|---|
| `peer.who` | b / a | `name` (b's) / `name` (a's, only while its Add contact window is open, else null) |
| `peer.pair.qr` | b | `name`, `addrs`, `proof` = HMAC(secret, `tl1-peer-b` ‖ fpA ‖ fpB) |
| `peer.pair.ok` / `peer.pair.failed` | a | `name`, `addrs`, `proof` = HMAC(secret, `tl1-peer-a` ‖ fpA ‖ fpB) |
| `peer.pair.code` | b | `name`, `addrs`, `commit` = SHA-256(`tl1-peer-commit` ‖ nonceB) |
| `peer.pair.nonce` | a | `name`, `addrs`, `nonce` (nonceA) |
| `peer.pair.reveal` | b | `nonce` (nonceB); both show SHA-256(`tl1-peer-code` ‖ fpA ‖ fpB ‖ nonceA ‖ nonceB) as 6 digits |
| `peer.pair.confirm` | both | after each user said the codes match |
| `peer.pair.done` | a | |

The QR code is `tetherlink://peer?v=1&fp=…&s=…&n=…&a=…` (base64url fingerprint and 32-byte secret,
percent-encoded name, comma-separated `host:port` list). The Add contact window lasts five minutes,
allows one code pairing and three wrong proofs.

**Between contacts** (a connection from a known certificate; idle connections close after 60 s
without a call):

| Message | Fields |
|---|---|
| `peer.hello` | `v`, `addrs` (where the sender can be reached now; at most 8 `host:port`) |
| `ping` / `pong` | after 20 s of silence |
| `vc.hello` / `vc.hello2` | the signed ephemeral handshake (VIDEO_DESIGN §4), in clear |
| `vc.env` | `room`, `from`, `to`, `seq`, `ct`: one encrypted call body |

**Call bodies** (inside `vc.env`): `video.ring` (`kind` video or audio, `name`), `video.accept`
(`audioOnly`), `video.decline`, `video.busy`, `video.hangup` (`reason`; `verify` when a check
failed), `video.offer` / `video.answer` (`sdp`, `bind` = {`ts`, `nonce`, `sig`} over the SDP's
DTLS fingerprint), `video.ice` (unused: descriptions carry all candidates), `video.state`
(`camera`, `mic`, and `slow` when the sender paused its camera because its connection is too slow;
sound continues), `video.share` (Phase 2). An offer comes only from the caller and an answer only
from the callee, each only after `video.accept`; a description whose binding fails ends the call
with `verify` on both sides.

**Screen sharing.** Every description has three media lines in this order: audio, the camera
(`m=video`), the screen (a second `m=video`), all `sendrecv`. The screen line carries nothing until
its sender shares, so a share never needs a new offer. `video.share` (`state`, and `w`, `h` with
`on`) tells the other side what is happening: `asking` (the picker or consent sheet is open),
`on`, `cancelled` (the picker was dismissed; nothing was captured), `off` (stopped), `paused` (a
phone call stopped it). The viewer shows these in words and clears the picture on anything but
`on`. No message lets one side control the other's screen.

**Signaling server (Phase 3, optional).** When a contact cannot be reached directly, the same
`vc.hello`, `vc.hello2` and `vc.env` messages can go through a `tetherlink-signal` server
(`core/src/signal.rs`). Its address is `HOST:PORT/FINGERPRINT`: the fingerprint is the base64url
SHA-256 of the server's certificate, which the client pins (default port 47300). The client
connects with TLS 1.3 as its own device key (the same certificate its contacts know) and then
uses the same length-prefixed JSON frames, at most 64 KiB each:

| Client → server | Meaning |
| --- | --- |
| `sig.to` `to` (fingerprint), `m` (one `vc.hello`, `vc.hello2` or `vc.env`) | pass `m` to that identity |
| `sig.ask` `fp` | is that identity connected? |
| `ping` | keep-alive; answered with `pong` |

| Server → client | Meaning |
| --- | --- |
| `sig.from` `from`, `m` | a message from that identity (the server checked `from` against the sender's TLS key) |
| `sig.here` `fp`, `on` | answer to `sig.ask` |
| `sig.gone` `to` | that identity is not connected (the message was dropped) |
| `sig.refused` `to`, `why` | refused: not a setup message, `from` or `to` does not match the sender and target, no room, or the room belongs to two other identities. A frame over 64 KiB closes the connection |
| `sig.slow` | over the rate limit (20 messages a second, bursts of 60); the message was dropped |
| `sig.replaced` | another connection with the same key took over |

The server relays nothing else (no `peer.hello`, so it never sees addresses), binds a room to the
first two identities that use it, forgets a room after 30 minutes without messages and a client
after 90 seconds of silence. The receiver checks every message exactly as on a direct link: a
signature or envelope that does not verify ends the call with `verify`. A client dials a
contact's known addresses first, all at once, and uses the server when none answers within 3 s;
when the contact is not on the server either, the call ends with `offline` ("not online").

**Path words.** After connecting, each side reads its selected ICE candidate pair and shows how
the call goes: "Connected over your Wi-Fi" (the other end's address is local), "Connected over
the internet", or "Connected through a relay" (either end is a TURN relay candidate).

## Group calls

Source: `core/src/conf.rs`, `core/src/vlink.rs`; on the phone, `Conf.kt` and `PeerLink.kt`.
Both sides are tested against each other (`ConfInteropTest`).

**Legs.** A group call is made of ordinary two-person calls ("legs"): each has its own `vc.hello`
handshake, envelopes and DTLS binding. Without a server every two people have a leg (a mesh,
4 people at most); the one who joined later dials. Members who are not each other's contacts
reach each other with `conf.fwd {to, m}` through the host, who passes on only `vc.hello`,
`vc.hello2` and `vc.env` between two members, and only as the member it says it is from.

**Room messages** go inside a leg's envelopes (`body` of `vc.env`). Only the **host** may send
`conf.roster`, `conf.key`, `conf.remove`, `conf.lock`, `conf.end`, `conf.muteall`, `conf.mode`
and `conf.token`; every member checks that they arrived on its leg with the host and ignores
them otherwise, whatever the sender's window shows.

| Message | Meaning |
| --- | --- |
| `conf.roster {conf, host, mode, locked, sfu, members: [{fp, cert, name, guest, addrs, order}]}` | who is in; the certificates let members who are not contacts check each other |
| `conf.key {conf, epoch, key}` | the room's key; a new epoch after anyone leaves or is removed; keys only move forward |
| `conf.remove {conf, fp}` / `conf.lock {on}` / `conf.end` / `conf.muteall` | host controls |
| `conf.mode {conf, mode: "sfu", sfu}` | the call moves to a group-call server at `sfu` |
| `conf.token {conf, token}` | this member's join token for that server |
| `conf.chat {text, id}` / `conf.hand {up}` | anyone; chat is not stored |
| `conf.relay {from, m}` | through a server members have a leg only to the host, which passes on `conf.chat`, `conf.hand`, `video.share` and `video.state` this way |
| `video.view {cam}` | on one leg: stop or resume sending me your camera (its tile is off my screen) |
| `video.ring {…, conf: {id, host, mode, count, names}}` | a ring that invites to a group call, or a leg of one |

**Invite links.** `tetherlink://join#v=1&c=ROOM&i=INVITE&k=SECRET&h=HOST&x=EXPIRES&s=SIGNAL&a=ADDRS&t=TAG`:
the room id, the invite id, a 32-byte invite secret, the host's fingerprint, the expiry (seconds
since 1970), the signaling server and the host's local addresses (both percent-encoded), and an
HMAC-SHA256 tag (first 16 bytes) over all of it, keyed with the secret. Everything is in the fragment
(after `#`), which is not sent anywhere when a link is opened. A changed link is refused as
damaged, an expired one as expired, a revoked one by the host. The link does **not** carry the
room's media key: a guest gets that only after the host lets them in.

**Knocks.** A guest sends `vc.knock {v:1, room, conf, inv, from, to, ts, n, ct}` to the host, at
the link's addresses or through its signaling server: `ct` is AES-256-GCM under
HKDF-SHA256(secret, salt room id, info "tl-conf-knock-v1\0" + invite id), with every clear field as additional data, and holds
the guest's chosen name and certificate. The host answers `vc.knock2` the same way: wait, refused
(with words), or let in with the host's certificate. A replayed knock is not answered. Then the
host rings the guest as a leg. The waiting room is on by default; with it off, a valid knock is
let in at once.

**Group-call server (SFU).** `tetherlink-signal --sfu`, on the signaling server's TLS port: a
connection whose first message starts with `sfu.` goes to it.

- `sfu.join {token, sdp}` → `sfu.answer {sdp, seat}`, then `sfu.seats {seats: {fp: seat}}`
  whenever someone comes or goes; `sfu.error {words}`; `sfu.kick {fp}` (the host's token only) →
  `sfu.kicked` to the one removed; `sfu.leave`; `sfu.check {token}` → `sfu.ok {seats}` (the
  Settings test).
- The token is `base64url(json {r: room, f: fingerprint, x: expiry ms, h: host}) . base64url(tag)`,
  the tag HMAC-SHA256("tl-sfu-token-v1\0" + first part) with the server's secret. The server
  accepts it only from the TLS identity it names and before it expires (10 minutes after it was
  made). Only the host holds the secret (Settings > Connection), and makes a token for each
  member.
- The offer has a fixed layout so nothing is ever renegotiated: the sender's own sound, camera
  and screen (send only), then 8 groups of sound, camera and screen (receive only), one per seat.
  The server forwards each frame from seat *n* to everyone else's group *n*. ICE-lite, one UDP
  port for all calls.
- **Every frame is encrypted end to end before it is sent** (`core/src/sframe.rs`), in LiveKit's
  frame layout: `[clear codec header][AES-128-GCM ciphertext and tag][IV 12 bytes][12][key index]`.
  The clear header is 10 bytes of a VP8 keyframe, 3 of other VP8 frames and 1 of Opus, and is
  authenticated. The key is PBKDF2-HMAC-SHA256(HKDF-SHA256(room key, salt room id, info "tl-conf-media-v1\0" + epoch),
  "LKFrameEncryptionKey", 100 000 rounds); the key index is the epoch modulo 16 (libwebrtc's key ring); the previous key
  is kept for frames in flight. A frame that does not decrypt is dropped, and nothing is sent
  before a key is known.
- Phones take part as members (libwebrtc's FrameCryptor, the same frame layout and key
  derivation). A phone cannot host a call through a server; a phone app built before server support declines
  a ring for such a call and leaves a call that moves to one, saying why.
- No simulcast or SVC: each sender sends one quality to the server.
