"""Use desktop VibeScore outlines in the offline OSMD renderer. Requires fontTools."""
from pathlib import Path
import re
import sys
from fontTools.pens.basePen import BasePen
from fontTools.pens.boundsPen import BoundsPen
from fontTools.ttLib import TTFont

FONT = Path(__file__).resolve().parents[3] / "src/studio/score/notation.ttf"
NAMES = {
    0xe050: "gClef", 0xe05c: "cClef", 0xe062: "fClef", 0xe069: "unpitchedPercussionClef1",
    0xe0a2: "noteheadWhole", 0xe0a3: "noteheadHalf", 0xe0a4: "noteheadBlack", 0xe0a9: "noteheadXBlack",
    0xe260: "accidentalFlat", 0xe261: "accidentalNatural", 0xe262: "accidentalSharp",
    **{0xe080 + i: f"timeSig{i}" for i in range(10)},
    **{0xe240 + i: "flag" + ["8th", "16th", "32nd", "64th"][i // 2] + direction
       for i, direction in enumerate(["Up", "Down"] * 4)},
    **{0xe4e3 + i: "rest" + name for i, name in enumerate(
        ["Whole", "Half", "Quarter", "8th", "16th", "32nd", "64th", "128th"])},
}


def bounds(outline):
    """VexFlow stores the endpoint before the controls of each curve."""
    tokens = iter(outline.split())
    pen = BoundsPen(None)

    def point():
        return float(next(tokens)), float(next(tokens))

    for op in tokens:
        end = point()
        if op == "m":
            pen.moveTo(end)
        elif op == "l":
            pen.lineTo(end)
        elif op == "q":
            pen.qCurveTo(point(), end)
        elif op == "b":
            pen.curveTo(point(), point(), end)
        else:
            raise ValueError("Unknown VexFlow command " + op)
    return pen.bounds


class Outline(BasePen):
    """Map the font into each existing layout box to preserve stems and anchors."""
    def __init__(self, glyphs, src, target):
        super().__init__(glyphs)
        self.ops = []
        self.src, self.target = src, target

    def put(self, op, *points):
        self.ops.append(op)
        a, b = self.src, self.target
        for point in points:
            for i, coord in enumerate(point):
                pos = (coord - a[i]) / (a[i + 2] - a[i])
                self.ops.append(str(round(b[i] + pos * (b[i + 2] - b[i]), 2)))

    def _moveTo(self, pt):
        self.put("m", pt)
        self.first = pt

    def _lineTo(self, pt):
        self.put("l", pt)

    def _qCurveToOne(self, control, end):
        self.put("q", end, control)

    def _closePath(self):
        if self._getCurrentPoint() != self.first:
            self._lineTo(self.first)


source = Path(sys.argv[1]).read_text(encoding="utf8")
font = TTFont(FONT)
glyphs = font.getGlyphSet()
cmap = font.getBestCmap()
if cmap.keys() != NAMES.keys():
    raise ValueError("Update the desktop SMuFL mapping for the new font")
outlines = {}
for code, symbol in NAMES.items():
    match = re.search(r'\b' + symbol + r':"(v\w+)"', source)
    if not match:
        raise ValueError("Missing VexFlow mapping for " + symbol)
    outlines[match[1]] = glyphs[cmap[code]]


def replace(match):
    key, original = match.groups()
    if key not in outlines:
        return match[0]
    glyph = outlines.pop(key)
    pen = BoundsPen(glyphs)
    glyph.draw(pen)
    mapped = Outline(glyphs, pen.bounds, bounds(original))
    glyph.draw(mapped)
    return match[0].replace(original, " ".join(mapped.ops))


result = re.sub(r'\b(v\w+):\{x_min:[^{}]+?,o:"([^"]+)"', replace, source)
if outlines:
    raise ValueError("Unsupported VexFlow font format: " + ", ".join(outlines))
sys.stdout.buffer.write(result.encode("utf8"))
