#!/bin/sh
# Split legacy records without changing their JSON values.
set -eu

remove=no
if [ "${1:-}" = --remove-source ]; then
    remove=yes
    shift
fi
if [ "$#" -gt 1 ]; then
    printf '%s\n' 'usage: sh verbs/split.sh [--remove-source] [database-directory]' >&2
    exit 2
fi
database=${1:-$(dirname "$0")/database}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
trap 'exit 1' HUP INT TERM

for source in "$database"/*.json; do
    [ -f "$source" ] || continue
    directory=${source%.json}
    verb=${directory##*/}
    jq -es --arg verb "$verb" '
        if length != 1 or .[0].infinitive != $verb then error("invalid verb record") else .[0] end
        | .examples as $examples
        | (($examples | del(.indicative, .subjunctive))
          + (reduce (["indicative", "subjunctive"][]) as $mood ({};
              reduce ($examples[$mood] | to_entries[]) as $group (.;
                  .[$mood + "." + $group.key] = $group.value))))
          as $parts
        | if ($parts | keys) != ["gerundo", "indicative.conditional", "indicative.future",
              "indicative.imperfect", "indicative.present", "indicative.preterite",
              "participle", "subjunctive.imperfect", "subjunctive.present"]
          then error("unexpected exercise groups") else $parts + {conjugations: del(.examples)} end
    ' "$source" > "$work/parts"
    parts=$(jq -r 'keys[]' "$work/parts")
    for part in $parts; do
        path="$directory/$part.json"
        jq -e --arg part "$part" '.[$part]' "$work/parts" > "$work/$part.json"
        if [ -e "$path" ]; then
            jq -es 'length == 2 and .[0] == .[1]' "$path" "$work/$part.json" > /dev/null ||
                { printf '%s\n' "$path differs from $source" >&2; exit 1; }
        fi
    done
    mkdir -p "$directory"
    for part in $parts; do
        path="$directory/$part.json"
        if [ ! -e "$path" ]; then
            mv "$work/$part.json" "$path"
        fi
    done
    if [ "$remove" = yes ]; then rm "$source"; fi
    printf 'Split %s\n' "$source"
done
