#!/usr/bin/env bash
# Soak test: two copies of Tether Link on this computer stay in one video call for SOAK_MINUTES
# (default 10) over a bad network made by the app's own software shaper (no sudo, no tc): each
# copy drops SOAK_NET's share of what it sends and delays it (default "loss=3,delay=40"). The
# caller shares a fictional screen for two minutes in the middle. Test pattern, test tone and
# fictional screen only; nothing real is captured and nothing leaves this computer.
#   scripts/video-soak.sh                    in a hidden nested display (needs Xephyr)
#   SOAK_MINUTES=2 scripts/video-soak.sh     a shorter run
# Checks: the call stays up, pictures keep arriving in every 10 s window, picture and sound delay
# do not creep up, the share arrives, memory does not keep growing, and nothing about the call is
# left in logs or on disk. Exits 2 (skipped) without Xephyr or a desktop session.
set -euo pipefail
cd "$(dirname "$0")/.."
minutes=${SOAK_MINUTES:-10}
net=${SOAK_NET:-loss=3,delay=40}
command -v Xephyr >/dev/null || { echo "Xephyr is not installed (package xserver-xephyr): soak test skipped"; exit 2; }
[ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ] || { echo "No desktop session to open the nested display in: soak test skipped"; exit 2; }
(cd desktop && npm run --silent build >/dev/null)
cargo build -q -p tetherlink --features custom-protocol
out=$(mktemp -d)
mkdir "$out/a" "$out/b"
touch "$out/started"
trap 'kill $(jobs -p) 2>/dev/null || true; if [ -n "${KEEP:-}" ]; then echo "logs kept in $out"; else rm -rf "$out"; fi' EXIT
n=57; while [ -e "/tmp/.X11-unix/X$n" ]; do n=$((n + 1)); done
Xephyr ":$n" -screen 1280x800 -nolisten tcp >/dev/null 2>&1 &
sleep 2
export DISPLAY=":$n" GDK_BACKEND=x11 WAYLAND_DISPLAY= TETHERLINK_FAKE_MEDIA=1 TETHERLINK_TEST_NET="$net"
limit=$((minutes * 60 + 120))
TETHERLINK_DATA_DIR="$out/b" TETHERLINK_INSTANCE=soakb TETHERLINK_PEER_PORT=47134 TETHERLINK_SELFTEST=callee timeout $limit ./target/debug/tetherlink >"$out/b.log" 2>&1 &
b=$!
sleep 4
TETHERLINK_DATA_DIR="$out/a" TETHERLINK_INSTANCE=soaka TETHERLINK_PEER_PORT=47133 TETHERLINK_SELFTEST="soak:$minutes:nearby" timeout $((limit - 5)) ./target/debug/tetherlink >"$out/a.log" 2>&1 &
a=$!
echo "soak: $minutes minutes over a shaped network ($net), started $(date +%H:%M)"
# Memory of each copy with its web views (the process and its children), every 10 s.
python3 - "$a" "$b" "$out/mem.tsv" <<'PY' &
import os, sys, time
pids, path = [int(sys.argv[1]), int(sys.argv[2])], sys.argv[3]
def tree(p):
    kids = {}
    for d in os.listdir("/proc"):
        if d.isdigit():
            try: kids.setdefault(int(open(f"/proc/{d}/stat").read().rsplit(")", 1)[1].split()[1]), []).append(int(d))
            except OSError: pass
    out, todo = [], [p]
    while todo:
        q = todo.pop(); out.append(q); todo += kids.get(q, [])
    return out
def rss(p):
    t = 0
    for q in tree(p):
        try: t += int(open(f"/proc/{q}/statm").read().split()[1]) * os.sysconf("SC_PAGE_SIZE")
        except OSError: pass
    return t
start = time.time()
with open(path, "w") as f:
    while any(os.path.exists(f"/proc/{p}") for p in pids):
        f.write(f"{time.time() - start:.0f}\t{rss(pids[0])}\t{rss(pids[1])}\n"); f.flush()
        time.sleep(10)
PY
wait $a || true
wait $b || true
python3 - "$out/a.log" "$out/b.log" "$out/mem.tsv" "$minutes" <<'PY'
import json, statistics, sys
def report(p):
    for l in open(p, errors="replace"):
        if l.startswith("SELFTEST "):
            return json.loads(l[9:])
    sys.exit(f"no report from {p.split('/')[-1]}: the copy did not finish")
a, b, minutes = report(sys.argv[1]), report(sys.argv[2]), int(sys.argv[4])
if a.get("error"): sys.exit(f"FAIL {a['error']}")
s = a.get("samples", [])
quarter = max(1, len(s) // 4)
def med(xs): xs = [x for x in xs if x is not None]; return statistics.median(xs) if xs else None
first, last = s[:quarter], s[-quarter:]
d0, d1 = med([x["delay"].get("median") for x in first if x.get("delay")]), med([x["delay"].get("median") for x in last if x.get("delay")])
t0, t1 = med([x["tone"] for x in first]), med([x["tone"] for x in last])
fps = [x["fps"] for x in s]
print(f"call set up in {a.get('setupMs')} ms over {a.get('path')}; {len(s)} windows of 10 s")
print(f"camera pictures per second: least {min(fps) if fps else '?'}, median {med(fps)}")
print(f"picture delay median: first quarter {d0} ms, last quarter {d1} ms")
print(f"sound delay (mouth-to-ear, test tone): first quarter {t0} ms, last quarter {t1} ms")
print(f"estimate: {med([x['bwe'] for x in s])} kbit/s median; round trip {med([x['rtt'] for x in s])} ms median")
sh, sb = a.get("share", {}), b.get("share", {})
print(f"share: sent {sh.get('sent')} pictures in {sh.get('secs', 0):.0f} s; received " + ", ".join(f"{x['frames']} pictures ({x['fps']} a second)" for x in sb.get("sessions", [])))
mem = [l.split("\t") for l in open(sys.argv[3]).read().split("\n") if l]
mem = [(float(t), int(x), int(y)) for t, x, y in mem]
early = [m for m in mem if m[0] >= min(60, minutes * 20)][:3] or mem[:3]  # once the call is up
late = mem[-4:-1] or mem[-1:]
def mb(v): return v / 1048576
grow = [mb(max(m[i] for m in late)) - mb(min(m[i] for m in early)) for i in (1, 2)]
print(f"memory (app and its web views): caller {mb(early[0][1]):.0f} → {mb(late[-1][1]):.0f} MB, callee {mb(early[0][2]):.0f} → {mb(late[-1][2]):.0f} MB")
checks = {
    f"the call stayed up for {minutes} minutes": len(s) >= minutes * 6 - 2 and all(x["phase"] == "connected" for x in s),
    "pictures arrived in every 10 s window": bool(fps) and min(fps) >= 3,
    "picture delay did not creep up": d0 is not None and d1 is not None and d1 <= max(2 * d0, d0 + 150),
    "sound delay stayed under 300 ms": all(x["tone"] is None or x["tone"] < 300 for x in s) and t1 is not None,
    "the share arrived": sh.get("sent", 0) > 0 and any(x["frames"] > 10 for x in sb.get("sessions", [])),
    "memory did not keep growing (under 150 MB each after the first minute)": all(g < 150 for g in grow),
}
for k, ok in checks.items():
    print(("ok   " if ok else "FAIL ") + k)
sys.exit(0 if all(checks.values()) else 1)
PY
python3 scripts/check-no-media.py --logs "$out"/*.log --data "$out/a" "$out/b" --since "$out/started"
