#!/usr/bin/env bash
# Every screenshot for the docs and the store, from demo mode only (fictional data from demo/fixture.json).
#
#   scripts/screenshots.sh            desktop and Android
#   scripts/screenshots.sh desktop    desktop only
#   scripts/screenshots.sh android    Android only
#
# Desktop: Playwright drives the interface against the demo backend, light and dark, 1440x900 at 2x and
# 1280x800. Android: an emulator (the tetherlink_shots AVD, booted without a window if none is running)
# with a clean 9:41 status bar. Then scripts/scrub-check.py fails the run if any screenshot shows
# something that looks like real personal data, and docs/screenshots/INDEX.md is written.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
WHAT=${1:-all}
OUT=$ROOT/docs/screenshots
PORT=5190
cd "$ROOT"

if [ "$WHAT" != android ]; then
  [ -d desktop/node_modules/playwright ] || (cd desktop && npm install)
  (cd desktop && npx playwright install chromium >/dev/null)
  (cd desktop && exec npx vite --port $PORT --strictPort >/dev/null 2>&1) &
  VITE=$!
  trap 'kill $VITE 2>/dev/null || true' EXIT
  for _ in $(seq 60); do curl -fs "http://localhost:$PORT/" >/dev/null && break; sleep 0.5; done
  echo "Desktop:"
  node scripts/screenshots-desktop.mjs "http://localhost:$PORT" "$OUT/desktop"
fi

if [ "$WHAT" != desktop ]; then
  SERIAL=$(adb devices | awk '/^emulator-[0-9]+\tdevice/ {print $1; exit}')
  if [ -z "$SERIAL" ] && "${ANDROID_HOME:-$HOME/Android/Sdk}/emulator/emulator" -list-avds | grep -qx tetherlink_shots; then
    echo "Starting the tetherlink_shots emulator…"
    ("${ANDROID_HOME:-$HOME/Android/Sdk}/emulator/emulator" -avd tetherlink_shots -no-window -no-audio -no-boot-anim -no-snapshot-save -gpu swiftshader_indirect >/dev/null 2>&1 &)
    for _ in $(seq 90); do
      sleep 4
      SERIAL=$(adb devices | awk '/^emulator-[0-9]+\tdevice/ {print $1; exit}')
      [ -n "$SERIAL" ] && [ "$(adb -s "$SERIAL" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = 1 ] && break
    done
  fi
  if [ -n "$SERIAL" ]; then
    echo "Android ($SERIAL):"
    scripts/screenshots-android.sh "$SERIAL" "$OUT/android"
  else
    echo "Android: SKIPPED, no emulator. Create one with:"
    echo "  avdmanager create avd -n tetherlink_shots -k 'system-images;android-36;google_apis;x86_64' -d pixel_7"
  fi
fi

python3 - "$OUT" <<'EOF'
import json, os, sys
out = sys.argv[1]
lines = ['# Screenshots', '',
         'Made by `scripts/screenshots.sh` from demo mode. Every name, number, address and message is fictional',
         '(see `demo/fixture.json`); `scripts/scrub-check.py` checks each picture before it is kept.', '']
for platform in ('desktop', 'android'):
    meta = os.path.join(out, platform, 'shots.json')
    if not os.path.exists(meta):
        continue
    shots = json.load(open(meta))['shots']
    lines += [f'## {platform.capitalize()} ({len(shots)})', '']
    group = None
    for s in shots:
        if s['group'] != group:
            group = s['group']
            lines += ['', f'### {group}', '', '| Screenshot | Shows |', '| --- | --- |']
        lines.append(f"| [{s['file']}]({platform}/{s['file']}) | {s['caption']} |")
    lines.append('')
open(os.path.join(out, 'INDEX.md'), 'w').write('\n'.join(lines) + '\n')
print('Wrote docs/screenshots/INDEX.md')
EOF

echo "Scrub check:"
python3 scripts/scrub-check.py
