#!/usr/bin/env bash
# The Phase 5 measurements on this computer: the two-copy loopback (scripts/video-loopback.sh)
# on a clean network, then with packet loss and bandwidth caps made by the app's own test shaper
# (TETHERLINK_TEST_NET, debug builds only; no sudo, no tc). Each copy shapes what it sends, so
# "5% loss" is 5% each way. Synthetic pictures, tone and screen only. Takes about 6 minutes.
# Prints each run's numbers; a run whose checks fail is shown, not hidden.
set -uo pipefail
cd "$(dirname "$0")/.."
for net in "" "loss=5" "loss=15" "kbps=2000" "kbps=500" "loss=5,delay=40,kbps=2000"; do
  echo "=== network: ${net:-clean (loopback, no shaping)}"
  TETHERLINK_TEST_NET="$net" scripts/video-loopback.sh "$@" 2>&1 | grep -vE "^ok " || true
done
