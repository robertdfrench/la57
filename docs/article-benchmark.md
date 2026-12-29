# Article import benchmark

The [follow-up grammar review](grammar-review.md) compares a new set of saved responses and zero-token replays. It adds a separate checklist of 58 grammar occurrences. The historical results below use the original 70 checks.

The benchmark uses [article_1.md](../article_1.md) unchanged. The file is 5,138 bytes. Base split it into 30 segments including a headline, social media attributions and a hashtag. One sentence appears twice, so 29 distinct sentence entries cover all 30 positions. Every model run returned translations for all 29.

## Compact imports and model choice

**Luna is the web default.** On this article it used 86.6% fewer tokens than the earlier full Luna + Astra split. Terra added 30 distinct grammar entries over Luna for 248 extra tokens. Sol returned more grammar than Terra, at a higher token count and credit estimate. The selective second pass sent only five sentences to Astra. That pass alone used 8,314 input tokens and 554 output tokens. Its estimated 2.2168 credits exceeded the whole Sol run.

Each mode below started with a private copy of the same 9,168-entry database and local dictionary. The compact modes used the signed-in Codex CLI at low effort, with web and MCP tools disabled. All 29 distinct sentences fit in one batch with a shared glossary. No cached tokens were reported. Trials ran concurrently, once per mode. Times are elapsed seconds from submission to completion. Credits are estimates using the [OpenAI Standard rate card](https://help.openai.com/en/articles/12642688-chatgpt-rate-card-for-plus-pro-and-business).

| Mode | Requests | Input | Output | Total tokens | Credits | Seconds |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Local | 0 | 0 | 0 | 0 | 0 | 1.55 |
| Luna | 1 | 11,938 | 4,363 | 16,301 | 0.0844 | 82.15 |
| Terra | 1 | 12,561 | 3,988 | 16,549 | 0.8125 | 75.61 |
| Sol | 1 | 14,979 | 5,610 | 20,589 | 2.1515 | 116.41 |
| Astra | 1 | 12,097 | 7,304 | 19,401 | 9.7234 | 150.46 |
| Luna + targeted Astra | 2 | 20,250 | 3,604 | 23,854 | 2.2848 | 74.46 |

### What the checks measure

The [70 hand-written checks](../scripts/article_quality.py) follow each sentence’s links to check 20 exact phrase boundaries, 24 grammar patterns, 16 contextual glosses and 10 details in translations. These are automated checks on a development article. They do not grade overall translation quality, detect every spurious link or establish performance on other texts.

The first compact pilot returned 59/70 on Luna, 61 on Terra, 65 on Sol and 69 on Astra. Luna added no extra grammar or phrases. We used those misses to refine the rules, derive phrase spans from morphology and explicitly request missing phrase glosses. The table above measures the revised requests. A subsequent local fix resolved conflicts such as *al uso* overlapping *uso de la fuerza*. The table below scores the same responses replayed through the corrected importer, with matching prompts and no new model calls. [Raw counts and missed checks](article-results.json) include the pilot, revised requests and replay.

| Mode | Checks | Vocabulary defined | Grammar entries | Defined expressions |
| --- | ---: | ---: | ---: | ---: |
| Local | 45/70 | 236/384 | 26 | 61 |
| Luna | 70/70 | 384/384 | 27 | 121 |
| Terra | 69/70 | 384/384 | 57 | 132 |
| Sol | 70/70 | 384/384 | 93 | 154 |
| Astra | 70/70 | 384/384 | 128 | 187 |
| Luna + targeted Astra | 69/70 | 384/384 | 56 | 113 |

Terra and the joint run missed *sin injerencias externas* as a standalone phrase. The joint run used a fresh Luna response, so the difference cannot be attributed to the reviewer. All 24 grammar checks already pass locally. Additional grammar is an open quality question. In sentence 3, Sol added *cualquier + sustantivo singular*, *anunciar que + indicativo* and coordination of verbs sharing a subject. Luna linked the six local rules there. Higher counts may also include synonymous rules. Before using this score to justify eliminating richer models, evaluate additional examples outside the rules used to build it.

Reimporting the article in Luna mode with the Codex executable disabled reused all 30 positions, created zero new entries and consumed zero model tokens.

## Earlier five-sentence batches

Each trial started with a separate copy of the same 9,168-entry library and the same local Wiktionary index. All model trials used six batches of five segments, low reasoning effort and the signed-in Codex CLI. Timing spans POST through observed completion, polling every 50 ms. Each variant was run once. Some runs overlapped, and model response lengths varied considerably. The differences are observations from this article, not reliable speedup estimates.

| Trial | Seconds | Model requests | MCP calls | Input tokens | Output tokens | Total tokens |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Original Astra | 289.62 | 6 | 0 | 60,531 | 13,587 | 74,118 |
| Astra with expanded local analysis | 203.41 | 6 | 0 | 60,921 | 9,051 | 69,972 |
| Luna + Astra, initial trial | 254.39 | 14 | 1 | 141,245 | 14,727 | 155,972 |
| Luna + Astra, revised | 236.15 | 12 | 0 | 108,083 | 13,866 | 121,949 |
| Local only | 1.15 | 0 | 0 | 0 | 0 | 0 |

No run used web search. Input totals include cached tokens. The initial split made an unnecessary Base search during Luna's second batch. The revised version disables Base and web tools for Luna, distinguishes common readings from existing proper names, and flags inconsistent verb analyses. All six revised batches passed the split checks without a fallback call.

| Trial | Defined vocabulary | Grammar entries | Defined expressions | Exact phrase checklist |
| --- | ---: | ---: | ---: | ---: |
| Original Astra | 379 / 379 | 141 | 205 | 11 / 12 |
| Astra with expanded local analysis | 381 / 382 | 82 | 193 | 12 / 12 |
| Luna + Astra, initial trial | 382 / 382 | 150 | 258 | 12 / 12 |
| Luna + Astra, revised | 382 / 382 | 139 | 261 | 11 / 12 |
| Local only | 226 / 382 | 12 | 57 | 6 / 12 |

Counts include distinct entries reachable from the article through its parts, base forms and grammar links. This excludes generated conjugations that were never used. A definition counts if it is nonempty. The set of vocabulary entries changes when tokenization or sense selection changes. These counts measure coverage, not correctness.

The twelve expressions checked were *intervención militar*, *asistencia humanitaria*, *en medio de*, *conforme a*, *por encima de*, *en particular*, *redes sociales*, *en torno a*, *así como*, *luego de que*, *al menos* and *de acuerdo con*. Original Astra missed *al menos*. The revised split found *en torno a Cuba* and a longer surrounding phrase but missed *en torno a* as its own entry.

## Reading the results

The single-model option with local analysis was fastest among translated runs and used the fewest tokens. The split produced more grammar and phrase entries at higher cost. Both options remain available for comparison.

- Local rules identified *continuará brindando*, both constructions in *debe seguir siendo*, and the *haber + participle* and *venir + gerund* patterns in *hemos venido preparando*. The original run sometimes counted labels such as *Estar + gerund* and *Estar + gerundio* separately. A smaller grammar count may reflect both fewer duplicates and omitted rules.
- A zero-width space inside *México* created a spurious word in the original import. The local pass now removes it for analysis and keeps the quotation intact.
- The original run attached a noun meaning to a form of *proclamar* in *la proclama adoptada* and reused “Navy” for *armada*. The revised split gave *proclama* the gloss “proclamation” and *armada* the adjective gloss “armed”, preserving the proper name.
- The expanded Astra-only run left *EE.UU.* blank because the model returned the final punctuation. The importer now reconciles that spelling. Replaying the saved output confirmed the fix. This Astra run preceded the later sense checks, so it cannot measure how Astra would fill newly separated senses. The final revised split responses were also replayed after phrase matching and rule deduplication changes. All 382 vocabulary entries remained defined.

## Standard credit estimates

Using the [OpenAI Codex rate card](https://help.openai.com/en/articles/12642688-chatgpt-rate-card-for-plus-pro-and-business) and assuming no cache discounts, the expanded Astra-only run used an estimated 21.24 credits. The revised split used 22.32 credits, about 5.1% more. These figures are reconstructed from the recorded token counts and do not measure a charge to the account.

| Revised split | Input tokens | Output tokens | Estimated credits |
| --- | ---: | ---: | ---: |
| GPT-6 Luna | 51,983 | 2,930 | 0.167 |
| GPT-6.3 Astra | 56,100 | 10,936 | 22.156 |

Astra represented about 99.3% of estimated credits. Reducing Astra’s output while preserving valuable grammar and expression coverage offers the largest potential saving. New benchmark runs report per-model token counts and estimated credits with the reported cache discount.

## Repeat

Run `python3 scripts/benchmark_article.py local luna terra sol astra selective` from the project root. Add `codex split` to include the older modes. Each mode except local uses your Codex account. Each mode runs in sequence on a private copy of the same database. The script clears queue records and analysis receipts from the copies and prints JSON results. Current results depend on your library, model availability and dictionary snapshot. Run `python3 scripts/benchmark_article.py local` to avoid model calls.
