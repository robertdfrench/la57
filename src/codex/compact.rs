// Each function has a fixed output contract. The list of required IDs and
// terms belongs to the input and is validated locally after each response.
use super::*;

#[cfg(test)]
mod tests;
use import::Term;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Question {
    Translation,
    Vocabulary,
    Expressions,
    Grammar,
    Import,
}
use Question::*;

const PARTS: [Question; 4] = [Translation, Vocabulary, Expressions, Grammar];
const PREAMBLE: &str = include_str!("../../functions/instructions.txt");

impl Question {
    pub(crate) fn named(name: &str) -> Result<Self> {
        match name {
            "translation" => Ok(Translation),
            "vocabulary" => Ok(Vocabulary),
            "expressions" => Ok(Expressions),
            "grammar" => Ok(Grammar),
            "import" => Ok(Import),
            _ => anyhow::bail!("Choose translation, vocabulary, expressions, grammar or import"),
        }
    }

    fn stage(self) -> &'static str {
        match self {
            Translation => " · translation",
            Vocabulary => " · vocabulary",
            Expressions => " · expressions",
            Grammar => " · grammar",
            Import => " · combined import",
        }
    }

    pub(crate) fn schema(self) -> Value {
        let source = match self {
            Translation => include_str!("../../functions/translation.schema.json"),
            Vocabulary => include_str!("../../functions/vocabulary.schema.json"),
            Expressions => include_str!("../../functions/expressions.schema.json"),
            Grammar => include_str!("../../functions/grammar.schema.json"),
            Import => include_str!("../../functions/import.schema.json"),
        };
        serde_json::from_str(source).expect("invalid bundled function schema")
    }

    fn instructions(self) -> String {
        match self {
            Translation => include_str!("../../functions/translation.prompt.txt").into(),
            Vocabulary => include_str!("../../functions/vocabulary.prompt.txt").into(),
            Expressions => include_str!("../../functions/expressions.prompt.txt").into(),
            Grammar => include_str!("../../functions/grammar.prompt.txt").into(),
            Import => PARTS.iter().map(|q| q.instructions()).collect(),
        }
    }
}

fn wanted(row: &Value) -> impl Iterator<Item = &str> {
    row["needs_meaning"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

pub(super) fn id(i: usize) -> String {
    format!("s{:02}", i + 1)
}

type Pair = [String; 2];
#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Group {
    id: String,
    items: Vec<Pair>,
}

#[derive(Default)]
struct Answers {
    translations: Vec<String>,
    definitions: BTreeMap<String, String>,
    overrides: BTreeMap<(String, String), String>,
    expressions: Vec<Vec<Pair>>,
    grammar: Vec<Vec<Pair>>,
}

fn valid(s: &str) -> bool {
    !s.trim().is_empty()
}

fn source_phrase(source: &str, phrase: &str) -> bool {
    let key = crate::db::normalize(phrase);
    let edge = |c: char| !c.is_alphanumeric();
    key.contains(' ')
        && source.trim_matches(edge) != key.trim_matches(edge)
        && source.match_indices(&key).any(|(start, _)| {
            source[..start].chars().next_back().is_none_or(edge)
                && source[start + key.len()..].chars().next().is_none_or(edge)
        })
}

pub(super) fn ordered<T>(
    values: impl IntoIterator<Item = (String, T)>,
    count: usize,
) -> Result<Vec<T>> {
    let mut by_id = BTreeMap::new();
    for (key, value) in values {
        ensure!(by_id.insert(key, value).is_none(), "Duplicate sentence ID");
    }
    ensure!(by_id.len() == count, "Wrong sentence count");
    (0..count)
        .map(|i| {
            by_id
                .remove(&id(i))
                .with_context(|| format!("Missing sentence {}", id(i)))
        })
        .collect()
}

struct Request {
    prompt: String,
    lines: Vec<String>,
}

impl Answers {
    fn request(&self, q: Question, rows: &[Value]) -> Request {
        let mut seen = BTreeSet::new();
        let mut data = vec![];
        for (i, r) in rows.iter().enumerate() {
            let mut item = json!({"id":id(i),"text":r["text"]});
            if matches!(q, Vocabulary | Import) {
                let keys = wanted(r)
                    .filter(|k| !self.definitions.contains_key(*k))
                    .collect::<Vec<_>>();
                if q == Vocabulary && keys.is_empty() {
                    continue;
                }
                let unique = keys
                    .into_iter()
                    .filter(|k| seen.insert(*k))
                    .collect::<Vec<_>>();
                if !unique.is_empty() {
                    item["need"] = json!(unique);
                }
                if r["verbs"].as_object().is_some_and(|m| !m.is_empty()) {
                    item["verbs"] = r["verbs"].clone();
                }
            }
            if matches!(q, Expressions | Import) {
                let mut known = r["known_expressions"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                if q == Expressions {
                    known.extend(wanted(r).filter(|w| w.contains(' ')).map(Value::from));
                }
                if !known.is_empty() {
                    item["known"] = json!(known);
                }
            }
            data.push(item);
        }
        Request {
            lines: data
                .iter()
                .map(|row| row["text"].as_str().unwrap_or_default().to_owned())
                .collect(),
            prompt: format!("{PREAMBLE}{}Input: {}", q.instructions(), json!(data)),
        }
    }

    fn add(&mut self, q: Question, output: &Value, rows: &[Value]) -> Result<()> {
        match q {
            Translation => {
                let pairs: Vec<Pair> = serde_json::from_value(output["translations"].clone())?;
                ensure!(pairs.iter().all(|[_, m]| valid(m)), "Missing translation");
                self.translations = ordered(pairs.into_iter().map(|[i, m]| (i, m)), rows.len())?;
            }
            Vocabulary => {
                let expected = rows
                    .iter()
                    .flat_map(wanted)
                    .filter(|k| !self.definitions.contains_key(*k))
                    .collect::<BTreeSet<_>>();
                let pairs: Vec<Pair> = serde_json::from_value(output["definitions"].clone())?;
                let senses: Vec<[String; 3]> = serde_json::from_value(output["overrides"].clone())?;
                // Only accept requested definitions. An unsolicited extra
                // cannot replace a stored gloss or invalidate unrelated work.
                let mut defs = BTreeMap::new();
                let mut ignored = 0;
                for [key, meaning] in pairs {
                    let key = crate::db::normalize(&key);
                    if !expected.contains(key.as_str()) {
                        ignored += 1;
                        continue;
                    }
                    // Conflicting duplicate answers need a fresh definition.
                    defs.entry(key)
                        .and_modify(|old: &mut String| {
                            if *old != meaning {
                                old.clear();
                            }
                        })
                        .or_insert(meaning);
                }
                defs.retain(|_, m| valid(m));
                let mut overrides = BTreeMap::new();
                for [sid, key, meaning] in senses {
                    let key = crate::db::normalize(&key);
                    if !valid(&meaning)
                        || !defs.contains_key(&key)
                        || !rows
                            .iter()
                            .enumerate()
                            .any(|(i, r)| id(i) == sid && wanted(r).any(|w| w == key))
                    {
                        ignored += 1;
                        continue;
                    }
                    overrides
                        .entry((sid, key))
                        .and_modify(|old: &mut String| {
                            if *old != meaning {
                                old.clear();
                            }
                        })
                        .or_insert(meaning);
                }
                overrides.retain(|_, m| valid(m));
                if ignored > 0 {
                    activity!(
                        "Vocabulary · discarded {ignored} unsolicited or invalid suggestions"
                    );
                }
                let missing = expected.len() - defs.len();
                self.overrides.extend(overrides);
                self.definitions.extend(defs);
                ensure!(missing == 0, "Missing {missing} vocabulary definitions");
            }
            Expressions | Grammar => {
                let name = if q == Expressions {
                    "expressions"
                } else {
                    "grammar"
                };
                let groups: Vec<Group> = serde_json::from_value(output[name].clone())?;
                let mut items = ordered(groups.into_iter().map(|g| (g.id, g.items)), rows.len())?;
                for (group, row) in items.iter_mut().zip(rows) {
                    ensure!(
                        group.iter().all(|[k, m]| valid(k) && valid(m)),
                        "Empty {name} entry"
                    );
                    if q == Expressions {
                        // A paraphrase cannot be linked back to a contiguous source span.
                        let source = crate::db::normalize(row["text"].as_str().unwrap_or_default());
                        group.retain(|[text, _]| source_phrase(&source, text));
                    }
                }
                if q == Expressions {
                    self.expressions = items;
                } else {
                    self.grammar = items;
                }
            }
            Import => unreachable!("the combined response is validated by function"),
        }
        Ok(())
    }

    fn output(&self, question: Question) -> Value {
        let mut answer = json!({});
        if matches!(question, Translation | Import) {
            answer["translations"] = json!(
                self.translations
                    .iter()
                    .enumerate()
                    .map(|(i, m)| (id(i), m))
                    .collect::<Vec<_>>()
            );
        }
        if matches!(question, Vocabulary | Import) {
            answer["definitions"] = json!(self.definitions.iter().collect::<Vec<_>>());
            answer["overrides"] = json!(
                self.overrides
                    .iter()
                    .map(|((sid, k), m)| (sid, k, m))
                    .collect::<Vec<_>>()
            );
        }
        for (q, name, groups) in [
            (Expressions, "expressions", &self.expressions),
            (Grammar, "grammar", &self.grammar),
        ] {
            if question == q || question == Import {
                answer[name] = json!(
                    groups
                        .iter()
                        .enumerate()
                        .map(|(i, items)| json!({"id":id(i),"items":items}))
                        .collect::<Vec<_>>()
                );
            }
        }
        answer
    }

    fn finish(self, rows: &[Value]) -> Vec<Annotations> {
        let term = |[text, meaning]: Pair| Term {
            text,
            meaning,
            note: String::new(),
        };
        self.translations
            .into_iter()
            .zip(self.expressions)
            .zip(self.grammar)
            .enumerate()
            .map(|(i, ((meaning, phrases), rules))| {
                let requested = wanted(&rows[i]).collect::<BTreeSet<_>>();
                let mut terms = phrases
                    .into_iter()
                    .filter(|[text, _]| !requested.contains(crate::db::normalize(text).as_str()))
                    .map(term)
                    .collect::<Vec<_>>();
                for key in requested {
                    let gloss = self
                        .overrides
                        .get(&(id(i), key.into()))
                        .unwrap_or(&self.definitions[key]);
                    terms.push(Term {
                        text: key.into(),
                        meaning: gloss.trim().into(),
                        note: String::new(),
                    });
                }
                Annotations {
                    meaning,
                    terms,
                    grammar: rules.into_iter().map(term).collect(),
                }
            })
            .collect()
    }
}

const LUNA: &str = "gpt-6-luna";
const TERRA: &str = "gpt-6.1-terra";
const SOL: &str = "gpt-6.2-sol";
const ASTRA: &str = "gpt-6.3-astra";

fn model_order(route: &str, fallback: bool) -> Result<&'static [&'static str]> {
    match route {
        "luna" | "selective" if fallback => Ok(&[LUNA, TERRA, SOL, ASTRA]),
        "luna" | "selective" => Ok(&[LUNA]),
        "terra" => Ok(&[TERRA]),
        "sol" => Ok(&[SOL]),
        "astra" => Ok(&[ASTRA]),
        _ => anyhow::bail!("Unknown compact model"),
    }
}

async fn collect<F: Future<Output = Result<String>>>(
    batch: &Batch,
    rows: &[Value],
    models: &[&'static str],
    question: Question,
    separate: bool,
    mut run: impl FnMut(Question, &'static str, Request) -> F,
) -> Result<Answers> {
    let mut answers = Answers::default();
    let mut pending = if question == Import {
        PARTS.to_vec()
    } else {
        vec![question]
    };
    pending.retain(|q| *q != Vocabulary || rows.iter().flat_map(wanted).next().is_some());
    if pending.is_empty() {
        return Ok(answers);
    }
    let task_count = pending.len();
    for (attempt, &model) in models.iter().enumerate() {
        let mut failed = Vec::new();
        let mut errors = Vec::new();
        let calls = if !separate
            && question == Import
            && pending.len() == task_count
            && answers.definitions.is_empty()
        {
            vec![Import]
        } else {
            pending.clone()
        };
        for q in calls {
            let stage = batch.stage(q.stage());
            activity!(
                "{stage} · attempt {}/{} · {model}",
                attempt + 1,
                models.len()
            );
            let parts = if q == Import {
                &pending[..]
            } else {
                std::slice::from_ref(&q)
            };
            let output = run(q, model, answers.request(q, rows))
                .await
                .and_then(|s| Ok(serde_json::from_str::<Value>(&s)?));
            match output {
                Err(e) => {
                    failed.extend_from_slice(parts);
                    errors.push(format!("{q:?}: {e}"));
                }
                Ok(output) => {
                    for &part in parts {
                        if let Err(e) = answers.add(part, &output, rows) {
                            failed.push(part);
                            errors.push(format!("{part:?}: {e}"));
                        } else {
                            activity!("{stage} · accepted {part:?} from {model}");
                        }
                    }
                }
            }
        }
        if failed.is_empty() {
            return Ok(answers);
        }
        let reason = errors.join(", ");
        let Some(next) = models.get(attempt + 1) else {
            anyhow::bail!(
                "{} failed. Last error from {model}: {reason}",
                models.join(" → ")
            );
        };
        activity!(
            "{batch} · {model} failed{} · retrying {failed:?} with {next}",
            trace::term(&reason)
        );
        pending = failed;
    }
    anyhow::bail!("No compact model configured")
}

async fn run_functions(
    db: &str,
    rows: &[Value],
    batch: &Batch,
    route: &str,
    q: Question,
    separate: bool,
) -> Result<Answers> {
    let fallback = env::var("BASE_MODEL_FALLBACK").as_deref() != Ok("0");
    let models = model_order(route, fallback)?;
    collect(batch, rows, models, q, separate, |part, model, request| {
        let stage = batch.stage(part.stage());
        async move {
            execute(
                db,
                &request.lines,
                &stage,
                Some(model),
                part.schema(),
                request.prompt,
                false,
            )
            .await
        }
    })
    .await
}

pub(super) async fn ask(
    db: &str,
    batch: UniqueBatch,
    trace: &Batch,
    q: Question,
    preview: bool,
) -> Result<Value> {
    let rows = batch.rows;
    if preview {
        let request = Answers::default().request(q, &rows);
        return Ok(json!({"schema": q.schema(), "prompt": request.prompt}));
    }
    Ok(run_functions(db, &rows, trace, "luna", q, false)
        .await?
        .output(q))
}

pub(super) async fn analyze(
    db: &str,
    lines: &[String],
    rows: &[Value],
    batch: &Batch,
    route: &str,
) -> Result<Vec<Annotations>> {
    let separate = env::var("BASE_COMPACT_CALLS").as_deref() == Ok("separate");
    let mut result = run_functions(db, rows, batch, route, Import, separate)
        .await?
        .finish(rows);
    if route == "selective" && batch.latest_model().as_deref() != Some(ASTRA) {
        let indices = review_indices(rows, &result);
        activity!(
            "{batch} · selected {} of {} unique sentences for Astra review",
            indices.len(),
            rows.len()
        );
        if !indices.is_empty() {
            let mut selected = Vec::new();
            let mut data = Vec::new();
            let mut texts = Vec::new();
            for &i in &indices {
                let row = &rows[i];
                let mut known = BTreeSet::new();
                for k in ["known_expressions", "local_grammar"] {
                    known.extend(
                        row[k]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str),
                    );
                }
                known.extend(result[i].grammar.iter().map(|g| g.text.as_str()));
                known.extend(
                    result[i]
                        .terms
                        .iter()
                        .filter(|t| t.text.contains(' '))
                        .map(|t| t.text.as_str()),
                );
                data.push(
                    json!({"text":lines[i],"covered":known,"uncertain":row["unverified_lemmas"]}),
                );
                selected.push(result[i].clone());
                texts.push(lines[i].clone());
            }
            let prompt = format!(
                "{}Input: {}",
                include_str!("../../functions/targeted-review.prompt.txt"),
                json!(data)
            );
            let answer = execute(
                db,
                &texts,
                &batch.stage(" · targeted review"),
                Some(ASTRA),
                review_schema(),
                prompt,
                false,
            )
            .await?;
            merge_review(&mut selected, &answer)?;
            for (i, value) in indices.into_iter().zip(selected) {
                result[i] = value;
            }
        }
    }
    Ok(result)
}

fn review_indices(rows: &[Value], result: &[Annotations]) -> Vec<usize> {
    rows.iter()
        .zip(result)
        .enumerate()
        .filter_map(|(i, (r, a))| {
            let complex = r["review"] == true;
            let uncovered = a.grammar.is_empty()
                && r["local_grammar"].is_null()
                && r["text"].as_str().unwrap_or("").split_whitespace().count() >= 12;
            (complex || uncovered).then_some(i)
        })
        .collect()
}
