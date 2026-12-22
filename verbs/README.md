# Verb database

Run `make verbs` at the repository root. Run the same command after an
interruption or rejection. It skips installed files, resumes unfinished
work from `verbs/work/`, and continues with other verbs if one fails.
Cargo bundles completed verbs when compiling the game.

The generator needs Rust, jq and a signed-in Codex CLI. Use
`make verbs VERBS="abrir irse"` to work on selected verbs or
`make -C verbs database/abrir/indicative.present.json` for one exercise
group and its prerequisite table. Set `GENERATION_MODEL` and `REVIEW_MODEL`
to override the two models. Run `make -C verbs test` for offline tests
using a Python 3 stand-in for Codex.

## Choosing verbs

The existing `manifest.txt` is the work list. To expand it, run
`make -C verbs discover BATCH=trip1`, then `make verbs`. Codex picks up to
ten additional infinitives from the authored contextual drills in
`data/verb-clauses.tsv`. This keeps both contextual exercise types available
for every new verb. The selection is saved in `verbs/batches/trip1.json`
before merging it into the manifest. Repeating a batch reuses that selection.
Use another batch name to request more verbs.

## Checkpoints and approval

1. Rust fills every conjugation cell using regular endings, even for irregular
   verbs. The first model checks the full table. Its MCP tools can read the
   draft, correct one form, and add or remove one English gloss. Each change
   is saved before the tool replies.
2. jq checks the schema, subjects, and pronominal forms. A separate read-only
   model reviews the entire candidate for contemporary Mexican Spanish.
3. Only approved tables are published. Each of the nine exercise groups then
   has its own generation, validation, blank placement, review and approval.
4. The generator saves the approved result before atomically publishing it
   under `verbs/database/`. It never overwrites an installed part.

Each `verbs/work/<verb>/<part>.json` holds the current stage, candidate and
feedback. A rejected draft goes back to editing with the reason on the next
run. A failed review request retries only the review. A model request that
was interrupted before its response was saved may run again. Already saved
tool changes survive. The accompanying edit and review logs record the
latest calls. Keep the work directory between runs.

Installed parts from the previous generator remain in use. Old uninstalled
drafts and logs are left alone. To intentionally rebuild an installed part,
move both its installed file and its checkpoint aside. If changing an
approved form, also set aside any installed exercise groups that rely on
that form. The generator rechecks the context for unfinished groups.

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
