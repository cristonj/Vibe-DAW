"""Build both wordmarks of the landing page from the SVG components in site/brand.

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
COMPONENTS = (*(f"brand/{name}.svg" for name in (*LETTERS, "dot")), *(f"brand/{name}-mask.svg" for name in LETTERS))
START, END = "<!-- brand:start (python scripts/brand.py) -->", "<!-- brand:end -->"
SHADOW = "rgba(0,0,0,0.4)"
# Units of glow around a data-box. Match .vibe-ink in wordmark.css.
MARGIN = 124
# The close glow and the broad wash use the exact same moving ink as the face.
GLOW = ((9, 0.22), (18, 0.18), (44, 0.64))
# It is built from rings inside a group at this opacity, which keeps each ring's color clear
# of 8-bit rounding. Enough rings that each is about one step of an 8-bit channel.
GROUP, RINGS = 0.36, 80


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


def letter(site, name):
    """Return one letter: the moving color, and the drawing it takes over from."""
    box, defs, body, _, line, rings = art(site, name)
    return ('<span class="vibe-ink"><span class="vibe-flow"></span></span>'
            f'<svg class="vibe-still" viewBox="{box}"><defs>{defs}{line}</defs>'
            f'{rings.format(f"url(#{name}-ink)")}{body}</svg>')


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


def closing(site):
    """Return the wordmark for the last heading.

    It takes its colors from the first one, so every id stays unique. Its still drawing
    has no glow, because that only shows until the masks have loaded.
    """
    word = hero(site).replace("<div ", "<span ").replace("</div>", "</span>")
    return re.sub(r"<defs>.*?</defs>|<g .*?</g>", "", word)


if __name__ == "__main__":
    for name in LETTERS:
        (SITE / "brand" / f"{name}-mask.svg").write_bytes(mask(SITE, name).encode("utf-8"))
    page = SITE / "index.html"
    words = iter((hero(SITE), closing(SITE)))
    html, count = re.subn(rf"[ \t]*{re.escape(START)}.*?{re.escape(END)}", lambda _: next(words),
                          page.read_text(encoding="utf-8"), flags=re.S)
    if count != 2:
        sys.exit("Expected two brand blocks in site/index.html")
    page.write_bytes(html.encode("utf-8"))
