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
# Only reviewed, digest-pinned recordings. Other filenames remain pitch hints.
roots = dict(line.split("\t") for line in Path(__file__).with_name("vcsl_roots.tsv").read_text().splitlines())


def corrected(row):
    if row[0] in roots:
        pitch = roots[row[0]]
        before = row[3]
        assert int(pitch) == int(before) + 12
        row[3] = pitch
        for i in [1, 2]:
            row[i] = re.sub(r"(?<![a-zA-Z0-9])([A-Ga-g][#b]?)([0-8])(?=[ _-]|$)",
                            lambda m: m[1] + str(int(m[2]) + 1), row[i])
    return row


rows = {}
for entry in tree["tree"]:
    path = entry["path"]
    if not path.endswith(".wav") or not 44 < entry["size"] <= 8 * 1024**2:
        continue
    url = quote(path)
    if url in existing:
        continue
    parts = path[:-4].split("/")
    note = re.search(r"(?:^|[_ -])([A-G])([#b]?)([0-8])(?:[_ -]|$)", parts[-1])
    pitch = ""
    if note:
        key, accidental, octave = note.groups()
        pitch = str(12 * (int(octave) + 1) + "C D EF G A B".index(key) + {"#": 1, "b": -1, "": 0}[accidental])
    digest = entry["sha"]
    name = " · ".join(parts[2:]).replace("_", " ")
    tags = " ".join(parts).lower().replace("_", " ")
    row = [f"vcsl-{digest[:14]}", name, tags, pitch, f"https://raw.githubusercontent.com/sgossner/VCSL/{REV}/{url}", digest]
    assert not any("\t" in s or "\n" in s for s in row)
    rows[digest] = "\t".join(corrected(row))
data = "\n".join(rows.values()).encode()
(ROOT / "sample_catalog/vcsl.tsv.gz").write_bytes(gzip.compress(data, mtime=0))
print(len(rows), "additional recordings")
