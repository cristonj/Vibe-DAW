"""Rebuild the searchable VCSL index from the reviewed tree. No audio is bundled."""
import gzip
import json
import re
from pathlib import Path
from urllib.parse import quote
from urllib.request import urlopen

REV = "c1ea7bcc3c7309650ab0da9d15c9cd1fbc4a4c7e"
ROOT = Path(__file__).resolve().parents[1] / "src/producer"
with urlopen(f"https://api.github.com/repos/sgossner/VCSL/git/trees/{REV}?recursive=1", timeout=30) as response:
    tree = json.load(response)
assert not tree["truncated"]
existing = (ROOT / "sample_catalog.rs").read_text(encoding="utf8")
# Filenames count octaves from C3 at MIDI 60, so notes sound an octave above their names. The
# rest were found by measuring up to five recordings in each of the 113 pitched folders.
SOUNDS = {
    "Concert Harp/": 0,
    "Grand Piano, Steinway B/": 0,
    "TX81Z/FM Piano/": 0,
    "Pipe Organ/Loud": 0,
    "Tubular Bells 2/": 0,
    "Renaissance Organ/4'/": 2,
    "TX81Z/Clavisynth/": 2,
    "Tubular Glockenspiel/": 6,
}
NOTE = r"(?<![^_ -])([A-G])([#b]?)(-1|[0-9])(?=[_ -]|$)"

rows = {}
for entry in tree["tree"]:
    path = entry["path"]
    if not path.endswith(".wav") or not 44 < entry["size"] <= 8 * 1024**2:
        continue
    url = quote(path)
    if url in existing:
        continue
    parts = path[:-4].split("/")
    octaves = next((n for folder, n in SOUNDS.items() if folder in path), 1)
    parts[-1] = re.sub(NOTE, lambda m: f"{m[1]}{m[2]}{int(m[3]) + octaves}", parts[-1])
    note = re.search(NOTE, parts[-1])
    pitch = ""
    if note:
        key, accidental, octave = note.groups()
        pitch = str(12 * (int(octave) + 1) + "C D EF G A B".index(key) + {"#": 1, "b": -1, "": 0}[accidental])
    digest = entry["sha"]
    name = " · ".join(parts[2:]).replace("_", " ")
    tags = " ".join(parts).lower().replace("_", " ")
    row = [f"vcsl-{digest[:14]}", name, tags, pitch, f"https://raw.githubusercontent.com/sgossner/VCSL/{REV}/{url}", digest]
    assert not any("\t" in s or "\n" in s for s in row)
    rows[digest] = "\t".join(row)
data = "\n".join(rows.values()).encode()
(ROOT / "sample_catalog/vcsl.tsv.gz").write_bytes(gzip.compress(data, mtime=0))
print(len(rows), "additional recordings")
