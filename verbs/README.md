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

## Contextual conjugation drills

Run `cargo run` to study. Single- and two-blank verb exercises appear alongside vocabulary, fill-in-the-blank, and multiple-choice cards. For a verb card with a sentence, type the entire Spanish sentence in one field, filling every blank, then press Enter. For a bare conjugation cue, enter just the requested verb form.

Before a verb sentence appears, its content words are introduced as individual Spanish-to-English meaning cards. For example, *mejilla* accepts “cheek” and *moretón* accepts “bruise.” Each required word must have at least one correct meaning review before the sentence is eligible. A missed word returns on its own schedule. The first correct answer counts for every sentence that uses the word, even after a later miss.

Codex identifies headwords and Mexican Spanish meanings in small batches when unfamiliar sentences come due. The course saves the results locally and continues offering ready reviews during preparation. A blocked sentence can lend its slot to a vocabulary card. Its remaining vocabulary and the sentence itself are admitted through the normal 95% rule, preserving the sentence’s original review history.

Click **Clarify question** or press **F1** on a review card to ask Codex about its wording or cues. Press Enter to send your question. If Codex suggests a correction or retirement, review the proposal and choose whether to apply it. Esc returns to the card with your draft answer. Clarification does not grade the card.

A new course starts with 100 English-meaning cards. At 95% association, new admissions alternate between conjugations and exercises from writing or reading. Conjugation admissions alternate between paired and single cards. If a writing slot is open and there are no saved candidates, the course offers a prompt. To limit future conjugation admissions while continuing your regular reviews, use filters such as `cargo run -- --verb trabajar --tense imperfect --exercise paired`.

All reviews are saved in `course.json`. On first launch after upgrading, previously attempted verb cards from `progress.json` join the active set with their review history and due dates.

The contextual catalog covers ten indicative and six subjunctive tenses. It labels the preterite anterior and the two future subjunctives as rare. The [Diccionario del español de México](https://dem.colmex.mx/Conjugacion/Regular) lists the tense paradigms.
