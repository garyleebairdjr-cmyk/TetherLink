# Video calls and screen sharing: beta checklist

One page for a tester. Tick each line, note what you saw, and keep it yourself: nothing here is
sent anywhere. Use test content only: no private windows, no real people on camera unless they
agreed, no screenshots of a real desktop or phone in reports.

**Setup**
- [ ] Both devices run this test version (computer: About; phone: main screen, bottom line).
- [ ] Paired as video contacts (Video → Add contact); the safety numbers match on both.

**Calls**
- [ ] Video call each way: rings, answer, both see and hear each other, no echo with speakers.
- [ ] Mute, camera off/on, Flip (phone), Speaker (phone): the other side shows it.
- [ ] Decline, no answer, busy, hang up from each side; the call log shows each.

**Sharing from the computer**
- [ ] Share → the system picker appears; Cancel → the other side says "cancelled sharing".
- [ ] Share a single window → it appears on the other side, readable; the camera tile stays.
- [ ] "You are sharing" is visible (call window bar, small bar, tray, notification).
- [ ] Stop sharing from each of them → the other side says "stopped sharing", no frozen picture.
- [ ] Settings → Screen sharing: frame rate, size and pointer changes take effect on the next share.

**Sharing from the phone**
- [ ] Share → the system consent sheet; Cancel → the other side says "cancelled sharing".
- [ ] Share → the other side sees the phone's screen; the notification has Stop sharing.
- [ ] Rotate the phone; switch to another app and back: the picture follows.
- [ ] Stop from the notification, from the call screen, and from Android's own status-bar chip.
- [ ] A phone call arrives while sharing: the share stops before the call screen shows.

**Viewing on the phone**
- [ ] Pinch-zoom, pan, double-tap, Fit to screen, Fit to width, Stop viewing / View.

**Across the internet** (only with servers you run; see docs/VIDEO_SELFHOST.md)
- [ ] Settings → Video calls and the internet is empty on a fresh install.
- [ ] Each Test button says what worked, or what is wrong, in words.
- [ ] Two different networks (e.g. home Wi-Fi and a phone hotspot): the call connects and says
      "over the internet" or "through a relay"; a share arrives each way.
- [ ] "Calls only through the relay" on: the call says "through a relay".
- [ ] Call someone whose device is off: "not online" within a few seconds, no endless ringing.
- [ ] "Local network only" on: a contact on another network cannot be called; same network still works.

**Group calls and picture quality**
- [ ] Three or four people: grid, mute, raise hand, chat; a guest by link waits until let in.
- [ ] Through your group-call server (if you run one): the phone joins and both sides see each other.
- [ ] Call details (computer: Devices → Call details; phone: Details): the connection and numbers look right.
- [ ] Picture quality / Settings → Video: 360p or data saver on, the other side sees a smaller picture.
- [ ] A slow connection (e.g. a weak hotspot): sound continues, the camera pauses and comes back.
- [ ] Phone battery: note the level before and after a 10-minute video call.

**Note for each test:** devices and versions, network (same Wi-Fi?), what failed, and the time.
