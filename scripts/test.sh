#!/usr/bin/env bash
# Runs every automated test, including the Kotlin phone against the Rust desktop core.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo test --workspace
node --test desktop/src/lib.test.js
cargo build -p tetherlink-core --example interop_server
export TETHERLINK_INTEROP="$PWD/target/debug/examples/interop_server"
cd android && ./gradlew --console=plain :protocol:test
