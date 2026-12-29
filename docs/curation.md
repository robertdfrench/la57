# Curating Mexican Spanish in Base

Open **Library filters** under the search field. The default list groups word forms and verb conjugations, and hides predictable quantities. Direct links, source sentences and breakdowns keep the original IDs. Filter by minimum learning value in either language. Use **Reset filters** to restore the defaults. The sidebar total includes English prompts and reflects the current filters.

## Editing an entry

1. Search for a word or phrase. For example, searching *iniciativas* opens *iniciativa* with its plural highlighted. Clickable forms have database entries. Muted forms come from the esMorph paradigm and have no saved occurrence.
2. Open **Learning value** to see the shared corpus statistics and the source of the value. Click **Edit** for the headword or the selected form.
3. Check the meaning and the original examples. A correction replaces the English reverse prompts for this entry from the revised gloss. The original dictionary source remains credited. Add editorial notes or a reviewer name as needed. Reviewer names are self-reported.
4. For expressions and grammar, enter any individual ratings you want to override. Leave a field blank to use the automatic rating when available. Asterisks mark overrides.
5. Under **Relationships**, assign a different word headword by ID, use zero for an independent sense or clear the field for automatic grouping. For two duplicates, merge the duplicate into a same-kind independent entry. This creates a reversible redirect. Both IDs, histories and original source links remain. Clear the merge field on the duplicate to undo. Resolve dependent forms first.
6. For an expression, supply a reusable pattern such as *desde + fecha*. **Same construction** links other expressions with the same pattern. A model suggestion can be reviewed and copied into this field.

Changes use the revision from the original edit form. If another editor saved first, reload before editing. Edit history records UTC timestamps, the supplied name and previous and current values. The server continues to listen on localhost. The shared library has no user accounts or learner records. Repaso stores practice results separately.

## What the numbers mean

Ordinary words and verbs count as **100/100** because inclusion in the library already signals that they should be learned. This applies to imported and manually added vocabulary. These entries require no individual ratings or model calls. Predictable numeric and date instances retain separate local estimates.

For **expressions**, ask one question. If you know the ordinary meanings of the words and basic grammar, how hard is it to infer the intended meaning by reading those words in order? Rate `nonobvious` from 0 (fully predictable, such as *desde 2002*) to 100 (opaque). *Me caes bien* scores high because the words alone give little indication that it means “I like you.” Ignore length, frequency and the difficulty of the individual words.

For **grammar**, learning value is the rounded weighted mean of reusability (30%), non-obviousness (25%), production value (20%), estimated general frequency (15%) and grammatical value (10%). Grammar needs all five ratings.

The [scoring rules](../src/schema.sql) use editorial overrides first, then a validated model estimate, then [local estimates](../src/learning/mod.rs) for a short phrase list and predictable constructions. Other items remain **Unscored** until an assessment or edit supplies the required ratings. Existing five-part expression assessments retain their original values. Only the non-obviousness rating contributes to the current score.

General frequency remains an estimate. [El Colegio de México’s CELL repository](https://repositorio-cell.colmex.mx/) offers Mexican Spanish corpora and genre dispersion statistics. It is a candidate for an independent frequency source. Base does not bundle those data. A bulk source, reuse terms and a way to align its lemmas and senses with Base still need verification.

**Shared corpus counts** come from stored sentence, expression and grammar links. Repeated sentence positions in documents count toward occurrences. A standalone sentence counts once if it has no document parent. Distinct sentence and document counts use distinct IDs. Headwords include their observed forms. The denominator for occurrences per million is whitespace-separated tokens containing letters or numbers. Direct constituent counts use ordered part links. Grammar counts represent linked uses. Overlapping analyses, missing links and segmentation can affect counts. These are corpus estimates, independent of the general frequency rating.

**Predictable constructions** include numeric literals, common compound cardinals and ordinals, dates, times, currency, percentages, measurements and some temporal patterns. Recognition is conservative and covers common formats. Basic number words remain visible. Digit strings can expand into Spanish number words. The compact importer skips glossary requests when a local gloss is available. The full sentence still goes to the translation function. Existing numeric entries are classified in place. New imports can also create nested expression links. Historical documents are not rewritten.

## Assessment queue

Ordinary imports require no extra calls for learning value. Use **Assess value with Sol** on an expression or grammar item. Expressions also offer **Suggest pattern with Sol**. These actions send entry text and meaning through the signed-in Codex CLI, with web and MCP disabled. Batching several entries through MCP or the API reduces repeated prompt overhead. Jobs run on a separate worker in the web daemon, with up to 100 entries per call. The queue recovers interrupted work and shows failures for retry. It caches validated answers by entry, function, version and input. A changed meaning invalidates the active machine score. Overrides stay in place.

To opt in to additional metered calls after compact imports, start with `BASE_ASSESS_NEW=1 make restart`. This queues new independent expressions outside the local phrase list. Grammar assessments are always on demand. Known numeric instances, local imports and old entries are skipped. Use `make restart` without the variable to turn automatic submission off. Previously queued jobs can still complete.

The [expression prompt](../functions/expression-value.prompt.txt) requests [one rating per ID](../functions/expression-value.schema.json). The [grammar prompt](../functions/grammar-value.prompt.txt) requests [five ratings per ID](../functions/grammar-value.schema.json). [Expression patterns](../functions/expression-pattern.schema.json) have a separate schema. Inspect one with `target/debug/base schema expression-value`. A standalone experiment takes up to 200 triples of ID, Spanish text and English gloss and prints JSON without writing the library.

```sh
printf '%s\n' '[[1,"así que","so"],[2,"desde 2002","since 2002"]]' |
  target/debug/base rate expression-value luna
```

## Tools and API

- MCP `search` accepts `{"kind":"expression","min_value":70,"show_forms":false,"show_instances":false}`. Positive thresholds skip unscored items. Omit the threshold to include them. HTTP supports the same parameters at `/api/search` and `/api/library`. Use `/api/english` for exact American English searches. Raw unfiltered search still exposes individual entries.
- MCP `get_entry` and HTTP `GET /api/entries/{id}` return statistics, applicable inflections and learning information including history and provenance. MCP `prerequisites` accepts `{"id":123}` and follows recursive graph relationships.
- MCP `review_entry` and HTTP `POST /api/review` accept a revision-checked patch. For example, `{"id":123,"revision":0,"reviewer":"Ana","overrides":{"nonobvious":90}}`. Omitted fields stay unchanged. Only expressions and grammar accept ratings. Supplying `overrides` replaces the manual ratings map. Expressions accept only `nonobvious`. Grammar keys are `reuse`, `nonobvious`, `production`, `frequency` and `grammar`. Other fields are `meaning`, `notes`, `canonical` (-1 for automatic), `merge_into` (0 to undo) and `pattern`.
- MCP `assess_entries` and HTTP `POST /api/assess` accept `{"task":"expression-value","ids":[123,456]}`. Use up to 200 IDs per request. Poll entry detail for state. The restricted import MCP server still exposes only search and entry detail.

## Historical expression experiment

These results used the previous five-factor scoring system. The provisional labels measure overall usefulness. To assess the new rubric independently, the team will need to label the examples for predictability alone.

The [200 provisional labels](expression-benchmark.csv) mix selected examples and a fixed random sample from this library. The assistant assigned the labels. They await independent team review. Scores below 40 count as low, 40–69 as medium and 70 or higher as high. We corrected a mislabeled *a través de* after the initial comparison. The original agreement counts for Luna, Terra, Sol and Astra were 101, 121, 152 and 152. The final local baseline includes the starter phrase list and two added common expressions, so the sample is exploratory.

| Approach | Exact matches | High rated low | Low rated high | Input | Output | Estimated credits |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Local | 110 | 4 | 0 | 0 | 0 | 0 |
| Luna | 101 | 1 | 0 | 10,108 | 2,450 | 0.05590 |
| Terra | 122 | 1 | 0 | 10,735 | 2,415 | 0.57025 |
| Sol | 153 | 0 | 2 | 12,226 | 2,415 | 1.21505 |
| Astra | 153 | 0 | 2 | 10,263 | 2,415 | 4.46760 |

Each model received the same 200 expressions and glosses in a single call. No source sentences or expected labels were sent. Sol and Astra both promoted *ya no estaba* and *se dieron* from low to high. Sol rated the fragment *sectores público* only 3. Its source continues *público, privado y social*. A curator could keep the example and distinguish it from *sector público*. This illustrates why an isolated phrase score is insufficient for exclusion.

Sol is the default for requested assessments because it matched Astra on this sample at lower estimated cost. The initial migration reused 195 exact Sol results in the current library. Five deterministic instances kept their local scores. New libraries do not ship these ratings.

Run `python3 -B scripts/benchmark_learning.py` against a library containing the sample to compare available non-obviousness ratings with the historical labels. The script reports unscored examples separately. Add `--results data/benchmarks/predictability --models luna terra sol astra` to compare models. Each uncached model incurs a metered call. The script checks the exact sample and glosses before reusing results.
