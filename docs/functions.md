# Asking Base a question

Each question has a [prompt and a JSON output schema](../functions/). The files are compiled into Base. Run `make restart` after editing them, or `cargo build` for just the CLI. The [shared instructions](../functions/instructions.txt) set the language pair to Mexican Spanish and American English. Sentence IDs, texts, missing terms and known expressions are input data. The schema stays the same for every batch.

| Question | What Base asks | Answer |
| --- | --- | --- |
| [translation](../functions/translation.schema.json) | [What does each sentence say?](../functions/translation.prompt.txt) | `translations` contains `[id, translation]` pairs |
| [vocabulary](../functions/vocabulary.schema.json) | [What does each requested term mean here?](../functions/vocabulary.prompt.txt) | `definitions` contains `[term, meaning]` pairs. `overrides` contains `[id, term, meaning]` for other senses |
| [expressions](../functions/expressions.schema.json) | [Which additional phrases and idioms matter?](../functions/expressions.prompt.txt) | `expressions` has one record per sentence with an `id` and `items` of `[source phrase, meaning]` |
| [grammar](../functions/grammar.schema.json) | [What does the context explain about the grammar?](../functions/grammar.prompt.txt) | `grammar` has one record per sentence with an `id` and `items` of `[Spanish rule, English explanation]` |
| [import](../functions/import.schema.json) | All four prompts together | All five fields in one object |

## Shell examples

Run from the project root. The following commands require no model calls.

```sh
target/debug/base schema vocabulary
printf '%s\n' 'Ojalá que hagas la tarea.' | target/debug/base ask grammar - --preview
target/debug/base ask import article_13.md --batch 2 --preview
```

`schema` prints just the contract and defaults to `import`. A preview returns a JSON object with `prompt` and `schema`. It may contain private source text. Codex receives a temporary copy of that schema via `--output-schema`.

Remove `--preview` to use your signed-in Codex account. These commands print validated JSON to stdout, with activity on stderr. They never queue an import or write entries.

```sh
printf '%s\n' '¿Me trae la cuenta, por favor?' | target/debug/base ask vocabulary - --term cuenta
printf '%s\n' 'Nos vemos el martes.' | target/debug/base ask translation -
target/debug/base ask expressions article_3.md
```

The live vocabulary example returned `{"definitions":[["cuenta","bill"]],"overrides":[]}`. Repeat `--term` to ask about several terms in one context sentence, even if the library already has meanings. Translation, grammar and explicit term questions work without a library. Automatic vocabulary, expressions and combined requests read the configured library and dictionary to identify missing or known items. When all requested vocabulary is already covered, an automatic vocabulary call returns empty arrays locally.

`ask` analyzes the supplied text afresh, even for sentences previously imported. Identical sentences share a result within a batch. Select a one-based batch with `--batch N` for longer inputs. Sentence IDs start at `s01` within each batch. Translation and grammar use just the text, so the vocabulary limit can split a combined request earlier than a standalone question.

## Imports and retries

Web imports reuse completed sentences, then send one combined request per new batch by default. The importer uses the same four prompts and validators as `ask`. A test checks that the combined schema matches their union. Set `BASE_COMPACT_CALLS=separate` for a development import with independent calls. This setting leaves `ask import` combined so its preview matches its first request.

[The Rust implementation](../src/codex/compact.rs) restores source order by ID and checks counts and nonempty answers. It filters out unsolicited glosses, invalid contextual overrides and expressions that do not match whole words in the source. A required definition must still have an answer. A duplicate with conflicting definitions is treated as missing. The checks cannot establish that a translation is accurate or that every idiom was found.

For example, if Luna returns good translations, expressions and grammar but misses *cuenta*, Terra gets the vocabulary schema and just the missing term with its context. If the grammar response alone has duplicate IDs, Terra gets the grammar question for that batch. Accepted parts survive retries in memory. If a combined call fails before Base can read any answer, the next model gets the combined request. Recovery proceeds from Luna to Terra to Sol to Astra. Base checkpoints a completed batch before moving to the next one.

Development providers also have fixed contracts. The original `codex` provider uses [full](../functions/full.schema.json). The `split` experiment pairs [per-sentence vocabulary](../functions/split-vocabulary.schema.json) with [review](../functions/review.schema.json). The `selective` provider uses the same review schema with its [targeted prompt](../functions/targeted-review.prompt.txt). Dictionary [audit suggestions](../functions/audit.schema.json) allow an empty meaning for uncertain entries. These are internal operations.

## Measurements

We compared Luna imports of articles 1, 3 and 10 on isolated copies of the same 9,168-entry library. All runs disabled fallback and tools. The [earlier focused ID results](schema-experiment.md) use the same article hashes, including the line-wrap fix for articles 3 and 10. Regenerating the old schemas from the test snapshot reproduced all three saved contracts.

| Layout | Model calls | Input | Output | Total tokens | Estimated credits | Checks | Grammar | Expressions |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Earlier dynamic | 3 | 33,492 | 8,167 | 41,659 | 0.18582 | 134/134 | 193 | 170 |
| Static combined | 3 | 30,084 | 13,635 | 43,719 | 0.24565 | 134/134 | 246 | 316 |
| Static separate | 12 | 104,750 | 13,348 | 118,098 | 0.42872 | 133/134 | 206 | 302 |

All three completed sets filled 1,031 of 1,031 linked vocabulary entries. The combined pass used 10.2% fewer input tokens than the old schema, but longer responses raised total tokens by 4.9% and estimated credits by 32.2%. Running all four functions separately added 74,666 input tokens relative to the combined pass and saved only 287 output tokens. No cached input tokens were reported. This favors combining a full import and reserving individual calls for narrower tasks.

The 134 checks include 128 on article 1 and three each on articles 3 and 10. The separate run missed *romper relaciones diplomáticas* as a standalone expression. Counts measure how many entries were linked, and additional entries can be redundant or inaccurate. One completed run per layout per article gives limited evidence about quality or reliability.

The table compares completed imports. Two preliminary static trials were rejected during vocabulary validation. We tightened the vocabulary instructions and changed validation to discard unsolicited suggestions while requiring every requested term. We reran all three combined imports and the rejected separate import for article 3. The separate results for articles 1 and 10 therefore use the earlier wording. The two rejected trials used 51,737 tokens combined. Two successful preliminary combined trials are also excluded. We replayed all three final combined answers offline after tightening expression matching and verified the same scores and counts.

To repeat a comparison with your own snapshot, run both commands with the same `BASE_DB` and dictionary. Each command uses the signed-in Codex account. Replace the article number to change the source.

```sh
BASE_COMPACT_CALLS=combined python3 -B scripts/benchmark_article.py --article article_1.md luna
BASE_COMPACT_CALLS=separate python3 -B scripts/benchmark_article.py --article article_1.md luna
```
