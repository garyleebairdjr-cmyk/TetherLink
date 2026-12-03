#!/usr/bin/env bash
# Runs every automated test, including the Kotlin phone against the Rust desktop core.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo test --workspace
# Eight people through the group-call server (the tested maximum) needs the whole CPU: on its own.
cargo test -p tetherlink -- --ignored --exact video::engine::tests::eight_through_the_group_call_server_is_the_most_and_a_ninth_is_refused
node --test desktop/src/lib.test.js desktop/src/share.test.js desktop/src/netvideo.test.js desktop/src/adapt.test.js desktop/src/details.test.js desktop/src/demo/demo.test.js
# Demo mode's fictional data must pass the same check as the screenshots.
python3 scripts/scrub-check.py demo/fixture.json
cargo build -p tetherlink-core --example interop_server --example vpeer
cargo build -p tetherlink-signal
export TETHERLINK_SIGNAL="$PWD/target/debug/tetherlink-signal"
export TETHERLINK_INTEROP="$PWD/target/debug/examples/interop_server"
# Video-call signaling: the phone's Kotlin against the desktop's Rust.
export TETHERLINK_VPEER="$PWD/target/debug/examples/vpeer"
# Two copies of the desktop app find each other nearby, call and share a synthetic screen through
# the real encoder, signaling and decoder, in a hidden nested display; then again set up only
# through a local signaling server and sent only through a local TURN relay. Skipped without
# Xephyr or a desktop session. Nothing leaves this computer.
for mode in "" --internet; do
  r=0; scripts/video-loopback.sh $mode || r=$?
  if [ "$r" = 2 ]; then echo "video loopback $mode: skipped"; elif [ "$r" != 0 ]; then exit "$r"; fi
done
cd android && ./gradlew --console=plain :protocol:test
