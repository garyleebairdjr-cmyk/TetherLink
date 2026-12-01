#!/usr/bin/env python3
"""Draws every icon from one set of paths. Needs python3-gi with Rsvg and cairo."""
import pathlib, sys
import cairo, gi
gi.require_version("Rsvg", "2.0")
from gi.repository import Rsvg

ROOT = pathlib.Path(__file__).resolve().parent.parent
ICONS = ROOT / "desktop/src-tauri/icons"
RES = ROOT / "android/app/src/main/res"
# Two interlocked links: a phone and a screen. Gaps make one pass over the other.
PHONE = "M260 219V356A44 44 0 0 1 216 400H154A44 44 0 0 1 110 356V156A44 44 0 0 1 154 112H216A44 44 0 0 1 260 156"
SCREEN = "M293 332H362A40 40 0 0 0 402 292V226A40 40 0 0 0 362 186H226A40 40 0 0 0 186 226V292A40 40 0 0 0 226 332"
TOP, BOTTOM, TINT = "#5874FF", "#2B3DB5", "#C9D3FF"

def svg(top=TOP, bottom=BOTTOM, tint=TINT, dot=None, pad=16, width=38):
    d = f'<circle cx="404" cy="108" r="92" fill="#fff"/><circle cx="404" cy="108" r="76" fill="{dot}"/>' if dot else ""
    s = 512 - 2 * pad
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512" width="512" height="512"><defs><linearGradient id="g" x1="0" y1="0" x2="0.35" y2="1">'
            f'<stop offset="0" stop-color="{top}"/><stop offset="1" stop-color="{bottom}"/></linearGradient></defs>'
            f'<rect x="{pad}" y="{pad}" width="{s}" height="{s}" rx="{round(s * .225)}" fill="url(#g)"/>'
            f'<g fill="none" stroke-width="{width}"><path d="{SCREEN}" stroke="{tint}"/><path d="{PHONE}" stroke="#fff"/></g>{d}</svg>')

def png(text, path, size):
    h = Rsvg.Handle.new_from_data(text.encode())
    im = cairo.ImageSurface(cairo.FORMAT_ARGB32, size, size)
    r = Rsvg.Rectangle(); r.x = r.y = 0; r.width = r.height = size
    h.render_document(cairo.Context(im), r)
    path.parent.mkdir(parents=True, exist_ok=True)
    im.write_to_png(str(path))

def android(name, text):
    p = RES / name
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(text)

def vector(size, inner):
    return (f'<vector xmlns:android="http://schemas.android.com/apk/res/android"\n    android:width="{size}dp" android:height="{size}dp" '
            f'android:viewportWidth="512" android:viewportHeight="512">\n{inner}</vector>\n')
def links(phone, screen, w):
    return "".join(f'    <path android:strokeColor="{c}" android:strokeWidth="{w}" android:pathData="{d}" />\n' for d, c in ((SCREEN, screen), (PHONE, phone)))

(ICONS / "icon.svg").write_text(svg() + "\n")
png(svg(), ICONS / "icon.png", 1024)
for n, s in (("32x32", 32), ("64x64", 64), ("128x128", 128), ("128x128@2x", 256), ("256x256", 256), ("512x512", 512)):
    # Thicker strokes keep the mark readable when small.
    png(svg(width=46 if s <= 32 else 42 if s <= 64 else 38, pad=8 if s <= 64 else 16), ICONS / f"{n}.png", s)
small = dict(width=46, pad=4)
png(svg(**small), ICONS / "tray.png", 64)
png(svg(dot="#F0483E", **small), ICONS / "tray-unread.png", 64)
png(svg("#8D93A3", "#5C6270", "#D5D8E0", **small), ICONS / "tray-offline.png", 64)

# Adaptive icon: the launcher crops to the middle two thirds.
group = lambda inner, k: f'    <group android:pivotX="256" android:pivotY="256" android:scaleX="{k}" android:scaleY="{k}">\n{inner}    </group>\n'
android("drawable/ic_launcher_foreground.xml", vector(108, group(links("#FFFFFF", TINT, 38), .62)))
android("drawable/ic_launcher_mono.xml", vector(108, group(links("#FFFFFF", "#FFFFFF", 38), .62)))
android("drawable/ic_launcher_background.xml", '<shape xmlns:android="http://schemas.android.com/apk/res/android">\n'
        f'    <gradient android:angle="270" android:startColor="{TOP}" android:endColor="{BOTTOM}" />\n</shape>\n')
android("mipmap-anydpi-v26/ic_launcher.xml", '<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">\n'
        '    <background android:drawable="@drawable/ic_launcher_background" />\n    <foreground android:drawable="@drawable/ic_launcher_foreground" />\n'
        '    <monochrome android:drawable="@drawable/ic_launcher_mono" />\n</adaptive-icon>\n')
android("drawable/ic_link.xml", vector(24, group(links("#FFFFFF", "#FFFFFF", 44), 1.3)))
if len(sys.argv) > 1:  # contact sheet
    sheet = cairo.ImageSurface(cairo.FORMAT_ARGB32, 760, 280); c = cairo.Context(sheet); c.set_source_rgb(.93, .93, .95); c.paint()
    c.set_source_rgb(.12, .12, .14); c.rectangle(0, 150, 760, 130); c.fill()
    x = 20
    for n in ("256x256", "128x128", "64x64", "32x32", "tray", "tray-unread", "tray-offline"):
        im = cairo.ImageSurface.create_from_png(str(ICONS / f"{n}.png")); k = min(1, 120 / im.get_width())
        for y in (15, 160):
            c.save(); c.translate(x, y); c.scale(k, k); c.set_source_surface(im, 0, 0); c.paint(); c.restore()
        x += im.get_width() * k + 20
    sheet.write_to_png(sys.argv[1])
