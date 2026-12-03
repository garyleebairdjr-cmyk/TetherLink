#!/usr/bin/env python3
"""The introduction video: the narration in voice/TetherLink.mp3 over the demo-mode screenshots.

    scripts/make-intro-video.py [out.mp4]

Scene and caption times follow the narration (transcribed once with Whisper). Every picture is a
scrub-checked demo screenshot or a drawn title card, so the video shows no real data.
Needs Pillow and ffmpeg. Writes docs/media/tether-link-intro.mp4 by default. The narration file is
kept out of the repository (voice/ is ignored); the finished video carries it.
"""
import os, subprocess, sys
from PIL import Image, ImageDraw, ImageFilter, ImageFont

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SHOTS = os.path.join(ROOT, 'docs', 'screenshots')
AUDIO = os.path.join(ROOT, 'voice', 'TetherLink.mp3')
OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, 'docs', 'media', 'tether-link-intro.mp4')
W, H, FPS = 1920, 1080, 30
FADE = 0.35  # seconds of crossfade into each scene
END = 58.5   # the narration ends at 56.8; the last card holds a little longer

NOTO = '/usr/share/fonts/truetype/noto/NotoSans-{}.ttf'
font = lambda w, s: ImageFont.truetype(NOTO.format(w), s)
BG_TOP, BG_BOTTOM = (24, 28, 48), (40, 52, 110)
ACCENT = (143, 160, 255)
LOGO = Image.open(os.path.join(ROOT, 'desktop', 'src-tauri', 'icons', '512x512.png')).convert('RGBA')

# Captions: the narration's words, in the product's spelling.
CAPTIONS = [
    (0.0, 4.6, "Your phone is in the other room. It buzzes, and you're deep in work on your computer."),
    (5.1, 8.7, "Meet Tether Link. Tether Link puts your Android phone's texts,"),
    (9.0, 11.4, "notifications and calls right on your desktop."),
    (11.8, 14.7, "Read a conversation and type a reply with a real keyboard."),
    (15.1, 19.6, "See every notification as it lands. When a call comes in, you can decline it"),
    (19.7, 23.5, "or answer it on your computer, on your phone, or on the phone speaker,"),
    (23.8, 27.1, "all without reaching for your phone. You can switch while you're on the call."),
    (27.2, 31.2, "You can even edit your contacts and give them pictures from your computer."),
    (31.6, 34.3, "Getting connected is easy. Scan a code once,"),
    (34.5, 38.6, "over Wi-Fi or Bluetooth, and you're paired. And here's the best part."),
    (39.0, 43.1, "There's no account, no cloud server, no tracking and no ads."),
    (43.6, 47.7, "Your phone and your computer talk straight to each other, encrypted the whole way."),
    (48.1, 53.2, "It's free, open-source software, ready on Linux, with Windows and Mac builds on the way."),
]


def background():
    """A deep blue gradient, the app icon's colors."""
    g = Image.new('RGB', (1, H))
    for y in range(H):
        t = y / (H - 1)
        g.putpixel((0, y), tuple(int(a + (b - a) * t) for a, b in zip(BG_TOP, BG_BOTTOM)))
    return g.resize((W, H))


BG = background()


def rounded(im, r):
    m = Image.new('L', im.size, 0)
    ImageDraw.Draw(m).rounded_rectangle((0, 0, *im.size), r, fill=255)
    im = im.convert('RGBA')
    im.putalpha(m)
    return im


def framed(paths, box_h=880):
    """Screenshots side by side, scaled to box_h tall, with rounded corners and a soft shadow."""
    ims = [Image.open(os.path.join(SHOTS, p)).convert('RGB') for p in paths]
    ims = [im.resize((round(im.width * box_h / im.height), box_h), Image.LANCZOS) for im in ims]
    gap = 48
    total = sum(im.width for im in ims) + gap * (len(ims) - 1)
    if total > W - 120:  # too wide: shrink everything to fit
        k = (W - 120) / total
        ims = [im.resize((round(im.width * k), round(im.height * k)), Image.LANCZOS) for im in ims]
        total = sum(im.width for im in ims) + gap * (len(ims) - 1)
    canvas = BG.copy().convert('RGBA')
    shadow = Image.new('RGBA', (W, H), (0, 0, 0, 0))
    x = (W - total) // 2
    top = 40
    places = []
    for im in ims:
        y = top + (box_h - im.height) // 2
        ImageDraw.Draw(shadow).rounded_rectangle((x + 6, y + 14, x + im.width + 6, y + im.height + 14), 22, fill=(0, 0, 0, 120))
        places.append((im, x, y))
        x += im.width + gap
    canvas.alpha_composite(shadow.filter(ImageFilter.GaussianBlur(18)))
    for im, x, y in places:
        canvas.alpha_composite(rounded(im, 18), (x, y))
    return canvas.convert('RGB')


def centered(d, y, text, f, fill=(255, 255, 255)):
    w = d.textlength(text, font=f)
    d.text(((W - w) / 2, y), text, font=f, fill=fill)


def logo_card(lines, logo_size=220, y0=None):
    """The app icon with lines of (text, font, color) under it."""
    im = BG.copy()
    logo = LOGO.resize((logo_size, logo_size), Image.LANCZOS)
    height = logo_size + 40 + sum(f.size * 1.35 for _, f, _ in lines)
    y = y0 if y0 is not None else (H - 110 - height) / 2
    im.paste(logo, ((W - logo_size) // 2, int(y)), logo)
    y += logo_size + 40
    d = ImageDraw.Draw(im)
    for text, f, color in lines:
        centered(d, y, text, f, color)
        y += f.size * 1.35
    return im


def text_card(lines):
    im = BG.copy()
    d = ImageDraw.Draw(im)
    height = sum(f.size * 1.4 for _, f, _ in lines)
    y = (H - 110 - height) / 2
    for text, f, color in lines:
        centered(d, y, text, f, color)
        y += f.size * 1.4
    return im


def phone_and_computer():
    """The two devices with a lock between them: 'straight to each other, encrypted'."""
    im = BG.copy().convert('RGBA')
    desk = Image.open(os.path.join(SHOTS, 'desktop', 'desktop-11-chat-open.png')).convert('RGB')
    desk = desk.resize((1040, 650), Image.LANCZOS)
    phone = Image.open(os.path.join(SHOTS, 'android', 'android-04-connected.png')).convert('RGB')
    phone = phone.resize((330, 733), Image.LANCZOS)
    shadow = Image.new('RGBA', (W, H), (0, 0, 0, 0))
    sd = ImageDraw.Draw(shadow)
    px, py, dx, dy = 200, 120, 720, 160
    sd.rounded_rectangle((px + 6, py + 14, px + 336, py + 747), 40, fill=(0, 0, 0, 120))
    sd.rounded_rectangle((dx + 6, dy + 14, dx + 1046, dy + 664), 22, fill=(0, 0, 0, 120))
    im.alpha_composite(shadow.filter(ImageFilter.GaussianBlur(18)))
    im.alpha_composite(rounded(phone, 36), (px, py))
    im.alpha_composite(rounded(desk, 18), (dx, dy))
    d = ImageDraw.Draw(im)
    # A dashed link with a lock in the middle.
    y = 485
    for x in range(px + 350, dx - 14, 28):
        d.line((x, y, x + 14, y), fill=ACCENT, width=6)
    cx = (px + 330 + dx) // 2
    d.rounded_rectangle((cx - 34, y - 18, cx + 34, y + 38), 10, fill=ACCENT)
    d.arc((cx - 22, y - 52, cx + 22, y - 2), 180, 360, fill=ACCENT, width=9)
    d.line((cx - 22, y - 27, cx - 22, y - 16), fill=ACCENT, width=9)
    d.line((cx + 22, y - 27, cx + 22, y - 16), fill=ACCENT, width=9)
    d.ellipse((cx - 8, y + 2, cx + 8, y + 18), fill=BG_TOP)
    return im.convert('RGB')


B = lambda s: font('Bold', s)
SB = lambda s: font('SemiBold', s)
R = lambda s: font('Regular', s)
WHITE, SOFT = (255, 255, 255), (200, 208, 240)

# (start, picture). Each picture shows until the next start.
D = lambda f: f'desktop/{f}'
SCENES = [
    (0.0, text_card([('Your phone is in the other room.', SB(64), WHITE), ('It buzzes.', R(52), SOFT)])),
    (5.0, logo_card([('Tether Link', B(96), WHITE), ("Your Android phone's texts, notifications and calls, on your computer", R(38), SOFT)])),
    (8.8, framed([D('desktop-10-chats-list.png')])),
    (11.7, framed([D('desktop-12-chat-reply.png')])),
    (15.0, framed([D('desktop-19-notifications.png')])),
    (17.6, framed([D('desktop-24-call-incoming.png')])),
    (23.7, framed([D('desktop-26-call-on-computer.png')])),
    (25.6, framed([D('desktop-27-call-on-phone.png')])),
    (27.1, framed([D('desktop-30-contact-picture.png')])),
    (29.4, framed([D('desktop-31-contact-edit.png')])),
    (31.5, framed([D('desktop-02-connect-choose.png')])),
    (34.4, framed([D('desktop-03-connect-wifi-qr.png'), 'android/android-01-not-paired.png'])),
    (37.0, framed([D('desktop-09-connect-done.png'), 'android/android-04-connected.png'])),
    (38.9, text_card([('No account.', B(84), WHITE), ('No cloud server.', B(84), WHITE), ('No tracking. No ads.', B(84), WHITE)])),
    (43.5, phone_and_computer()),
    (48.0, logo_card([('Free and open source', B(76), WHITE), ('GPL-3.0  ·  Linux today  ·  Windows and macOS on the way', R(40), SOFT)], logo_size=170)),
    (53.7, logo_card([('Tether Link', B(104), WHITE), ("Your phone, right where you're working.", SB(46), ACCENT),
                      ('github.com/garyleebairdjr-cmyk/TetherLink', R(34), SOFT)])),
]

CAP_FONT = font('Medium', 40)


def caption_at(t):
    for a, b, text in CAPTIONS:
        if a - 0.1 <= t <= b + 0.35:
            return text
    return ''


def draw_caption(frame, text):
    if not text:
        return frame
    d = ImageDraw.Draw(frame, 'RGBA')
    words, lines, line = text.split(), [], ''
    for w in words:
        trial = f'{line} {w}'.strip()
        if d.textlength(trial, font=CAP_FONT) > W - 360:
            lines.append(line)
            line = w
        else:
            line = trial
    lines.append(line)
    lh = 54
    y = H - 40 - lh * len(lines)
    width = max(d.textlength(l, font=CAP_FONT) for l in lines)
    d.rounded_rectangle(((W - width) / 2 - 28, y - 14, (W + width) / 2 + 28, H - 34), 16, fill=(10, 12, 24, 190))
    for l in lines:
        centered(d, y, l, CAP_FONT)
        y += lh
    return frame


def zoomed(im, t, length):
    """A slow push-in: 100% to 104% over the scene."""
    k = 1 + 0.04 * min(1, t / max(length, 0.1))
    w, h = W / k, H / k
    x, y = (W - w) / 2, (H - h) / 2
    return im.resize((W, H), Image.BICUBIC, box=(x, y, x + w, y + h))


def frame_at(t):
    i = max(j for j, (s, _) in enumerate(SCENES) if s <= t)
    start, pic = SCENES[i]
    end = SCENES[i + 1][0] if i + 1 < len(SCENES) else END
    f = zoomed(pic, t - start, end - start)
    if i > 0 and t - start < FADE:  # crossfade from the previous scene's last frame
        ps, pp = SCENES[i - 1]
        prev = zoomed(pp, start - ps, start - ps)
        f = Image.blend(prev, f, (t - start) / FADE)
    if t > END - 0.6:  # fade to black at the very end
        f = Image.blend(f, Image.new('RGB', (W, H)), (t - (END - 0.6)) / 0.6)
    return draw_caption(f, caption_at(t))


def main():
    os.makedirs(os.path.dirname(OUT), exist_ok=True)
    n = int(END * FPS)
    ff = subprocess.Popen([
        'ffmpeg', '-v', 'error', '-y',
        '-f', 'rawvideo', '-pix_fmt', 'rgb24', '-s', f'{W}x{H}', '-r', str(FPS), '-i', '-',
        '-i', AUDIO,
        '-map', '0:v', '-map', '1:a', '-c:v', 'libx264', '-preset', 'slow', '-crf', '20', '-pix_fmt', 'yuv420p',
        '-c:a', 'aac', '-b:a', '160k', '-af', f'apad=whole_dur={END}', '-t', str(END),
        '-movflags', '+faststart', OUT], stdin=subprocess.PIPE)
    for k in range(n):
        ff.stdin.write(frame_at(k / FPS).tobytes())
        if k % (FPS * 10) == 0:
            print(f'  {k / FPS:4.0f} s', flush=True)
    ff.stdin.close()
    sys.exit(ff.wait())


if __name__ == '__main__':
    main()
