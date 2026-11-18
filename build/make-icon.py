"""Draws the app icon into crates/app/icons (icon.png and a multi-size
icon.ico) and the same mark as ui/public/logo.svg. The mark is a blue
triangle pointing up (in the spirit of Garmin's delta, not a copy of it) on
a dark rounded square, with a white sync ring from 48 px up.
Run from the repository root: python3 build/make-icon.py"""
import math
import struct
import zlib

BLUE = (0, 124, 195)
DARK = (31, 31, 31)
WHITE = (255, 255, 255)
SS = 4  # supersampling per axis, for smooth edges


def inside_triangle(x, y, n):
    # Upward triangle, a little below the centre so that it looks balanced.
    top = (n * 0.5, n * 0.17)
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


def pixel(x, y, n):
    if not in_rounded_square(x, y, n):
        return None
    if inside_triangle(x, y, n):
        if n >= 48 and in_ring(x, y, n):
            return WHITE
        return BLUE
    return DARK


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

# The same mark for the title bar, as a vector.
svg = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16">
<path d="M8 2.7 13.6 12.8H2.4z" fill="#007cc3"/>
</svg>
"""
open("ui/public/logo.svg", "w").write(svg)
