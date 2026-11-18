"""Draws the app icon (a watch face) into crates/app/icons: icon.png and a
multi-size icon.ico. Run from the repository root: python3 build/make-icon.py"""
import math
import struct
import zlib


def png(n):
    px = bytearray()
    c = (n - 1) / 2
    r_face = n * 0.36
    for y in range(n):
        px.append(0)
        for x in range(n):
            dx, dy = x - c, y - c
            r = math.hypot(dx, dy)
            col, a = (0, 0, 0), 0
            if abs(dx) < n * 0.2 and r_face * 0.8 < abs(dy) < n * 0.5:
                col, a = (40, 48, 64), 255  # strap
            if r <= r_face + n * 0.04:
                col, a = (40, 48, 64), 255  # bezel
            if r <= r_face:
                col, a = (14, 165, 233), 255  # face
            if r <= r_face * 0.8:
                if abs(dx) < n * 0.025 and -r_face * 0.65 < dy <= 0:
                    col = (255, 255, 255)
                if abs(dy) < n * 0.025 and 0 <= dx < r_face * 0.5:
                    col = (255, 255, 255)
            px += bytes((*col, a))

    def chunk(t, d):
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)

    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", n, n, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(bytes(px), 9)) + chunk(b"IEND", b""))


sizes = [16, 32, 48, 256]
images = [png(s) for s in sizes]
ico = struct.pack("<HHH", 0, 1, len(sizes))
offset = 6 + 16 * len(sizes)
for s, d in zip(sizes, images):
    ico += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(d), offset)
    offset += len(d)
ico += b"".join(images)
open("crates/app/icons/icon.ico", "wb").write(ico)
open("crates/app/icons/icon.png", "wb").write(images[-1])
