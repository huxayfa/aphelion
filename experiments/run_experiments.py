#!/usr/bin/env python3
"""Run the APHELION experiment sweep defined in a configuration manifest.

Each run invokes the simulator with explicit arguments and writes the full
JSON result into experiments/results/raw/. Raw results are the evidence behind
the analysis; the analysis script only reads these files.

Usage:
    python3 experiments/run_experiments.py [--config PATH] [--binary PATH] [--filter FAMILY]
"""

from __future__ import annotations

import argparse
import itertools
import json
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_CONFIG = ROOT / "experiments" / "configurations" / "sweep.json"
RAW_DIR = ROOT / "experiments" / "results" / "raw"

# Manifest axis names are short tags; the CLI flags are explicit.
FLAG_ALIASES = {"jitter": "jitter-pct", "queue": "queue-cap"}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--config", type=Path, default=DEFAULT_CONFIG)
    parser.add_argument("--binary", type=Path, default=ROOT / "target" / "release" / "aphelion-sim")
    parser.add_argument("--filter", default=None, help="only run families whose id contains this")
    args = parser.parse_args()

    if not args.binary.exists():
        print(f"error: simulator binary not found at {args.binary}", file=sys.stderr)
        print("build it first: cargo build --release -p aphelion-sim", file=sys.stderr)
        return 2

    manifest = json.loads(args.config.read_text())
    RAW_DIR.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(args.config, RAW_DIR / "manifest.json")

    seeds = manifest.get("seeds", [1])
    duration = str(manifest.get("duration_ms", 10000))
    base_args = manifest.get("base_args", [])

    total = 0
    for family in manifest["families"]:
        if args.filter and args.filter not in family["id"]:
            continue
        axes = family.get("axes", {})
        keys = sorted(axes)
        combinations = list(itertools.product(*(axes[k] for k in keys))) if keys else [()]
        for combo in combinations:
            labels = dict(zip(keys, combo))
            for seed in seeds:
                tag = ",".join(f"{k}={v}" for k, v in labels.items())
                name = f"{family['id']}__{tag}__seed={seed}".replace(",", "_")
                out = RAW_DIR / f"{name}.json"
                cmd = [
                    str(args.binary),
                    "--duration-ms", duration,
                    "--seed", str(seed),
                    "--quiet",
                    "--json-out", str(out),
                ] + base_args + family.get("args", [])
                for key, value in labels.items():
                    cmd += [f"--{FLAG_ALIASES.get(key, key)}", str(value)]
                proc = subprocess.run(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
                if proc.returncode != 0:
                    print(proc.stderr, file=sys.stderr)
                    raise SystemExit(f"run failed: {name}")
                total += 1
                print(f"[{total:03d}] {name}")
    print(f"done: {total} runs -> {RAW_DIR}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
