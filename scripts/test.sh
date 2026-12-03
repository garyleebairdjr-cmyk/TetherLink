#!/usr/bin/env bash
# Runs every automated test, including the Kotlin phone against the Rust desktop core, and ends
# with a list of what passed and what was skipped, and why. Stops at the first failure.
#
# Nothing here needs a cloud account, Docker or sudo: the TURN relay, the signaling server and the
# group-call server (SFU) used by the tests are built from this repository and run on 127.0.0.1
# with throwaway secrets. What needs more is listed as skipped at the end:
#   - a real coturn relay (needs Docker and the coturn image),
#   - the parts that need a nested display (Xephyr) when there is none,
#   - anything on a real phone (scripts/screenshots-android.sh and docs/TESTING.md, by hand).
# SOAK_MINUTES (default 10) sets the soak test's length; SKIP_SOAK=1 leaves it out (listed).
set -euo pipefail
cd "$(dirname "$0")/.."
passed=(); skipped=()
step() { echo; echo "=== $1"; }
ok() { passed+=("$1"); }
skip() { skipped+=("$1: $2"); echo "SKIPPED $1: $2"; }

step "Rust: every crate's tests"
cargo test --workspace
ok "Rust tests (core, desktop, signaling and group-call server)"

step "Eight people through the group-call server (local server, on its own: it needs the whole CPU)"
cargo test -p tetherlink -- --ignored --exact video::engine::tests::eight_through_the_group_call_server_is_the_most_and_a_ninth_is_refused
ok "eight through the group-call server (local tetherlink-signal --sfu)"

step "Desktop JavaScript"
node --test desktop/src/lib.test.js desktop/src/share.test.js desktop/src/netvideo.test.js desktop/src/adapt.test.js desktop/src/details.test.js desktop/src/demo/demo.test.js
ok "desktop JavaScript tests"

step "Demo mode's fictional data passes the screenshot check"
python3 scripts/scrub-check.py demo/fixture.json
ok "demo fixture scrub check"

cargo build -p tetherlink-core --example interop_server --example vpeer
cargo build -p tetherlink-signal
export TETHERLINK_SIGNAL="$PWD/target/debug/tetherlink-signal"
export TETHERLINK_INTEROP="$PWD/target/debug/examples/interop_server"
export TETHERLINK_VPEER="$PWD/target/debug/examples/vpeer"

# Two copies of the desktop app find each other nearby, call and share a synthetic screen through
# the real encoder, signaling and decoder, in a hidden nested display; then again set up only
# through a local signaling server and sent only through a local TURN relay. Each run ends with
# the no-media check (scripts/check-no-media.py). Nothing leaves this computer.
for mode in "" --internet; do
  name="two desktop copies call and share${mode:+ through a local signaling server and TURN relay}"
  step "$name"
  r=0; scripts/video-loopback.sh $mode || r=$?
  if [ "$r" = 2 ]; then skip "$name" "no nested display (Xephyr) or no desktop session"
  elif [ "$r" != 0 ]; then exit "$r"; else ok "$name; no media, SDP or candidates left behind"; fi
done

name="soak: ${SOAK_MINUTES:-10}-minute call with a share over a shaped network"
if [ -n "${SKIP_SOAK:-}" ]; then skip "$name" "SKIP_SOAK is set"
else
  step "$name"
  r=0; scripts/video-soak.sh || r=$?
  if [ "$r" = 2 ]; then skip "$name" "no nested display (Xephyr) or no desktop session"
  elif [ "$r" != 0 ]; then exit "$r"; else ok "$name"; fi
fi

step "Phone: the Kotlin protocol against the Rust core and the local servers"
(cd android && ./gradlew --console=plain :protocol:test)
ok "phone protocol tests (pairing, calls, group calls, group-call server, quality rules, log check)"

skip "a real coturn TURN relay" "needs Docker and the coturn image, which this script does not pull; the TURN path is tested with the built-in test relay above"
skip "the phone app on a real phone or emulator" "needs adb and a device: scripts/screenshots-android.sh and docs/TESTING.md §10"

echo
echo "=== Summary"
for p in "${passed[@]}"; do echo "passed   $p"; done
for s in "${skipped[@]}"; do echo "skipped  $s"; done
