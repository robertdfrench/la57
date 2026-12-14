use crate::course::{Exercise, FAMILY_SIZE, Mistake, normalized, practice_family};
use crate::review::save_state;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs::File,
    io::{self, BufRead, Write},
    path::Path,
};

#[derive(Deserialize, Serialize)]
pub struct ContextData {
    pub original: String,
    pub words: Vec<String>,
    pub exercises: Vec<Exercise>,
    pub needed: usize,
}

#[derive(Default, Deserialize, Serialize)]
pub struct Staged {
    pub mistakes: Vec<Mistake>,
    pub vocabulary: Vec<Exercise>,
}

pub fn read<T: serde::de::DeserializeOwned>(dir: &Path, name: &str) -> Result<T> {
    Ok(serde_json::from_reader(io::BufReader::new(File::open(
        dir.join(name),
    )?))?)
}

pub fn verb_targets_schema() -> Value {
    json!({"type":"array","items":{"type":"string"},"description":"Dictionary infinitives of verbs whose conjugated forms the learner must supply or choose, including final se for pronominal verbs. Return [] when the exercise tests something else."})
}

pub fn exercise_schema() -> Value {
    let texts = json!({"type":"array","items":{"type":"string"}});
    json!({"type":"object","properties":{"kind":{"type":"string","enum":["blank","multiple_choice"]},"instructions":{"type":"string","description":"Text-only directions and semantic hints. Never print a phonetic spelling, stressed syllables or an audio cue. Use an empty string if the question stands alone."},"prompt":{"type":"string","description":"Only the exercise sentence, passage, or question."},"english_cue":{"type":["string","null"],"description":"For a Spanish blank, the complete natural English translation with the blank filled. For multiple choice use null."},"target_verbs":verb_targets_schema(),"choices":texts,"answers":texts},"required":["kind","instructions","prompt","english_cue","target_verbs","choices","answers"],"additionalProperties":false})
}

fn tool_list() -> Value {
    let string = json!({"type":"string","minLength":1});
    let answers = json!({"type":"array","items":string,"minItems":1});
    json!({"tools":[
        {"name":"search_catalog","description":"Search known Mexican headwords and active or waiting prompts before creating an exercise.","inputSchema":{
            "type":"object","properties":{"query":string},"required":["query"],"additionalProperties":false}},
        {"name":"create_mistake_family","description":"Record one mistake and five distinct exercises targeting the same skill in different situations. Supply three self-contained blanks and two multiple-choice questions. Each blank has one ____ and accepts every natural answer. Each multiple-choice question has four distinct options and one defensible answer.","inputSchema":{
            "type":"object","properties":{"excerpt":string,"correction":string,"explanation":string,"exercises":{"type":"array","minItems":FAMILY_SIZE,"maxItems":FAMILY_SIZE,"items":exercise_schema()}},
            "required":["excerpt","correction","explanation","exercises"],"additionalProperties":false}},
        {"name":"create_topic_vocabulary","description":"Create an absent, common Mexican Spanish headword related to the writing topic, with accepted English meanings, when expansion needs more cards. Put a precise, non-circular English gloss first: the course uses it to cue the paired Mexican Spanish answer. Distinguish easily confused senses and grammatical roles.","inputSchema":{
            "type":"object","properties":{"word":string,"answers":answers},"required":["word","answers"],"additionalProperties":false}}
    ]})
}

#[derive(Deserialize)]
struct MistakeArgs {
    excerpt: String,
    correction: String,
    explanation: String,
    exercises: Vec<Exercise>,
}
#[derive(Deserialize)]
struct WordArgs {
    word: String,
    answers: Vec<String>,
}

fn call(dir: &Path, context: &ContextData, name: &str, args: Value) -> Result<Value> {
    let mut staged: Staged = read(dir, "staged.json")?;
    match name {
        "search_catalog" => {
            let q = normalized(args["query"].as_str().context("Missing query")?);
            ensure!(!q.is_empty(), "Supply a search term");
            Ok(
                json!({"words":context.words.iter().chain(staged.vocabulary.iter().map(|e| &e.prompt)).filter(|s| normalized(s).contains(&q)).take(30).collect::<Vec<_>>(),
                "exercises":context.exercises.iter().chain(staged.mistakes.iter().flat_map(Mistake::exercises)).filter(|e| normalized(&e.prompt).contains(&q) || e.instructions.as_ref().is_some_and(|s| normalized(s).contains(&q))).take(12).collect::<Vec<_>>() }),
            )
        }
        "create_mistake_family" => {
            let a: MistakeArgs = serde_json::from_value(args)?;
            ensure!(
                !a.excerpt.trim().is_empty() && context.original.contains(&a.excerpt),
                "The excerpt must occur in the submitted writing"
            );
            ensure!(
                a.correction != a.excerpt && !a.explanation.trim().is_empty(),
                "Supply the correction and English explanation"
            );
            for card in &a.exercises {
                card.check_sentence_cue(card.english_cue.as_deref())?;
            }
            let mut family = practice_family(a.exercises)?.into_iter();
            let exercise = family.next().expect("validated family size");
            // A repeated passage can contain the same mistake more than once.
            // A transport retry must not create another copy for the same occurrence.
            let recorded = staged
                .mistakes
                .iter()
                .filter(|m| m.excerpt == a.excerpt && m.correction == a.correction)
                .count();
            ensure!(
                recorded < context.original.matches(&a.excerpt).count(),
                "This mistake was already recorded"
            );
            staged.mistakes.push(Mistake {
                excerpt: a.excerpt,
                correction: a.correction,
                explanation: a.explanation,
                exercise,
                variants: family.collect(),
            });
            save_state(&dir.join("staged.json"), &staged)?;
            Ok(json!({"recorded_mistakes":staged.mistakes.len()}))
        }
        "create_topic_vocabulary" => {
            let a: WordArgs = serde_json::from_value(args)?;
            let word = normalized(&a.word);
            ensure!(
                staged.vocabulary.len() < context.needed,
                "No more topic words needed for this submission"
            );
            ensure!(
                !context.words.contains(&word)
                    && !staged.vocabulary.iter().any(|e| e.prompt == word),
                "Word already exists"
            );
            let exercise = Exercise::new_topic_word(word, a.answers)?;
            staged.vocabulary.push(exercise);
            save_state(&dir.join("staged.json"), &staged)?;
            Ok(json!({"recorded_words":staged.vocabulary.len()}))
        }
        _ => bail!("Unknown tool"),
    }
}

pub fn serve(dir: &Path) -> Result<()> {
    let context: ContextData = read(dir, "context.json")?;
    let mut stdout = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let request: Value = serde_json::from_str(&line?)?;
        let Some(id) = request.get("id") else {
            continue;
        };
        let result = match request["method"].as_str() {
            Some("initialize") => {
                json!({"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"mexican_spanish","version":env!("CARGO_PKG_VERSION")}})
            }
            Some("ping") => json!({}),
            Some("tools/list") => tool_list(),
            Some("tools/call") => {
                let p = &request["params"];
                match call(
                    dir,
                    &context,
                    p["name"].as_str().unwrap_or(""),
                    p["arguments"].clone(),
                ) {
                    Ok(v) => json!({"content":[{"type":"text","text":v.to_string()}]}),
                    Err(e) => {
                        json!({"isError":true,"content":[{"type":"text","text":e.to_string()}]})
                    }
                }
            }
            _ => {
                writeln!(
                    stdout,
                    "{}",
                    json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Unknown method"}})
                )?;
                stdout.flush()?;
                continue;
            }
        };
        writeln!(
            stdout,
            "{}",
            json!({"jsonrpc":"2.0","id":id,"result":result})
        )?;
        stdout.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::course::Kind;

    fn exercises() -> Vec<Value> {
        vec![
            json!({"kind":"blank","prompt":"Ayer yo ____ al parque. (ir, pretérito)","answers":["fui"],"english_cue":"Yesterday I went to the park."}),
            json!({"kind":"blank","prompt":"El sábado ella ____ al cine. (ir, pretérito)","answers":["fue"],"english_cue":"On Saturday she went to the movies."}),
            json!({"kind":"blank","prompt":"Anoche tú ____ al teatro. (ir, pretérito)","answers":["fuiste"],"english_cue":"Last night you went to the theater."}),
            json!({"kind":"multiple_choice","prompt":"¿Cuál es el pretérito de ir para nosotros?","choices":["vamos","fuimos","iban","irán"],"answers":["fuimos"]}),
            json!({"kind":"multiple_choice","prompt":"Completa en pretérito: Mis primas ____ al centro.","choices":["van","vamos","fui","fueron"],"answers":["fueron"]}),
        ]
    }

    #[test]
    fn rejects_incomplete_or_ambiguous_families_before_any_cards_are_staged() {
        let parse = |cards: Vec<Value>| {
            cards
                .into_iter()
                .map(|v| serde_json::from_value::<Exercise>(v).unwrap())
                .collect()
        };
        let mut short = exercises();
        short.pop();
        assert!(practice_family(parse(short)).is_err());
        let mut duplicate = exercises();
        duplicate[2] = duplicate[0].clone();
        assert!(practice_family(parse(duplicate)).is_err());
        let mut ambiguous = exercises();
        ambiguous[3]["answers"] = json!(["vamos", "fuimos"]);
        assert!(practice_family(parse(ambiguous)).is_err());
        let mut missing = exercises();
        missing[3]["answers"] = json!(["fue"]);
        assert!(practice_family(parse(missing)).is_err());
        let mut repeated = exercises();
        repeated[3]["choices"][0] = json!(" Fuimos ");
        assert!(practice_family(parse(repeated)).is_err());
    }

    #[test]
    fn only_validated_exercises_are_staged_and_existing_words_are_excluded() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let context = ContextData {
            original: "Ayer yo voy al mercado.".into(),
            words: vec!["mercado".into()],
            exercises: vec![],
            needed: 1,
        };
        save_state(&dir.join("staged.json"), &Staged::default()).unwrap();
        let exercises = exercises();
        let mut args = json!({"excerpt":"mañana","correction":"fui","explanation":"Completed trip.","exercises":exercises});
        assert!(call(dir, &context, "create_mistake_family", args.clone()).is_err());
        args["excerpt"] = json!("voy");
        let mut untranslated = args.clone();
        untranslated["exercises"][0]["english_cue"] = Value::Null;
        assert!(call(dir, &context, "create_mistake_family", untranslated).is_err());
        let mut translated_choice = args.clone();
        translated_choice["exercises"][3]["english_cue"] = json!("An unrelated hint.");
        assert!(call(dir, &context, "create_mistake_family", translated_choice).is_err());
        call(dir, &context, "create_mistake_family", args.clone()).unwrap();
        assert!(call(dir, &context, "create_mistake_family", args).is_err());
        assert!(
            call(
                dir,
                &context,
                "create_topic_vocabulary",
                json!({"word":"Mercado","answers":["market"]})
            )
            .is_err()
        );
        assert!(
            call(
                dir,
                &context,
                "create_topic_vocabulary",
                json!({"word":"puma","answers":["puma"]})
            )
            .is_err()
        );
        call(
            dir,
            &context,
            "create_topic_vocabulary",
            json!({"word":"puesto","answers":["stall","stand"]}),
        )
        .unwrap();
        let staged: Staged = read(dir, "staged.json").unwrap();
        assert_eq!((staged.mistakes.len(), staged.vocabulary.len()), (1, 1));
        let mistake = &staged.mistakes[0];
        assert_eq!(
            mistake.exercises().map(|e| &e.kind).collect::<Vec<_>>(),
            [
                &Kind::Blank,
                &Kind::MultipleChoice,
                &Kind::Blank,
                &Kind::MultipleChoice,
                &Kind::Blank
            ]
        );
    }
}
