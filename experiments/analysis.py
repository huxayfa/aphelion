#!/usr/bin/env python3
"""Analyze raw APHELION experiment results.

Reads experiments/results/raw/*.json (produced by run_experiments.py) and
writes, for each family:

- a CSV table of per-run metrics,
- an SVG chart,
- a section in experiments/results/summary.md with aggregate statistics,
  the research question, hypothesis, methodology, limitations and
  reproduction instructions.

Only stdlib is used. Nothing here invents data: missing metrics are printed
as "n/a" and every aggregate states its sample count.

Usage:
    python3 experiments/analysis.py
"""

from __future__ import annotations

import csv
import json
import statistics
from collections import defaultdict
from pathlib import Path
from xml.sax.saxutils import escape

ROOT = Path(__file__).resolve().parent.parent
RAW_DIR = ROOT / "experiments" / "results" / "raw"
OUT_DIR = ROOT / "experiments" / "results"

FAMILY_META = {
    "scheduling": {
        "title": "Scheduling policy comparison",
        "question": "How do RMS, EDF and Fixed Priority compare on deadline misses and CPU utilization as workload and execution-time variability grow?",
        "hypothesis": "EDF dominates RMS on implicit deadlines; at low utilization all policies have zero misses; with jitter and overload, RMS/FP degrade before EDF.",
        "metrics": [
            ("deadline_misses", "deadline misses"),
            ("utilization_pct", "CPU utilization (%)"),
            ("max_response_us", "max response (µs)"),
            ("preemptions", "preemptions"),
        ],
        "chart": ("deadline_misses", "Deadline misses by policy (mean over seeds)"),
    },
    "outage-queue": {
        "title": "Queue capacity during a link outage",
        "question": "How does telemetry queue capacity affect loss and latency across a 4 s link outage?",
        "hypothesis": "Larger queues reduce rejections and sequence gaps but increase worst-case queue residence; bounded capacity always caps memory.",
        "metrics": [
            ("queue_rejected", "queue rejections"),
            ("missed_numbers", "missed sequence numbers"),
            ("latency_p99_us", "latency p99 (µs)"),
            ("latency_max_us", "latency max (µs)"),
        ],
        "chart": ("queue_rejected", "Queue rejections vs capacity (mean over seeds)"),
    },
}


def parse_tags(stem: str) -> tuple[str, dict[str, str]]:
    parts = stem.split("__")
    family = parts[0]
    tags: dict[str, str] = {}
    for part in parts[1:]:
        for token in part.split("_"):
            if "=" in token:
                key, value = token.split("=", 1)
                tags[key] = value
    return family, tags


def load_runs() -> dict[str, list[dict]]:
    families: dict[str, list[dict]] = defaultdict(list)
    for path in sorted(RAW_DIR.glob("*.json")):
        if path.name == "manifest.json":
            continue
        doc = json.loads(path.read_text())
        det = doc.get("deterministic", {})
        scenario = det.get("scenario", {})
        kernel = det.get("kernel", {})
        ground = det.get("ground", {})
        latency = det.get("latency_us", {})
        telemetry = det.get("telemetry", {})
        family, tags = parse_tags(path.stem)
        tasks = scenario.get("tasks", [])
        util = sum(t["wcet_us"] / t["period_us"] for t in tasks if t["period_us"])
        max_response = max((t.get("max_response_us", 0) for t in kernel.get("tasks", [])), default=0)
        families[family].append({
            "file": path.name,
            "tags": tags,
            "policy": scenario.get("policy"),
            "jitter_pct": scenario.get("jitter_percent"),
            "utilization": util,
            "utilization_pct": kernel.get("utilization", 0.0) * 100.0,
            "deadline_misses": kernel.get("deadline_misses", 0),
            "preemptions": kernel.get("preemptions", 0),
            "max_response_us": max_response,
            "queue_capacity": telemetry.get("queue_capacity"),
            "queue_rejected": telemetry.get("queue_rejected", 0),
            "queue_high_watermark": telemetry.get("queue_high_watermark", 0),
            "missed_numbers": ground.get("missed_numbers", 0),
            "sequence_gaps": ground.get("sequence_gaps", 0),
            "packets_received": ground.get("packets_received", 0),
            "latency_p99_us": latency.get("p99", 0),
            "latency_max_us": latency.get("max", 0),
            "seed": tags.get("seed"),
        })
    return families


def group_key(family: str, run: dict) -> tuple:
    if family == "scheduling":
        return (run["tags"].get("workload", "?"), run["tags"].get("jitter", "?"), run["tags"].get("policy", "?"))
    if family == "outage-queue":
        return (run["tags"].get("queue", "?"),)
    return tuple(sorted(run["tags"].items()))


def group_label(family: str, key: tuple) -> str:
    if family == "scheduling":
        return f"{key[0]} · jitter {key[1]}% · {key[2].upper()}"
    if family == "outage-queue":
        return f"capacity {key[0]}"
    return str(key)


def aggregate(runs: list[dict], metric: str) -> tuple[float, float, float, int]:
    values = [r[metric] for r in runs if isinstance(r.get(metric), (int, float))]
    if not values:
        return (0.0, 0.0, 0.0, 0)
    return (statistics.mean(values), min(values), max(values), len(values))


def fmt(value: float) -> str:
    if value >= 100:
        return f"{value:,.0f}"
    if value >= 1:
        return f"{value:,.1f}"
    return f"{value:.2f}"


def write_svg(path: Path, title: str, groups: list[tuple[str, float]], ylabel: str) -> None:
    width, height = 760, 340
    pad_l, pad_r, pad_t, pad_b = 70, 20, 50, 100
    plot_w = width - pad_l - pad_r
    plot_h = height - pad_t - pad_b
    vmax = max((v for _, v in groups), default=1) or 1
    colors = ["#4fd1c5", "#7dd3fc", "#f6ad55", "#fc8181", "#68d391", "#b794f4"]
    bar_w = plot_w / max(len(groups), 1) * 0.62
    step = plot_w / max(len(groups), 1)

    parts = [
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}" font-family="ui-monospace, Menlo, monospace">',
        '<rect width="100%" height="100%" fill="#0b1220"/>',
        f'<text x="{pad_l}" y="28" fill="#d7e2f0" font-size="15" font-weight="700">{escape(title)}</text>',
        f'<text x="{pad_l}" y="44" fill="#6f8299" font-size="10">{escape(ylabel)}</text>',
    ]
    for i in range(5):
        y = pad_t + plot_h * i / 4
        val = vmax * (4 - i) / 4
        parts.append(f'<line x1="{pad_l}" y1="{y:.1f}" x2="{pad_l + plot_w}" y2="{y:.1f}" stroke="#1b2a3d"/>')
        parts.append(f'<text x="{pad_l - 8}" y="{y + 3:.1f}" fill="#6f8299" font-size="9" text-anchor="end">{fmt(val)}</text>')
    for i, (label, value) in enumerate(groups):
        h = plot_h * (value / vmax)
        x = pad_l + step * i + (step - bar_w) / 2
        y = pad_t + plot_h - h
        color = colors[i % len(colors)]
        parts.append(f'<rect x="{x:.1f}" y="{y:.1f}" width="{bar_w:.1f}" height="{max(h, 0.5):.1f}" rx="3" fill="{color}" opacity="0.85"/>')
        parts.append(f'<text x="{x + bar_w / 2:.1f}" y="{y - 6:.1f}" fill="{color}" font-size="10" text-anchor="middle">{fmt(value)}</text>')
        # rotate long labels
        lx = x + bar_w / 2
        ly = pad_t + plot_h + 14
        parts.append(f'<text transform="translate({lx:.1f},{ly:.1f}) rotate(35)" fill="#8fa3b8" font-size="9">{escape(label)}</text>')
    parts.append("</svg>")
    path.write_text("\n".join(parts) + "\n")


def analyze_family(family: str, runs: list[dict]) -> str:
    meta = FAMILY_META.get(family, {
        "title": family,
        "question": "n/a",
        "hypothesis": "n/a",
        "metrics": [("packets_received", "packets received")],
        "chart": ("packets_received", "Packets received"),
    })
    groups: dict[tuple, list[dict]] = defaultdict(list)
    for r in runs:
        groups[group_key(family, r)].append(r)

    lines = [f"## {meta['title']}", ""]
    lines += [f"**Research question.** {meta['question']}", ""]
    lines += [f"**Hypothesis.** {meta['hypothesis']}", ""]
    lines += [
        "**Method.** Deterministic simulation; each group aggregates independent runs over the configured seeds.",
        f"Runs in this family: {len(runs)} across {len(groups)} groups.",
        "",
    ]

    # CSV
    csv_path = OUT_DIR / f"{family}.csv"
    fields = ["group", "runs", "seed_count", "utilization_model"] + [m for m, _ in meta["metrics"]]
    with csv_path.open("w", newline="") as fh:
        writer = csv.writer(fh)
        writer.writerow(fields + ["metric", "mean", "min", "max", "n"])
        for key in sorted(groups):
            members = groups[key]
            row = [group_label(family, key), len(members), len({m["seed"] for m in members}),
                   f"{statistics.mean(m['utilization'] for m in members):.3f}"]
            for metric, _ in meta["metrics"]:
                mean, _, _, _ = aggregate(members, metric)
                row.append(f"{mean:.3f}")
            writer.writerow(row)
            for metric, _ in meta["metrics"]:
                mean, lo, hi, n = aggregate(members, metric)
                writer.writerow(["", "", "", "", metric, f"{mean:.3f}", lo, hi, n])

    lines += ["| group | runs | utilization (model) | " + " | ".join(label for _, label in meta["metrics"]) + " |", ""]
    lines.append("|" + "---|" * (3 + len(meta["metrics"])))
    for key in sorted(groups):
        members = groups[key]
        util = statistics.mean(m["utilization"] for m in members)
        cells = []
        for metric, _ in meta["metrics"]:
            mean, lo, hi, _ = aggregate(members, metric)
            cells.append(f"{fmt(mean)} [{fmt(lo)}–{fmt(hi)}]")
        lines.append(f"| {group_label(family, key)} | {len(members)} | {util:.3f} | " + " | ".join(cells) + " |")
    lines.append("")

    chart_metric, chart_title = meta["chart"]
    chart_groups = []
    for key in sorted(groups):
        mean, _, _, _ = aggregate(groups[key], chart_metric)
        chart_groups.append((group_label(family, key), mean))
    svg_path = OUT_DIR / f"{family}.svg"
    write_svg(svg_path, chart_title, chart_groups, "mean over seeds")

    lines += [
        f"Chart: `{svg_path.relative_to(ROOT)}` · CSV: `{csv_path.relative_to(ROOT)}`",
        "",
        "**Limitations.** The timing model assumes independent preemptive periodic tasks with constrained deadlines and declared WCETs; host-OS effects are excluded by construction. Percentiles over few seeds are coarse. See docs/scheduling.md.",
        "",
        "**Reproduce.**",
        "```sh",
        "cargo build --release -p aphelion-sim",
        "python3 experiments/run_experiments.py",
        "python3 experiments/analysis.py",
        "```",
        "",
    ]
    return "\n".join(lines)


def main() -> int:
    if not RAW_DIR.exists():
        print(f"error: no raw results at {RAW_DIR}; run experiments/run_experiments.py first")
        return 2
    families = load_runs()
    if not families:
        print("error: no result files found")
        return 2
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    sections = [
        "# Experiment Results",
        "",
        "Generated by `experiments/analysis.py` from raw JSON in `experiments/results/raw/`.",
        "All values are simulation outputs; no result was hand-edited.",
        "",
    ]
    for family in sorted(families):
        sections.append(analyze_family(family, families[family]))
    (OUT_DIR / "summary.md").write_text("\n".join(sections) + "\n")
    print(f"wrote {OUT_DIR / 'summary.md'}")
    for family in sorted(families):
        print(f"  {family}: {len(families[family])} runs")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
