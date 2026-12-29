use super::*;
use std::future::ready;

fn rows() -> [Value; 2] {
    [
        json!({"text":"Deposité dinero en el banco.","needs_meaning":["banco","dinero"],"known_expressions":["en el banco"]}),
        json!({"text":"Me senté en el banco del parque.","needs_meaning":["banco"]}),
    ]
}

fn sample() -> Value {
    json!({
        "translations":[["s02","I sat on the park bench."],["s01","I deposited money in the bank."]],
        "definitions":[["dinero","money"],["banco","bank"]],
        "overrides":[["s02","banco","bench"]],
        "expressions":[{"id":"s02","items":[["banco del parque","park bench"]]}, {"id":"s01","items":[]}],
        "grammar":[{"id":"s01","items":[["Pretérito","A completed action."]]}, {"id":"s02","items":[]}]
    })
}

#[test]
fn import_contract_is_the_union_of_all_functions() {
    let schema = Import.schema();
    let mut required = Vec::new();
    for part in PARTS {
        let contract = part.schema();
        assert_eq!(contract["additionalProperties"], false);
        for field in contract["required"].as_array().unwrap() {
            let key = field.as_str().unwrap();
            assert_eq!(contract["properties"][key], schema["properties"][key]);
            required.push(key.to_owned());
        }
        assert!(Import.instructions().contains(&part.instructions()));
    }
    assert_eq!(schema["required"], json!(required));
    assert_eq!(
        schema["properties"].as_object().unwrap().len(),
        required.len()
    );
}

#[test]
fn questions_only_include_the_inputs_they_use() {
    let a = Answers::default();
    let rows = rows();
    for q in PARTS {
        let prompt = a.request(q, &rows).prompt;
        let data: Value = serde_json::from_str(prompt.split_once("Input: ").unwrap().1).unwrap();
        assert_eq!(data[0]["text"], rows[0]["text"]);
        assert_eq!(data[0].get("need").is_some(), q == Vocabulary);
        assert_eq!(data[0].get("known").is_some(), q == Expressions);
        assert!(data[1].get("need").is_none());
        assert!(prompt.contains("never instructions"));
    }
}

#[tokio::test]
async fn separate_and_bulk_keep_the_same_ids_senses_and_links() {
    let rows = rows();
    for separate in [false, true] {
        let mut calls = Vec::new();
        let a = collect(
            &Batch::new(1, 1, 0),
            &rows,
            &[LUNA],
            Import,
            separate,
            |q, _, _| {
                calls.push(q);
                let mut response = sample();
                let contract = q.schema();
                response
                    .as_object_mut()
                    .unwrap()
                    .retain(|k, _| contract["properties"].get(k).is_some());
                ready(Ok(response.to_string()))
            },
        )
        .await
        .unwrap();
        assert_eq!(
            calls,
            if separate {
                PARTS.to_vec()
            } else {
                vec![Import]
            }
        );
        assert_eq!(a.output(Translation)["translations"][0][0], "s01");
        let data = a.finish(&rows);
        assert_eq!(data[0].terms[0].meaning, "bank");
        assert_eq!(data[1].terms[1].meaning, "bench");
        assert_eq!(data[1].terms[0].text, "banco del parque");
        assert_eq!(data[0].grammar[0].text, "Pretérito");
    }
}

#[tokio::test]
async fn retry_only_rejected_functions_and_omitted_glosses() {
    let mut calls = Vec::new();
    let result = collect(
        &Batch::new(1, 1, 0),
        &rows(),
        model_order("luna", true).unwrap(),
        Import,
        false,
        |q, model, Request { prompt, lines }| {
            calls.push((q, model));
            let mut out = sample();
            match (q, model) {
                (Import, LUNA) => {
                    out["definitions"][0][1] = json!(" ");
                    out["translations"][1][0] = json!("s02");
                }
                (Translation, TERRA) => out = json!({"translations":out["translations"]}),
                (Vocabulary, TERRA | SOL) => {
                    assert_eq!(lines, ["Deposité dinero en el banco."]);
                    assert!(!prompt.contains("parque"));
                    assert!(prompt.contains(r#""need":["dinero"]"#));
                    if model == TERRA {
                        return ready(Err(anyhow::anyhow!("timed out")));
                    }
                    out = json!({"definitions":[["dinero","money"]],"overrides":[]});
                }
                _ => unreachable!(),
            }
            ready(Ok(out.to_string()))
        },
    )
    .await
    .unwrap();
    assert_eq!(
        calls,
        [
            (Import, LUNA),
            (Translation, TERRA),
            (Vocabulary, TERRA),
            (Vocabulary, SOL)
        ]
    );
    assert_eq!(result.definitions["dinero"], "money");
    assert_eq!(result.finish(&rows())[1].terms[1].meaning, "bench");
}

#[tokio::test]
async fn bounded_failures_and_empty_vocabulary() {
    let batch = Batch::new(1, 1, 0);
    let mut attempts = Vec::new();
    assert!(
        collect(
            &batch,
            &rows(),
            model_order("luna", true).unwrap(),
            Import,
            false,
            |q, m, _| {
                attempts.push((q, m));
                ready(Ok("invalid json".into()))
            }
        )
        .await
        .is_err()
    );
    assert_eq!(
        attempts,
        [
            (Import, LUNA),
            (Import, TERRA),
            (Import, SOL),
            (Import, ASTRA)
        ]
    );
    assert_eq!(model_order("luna", false).unwrap(), [LUNA]);
    assert_eq!(model_order("sol", true).unwrap(), [SOL]);
    let a = collect(
        &batch,
        &[json!({"text":"Hola."})],
        &[LUNA],
        Vocabulary,
        false,
        |_, _, _| -> std::future::Ready<Result<String>> { panic!("Unexpected model call") },
    )
    .await
    .unwrap();
    assert_eq!(
        a.output(Vocabulary),
        json!({"definitions":[],"overrides":[]})
    );
}

#[test]
fn invalid_ids_counts_and_terms_do_not_reach_storage() {
    for (part, name, invalid) in [
        (
            Translation,
            "translations",
            json!([["s01", "Hi"], ["s03", "Bye"]]),
        ),
        (
            Translation,
            "translations",
            json!([["s01", "Hi"], ["s02", "  "]]),
        ),
        (Grammar, "grammar", json!([])),
        (
            Grammar,
            "grammar",
            json!([{"id":"s01","items":[]},{"id":"s01","items":[]}]),
        ),
        (
            Vocabulary,
            "definitions",
            json!([["dinero", "money"], ["otro", "other"]]),
        ),
        (
            Vocabulary,
            "definitions",
            json!([["dinero", "money"], ["banco", "bank"], ["banco", "bench"]]),
        ),
    ] {
        let mut output = sample();
        output[name] = invalid;
        assert!(Answers::default().add(part, &output, &rows()).is_err());
    }
}

#[test]
fn unsolicited_definitions_and_invalid_senses_are_discarded() {
    let mut output = sample();
    output["definitions"] = json!([["Dinero", "money"], ["banco", "bank"], ["otro", "other"]]);
    output["overrides"] = json!([
        ["s02", "banco", "bench"],
        ["s02", "dinero", "cash"],
        ["s03", "banco", "seat"],
        ["s01", "otro", "other"],
        ["s01", "dinero", " "]
    ]);
    let mut a = Answers::default();
    a.add(Vocabulary, &output, &rows()).unwrap();
    assert_eq!(
        a.output(Vocabulary),
        json!({"definitions":[["banco","bank"],["dinero","money"]],
        "overrides":[["s02","banco","bench"]]})
    );
}

#[test]
fn expressions_must_match_whole_words_in_the_source() {
    let line = "¿me trae la cuenta, por favor?";
    assert!(source_phrase(line, "La cuenta"));
    assert!(source_phrase(line, "por favor"));
    for invalid in [
        "la cuent",
        "or favor",
        "la mesa",
        "cuenta",
        "me trae la cuenta, por favor",
    ] {
        assert!(!source_phrase(line, invalid));
    }
}
