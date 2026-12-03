#!/usr/bin/env bash
# Two copies of Tether Link on this computer pair, call, and share a screen, by themselves, with a
# test pattern, a test tone and a fictional shared screen (nothing real is captured). Prints each
# copy's measurements and fails if a step did not work.
#   scripts/video-loopback.sh             in a hidden nested display (needs Xephyr), nothing on screen
#   scripts/video-loopback.sh --show      on this desktop: two windows appear for about a minute
#   scripts/video-loopback.sh --internet  as across the internet: the call is set up only through a
#                                         local signaling server (tools/tetherlink-signal) and the
#                                         caller sends only through a local TURN relay (test server)
# The copies find each other with Add contact > Nearby (mDNS), as people would on one network.
# Each copy gets a new identity and contacts in a temporary folder, removed afterwards; the
# installed app, its data and the phone link are not touched. Nothing is sent off this computer.
set -euo pipefail
cd "$(dirname "$0")/.."
show=0; internet=0
for a in "$@"; do case "$a" in --show) show=1 ;; --internet) internet=1 ;; *) echo "unknown option $a"; exit 2 ;; esac; done
(cd desktop && npm run --silent build >/dev/null)
cargo build -q -p tetherlink --features custom-protocol
out=$(mktemp -d)
mkdir "$out/a" "$out/b"  # fresh identities and contacts each run, removed afterwards
touch "$out/started"  # for the no-media check at the end
# KEEP=1 keeps the copies' logs (synthetic media only) for a look afterwards.
trap 'kill $(jobs -p) 2>/dev/null || true; if [ -n "${KEEP:-}" ]; then echo "logs kept in $out"; else rm -rf "$out"; fi' EXIT
if [ $internet = 1 ]; then
  cargo build -q -p tetherlink-signal
  cargo build -q -p tetherlink --example turn-test-server
  ./target/debug/tetherlink-signal --listen 127.0.0.1:47331 >"$out/signal.log" 2>&1 &
  sig=$!
  ./target/debug/examples/turn-test-server 47341 test CHANGE_ME >"$out/turn.log" 2>&1 &
  sleep 1
  url=$(sed -n 's/^Address for clients: HOST/127.0.0.1/p' "$out/signal.log")
  relay=$(sed -n 's/^turn-test-server listening on //p' "$out/turn.log")
  [ -n "$url" ] && [ -n "$relay" ] || { echo "the test servers did not start"; cat "$out/signal.log" "$out/turn.log"; exit 1; }
  # The caller: signaling server, TURN relay only; the callee: signaling server only.
  printf '{"signal_server":"%s","turn_server":"%s","relay_only":true}' "$url" "$relay" >"$out/a/config.json"
  printf '{"user":"test","pass":"CHANGE_ME"}' >"$out/a/turn-credentials.json"
  chmod 600 "$out/a/turn-credentials.json"
  printf '{"signal_server":"%s"}' "$url" >"$out/b/config.json"
fi
if [ $show = 0 ]; then
  command -v Xephyr >/dev/null || { echo "Xephyr is not installed: run with --show, or install the xserver-xephyr package"; exit 2; }
  [ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ] || { echo "No desktop session to open the nested display in: skipped"; exit 2; }
  n=57; while [ -e "/tmp/.X11-unix/X$n" ]; do n=$((n + 1)); done
  Xephyr ":$n" -screen 1280x800 -nolisten tcp >/dev/null 2>&1 &
  sleep 2
  export DISPLAY=":$n" GDK_BACKEND=x11 WAYLAND_DISPLAY=
fi
export TETHERLINK_FAKE_MEDIA=1
# CPU time of each copy over its whole run (/usr/bin/time), when available.
timer=(); [ -x /usr/bin/time ] && timer=(/usr/bin/time -f "CPU %U %S %e")
TETHERLINK_DATA_DIR="$out/b" TETHERLINK_INSTANCE=loopb TETHERLINK_PEER_PORT=47132 TETHERLINK_SELFTEST=callee timeout 90 "${timer[@]}" ./target/debug/tetherlink >"$out/b.log" 2>&1 &
b=$!
sleep 4
only=""; [ $internet = 1 ] && only=1
TETHERLINK_SIGNAL_ONLY=$only TETHERLINK_DATA_DIR="$out/a" TETHERLINK_INSTANCE=loopa TETHERLINK_PEER_PORT=47131 TETHERLINK_SELFTEST=caller:nearby timeout 85 "${timer[@]}" ./target/debug/tetherlink >"$out/a.log" 2>&1 &
a=$!
wait $a || true
wait $b || true
if [ $internet = 1 ]; then kill -TERM $sig; wait $sig || true; fi
python3 - "$out/a.log" "$out/b.log" "$internet" "$out/signal.log" "$out" <<'PY'
import json, sys, re, base64, subprocess, shutil
def report(p):
    for l in open(p, errors="replace"):
        if l.startswith("SELFTEST "):
            return json.loads(l[9:])
    sys.exit(f"no report from {p.split('/')[-1]}: the copy did not finish")
a, b = report(sys.argv[1]), report(sys.argv[2])
internet = sys.argv[3] == "1"
import os
shaped = bool(os.environ.get("TETHERLINK_TEST_NET"))
if a.get("error"): sys.exit(f"FAIL {a['error']}")
sa, sb = a.get("share") or {}, b.get("share") or {}
d, sd = a.get("delays") or {}, sb.get("delays") or {}
print(f"call: set up in {a.get('setupMs')} ms, first picture {a.get('firstPictureMs')} ms, camera {a.get('receivedFps')} fps, picture delay median {d.get('median')} ms, 90% {d.get('p90')} ms")
print(f"share: sent {sa.get('sentFps')} fps; received " + ", ".join(f"{s['fps']} fps" for s in sb.get("sessions", [])) + f"; delay median {sd.get('median')} ms, 90% {sd.get('p90')} ms")
print(f"share states seen by the viewer: {' → '.join(sb.get('states', []))}")
print(f"caller's estimate at the end: {a.get('bweKbps')} kbit/s; sending {a.get('camKbps')} kbit/s; camera encoder set to {(a.get('camSent') or {}).get('camTarget')} bit/s at {(a.get('camSent') or {}).get('camFpsTarget')} fps; loss coming in {a.get('lossIn')}")
print(f"sound: mouth-to-ear (test tone, to the playback buffer) caller hears {a.get('toneDelayMs')} ms, callee hears {b.get('toneDelayMs')} ms")
def cpu(p):
    m = re.findall(r"^CPU ([\d.]+) ([\d.]+) ([\d.]+)$", open(p, errors="replace").read(), re.M)
    return f"{(float(m[-1][0]) + float(m[-1][1])) / float(m[-1][2]) * 100:.0f}% of one core over {float(m[-1][2]):.0f} s" if m else "?"
print(f"CPU: caller {cpu(sys.argv[1])}, callee {cpu(sys.argv[2])} (debug build, whole run)")
readable = None
if b.get("shareShot") and shutil.which("tesseract"):
    png = sys.argv[5] + "/share-received.png"  # synthetic screen; removed with the folder
    open(png, "wb").write(base64.b64decode(b["shareShot"].split(",", 1)[1]))
    text = subprocess.run(["tesseract", png, "-", "--psm", "3"], capture_output=True, text=True).stdout
    # The words of the fictional screen's 26 px text (share.js drawFakeScreen), as OCR reads them.
    want = "shared screen test pattern nothing here is real the quick brown fox jumps over lazy dog text should stay sharp".split()
    got = set(re.findall(r"[a-z]+", text.lower()))
    score = sum(w in got for w in want) / len(want)
    readable = score >= 0.9
    print(f"share text read back by OCR: {score:.0%} of the words" + ("" if readable else f" ({' '.join(text.split())[:300]!r})"))
print(f"found by: {a.get('found')}; path: caller \"{a.get('path')}\", callee \"{b.get('path')}\"")
checks = {
    "the copies found each other nearby (mDNS)": a.get("found") == "nearby",
    "the call connected with pictures": a.get("connected") and a.get("picture"),
    "a cancelled picker sent nothing": (sa.get("cancelled") or {}).get("framesSent") == 0 and (sa.get("cancelled") or {}).get("stateAfter") == "off",
    "the viewer was told it was cancelled": sb.get("states", [])[:2] == ["asking", "cancelled"],
    # On a shaped network (scripts/video-measure.sh) a share sends fewer pictures on purpose.
    "two shares arrived": len(sb.get("sessions", [])) == 2 and all(s["frames"] > (20 if not shaped else 5) for s in sb["sessions"]),
    "a second share started after the stop": sa.get("secondShare") == "on",
    "the last picture was cleared after each stop": sb.get("clearedAfterStop") == 2,
    "the shared text arrived readable (OCR)": readable is not False,
}
if internet:
    import re
    log = open(sys.argv[4], errors="replace").read()
    relayed = re.search(r"(\d+) messages relayed", log)
    print(f"signaling server: {relayed.group(1) if relayed else '?'} messages relayed")
    checks["the call was set up through the signaling server"] = bool(relayed) and int(relayed.group(1)) > 5
    checks["the signaling server's log has no IP address"] = not re.search(r"\b\d{1,3}(\.\d{1,3}){3}\b|\[?[0-9a-f]*:[0-9a-f]*:[0-9a-f:]+\]?", log, re.I)
    checks["both sides say it goes through a relay"] = a.get("path") == b.get("path") == "Connected through a relay"
else:
    checks["both sides say it goes over the local network"] = a.get("path") == b.get("path") == "Connected over your Wi-Fi"
bad = [k for k, ok in checks.items() if not ok]
for k, ok in checks.items():
    print(("ok   " if ok else "FAIL ") + k)
sys.exit(1 if bad else 0)
PY
# The call left no media, session descriptions or ICE candidates in the logs, the data folders or
# anywhere else the app writes.
python3 scripts/check-no-media.py --logs "$out"/*.log --data "$out/a" "$out/b" --since "$out/started"
