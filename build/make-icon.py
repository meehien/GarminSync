"""Draws the app icon into crates/app/icons (icon.png and a multi-size
icon.ico) and the same mark as ui/public/logo.svg. The mark is a blue
triangle pointing up (in the spirit of Garmin's delta, not a copy of it) on
a dark rounded square, with a white sync ring from 24 px up (16 px is too
small for it). The title bar's SVG is the same drawing as a vector. For depth the
triangle is shaded as a pyramid (a lighter left face and a darker right
face), casts a soft shadow, and the square has a vertical gradient.
Run from the repository root: python3 build/make-icon.py"""
import math
import struct
import zlib

LIGHT_FACE = (38, 156, 222)
DARK_FACE = (0, 98, 160)
TILE_TOP = (52, 52, 56)
TILE_BOTTOM = (20, 20, 22)
WHITE = (255, 255, 255)
SS = 4  # supersampling per axis, for smooth edges
RING_FROM = 24  # smallest size in px that gets the sync ring


def inside_triangle(x, y, n):
    # Upward triangle, a little below the centre so that it looks balanced.
    top = (n * 0.5, n * 0.15)
    left = (n * 0.15, n * 0.80)
    right = (n * 0.85, n * 0.80)

    def side(a, b):
        return (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0])

    s1, s2, s3 = side(top, left), side(left, right), side(right, top)
    return (s1 <= 0 and s2 <= 0 and s3 <= 0) or (s1 >= 0 and s2 >= 0 and s3 >= 0)


def in_rounded_square(x, y, n):
    r = n * 0.22
    cx, cy = min(max(x, r), n - r), min(max(y, r), n - r)
    return math.hypot(x - cx, y - cy) <= r


def in_ring(x, y, n):
    # Two arcs with a gap at the top right and bottom left, like a sync sign.
    cx, cy = n * 0.5, n * 0.60
    r = math.hypot(x - cx, y - cy)
    if not (n * 0.105 <= r <= n * 0.155):
        return False
    a = math.degrees(math.atan2(y - cy, x - cx)) % 360
    return not (300 <= a <= 345 or 120 <= a <= 165)


def mix(a, b, t):
    return tuple(round(a[i] + (b[i] - a[i]) * t) for i in range(3))


def pixel(x, y, n):
    if not in_rounded_square(x, y, n):
        return None
    if inside_triangle(x, y, n):
        if n >= RING_FROM and in_ring(x, y, n):
            return WHITE
        if n >= RING_FROM and in_ring(x - n * 0.012, y - n * 0.018, n):
            return mix(DARK_FACE, (0, 0, 0), 0.35)  # the ring's shadow
        # Two faces of a pyramid meeting on the line from the apex down the
        # middle; each face gets a little lighter towards the top.
        face = LIGHT_FACE if x < n * 0.5 else DARK_FACE
        return mix(face, (255, 255, 255), max(0.0, 0.18 - y / n * 0.22))
    tile = mix(TILE_TOP, TILE_BOTTOM, y / n)
    if n >= 24:
        # Soft shadow below the triangle: darker the closer to it.
        for k, d in enumerate((0.025, 0.045, 0.065)):
            if inside_triangle(x, y - n * d, n):
                return mix(tile, (0, 0, 0), 0.55 - 0.15 * k)
    return tile


def png(n):
    rows = bytearray()
    for y in range(n):
        rows.append(0)
        for x in range(n):
            acc = [0, 0, 0, 0]
            for sy in range(SS):
                for sx in range(SS):
                    c = pixel(x + (sx + 0.5) / SS, y + (sy + 0.5) / SS, n)
                    if c:
                        acc[0] += c[0]
                        acc[1] += c[1]
                        acc[2] += c[2]
                        acc[3] += 1
            k = acc[3]
            if k:
                rows += bytes((acc[0] // k, acc[1] // k, acc[2] // k, 255 * k // (SS * SS)))
            else:
                rows += bytes(4)

    def chunk(t, d):
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)

    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", n, n, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(bytes(rows), 9)) + chunk(b"IEND", b""))


sizes = [16, 24, 32, 48, 64, 256]
images = [png(s) for s in sizes]
ico = struct.pack("<HHH", 0, 1, len(sizes))
offset = 6 + 16 * len(sizes)
for s, d in zip(sizes, images):
    ico += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(d), offset)
    offset += len(d)
ico += b"".join(images)
open("crates/app/icons/icon.ico", "wb").write(ico)
open("crates/app/icons/icon.png", "wb").write(images[-1])

# The same mark for the title bar, as a vector in a 16 x 16 box with the
# geometry and colours used above.
def hexc(c):
    return "#%02x%02x%02x" % c


def arc(a0, a1, r, cx=8.0, cy=9.6):
    p = lambda a: (cx + r * math.cos(math.radians(a)), cy + r * math.sin(math.radians(a)))
    (x0, y0), (x1, y1) = p(a0), p(a1)
    return "M%.2f %.2fA%.2f %.2f 0 0 1 %.2f %.2f" % (x0, y0, r, r, x1, y1)


ring = arc(345, 480, 2.08) + arc(165, 300, 2.08)
svg = f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16">
<defs><linearGradient id="t" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{hexc(TILE_TOP)}"/><stop offset="1" stop-color="{hexc(TILE_BOTTOM)}"/></linearGradient>
<linearGradient id="l" x1="0" y1="2.4" x2="0" y2="12.8" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="{hexc(mix(LIGHT_FACE, WHITE, 0.147))}"/><stop offset="1" stop-color="{hexc(LIGHT_FACE)}"/></linearGradient>
<linearGradient id="d" x1="0" y1="2.4" x2="0" y2="12.8" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="{hexc(mix(DARK_FACE, WHITE, 0.147))}"/><stop offset="1" stop-color="{hexc(DARK_FACE)}"/></linearGradient></defs>
<rect width="16" height="16" rx="3.52" fill="url(#t)"/>
<path d="M8 3.12 2.4 13.52H13.6z" fill="#000" opacity=".35"/>
<path d="M8 2.4 8 12.8H2.4z" fill="url(#l)"/><path d="M8 2.4 13.6 12.8H8z" fill="url(#d)"/>
<path d="{ring}" transform="translate(.19 .29)" fill="none" stroke="{hexc(mix(DARK_FACE, (0, 0, 0), 0.35))}" stroke-width=".8"/>
<path d="{ring}" fill="none" stroke="#fff" stroke-width=".8"/>
</svg>
"""
open("ui/public/logo.svg", "w").write(svg)
