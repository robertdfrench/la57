#!/bin/sh
set -eu

manifest=$(jq -Rsr '[splits("\\s+") | select(length > 0)] | join("\n")' manifest.txt)
for entry in database/*; do
    name=${entry##*/}
    if [ -f "$entry" ] && [ "${name%.json}" != "$name" ]; then
        if ! printf '%s\n' "$manifest" | grep -Fqx -- "${name%.json}"; then
            rm -v "$entry"
        fi
    elif [ -d "$entry" ] && [ ! -L "$entry" ]; then
        if ! printf '%s\n' "$manifest" | grep -Fqx -- "$name"; then
            for part do
                file="$entry/$part.json"
                if [ -f "$file" ]; then rm -v "$file"; fi
            done
            rmdir "$entry" 2>/dev/null || :
        fi
    fi
done
