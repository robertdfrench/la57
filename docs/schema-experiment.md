# Import schema and prompt experiment

This experiment predates the [static question schemas](functions.md). The [keyed schema](schema.json) and [array schema](schema-array.json) are historical examples generated from *Acabo de pedir la cuenta. ¿Me trae dos cafés, por favor?* The library snapshot needed four definitions. A different library could produce a different schema for the same text.

## What we measured

Each variant used one fresh Luna call per article on articles 1, 3 and 10, starting from identical copies of a 9,168-entry library. The benchmarks disabled fallback, MCP and web tools. All 12 requests passed first-try validation. Each variant filled all 1,031 linked vocabulary entries across the three articles. We observed no failures in this small comparison, so it cannot establish a reduction in failure probability.

| Output and instructions | Input | Output | Total tokens | Estimated credits | Checks | Grammar | Expressions |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Array, original | 32,184 | 7,600 | 39,784 | 0.17546 | 133/134 | 143 | 233 |
| Array, focused questions | 32,197 | 8,237 | 40,434 | 0.18346 | 134/134 | 191 | 204 |
| IDs, original | 33,512 | 8,022 | 41,534 | 0.18406 | 133/134 | 175 | 201 |
| IDs, focused questions | 33,525 | 8,059 | 41,584 | 0.18455 | 134/134 | 189 | 185 |

The 134 checks comprise 70 original checks and 58 reviewed grammar checks on article 1, plus three spot checks each on articles 3 and 10. Both original-prompt variants missed *romper relaciones diplomáticas* as a separate expression. The focused variants found it. Counts sum per-article totals and measure coverage, not linguistic correctness. All variants used a single combined request per article. Some trials ran concurrently, so elapsed time is unsuitable for ranking them.

The focused prompt asks what the exact fragment says, which sense fits each glossary key, which phrases need their own meaning, and what context explains about a pronoun, omitted subject, clause or mood. This produced more grammar and fewer defined expressions in both comparisons. The importer at that point used these questions with sentence IDs. It cost 4.5% more tokens than the original array and prompt. The focused array was cheaper and passed the same content checks. We chose IDs for explicit mapping and the ability to isolate missing glossary definitions.

Each distinct sentence has a required key such as `s01`. Base reconstructs source order by key, even if the response arrives in a different order. The schema requires nonempty strings. Base also rejects whitespace-only meanings, wrong or missing IDs, and invalid glossary repairs. IDs cannot ensure the model attached the right translation to the right sentence.

## Recovery and line breaks

In a separate test, we reconstructed an accepted Luna answer for article 3 and replaced the glossary definition of *cargo* with whitespace. Terra received one key and its source sentence. It supplied “office” while Base retained the 17 translations. The comparison used a fresh full Terra call on that same article and snapshot.

| Terra work | Input | Output | Total tokens | Estimated credits |
| --- | ---: | ---: | ---: | ---: |
| Repeat full batch | 10,333 | 1,914 | 12,247 | 0.49758 |
| Repair one definition | 7,826 | 15 | 7,841 | 0.19753 |

The repair saved 36.0% of Terra tokens and 60.3% of estimated credits in this example. The initial Luna answer was replayed, so its usage is excluded from both rows. The repair still has substantial input overhead. A missing translation or an uncertain sentence mapping triggers a complete batch retry.

All four variants saw the same source segmentation. In article 10 the line break in *Responsabilidad Profesional* split the office name, and three variants repeated part of its translation. As a separate follow-up, Base now treats a single line break between capitalized words after a line of at least 55 characters as a possible wrapped name. It keeps the original quotation bytes. This heuristic can join unrelated capitalized words. No existing documents were rewritten.

Two additional Luna imports with IDs and focused questions kept both *Peña Nieto* in article 3 and *Responsabilidad Profesional* in article 10 together. Article 3 used 11,483 tokens for 16 positions, and article 10 used 15,391 for 25. Both passed their three checks. All 15 articles were also rechecked locally. The original article retained 45/70 local checks and 58/58 reviewed grammar checks, and articles 2–15 retained 41/41 spot checks.

## Historical results

The old schema and prompt switches were retired when the importer moved to fixed function files. See [current benchmark instructions](functions.md#measurements). Original measurements and captured schemas are under the private, Git-ignored `data/benchmarks/schema-trial` directory. The four main folders are `baseline`, `focus`, `key` and `key-focus`. The follow-ups are `key-terra`, `repair`, `key-focus-wrap` and `local`.
