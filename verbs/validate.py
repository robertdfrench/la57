"""Validate a verb file using the keywords in verbs/schema.json."""

import json
import sys
from pathlib import Path


def unique_object(pairs):
    obj = {}
    for key, value in pairs:
        if key in obj:
            raise ValueError(f"duplicate key {key!r}")
        obj[key] = value
    return obj


def validate(value, schema, definitions, field="root"):
    if "$ref" in schema:
        reference = schema["$ref"].removeprefix("#/$defs/")
        validate(value, definitions[reference], definitions, field)
        return

    if "enum" in schema and value not in schema["enum"]:
        raise ValueError(f"{field} must be one of {schema['enum']}")

    kind = schema["type"]
    if kind == "object":
        if not isinstance(value, dict):
            raise ValueError(f"{field} must be an object")
        properties = schema["properties"]
        missing = sorted(set(schema["required"]) - value.keys())
        if missing:
            raise ValueError(f"{field} is missing keys {missing}")
        extra = sorted(value.keys() - properties.keys())
        if extra and schema["additionalProperties"] is False:
            raise ValueError(f"{field} has extra keys {extra}")
        for key in value.keys() & properties.keys():
            validate(value[key], properties[key], definitions, f"{field}.{key}")
    elif kind == "array":
        if not isinstance(value, list):
            raise ValueError(f"{field} must be an array")
        minimum, maximum = schema["minItems"], schema["maxItems"]
        if not minimum <= len(value) <= maximum:
            raise ValueError(f"{field} must have between {minimum} and {maximum} items")
        for index, item in enumerate(value):
            validate(item, schema["items"], definitions, f"{field}[{index}]")
    elif kind == "string":
        minimum = schema.get("minLength", 0)
        if not isinstance(value, str) or len(value) < minimum:
            raise ValueError(f"{field} must be a string of at least {minimum} characters")
    else:
        raise ValueError(f"unsupported schema type {kind!r}")


def main(source, schema_path, infinitive):
    schema = json.loads(schema_path.read_text(encoding="utf-8"))
    value = json.loads(source.read_text(encoding="utf-8"), object_pairs_hook=unique_object)
    validate(value, schema, schema["$defs"])
    if value["infinitive"] != infinitive:
        raise ValueError(f"infinitive must match the filename stem {infinitive!r}")


if __name__ == "__main__":
    source, schema_path, infinitive = sys.argv[1:]
    try:
        main(Path(source), Path(schema_path), infinitive)
    except (OSError, ValueError, KeyError) as error:
        sys.exit(f"{source}: {error}")
