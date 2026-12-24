"""Offline checks for the hero wordmark. Run: python scripts/test_brand.py"""
from re import S, findall, search, sub
from unittest import TestCase, main

import brand

BRAND = brand.SITE / "brand"
CSS = sub(r"/\*.*?\*/", "", (BRAND / "wordmark.css").read_text(encoding="utf-8"), flags=S)
FRAMES = {name: body for name, body in findall(r"@keyframes ([\w-]+) \{(.*?\})\s*\}", CSS, S)}


def rule(selector):
    return search(rf"(?m)^{selector} \{{(.*?)\}}", CSS)[1]


def box(name):
    return [float(value) for value in brand.component(brand.SITE, name)[0].split()]


class WordmarkTest(TestCase):
    def test_masks_match_their_components(self):
        for name in brand.LETTERS:
            with self.subTest(name=name):
                self.assertEqual((BRAND / f"{name}-mask.svg").read_text(encoding="utf-8"), brand.mask(brand.SITE, name))

    def test_letter_and_glow_share_one_element_and_color(self):
        hero = brand.hero(brand.SITE)
        for part in ("vibe-letter", "vibe-ink", "vibe-flow"):
            self.assertEqual(len(findall(rf'class="{part}[ "]', hero)), len(brand.LETTERS))
        self.assertNotIn("vibe-glow", hero)
        # A separately animated backdrop would fall out of phase at the ends of the sweep.
        for page in ("index.html", "style.css"):
            self.assertNotIn("aurora", (brand.SITE / page).read_text(encoding="utf-8"))
        self.assertGreaterEqual(brand.MARGIN, 2.5 * max(radius for radius, _ in brand.GLOW))

    def test_nothing_is_filtered_or_scripted_per_frame(self):
        script = (BRAND / "wordmark.js").read_text(encoding="utf-8")
        for text in (CSS, brand.hero(brand.SITE), *(brand.mask(brand.SITE, name) for name in brand.LETTERS)):
            self.assertNotRegex(text, r"filter|feGaussianBlur|<animate")
        self.assertNotRegex(script, r"requestAnimationFrame|setInterval|setTimeout|animateTransform")

    def test_compositor_can_run_every_animation(self):
        self.assertEqual(set(FRAMES), {f"vibe-{name}" for name in ("rise", "drop", "wave", "beat", "flow", "hop", "bop")})
        moved = {name: set(findall(r"([\w-]+):", body)) - {"animation-timing-function"} for name, body in FRAMES.items()}
        for name, properties in moved.items():
            self.assertLessEqual(properties, {"translate", "scale", "transform", "opacity"}, name)
        # The endless wave can't share a property with anything else that moves a letter.
        self.assertFalse(moved["vibe-wave"] & (moved["vibe-rise"] | moved["vibe-bop"]))

    def test_css_repeats_the_geometry_and_gradients_of_the_components(self):
        self.assertIn(f"inset: calc(-{brand.MARGIN} * var(--u))", rule(r"\.vibe-ink"))
        flow = search(r"\.vibe-flow \{(.*?)\n\}", CSS, S)[1]
        self.assertIn(f"--start: ({270.4 + brand.MARGIN + 2:g} - var(--x)); --top: ({brand.MARGIN + 2} - var(--y))", flow)
        for name in brand.LETTERS:
            with self.subTest(name=name):
                x, y, width, height = box(name)
                _, body = brand.component(brand.SITE, name)
                ink, sheen = findall(r"<linearGradient.*?</linearGradient>", body)
                left = x - float(brand.attribute(ink, "x1")) + 2
                style = rule(rf"\.vibe-{name}")
                declared = {key: float(value) for key, value in findall(r"([\w-]+): ([\d.]+)%?;", style)}
                for key, value in {"--x": left, "--y": y + 2, "left": left / 2.744, "top": (y + 2) / 1.07,
                                   "width": width / 2.744, "height": height / 1.07}.items():
                    self.assertAlmostEqual(declared[key], value, delta=0.001, msg=key)
                self.assertEqual(findall(r'stop-color="([^"]+)"', ink), findall(r"#\w{6}", flow)[:3])
                self.assertEqual([float(value) for value in findall(r'stop-opacity="([^"]+)"', sheen)],
                                 [float(value) for value in findall(r"rgba\(\d+, \d+, \d+, ([\d.]+)\)", flow)])

    def test_page_has_no_fixed_pool_of_color(self):
        self.assertNotRegex(search(r"(?m)^body \{(.*?)\}", (brand.SITE / "style.css").read_text(encoding="utf-8"))[1], "gradient")


if __name__ == "__main__":
    main()
