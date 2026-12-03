#!/usr/bin/env bash
# Two copies of Tether Link on this computer pair, call, and share a screen, by themselves, with a
# test pattern, a test tone and a fictional shared screen (nothing real is captured). Prints each
# copy's measurements and fails if a step did not work.
#   scripts/video-loopback.sh          in a hidden nested display (needs Xephyr), nothing on screen
#   scripts/video-loopback.sh --show   on this desktop: two windows appear for about a minute
# Each copy gets a new identity and contacts in a temporary folder, removed afterwards; the
# installed app, its data and the phone link are not touched.
set -euo pipefail
cd "$(dirname "$0")/.."
show=${1:-}
(cd desktop && npm run --silent build >/dev/null)
cargo build -q -p tetherlink --features custom-protocol
out=$(mktemp -d)
mkdir "$out/a" "$out/b"  # fresh identities and contacts each run, removed afterwards
trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$out"' EXIT
if [ "$show" != "--show" ]; then
  command -v Xephyr >/dev/null || { echo "Xephyr is not installed: run with --show, or install the xserver-xephyr package"; exit 2; }
  [ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ] || { echo "No desktop session to open the nested display in: skipped"; exit 2; }
  n=57; while [ -e "/tmp/.X11-unix/X$n" ]; do n=$((n + 1)); done
  Xephyr ":$n" -screen 1280x800 -nolisten tcp >/dev/null 2>&1 &
  sleep 2
  export DISPLAY=":$n" GDK_BACKEND=x11 WAYLAND_DISPLAY=
fi
export TETHERLINK_FAKE_MEDIA=1
TETHERLINK_DATA_DIR="$out/b" TETHERLINK_INSTANCE=loopb TETHERLINK_PEER_PORT=47132 TETHERLINK_SELFTEST=callee timeout 90 ./target/debug/tetherlink >"$out/b.log" 2>&1 &
b=$!
sleep 4
TETHERLINK_DATA_DIR="$out/a" TETHERLINK_INSTANCE=loopa TETHERLINK_PEER_PORT=47131 TETHERLINK_SELFTEST=caller:127.0.0.1:47132 timeout 85 ./target/debug/tetherlink >"$out/a.log" 2>&1 &
a=$!
wait $a || true
wait $b || true
python3 - "$out/a.log" "$out/b.log" <<'PY'
import json, sys
def report(p):
    for l in open(p, errors="replace"):
        if l.startswith("SELFTEST "):
            return json.loads(l[9:])
    sys.exit(f"no report from {p.split('/')[-1]}: the copy did not finish")
a, b = report(sys.argv[1]), report(sys.argv[2])
sa, sb = a.get("share") or {}, b.get("share") or {}
d, sd = a.get("delays") or {}, sb.get("delays") or {}
print(f"call: set up in {a.get('setupMs')} ms, first picture {a.get('firstPictureMs')} ms, camera {a.get('receivedFps')} fps, picture delay median {d.get('median')} ms, 90% {d.get('p90')} ms")
print(f"share: sent {sa.get('sentFps')} fps; received " + ", ".join(f"{s['fps']} fps" for s in sb.get("sessions", [])) + f"; delay median {sd.get('median')} ms, 90% {sd.get('p90')} ms")
print(f"share states seen by the viewer: {' → '.join(sb.get('states', []))}")
checks = {
    "the call connected with pictures": a.get("connected") and a.get("picture"),
    "a cancelled picker sent nothing": (sa.get("cancelled") or {}).get("framesSent") == 0 and (sa.get("cancelled") or {}).get("stateAfter") == "off",
    "the viewer was told it was cancelled": sb.get("states", [])[:2] == ["asking", "cancelled"],
    "two shares arrived": len(sb.get("sessions", [])) == 2 and all(s["frames"] > 20 for s in sb["sessions"]),
    "a second share started after the stop": sa.get("secondShare") == "on",
    "the last picture was cleared after each stop": sb.get("clearedAfterStop") == 2,
}
bad = [k for k, ok in checks.items() if not ok]
for k, ok in checks.items():
    print(("ok   " if ok else "FAIL ") + k)
sys.exit(1 if bad else 0)
PY
