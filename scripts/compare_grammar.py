"""Compare saved article proposals against the rules linked by local import."""
import argparse
import csv
import json
from pathlib import Path
import sys

MODELS = ("luna", "terra", "sol", "astra")


def titles(directory, models):
    local = json.loads((directory / "local.json").read_text())
    known = {(g["position"], g["title"].casefold()) for g in local["grammar"]}
    result = {}
    for provider in models:
        run = json.loads((directory / (provider + ".json")).read_text())
        if run["source_sha256"] != local["source_sha256"] or run["provider"] != provider:
            raise ValueError("Comparison requires the same source and matching provider")
        for batch in run["batches"]:
            lines, answers = batch["analysis"]
            if len(lines) != len(answers):
                raise ValueError("Missing sentence analysis")
            for i, row in enumerate(answers, start=batch["start"] + 1):
                for rule in row["grammar"]:
                    name = rule["text"]
                    record = result.setdefault(name, {"title": name})
                    record.setdefault(provider, set()).add(i)
                    if (i, name.casefold()) in known:
                        record.setdefault("exact_local", set()).add(i)
    return [
        {key: ", ".join(map(str, sorted(value))) if isinstance(value, set) else value
         for key, value in result[name].items()} for name in sorted(result)
    ]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--models", nargs="+", choices=MODELS, default=MODELS)
    args = parser.parse_args()
    table = csv.DictWriter(sys.stdout, fieldnames=["title", *args.models, "exact_local"], lineterminator="\n")
    table.writeheader()
    table.writerows(titles(args.directory, args.models))


if __name__ == "__main__":
    main()
