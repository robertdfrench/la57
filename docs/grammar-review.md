# Grammar review and local import checks

**Base now recognizes 37 additional patterns locally.** In [article_1.md](../article_1.md), these account for 58 reviewed sentence and rule combinations. The local pass linked all 58 after the change. Luna remains the default for translations, missing meanings and additional analysis.

See the [follow-up comparison](corpus-benchmark.md) for the 44 remaining candidates and the [function files](functions.md) for the current compact prompts. The figures below describe the earlier experiment.

## What we reviewed

The [review sheet](grammar-review.csv) lists all 158 distinct titles submitted by the four compact models in one comparison. Each model column gives the one-based sentence positions where it proposed the title. Blank cells mean the model did not propose that spelling. The exact_local column checks for the same title and position in the original local run. An equivalent title can have a different spelling.

| Decision | Titles | Treatment |
| --- | ---: | --- |
| local | 37 | Added local patterns with word, part of speech, morphology or adjacency checks |
| review | 44 | Retain as candidates where clause boundaries, context or speaker intention matter |
| alias | 34 | Group related variants in the review and register only reliable equivalents as database aliases |
| lexical | 24 | Prefer a definition or collocation for the example |
| existing | 13 | Existing local patterns already cover the teaching point |
| reject | 6 | Insufficient evidence or misleading analysis of this example |

For example, *cualquier intervención* illustrates shortening before a singular noun. *Agradecer algo a alguien* and *agradecer a alguien algo* share argument roles. The singular *debe* after *América Latina y el Caribe* requires a contextual judgment about how the writer viewed the two regions. Guessing that intent from number alone would risk teaching incorrect agreement.

Decisions describe this review. They do not automatically delete, merge or block future model output. The [new recognizers](../src/import/grammar/reviewed.rs) run on future imports. The audit preserved the user's previous sentence links. A same-mode cache hit reuses the saved graph.

## Results on the same 9,168-entry snapshot

Each initial run started on a private copy of the original library with queue and reuse records cleared. Each model made one request with web and MCP tools disabled. After changing the local logic, we replayed the original sentence annotations without model calls. The two grammar columns count distinct linked entries. The two check columns count the 58 added sentence-level checks. The initial run's input and output tokens are included in the total.

| Mode | Initial tokens | Initial grammar | Replay grammar | Initial checks | Replay checks |
| --- | ---: | ---: | ---: | ---: | ---: |
| Local | 0 | 26 | 63 | 0 | 58 |
| Luna | 15,266 | 32 | 67 | 1 | 58 |
| Terra | 17,129 | 70 | 89 | 26 | 58 |
| Sol | 20,465 | 90 | 97 | 28 | 58 |
| Astra | 19,738 | 115 | 122 | 46 | 58 |

We selected these examples from the same article used to develop the rules. This is a regression check. It favors rules already implemented and cannot establish general accuracy or rank the models on unseen texts. The Rust tests also pair new examples with near misses such as *Trabajamos aquí* and *Estamos aquí*. Base checks that the -amos form is actually attested in both the present and preterite.

All four model runs retained meanings for 384 of 384 vocabulary entries. The original 70 checks stayed unchanged on replay. Luna and Terra scored 69 and missed *sin injerencias externas* as a standalone phrase. Sol and Astra scored 70. The second checklist is reported separately as `reviewed_grammar`.

### Fresh Luna request

The next Luna request used 12,551 input and 4,656 output tokens, totaling 17,207. The earlier request used 11,938 input and 3,328 output tokens. The fresh request used 1,941 more tokens overall. More local grammar was included in the prompt, and Luna also supplied a longer response. Treat individual token totals as observations. The new rules improve predictable local coverage. This experiment does not demonstrate token savings.

The fresh response passed 58/58 added checks and 69/70 original checks. It linked 127 grammar entries before the extra alias review. Replaying it with the final aliases linked 113 with the same scores. This illustrates why counting titles alone overstates coverage.

## Repeating the comparison

Run these commands from the project root. The first uses the signed-in Codex account for four model imports. Use a fresh output directory for each experiment.

```sh
python3 -B scripts/benchmark_article.py --save data/benchmarks/new-run local luna terra sol astra
python3 -B scripts/compare_grammar.py data/benchmarks/new-run > data/benchmarks/titles.csv
python3 -B scripts/benchmark_article.py --replay data/benchmarks/new-run --save data/benchmarks/new-replay local luna terra sol astra
```

The saved files contain the source sentences, validated per-sentence model annotations, linked grammar and metrics. Store them privately. Multi-pass annotations are merged by the importer before capture. Replay checks the article hash and provider and restores the original batches in the temporary database. A missing or incompatible batch cannot start Codex. Use the same library and dictionary snapshot to isolate changes to the importer.

The original comparisons are saved locally in `data/benchmarks/grammar-1` and `grammar-reviewed`. The fresh Luna response and its replay are in `grammar-2` and `grammar-reviewed-2`. The benchmark directories are excluded from Git.
