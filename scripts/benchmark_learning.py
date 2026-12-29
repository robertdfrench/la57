"""Compare expression non-obviousness with historical provisional usefulness labels."""
import argparse
import csv
import json
import os
from pathlib import Path
import sqlite3
import subprocess

ROOT = Path(__file__).resolve().parents[1]
LEGACY_FIELDS = {"reuse", "nonobvious", "production", "frequency", "grammar"}


def measure(name, reference, result):
    correct, misses, promotions = 0, [], []
    unscored = 0
    rows = result["values"]
    if len(rows) != len(reference):
        raise ValueError("Incomplete batch")
    for i, (text, expected) in enumerate(reference, 1):
        values = rows[str(i)]
        if values == {} and name == "local":
            unscored += 1
            continue
        if set(values) not in ({"nonobvious"}, LEGACY_FIELDS):
            raise ValueError("Invalid rating fields")
        value = values["nonobvious"]
        if type(value) is not int or not 0 <= value <= 100:
            raise ValueError("Invalid score")
        rating = "high" if value >= 70 else "medium" if value >= 40 else "low"
        correct += rating == expected
        if expected == "high" and rating == "low":
            misses.append(text)
        if expected == "low" and rating == "high":
            promotions.append(text)
    print(name, json.dumps(dict(matches=correct, scored=len(reference) - unscored,
                               unscored=unscored, high_to_low=misses,
                               low_to_high=promotions, usage=result.get("usage")), ensure_ascii=False))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--db", type=Path, default=os.environ.get("BASE_DB", ROOT / "data/base.sqlite"))
    parser.add_argument("--models", nargs="+", choices=["luna", "terra", "sol", "astra"], default=[],
                        help="Each model sends all sample expressions and glosses to Codex")
    parser.add_argument("--results", type=Path, help="Cache JSON locally and reuse exact inputs")
    args = parser.parse_args()
    with (ROOT / "docs/expression-benchmark.csv").open() as stream:
        reference = [(r["expression"], r["expected"]) for r in csv.DictReader(stream)]
    inputs, values = [], {}
    with sqlite3.connect(args.db.resolve().as_uri() + "?mode=rw", uri=True) as db:
        db.execute("PRAGMA query_only=ON")
        for i, (name, _) in enumerate(reference, 1):
            row = db.execute("""SELECT meaning,local FROM entries JOIN learning USING(id)
                WHERE kind='expression' AND normalized=? ORDER BY id LIMIT 1""", (name,)).fetchone()
            if not row:
                parser.error("Missing expression in this library: " + name)
            inputs.append([i, name, row[0]])
            values[str(i)] = json.loads(row[1])
    measure("local", reference, {"values": values})
    if args.results:
        args.results.mkdir(mode=0o700, parents=True, exist_ok=True)
        saved = args.results / "input.json"
        if saved.exists():
            if json.loads(saved.read_text()) != inputs:
                parser.error("Source changed. Use a new results directory.")
        else:
            saved.write_text(json.dumps(inputs, ensure_ascii=False))
    for model in args.models:
        path = args.results / (model + ".json") if args.results else None
        if path and path.exists():
            result = json.loads(path.read_text())
        else:
            result = json.loads(subprocess.check_output(
                [ROOT / "target/debug/base", "rate", "expression-value", model],
                input=json.dumps(inputs, ensure_ascii=False), text=True))
            if path:
                path.write_text(json.dumps(result))
        measure(model, reference, result)


if __name__ == "__main__":
    main()
