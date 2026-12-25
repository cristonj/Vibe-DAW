"""Collect the license of every Rust crate Vibe ships into legal/third-party.txt.

Run it after a dependency changes. `--check` fails if the file is out of date.
"""
from collections import defaultdict
import json
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "legal" / "third-party.txt"
MPL = ROOT / "legal" / "MPL-2.0.txt"
TARGETS = ("x86_64-pc-windows-msvc", "aarch64-apple-darwin", "x86_64-apple-darwin",
           "x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu")
FILE = re.compile(r"(licen[cs]e|copying|notice|unlicense)", re.I)
PUBLIC = {"CC0-1.0": "https://creativecommons.org/publicdomain/zero/1.0/", "Unlicense": "https://unlicense.org"}
INTRO = """Third-party software in Vibe

Vibe is MIT licensed. It is built with the open-source packages below, each under its own
license. Where a package offers a choice, Vibe uses the one listed here.

Packages under the Mozilla Public License 2.0 are used without changes. Their source code is
available at the address given for each one.

VST is a registered trademark of Steinberg Media Technologies GmbH.

Vibe writes down recordings with numbers fitted to these collections, all under CC BY 4.0,
https://creativecommons.org/licenses/by/4.0/. No recording is included.
EGFxSet (clean electric guitar tones) by Hegel Pedroza, Gerardo Meza and Iran R. Roman, https://zenodo.org/records/7044411
NSynth by Engel, Resnick, Roberts, Dieleman, Eck, Simonyan and Norouzi, https://magenta.tensorflow.org/datasets/nsynth
Expanded Groove MIDI Dataset by Callender, Hawthorne and Engel, https://magenta.tensorflow.org/datasets/e-gmd
Groove MIDI Dataset by Gillick, Roberts, Engel, Eck and Bamman, https://magenta.tensorflow.org/datasets/groove
DRSKit and MuldjordKit by the DrumGizmo project, https://drumgizmo.org/wiki/doku.php?id=kits

Speech in recordings is read by two downloads that Vibe fetches the first time they are used.
Neither is included here:
transcribe.cpp 0.6.0 with ggml, MIT, https://github.com/handy-computer/transcribe.cpp
Parakeet Unified EN 0.6B by NVIDIA, NVIDIA Open Model License, https://huggingface.co/nvidia/parakeet-unified-en-0.6b

Optional stem separation uses these external components, neither included here:
audio.cpp 0.9.9 with ggml, Apache-2.0 and MIT, https://github.com/0xShug0/audio.cpp
BS-RoFormer model_bs_roformer_ep_17_sdr_9.6568 by ZFTurbo, converted to GGUF, MIT, https://github.com/ZFTurbo/Music-Source-Separation-Training
"""


def shipped():
    """Packages linked into Vibe on any supported platform, without build or test tools."""
    found = {}
    for target in TARGETS:
        run = subprocess.run(["cargo", "metadata", "--locked", "--format-version=1",
                              "--filter-platform", target], cwd=ROOT, check=True, capture_output=True)
        meta = json.loads(run.stdout)
        packages = {p["id"]: p for p in meta["packages"]}
        nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
        root = meta["resolve"]["root"]
        queue, seen = [root], {root}
        while queue:
            for dep in nodes[queue.pop()]["deps"]:
                normal = any(kind["kind"] is None for kind in dep["dep_kinds"])
                if normal and dep["pkg"] not in seen:
                    seen.add(dep["pkg"])
                    queue.append(dep["pkg"])
        found.update({i: packages[i] for i in seen - {root}})
    return sorted(found.values(), key=lambda p: (p["name"], p["version"]))


def clean(text):
    lines = [line.rstrip() for line in text.replace("\r\n", "\n").replace("\f", "\n").split("\n")]
    return "\n".join(lines).strip("\n")


def choose(expression):
    """Every license that applies, taking the shortest option where the package offers one."""
    text = expression.replace("/", " OR ")
    if " AND " in text or " OR " not in text:
        return expression
    options = text.split(" OR ")
    return next((o for o in ("MIT", "ISC", "Zlib", "BSD-3-Clause") if o in options), options[0])


def texts(package, chosen):
    folder = Path(package["manifest_path"]).parent
    files = sorted(f for f in folder.iterdir() if f.is_file() and FILE.match(f.name))
    if package["license_file"] and (folder / package["license_file"]).is_file():
        files = sorted({*files, folder / package["license_file"]})
    named = [f for f in files if chosen.split("-")[0].lower() in f.name.lower()]
    notices = [f for f in files if "notice" in f.name.lower()]
    picked = [*named, *(n for n in notices if n not in named)] if named else files
    return [clean(f.read_text(encoding="utf-8", errors="replace")) for f in picked]


def build():
    packages = shipped()
    held, standard = defaultdict(list), {"MPL-2.0": clean(MPL.read_text(encoding="utf-8"))}
    missing = []
    for p in packages:
        chosen = choose(p["license"] or "")
        found = texts(p, chosen)
        if not found:
            missing.append((p, chosen))
        elif len(found) == 1 and " " not in chosen:
            standard.setdefault(chosen, found[0])
        for text in found:
            held[text].append(p)
    unknown = []
    for p, chosen in missing:
        # The package names its license and leaves the text out of its download.
        if chosen == "MIT":
            owners = ", ".join(re.sub(r"\s*<.*?>", "", a) for a in p["authors"]) or f"{p['name']} contributors"
            body = standard["MIT"][standard["MIT"].index("Permission is hereby granted"):]
            held[f"MIT License\n\nCopyright (c) {owners}\n\n{body}"].append(p)
        elif chosen in standard:
            held[standard[chosen]].append(p)
        elif chosen.startswith("("):
            held[f"{p['name']} includes fonts under the SIL Open Font License 1.1 and the Ubuntu Font Licence 1.0.\n\n"
                 + "\n\n".join(clean(f.read_text(encoding="utf-8")) for f in
                               sorted(Path(p["manifest_path"]).parent.glob("fonts/*.txt")))].append(p)
        elif chosen in PUBLIC:
            held[f"Dedicated to the public domain. {PUBLIC[chosen]}"].append(p)
        else:
            unknown.append(f"{p['name']} ({chosen})")
    if unknown:
        sys.exit("No license text for " + ", ".join(unknown))
    out = [INTRO, "Packages\n"]
    for p in packages:
        home = p["repository"] or p["homepage"] or f"https://crates.io/crates/{p['name']}"
        out.append(f"{p['name']} {p['version']}  {choose(p['license'])}  {home}")
    for text, users in sorted(held.items(), key=lambda x: (-len(x[1]), x[1][0]["name"])):
        names = ", ".join(sorted({p["name"] for p in users}))
        out.append(f"\n{'=' * 80}\n{names}\n\n{text}")
    return "\n".join(out) + "\n"


if __name__ == "__main__":
    text = build()
    if "--check" in sys.argv:
        if not OUT.exists() or OUT.read_text(encoding="utf-8") != text:
            sys.exit("Third-party notices are out of date. Run python scripts/notices.py")
    else:
        OUT.write_text(text, encoding="utf-8", newline="\n")
        print(f"{OUT.relative_to(ROOT)} · {len(text) // 1024} KB")
