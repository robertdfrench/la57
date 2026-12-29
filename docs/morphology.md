# Local analysis and model selection

The [article benchmark](article-benchmark.md) tracks the current importer. The restaurant trials below informed its design.

## Restaurant import

> Buenos días, disculpe. ¿De casualidad están contratando meseros en este restaurante? Tengo dos años de experiencia en una fonda y sé atender a los clientes. Puedo trabajar los fines de semana y también en el turno de la tarde. ¿Le puedo dejar mi solicitud de empleo al encargado?

Each test used a fresh copy of the same library and the same compact prompt format. Each made one GPT-6.3 Astra request, zero MCP calls and zero web searches. Time includes submitting the job and polling for completion every 50 ms. These are individual runs, so the timing difference is preliminary.

| Lookup | Requested meanings | Input tokens | Output tokens | Total tokens | Seconds | New expressions | Distinct linked grammar entries |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Starter glossary and library | 31 | 9,399 | 1,484 | 10,883 | 32.57 | 20 | 30 |
| Also using Wiktionary | 26 | 9,716 | 1,061 | 10,777 | 24.96 | 15 | 22 |

The dictionary covered *casualidad*, *mesero*, *restaurante* and two requests for *poder*. The starter glossary already supplied *poder* when saving, so three entries received new dictionary definitions. For *turno* and *solicitud*, Astra chose *shift* and *application* in context. Local-only imports took about 0.17 seconds in both runs.

The hints cost 317 input tokens. Total usage fell by only 106 tokens. The second run returned fewer expressions and grammar entries. Both preserved *solicitud de empleo*, *turno de la tarde*, *saber + infinitivo* and *poder + infinitivo*. Both also linked two labels for the progressive construction. Count distinct concepts against a hand-checked list before treating either result as more complete.

## Inspect what esMorph sees

```sh
cargo run --example morphology -- "Ella la vio en la casa. Dámelo. Vi dos casitas. Ayer tiktokeamos."
cargo run --example morphology -- "Disculpe. Sé atender a los clientes. Ojalá que hagas la tarea."
cargo run --example morphology -- --audit data/base.sqlite data/dictionary.sqlite
```

The first two commands show original tokens, expanded words, lemmas, parts of speech, grammatical features, analysis sources, diminutive bases and alternative lemmas. The audit opens both files read-only. It compares verb spellings with their exact infinitives, then checks each slot against all dictionary analyses in esMorph.

| Example | Current behavior |
| --- | --- |
| *la vio* and *la casa* | Separate the direct object pronoun “her/it” from the article “the”. |
| *Dámelo* and *al* | Keep the written word and link its components. |
| *casitas* | Link *casitas → casita → casa*. |
| *sé atender* and *puedo trabajar* | Link reusable *saber* and *poder* constructions locally. |
| *Ojalá que hagas* | Recognize the subjunctive construction from the local tags. |
| *tiktokeamos* | Flag the inferred lemma and withhold automatic conjugation. |

### Conjugation check

The sample library had 144 verbs. Of 5,799 single-word form and infinitive pairs, esMorph matched 5,799 and the filtered Wiktionary form index matched 5,759. The spelling comparison skipped 576 multiword entries. The feature check covered all 7,920 slots, including negative commands after removing *no* and checking the present subjunctive. Each had at least one compatible reading. The two imperfect subjunctive endings share a feature bundle.

This measures agreement. The sources share Wiktionary data, and even a valid form can be wrong in a particular sentence. Keep [ablaut generation](../src/verbs.rs) local. For disagreements, check a reviewed override or attested form first. Ask Astra to review unresolved cases such as defective verbs before changing a table. Keep guesses out of the verification count.

## Division of work

The earlier compact restaurant trials took a median of 9.8 seconds on Luna and 30.0 seconds on Astra. Luna translated all five sentences but omitted all 31 requested glosses in one of three trials. Median linked grammar counts were 3 for Luna and 27 for Astra. Those trials preceded the new dictionary.

| Component | Responsibility | Check |
| --- | --- | --- |
| Local code | Segmentation, morphology, dictionary lookup, conjugation, known grammar patterns and database writes | Check exact spellings, part of speech, required IDs and missing definitions. |
| Luna | Default compact translation, missing glosses, collocations and extra grammar | Validate all required keys and sentence counts. |
| Terra and Sol | More extensive grammar and expression analysis using the same compact request | Compare useful additional concepts and estimated credits. |
| Astra | Optional compact pass, targeted review or full joint analysis | Check the value of added grammar against the extra token cost. |

The [article comparison](article-benchmark.md) includes both joint strategies. The full split can use web and Base lookups in its Astra pass. Targeted review sends only flagged sentences and the rules and phrases already covered. It preserves the first pass and adds to it. Luna imports now retry a failed batch with Terra, Sol and then Astra until a response passes validation. The benchmark script disables that fallback to keep model comparisons separate.

## Local work and remaining limits

Base now checks every generated slot with the same feature matcher as the offline audit. A one-time migration checks existing slots. The verb page marks disagreements and preserves the original spellings. Both sources use some of the same data. Agreement alone cannot establish correct usage for defective verbs.

Grammar aliases share an ID across future imports, with a separate usage note for each parent. Existing duplicate IDs and their links are preserved. Local rules cover personal *a*, polite commands, some uses of *se*, conditional clauses, agreement and several types of subordination. Nearby vocabulary distinguishes readings of *banco*, *partido*, *tiempo*, *turno*, *derecho* and *pueblo*. These rules can miss unusual wording or choose an incorrect sense.

The [grammar review](grammar-review.md) classifies 158 model titles and tracks the 37 extra patterns now detected locally. The [follow-up review](grammar-followup.csv) covers the remaining 44 titles. Twenty-three have local checks for at least some uses. The other 21 need contextual judgment. The [corpus comparison](corpus-benchmark.md) discusses coverage and limitations. The [audit and repair commands](../README.md#library-audit-and-repair) support reviewed gloss and word-label corrections. The web interface flags unverified conjugations for inspection.
