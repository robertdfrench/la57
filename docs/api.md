# Base HTTP API

Browse Mexican Spanish (`es-MX`) and American English (`en-US`), follow a sentence down to its parts, or retrieve conjugations for a verb.

**Base URL** · `http://127.0.0.1:4317/api`

Use **GET** for all flashcard content. Keep decks, learner progress and scheduling in your client. The [write operations](#insert) change shared content or request analysis and are unnecessary for studying.

```sh
curl -fsS 'http://127.0.0.1:4317/api/library?kind=expression&min_value=70&limit=10'
```

[Open an example response](/api/library?kind=expression&min_value=70&limit=10) · [Markdown reference](/api/docs.md)

## Flashcards {#cards}

1. **Select an entry.** Browse [expressions](/api/library?kind=expression&min_value=70&limit=10), [words](/api/library?kind=word&limit=10), [verbs](/api/library?kind=verb&limit=10) or [grammar](/api/library?kind=grammar&limit=10). Read `items` and keep the Spanish `id`.
2. **Build the Spanish prompt.** Fetch `GET /api/entries/{id}`. Use `text` on the front and `meaning` on the back. Check for an empty meaning before creating the card. Preserve any `attribution` with the definition.
3. **Reverse the direction.** Pick a prompt from `english[]` and use its ID with `GET /api/english/{id}`. Each member of `translations[]` is a Spanish candidate. A prompt like [food](/api/english?q=food) can refer to several words or senses. Show context or accept multiple valid answers.
4. **Keep the two directions independent.** For a translation pair, a useful card key is the Spanish entry ID, English prompt ID and direction. For conjugation practice also identify the verb, tense and person. Keep each learner’s reviews separate from these identities.

**IDs are scoped.** Spanish entries, English prompts and import jobs each have their own integer IDs. The same number can refer to three different things. Discover IDs through the API. Examples use one library and may differ from your results.

### Follow a sentence

Find [Me gustan las papas fritas](/api/library?kind=sentence&q=Me%20gustan%20las%20papas%20fritas). Fetch its entry and follow `children` with `role="part"` to *papas fritas*, then to *papas*. Fetch each child by its own ID to continue. Follow `role="grammar"` for related rules. For a whole article, start with `kind=document` and follow its sentence children.

## Requests and errors {#requests}

- Send requests to the local service on the same machine. No authentication header is required. For a web app on another origin, make requests from its backend or use a same-origin proxy. Cross-origin browser access is unavailable.
- Use UTF-8 and URL-encode query values. Send JSON bodies with `Content-Type: application/json`. Successful data requests return JSON with HTTP 200 unless otherwise indicated. Documentation is available as [HTML](/api/docs) and [Markdown](/api/docs.md).
- Check the HTTP status before decoding JSON. Errors can be plain text. A missing numeric entry or prompt, invalid query, or stale edit can return **400**. An unknown route returns **404**. A wrong method returns **405**. Invalid JSON, missing JSON content type and a mismatched body shape can return **400**, **415** and **422** respectively.
- A successful search with no matches has `items: []`. Missing counts mean zero. Some fields appear only on particular entry kinds. Accept extra fields and handle missing, empty and null values separately.
- Treat text as data when displaying it. Retry transient read failures with backoff. Check the result of a write before repeating it, especially for imports and metered operations.

## Browse and search {#browse}

### `GET /api/library`

The default view groups inflections under headwords and conjugations under verbs. It hides merged duplicates and predictable numeric or date instances. Use this for selecting cards.

### `GET /api/search`

Search individual entries, including inflections, conjugations and numeric instances by default. Use [a form search](/api/search?kind=form&q=gustan) to find a conjugated verb directly. Unfiltered search can include merged entries.

| Query parameter | Behavior |
| --- | --- |
| `q` | Optional partial Spanish text or English meaning, case-insensitive. Preserve accents. Omit to browse. Grammar aliases also match. |
| `kind` | One of `document`, `sentence`, `expression`, `word`, `verb`, `form`, `grammar`. Omit for all Spanish kinds. On `/api/search` only, `english` selects exact English lookup. |
| `limit` | Page size, default 40, clamped to 1–200. |
| `offset` | Number of results to skip, default 0. Use a nonnegative integer. |
| `min_value` | Integer 0–100. Zero or omitted disables the filter. A positive value excludes unscored entries. |
| `flagged` | Set to true to list only Spanish sentences with source errors. Omit `min_value` because sentences are unscored. |
| `show_forms` | `true` or `false`. Defaults to false for library, true for search. Set true to list individual forms. |
| `show_instances` | Same defaults as `show_forms`. Set true to include predictable quantities, dates and similar instances. |

**Response** · `items` contains the current page. `counts` maps each matching kind to its total across all pages. Increase `offset` by the number returned until the page is empty or you reach the total. Results can shift while imports run, so deduplicate by ID. A score threshold filters results without sorting by score.

[Try the example](/api/library?kind=expression&q=papas%20fritas&limit=1)

```json
{
  "counts": {"expression": 1},
  "items": [{
    "id": 112, "kind": "expression", "text": "papas fritas",
    "meaning": "French fries", "sense": "", "label": "",
    "note": "Literally “fried potatoes.” In Mexico, papas a la francesa also means French fries.",
    "score": 46, "family": null, "class": ""
  }]
}
```

A **Spanish summary** contains `id`, `kind`, `text`, `meaning`, `sense`, `label` and `note`. All except `id` are strings. `sense` distinguishes meanings or names the infinitive of a verb form. `label` may describe a part of speech. Search results may add `score`, `family` (headword ID or null), `class` (empty for ordinary entries), and `match` with the `id` and `text` of a matching grouped form.

## Entry details {#entry}

### `GET /api/entries/{id}`

Returns one Spanish summary with additional fields. The response is a single object. [Open an expression](/api/entries/112) or [a sentence](/api/entries/1).

| Field | Contents |
| --- | --- |
| `english` | Array of `{id, text}` English prompts. Can be empty. |
| `children` | Spanish summaries with `role`. Preserve order and repeated occurrences within `part`. A `grammar` link may include a context-specific `note`. A `base` link points to a dictionary form or infinitive. |
| `parents` | Related Spanish summaries with `role`. Useful for finding example sentences or containing documents. |
| `statistics` | Shared corpus counts for `occurrences`, `sentences`, `documents`, `expressions`, `constituents` and `words`, plus `per_million`. |
| `source` | Original text for a document. |
| `issues` | On sentences, an array of [source errors](#issues) ordered by occurrence. Empty when none are marked. |
| `attribution` | Definition credit when supplied. Retain it when displaying that definition. |
| `learning` | [Learning value](#scores) and editorial information on words, verbs, expressions and grammar. |
| `inflections` | For applicable words, an array of `{id, text, gender, number, meaning}`. A possible form can have a null ID or meaning. Only follow non-null IDs. |
| `slots` | [Conjugations](#verbs) on verbs and verb forms. |
| `examples` | Other expressions sharing a construction, when available. |

A link contains a summary, so request its detail to get another level. Cache by ID and keep a visited set when traversing in both directions. A sentence may group adjacent parts into an expression. An expression can carry `resolved_overlap: true` when overlapping parts have been resolved.

## Conjugations {#verbs}

Find the infinitive with [GET /api/library?kind=verb&q=gustar](/api/library?kind=verb&q=gustar), then [fetch its detail](/api/entries/4). Each item of `slots` has this shape.

```json
{"id":5,"text":"gusto","tense":"Present indicative","person":"yo","review":false}
```

- `id` is the Spanish **form ID**. [Fetch that form](/api/entries/5) for its matching slots and follow the `base` child to the verb. The verb entry represents the infinitive.
- One form can occupy several slots. Use the returned `tense` and `person` strings together to select a slot. Never rely on array position or spelling alone.
- Mexican Spanish uses *tú*, *usted* and *ustedes*. Some person labels group several pronouns, such as `él / ella / usted`. Commands omit *yo*. For `Nonfinite` slots the person field identifies `Gerund` or `Past participle`.
- `review: true` flags a form for linguistic verification. You can skip it when creating exercises.

## English lookup {#english}

### `GET /api/english`

Supply `q` for an **exact**, case-insensitive English prompt. Omit `q` to browse alphabetically. Supports `limit`, `offset`, `min_value`, `show_forms` and `show_instances`. Both visibility flags default to true. Exact lookup can still include matching inflections with `show_forms=false`. The value threshold applies to individual Spanish translations.

[Try French fries](/api/english?q=French%20fries)

```json
{
  "counts": {"english": 1},
  "items": [{
    "id": 7, "kind": "english", "text": "French fries",
    "translations": [{
      "id": 112, "kind": "expression", "text": "papas fritas",
      "meaning": "French fries", "sense": "", "label": "",
      "note": "Literally “fried potatoes.” In Mexico, papas a la francesa also means French fries."
    }]
  }]
}
```

### `GET /api/english/{id}`

Returns one English prompt object with `id`, `kind`, `text` and the full `translations` array. [Open prompt 7](/api/english/7). Each translation is a Spanish summary. Use `/api/entries/{id}` for the Spanish details. The English index covers words, verbs, forms, expressions and sentences. For grammar, use `/api/library?kind=grammar`.

## Learning value {#scores}

Use `score` on a list result or `learning.score` on entry detail. Scores range from 0 to 100. Each kind has its own rubric. **Null means unscored.** Zero is a valid score. Documents, sentences and conjugated forms can omit the field entirely.

- Ordinary words and verbs count as 100 by inclusion. Numeric and date instances have separate estimates.
- For expressions, `learning.ratings.nonobvious` alone determines the score. Zero means the meaning follows directly from the words in order. A score of 100 means the phrase is completely opaque. Older assessment records can include additional fields.
- Grammar uses `reuse`, `nonobvious`, `production`, `frequency` and `grammar`, weighted 30%, 25%, 20%, 15% and 10%. For both kinds, editorial overrides take precedence over model ratings and local estimates.
- `learning.family` and `learning.headword` identify a grouped entry’s headword. `learning.merged` identifies a duplicate’s target when present. `learning.revision` controls editorial updates. `learning.assessments` lists assessment results for the current content.

## Service and jobs {#service}

### `GET /api/config`

[Check availability](/api/config). Returns `codex` and `model` booleans indicating available analysis options, plus an opaque `revision` string for the web interface. The revision does not track content changes. `release` identifies the deployed commit or is null on a local build. When `practice` is true, the web interface opens Repaso on visits without a fragment.

### `GET /api/imports`

[List import jobs](/api/imports). Returns a JSON array. Match the `job_id` from a submission to the job’s `id`. Poll with a delay until `status` reaches `completed` or `failed`.

```json
[{
  "id": 42, "label": "En el restaurante", "provider": "local",
  "status": "completed", "processed": 3, "total": 3,
  "entry_id": 510, "created": 12, "error": null
}]
```

`queued` and `running` are intermediate states. `processed` and `total` indicate sentence progress. The total can start at zero. `entry_id` is the resulting Spanish entry ID and `created` counts new Spanish entries. These fields can be null before completion. `error` can contain a failure message.

## Repaso practice {#repaso}

These endpoints serve Words in Context for one learner. Practice scores are independent of library learning values. Clients with their own scheduling can use the ordinary content endpoints above.

### `GET /api/repaso/documents`

Returns an array of document objects ordered by normalized title. Each includes `id`, `title`, `total` (distinct eligible meanings), `completed` (meanings answered correctly at least once) and `percent` (completion rounded down to a whole percent, zero for empty documents). A shared meaning counts toward every document where it occurs. Pending disputes stay in the totals. Document bodies are omitted.

### `GET /api/repaso/session`

Supply `size` (1–50). Optional `first` is a preferred sentence ID for new material if eligible. Due reviews always run first, oldest due first across the whole library.

Optional `queue` takes comma-separated document IDs in study order, for example `queue=7,12,9`. The browser sends its saved queue with each session. Omit it to allow new cards from the entire library. With a queue, only unlocked documents supply new cards. These include all documents up to and including the first one below 95% completion. Empty or missing documents are skipped. A queue can produce a short round. Scheduled reviews remain independent of the queue.

Returns `cards` and `next_due` (Unix seconds for the next future review, or null). Each card contains an opaque attempt `id`, a scheduling `key`, the prompt `front` and prior `reviews`. Only translated sentences are eligible. One sentence can supply several cards in a round, including nested expressions and their individual words or verb forms. Each distinct scheduling key appears at most once per round. Cards require a matching English gloss. Targets overlapping a flagged passage are skipped, including any article in the underline.

Each [practice session](/api/repaso/session?size=5) uses `key.from="context"`. Display `context.before`, underline `context.text` and append `context.after` to reproduce `front`. Render these as plain text. The sentence ID is `context.sentence`. Each item in `context.documents` has a document `id` and `title`. Standalone sentences have an empty list. The boolean `context.expression` identifies phrases. Ask for the English meaning of the underlined span. The pair of Spanish target ID `key.entry` and English term ID `key.prompt` shares one schedule across examples.

The displayed context card reference combines the sentence, Spanish entry and English term IDs, for example `Card #41910-6980-12563`. Use the opaque attempt `id` when submitting an answer.

### `GET /api/repaso/source`

Supply `sentence` and `document` from the card. The response contains the Spanish document in three plain text fields. Concatenate `before`, `text` and `after` in that order and highlight `text`. The reader uses the first matching occurrence. If the sentence cannot be located, `text` is empty. An unrelated pair of IDs returns 404. Reading leaves the attempt and review history unchanged.

### `POST /api/repaso/review`

Send the English meaning alone, for example `{"id":"<attempt ID>","answer":"French fries"}`. The first nonblank submission records a grade and returns `correct`, the expected `answer`, the full sentence `translation`, the new cumulative `score` as a signed decimal string and `next_days` (0 for a miss, due in one minute). Match the saved wording exactly, including accents. Case, extra whitespace, apostrophe style, opening inverted punctuation, dialogue dashes, surrounding quotation marks and final sentence punctuation are ignored. Expired, repeated and newly flagged attempts return 409 without recording a grade. The same applies to attempts for a card awaiting a dispute decision, including those opened in another tab. This operation updates Repaso progress only.

### `POST /api/repaso/dispute`

Send the issued attempt ID and exactly one reason, before or after grading. No additional fields are accepted. An expired attempt returns 409.

- `{"id":"<attempt ID>","reason":"answer_incorrect"}` requests a check of the saved answer.
- `{"id":"<attempt ID>","reason":"ill_posed"}` requests a check of the question.

Both requests return `queued` and `available` (whether the Codex CLI is available). The worker appends a dated judgment to the Base entry identified by `key.entry`. If the LLM decides to revise the card, future sessions use the revised question and answer for this sentence and scheduling key. A revision can change the underlined span and the English translation shown with feedback. A keep or revise decision releases the disputed example. An ambiguous judgment keeps the example paused until a person reviews it in Base. Other examples remain eligible. A failed call leaves the hold in place. Neither the hold nor the decision changes grades or resets scheduling.

### `POST /api/repaso/dispute/retry`

Send a POST with no body. Returns the number of failed reviews requeued in `queued`. Cards stay paused during retries.

### `GET /api/repaso/ambiguous`

Returns `total` and up to 30 `items`. Optional `sentence` limits the list to one sentence ID. Use `q` for text or ID search and `offset` for pagination. Items with an LLM escalation appear first. Base also checks the current sentence links for ambiguous or missing matches. Reading this list runs local checks only. A separate [Codex pass](../README.md#resolve-ambiguous-cards-with-codex) can resolve eligible meanings in the background. Uncertain results stay on this list. Explicit dispute escalations require a human decision.

### `POST /api/repaso/ambiguous`

This shared Base operation accepts the unmodified `item` from the list and an `action`. Use `approve` with the exact Spanish `before` and `target` strings plus the contextual English `answer`. Use `exclude` with just the item to remove this example from practice. Returns `{"resolved":true}`. Invalid wording returns 400. A stale or already resolved item returns 409. Decisions are scoped to the sentence and term. They do not edit the source, other examples or student scores.

### `GET /api/repaso/stats`

| Field | Meaning |
|---|---|
| `score` | Cumulative points as a decimal string to preserve large values. For consecutive correct answers to the same meaning, add 2 raised to the streak length. For consecutive misses, subtract 3 raised to the streak length. Each streak starts at one. |
| `available` | Distinct meanings answered correctly at least once. |
| `mastered` | Distinct meanings currently answered correctly at least three times in a row. |
| `active_days` | Distinct days in the window with a graded answer, in server local time. |
| `window_days` | Calendar days since the first tracked answer, including today, capped at 30. Zero before the first tracked answer. |
| `awaiting_review` | Paused disputes including failed calls and human escalations. |
| `failed_reviews` | Reviews available to retry. |

Scoring and activity start with the first grade recorded after the upgrade. Vocabulary counts include earlier practice. Compute the activity percentage as `100 * active_days / window_days` when the window is nonzero.

## Add an entry {#insert}

**Shared writes** · The following POST operations affect the shared library. Only use them for intentional content changes. The examples below illustrate request bodies.

### `POST /api/entries`

Send one entry. Supply `kind` and nonempty `text`, or reference an existing Spanish entry by `id`. To create a document use [import](#import). Returns `{"ids":[112]}` with the top-level ID, including when the entry already exists.

```json
{
  "kind": "expression", "text": "papas fritas",
  "meaning": "French fries", "english": ["French fries"],
  "parts": [
    {"kind":"word","text":"papas","meaning":"potatoes"},
    {"kind":"word","text":"fritas","meaning":"fried"}
  ]
}
```

- Optional strings are `meaning`, `label`, `note` and `sense`. Use `sense` to distinguish entries with the same spelling. For a `form` it must be the infinitive and the conjugation must be recognized. Adding a `verb` creates its conjugations.
- `english` is an optional string array of explicit prompts. `parts`, `grammar` and `base` are optional arrays of nested entries or references such as `{"id":117}`. Circular links are rejected.
- Repeated insertion can fill missing fields and add links. Use the edit operation to replace a meaning.

## Source errors {#issues}

### `POST /api/entries/{id}/issues`

Flag an error in the wording of a Spanish sentence. This changes shared practice eligibility. The original sentence, translation, dictionary entries and prior grades stay intact. Each flag applies wherever this sentence ID occurs.

For an example sentence *Rompió el jueves diplomáticas con Cuba.*, send the following body. Copy `before` and `text` exactly from the sentence, including line breaks, case and spaces. The prefix `before` identifies the occurrence and is empty for an error at the start. Both `text` and `reason` must contain nonblank text. The proposed Spanish replacement `correction` is optional.

```json
{"issue":{"before":"Rompió el jueves ","text":"diplomáticas","reason":"The noun is missing.","correction":"las relaciones diplomáticas"}}
```

Returns the updated array of issues. Each item adds an integer `id` and an `automatic` boolean indicating detection during import. To edit, include `"replace": 12` alongside the new `issue` object, using the current issue ID. A replacement gets a new ID. To remove, send only `{"remove":12}`. Stale IDs, overlapping selections and mismatched source text return 400. Reload sentence detail before retrying.

## Edit an entry {#review}

### `POST /api/review`

Edit shared linguistic content. Keep student answers and reviews in your own application. Send the Spanish `id` and current `learning.revision`. A stale revision returns 400. Reload and reconcile changes before resubmitting. Success returns updated entry detail.

```json
{"id":112,"revision":0,"reviewer":"Ana","overrides":{"nonobvious":45}}
```

Omitted fields stay unchanged. Optional fields include `reviewer`, `notes` and a nonempty `meaning`. Changing the meaning rebuilds English links and invalidates the active model rating.

| Optional field | Effect |
| --- | --- |
| `overrides` | Replace the manual rating map for an expression or grammar item. Use only `nonobvious` for expressions. Grammar accepts all five [rating keys](#scores). Values must be integers from 0 to 100. An empty object clears overrides. |
| `canonical` | Word headword ID. Use 0 for an independent sense or -1 to restore automatic grouping. |
| `merge_into` | Independent entry ID of the same kind. Use 0 to undo a merge. |
| `pattern` | Expression pattern up to 300 UTF-8 bytes. An empty string clears the manual pattern. |

## Import and retry {#import}

### `POST /api/import`

Submit nonempty Mexican Spanish `text` up to 250,000 UTF-8 bytes and an optional `title`. Returns **202 Accepted** with `{"job_id":42}`. Poll [GET /api/imports](#service) for the outcome.

```json
{"title":"En el restaurante","text":"¿Tienen trabajo para meseros?"}
```

The `provider` query parameter defaults to `local`. For example, `POST /api/import?provider=codex` requests model analysis with fallback. Other supported providers are `model`, `luna`, `terra`, `sol`, `astra`, `selective` and `split`. With no explicit provider, `analyze=true` selects `model`. Model analysis can send text to an external service and use credits.

### `POST /api/imports/{id}/retry`

Retry a failed job using its existing ID and provider. Send no body. Returns **202 Accepted** with the same `job_id`. Only failed jobs can be retried.

## Request ratings {#assess}

### `POST /api/assess`

**Metered operation.** Send a single task and 1–200 Spanish entry IDs of the appropriate kind. Sol processes requests in the background. Use `expression-value` or `expression-pattern` for expressions and `grammar-value` for grammar.

```json
{"task":"expression-value","ids":[112]}
```

Returns `{"queued":1}` with the number newly queued. Cached, grouped, numeric or already pending items can reduce this count to zero. Check `learning.assessments` on each entry for `task`, `state` (`queued`, `running`, `done` or `failed`), `model`, `version`, `answer` and `error`. A completed answer is a ratings object or a pattern string. Resubmitting a failed task allows a retry.
