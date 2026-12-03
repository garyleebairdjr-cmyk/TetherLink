# Running your own servers for video calls

On the same network, Tether Link video calls need no server at all: devices find each other
(mDNS) and connect directly. This page is for calls **across the internet**. Nothing here is set
up by default, and the app uses no third-party server unless you put one in Settings.

Three optional pieces, each with one job:

| Piece | What it does | Needed when |
| --- | --- | --- |
| STUN server | tells a device its public address, so the other side can try to reach it directly | both devices are behind ordinary home routers |
| TURN relay | carries the encrypted call when no direct path works | one side is behind a strict firewall or a carrier NAT; or you want "calls only through the relay" |
| Signaling server (`tetherlink-signal`) | passes the signed, encrypted call setup between devices that cannot reach each other's Tether Link port | the devices are not on the same network and neither can open a port |
| Group-call server (`tetherlink-signal --sfu`) | forwards group-call media it cannot read, so each person sends once instead of once per person | group calls of 5 to 8 people, or a weak upload with 4 |

What each one can and cannot learn: [VIDEO_PRIVACY.md](VIDEO_PRIVACY.md).

Where to put them in the app: on the computer, **Settings > Connection > Video calls and the
internet**; on Android, **Video calls > Video calls and the internet**. Each has a **Test**
button that says what worked ("STUN reached", "TURN relay allocated", "Signaling server
reachable") or what did not, in words.

All names, addresses and passwords below are placeholders (`example.com`, `203.0.113.10`,
`CHANGE_ME`). Use your own, and keep real passwords out of any repository.

## 1. The signaling server (`tetherlink-signal`)

A few hundred lines of Rust (`tools/tetherlink-signal`, `core/src/signal.rs`), one static
binary of about 3.5 MB, no database and no disk state unless you ask it to keep its key.

What it does: devices connect to it over TLS with their own Tether Link key; it passes only
call-setup messages (`vc.hello`, `vc.hello2`, `vc.env`) from one connected key to another. Those
messages are signed by the sender and encrypted for the receiver, so it can neither read nor
change them; a changed message is refused by the receiver. It checks that each message really
comes from the key on its TLS connection, binds each call to the first two keys that use it,
caps every message at 64 KiB, limits each client to 20 messages a second (bursts of 60), forgets
idle calls after 30 minutes, and never writes an IP address to its output.

### Build and run

    cargo build --release -p tetherlink-signal
    ./target/release/tetherlink-signal --listen 0.0.0.0:47300 --name signal.example.com --key-dir ~/.local/share/tetherlink-signal

It prints:

    tetherlink-signal 0.6.0 listening on TCP port 47300
    Address for clients: signal.example.com:47300/<fingerprint>

Put the whole `HOST:PORT/FINGERPRINT` line in each device's Signaling server field. The
fingerprint pins the server's certificate, so no certificate authority or domain is needed, and
nobody can stand in for the server.

- `--key-dir DIR` keeps the server's key (`device.key`, `device.crt`, mode 0600) so the
  fingerprint stays the same across restarts. Without it, a new key is made at every start and
  every device must be given the new address.
- `--stats MINUTES` prints counts now and then (connections, messages relayed, refused, slowed
  down); never addresses or keys. On stop it prints the totals.
- One static binary: `RUSTFLAGS="-C target-feature=+crt-static" cargo build --release -p
  tetherlink-signal --target x86_64-unknown-linux-gnu` gives a binary that needs no libraries.

Run it as an unprivileged user; it needs no root (the default port is above 1024).

### With Docker (one command)

From the repository root:

    docker build -f tools/tetherlink-signal/Dockerfile -t tetherlink-signal .
    docker run --rm -p 47300:47300 -v tetherlink-signal-key:/key tetherlink-signal --listen 0.0.0.0:47300 --key-dir /key

The image is the static binary on an empty base, running as `nobody`. Leave out `-v … --key-dir
/key` for no disk state at all.

### Behind TLS?

Not needed: the server already speaks TLS 1.3 and clients pin its key. Do **not** put it behind
a TLS-terminating proxy (nginx, Caddy, a cloud load balancer): clients would then see the
proxy's certificate, not the pinned one, and refuse it. A plain TCP forward (a port forward, or
a TCP stream proxy that passes bytes through) is fine.

## 2. A TURN relay (coturn)

coturn is a widely used TURN server (BSD-3-Clause), packaged by most Linux distributions. It is
not bundled with Tether Link. Install it on a machine with a public address.

What the Tether Link clients support today, so you can configure only that:

- TURN over **UDP** only (no TURN over TCP or TLS, no `turns:`).
- A fixed user name and password (the "long-term credential mechanism"). Time-limited
  credentials from a shared secret (`use-auth-secret`) are not supported yet.

`/etc/turnserver.conf` (only these lines; placeholders in capitals or under example.com):

    listening-port=3478
    # The machine's public address, and its private one if it is behind NAT:
    external-ip=203.0.113.10
    realm=turn.example.com
    fingerprint
    lt-cred-mech
    user=tetherlink:CHANGE_ME
    # Relayed calls use ports from this range; open them in the firewall (section 4).
    min-port=49160
    max-port=49200
    # Tether Link uses UDP only.
    no-tcp
    no-tls
    no-dtls
    no-tcp-relay
    no-cli
    no-multicast-peers
    # Never relay into this server's own networks.
    denied-peer-ip=0.0.0.0-0.255.255.255
    denied-peer-ip=10.0.0.0-10.255.255.255
    denied-peer-ip=100.64.0.0-100.127.255.255
    denied-peer-ip=127.0.0.0-127.255.255.255
    denied-peer-ip=169.254.0.0-169.254.255.255
    denied-peer-ip=172.16.0.0-172.31.255.255
    denied-peer-ip=192.168.0.0-192.168.255.255
    # coturn logs client addresses. To keep no record of who called when:
    no-stdout-log
    log-file=/dev/null

Then in the app: TURN server `turn.example.com:3478`, user name `tetherlink`, and the password.
The app keeps the user name and password in a file only your account (or, on Android, only the
app) can read, and never puts them in settings backups, logs or screenshots.

**Calls only through the relay** (the switch under the TURN settings) makes every call go
through it, so the other side never learns your address. Calls may be a little slower.

## 3. A STUN server

Any standard STUN server works. coturn above also answers STUN on the same port, so
`turn.example.com:3478` can go in the STUN list too. `stun-only` in coturn's configuration gives
a STUN-only server.

The app can also fill in two **public** STUN servers in one click (Nextcloud's and Cloudflare's).
It says who runs them and what they learn before it does; nothing is used until you choose that.

## 1b. The group-call server (`tetherlink-signal --sfu`)

The same binary, started with `--sfu`. Without it, a group call is a mesh: everyone sends their
camera to everyone, which works up to 4 people. With it, up to **8** people, each sending once.

    # a secret only you and the server know; at least 16 characters, kept outside any repository
    install -m 600 /dev/null ~/.config/tetherlink-sfu.secret
    head -c 32 /dev/urandom | base64 > ~/.config/tetherlink-sfu.secret
    ./target/release/tetherlink-signal --listen 0.0.0.0:47300 --name sfu.example.com \
        --key-dir ~/.local/share/tetherlink-signal \
        --sfu --sfu-secret-file ~/.config/tetherlink-sfu.secret \
        --sfu-udp 0.0.0.0:47400 --sfu-public 203.0.113.10

It prints the same `HOST:PORT/FINGERPRINT` address and a line "Group-call server: media on UDP
port 47400 (at most 8 people per call)". The server refuses to start with a secret shorter than
16 characters or starting with `CHANGE_ME`, and warns when other users can read the file.

- `--sfu-public` is the address devices reach the UDP port at (your public address, or the
  machine's LAN address for a server at home). The server offers only that one address: it
  must be reachable from every device in the call.
- In the app (the host's computer only): **Settings > Connection > Video calls and the internet >
  Group-call server**: paste the address and the content of the secret file, Save, then **Test**
  ("…accepts this secret. It takes 8 people per call."). The secret is kept in a file only your
  account can read, never in settings backups. Members need nothing: the host gives each one a
  join token, valid for 10 minutes, for their own key and this call only.
- In a call, the host moves it to the server from **People > Move to the group-call server**,
  or from the notice shown when a fifth person is refused.
- What it can see: who is in which call (keys and IP addresses), when, and how much each person
  sends; the first few bytes of each frame (the codec header: frame sizes, keyframes). Not the
  pictures, sound or shared screens: every frame is encrypted on the sender's computer with the
  call's own key, which the server never gets, and replaced when anyone leaves or is removed
  (docs/PROTOCOL.md, "Group calls"). There is no mode in which it sees the media.
- **Android phones join calls through it as members**, encrypting every frame on the phone
  with the call's key, like the computer. Only a computer can host a call through the server.
  Tested with an emulator and one computer on one local network so far, not on a real phone.
  Phones with an older app version decline such calls and say why.
- Windows and macOS (the window's own WebRTC) have no group calls at all in this version.

## 4. Firewall ports

On the **server** machine:

| Port | Protocol | For |
| --- | --- | --- |
| 47300 (or your `--listen` port) | TCP | signaling server (and group-call server joins) |
| 47400 (or your `--sfu-udp` port) | UDP | group-call server media |
| 3478 | UDP | STUN and TURN |
| 49160–49200 (your `min-port`–`max-port`) | UDP | relayed calls |

On a **computer running Tether Link**: nothing needs to be opened for calls that go through a
TURN relay. For direct calls from outside your network, open the UDP call ports set under
Settings > Connection > Video calls and the internet (47200–47299 by default), and the video
contacts port (TCP 47111 by default) if contacts should reach you without a signaling server.
The app does not open these for you on the internet side; its firewall helper opens ports for
private networks only.

On a phone nothing can be opened; Android picks its call ports itself.

## 5. What was tested and what was not

Run on the developer's Linux laptop, December 2026:

- `tetherlink-signal` built and run as above (with and without `--key-dir`; the static build
  too): two desktop copies called each other through it with no direct connection, and its
  output had no IP address (`scripts/video-loopback.sh --internet`); the phone's Kotlin code and
  the desktop's Rust code called each other through it in both directions (`PeerInteropTest`).
- A TURN relay: the tests used a small TURN server written with the `turn` Rust crate
  (`desktop/src-tauri/examples/turn-test-server.rs`), not coturn. Two desktop copies, and an
  Android emulator with a desktop copy, called each other with "calls only through the relay"
  and a shared screen arrived both times.
- The Android emulator reached the signaling server, the TURN relay and STUN through the
  Settings test buttons.

- The group-call server, in process on this computer (loopback): three desktop installs
  through it with frame encryption, and every frame it forwarded checked unreadable without the
  call's key; eight installs (every seat) at once. The `tetherlink-signal --sfu` binary itself
  was started and answered the Settings test; a call through it between separate computers,
  or across the internet, was not run.

Not tested:

- **coturn itself**: it is not installed on the test machine, and installing it needs your OK.
  The configuration above was checked by reading coturn's documentation only.
- **Docker**: the Dockerfile has never been built (Docker's service is off on the test machine,
  and building would download images).
- Any server on the real internet, across real home routers, carrier NAT or mobile data.
- A real phone (only the emulator), Windows and macOS.
