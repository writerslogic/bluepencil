"""Build one-factor agreement ablations in isolated source copies."""

import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess


ROOT = Path(__file__).resolve().parents[2]
ENGINE = Path("src/analysis/agreement.rs")
VARIANTS = {
    "adjacent": (
        "subject(doc, prefix).or_else(|| existential(doc, words, start, at, verb))",
        "prefix.last().and_then(|last| nominal(doc, std::slice::from_ref(last)))",
    ),
    "suffix-number": (
        "let numbers = flags & (SINGULAR | PLURAL);",
        "let numbers = if name.ends_with('s') { PLURAL } else { SINGULAR };",
    ),
    "no-conflict-abstention": (
        "(Some(a), Some(b)) if a.person != b.person => Some(Subject { person: None, ..a }),",
        "",
    ),
}


def build(directory):
    source = (ROOT / ENGINE).read_text()
    inputs = ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "clippy.toml", "build.rs", "src", "data", "crates")
    ignore = shutil.ignore_patterns("node_modules", "*.node", "browser", "target", "*.tgz")
    full_hash = hashlib.sha256(source.encode()).hexdigest()
    outputs = {}
    for variant, (original, replacement) in VARIANTS.items():
        if source.count(original) != 1:
            raise ValueError(f"could not identify the single ablation site for {variant}")
        checkout = directory / variant
        checkout.mkdir(parents=True, exist_ok=True)
        for item in inputs:
            origin, copy = ROOT / item, checkout / item
            if origin.is_dir():
                shutil.copytree(origin, copy, dirs_exist_ok=True, ignore=ignore)
            else:
                shutil.copy2(origin, copy)
        mutated = source.replace(original, replacement)
        (checkout / ENGINE).write_text(mutated)
        target = directory / "cargo-target"
        with (directory / f"{variant}.log").open("w") as log:
            subprocess.run(["cargo", "build", "--locked", "-p", "bluepencil", "--bin", "bluepencil", "--target-dir", str(target)],
                           cwd=checkout, stdout=log, stderr=subprocess.STDOUT, check=True)
        name = directory / f"bluepencil-{variant}"
        shutil.copy2(target / "debug/bluepencil", name)
        outputs[variant] = {"binary": str(name), "engine_sha256": hashlib.sha256(mutated.encode()).hexdigest()}
    (directory / "builds.json").write_text(json.dumps({"full_engine_sha256": full_hash, "ablations": outputs}, indent=2) + "\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    build(parser.parse_args().directory.resolve())


if __name__ == "__main__":
    main()
