# Verb database

Run `make verbs` from the repository root, or build a single group with
`make verbs/database/comer/indicative.preterite.json`. Cargo bundles complete
verbs when compiling the app.

Each stage has a file target. For the indicative preterite of `comer`, build
just the rendered generation prompt with
`make -C verbs drafts/comer/indicative.preterite.md`. The prompt depends on the
Markdown template and names the file containing the approved conjugations.
Codex writes raw JSON under `logs/<verb>/`. One `jq` target validates the
schema. A second checks conjugation forms or creates exercise blanks. Each
check writes its diagnostics under `logs/<verb>/`. Make copies the checked
JSON into `drafts/<verb>/`, then a separate Codex invocation reviews it for
contemporary Mexican Spanish and accurate American English. The verdict
must explicitly approve the draft before Make installs it.

Make follows file dependencies for generated parts and treats migrated
database parts as existing source files. A failed command blocks its
dependents. The batch continues and returns a nonzero status at the end.
Raw responses, checked drafts, and review verdicts stay available after
rejection. To regenerate a rejected part from its existing prompt, run
`make -C verbs -W drafts/comer/indicative.preterite.md database/comer/indicative.preterite.json`.
Review remains automatic.

Use `sh verbs/split.sh` to split legacy monolithic records. With
`--remove-source`, the script removes each original after writing its parts.
Use `make trim` to remove installed parts for verbs absent from the manifest.
