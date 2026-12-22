# Verb database

At the repository root, `make` installs and launches the game with the
existing catalog. Use `make install` to install without launching. Neither
command starts generation.

Run `make verbs` separately to generate missing content. Repeat it after an
interruption or rejection. It checks installed files locally, resumes unfinished
work from `verbs/work/`, and continues with other verbs if one fails.
Run `make install` again to bundle newly completed verbs into the game.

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

## Offline verification

Run `make audit` at the repository root to check the published catalog.
It reads existing tables and exercise groups, reports conflicting cells and
rows, and returns a failure on mismatches. It makes no model calls and
leaves the catalog and generation checkpoints untouched. Missing groups
remain jobs for `make verbs`.

During generation the editor receives the discrepancies for the draft.
The same checks run after editing and before publication, including when
restoring an older approval. They cover the following relationships.

- Compare paired verbs such as *venir* and *venirse* after accounting for
  pronouns. Compare their bare gerunds and participles as well.
- Check the seven finite forms against the grammatical subject in
  `data/verb-clauses.tsv` when `data/supplemental-forms.tsv` provides
  references. Impersonal *haber* has its own paradigm.
- Compare the imperfect subjunctive with the *ustedes* preterite, including
  the written accent in *nosotros*. Check the shared future and conditional
  stem and all ten person endings.
- Derive the stressed gerund with each attached pronoun.
- Check curated forms in `data/verified-forms.tsv`. Each tab-separated row
  gives the base infinitive, part, subject (or `-` for a nonfinite form)
  and verified spelling without a pronoun.
- Check that each exercise has an English translation and its subject's
  form fills the single blank to reproduce the full Spanish sentence.

A disagreement between paired tables flags both sides. Inspect the named
cells and resolve the discrepancy using independent evidence. Generation
never silently copies a conflicting table. Consistency checks cannot prove
that two matching tables are right or judge a sentence's naturalness.

## Checkpoints and approval

1. Rust drafts every form using regular endings. The first model corrects
   individual cells and adds or removes English meanings through MCP.
2. After the offline checks, the reviewer returns independent verdicts for forms and English meanings.
   An approved section is locked through retries and restarts. Both sections
   must pass before the generator publishes the combined table.
3. Each exercise group starts with five bilingual examples. The reviewer
   can call `correct_example(row, subject, full, english)` for a pending row
   numbered 1 through 5. The tool checks the form against the table and
   computes the blank. Any changed row needs another independent review.
   Approved rows stay locked.
4. Each successful MCP edit is saved before returning. The generator saves
   the approved result before publishing it atomically in `verbs/database/`.
   It never overwrites an installed part.

Each `verbs/work/<verb>/<part>.json` holds the stage, candidate, feedback
and partial approvals. Each run allows up to three attempts per part,
including any follow-up review of corrected rows. After the last attempt,
unfinished parts stay queued for the next run and `make verbs` reports a
failure. A failed model request leaves the current stage pending for the
next run. Already saved corrections survive. The accompanying edit and
review logs record the latest calls. Keep the work directory between runs.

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
