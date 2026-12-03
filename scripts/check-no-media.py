#!/usr/bin/env python3
"""Checks that a call left no media, session descriptions (SDP) or ICE candidates behind.

  check-no-media.py --logs FILE... --data DIR... [--since MARKER_FILE]

Logs: no SDP or ICE text, no long base64 blobs (encoded media or keys). A self-test's own
"SELFTEST " report line is skipped: it is the test's result, with a synthetic picture in it.
Data folders: only small settings files, none holding SDP or ICE text, no media files.
With --since: no file named for Tether Link under ~/.cache, ~/.local or ~/.config that is newer
than MARKER_FILE may be media. Prints what it checked; exits 1 on any finding.
"""
import os
import re
import sys

SDP = re.compile(
    r"(^|[\s\"'\\])(v=0|o=- \d|a=candidate|a=ice-ufrag|a=ice-pwd|a=fingerprint|m=(audio|video|application) \d)"
    r"|candidate:\d+ \d+ (udp|tcp) |\btyp (host|srflx|relay|prflx)\b",
    re.I | re.M,
)
BLOB = re.compile(r"[A-Za-z0-9+/_-]{400,}={0,2}")
MEDIA_EXT = {".webm", ".mkv", ".mp4", ".ivf", ".y4m", ".yuv", ".raw", ".h264", ".vp8", ".opus",
             ".ogg", ".wav", ".pcm", ".rtp", ".pcap", ".png", ".jpg", ".jpeg"}
SMALL = 512 * 1024


def args():
    a, cur = {"--logs": [], "--data": [], "--since": []}, None
    for x in sys.argv[1:]:
        if x in a:
            cur = x
        elif cur:
            a[cur].append(x)
        else:
            sys.exit(__doc__)
    return a


def text_findings(path, skip_report):
    out = []
    try:
        data = open(path, "rb").read()
    except OSError as e:
        return [f"{path}: cannot read ({e.strerror})"]
    text = data.decode("utf-8", "replace")
    for n, line in enumerate(text.splitlines(), 1):
        if skip_report and line.startswith("SELFTEST "):
            continue
        if SDP.search(line):
            out.append(f"{path}:{n}: session description or ICE candidate text")
        elif BLOB.search(line):
            out.append(f"{path}:{n}: a long encoded blob")
    return out


def main():
    a = args()
    found, checked = [], 0
    for log in a["--logs"]:
        if os.path.exists(log):
            found += text_findings(log, True)
            checked += 1
    files = 0
    for d in a["--data"]:
        for root, _, names in os.walk(d):
            for name in names:
                p = os.path.join(root, name)
                files += 1
                if os.path.splitext(name)[1].lower() in MEDIA_EXT:
                    found.append(f"{p}: a media file")
                elif os.path.getsize(p) > SMALL:
                    found.append(f"{p}: {os.path.getsize(p)} bytes, more than a settings file")
                else:
                    found += text_findings(p, False)
    elsewhere = 0
    for marker in a["--since"]:
        t = os.path.getmtime(marker)
        home = os.path.expanduser("~")
        for top in (".cache", ".local", ".config"):
            for root, _, names in os.walk(os.path.join(home, top)):
                if not re.search(r"tether", root, re.I):
                    continue
                for name in names:
                    p = os.path.join(root, name)
                    try:
                        if os.path.getmtime(p) <= t:
                            continue
                    except OSError:
                        continue
                    elsewhere += 1
                    if os.path.splitext(name)[1].lower() in MEDIA_EXT:
                        found.append(f"{p}: a media file written during the call")
    print(f"no-media check: {checked} logs, {files} files in the data folders, {elsewhere} app files changed elsewhere")
    for f in found:
        print("FAIL " + f)
    sys.exit(1 if found else 0)


if __name__ == "__main__":
    main()
