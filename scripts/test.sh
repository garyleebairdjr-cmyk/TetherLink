#!/usr/bin/env bash
# Runs every automated test, including the Kotlin phone against the Rust desktop core.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo test --workspace
node --test desktop/src/lib.test.js desktop/src/demo/demo.test.js
# Demo mode's fictional data must pass the same check as the screenshots.
python3 scripts/scrub-check.py demo/fixture.json
cargo build -p tetherlink-core --example interop_server --example vpeer
export TETHERLINK_INTEROP="$PWD/target/debug/examples/interop_server"
# Video-call signaling: the phone's Kotlin against the desktop's Rust.
export TETHERLINK_VPEER="$PWD/target/debug/examples/vpeer"
cd android && ./gradlew --console=plain :protocol:test
