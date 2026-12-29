# Mexican Spanish import comparison

For the current defaults and subsequent results, see the [static function comparison](functions.md).

Base omits local grammar titles from the first compact model request. It keeps them for deciding which sentences need targeted Astra review and for telling Astra what Base has already covered. The default prompt asks for contextual additions. The expanded prompt in this earlier experiment requested broader coverage of nested phrases and grammar.

## Results with Luna

Each row combines three fresh gpt-6-luna imports of articles 1, 7 and 12. Each run began with a separate copy of the same 9,168-entry library and dictionary. We cleared import history and analysis receipts in the copies. Every row used three model requests, zero MCP calls and zero web searches. No cached input was reported. Credits are Base estimates.

| Variant | Input | Output | Total tokens | Credits | Seconds | Expressions | Grammar |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Previous importer | 33,850 | 10,778 | 44,628 | 0.21935 | 203.68 | 253 | 189 |
| Short prompt alone | 31,983 | 7,120 | 39,103 | 0.16896 | 137.41 | 205 | 106 |
| Expanded prompt alone | 31,964 | 12,322 | 44,286 | 0.23394 | 230.72 | 331 | 230 |
| Short prompt with local improvements | 32,018 | 7,163 | 39,181 | 0.16958 | 137.94 | 222 | 121 |

The first three rows isolate prompt changes. The last row reduced tokens by 12.2% and estimated credits by 22.7% relative to the previous importer. Most savings came from shorter output. Each variant was run once per article, so these differences include model variability.

| Article | Previous tokens | Updated tokens | Defined vocabulary | Updated checks |
| --- | ---: | ---: | ---: | --- |
| 1 | 17,357 | 14,002 | 384/384 | 70/70 original and 58/58 reviewed grammar |
| 7 | 14,386 | 12,619 | 285/285 | 4/4 spot checks |
| 12 | 12,885 | 12,560 | 300/300 | 3/3 spot checks |

All variants filled the 969 linked vocabulary entries and translated 53 distinct sentence entries across 55 source positions. Two positions repeat sentences. The counts sum per-article totals. They can count a shared word once per article. A nonempty meaning does not establish translation accuracy.

**The shorter prompt still leaves gaps.** It initially missed *sin injerencias externas* as a separate expression, as did the previous importer. The compact glossary now requests both the full *sin + noun + adjective* sequence and its nested noun phrase. The fresh run passed that check. Some useful phrases in the previous response, including *pérdida de especies* and *tiendas de mascotas*, were absent from the new breakdowns. Some missing grammar titles, such as *a largo plazo*, were still covered as expressions.

After that measurement we added local rules for *al + infinitivo*, *consistir en + infinitivo*, *contribuir a + sustantivo* and *contar con + cantidad*. Offline replay of the last row raised the grammar count from 121 to 125 and retained all scored examples with no additional calls. A useful next test would independently score a sample of omitted expressions and clauses on new articles before comparing models again.

## Local checks across 15 articles

All 394 source positions were processed locally with zero model calls. The total number of grammar entries linked across articles rose from 386 to 481. Defined expressions rose from 368 to 391. Local vocabulary coverage changed only slightly, from 2,814/5,859 to 2,822/5,862. A local run still leaves substantial vocabulary and translation work for the model.

| Checklist | Previous | First revision | Current |
| --- | ---: | ---: | ---: |
| Article 1 original checks, including translations | 45/70 | 45/70 | 45/70 |
| Article 1 reviewed grammar | 58/58 | 58/58 | 58/58 |
| Articles 2–9 and 12 | 7/26 | 25/26 | 26/26 |
| Articles 10, 11, 13, 14 and 15 | 5/15 | 12/15 | 15/15 |

The five articles in the last row were set aside while developing the first revision. We wrote the spot checks after freezing those rules and before examining the results. The 12/15 score is the generalization check. The final column includes fixes informed by the misses, so it measures regression coverage. We corrected the checklist to use the existing specific title for *para que + presente de subjuntivo* and the contracted surface form *frente al*, then rescored the snapshots consistently.

The [checks](../scripts/article_quality.py) test specific links within source sentences, including negative cases. For example, *bajo custodia* must not lead to the adjective “low.” We also distinguish *ingreso ilegal* from income and *en poder de agentes* from political power. The samples are small and concentrated in news articles. The library already contained some of the material. These numbers cannot estimate overall accuracy on new prose.

## Review and library maintenance

The [44-candidate review](grammar-followup.csv) maps 23 candidates to 20 local patterns, sometimes with a narrower interpretation. The remaining 21 require context such as the referent of *su*, the intended speaker or a headline boundary. The article numbers show where a local pattern title was linked. They do not certify every use. Place plus year and reflexive *prepararse para* have separate positive and negative test sentences.

The live library had eight expressions with overlapping stored links. The detail view now chooses an exact covering sequence with the fewest components and keeps alternative phrases navigable. Ambiguous repeated spans are left for review. The audit reports resolved cases separately.

The live repair separated the noun *sureste* from the directional modifier in *costa sureste*. It also moved the example about childhood to the sentence-specific note for *ser + sustantivo sin artículo*. The audit still flags three differences with esMorph. It lists only a noun for *sureste* and only adjectives for *indagatoria* and *indagatorias*. We retained the reviewed uses and kept the differences visible. The ambiguous spelling count includes valid pairs of distinct senses.

## Reproducing the comparison

Run from the project root with the corresponding local article files. The first two commands use no model. The third sends one article to the signed-in Codex account. The fourth replays its saved response offline. Choose a fresh save directory for each run.

```sh
python3 -B scripts/benchmark_article.py --all-articles --save data/benchmarks/new-local local
python3 -B scripts/benchmark_article.py --article article_7.md local
python3 -B scripts/benchmark_article.py --article article_7.md --save data/benchmarks/new-luna luna
python3 -B scripts/benchmark_article.py --article article_7.md --replay data/benchmarks/new-luna luna
```

With `--all-articles`, save and replay directories have a subdirectory per article. Unknown articles receive usage and coverage counts without a checklist. Set `BASE_DB` to compare against a fixed snapshot. The private captures under `data/benchmarks/corpus` include source text and should stay out of version control. The measured variants are `old`, `reduced`, `balanced` and `final`. The latest local and offline runs are `checked` and `replay-final`.
