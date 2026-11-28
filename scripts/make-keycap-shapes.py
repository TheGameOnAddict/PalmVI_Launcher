# SPDX-License-Identifier: GPL-3.0-or-later
# Art and SWF encoding adapted from Project Neptune VI 1.0.2 tools/gfx_input_icons.py.
# Uses PalmVI's bundled OFL fonts. No game data is used to build these atlases.
# To regenerate: python -m pip install skia-pathops==0.9.0
from functools import lru_cache
import math
import re
import struct
from pathlib import Path
import pathops

RETAIL_OFFSET = 293433344
RETAIL_SIZE = 28148
CANVAS = 64.0          # px, the retail glyph canvas
SOURCE_H = 192.0       # px, the approved icons' height
K = CANVAS / SOURCE_H  # approved px -> canvas px
TW = 20.0              # twips per px

# Pad glyph number -> icon. Numbers are the retail exports; what each shows was read off
# the retail art (4-11 D-pad, 12-20 left stick, 21-29 right stick, 30-33 A B X Y,
# 34-37 LB LT RB RT, 38 Menu, 39 View, 58/59 stick rotation). Keys follow the stand-in
# pad of victory-hle's gameinput.rs: Y is Tab, View is V, the mouse is the right stick
# (looking around; I/J/K/L too) and drives menus (A, B, D-pad steps).
BUTTONS = {
    4: "up", 5: "down", 6: "left", 7: "right",
    8: "arrows", 9: "arrows", 10: "updown", 11: "leftright",
    12: "w", 13: "s", 14: "a", 15: "d", 16: "f",
    17: "wasd", 18: "ws", 19: "ad", 20: "wasd",
    21: "mouse_up", 22: "mouse_down", 23: "mouse_left", 24: "mouse_right",
    25: "h", 26: "mouse", 27: "mouse_updown", 28: "mouse_leftright", 29: "mouse",
    30: "enter", 31: "backspace", 32: "x", 33: "tab",
    34: "q", 35: "e", 36: "z", 37: "c",
    38: "esc", 39: "v",
    58: "wasd", 59: "mouse",
}

BLACK = (0, 0, 0, 255)
WHITE = (255, 255, 255, 255)


# --- TrueType -----------------------------------------------------------------------

class Font:
    def __init__(self, path, inset_em=0):
        d = self.d = Path(path).read_bytes()
        self.inset_em = inset_em
        n = struct.unpack_from(">H", d, 4)[0]
        self.t = {}
        for i in range(n):
            tag, _, off, ln = struct.unpack_from(">4sIII", d, 12 + i * 16)
            self.t[tag.decode("latin1")] = off
        head = self.t["head"]
        self.upm = struct.unpack_from(">H", d, head + 18)[0]
        self.long_loca = struct.unpack_from(">h", d, head + 50)[0] != 0
        hhea = self.t["hhea"]
        self.ascender, self.descender = struct.unpack_from(">hh", d, hhea + 4)
        self.n_hmetrics = struct.unpack_from(">H", d, hhea + 34)[0]
        self.cmap = self._cmap()

    def _cmap(self):
        d, base = self.d, self.t["cmap"]
        for i in range(struct.unpack_from(">H", d, base + 2)[0]):
            pid, eid, off = struct.unpack_from(">HHI", d, base + 4 + i * 8)
            if (pid, eid) in ((3, 1), (0, 3), (0, 4)) and struct.unpack_from(">H", d, base + off)[0] == 4:
                return base + off
        raise SystemExit("font has no Unicode format-4 cmap")

    def glyph(self, ch):
        d, sub = self.d, self.cmap
        seg2 = struct.unpack_from(">H", d, sub + 6)[0]
        n = seg2 // 2
        ends = struct.unpack_from(">%dH" % n, d, sub + 14)
        starts = struct.unpack_from(">%dH" % n, d, sub + 16 + seg2)
        deltas = struct.unpack_from(">%dh" % n, d, sub + 16 + 2 * seg2)
        ranges = struct.unpack_from(">%dH" % n, d, sub + 16 + 3 * seg2)
        c = ord(ch)
        for i in range(n):
            if c <= ends[i]:
                if c < starts[i]:
                    break
                if ranges[i] == 0:
                    return (c + deltas[i]) & 0xFFFF
                g = struct.unpack_from(">H", d, sub + 16 + 3 * seg2 + 2 * i + ranges[i] + 2 * (c - starts[i]))[0]
                return (g + deltas[i]) & 0xFFFF if g else 0
        raise SystemExit("font lacks %r" % ch)

    def advance(self, gid):
        hm = self.t["hmtx"]
        i = min(gid, self.n_hmetrics - 1)
        return struct.unpack_from(">H", self.d, hm + 4 * i)[0]

    def contours(self, gid):
        """[[(x, y, on_curve)]] in font units, y up."""
        d, loca, glyf = self.d, self.t["loca"], self.t["glyf"]
        if self.long_loca:
            a, b = struct.unpack_from(">II", d, loca + 4 * gid)
        else:
            a, b = (v * 2 for v in struct.unpack_from(">HH", d, loca + 2 * gid))
        if a == b:
            return []
        off = glyf + a
        n = struct.unpack_from(">h", d, off)[0]
        if n < 0:
            # Some ASCII punctuation in Big Shoulders references a translated
            # component instead of storing its own outline.
            p, result = off + 10, []
            while True:
                flags, child = struct.unpack_from(">HH", d, p)
                if not (flags & 2) or flags & (8 | 64 | 128):
                    raise ValueError(f"Unsupported component transform in glyph {gid}")
                fmt = ">hh" if flags & 1 else ">bb"
                dx, dy = struct.unpack_from(fmt,d,p + 4)
                result.extend([[(x + dx, y + dy, on) for x,y,on in contour]
                               for contour in self.contours(child)])
                p += 4 + struct.calcsize(fmt)
                if not flags & 32:
                    return result
        ends = struct.unpack_from(">%dH" % n, d, off + 10)
        p = off + 10 + 2 * n
        count = ends[-1] + 1
        p += 2 + struct.unpack_from(">H", d, p)[0]
        flags = []
        while len(flags) < count:
            f = d[p]
            p += 1
            flags.append(f)
            if f & 8:
                flags.extend([f] * d[p])
                p += 1
        coords = []
        for short, same in ((2, 16), (4, 32)):
            v, vals = 0, []
            for f in flags[:count]:
                if f & short:
                    v += d[p] if f & same else -d[p]
                    p += 1
                elif not f & same:
                    v += struct.unpack_from(">h", d, p)[0]
                    p += 2
                vals.append(v)
            coords.append(vals)
        out, s = [], 0
        for e in ends:
            out.append([(coords[0][i], coords[1][i], bool(flags[i] & 1)) for i in range(s, e + 1)])
            s = e + 1
        return out


# --- geometry: contours are (start, [("L", p) | ("Q", ctrl, p)]) in canvas px ------------

def arc(cx, cy, r, a0, a1):
    """Quadratic segments for a circular arc, angles in degrees, y down."""
    n = max(1, int(math.ceil(abs(a1 - a0) / 45.0)))
    step = (a1 - a0) / n
    edges = []
    for i in range(n):
        t0 = math.radians(a0 + step * i)
        t1 = math.radians(a0 + step * (i + 1))
        tm = (t0 + t1) / 2
        rc = r / math.cos((t1 - t0) / 2)
        edges.append(("Q", (cx + rc * math.cos(tm), cy + rc * math.sin(tm)),
                      (cx + r * math.cos(t1), cy + r * math.sin(t1))))
    return edges


def rounded_rect(x, y, w, h, r):
    """Clockwise on screen (y down): the retail fill convention for outer contours."""
    r = min(r, w / 2, h / 2)
    start = (x + r, y)
    e = [("L", (x + w - r, y))]
    e += arc(x + w - r, y + r, r, -90, 0)
    e += [("L", (x + w, y + h - r))]
    e += arc(x + w - r, y + h - r, r, 0, 90)
    e += [("L", (x + r, y + h))]
    e += arc(x + r, y + h - r, r, 90, 180)
    e += [("L", (x, y + r))]
    e += arc(x + r, y + r, r, 180, 270)
    return (start, e)


def polyline(points, closed=False):
    pts = list(points)
    if closed:
        pts.append(pts[0])
    return (pts[0], [("L", p) for p in pts[1:]])


def transform(contours, sx, sy, tx, ty):
    """Scale then translate a list of contours."""
    f = lambda p: (p[0] * sx + tx, p[1] * sy + ty)
    out = []
    for start, edges in contours:
        out.append((f(start), [(e[0],) + tuple(f(p) for p in e[1:]) for e in edges]))
    return out


def svg_path(d):
    """The subset gen_keys.mjs uses: M, L, H, V (absolute)."""
    toks = re.findall(r"[MLHV]|-?\d+(?:\.\d+)?", d)
    out, cur, i, last = [], None, 0, "L"
    x = y = 0.0
    while i < len(toks):
        c = toks[i]
        if c in ("M", "L", "H", "V"):
            i += 1
        else:
            c = last
        if c == "M":
            x, y = float(toks[i]), float(toks[i + 1])
            i += 2
            cur = [(x, y)]
            out.append(cur)
            last = "L"
            continue
        if c == "L":
            x, y = float(toks[i]), float(toks[i + 1])
            i += 2
        elif c == "H":
            x = float(toks[i])
            i += 1
        else:
            y = float(toks[i])
            i += 1
        cur.append((x, y))
        last = c
    return [polyline(p) for p in out]


# --- layers: (fill rgba | None, line (width_px, rgba) | None, contours) ------------------

def text_layer(font, text, x, y, size, spacing, anchor="middle", baseline="central"):
    """Glyph outlines placed as SVG would: text-anchor middle, letter-spacing after
    every glyph, dominant-baseline central = y + (ascender + descender) / 2 em."""
    s = size / font.upm
    gids = [font.glyph(c) for c in text]
    width = sum(font.advance(g) * s + spacing for g in gids)
    pen = x - width / 2 if anchor == "middle" else x
    base = y + (font.ascender + font.descender) / 2 * s if baseline == "central" else y
    contours = []
    for g in gids:
        contours.extend(transform(glyph_outline(font, g), s, s, pen, base))
        pen += font.advance(g) * s + spacing
    return (BLACK, None, contours)


@lru_cache(maxsize=None)
def glyph_outline(font, gid):
    # TrueType fills overlapping strokes by winding. DefineShape3 uses even-odd
    # fill, so simplify the glyph before encoding it or the overlaps turn white.
    path = pathops.Path()
    path.fillType = pathops.FillType.WINDING
    for contour in font.contours(gid):
        start, edges = _glyph_contour(contour, 1, 0, 0)
        path.moveTo(*start)
        for edge in edges:
            if edge[0] == "L":
                path.lineTo(*edge[1])
            else:
                path.quadTo(*edge[1], *edge[2])
        path.close()
    path = pathops.simplify(path, clockwise=True)
    if font.inset_em:
        # The bundled condensed face has one weight. Offset the merged outline
        # inward on every boundary, including counters, for its lighter weight.
        edge = pathops.Path(path)
        edge.stroke(2 * font.inset_em * font.upm, pathops.LineCap.BUTT_CAP,
                    pathops.LineJoin.MITER_JOIN, 2)
        path = pathops.op(path, edge, pathops.PathOp.DIFFERENCE, clockwise=True)
        path.convertConicsToQuads(1.0)
    outline = []
    for verb, pts in path:
        if verb == pathops.PathVerb.MOVE:
            start, edges = pts[0], []
        elif verb == pathops.PathVerb.LINE:
            edges.append(("L", pts[0]))
        elif verb == pathops.PathVerb.QUAD:
            edges.append(("Q", *pts))
        elif verb == pathops.PathVerb.CUBIC:
            # Stroking a quadratic contour can produce cubic offset segments.
            # Subdivide until each quadratic approximation is within one font unit.
            prev = edges[-1][-1] if edges else start
            edges.extend(cubic_quadratics(prev, *pts))
        elif verb == pathops.PathVerb.CLOSE:
            if edges and edges[-1][-1] != start:
                edges.append(("L", start))
            outline.append((start, edges))
        else:
            raise ValueError(f"Unexpected outline verb {verb} in glyph {gid}")
    return outline


def cubic_quadratics(a, b, c, d):
    midpoint = lambda p,q: ((p[0]+q[0])/2, (p[1]+q[1])/2)
    qb = tuple((3*v-u)/2 for u,v in zip(a,b))
    qc = tuple((3*v-u)/2 for u,v in zip(d,c))
    if math.dist(qb,qc) <= 2:
        return [("Q",midpoint(qb,qc),d)]
    ab,bc,cd = midpoint(a,b),midpoint(b,c),midpoint(c,d)
    left,right = midpoint(ab,bc),midpoint(bc,cd)
    middle = midpoint(left,right)
    return cubic_quadratics(a,ab,left,middle) + cubic_quadratics(middle,right,cd,d)


def _glyph_contour(pts, s, dx, dy):
    P = [(x * s + dx, -y * s + dy, on) for x, y, on in pts]
    # start on an on-curve point (or the midpoint of the first two off-curve points)
    k = next((i for i, p in enumerate(P) if p[2]), None)
    if k is None:
        a, b = P[0], P[1]
        P = [((a[0] + b[0]) / 2, (a[1] + b[1]) / 2, True)] + P[1:] + [P[0]]
    else:
        P = P[k:] + P[:k]
    start = P[0][:2]
    edges, n, i = [], len(P), 1
    while i <= n:
        p = P[i % n]
        if p[2]:
            edges.append(("L", p[:2]))
            i += 1
            continue
        q = P[(i + 1) % n]
        end = q[:2] if q[2] else ((p[0] + q[0]) / 2, (p[1] + q[1]) / 2)
        edges.append(("Q", p[:2], end))
        i += 2 if q[2] else 1
    if edges and edges[-1][-1] != start:
        edges.append(("L", start))
    return (start, edges)


def keycap(w):
    """gen_keys.mjs keycap(): rect 8,8,(w-16)x176 rx 36, white, 10 px black stroke."""
    return (WHITE, (10.0, BLACK), [rounded_rect(8, 8, w - 16, SOURCE_H - 16, 36)])


def strokes(d_list, width=6.0, tx=0.0, ty=0.0, scale=1.0):
    contours = []
    for d in d_list:
        contours += transform(svg_path(d), scale, scale, tx, ty)
    return (None, (width * scale, BLACK), contours)


ICON = {  # gen_keys.mjs I{} paths, 40x40 boxes
    "up": ["M20 4 V36", "M20 4 L8 16", "M20 4 L32 16"],
    "down": ["M20 36 V4", "M20 36 L8 24", "M20 36 L32 24"],
    "left": ["M4 20 H36", "M4 20 L16 8", "M4 20 L16 32"],
    "right": ["M36 20 H4", "M36 20 L24 8", "M36 20 L24 32"],
    "backspace": ["M36 6 V34", "M30 20 H6", "M6 20 L16 10", "M6 20 L16 30"],
    "tab": ["M4 6 V34", "M10 20 H36", "M36 20 L24 10", "M36 20 L24 30"],
    "caps": ["M20 2 V22", "M20 2 L9 13", "M20 2 L31 13", "M8 32 H32"],
    "del": ["M4 20 H26", "M26 20 L16 10", "M26 20 L16 30", "M32 6 V34"],
    "space": ["M0 6 V34 H40 V6"],
    "enter": ["M4 4 H34 V28 H2", "M2 28 L14 18", "M2 28 L14 38"],
}


def glyph_key(font, text, w=192.0, size=108.0, dy=0.0):
    spacing = 0.6 if len(text) > 1 else 0.0
    return w, [keycap(w), text_layer(font, text, w / 2, 96 + dy, size, spacing)]


# Word keys (ENTER, TAB, ESC): the approved set used 68-78 px text, which reads small
# next to the 108 px letters once the title draws a prompt at ~27 px. They use this
# size, and the key is as wide as its text and mark need.
WORD_SIZE = 88.0
WORD_SPACING = 1.0
WORD_MARGIN = 28.0   # inside the 10 px border, each side
WORD_GAP = 14.0      # text to mark
MARK_SCALE = 1.1     # the 40 px stroke marks, grown with the text


def text_width(font, text, size, spacing):
    s = size / font.upm
    return sum(font.advance(font.glyph(c)) * s for c in text) + spacing * (len(text) - 1)


def word_key(font, text, icon=None, square=False):
    """A key as wide as its text and mark; `square` keeps it to the 64 px slot and
    sets the text smaller instead (stick keys, which also sit in list prompts where
    the label follows the slot closely)."""
    size = WORD_SIZE
    tw = text_width(font, text, size, WORD_SPACING)
    mark = 40 * MARK_SCALE if icon else 0.0
    room = SOURCE_H - 2 * WORD_MARGIN - 20
    if square and tw > room:
        size *= room / tw
        tw = text_width(font, text, size, WORD_SPACING)
    inner = tw + (WORD_GAP + mark if icon else 0.0)
    w = SOURCE_H if square else max(SOURCE_H, inner + 2 * WORD_MARGIN + 20)
    left = (w - inner) / 2
    layers = [keycap(w), text_layer(font, text, left, 96, size, WORD_SPACING, anchor="start")]
    if icon:
        layers.append(strokes(ICON[icon], tx=left + tw + WORD_GAP, ty=(SOURCE_H - mark) / 2, scale=MARK_SCALE))
    return w, layers


def symbol_key(icon, w=192.0, scale=1.35):
    box = 40 * scale
    return w, [keycap(w), strokes(ICON[icon], tx=(w - box) / 2, ty=(SOURCE_H - box) / 2, scale=scale)]


def pair_key(a, b, w=192.0, scale=1.0):
    """Two arrow strokes side by side (composites for the D-pad and stick pairs)."""
    box = 40 * scale
    gap = 12
    x0 = (w - 2 * box - gap) / 2
    y0 = (SOURCE_H - box) / 2
    return w, [keycap(w), strokes(ICON[a], tx=x0, ty=y0, scale=scale),
               strokes(ICON[b], tx=x0 + box + gap, ty=y0, scale=scale)]


def arrows_key(w=192.0):
    """Four arrows in a cross: the whole D-pad."""
    s = 0.8
    box = 40 * s
    cx, cy = w / 2, SOURCE_H / 2
    at = {"up": (cx - box / 2, cy - box - 2), "down": (cx - box / 2, cy + 2),
          "left": (cx - box - 6 - box / 2, cy - box / 2), "right": (cx + box / 2 + 6, cy - box / 2)}
    layers = [keycap(w)]
    for name, (x, y) in at.items():
        layers.append(strokes(ICON[name], tx=x, ty=y, scale=s))
    return w, layers


def mouse_key(mode):
    """gen_keys.mjs mouseKey(): body 60x108 rx 28 at the key centre (shifted for arrows)."""
    w = 192.0
    shift = {"up": (0, 16), "down": (0, -16), "left": (18, 0), "right": (-18, 0),
             "updown": (0, 0), "leftright": (0, 0)}.get(mode, (0, 0))
    cx, cy = 96 + shift[0], 98 + shift[1]
    layers = [keycap(w)]
    if mode in ("lclick", "rclick"):
        sgn = -1 if mode == "lclick" else 1
        # quadrant x in [0, sgn*30], y in [-54, -18] clipped by the body's corner (r 28)
        # clockwise on screen, as the retail fills are
        if sgn < 0:
            start = (0, -18)
            e = [("L", (-30, -18)), ("L", (-30, -26))] + arc(-2, -26, 28, 180, 270) + [("L", (0, -54)), ("L", (0, -18))]
        else:
            start = (0, -54)
            e = [("L", (2, -54))] + arc(2, -26, 28, 270, 360) + [("L", (30, -18)), ("L", (0, -18)), ("L", (0, -54))]
        layers.append((BLACK, None, transform([(start, e)], 1, 1, cx, cy)))
    layers.append((None, (5.0, BLACK), transform([rounded_rect(-30, -54, 60, 108, 28)], 1, 1, cx, cy)))
    layers.append((None, (4.0, BLACK), transform(svg_path("M0 -54 V-18") + svg_path("M-30 -18 H30"), 1, 1, cx, cy)))
    if mode == "middle":
        layers.append((BLACK, None, transform([rounded_rect(-8, -46, 16, 24, 5)], 1, 1, cx, cy)))
    elif mode == "scrollup":
        layers.append((None, (5.0, BLACK), transform(svg_path("M0 -50 V-28") + svg_path("M0 -50 L-8 -40") + svg_path("M0 -50 L8 -40"), 1, 1, cx, cy)))
    elif mode == "scrolldown":
        layers.append((None, (5.0, BLACK), transform(svg_path("M0 -24 V-46") + svg_path("M0 -24 L-8 -34") + svg_path("M0 -24 L8 -34"), 1, 1, cx, cy)))
    else:
        layers.append((WHITE, (4.0, BLACK), transform([rounded_rect(-7, -44, 14, 20, 5)], 1, 1, cx, cy)))
    arrow = {
        "up": (96, 30, ["M0 22 V0", "M0 0 L-10 12", "M0 0 L10 12"]),
        "down": (96, 162, ["M0 -22 V0", "M0 0 L-10 -12", "M0 0 L10 -12"]),
        "left": (30, 96, ["M22 0 H0", "M0 0 L12 -10", "M0 0 L12 10"]),
        "right": (162, 96, ["M-22 0 H0", "M0 0 L-12 -10", "M0 0 L-12 10"]),
    }
    for part in {"updown": ("up", "down"), "leftright": ("left", "right")}.get(mode, (mode,)):
        if part in arrow:
            x, y, ds = arrow[part]
            if mode in ("updown", "leftright"):
                # composites keep the body centred and use the outer margins
                x, y = {"up": (96, 20), "down": (96, 172), "left": (26, 96), "right": (166, 96)}[part]
                if part == "up":
                    ds = ["M0 14 V0", "M0 0 L-8 9", "M0 0 L8 9"]
                elif part == "down":
                    ds = ["M0 -14 V0", "M0 0 L-8 -9", "M0 0 L8 -9"]
            contours = []
            for d in ds:
                contours += transform(svg_path(d), 1, 1, x, y)
            layers.append((None, (6.0, BLACK), contours))
    return w, layers


def icon_layers(font, name):
    letters = {c: c.upper() for c in "abcdefghijklmnopqrstuvwxyz"}
    if name in letters:
        return glyph_key(font, letters[name])
    if name == "enter":
        return word_key(font, "ENTER", "enter")
    if name == "backspace":
        return word_key(font, "BACK", "backspace")
    if name == "tab":
        return word_key(font, "TAB", "tab")
    if name == "esc":
        return word_key(font, "ESC")
    if name in ("up", "down", "left", "right"):
        return symbol_key(name)
    if name == "arrows":
        return arrows_key()
    if name == "updown":
        return pair_key("up", "down")
    if name == "leftright":
        return pair_key("left", "right")
    if name == "wasd":
        return word_key(font, "WASD", square=True)
    if name == "ws":
        return word_key(font, "W/S", square=True)
    if name == "ad":
        return word_key(font, "A/D", square=True)
    if name == "ijkl":
        return word_key(font, "IJKL", square=True)
    if name == "ik":
        return word_key(font, "I/K", square=True)
    if name == "jl":
        return word_key(font, "J/L", square=True)
    if name.startswith("mouse"):
        mode = {"mouse": "plain", "mouse_up": "up", "mouse_down": "down", "mouse_left": "left",
                "mouse_right": "right", "mouse_updown": "updown", "mouse_leftright": "leftright",
                "mouse_left_click": "lclick", "mouse_right_click": "rclick", "mouse_middle": "middle",
                "mouse_scroll_up": "scrollup", "mouse_scroll_down": "scrolldown"}[name]
        return mouse_key(mode)
    raise SystemExit("no art for %r" % name)


# --- SWF encoding ---------------------------------------------------------------------

class BitWriter:
    def __init__(self):
        self.bits = []

    def u(self, v, n):
        self.bits.append(format(v & ((1 << n) - 1), "0%db" % n) if n else "")

    def s(self, v, n):
        self.u(v, n)

    def bytes(self):
        s = "".join(self.bits)
        s += "0" * (-len(s) % 8)
        return bytes(int(s[i:i + 8], 2) for i in range(0, len(s), 8))


def sbits(*values):
    """Bits for a signed value set (at least 2)."""
    return max(2, max((abs(int(v)) if v >= 0 else abs(int(v)) - 1).bit_length() + 1 for v in values))


def rect_bytes(xmin, xmax, ymin, ymax):
    vals = [int(round(v)) for v in (xmin, xmax, ymin, ymax)]
    nb = sbits(*vals)
    w = BitWriter()
    w.u(nb, 5)
    for v in vals:
        w.s(v, nb)
    return w.bytes()


def ubits(v):
    return max(1, int(v).bit_length())


def shape_tag(shape_id, layer, sx, tx):
    """DefineShape3 for one layer, coordinates mapped canvas px = (approved px * sx + tx)."""
    fill, line, contours = layer
    # Filled ink uses a 1/5-pixel grid. At maximum nominal size the rounding
    # error is at most 0.1 px per coordinate, and repeated low bits leave room
    # for the user's colors, depth and transformations in the portable archive.
    grid = 4 if fill == BLACK and line is None else 1
    def to_tw(p):
        return (round((p[0]*sx + tx)*TW/grid)*grid, round(p[1]*K*TW/grid)*grid)
    pts = [to_tw(start) for start, _ in contours] + [to_tw(p) for _, e in contours for edge in e for p in edge[1:]]
    pad = int(math.ceil(line[0] * K * TW / 2)) + 1 if line else 1
    xs, ys = [p[0] for p in pts], [p[1] for p in pts]
    out = struct.pack("<H", shape_id) + rect_bytes(min(xs) - pad, max(xs) + pad, min(ys) - pad, max(ys) + pad)
    fills = [fill] if fill else []
    lines = [(max(1, int(round(line[0] * K * TW))), line[1])] if line else []
    out += struct.pack("<B", len(fills)) + b"".join(b"\x00" + bytes(c) for c in fills)
    out += struct.pack("<B", len(lines)) + b"".join(struct.pack("<H", wd) + bytes(c) for wd, c in lines)
    nfb, nlb = ubits(len(fills)), ubits(len(lines))
    w = BitWriter()
    w.u(nfb, 4)
    w.u(nlb, 4)
    first = True
    for start, edges in contours:
        x, y = to_tw(start)
        # StyleChange: move (+ the styles on the first record)
        w.u(0, 1)
        w.u(0, 1)                         # new styles
        w.u(1 if first and lines else 0, 1)  # line style
        w.u(0, 1)                         # fill1
        w.u(1 if first and fills else 0, 1)  # fill0 (retail convention)
        w.u(1, 1)                         # move
        nb = sbits(x, y)
        w.u(nb, 5)
        w.s(x, nb)
        w.s(y, nb)
        if first and fills:
            w.u(1, nfb)
        if first and lines:
            w.u(1, nlb)
        first = False
        cx, cy = x, y
        for e in edges:
            if e[0] == "L":
                ax, ay = to_tw(e[1])
                dx, dy = ax - cx, ay - cy
                if dx == 0 and dy == 0:
                    continue
                nb = sbits(dx, dy)
                w.u(1, 1)
                w.u(1, 1)
                w.u(nb - 2, 4)
                if dx != 0 and dy != 0:
                    w.u(1, 1)
                    w.s(dx, nb)
                    w.s(dy, nb)
                else:
                    w.u(0, 1)
                    w.u(1 if dx == 0 else 0, 1)
                    w.s(dy if dx == 0 else dx, nb)
                cx, cy = ax, ay
            else:
                qx, qy = to_tw(e[1])
                ax, ay = to_tw(e[2])
                v = (qx - cx, qy - cy, ax - qx, ay - qy)
                if v[0] == v[1] == v[2] == v[3] == 0:
                    continue
                nb = sbits(*v)
                w.u(1, 1)
                w.u(0, 1)
                w.u(nb - 2, 4)
                for c in v:
                    w.s(c, nb)
                cx, cy = ax, ay
    w.u(0, 6)  # EndShapeRecord
    return tag(32, out + w.bytes())


def tag(code, payload):
    if len(payload) < 0x3F and code not in (39,):
        return struct.pack("<H", (code << 6) | len(payload)) + payload
    return struct.pack("<HI", (code << 6) | 0x3F, len(payload)) + payload


def tags(b, pos):
    while pos + 2 <= len(b):
        h = struct.unpack_from("<H", b, pos)[0]
        code, ln = h >> 6, h & 0x3F
        start = pos
        pos += 2
        if ln == 0x3F:
            ln = struct.unpack_from("<I", b, pos)[0]
            pos += 4
        yield code, b[pos:pos + ln], b[start:pos + ln]
        pos += ln
        if code == 0:
            return


# The title lays a prompt row out with a fixed 64x64 slot per glyph, whatever its art
# (measured: a 27 px pad glyph and a 64 px key put every label at the same x). Around a
# slot there are 33 canvas units to the label before it and 50 to the label after it
# (14 px and 21 px at the 0.42 scale the title draws prompts). A key wider than the
# slot is centred in that span, so its clearance is equal on both sides.
SLOT_BEFORE = 33.0
SLOT_AFTER = 50.0


def slot_offset(width):
    """Canvas x where a glyph `width` units wide starts; 0 for the slot's own width."""
    centre = (CANVAS + SLOT_AFTER - SLOT_BEFORE) / 2
    return min(0.0, centre - width / 2)

def key_name(v):
    names = {1:"mouse_left_click",2:"mouse_right_click",4:"mouse_middle",5:"M4",6:"M5",8:"backspace",9:"tab",13:"enter",16:"SHIFT",17:"CTRL",18:"ALT",19:"PAUSE",20:"CAPS",27:"esc",32:"SPACE",33:"PGUP",34:"PGDN",35:"END",36:"HOME",37:"left",38:"up",39:"right",40:"down",45:"INS",46:"DEL",144:"NUM",145:"SCR",160:"LSH",161:"RSH",162:"LCTRL",163:"RCTRL",164:"LALT",165:"RALT",186:";",187:"=",188:",",189:"-",190:".",191:"/",192:"`",219:"[",220:"\\",221:"]",222:"'",106:"N*",107:"N+",109:"N-",110:"N.",111:"N/"}
    if v in names: return names[v]
    if 48<=v<=57 or 65<=v<=90: return chr(v)
    if 96<=v<=105: return "N"+str(v-96)
    if 112<=v<=135: return "F"+str(v-111)
    return "%02X" % v

def make_atlas(font):
    specials=["mouse","mouse_up","mouse_down","mouse_left","mouse_right","mouse_updown","mouse_leftright","wasd","arrows","ws","ad","updown","leftright"]
    ICON["walking"] = ["M21 7 L22 5 L24 6 L25 8 L23 10 L21 9 L21 7",
                       "M10 20 L17 14 L22 13 L25 18 L31 20",
                       "M21 14 L18 24 L12 35", "M18 24 L25 27 L29 35"]
    ICON["driving"] = ["M20 3 L29 6 L35 13 L37 21 L33 30 L26 35 L18 37 L9 33 L4 26 L3 18 L7 10 L13 5 L20 3",
                       "M5 17 L16 20 L20 25 L21 35","M35 17 L24 20 L20 25"]
    specials += ["walking","driving","split_plate"]
    raw=bytearray()
    widths=set()
    def append_layers(w, layers):
        shapes=[next(tags(shape_tag(1, layer, K, slot_offset(w*K)), 0))[1][2:] for layer in layers]
        raw.append(len(shapes))
        for shape in shapes:
            raw.extend(struct.pack("<H",len(shape))+shape)
    for name in [key_name(i) for i in range(256)] + specials:
        if name == "split_plate":
            w,layers=192,[keycap(192),strokes(["M22 96 H170"],width=6)]
        elif name in ("walking","driving"):
            w,layers=symbol_key(name,scale=2.5)
        elif not name.islower():
            if not all(font.glyph(c) for c in name): name="?"
            w,layers=word_key(font,name,square=True) if len(name)>1 else glyph_key(font,name)
        else:
            w,layers=icon_layers(font,name)
        append_layers(w,layers)
        widths.add(w)
    # Width-specific shells keep longer keyboard labels centred in their slots.
    for w in sorted(widths):
        marina = (WHITE, (7, BLACK), [rounded_rect(7, 7, w-14, 178, 58)])
        bevel = polyline([(30,8),(w-10,8),(w-10,155),(w-33,184),(10,184),(10,34)], closed=True)
        boulevard = (WHITE, (8, BLACK), [bevel])
        append_layers(w,[keycap(w),marina,boulevard])
    return raw


def generate():
    root = Path(__file__).resolve().parents[1]
    # All faces use the same virtual-key and auxiliary-shape index contract.
    for suffix, filename, inset in [
        ("", "JosefinSans-Bold.ttf", 0),
        ("_josefin", "JosefinSans-SemiBold.ttf", 0),
        ("_condensed_bold", "BigShouldersDisplay-ExtraBold.ttf", 0),
        ("_condensed", "BigShouldersDisplay-ExtraBold.ttf", .023),
    ]:
        font = Font(root/"fonts"/filename, inset_em=inset)
        (root/"data"/f"palmvi_key_shapes{suffix}.bin").write_bytes(make_atlas(font))

if __name__=="__main__": generate()
