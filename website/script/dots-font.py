# /// script
# dependencies = ["fonttools", "brotli"]
# ///
"""Writes public/fonts/dots-<locale>.woff2: the Chinese and Japanese characters of the headlines,
drawn in Doto's dots. Doto has Latin only. Each pixel of Fusion Pixel's 12px bitmaps becomes one
round dot on Doto's own grid, growing with the weight as Doto's do, so both read as one face.

Run it after a headline changes (the build says so when a character is missing):

    uv run script/dots-font.py <directory of fusion-pixel-font-12px-monospaced-bdf>

from https://github.com/TakWolf/fusion-pixel-font/releases (OFL 1.1, public/fonts/OFL.txt).
"""

import json
import math
import sys
from pathlib import Path

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib.tables.TupleVariation import TupleVariation

SITE = Path(__file__).resolve().parent.parent
BDF = {"zh-cn": "zh_hans", "zh-tw": "zh_tw", "ja": "ja"}
# Doto, in its 1000-unit em: a dot every 100 units, 30 wide at weight 100 and 90 at 900.
PITCH, THIN, FULL = 100, 15, 45
# The bitmaps' baseline sits one dot lower than Doto's, which centres them on its capitals.
DROP = 1


def headlines(node, key=""):
    if isinstance(node, str):
        return node if key.endswith("headline") else ""
    return "".join(headlines(v, k) for k, v in node.items())


def pixels(path, chars):
    """Each character's advance in pixels and the pixels it lights, x right and y up from the baseline."""
    wanted, found, code, rows = {ord(c) for c in chars}, {}, None, None
    for line in path.read_text().splitlines():
        word, *rest = line.split() or [""]
        if word == "ENCODING":
            code = int(rest[0])
        elif code not in wanted:
            continue
        elif word == "DWIDTH":
            advance = int(rest[0])
        elif word == "BBX":
            _, height, left, bottom = map(int, rest)
        elif word == "BITMAP":
            rows = []
        elif word == "ENDCHAR":
            lit = [(left + x, bottom + height - 1 - y) for y, row in enumerate(rows) for x in range(len(row) * 4) if int(row, 16) >> (len(row) * 4 - 1 - x) & 1]
            found[code], rows = (advance, lit), None
        elif rows is not None:
            rows.append(line)
    return found


def circle(radius):
    # Eight off-curve points; TrueType puts the on-curve ones halfway between them.
    r = radius / math.cos(math.pi / 8)
    return [(round(50 + r * math.cos(math.pi / 8 * (2 * i + 1))), round(50 - r * math.sin(math.pi / 8 * (2 * i + 1)))) for i in range(8)]


def build(locale, chars, source):
    found = pixels(source, chars)
    missing = [c for c in chars if ord(c) not in found]
    if missing:
        sys.exit(f"{source.name} has no {''.join(missing)}")
    names = {code: f"u{code:04X}" for code in sorted(found)}
    fb = FontBuilder(1000, isTTF=True)
    fb.setupGlyphOrder([".notdef", "dot", *names.values()])
    fb.setupCharacterMap(names)
    pen = TTGlyphPen(None)
    pen.qCurveTo(*circle(FULL), None)
    pen.closePath()
    glyphs, metrics = {".notdef": TTGlyphPen(None).glyph(), "dot": pen.glyph()}, {".notdef": (1200, 0), "dot": (PITCH, 0)}
    for code, name in names.items():
        advance, lit = found[code]
        pen = TTGlyphPen({"dot": None})
        for x, y in lit:
            pen.addComponent("dot", (1, 0, 0, 1, x * PITCH, (y + DROP - 1) * PITCH))
        glyphs[name] = pen.glyph()
        metrics[name] = (advance * PITCH, 0)
    fb.setupGlyf(glyphs)
    glyf = fb.font["glyf"]
    fb.setupHorizontalMetrics({n: (w, getattr(glyf[n], "xMin", 0) or 0) for n, (w, _) in metrics.items()})
    # Doto's own line, so a mixed headline keeps one.
    fb.setupHorizontalHeader(ascent=950, descent=-250)
    fb.setupNameTable({"familyName": "Condr Dots", "styleName": "Black", "licenseDescription": "SIL Open Font License 1.1", "copyright": "Glyphs from Fusion Pixel Font, Copyright (c) 2022, TakWolf"})
    fb.setupOS2(sTypoAscender=950, sTypoDescender=-250, usWinAscent=1100, usWinDescent=300, usWeightClass=900)
    fb.setupPost()
    fb.setupFvar([("wght", 100, 900, 900, "Weight")], [])
    deltas = [(a[0] - b[0], a[1] - b[1]) for a, b in zip(circle(THIN), circle(FULL))]
    fb.setupGvar({"dot": [TupleVariation({"wght": (-1.0, -1.0, 0.0)}, deltas + [(0, 0)] * 4)]})
    fb.font.flavor = "woff2"
    out = SITE / f"public/fonts/dots-{locale}.woff2"
    fb.save(out)
    print(f"{out.name}: {len(chars)} characters, {out.stat().st_size} bytes")


covered = {}
for locale, bdf in BDF.items():
    text = headlines(json.loads((SITE / f"src/i18n/{locale}.json").read_text()))
    covered[locale] = "".join(sorted({c for c in text if c > "\u2fff"}))
    build(locale, covered[locale], Path(sys.argv[1]) / f"fusion-pixel-12px-monospaced-{bdf}.bdf")
(SITE / "src/i18n/dots.json").write_text(json.dumps(covered, ensure_ascii=False, indent=2) + "\n")
