"""Draws the app icon: a map pin that opened into three pieces, with a globe
turning in the middle. The pin is a delta upside down, and the globe is a
triangle turned inside itself again and again, each layer a little smaller,
lying on the one before and casting its shadow on it. The light comes from
the top left. There is no background, only the icon for the Mac's Dock is on
a light tile, where the blue of the globe is clear on a light and a dark Dock.

Writes crates/app/ui/icon.svg (the drawing), crates/app/ui/logo.svg (a simpler
one for the title bar and the small sizes), and from them crates/app/icons:
icon.ico for Windows and icon-mac-<size>.png for the Mac.
Needs rsvg-convert. Run from the repository root: python3 build/make-icon.py"""
import math
import struct
import subprocess

ORANGE = ["#ff9f1c", "#ff7a2f", "#f2542d"]
GLOBE = [("#0077a8", "#8fe3f0"), ("#1f9d55", "#c9f28b"), ("#00a6c8", "#c6f6f4")]
CORE = "#fffbe0"
PIN_SHADE, GLOBE_SHADE = "#5a1a00", "#04263a"
SMALL_TO = 24  # the largest size in px drawn from logo.svg
ICO = [16, 20, 24, 28, 32, 40, 48, 64, 96, 128, 256]
MAC = [32, 256, 1024]


def mix(a, b, t):
    f = lambda c: [int(c[i:i + 2], 16) for i in (1, 3, 5)]
    return "#%02x%02x%02x" % tuple(round(x + (y - x) * t) for x, y in zip(f(a), f(b)))


def lerp(p, q, t):
    return p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t


def middle(pts):
    return sum(p[0] for p in pts) / len(pts), sum(p[1] for p in pts) / len(pts)


def light(a, b):
    """How much the side a-b of a clockwise polygon faces the light: 1 to -1."""
    return ((b[0] - a[0]) * 0.87 - (b[1] - a[1]) * 0.5) / math.hypot(b[0] - a[0], b[1] - a[1])


def turned(pts, t):
    return [lerp(pts[i], pts[(i + 1) % 3], t) for i in range(3)]


def n(v):
    return f"{round(v, 1):g}"


class Drawing:
    def __init__(self, edges):
        self.defs, self.body, self.edges = [], [], edges

    def facet(self, pts, p, q, stops):
        """A polygon with a gradient from p to q; the thin line in the same
        paint keeps the background from showing between facets that touch."""
        i = f"g{len(self.defs)}"
        self.defs.append(f'<linearGradient id="{i}" gradientUnits="userSpaceOnUse" x1="{n(p[0])}" y1="{n(p[1])}" x2="{n(q[0])}" y2="{n(q[1])}">'
                         + "".join(f'<stop offset="{o:g}" stop-color="{c}"/>' for o, c in stops) + "</linearGradient>")
        d = "M" + " L".join(f"{n(x)} {n(y)}" for x, y in pts) + "Z"
        self.body.append(f'<path d="{d}" fill="url(#{i})" stroke="url(#{i})" stroke-width=".7" stroke-linejoin="round"/>')

    def edge(self, a, b, w):
        k = light(a, b)
        if self.edges and k > 0:
            self.body.append(f'<path d="M{n(a[0])} {n(a[1])}L{n(b[0])} {n(b[1])}" stroke="#fff" stroke-opacity="{0.25 + 0.5 * k:.2f}" stroke-width="{w:g}" fill="none"/>')


def draw(steps, turn, gap, edges):
    g = Drawing(edges)
    pin = [(128 + (x - 128) * 0.93, 122 + (y - 130) * 0.93) for x, y in ((8, 26), (248, 26), (128, 234))]
    globe, c = turned(pin, 0.3), middle(pin)
    # the pin: three corners, each folded down the middle and moved outwards
    for i in range(3):
        t = [globe[i], pin[(i + 1) % 3], globe[(i + 1) % 3]]
        m = middle(t)
        k = gap / math.hypot(m[0] - c[0], m[1] - c[1])
        t = [(x + (m[0] - c[0]) * k, y + (m[1] - c[1]) * k) for x, y in t]
        fold = lerp(t[0], t[2], 0.5)
        for pts, l in (([t[0], t[1], fold], light(t[0], t[1])), ([fold, t[1], t[2]], light(t[1], t[2]))):
            g.facet(pts, t[1], fold, [(0, mix(ORANGE[i], "#ffffff", 0.2 + 0.22 * l)), (1, mix(ORANGE[i], PIN_SHADE, 0.22 - 0.22 * l))])
        g.edge(t[0], t[1], 1.6)
        g.edge(t[1], t[2], 1.6)
        g.edge(fold, t[1], 1.2)
    # the globe
    for s in range(steps):
        inner = turned(globe, turn)
        for i in range(3):
            a, far, b = inner[i], globe[(i + 1) % 3], inner[(i + 1) % 3]
            col = mix(*GLOBE[i], s / max(steps - 1, 1) * (1 if edges else 0.6))
            t = ((far[0] - a[0]) * (b[0] - a[0]) + (far[1] - a[1]) * (b[1] - a[1])) / ((b[0] - a[0]) ** 2 + (b[1] - a[1]) ** 2)
            k = 0.5 - 0.5 * light(a, b)
            deep = 0.5 * (1 - 0.5 * s / steps)
            g.facet([a, far, b], lerp(a, b, t), far, [(0, mix(col, GLOBE_SHADE, deep * (0.35 + 0.65 * k))),
                                                      (0.45, mix(col, GLOBE_SHADE, 0.1 * deep)), (1, mix(col, "#ffffff", 0.2 * (1 - k)))])
        for i in range(3):
            g.edge(inner[i], inner[(i + 1) % 3], 1.6 - s * 0.12)
        globe = inner
    g.facet(globe, min(globe), max(globe), [(0, "#ffffff"), (1, CORE)])
    return "<defs>" + "".join(g.defs) + "</defs>\n" + "\n".join(g.body)


def svg(inside, box=256):
    return f'<svg xmlns="http://www.w3.org/2000/svg" width="{box}" height="{box}" viewBox="0 0 {box} {box}">{inside}</svg>\n'


def png(text, size):
    return subprocess.run(["rsvg-convert", "-w", str(size), "-h", str(size)], input=text.encode(), stdout=subprocess.PIPE, check=True).stdout


full, small = draw(6, 0.2, 13, True), draw(2, 0.26, 17, False)
open("crates/app/ui/icon.svg", "w").write(svg(full))
open("crates/app/ui/logo.svg", "w").write(svg(small))

images = [png(svg(small if s <= SMALL_TO else full), s) for s in ICO]
head, at = struct.pack("<HHH", 0, 1, len(ICO)), 6 + 16 * len(ICO)
for s, d in zip(ICO, images):
    head += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(d), at)
    at += len(d)
open("crates/app/icons/icon.ico", "wb").write(head + b"".join(images))

# The drawing sits lower than the middle of its outline: the weight of a
# triangle that points down is near its top, so it would look too high.
TILE = ('<linearGradient id="tile" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#ffffff"/><stop offset="1" stop-color="#e9e4da"/></linearGradient>'
        '<rect x="100" y="100" width="824" height="824" rx="185" fill="url(#tile)"/><g transform="translate(212.7 253.2) scale(2.36)">')
for s in MAC:
    open(f"crates/app/icons/icon-mac-{s}.png", "wb").write(png(svg(TILE + (small if s <= SMALL_TO else full) + "</g>", 1024), s))
