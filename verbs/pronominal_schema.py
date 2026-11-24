"""Extend the shared verb schema for pronominal generation."""

import json
import sys
from pathlib import Path

base, output = map(Path, sys.argv[1:])
schema = json.loads(base.read_text(encoding="utf-8"))
schema["properties"].update(
    kind={"type": "string", "enum": ["pronominal"]},
    pronominal_gerunds={"$ref": "#/$defs/persons"},
)
schema["required"].extend(["kind", "pronominal_gerunds"])
output.write_text(json.dumps(schema, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
