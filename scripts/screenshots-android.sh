#!/usr/bin/env bash
# Android screenshots from demo mode on an emulator. Run by scripts/screenshots.sh.
#   scripts/screenshots-android.sh <emulator serial> <out dir>
# Installs the debug build on the emulator only (never on a real phone), sets a clean status bar
# (9:41, full battery and signal, no notifications), and shoots each demo scene in light and dark.
set -euo pipefail
S=${1:?emulator serial, for example emulator-5554}
OUT=${2:-docs/screenshots/android}
case "$S" in emulator-*) ;; *) echo "Refusing $S: screenshots run on an emulator only." >&2; exit 1 ;; esac
ROOT=$(cd "$(dirname "$0")/.." && pwd)
A="adb -s $S"
mkdir -p "$OUT"

(cd "$ROOT/android" && ./gradlew -q :app:assembleDebug)
$A install -r "$ROOT/android/app/build/outputs/apk/debug/app-debug.apk" >/dev/null

demo() { $A shell am broadcast -a com.android.systemui.demo -e command "$@" >/dev/null; }
$A shell settings put global sysui_demo_allowed 1
demo enter
demo clock -e hhmm 0941
demo battery -e level 100 -e plugged false
demo network -e wifi show -e level 4 -e fully true
demo network -e mobile hide
demo notifications -e visible false

n=0
TEXTS=$(mktemp)
trap 'rm -f "$TEXTS"' EXIT
shot() { # scene name caption group [scroll: 0 none, 1 a little, 2 to the end]
  local scene=$1 name=$2 caption=$3 group=$4 scroll=${5:-0}
  n=$((n + 1))
  local file
  file=$(printf 'android-%02d-%s.png' "$n" "$name")
  $A shell am start -S -W -n link.tether.app/.MainActivity --es demo "$scene" >/dev/null
  # Video scenes open a second screen and start drawing their test pictures.
  case "$scene" in video-*) sleep 5 ;; *) sleep 2.5 ;; esac
  if [ "$scroll" -gt 0 ]; then
    if [ "$scroll" = 1 ]; then $A shell input swipe 540 1700 540 1050 600
    else for _ in 1 2 3; do $A shell input swipe 540 1900 540 500 300; done; fi
    sleep 1
  fi
  $A exec-out screencap -p > "$OUT/$file"
  # The exact text on screen, for the scrub check.
  $A shell uiautomator dump /sdcard/ui.xml >/dev/null 2>&1 || true
  local text
  text=$($A shell cat /sdcard/ui.xml 2>/dev/null | grep -o 'text="[^"]*"' | sed 's/^text="//; s/"$//' | tr '\n' ' ' || true)
  python3 -c 'import json,sys; print(json.dumps({"file": sys.argv[1], "caption": sys.argv[2], "group": sys.argv[3], "text": sys.argv[4]}))' \
    "$file" "$caption" "$group" "$text" >> "$TEXTS"
  echo "  $file"
}

for theme in light dark; do
  if [ $theme = dark ]; then $A shell cmd uimode night yes >/dev/null; p='dark-'; c='Dark theme: '; g='Dark theme'; else $A shell cmd uimode night no >/dev/null; p=''; c=''; g='Phone app'; fi
  shot unpaired    "${p}not-paired"        "${c}Not paired yet: scan the computer's code" "$g"
  shot unpaired-bt "${p}pair-bluetooth"    "${c}Pairing by Bluetooth, with the computer listed" "$g" 1
  shot code        "${p}pair-code"         "${c}Comparing the 6-digit code" "$g"
  shot connected   "${p}connected"         "${c}Connected, everything allowed" "$g"
  shot connected   "${p}connected-more"    "${c}Call audio, in-call controls and the computer" "$g" 2
  if [ $theme = light ]; then
    shot setup     "setup-needed"          "Setup with some permissions still to allow" "$g"
    shot setup     "setup-needed-more"     "Call audio switches off" "$g" 2
    shot unpair    "unpair"                "Unpairing asks first" "$g"
    # Video calls: fictional contacts and drawn test pictures (VideoDemo.kt); no camera, no network.
    v='Phone video calls'
    shot video-contacts    "video-contacts"    "Video calls: contacts and group calls" "$v"
    shot video-quality     "video-quality"     "Video calls: Picture quality" "$v"
    shot video-incoming    "video-incoming"    "An incoming video call" "$v"
    shot video-call        "video-call"        "A two-person video call (test pattern)" "$v"
    shot video-details     "video-details"     "Call details, through a relay whose address is shown only in part" "$v"
    shot video-their-share "video-their-share" "The computer shares its screen (fictional)" "$v"
    shot video-sharing     "video-sharing"     "This phone shares its screen" "$v"
    shot video-group       "video-group"       "A group call of four (test patterns)" "$v"
    shot video-waiting     "video-waiting"     "Group call: someone in the waiting room" "$v"
    shot video-invite      "video-invite"      "Group call: an invite link and its QR code (fictional link)" "$v" 2
  fi
done
# The phone app's own tabs (docs/PHONE_UI.md), after the screens above so their numbers stay:
# fictional chats from demo/fixture.json.
t='Phone app: Chats'
$A shell cmd uimode night no >/dev/null
shot chats        "chats"         "Chats: every texting chat on the phone" "$t"
shot chat         "chat"          "A chat, with a link" "$t"
shot chat-picture "chat-picture"  "A chat with a picture, and a reply handed to Google Messages" "$t"
shot chat-group   "chat-group"    "A group chat" "$t"
shot chat-rcs     "chat-rcs"      "An RCS chat answered through Google Messages' notification" "$t"
shot chats-select "chats-select"  "Two chats selected" "$t"
shot chat-new     "chat-new"      "A new chat: recipients from contacts" "$t"
$A shell cmd uimode night yes >/dev/null
shot chats        "dark-chats"    "Dark theme: Chats" "Dark theme"
shot chat         "dark-chat"     "Dark theme: a chat" "Dark theme"
$A shell cmd uimode night no >/dev/null
t='Phone app: Calls and Contacts'
shot calls        "calls"         "Calls: the phone's call log" "$t"
shot calls-dial   "calls-dial"    "The dial pad, with the contact it matches" "$t"
shot contacts     "contacts"      "Contacts: favorites first, then A to Z" "$t"
shot contact      "contact"       "A contact: call, message, numbers and e-mail" "$t"
shot contact-edit "contact-edit"  "Editing a contact" "$t"
shot contacts-duplicates "contacts-duplicates" "Duplicates, merged as the phone's own Merge does" "$t"
$A shell cmd uimode night yes >/dev/null
shot calls        "dark-calls"    "Dark theme: Calls" "Dark theme"
shot contact      "dark-contact"  "Dark theme: a contact" "Dark theme"
$A shell cmd uimode night no >/dev/null
t='Phone app: Notifications'
shot notifs         "notifs"         "Notifications: sorted by kind, with reply, open and dismiss" "$t"
shot notifs-rule    "notifs-rule"    "Auto-dismiss notifications like this one" "$t"
shot notifs-rules   "notifs-rules"   "Auto-dismiss rules, and what the history suggests" "$t"
shot notifs-history "notifs-history" "A week's history, kept only on the phone" "$t"
$A shell cmd uimode night yes >/dev/null
shot notifs         "dark-notifs"    "Dark theme: Notifications" "Dark theme"
$A shell cmd uimode night no >/dev/null
demo exit
$A shell am force-stop link.tether.app

python3 - "$OUT" "$TEXTS" <<'EOF'
import json, sys
out, texts = sys.argv[1], sys.argv[2]
shots = [json.loads(l) for l in open(texts)]
json.dump({'shots': shots, 'failed': []}, open(f'{out}/shots.json', 'w'), indent=2)
print(f'{len(shots)} android screenshots')
EOF
