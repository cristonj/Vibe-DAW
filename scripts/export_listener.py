"""Export a trusted Whole listener checkpoint to Vibe's little-endian fp16 format."""
import argparse
from pathlib import Path

import numpy as np
import torch


def export(checkpoint):
    data = torch.load(checkpoint, weights_only=True, map_location="cpu")
    if data["args"] != (64, 2, (1, 2, 4, 8, 16, 1, 2, 4)):
        raise ValueError("Checkpoint architecture differs from transcribe/net.rs")
    names = ["i.weight", "i.bias"]
    for i in range(8):
        fields = ["t", "k", "n.g", "n.b", "u.weight", "u.bias", "d.weight", "d.bias"]
        if i % 2:
            fields.extend(["all.weight", "all.bias"])
        names.extend(f"body.{i}.{k}" for k in fields)
    names.extend(["n.g", "n.b", "o.weight", "o.bias"])
    state = data["state"]
    weights = np.concatenate([state[k].numpy().ravel() for k in names]).astype("<f2")
    if weights.size != 191747 or not np.isfinite(weights).all():
        raise ValueError("Invalid listener weights")
    return weights.tobytes()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkpoint", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    raw = export(args.checkpoint)
    with args.output.open("xb") as out:
        out.write(raw)
