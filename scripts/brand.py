"""Build the hero wordmark from the SVG components in site/brand.

Each letter, and the dot of the i, is its own file. From those this writes
brand/*-mask.svg, the still alpha of a letter with its glow baked in, and the markup in
site/index.html. CSS slides one strip of color under each mask, so a letter and its glow
can't drift apart. After editing a component run: python scripts/brand.py
"""
from math import exp, pi, sqrt
from pathlib import Path
from statistics import NormalDist
import re
import sys

SITE = Path(__file__).resolve().parent.parent / "site"
LETTERS = ("v", "i", "b", "e")
COMPONENTS = ("brand/glass.svg", *(f"brand/{name}.svg" for name in (*LETTERS, "dot")), *(f"brand/{name}-mask.svg" for name in LETTERS))
START, END = "<!-- brand:start (python scripts/brand.py) -->", "<!-- brand:end -->"
SHADOW = "rgba(0,0,0,0.4)"
# Units of glow around a data-box. Match .vibe-ink in wordmark.css.
MARGIN = 48
# The glow as (blur, strength) pairs: one close to the letter and one that lights the page.
GLOW = ((9, 0.22), (18, 0.18))
# It is built from rings inside a group at this opacity, which keeps each ring's color clear
# of 8-bit rounding. Enough rings that each is about one step of an 8-bit channel.
GROUP, RINGS = 0.2, 64


def component(site, name):
    """Return a component's data-box and its body with ids unique to the page."""
    source = (site / "brand" / f"{name}.svg").read_text(encoding="utf-8")
    match = re.fullmatch(r'<svg [^>]*data-box="([^"]+)"[^>]*>(.*)</svg>\s*', source, re.S)
    if not match:
        sys.exit(f"Invalid brand component {name}.svg")
    box, body = match.groups()
    body = re.sub(r"\n\s*", "", body)
    return box, body.replace(' id="', f' id="{name}-').replace("url(#", f"url(#{name}-")


def attribute(tag, name):
    return re.search(rf'\s{name}="([^"]+)"', tag)[1]


def halo(path, name):
    """Return the line of a letter and the rings that fade out from it like a blur would.

    Every ring adds the same coverage. Its width is where a blurred stroke has faded to
    the sum of the rings that reach it, so there is no filter left for the browser to run.
    """
    half = float(attribute(path, "stroke-width")) / 2
    blurs = [(NormalDist(0, blur), strength) for blur, strength in GLOW]

    def level(distance):
        return sum(strength * (normal.cdf(distance + half) - normal.cdf(distance - half)) for normal, strength in blurs)

    ring = 1 - (1 - level(0) / GROUP) ** (1 / RINGS)
    rings = []
    for count in range(RINGS):
        target = GROUP * (1 - (1 - ring) ** (count + 0.5))
        near, far = 0.0, float(MARGIN)
        for _ in range(40):
            middle = (near + far) / 2
            near, far = (middle, far) if level(middle) > target else (near, middle)
        if near > half:  # The letter covers the rest.
            rings.append(f'<use href="#{name}-line" stroke-width="{2 * near:.4g}"/>')
    line = f'<path id="{name}-line" d="{attribute(path, "d")}"/>'
    return line, (f'<g fill="none" stroke-linecap="round" stroke-linejoin="round" stroke-opacity="{ring:.4f}" '
                  f'opacity="{GROUP}" stroke="{{}}">{"".join(rings)}</g>')


def art(site, name):
    """Return a letter's box, defs, body, paths by role, line and halo."""
    box, body = component(site, name)
    defs, body = re.fullmatch(r"<defs>(.*)</defs>(.*)", body).groups()
    paths = re.findall(r"<path [^>]*/>", body)
    ink = f"url(#{name}-ink)"
    if "".join(paths) != body or [attribute(path, "stroke") for path in paths] != [ink, SHADOW, ink, f"url(#{name}-sheen)"]:
        sys.exit(f"Expected an inked and shaded edge, then an inked and shaded face in {name}.svg")
    return box, defs, body, paths, *halo(paths[2], name)


def mask(site, name):
    """Return the still alpha of a letter, its edge and its glow as a standalone SVG."""
    box, _, _, (_, edge, face, _), line, rings = art(site, name)
    x, y, width, height = map(float, box.split())
    view = f"{x - MARGIN:g} {y - MARGIN:g} {width + 2 * MARGIN:g} {height + 2 * MARGIN:g}"
    # The page is close to black, so letting it through shades the edge as the shadow would.
    edge = edge.replace(SHADOW, f"rgba(255,255,255,{1 - float(SHADOW[:-1].split(',')[3]):g})")
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{view}" preserveAspectRatio="none">'
            f"<defs>{line}</defs>{rings.format('#fff')}{edge}{face.replace(f'url(#{name}-ink)', '#fff')}</svg>\n")


# Glass is stationary on each letter. The same color and halo still move beneath
# it. Each pane is cut in the coordinate system of the original SVG component.
PANES = {
    "v": (
        ("#f8e6ff", .20, "M-2 0H19L8 27Z"),
        ("#5519bf", .36, "M-2 5L14 16L27 51L10 34Z"),
        ("#ff92d8", .31, "M14 16L38 30L22 38Z"),
        ("#4f18b7", .24, "M22 38L45 56L32 74Z"),
        ("#fff1ff", .21, "M25 68L38 49L43 81Z"),
        ("#321177", .32, "M29 73L47 85L40 107Z"),
        ("#ed37bc", .32, "M41 74L62 55L52 84L47 85Z"),
        ("#fcdaff", .28, "M48 54L62 55L55 38Z"),
        ("#5420ba", .30, "M55 38L75 20L62 55Z"),
        ("#fff6ef", .26, "M55 38L59 12L75 20Z"),
        ("#ff82b7", .34, "M59 12L79 -4L75 20Z"),
    ),
    "i": (
        ("#fff4fc", .22, "M-2 30H17L3 52Z"),
        ("#6612ab", .33, "M3 52L17 33L14 63Z"),
        ("#ff916b", .35, "M3 52L14 63L0 75Z"),
        ("#ffdde3", .21, "M0 75L14 63L11 86Z"),
        ("#5b0aa1", .32, "M0 75L11 86L-2 104Z"),
        ("#ff6e72", .40, "M11 86L16 95L1 102Z"),
    ),
    "b": (
        ("#ffefc6", .24, "M-2 0H19L4 18Z"),
        ("#a011a9", .28, "M4 18L16 2L14 38Z"),
        ("#ff9063", .42, "M-3 8L14 38L0 48Z"),
        ("#e91898", .36, "M0 48L14 38L7 68Z"),
        ("#7d0e86", .34, "M0 48L7 68L-3 79Z"),
        ("#ffd3e5", .23, "M14 38L28 39L7 68Z"),
        ("#f33253", .33, "M28 39L44 26L48 48Z"),
        ("#fff5bd", .23, "M38 28L60 41L48 48Z"),
        ("#aa1760", .30, "M48 48L72 39L64 68Z"),
        ("#ff933c", .42, "M48 48L64 68L49 83Z"),
        ("#821399", .23, "M64 68L73 96L49 83Z"),
        ("#ffdfe5", .22, "M49 83L64 93L32 96Z"),
        ("#8f0777", .30, "M32 96L49 83L20 76Z"),
        ("#ff8152", .43, "M20 76L32 96L9 97Z"),
        ("#ba127b", .24, "M7 68L20 76L9 97Z"),
    ),
    "e": (
        ("#ff5749", .42, "M0 69L2 37L23 44Z"),
        ("#fff1c0", .26, "M2 37L34 29L23 44Z"),
        ("#de2557", .30, "M23 44L34 29L46 52Z"),
        ("#ffdd4f", .34, "M34 29L61 33L46 52Z"),
        ("#fff0b2", .27, "M46 52L61 33L66 63Z"),
        ("#eb3951", .40, "M46 52L66 63L53 73Z"),
        ("#ffe574", .39, "M17 57L37 67L14 76Z"),
        ("#bf265a", .26, "M37 67L30 57L53 73Z"),
        ("#fff2ba", .23, "M37 67L53 73L23 76Z"),
        ("#ffcd54", .42, "M0 69L14 76L12 102Z"),
        ("#c31f54", .33, "M14 76L42 109L12 102Z"),
        ("#ff5866", .35, "M14 76L53 85L42 109Z"),
        ("#fff0bb", .30, "M53 85L59 96L42 109Z"),
    ),
}


def glass(name, box, face):
    """Cut two narrow bevels from translated copies of the component stroke."""
    shape = face.replace('stroke="url(#' + name + '-ink)"', 'stroke="#fff"')
    bounds = 'maskUnits="userSpaceOnUse" x="-15" y="-15" width="115" height="145"'
    panes = "".join(f'<path fill="{color}" opacity="{alpha}" d="{path}"/>' for color, alpha, path in PANES[name])

    def bevel(side, delta, color, alpha):
        black = shape.replace('stroke="#fff"', 'stroke="#000"')
        return (f'<mask id="{name}-{side}" {bounds}>{shape}'
                f'<g transform="translate({delta})">{black}</g></mask>'
                f'<rect x="-10" y="-10" width="99" height="130" fill="{color}" opacity="{alpha}" mask="url(#{name}-{side})"/>')

    return (f'<svg class="vibe-glass" aria-hidden="true" viewBox="{box}">'
            f'<mask id="{name}-face" {bounds}>{shape}</mask>'
            f'<g mask="url(#{name}-face)" stroke="#fff" stroke-width=".33" stroke-opacity=".48" stroke-linejoin="round">{panes}</g>'
            f'{bevel("shade", "-.6 -1.6", "#370f55", .33)}'
            f'{bevel("light", ".5 .9", "#fffbf2", .68)}</svg>')


def letter(site, name):
    """Return one letter: the moving color, and the drawing it takes over from."""
    box, defs, body, paths, line, rings = art(site, name)
    return ('<span class="vibe-ink"><span class="vibe-flow"></span></span>'
            f'<svg class="vibe-still" viewBox="{box}"><defs>{defs}{line}</defs>'
            f'{rings.format(f"url(#{name}-ink)")}{body}</svg>{glass(name, box, paths[2])}')


def blurred_disc(radius, blur, distance):
    """Return how much of a blurred disc is left at a distance from its center."""
    normal, steps, total = NormalDist(0, blur), 80, 0
    for step in range(steps):
        y = radius * (2 * (step + 0.5) / steps - 1)
        half = sqrt(radius * radius - y * y)
        total += exp(-y * y / 2 / blur / blur) * (normal.cdf(distance + half) - normal.cdf(distance - half))
    return total * 2 * radius / steps / blur / sqrt(2 * pi)


def dot(site):
    """Return the dot and its two glows, which CSS fades rather than filters."""
    box, body = component(site, "dot")
    circle = re.findall(r"<circle [^>]*/>", body)[-1]
    x, y, radius = (float(attribute(circle, name)) for name in ("cx", "cy", "r"))
    blur, strength = GLOW[0]
    reach = radius + 3.2 * blur

    def rest(distance):
        return 1 - (1 - strength * blurred_disc(radius, blur, distance)) * (1 - 0.45 * blurred_disc(radius, 2.5, distance))

    def beat(distance):
        # What the beat adds on top of the glow at rest.
        peak = 1 - (1 - strength * blurred_disc(radius, blur, distance)) * (1 - 0.7 * blurred_disc(radius, 6, distance))
        return max(0, 1 - (1 - peak) / (1 - rest(distance)))

    def glow(name, level):
        stops = "".join(f'<stop offset="{at / reach:.4g}" stop-color="#fff" stop-opacity="{level(at):.4f}"/>'
                        for at in (radius * 0.9 + (reach - radius * 0.9) * step / 24 for step in range(24)))
        return (f'<radialGradient id="dot-{name}" gradientUnits="userSpaceOnUse" cx="{x:g}" cy="{y:g}" r="{reach:g}">{stops}'
                '<stop offset="1" stop-color="#fff" stop-opacity="0"/></radialGradient>',
                f'<circle cx="{x:g}" cy="{y:g}" r="{reach:g}" fill="url(#dot-{name})"/>')

    (rest_fill, rest_glow), (beat_fill, beat_glow) = glow("rest", rest), glow("beat", beat)
    return (f'<span class="vibe-dot"><svg class="vibe-beat" viewBox="{box}"><defs>{beat_fill}</defs>{beat_glow}</svg>'
            f'<svg viewBox="{box}">{body.replace("</defs>", f"{rest_fill}</defs>{rest_glow}")}</svg></span>')


def hero(site):
    """Return the wordmark markup."""
    lines = ['<div class="vibe-layered" role="img" aria-label="Vibe">']
    for name in LETTERS:
        if (site / "brand" / f"{name}-mask.svg").read_text(encoding="utf-8") != mask(site, name):
            sys.exit(f"{name}-mask.svg is out of date. Run python scripts/brand.py")
        lines.append(f'  <span class="vibe-letter vibe-{name}">{letter(site, name)}{dot(site) if name == "i" else ""}</span>')
    return "\n".join(f"      {line}" for line in (START, *lines, "</div>", END))


if __name__ == "__main__":
    for name in LETTERS:
        (SITE / "brand" / f"{name}-mask.svg").write_bytes(mask(SITE, name).encode("utf-8"))
    page = SITE / "index.html"
    html, count = re.subn(rf"[ \t]*{re.escape(START)}.*?{re.escape(END)}", lambda _: hero(SITE),
                          page.read_text(encoding="utf-8"), flags=re.S)
    if count != 1:
        sys.exit("Expected one brand block in site/index.html")
    page.write_bytes(html.encode("utf-8"))
