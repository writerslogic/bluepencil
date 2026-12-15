"""Build the reference areas of the stylometry chart from human and AI-written stories.

The stories are the WritingPrompts part of the Ghostbuster data (Verma et al. 2024, CC BY 3.0):
human stories from r/WritingPrompts and stories written by ChatGPT and Claude (2023) to the same
prompts. Only aggregate statistics are kept; no text is redistributed.

    uv run --no-project --with numpy --with scipy benchmarks/quality/style_reference.py BLUEPENCIL CACHE [--write]

CACHE receives a sparse clone of the data at the pinned commit. Without `--write`, the script
reports how well each pair of measures separates the two kinds of story and changes nothing.
"""

import argparse
from concurrent.futures import ThreadPoolExecutor
import itertools
import json
from pathlib import Path
import random
import subprocess

import numpy as np
from scipy.stats import gaussian_kde

HERE = Path(__file__).parent
REPOSITORY = "https://github.com/vivek3141/ghostbuster-data.git"
COMMIT = "86ebd72590556a81622986fab736ab9227a948af"
OUTPUT = HERE.parent.parent / "data" / "style_reference.rs"
GRID = 32

# The measures a reader can switch between on the chart: readable, and between them most of the
# separation the candidates below offer. Every pair gets its own areas.
CHART = [
    "/long_words",
    "/sentence_variation",
    "/sentence_words/mean",
    "/contractions",
    "/punctuation/commas",
    "/mtld",
]

# Measures stable enough across lengths to compare a 450-word story with a 500-word window.
# Paragraph lengths and typography are left out: the sources format paragraphs and quotation
# marks differently, which says nothing about style.
CANDIDATES = [
    "/mtld",
    "/hdd",
    "/yule_k",
    "/vocabulary/mattr",
    "/vocabulary/simpson_d",
    "/sentence_variation",
    "/sentence_words/mean",
    "/function_words",
    "/contractions",
    "/word_length",
    "/long_words",
    "/dialogue",
    "/punctuation/commas",
    "/punctuation/semicolons",
    "/punctuation/colons",
    "/punctuation/dashes",
    "/punctuation/questions",
    "/punctuation/exclamations",
    "/openings/pronoun",
    "/openings/article",
    "/openings/conjunction",
    "/openings/fronted",
    "/openings/ing",
    "/openings/ly",
    "/markers/modals",
    "/markers/connectives",
    "/characters/letter_entropy",
]


def fetch(cache):
    repo = cache / "repo"
    if not repo.exists():
        subprocess.run(["git", "clone", "--quiet", "--filter=blob:none", "--sparse", REPOSITORY, str(repo)], check=True)
        subprocess.run(["git", "-C", str(repo), "sparse-checkout", "set", "wp"], check=True)
    subprocess.run(["git", "-C", str(repo), "checkout", "--quiet", COMMIT], check=True)
    return repo / "wp"


def normalized(path):
    """One paragraph per non-empty line, separated by blank lines as every source is read alike."""
    lines = [line.strip() for line in path.read_text(encoding="utf-8", errors="replace").splitlines()]
    return "\n\n".join(line for line in lines if line) + "\n"


def pointer(document, path):
    for key in path.strip("/").split("/"):
        document = document[key]
    return float(document)


def measure(binary, cache, data):
    """Each story's measures, by kind and story number, computed by the binary under test."""
    out = cache / "normalized"
    stories = {}
    for kind in ("human", "gpt", "claude"):
        folder = out / kind
        folder.mkdir(parents=True, exist_ok=True)
        for path in sorted((data / kind).glob("*.txt")):
            if path.stem.isdigit():
                (folder / path.name).write_text(normalized(path), encoding="utf-8")
                stories.setdefault(kind, []).append(int(path.stem))
    empty = out / "empty.toml"
    empty.write_text("")

    def one(job):
        kind, number = job
        result = subprocess.run(
            [binary, "--json", "--config", str(empty), "stylometry", "--min-words", "1000000000",
             str(out / kind / f"{number}.txt")],
            capture_output=True, text=True, check=True,
        )
        style = json.loads(result.stdout)["total"]
        return kind, number, style["words"], [pointer(style, path) for path in CANDIDATES]

    jobs = [(kind, number) for kind, numbers in stories.items() for number in numbers]
    with ThreadPoolExecutor(8) as pool:
        rows = list(pool.map(one, jobs))
    return [row for row in rows if row[2] >= 150]


NOVEL_SPANS = []


def novel_points(binary, cache, novels, measures):
    """Values of the chart's own passages in each novel, as `stylometry --chart` reports them. The
    values do not depend on the areas compiled into the binary, only on which measures it plots:
    None when those differ, until the binary is rebuilt with the new reference."""
    empty = cache / "normalized" / "empty.toml"
    books = [line.split("\t") for line in (HERE / "fiction-books.tsv").read_text().splitlines() if line and line[0] != "#"]

    def one(number):
        result = subprocess.run(
            [binary, "--json", "--config", str(empty), "stylometry", "--chart", "--min-words", "1000000000",
             str(novels / f"{number}.txt")],
            capture_output=True, text=True, check=True,
        )
        chart = json.loads(result.stdout)["chart"]
        plotted = [axis["measure"] for axis in chart["reference"].get("measures", [])]
        return [point["values"] for point in chart["points"]] if plotted == measures else None

    with ThreadPoolExecutor(8) as pool:
        passages = list(pool.map(one, [number for number, *_ in books]))
    if any(values is None for values in passages):
        return None
    start = 0
    for (_, title, *_), values in zip(books, passages):
        NOVEL_SPANS.append((title, start, start + len(values)))
        start += len(values)
    return np.array([v for values in passages for v in values])


def auc(positive, negative):
    """Chance that a positive scores above a negative (Mann-Whitney), ties counting half."""
    scores = np.concatenate([positive, negative])
    ranks = np.empty(len(scores))
    order = scores.argsort(kind="mergesort")
    ranks[order] = np.arange(1, len(scores) + 1)
    for value in np.unique(scores):
        tied = scores == value
        ranks[tied] = ranks[tied].mean()
    return (ranks[: len(positive)].sum() - len(positive) * (len(positive) + 1) / 2) / (len(positive) * len(negative))


def ratio_scores(fit_ai, fit_human, points):
    """Log ratio of AI to human density at each point, from kernel densities fitted on the fit set."""
    ai, human = gaussian_kde(fit_ai.T), gaussian_kde(fit_human.T)
    return np.log(ai(points.T) + 1e-300) - np.log(human(points.T) + 1e-300)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("cache", type=Path)
    parser.add_argument("--novels", type=Path, help="the texts fiction.py fetched, to see where published novels fall")
    parser.add_argument("--write", action="store_true", help="write data/style_reference.rs")
    args = parser.parse_args()

    data = fetch(args.cache)
    rows = measure(args.binary, args.cache, data)
    rng = random.Random(2026)
    prompts = sorted({number for _, number, _, _ in rows})
    rng.shuffle(prompts)
    fit_prompts = set(prompts[: int(len(prompts) * 0.7)])

    def table(kind, fit):
        return np.array([v for k, n, _, v in rows if k == kind and (n in fit_prompts) == fit])

    fit_h, fit_g, test_h, test_g, test_c = table("human", True), table("gpt", True), table("human", False), table(
        "gpt", False
    ), table("claude", False)
    mean, sd = np.vstack([fit_h, fit_g]).mean(axis=0), np.vstack([fit_h, fit_g]).std(axis=0)
    z = lambda t: (t - mean) / np.where(sd > 0, sd, 1)  # noqa: E731
    fit_h, fit_g, test_h, test_g, test_c = map(z, (fit_h, fit_g, test_h, test_g, test_c))
    print(f"stories: fit {len(fit_h)} human, {len(fit_g)} ChatGPT; test {len(test_h)} human, "
          f"{len(test_g)} ChatGPT, {len(test_c)} Claude")

    print("\nOne measure, fit split (higher in ChatGPT stories when above 0.5):")
    single = sorted(((auc(fit_g[:, i], fit_h[:, i]), name) for i, name in enumerate(CANDIDATES)),
                    key=lambda item: -abs(item[0] - 0.5))
    for value, name in single[:12]:
        print(f"  {value:.3f}  {name}")

    # Choose the pair by five-fold cross-validation on the fit split alone.
    folds = [list(range(i, len(fit_h), 5)) for i in range(5)], [list(range(i, len(fit_g), 5)) for i in range(5)]
    def cross_validated(pair):
        values = []
        for k in range(5):
            keep_h = np.delete(fit_h[:, pair], folds[0][k], axis=0)
            keep_g = np.delete(fit_g[:, pair], folds[1][k], axis=0)
            held_h, held_g = fit_h[folds[0][k]][:, pair], fit_g[folds[1][k]][:, pair]
            values.append(auc(ratio_scores(keep_g, keep_h, held_g), ratio_scores(keep_g, keep_h, held_h)))
        return float(np.mean(values))

    shortlist = [CANDIDATES.index(name) for _, name in single[:12]]
    pairs = sorted(((cross_validated(list(p)), p) for p in itertools.combinations(shortlist, 2)), reverse=True)
    print("\nBest pairs of any candidates, five-fold cross-validation on the fit split:")
    for value, pair in pairs[:5]:
        print(f"  {value:.3f}  {CANDIDATES[pair[0]]} + {CANDIDATES[pair[1]]}")

    chart = [CANDIDATES.index(name) for name in CHART]
    if args.novels:
        values = novel_points(args.binary, args.cache, args.novels, CHART)
        novel_at = (values - mean[chart]) / sd[chart] if values is not None else None
    results, scores = [], []
    print("\nChart pairs: cross-validated, held-out ChatGPT, unseen Claude, novels nearer ChatGPT (most in one)")
    for a, b in itertools.combinations(range(len(CHART)), 2):
        cols = [chart[a], chart[b]]
        grids = Grids(fit_h[:, cols], fit_g[:, cols])
        gpt = auc(ratio_scores(fit_g[:, cols], fit_h[:, cols], test_g[:, cols]),
                  ratio_scores(fit_g[:, cols], fit_h[:, cols], test_h[:, cols]))
        on_grid = auc(grids.ratio(test_g[:, cols]), grids.ratio(test_h[:, cols]))
        claude = auc(grids.ratio(test_c[:, cols]), grids.ratio(test_h[:, cols]))
        novels = None
        if args.novels and novel_at is not None:
            closer = grids.nearer(novel_at[:, [a, b]]) == "ai"
            novels = (float(closer.mean()), max(float(closer[s:e].mean()) for _, s, e in NOVEL_SPANS if e > s))
        scores.append(cross_validated(cols))
        results.append(((a, b), grids, gpt, claude, novels))
        shown = f"{novels[0]:6.1%} ({novels[1]:.1%})" if novels else "     -"
        print(f"  {scores[-1]:.3f}  {gpt:.3f} (grid {on_grid:.3f})  {claude:.3f}  {shown}  {CHART[a]} + {CHART[b]}")
    default = int(np.argmax(scores))
    print(f"Default pair: {CHART[results[default][0][0]]} + {CHART[results[default][0][1]]}")
    if args.write:
        if not args.novels:
            raise SystemExit("--write needs --novels, to state how often published fiction lands near the AI stories")
        measures = [(name, float(mean[i]), float(sd[i])) for name, i in zip(CHART, chart)]
        windows = len(novel_at) if novel_at is not None else 0
        counts = (len(fit_h), len(fit_g), len(test_h), len(test_g), len(test_c))
        write(measures, results, default, windows, counts)
        print(f"Wrote {OUTPUT}")
        if novel_at is None:
            print("The binary predates these measures, so the novel figures are missing: rebuild and run again.")


class Grids:
    """Kernel densities of each kind of story, sampled on a grid over standardized axes, and the
    density above which half and nine tenths of the stories lie."""

    def __init__(self, human, ai):
        both = np.vstack([human, ai])
        low, high = np.percentile(both, 0.5, axis=0) - 0.75, np.percentile(both, 99.5, axis=0) + 0.75
        self.low, self.high = low, high
        xs, ys = np.linspace(low[0], high[0], GRID), np.linspace(low[1], high[1], GRID)
        mesh = np.array([[x, y] for y in ys for x in xs])
        self.densities, self.levels = [], []
        for sample in (human, ai):
            kde = gaussian_kde(sample.T)
            self.densities.append(kde(mesh.T))
            at_samples = kde(sample.T)
            self.levels.append((float(np.quantile(at_samples, 0.5)), float(np.quantile(at_samples, 0.1))))

    def lookup(self, density, points):
        """Bilinear interpolation, as `StyleReference::density` does, clamped to the grid."""
        step = (self.high - self.low) / (GRID - 1)
        at = np.clip((points - self.low) / step, 0, GRID - 1 - 1e-9)
        i, f = at.astype(int), at - at.astype(int)
        cell = lambda x, y: density[y * GRID + x]  # noqa: E731
        x, y = i[:, 0], i[:, 1]
        return (cell(x, y) * (1 - f[:, 0]) * (1 - f[:, 1]) + cell(x + 1, y) * f[:, 0] * (1 - f[:, 1])
                + cell(x, y + 1) * (1 - f[:, 0]) * f[:, 1] + cell(x + 1, y + 1) * f[:, 0] * f[:, 1])

    def nearer(self, points):
        """The chart's rule, as `StyleReference::nearer`: outside both outer areas, or the denser kind."""
        human, ai = self.lookup(self.densities[0], points), self.lookup(self.densities[1], points)
        outside = (human < self.levels[0][1]) & (ai < self.levels[1][1])
        return np.where(outside, "neither", np.where(ai > human, "ai", "human"))

    def ratio(self, points):
        floor = 1e-12
        return np.log(self.lookup(self.densities[1], points) + floor) - np.log(self.lookup(self.densities[0], points) + floor)


def write(measures, results, default, windows, counts):
    def numbers(values):
        return ", ".join("0.0" if v < 1e-37 else f"{v:.4e}" for v in values)

    def pair(axes, grids, gpt, claude, novels):
        closer, most = novels if novels else (float("nan"), float("nan"))
        number = lambda v: "f64::NAN" if v != v else f"{v:.4}"  # noqa: E731
        return (
            "        StylePair {\n"
            f"            axes: [{axes[0]}, {axes[1]}],\n"
            f"            low: [{grids.low[0]:.9}, {grids.low[1]:.9}],\n"
            f"            high: [{grids.high[0]:.9}, {grids.high[1]:.9}],\n"
            f"            human: &[{numbers(grids.densities[0])}],\n"
            f"            ai: &[{numbers(grids.densities[1])}],\n"
            f"            human_levels: [{grids.levels[0][0]:.6e}, {grids.levels[0][1]:.6e}],\n"
            f"            ai_levels: [{grids.levels[1][0]:.6e}, {grids.levels[1][1]:.6e}],\n"
            f"            auc: {gpt:.3}, auc_unseen: {claude:.3},\n"
            f"            novels_closer: {number(closer)}, novels_closer_most: {number(most)},\n"
            "        },\n"
        )

    axis = lambda name, mean, sd: f'        StyleAxis {{ measure: "{name}", mean: {mean:.9}, deviation: {sd:.9} }},\n'  # noqa: E731
    OUTPUT.write_text(
        "// Kernel density grids and summary figures derived from the WritingPrompts stories of the Ghostbuster data\n"
        "// (Verma et al. 2024), licensed CC BY 3.0 (https://creativecommons.org/licenses/by/3.0/). See style-reference.md.\n"
        f"// Generated by benchmarks/quality/style_reference.py from {REPOSITORY} at {COMMIT}.\n"
        "StyleReference {\n"
        "    measures: &[\n" + "".join(axis(*m) for m in measures) + "    ],\n"
        "    pairs: &[\n" + "".join(pair(*r) for r in results) + "    ],\n"
        f"    default: {default},\n"
        f"    novel_windows: {windows},\n"
        f"    stories: [{', '.join(map(str, counts))}],\n"
        "}\n",
        encoding="utf-8",
    )

if __name__ == "__main__":
    main()
