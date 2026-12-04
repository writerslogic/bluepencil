"""Plot deployed score cuts from the whole-document evaluation."""

import argparse
import json
from pathlib import Path

import matplotlib.pyplot as plt
from matplotlib.ticker import PercentFormatter


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("results", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    rows = json.loads(args.results.read_text())["curves"]
    fig, axes = plt.subplots(1, 2, figsize=(10, 3.7), layout="constrained")
    fig.suptitle("Finite agreement on Write & Improve and GUM", fontsize=13, weight="bold")
    series = (
        ("learned", "Always scored", "#b05220", "x", ":"),
        ("selective", "Selectively scored", "#285d9a", "o", "--"),
        ("lattice", "Lattice", "#066557", "s", "-"),
        ("incumbent", "Original rules", "#4c4e51", "D", ""),
    )
    plots = (
        ("exact_recall", "exact_precision", "Exact recall", "Exact reference precision"),
        ("edit_coverage", "reference_risk", "Candidate sites receiving an edit", "Reference mismatch risk"),
    )
    for ax, (x, y, xlabel, ylabel) in zip(axes, plots, strict=True):
        for strategy, label, color, marker, style in series:
            points = [row for row in rows if row["strategy"] == strategy and row[x] is not None and row[y] is not None]
            ax.plot([p[x] for p in points], [p[y] for p in points], marker=marker, color=color, linestyle=style,
                    label=label, markersize=4, markerfacecolor="white", alpha=0.8)
        default = next(row for row in rows if row["strategy"] == "lattice" and row["operating_point"])
        ax.annotate("Margin 6", (default[x], default[y]), xytext=(-8, 11), textcoords="offset points",
                    ha="right", fontsize=8, color="#066557")
        ax.set_xlabel(xlabel)
        ax.set_ylabel(ylabel)
        ax.yaxis.set_major_formatter(PercentFormatter(1, 0))
        ax.xaxis.set_major_formatter(PercentFormatter(1, 2 if x == "edit_coverage" else 0))
        ax.set_xlim(left=-0.00005 if x == "edit_coverage" else -0.006)
        ax.grid(True, alpha=0.22)
        ax.spines[["top", "right"]].set_visible(False)
    axes[1].legend(loc="upper right", frameon=False, fontsize=8)
    fig.savefig(args.output, dpi=180)


if __name__ == "__main__":
    main()
