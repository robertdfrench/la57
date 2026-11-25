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
        minimum, maximum = schema.get("minItems", 0), schema.get("maxItems")
        if len(value) < minimum:
            raise ValueError(f"{field} must have at least {minimum} items")
        if maximum is not None and len(value) > maximum:
            raise ValueError(f"{field} must have at most {maximum} items")
        for index, item in enumerate(value):
            validate(item, schema["items"], definitions, f"{field}[{index}]")
    elif kind == "string":
        minimum = schema.get("minLength", 0)
        if not isinstance(value, str) or len(value.strip()) < minimum:
            raise ValueError(f"{field} must be a string with at least {minimum} characters after trimming")
    else:
        raise ValueError(f"unsupported schema type {kind!r}")


def main(source, schema_path, infinitive):
    schema = json.loads(schema_path.read_text(encoding="utf-8"))
    value = json.loads(source.read_text(encoding="utf-8"), object_pairs_hook=unique_object)
    validate(value, schema, schema["$defs"])
    if value["infinitive"] != infinitive:
        raise ValueError(f"infinitive must match the filename stem {infinitive!r}")
    examples = value["examples"]
    groups = [
        ("gerund", examples["gerundo"]),
        ("participle", examples["participle"]),
    ]
    for mood in ("indicative", "subjunctive"):
        groups.extend((f"{mood} {tense}", group) for tense, group in examples[mood].items())
    for label, group in groups:
        for index, example in enumerate(group, 1):
            try:
                blanked_answer(example)
            except ValueError as error:
                raise ValueError(f"{label} example {index}: {error}") from error
    if value.get("kind") == "pronominal":
        validate_pronominal(value)


def blanked_answer(example):
    before, blank, after = example["blanked"].partition("____")
    if not blank or "____" in after:
        raise ValueError("blanked sentence must contain exactly one ____")
    full = example["full"]
    if full.startswith(before) and full.endswith(after):
        answer = full[len(before):len(full) - len(after)]
        if answer.strip():
            return answer
    raise ValueError("full and blanked sentences must match outside a nonempty answer")


def validate_pronominal(verb):
    conjugations = verb["conjugations"]
    examples = verb["examples"]
    gerunds = verb["pronominal_gerunds"]
    pronouns = {"yo": "me", "tú": "te", "él": "se", "nosotros": "nos", "Uds.": "se"}
    subjects = {"ella": "él", "Ud": "él", "ellos": "Uds.", "ellas": "Uds."}

    def check_examples(group, forms, label):
        for index, example in enumerate(group, 1):
            subject = example["subject"]
            expected = forms[subjects.get(subject, subject)]
            if blanked_answer(example).casefold() != expected.casefold():
                raise ValueError(f"{label} example {index} must blank {expected!r} for {subject}")

    for subject, gerund in gerunds.items():
        if not gerund.endswith(pronouns[subject]) or len(gerund.split()) != 1:
            raise ValueError(f"gerund for {subject} must include an attached {pronouns[subject]!r}")

    check_examples(examples["gerundo"], gerunds, "gerund")
    participles = dict.fromkeys(pronouns, conjugations["participle"])
    check_examples(examples["participle"], participles, "participle")

    for mood in ("indicative", "subjunctive"):
        for tense, forms in conjugations[mood].items():
            for subject, form in forms.items():
                if len(form.split()) != 2 or not form.startswith(pronouns[subject] + " "):
                    raise ValueError(f"{mood} {tense} for {subject} must start with {pronouns[subject]!r}")
            check_examples(examples[mood][tense], forms, f"{mood} {tense}")


if __name__ == "__main__":
    source, schema_path, infinitive = sys.argv[1:]
    try:
        main(Path(source), Path(schema_path), infinitive)
    except (OSError, ValueError, KeyError) as error:
        sys.exit(f"{source}: {error}")
