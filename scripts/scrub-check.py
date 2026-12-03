#!/usr/bin/env python3
"""Fails if a screenshot shows anything that looks like real personal data.

    scripts/scrub-check.py <screenshots dir or text file>...

Reads every PNG with OCR (tesseract, when installed) and, for desktop shots, the exact page text that
the screenshot script saved in shots.json. Allowed: phone numbers 555-0100..0199, emails at
example.com/.org/.net, IP addresses in the documentation ranges, the all-zero Bluetooth address, and
the names in demo/fixture.json. A name list in ~/.config/tetherlink-scrub/denylist.txt (one entry per
line, never committed) is checked too when it exists.
"""
import ipaddress, json, os, re, shutil, subprocess, sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
FIX = json.load(open(os.path.join(ROOT, 'demo', 'fixture.json')))
NAMES = set(FIX['names']) | {c['name'] for c in FIX['contacts']}
DOC_NETS = [ipaddress.ip_network(n) for n in ('192.0.2.0/24', '198.51.100.0/24', '203.0.113.0/24', '127.0.0.0/8', '0.0.0.0/32')]
DENY = os.path.expanduser('~/.config/tetherlink-scrub/denylist.txt')

# Common given names, to spot a "First Last" that is not in the fixture.
GIVEN = set('''aaron adam adrian aiden alan albert alex alexander alice alicia allison amanda amber amy andrea andrew angela anna anne anthony april ashley austin barbara ben benjamin beth betty bill bob bobby brad brandon brenda brian brittany bruce bryan carl carlos carol caroline carrie catherine charles charlie chris christina christine christopher cindy claire cody connor craig crystal cynthia dale dan daniel danielle david dawn dean debbie deborah denise dennis derek diana diane donald donna doris dorothy douglas dylan earl ed edward elizabeth ellen emily emma eric erica erin ethan eugene evan evelyn frank fred gabriel george gerald gina glenn gloria grace greg gregory hannah harold harry heather helen henry holly howard ian isaac jack jackie jacob jacqueline james jamie jane janet janice jason jean jeff jeffrey jennifer jeremy jerry jesse jessica jill jim jimmy joan joe joel john johnny jon jonathan jose joseph joshua joyce juan judith judy julia julie justin karen kate katherine kathleen kathy katie keith kelly ken kenneth kevin kim kimberly kyle larry laura lauren lawrence leah lee linda lisa logan lori louis lucas luis luke lynn madison margaret maria marie marilyn mark martha martin mary matt matthew megan melissa michael michelle mike nancy natalie nathan nicholas nicole noah olivia pam pamela patricia patrick paul peter philip rachel ralph randy raymond rebecca richard rick robert roger ronald rose roy russell ruth ryan samantha samuel sandra sara sarah scott sean sharon shawn shirley sophia stephanie stephen steve steven susan tammy teresa terry thomas tiffany timothy tina todd tom tony tracy travis tyler valerie victoria vincent virginia walter wayne william zachary'''.split())

PHONE = re.compile(r'(?<![\d:])(?:\+?1[\s.-]?)?\(?(\d{3})\)?[\s.-]?(\d{3})[\s.-]?(\d{4})(?![\d:])')
EMAIL = re.compile(r'[\w.+-]+@([\w-]+(?:\.[\w-]+)+)')
IP = re.compile(r'(?<![\d.])(\d{1,3}(?:\.\d{1,3}){3})(?![\d.])')
MAC = re.compile(r'(?<![0-9A-Fa-f:])((?:[0-9A-Fa-f]{2}[:_-]){5}[0-9A-Fa-f]{2})(?![0-9A-Fa-f:])')
PAIR = re.compile(r'\b([A-Z][a-z]+) ([A-Z][a-z]+)\b')


def problems(text):
    out = []
    for m in PHONE.finditer(text):
        if not (m.group(2) == '555' and 100 <= int(m.group(3)) <= 199):
            out.append(f'phone number {m.group(0).strip()}')
    for m in EMAIL.finditer(text):
        if m.group(1).lower() not in ('example.com', 'example.org', 'example.net'):
            out.append(f'email {m.group(0)}')
    for m in IP.finditer(text):
        try:
            ip = ipaddress.ip_address(m.group(1))
        except ValueError:
            continue
        if not any(ip in n for n in DOC_NETS):
            out.append(f'IP address {ip}')
    for m in MAC.finditer(text):
        if set(re.sub(r'[:_-]', '', m.group(1))) != {'0'}:
            out.append(f'hardware address {m.group(1)}')
    for m in PAIR.finditer(text):
        if m.group(1).lower() in GIVEN and m.group(0) not in NAMES:
            out.append(f'name {m.group(0)}')
    for d in DENYLIST:
        if d.lower() in text.lower():
            out.append(f'denylisted "{d}"')
    return out


DENYLIST = [l.strip() for l in open(DENY)] if os.path.exists(DENY) else []
DENYLIST = [d for d in DENYLIST if d and not d.startswith('#')]


def ocr(png):
    r = subprocess.run(['tesseract', png, '-', '--psm', '11'], capture_output=True, text=True)
    return r.stdout


def main(dirs):
    have_ocr = shutil.which('tesseract') is not None
    if not all(os.path.isfile(d) for d in dirs):  # Text files need no OCR or denylist note.
        print('OCR:', 'tesseract' if have_ocr else 'SKIPPED, tesseract is not installed (sudo apt install tesseract-ocr)')
        print('Denylist:', f'{len(DENYLIST)} entries' if os.path.exists(DENY) else f'SKIPPED, {DENY} does not exist')
    bad, checked = [], 0
    for d in dirs:
        if os.path.isfile(d):
            checked += 1
            bad += [f'{d}: {p}' for p in problems(open(d).read())]
            continue
        texts = {}
        meta = os.path.join(d, 'shots.json')
        if os.path.exists(meta):
            texts = {s['file']: s.get('text', '') for s in json.load(open(meta))['shots']}
        for f in sorted(os.listdir(d)):
            if not f.endswith('.png'):
                continue
            checked += 1
            sources = [('page text', texts[f])] if f in texts else []
            if have_ocr:
                sources.append(('OCR', ocr(os.path.join(d, f))))
            for how, text in sources:
                for p in problems(text):
                    bad.append(f'{os.path.join(d, f)}: {p} ({how})')
            if not sources:
                bad.append(f'{os.path.join(d, f)}: not checked, no page text and no OCR')
    for b in sorted(set(bad)):
        print('FAIL', b)
    print(f'{checked} checked, {len(set(bad))} problems')
    return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:] or [os.path.join(ROOT, 'docs', 'screenshots', p) for p in ('desktop', 'android')
                                   if os.path.isdir(os.path.join(ROOT, 'docs', 'screenshots', p))]))
