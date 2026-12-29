use crate::{
    db::{self, Entry},
    import::{self, Import},
};
use rusqlite::Connection;
use serde_json::{Value, json};

fn database() -> Connection {
    let db = db::open(":memory:").unwrap();
    db.execute_batch(include_str!("schema.sql")).unwrap();
    let examples: Vec<Entry> = serde_json::from_str(include_str!("examples.json")).unwrap();
    for e in examples {
        db::add(&db, &e).unwrap();
    }
    db
}

fn import_local(db: &Connection, text: &str) -> Value {
    let input = Import {
        text: text.into(),
        title: None,
    };
    let prepared = import::prepare(text).unwrap();
    import::run(db, &input, &prepared, &[], None).unwrap()
}

fn children(db: &Connection, id: i64, role: &str) -> Vec<String> {
    db::detail(db, id).unwrap()["children"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["role"] == role)
        .map(|e| e["text"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn shared_components_and_idempotent_article() {
    let db = database();
    let text = "Me gustan las papas fritas. Acabo de comer unas papas fritas.";
    let a = import_local(&db, text);
    assert_eq!(a["created"], 2); // The source document and a newly recognized rule.
    assert!(
        db::find(&db, "grammar", "Participial adjective", "")
            .unwrap()
            .is_some()
    );
    let b = import_local(&db, text);
    assert_eq!(b["created"], 0);
    assert_eq!(a["id"], b["id"]);
    let phrase = db::find(&db, "expression", "Papas   fritas", "")
        .unwrap()
        .unwrap();
    assert_eq!(children(&db, phrase, "part"), ["papas", "fritas"]);
    assert_eq!(
        db::detail(&db, phrase).unwrap()["parents"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let shorter = import_local(&db, "Me gustan papas fritas");
    assert_eq!(shorter["created"], 1);
    assert_eq!(
        children(&db, shorter["id"].as_i64().unwrap(), "part"),
        ["me", "gustan", "papas fritas"]
    );
    let adj = db::find(&db, "word", "fritas", "").unwrap().unwrap();
    assert_eq!(children(&db, adj, "base"), ["frito"]);
}

#[test]
fn import_expands_verb_and_matches_patterns() {
    let db = database();
    let a = import_local(
        &db,
        "De vez en cuando acabo de beber agua. Ella está leyendo un libro.",
    );
    let id = a["sentences"][0].as_i64().unwrap();
    assert_eq!(
        children(&db, id, "part"),
        ["de vez en cuando", "acabo de beber", "agua"]
    );
    assert_eq!(children(&db, id, "grammar"), ["Acabar de + infinitive"]);
    assert!(
        db::find(&db, "form", "beberíamos", "beber")
            .unwrap()
            .is_some()
    );
    assert_eq!(
        children(&db, a["sentences"][1].as_i64().unwrap(), "grammar"),
        ["Estar + gerund"]
    );
}

#[test]
fn forms_keep_ambiguous_slots_and_irregulars() {
    let db = database();
    for verb in ["hablar", "ser", "ir"] {
        db::add(&db, &Entry::new("verb", verb)).unwrap();
    }
    let form = db::find(&db, "form", "hablamos", "hablar")
        .unwrap()
        .unwrap();
    let info = db::detail(&db, form).unwrap();
    assert_eq!(info["slots"][0]["tense"], "Present indicative");
    assert_eq!(info["slots"][1]["tense"], "Preterite");
    for lemma in ["ser", "ir"] {
        let id = db::find(&db, "form", "fue", lemma).unwrap().unwrap();
        assert_eq!(children(&db, id, "base"), [lemma]);
    }
    assert!(
        db::find(&db, "form", "no coman", "comer")
            .unwrap()
            .is_some()
    );
    assert!(
        db::find(&db, "form", "comiéremos", "comer")
            .unwrap()
            .is_some()
    );
}

#[test]
fn repeated_tokens_and_cycle_guard() {
    let db = database();
    let text = "Muy, muy bien.";
    let id = import_local(&db, text)["id"].as_i64().unwrap();
    import_local(&db, text);
    assert_eq!(children(&db, id, "part"), ["muy", "muy", "bien"]);
    let mut child = Entry::new("word", "muy");
    child.parts.push(Entry::existing(id));
    assert!(db::add(&db, &child).is_err());
}

#[test]
fn annotations_resolve_nested_phrases_and_fill_translations() {
    let db = database();
    let input = Import {
        text: "Veo unas papas fritas.".into(),
        title: None,
    };
    let prepared = import::prepare(&input.text).unwrap();
    let notes=serde_json::from_value::<Vec<import::Annotations>>(json!([{
        "meaning":"I see some French fries.",
        "terms":[{"text":"unas papas fritas","meaning":"some French fries"},{"text":"veo","meaning":"I see"}],
        "grammar":[{"text":"Direct objects","meaning":"What is seen."}]
    }])).unwrap();
    let result = import::run(&db, &input, &prepared, &notes, None).unwrap();
    let id = result["id"].as_i64().unwrap();
    assert_eq!(children(&db, id, "part"), ["veo", "unas papas fritas"]);
    assert_eq!(
        children(&db, id, "grammar"),
        [
            "Noun–adjective agreement",
            "Participial adjective",
            "Direct objects"
        ]
    );
    let phrase = db::find(&db, "expression", "unas papas fritas", "")
        .unwrap()
        .unwrap();
    assert_eq!(children(&db, phrase, "part"), ["unas", "papas fritas"]);
    let a = db::search(
        &db,
        db::Search {
            q: Some("I see some".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(a["items"][0]["id"], id);
}

#[test]
fn later_phrase_groups_existing_words_in_place() {
    let db = database();
    let text = "Quiero un café hoy.";
    let id = import_local(&db, text)["id"].as_i64().unwrap();
    let mut group = Entry::new("expression", "un café");
    group.parts = vec![Entry::new("word", "un"), Entry::new("word", "café")];
    let mut sentence = Entry::existing(id);
    sentence.parts.push(group);
    for _ in 0..2 {
        db::add(&db, &sentence).unwrap();
        assert_eq!(children(&db, id, "part"), ["quiero", "un café", "hoy"]);
    }
    import_local(&db, text);
    assert_eq!(children(&db, id, "part"), ["quiero", "un café", "hoy"]);
}

#[test]
fn mexican_address_forms_across_tenses() {
    let db = database();
    let comer = db::find(&db, "verb", "comer", "").unwrap().unwrap();
    let info = db::detail(&db, comer).unwrap();
    let slots = info["slots"].as_array().unwrap();
    assert!(
        slots
            .iter()
            .all(|s| s["person"] != "vos" && s["person"] != "vosotros")
    );
    for (tense, person, form) in [
        ("Present indicative", "tú", "comes"),
        ("Present indicative", "él / ella / usted", "come"),
        ("Present indicative", "ellos / ellas / ustedes", "comen"),
        (
            "Imperfect subjunctive (se)",
            "ellos / ellas / ustedes",
            "comiesen",
        ),
        ("Affirmative imperative", "usted", "coma"),
        ("Negative imperative", "ustedes", "no coman"),
    ] {
        assert!(
            slots
                .iter()
                .any(|s| s["tense"] == tense && s["person"] == person && s["text"] == form),
            "{form}"
        );
    }
    for word in [
        "comés",
        "comé",
        "coméis",
        "comed",
        "comíais",
        "no comáis",
        "habríais comido",
    ] {
        assert!(
            db::find(&db, "form", word, "comer").unwrap().is_none(),
            "{word}"
        );
    }
}

#[test]
fn imports_preserve_quotations_without_adding_other_dialects_to_vocabulary() {
    let db = database();
    let input = "¿Qué onda? Ustedes comen pan. Vos comés pan. Vosotros coméis pan.";
    let result = import_local(&db, input);
    assert_eq!(
        db::detail(&db, result["id"].as_i64().unwrap()).unwrap()["source"],
        input
    );
    assert_eq!(
        children(&db, result["sentences"][0].as_i64().unwrap(), "part"),
        ["qué onda"]
    );
    assert_eq!(
        children(&db, result["sentences"][1].as_i64().unwrap(), "part"),
        ["ustedes", "comen", "pan"]
    );
    for excluded in ["vos", "vosotros", "comés", "coméis"] {
        assert!(db::find(&db, "word", excluded, "").unwrap().is_none());
    }
    assert!(db::add(&db, &Entry::new("word", "Vos")).is_err());
}

#[test]
fn migration_preserves_shared_spellings_and_annotated_entries() {
    let db = database();
    let ser = db::add(&db, &Entry::new("verb", "ser")).unwrap();
    let shared = db::find(&db, "form", "sé", "ser").unwrap().unwrap();
    let mut obsolete = Entry::new("form", "sois");
    obsolete.sense = "ser".into();
    let old = db::ensure_entry(&db, &obsolete, "").unwrap();
    db::link(&db, old, ser, "base", 0).unwrap();
    let custom = Entry {
        text: "sos".into(),
        note: "User note".into(),
        ..obsolete
    };
    let custom_id = db::ensure_entry(&db, &custom, "").unwrap();
    db.execute(
        "INSERT INTO conjugations VALUES
        (?1,?2,'Present indicative','vosotros'),
        (?1,?3,'Affirmative imperative','vos'),
        (?1,?4,'Present indicative','vos')",
        [ser, old, shared, custom_id],
    )
    .unwrap();
    db.execute_batch(include_str!("mexican_spanish.sql"))
        .unwrap();
    assert!(db::detail(&db, old).is_err());
    assert_eq!(db::detail(&db, custom_id).unwrap()["note"], "User note");
    assert_eq!(db::detail(&db, shared).unwrap()["slots"][0]["person"], "tú");
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM conjugations WHERE person IN ('vos','vosotros')",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
    assert_eq!(
        db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
}

#[test]
fn verbs_keep_simple_forms_and_analyze_compounds_as_words() {
    let db = database();
    let imported = import_local(&db, "Estaba fumando. Yo he fumado. Voy a fumar.");
    for (i, expected) in [
        vec!["estaba", "fumando"],
        vec!["yo", "he", "fumado"],
        vec!["voy", "a", "fumar"],
    ]
    .iter()
    .enumerate()
    {
        let id = imported["sentences"][i].as_i64().unwrap();
        assert_eq!(&children(&db, id, "part"), expected);
        assert!(!children(&db, id, "grammar").is_empty());
    }
    let fumar = db::find(&db, "verb", "fumar", "").unwrap().unwrap();
    let verb = db::detail(&db, fumar).unwrap();
    let slots = verb["slots"].as_array().unwrap();
    assert_eq!(slots.len(), 55);
    for text in [
        "fumando",
        "fumado",
        "fumábamos",
        "fumaran",
        "fumasen",
        "fumare",
        "no fumen",
    ] {
        let id = db::find(&db, "form", text, "fumar").unwrap().unwrap();
        assert_eq!(children(&db, id, "base"), ["fumar"]);
    }
    for text in [
        "he fumado",
        "habría fumado",
        "estaba fumando",
        "voy a fumar",
    ] {
        assert!(db::find(&db, "form", text, "fumar").unwrap().is_none());
        assert!(db::find(&db, "expression", text, "").unwrap().is_none());
    }
}

#[test]
fn library_search_collapses_forms_before_counting_and_paging() {
    let db = database();
    let lookup = |q: &str| {
        db::library(
            &db,
            db::Search {
                q: Some(q.to_string()),
                kind: Some("verb".into()),
                ..Default::default()
            },
        )
        .unwrap()
    };
    let all = lookup("");
    assert_eq!(all["counts"]["verb"], 3);
    assert_eq!(lookup("com")["items"].as_array().unwrap().len(), 1);
    let hit = lookup("comí");
    assert_eq!(hit["items"][0]["text"], "comer");
    assert_eq!(hit["items"][0]["match"]["text"], "comí");
    let id = db::find(&db, "form", "comí", "comer").unwrap().unwrap();
    assert_eq!(hit["items"][0]["match"]["id"], id);
    assert_eq!(db::detail(&db, id).unwrap()["kind"], "form");
    for word in ["ir", "ser"] {
        db::add(&db, &Entry::new("verb", word)).unwrap();
    }
    let ambiguous = lookup("fue");
    assert_eq!(ambiguous["counts"]["verb"], 2);
    assert!(
        ambiguous["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["match"]["text"] == "fue")
    );
}

#[test]
fn analysis_enriches_a_local_sentence_without_repeating_nested_words() {
    let db = database();
    let text = "Ayer comí papas fritas en el parque.";
    let original = import_local(&db, text);
    let input = Import {
        title: None,
        text: text.into(),
    };
    let prepared = import::prepare(text).unwrap();
    let response = json!({"sentences":[{
        "meaning":"Yesterday I ate French fries in the park.",
        "terms":[
            {"text":"el parque","meaning":"the park","note":""},
            {"text":"en el parque","meaning":"in the park","note":""}
        ], "grammar":[]
    }]})
    .to_string();
    let notes = import::parse_analysis(&response, 1).unwrap();
    for _ in 0..2 {
        let result = import::run(&db, &input, &prepared, &notes, None).unwrap();
        assert_eq!(result["id"], original["id"]);
        let id = result["id"].as_i64().unwrap();
        assert_eq!(
            children(&db, id, "part"),
            ["ayer", "comí", "papas fritas", "en el parque"]
        );
        assert_eq!(
            db::detail(&db, id).unwrap()["meaning"],
            "Yesterday I ate French fries in the park."
        );
    }
    let phrase = db::find(&db, "expression", "en el parque", "")
        .unwrap()
        .unwrap();
    assert_eq!(children(&db, phrase, "part"), ["en", "el parque"]);
}

#[test]
fn rejects_incomplete_model_translations() {
    for response in [
        "invalid",
        r#"{"sentences":[]}"#,
        r#"{"sentences":[{"meaning":"  "}]}"#,
    ] {
        assert!(import::parse_analysis(response, 1).is_err());
    }
}

#[test]
fn a_partial_match_does_not_hide_unrelated_words() {
    let db = database();
    let text = "Estoy en el parque.";
    let id = import_local(&db, text)["id"].as_i64().unwrap();
    let mut phrase = Entry::new("expression", "en el cine");
    phrase.parts = ["en", "el", "cine"]
        .map(|word| Entry::new("word", word))
        .to_vec();
    let mut sentence = Entry::existing(id);
    sentence.parts.push(phrase);
    db::add(&db, &sentence).unwrap();
    assert_eq!(
        children(&db, id, "part"),
        ["estoy", "en", "el", "parque", "en el cine"]
    );
}

fn reverse(db: &Connection, q: &str) -> Value {
    db::search(
        db,
        db::Search {
            q: Some(q.to_string()),
            kind: Some("english".into()),
            ..Default::default()
        },
    )
    .unwrap()
}

#[test]
fn reverse_index_keeps_shared_prompts_and_distinct_senses() {
    let db = database();
    import_local(&db, "La comida está lista.");
    let id = db::find(&db, "word", "comida", "").unwrap().unwrap();
    let food = reverse(&db, " FOOD ");
    let term = &food["items"][0];
    assert_eq!(term["translations"][0]["id"], id);
    assert_eq!(
        reverse(&db, "meal")["items"][0]["translations"][0]["id"],
        id
    );
    assert_eq!(db::detail(&db, id).unwrap()["english"][0]["id"], term["id"]);
    let mut word = Entry::new("word", "alimento");
    word.meaning = "food".into();
    db::add(&db, &word).unwrap();
    let mut extra = Entry::existing(id);
    extra.english = vec!["Food".into(), "meal".into()];
    db::add(&db, &extra).unwrap();
    let hits = reverse(&db, "food");
    assert_eq!(hits["counts"]["english"], 1);
    assert_eq!(
        hits["items"][0]["translations"].as_array().unwrap().len(),
        2
    );
    assert_eq!(reverse(&db, "foo")["counts"]["english"], 0);
    assert_eq!(
        reverse(&db, "French fries")["items"][0]["translations"][0]["text"],
        "papas fritas"
    );
    let mut other = Entry::new("word", "comida");
    other.sense = "midday".into();
    other.meaning = "lunch".into();
    let other_id = db::add(&db, &other).unwrap();
    assert_ne!(other_id, id);
    assert_eq!(
        reverse(&db, "lunch")["items"][0]["translations"][0]["id"],
        other_id
    );
}

#[test]
fn reverse_index_backfills_and_preserves_whole_sentences() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir
        .path()
        .join("index.sqlite")
        .to_string_lossy()
        .into_owned();
    db::init(&path).unwrap();
    let db = db::open(&path).unwrap();
    db.execute_batch("DELETE FROM english_terms; PRAGMA user_version=1;")
        .unwrap();
    db::init(&path).unwrap();
    db::init(&path).unwrap();
    assert_eq!(
        reverse(&db, "French fries")["items"][0]["translations"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let sentence = Entry::new("sentence", "Cuando llegué, comí.");
    let id = db::add(&db, &sentence).unwrap();
    let mut fill = Entry::existing(id);
    fill.meaning = "When I arrived, I ate.".into();
    db::add(&db, &fill).unwrap();
    assert_eq!(
        reverse(&db, &fill.meaning)["items"][0]["translations"][0]["id"],
        id
    );
    assert_eq!(reverse(&db, "When I arrived")["counts"]["english"], 0);
    fill.meaning = "Another definition".into();
    db::add(&db, &fill).unwrap();
    assert_eq!(reverse(&db, &fill.meaning)["counts"]["english"], 0);
}

#[test]
fn morphology_targets_include_missing_form_but_skip_defined_words_and_phrases() {
    let db = database();
    let text = "Me gustan las papas fritas. ¿Comes papas fritas?";
    let prepared = import::prepare(text).unwrap();
    let rows = import::targets(&db, &prepared).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["text"], "Me gustan las papas fritas.");
    assert_eq!(rows[0]["needs_meaning"], json!([]));
    assert_eq!(rows[0]["verbs"]["gustan"], "gustar");
    assert_eq!(rows[1]["text"], "¿Comes papas fritas?");
    assert_eq!(rows[1]["known_expressions"], json!(["papas fritas"]));
    assert_eq!(rows[1]["verbs"]["comes"], "comer");
    assert_eq!(rows[1]["needs_meaning"], json!(["comes"]));
    assert!(
        db::find(&db, "sentence", "¿Comes papas fritas?", "")
            .unwrap()
            .is_none()
    );

    let input = Import {
        text: text.into(),
        title: None,
    };
    let notes = import::parse_analysis(
        &json!({"sentences":[
            {"meaning":"I like French fries."},
            {"meaning":"Do you eat French fries?", "terms":[{"text":"comes","meaning":"you eat"}]}
        ]})
        .to_string(),
        2,
    )
    .unwrap();
    let result = import::run(&db, &input, &prepared, &notes, None).unwrap();
    let id = result["sentences"][1].as_i64().unwrap();
    assert_eq!(children(&db, id, "part"), ["comes", "papas fritas"]);
    assert_eq!(
        import::targets(&db, &prepared).unwrap()[1]["needs_meaning"],
        json!([])
    );
}

#[test]
fn targets_check_verb_sense_and_preserve_untranslated_expressions() {
    let db = database();
    let mut other = Entry::new("form", "sé");
    other.sense = "ser".into();
    other.meaning = "be".into();
    db::add(&db, &other).unwrap();
    db::add(&db, &Entry::new("expression", "los clientes")).unwrap();
    let prepared = import::prepare("Sé atender a los clientes.").unwrap();
    let rows = import::targets(&db, &prepared).unwrap();
    let missing = rows[0]["needs_meaning"].as_array().unwrap();
    for target in [
        "sé",
        "saber",
        "atender",
        "los clientes",
        "cliente",
        "clientes",
    ] {
        assert!(missing.contains(&json!(target)), "{rows:?}");
    }
    assert_eq!(rows[0]["verbs"]["sé"], "saber");
    assert_eq!(rows[0]["known_expressions"], json!([]));
}

#[test]
fn targeted_reimport_fills_base_word_without_duplicate_links() {
    let db = database();
    let text = "Los meseros.";
    import_local(&db, text);
    let input = Import {
        text: text.into(),
        title: None,
    };
    let prepared = import::prepare(text).unwrap();
    let targets = import::targets(&db, &prepared).unwrap();
    assert!(
        targets[0]["needs_meaning"]
            .as_array()
            .unwrap()
            .contains(&json!("mesero"))
    );
    let response = json!({"sentences":[{
        "meaning":"The servers.",
        "terms":[{"text":"meseros","meaning":"servers"},{"text":"mesero","meaning":"server"}]
    }]});
    let notes = import::parse_analysis(&response.to_string(), 1).unwrap();
    import::run(&db, &input, &prepared, &notes, None).unwrap();
    let id = db::find(&db, "word", "meseros", "").unwrap().unwrap();
    assert_eq!(children(&db, id, "base"), ["mesero"]);
    let id = db::find(&db, "word", "mesero", "").unwrap().unwrap();
    assert_eq!(db::detail(&db, id).unwrap()["meaning"], "server");
    assert_eq!(
        crate::english::for_entry(&db, id).unwrap()[0]["text"],
        "server"
    );
}

#[test]
fn dictionary_resolves_lemmas_preserves_user_meanings_and_suggests_ambiguities() {
    use crate::dictionary::Dictionary;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("reference.sqlite");
    assert!(Dictionary::open(&path).is_err());
    assert!(!path.exists());
    let fixture = Connection::open(&path).unwrap();
    fixture
        .execute_batch(
            "
        CREATE TABLE metadata(key,value);
        INSERT INTO metadata VALUES('format','base-es-en-v1');
        CREATE TABLE senses(word,pos,gloss,priority,simple);
        INSERT INTO senses VALUES
          ('mesero','noun','waiter',0,1),
          ('restaurante','noun','restaurant',0,1),
          ('turno','noun','turn',0,1),
          ('turno','noun','shift',2,1),
          ('sé','intj','wrong reading',0,1),
          ('saber','verb','to know',0,1),
          ('a pie','phrase','on foot',0,1),
          ('fin de semana','noun','weekend',0,1);
        CREATE TABLE forms(word,lemma);
        INSERT INTO forms VALUES('fines de semana','fin de semana');
    ",
        )
        .unwrap();
    drop(fixture);
    let reference = Dictionary::open(&path).unwrap();
    let db = database();
    import_local(&db, "Los meseros.");
    let mut user = Entry::new("word", "restaurante");
    user.meaning = "eatery".into();
    let existing = db::add(&db, &user).unwrap();
    let input = Import {
        text: "Los meseros. El turno. Sé atender a los clientes. Llego a pie al restaurante. Los fines de semana.".into(),
        title: None,
    };
    let mut prepared = import::prepare(&input.text).unwrap();
    prepared.lookup(&reference).unwrap();
    let targets = import::targets(&db, &prepared).unwrap();
    let needs = |i: usize, w: &str| {
        targets[i]["needs_meaning"]
            .as_array()
            .unwrap()
            .contains(&json!(w))
    };
    assert!(needs(0, "meseros") && !needs(0, "mesero"));
    assert!(needs(1, "turno"));
    assert_eq!(
        targets[1]["dictionary_candidates"]["turno"],
        json!(["(Mexico) shift", "turn"])
    );
    assert!(needs(2, "sé") && !needs(2, "saber"));
    assert_eq!(targets[3]["known_expressions"], json!(["a pie"]));
    assert_eq!(
        targets[4]["dictionary_candidates"]["fines de semana"],
        json!(["fin de semana — weekend"])
    );
    let mut broken = import::prepare("Llego a, pie.").unwrap();
    broken.lookup(&reference).unwrap();
    assert_eq!(
        import::targets(&db, &broken).unwrap()[0]["known_expressions"],
        json!([])
    );
    drop(reference);
    let result = import::run(&db, &input, &prepared, &[], None).unwrap();
    let id = db::find(&db, "word", "mesero", "").unwrap().unwrap();
    let saved = db::detail(&db, id).unwrap();
    assert_eq!(saved["meaning"], "waiter");
    assert!(
        saved["attribution"]
            .as_str()
            .unwrap()
            .contains("CC BY-SA 4.0")
    );
    assert_eq!(
        reverse(&db, "waiter")["items"][0]["translations"][0]["id"],
        id
    );
    let existing = db::detail(&db, existing).unwrap();
    assert_eq!(existing["meaning"], "eatery");
    assert!(existing.get("attribution").is_none());
    let phrase = db::find(&db, "expression", "a pie", "").unwrap().unwrap();
    assert_eq!(children(&db, phrase, "part"), ["a", "pie"]);
    assert!(
        children(&db, result["sentences"][3].as_i64().unwrap(), "part").contains(&"a pie".into())
    );
    for (kind, word, sense) in [
        ("word", "turno", ""),
        ("form", "sé", "saber"),
        ("word", "meseros", ""),
    ] {
        let id = db::find(&db, kind, word, sense).unwrap().unwrap();
        assert_eq!(db::detail(&db, id).unwrap()["meaning"], "");
    }
    assert_eq!(
        import::run(&db, &input, &prepared, &[], None).unwrap()["created"],
        0
    );
}

#[test]
fn generated_irregulars_cover_commands_participles_and_stem_changes() {
    let db = database();
    for (verb, forms) in [
        ("hacer", ["hice", "hagas", "hecho", "haz", "no hagas"]),
        ("tener", ["tuve", "tengas", "tenido", "ten", "no tengas"]),
    ] {
        let id = db::add(&db, &Entry::new("verb", verb)).unwrap();
        let slots: usize = db
            .query_row(
                "SELECT count(*) FROM conjugations WHERE verb=?",
                [id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(slots, 55);
        for word in forms {
            assert!(
                db::find(&db, "form", word, verb).unwrap().is_some(),
                "{word}"
            );
        }
    }
}

#[test]
fn morphology_preserves_written_forms_and_separates_article_and_object() {
    let db = database();
    let text = "Ella la vio en la casa. Dámelo. Vi dos casitas. Voy al parque del pueblo.";
    let result = import_local(&db, text);
    let id = |i: usize| result["sentences"][i].as_i64().unwrap();
    let article = db::find(&db, "word", "la", "").unwrap().unwrap();
    let object = db::find(&db, "word", "la", "direct object")
        .unwrap()
        .unwrap();
    let sentence = db::detail(&db, id(0)).unwrap();
    let pronouns: Vec<_> = sentence["children"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["text"] == "la")
        .map(|item| item["id"].as_i64().unwrap())
        .collect();
    assert_eq!(pronouns, [object, article]);
    assert_eq!(db::detail(&db, article).unwrap()["meaning"], "the");
    assert_eq!(db::detail(&db, object).unwrap()["meaning"], "her, it");
    assert_eq!(children(&db, id(1), "part"), ["dámelo"]);
    for (word, parts) in [
        ("dámelo", vec!["da", "me", "lo"]),
        ("del", vec!["de", "el"]),
        ("al", vec!["a", "el"]),
    ] {
        let surface = db::find(&db, "word", word, "").unwrap().unwrap();
        assert_eq!(children(&db, surface, "part"), parts);
    }
    for (word, root) in [("casitas", "casita"), ("casita", "casa")] {
        let word = db::find(&db, "word", word, "").unwrap().unwrap();
        assert_eq!(children(&db, word, "base"), [root]);
    }
    assert_eq!(import_local(&db, text)["created"], 0);
}

#[test]
fn local_grammar_uses_tags_and_respects_punctuation_and_guessed_lemmas() {
    let db = database();
    let text = "Puedo trabajar. Sé atender a los clientes. Ojalá que hagas la tarea. Debe seguir siendo zona de paz. Continuará brindando asistencia. Ayer tiktokeamos. Puedo, trabajar.";
    let prepared = import::prepare(text).unwrap();
    let targets = import::targets(&db, &prepared).unwrap();
    let result = import_local(&db, text);
    for (i, name) in [
        (0, "Poder + infinitive"),
        (1, "Saber + infinitive"),
        (2, "Ojalá que + subjunctive"),
        (3, "Deber + infinitive"),
        (3, "Seguir + gerund"),
        (4, "Continuar + gerund"),
    ] {
        assert!(
            targets[i]["local_grammar"]
                .as_array()
                .unwrap()
                .contains(&json!(name))
        );
        assert!(
            children(&db, result["sentences"][i].as_i64().unwrap(), "grammar")
                .contains(&name.into())
        );
    }
    assert_eq!(targets[5]["unverified_lemmas"]["tiktokeamos"], "tiktokear");
    assert!(db::find(&db, "verb", "tiktokear", "").unwrap().is_none());
    assert!(targets[6].get("local_grammar").is_none());
    assert!(
        db::find(&db, "expression", "seguir siendo", "")
            .unwrap()
            .is_none()
    );
}

#[test]
fn invisible_breaks_do_not_split_vocabulary_or_change_source_quotes() {
    let db = database();
    let text = "M\u{200b}éxico reitera su apoyo. Hablo espa\u{ad}ñol.";
    let result = import_local(&db, text);
    assert_eq!(
        db::detail(&db, result["id"].as_i64().unwrap()).unwrap()["source"],
        text
    );
    assert!(db::find(&db, "word", "méxico", "").unwrap().is_some());
    assert!(db::find(&db, "word", "éxico", "").unwrap().is_none());
    for (i, expected) in ["M\u{200b}éxico reitera su apoyo.", "Hablo espa\u{ad}ñol."]
        .iter()
        .enumerate()
    {
        let id = result["sentences"][i].as_i64().unwrap();
        assert_eq!(db::detail(&db, id).unwrap()["text"], *expected);
    }
}

#[test]
fn article_readings_do_not_reuse_proper_names_or_generate_spurious_verbs() {
    let db = database();
    let mut navy = Entry::new("word", "Armada");
    navy.label = "Proper noun".into();
    navy.meaning = "Navy".into();
    let navy_id = db::add(&db, &navy).unwrap();
    let input = Import {
        text: "Una operación armada en EE.UU. Conforme a la proclama adoptada por la comunidad."
            .into(),
        title: None,
    };
    let prepared = import::prepare(&input.text).unwrap();
    let targets = import::targets(&db, &prepared).unwrap();
    assert!(
        targets[0]["needs_meaning"]
            .as_array()
            .unwrap()
            .contains(&json!("armada"))
    );
    let annotations=import::parse_analysis(&json!({"sentences":[
        {"meaning":"An armed operation in the US.","terms":[["armada","armed"],["EE.UU.","United States"]]},
        {"meaning":"According to the proclamation adopted by the community.","terms":[["proclama","proclamation"]]}
    ]}).to_string(),2).unwrap();
    import::run(&db, &input, &prepared, &annotations, None).unwrap();
    assert_eq!(db::detail(&db, navy_id).unwrap()["meaning"], "Navy");
    let adjective = db::find(&db, "word", "armada", "adjective")
        .unwrap()
        .unwrap();
    assert_eq!(db::detail(&db, adjective).unwrap()["meaning"], "armed");
    let us = db::find(&db, "word", "ee.uu", "").unwrap().unwrap();
    assert_eq!(db::detail(&db, us).unwrap()["meaning"], "United States");
    assert!(db::find(&db, "verb", "proclamar", "").unwrap().is_none());
    let targets = import::targets(&db, &prepared).unwrap();
    assert!(
        !targets[0]["needs_meaning"]
            .as_array()
            .unwrap()
            .contains(&json!("armada"))
    );
}

#[test]
fn phrase_matching_uses_written_contractions_and_reuses_local_grammar() {
    let db = database();
    let mut phrase = Entry::new("expression", "al menos");
    phrase.meaning = "at least".into();
    db::add(&db, &phrase).unwrap();
    let input = Import {
        text: "Puedo trabajar al menos dos horas.".into(),
        title: None,
    };
    let prepared = import::prepare(&input.text).unwrap();
    let rows = import::targets(&db, &prepared).unwrap();
    assert_eq!(rows[0]["known_expressions"], json!(["al menos"]));
    let annotations=import::parse_analysis(&json!({"sentences":[
        {"meaning":"I can work at least two hours.","grammar":[["Poder + infinitivo","Ability"]]}
    ]}).to_string(),1).unwrap();
    let result = import::run(&db, &input, &prepared, &annotations, None).unwrap();
    let id = result["id"].as_i64().unwrap();
    assert!(children(&db, id, "part").contains(&"al menos".into()));
    assert_eq!(
        children(&db, id, "grammar"),
        ["Poder + infinitive", "A + el → al"]
    );
}

#[test]
fn viejo_in_direct_address_uses_a_separate_noun_sense() {
    let db = database();
    let mut adjective = Entry::new("word", "viejo");
    adjective.label = "Adjective".into();
    adjective.meaning = "old".into();
    let old = db::add(&db, &adjective).unwrap();
    let result = import_local(
        &db,
        "—Pues cuídate, viejo. El viejo restaurante abre temprano. El horno es grande, viejo y pesado.",
    );
    let noun = db::find(&db, "word", "viejo", "direct address")
        .unwrap()
        .unwrap();
    let entry = db::detail(&db, noun).unwrap();
    assert_eq!(entry["label"], "Noun");
    assert_eq!(entry["meaning"], "old man");
    assert_eq!(
        reverse(&db, "old man")["items"][0]["translations"][0]["id"],
        noun
    );
    assert_eq!(db::detail(&db, old).unwrap()["meaning"], "old");
    for (index, sentence) in result["sentences"].as_array().unwrap().iter().enumerate() {
        let detail = db::detail(&db, sentence.as_i64().unwrap()).unwrap();
        let target = detail["children"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["text"] == "viejo")
            .unwrap();
        assert_eq!(target["id"], if index == 0 { noun } else { old });
    }
}

#[test]
fn local_readings_reuse_separate_senses_and_english_prompts() {
    let db = database();
    let input = "El banco del parque. Deposito dinero en el banco. Trabajo en el turno de la tarde. Espero mi turno. No tengo tiempo. El pronóstico del tiempo.";
    let prepared = import::prepare(input).unwrap();
    let targets = import::targets(&db, &prepared).unwrap();
    let doc = import_local(&db, input);
    for (i, (word, sense, gloss)) in [
        ("banco", "seat", "bench"),
        ("banco", "finance", "bank"),
        ("turno", "work", "shift"),
        ("turno", "sequence", "turn"),
        ("tiempo", "duration", "time"),
        ("tiempo", "weather", "weather"),
    ]
    .into_iter()
    .enumerate()
    {
        let id = db::find(&db, "word", word, sense)
            .unwrap()
            .unwrap_or_else(|| panic!("missing {word}/{sense}"));
        assert_eq!(db::detail(&db, id).unwrap()["meaning"], gloss);
        assert!(
            !targets[i]["needs_meaning"]
                .as_array()
                .unwrap()
                .contains(&json!(word))
        );
        assert_eq!(reverse(&db, gloss)["items"][0]["translations"][0]["id"], id);
        let sentence = doc["sentences"][i].as_i64().unwrap();
        assert!(
            db::detail(&db, sentence).unwrap()["children"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["id"] == id)
        );
    }
}

#[test]
fn grammar_aliases_reuse_one_rule_and_preserve_usage_notes() {
    let db = database();
    let mut ids = Vec::new();
    for (text, title, note) in [
        ("Está lloviendo.", "Presente progresivo", "Weather"),
        ("Estoy leyendo.", "Estar + gerundio", "Reading"),
    ] {
        let mut sentence = Entry::new("sentence", text);
        let mut rule = Entry::new("grammar", title);
        rule.note = note.into();
        rule.meaning = "In progress.".into();
        sentence.grammar.push(rule);
        let id = db::add(&db, &sentence).unwrap();
        ids.push((id, note));
    }
    let id = db::find(&db, "grammar", "Present progressive", "")
        .unwrap()
        .unwrap();
    for (sid, note) in ids {
        let detail = db::detail(&db, sid).unwrap();
        assert_eq!(detail["children"][0]["id"], id);
        assert_eq!(detail["children"][0]["note"], note);
    }
    assert_eq!(db::detail(&db, id).unwrap()["note"], "");
    for search in [db::search, db::library] {
        let items = search(
            &db,
            db::Search {
                q: Some("presente progresivo".into()),
                kind: Some("grammar".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(items["counts"]["grammar"], 1);
        assert_eq!(items["items"][0]["text"], "Estar + gerund");
    }
    let mut distinct = Entry::new("grammar", "Presente progresivo");
    distinct.sense = "specific".into();
    assert_ne!(db::add(&db, &distinct).unwrap(), id);
    assert_eq!(
        db::find(&db, "grammar", "Acabar de + infinitivo", "").unwrap(),
        db::find(&db, "grammar", "Acabar de + infinitive", "").unwrap()
    );
}

#[test]
fn generated_slots_are_verified_without_discarding_unknown_forms() {
    let db = database();
    for (lemma, review) in [("comer", false), ("tiktokear", true)] {
        let id = db::add(&db, &Entry::new("verb", lemma)).unwrap();
        let item = db::detail(&db, id).unwrap();
        let slots = item["slots"].as_array().unwrap();
        assert_eq!(slots.len(), 55);
        assert!(slots.iter().all(|s| s["review"] == review));
    }
    let dict = esmorph::Dictionary::bundled().unwrap();
    assert!(!crate::verification::verified(
        &dict,
        "como",
        "comer",
        "Present indicative",
        "tú"
    ));
    assert!(!crate::verification::verified(
        &dict,
        "comas",
        "comer",
        "Negative imperative",
        "tú"
    ));
    assert!(crate::verification::verified(
        &dict,
        "no comas",
        "comer",
        "Negative imperative",
        "tú"
    ));
}

#[test]
fn local_constructions_and_compact_collocations_respect_word_boundaries() {
    let db = database();
    let text = "Se venden casas. Si tuviera tiempo, iría al cine. Saludo a María. La camisa roja. La camisa, roja. No va a haber problema. Disculpe. Se prepara para la fiesta.";
    let prepared = import::prepare(text).unwrap();
    let rows = import::lookup_targets(&db, &prepared, true).unwrap();
    for (i, rule) in [
        (0, "Passive se"),
        (1, "Si + subjunctive + conditional"),
        (2, "Personal a"),
        (3, "Noun–adjective agreement"),
        (5, "Impersonal haber"),
        (6, "Formal imperative"),
        (7, "Reflexive pronoun + verb"),
    ] {
        assert!(
            rows[i]["local_grammar"]
                .as_array()
                .is_some_and(|g| g.contains(&json!(rule))),
            "Missing {} in {}",
            rule,
            rows[i]
        );
    }
    assert!(
        rows[3]["needs_meaning"]
            .as_array()
            .unwrap()
            .contains(&json!("camisa roja"))
    );
    assert!(
        !rows[4]["needs_meaning"]
            .as_array()
            .unwrap()
            .contains(&json!("camisa roja"))
    );
}

#[test]
fn prefer_a_longer_overlapping_expression_inside_an_outer_phrase() {
    let db = database();
    for text in ["al uso", "uso de la fuerza", "rechazo al uso de la fuerza"] {
        let mut phrase = Entry::new("expression", text);
        phrase.meaning = "example".into();
        db::add(&db, &phrase).unwrap();
    }
    import_local(&db, "Rechazo al uso de la fuerza.");
    let id = db::find(&db, "expression", "rechazo al uso de la fuerza", "")
        .unwrap()
        .unwrap();
    assert_eq!(
        children(&db, id, "part"),
        ["rechazo", "al", "uso de la fuerza"]
    );
}

#[test]
fn repeated_noun_can_have_two_readings_in_one_sentence() {
    let db = database();
    let result = import_local(&db, "El banco del parque y el banco de ahorro.");
    let item = db::detail(&db, result["id"].as_i64().unwrap()).unwrap();
    let senses = item["children"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["text"] == "banco")
        .map(|item| item["sense"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(senses, ["seat", "finance"]);
}

#[test]
fn reviewed_rules_match_new_examples_and_reject_near_misses() {
    let db = database();
    for (positive, negative, title) in [
        (
            "Es muy importante.",
            "Es muy, muy tarde.",
            "Adverbio de grado + adjetivo",
        ),
        (
            "Con ese libro aprendí mucho.",
            "Con un libro aprendí mucho.",
            "Con + demostrativo + sustantivo",
        ),
        (
            "La presidenta Claudia habló.",
            "La presidenta habló.",
            "Título seguido de nombre propio",
        ),
        (
            "El presidente, Juan López, habló.",
            "El presidente Juan López habló.",
            "Aposición entre comas",
        ),
        (
            "“No puedo”, dijo María.",
            "María dijo que no podía.",
            "Discurso directo con verbo pospuesto",
        ),
        (
            "Dijo que mañana vendrá.",
            "Dijo que mañana vendría.",
            "Futuro en el discurso indirecto",
        ),
        (
            "Dijo que vive aquí.",
            "Dijo que vivía aquí.",
            "Presente en el discurso indirecto",
        ),
        (
            "Llegó este lunes.",
            "Llegó desde este lunes.",
            "Complemento temporal sin preposición",
        ),
        (
            "Nació en México en 1980.",
            "Nació en México en mayo.",
            "En + lugar y en + año",
        ),
        (
            "Dos horas después llegó.",
            "Dos horas después de comer.",
            "Cantidad de tiempo + después",
        ),
        (
            "Se prepara para el examen.",
            "Prepara el examen.",
            "Prepararse para + situación",
        ),
        (
            "Canta y baila.",
            "Canta y bailamos.",
            "Coordinación de predicados",
        ),
        ("Es profesor.", "Es bueno.", "Ser + sustantivo sin artículo"),
        ("Al llegar llamó.", "Fue al mercado.", "Al + infinitivo"),
        (
            "Consiste en estudiar.",
            "Consiste en eso.",
            "Consistir en + infinitivo",
        ),
        (
            "Contribuye a la educación.",
            "Contribuye a mejorar.",
            "Contribuir a + sustantivo",
        ),
        (
            "Cuenta con dos empleados.",
            "Cuenta con ellos.",
            "Contar con + cantidad",
        ),
        (
            "Tenemos derecho a comer.",
            "Tenemos derecho al descanso.",
            "Derecho a + infinitivo",
        ),
        ("Llegaron en 2018.", "Llegaron en dos autos.", "En + año"),
        (
            "Trabajo el martes.",
            "Trabajo en marzo.",
            "Artículo definido + día de la semana",
        ),
        (
            "Trabajamos aquí.",
            "Estamos aquí.",
            "Presente y pretérito en -amos",
        ),
        (
            "Tengo pan e higos.",
            "Tengo pan y hielo.",
            "Y → e ante sonido /i/",
        ),
        (
            "La importancia de estudiar.",
            "La importancia del trabajo.",
            "Importancia de + infinitivo",
        ),
        (
            "Compré café sin azúcar.",
            "Salí sin comer.",
            "Sin + sustantivo",
        ),
        (
            "Nos hemos preparado.",
            "Hemos preparado todo.",
            "Pronombre átono ante el auxiliar",
        ),
        (
            "Cualquier persona puede venir.",
            "Puede venir cualquiera.",
            "Cualquier + sustantivo singular",
        ),
        (
            "Anunció que llegará.",
            "Anunció una sorpresa.",
            "Anunciar que + indicativo",
        ),
        (
            "Aceptó porque quería venir.",
            "No es porque quiera venir.",
            "Porque + indicativo",
        ),
        (
            "Tengo acceso a internet.",
            "El acceso, a veces, es difícil.",
            "Acceso a + sustantivo",
        ),
    ] {
        for (line, expected) in [(positive, true), (negative, false)] {
            let prepared = import::prepare(line).unwrap();
            let targets = import::targets(&db, &prepared).unwrap();
            let found = targets[0]["local_grammar"]
                .as_array()
                .is_some_and(|a| a.contains(&json!(title)));
            assert_eq!(found, expected, "{title} in {line} · {targets:?}");
        }
    }
}

#[test]
fn reviewed_aliases_deduplicate_bilingual_titles_on_import() {
    let db = database();
    let input = Import {
        text: "Anunció que llegará.".into(),
        title: None,
    };
    let prepared = import::prepare(&input.text).unwrap();
    let annotations=import::parse_analysis(r#"{"sentences":[{"meaning":"She announced she would arrive.","terms":[],"grammar":[["Anunciar que + indicative","A statement."]]}]}"#,1).unwrap();
    let result = import::run(&db, &input, &prepared, &annotations, None).unwrap();
    let rules = children(&db, result["id"].as_i64().unwrap(), "grammar");
    assert_eq!(
        rules
            .iter()
            .filter(|r| r.starts_with("Anunciar que"))
            .count(),
        1
    );
    let id = db::find(&db, "grammar", "Anunciar que + indicativo", "")
        .unwrap()
        .unwrap();
    assert_eq!(
        db::find(&db, "grammar", "Anunciar que + indicative", "").unwrap(),
        Some(id)
    );
}

#[test]
fn alternative_expressions_preserve_a_complete_path_and_all_links() {
    let db = database();
    let mut phrase = Entry::new("expression", "con rachas de");
    phrase.parts = ["con", "rachas", "de"]
        .map(|w| Entry::new("word", w))
        .to_vec();
    let id = db::add(&db, &phrase).unwrap();
    for text in ["rachas de", "con rachas"] {
        let mut nested = Entry::new("expression", text);
        nested.parts = text
            .split_whitespace()
            .map(|w| Entry::new("word", w))
            .collect();
        let mut extra = Entry::existing(id);
        extra.parts.push(nested);
        db::add(&db, &extra).unwrap();
    }
    assert_eq!(children(&db, id, "part"), ["con", "rachas de"]);
    assert_eq!(children(&db, id, "alternative"), ["con rachas"]);
    assert_eq!(
        db.query_row("SELECT count(*) FROM links WHERE parent=?", [id], |r| r
            .get::<_, usize>(
            0
        ))
        .unwrap(),
        5
    );
}

#[test]
fn local_senses_in_nested_phrases_and_lemma_links() {
    let db = database();
    let input = "Está bajo custodia de la policía. El ingreso ilegal al inmueble. El ingreso mensual. La costa sureste. En el sureste de México. Los pueblos originarios. Las indagatorias terminaron.";
    import_local(&db, input);
    for (word, sense, gloss) in [
        ("bajo", "preposition", "under"),
        ("custodia", "detention", "custody"),
        ("ingreso", "entry", "entry, admission"),
        ("ingreso", "income", "income"),
        ("sureste", "directional", "southeastern"),
        ("sureste", "direction", "southeast"),
        ("pueblos", "population", "peoples"),
        ("pueblo", "population", "people"),
        ("indagatorias", "", "investigations, inquiries"),
        ("indagatoria", "", "investigation, inquiry"),
    ] {
        let id = db::find(&db, "word", word, sense)
            .unwrap()
            .unwrap_or_else(|| panic!("{word}/{sense}"));
        assert_eq!(
            db::detail(&db, id).unwrap()["meaning"],
            gloss,
            "{word}/{sense}"
        );
    }
    let id = db::find(&db, "expression", "bajo custodia", "")
        .unwrap()
        .unwrap();
    assert_eq!(children(&db, id, "part"), ["bajo", "custodia"]);
}

#[test]
fn compact_glossary_includes_nested_preposition_phrase() {
    let db = database();
    let prepared = import::prepare("Trabajan sin ayuda externa.").unwrap();
    let targets = import::lookup_targets(&db, &prepared, true).unwrap();
    let terms = targets[0]["needs_meaning"].as_array().unwrap();
    assert!(terms.contains(&json!("sin ayuda externa")));
    assert!(terms.contains(&json!("ayuda externa")));
}

#[test]
fn empty_editor_markers_are_not_sentences() {
    let marker = "<span data-mce-type=\"bookmark\" style=\"display: inline-block; width: 0px;\noverflow: hidden; line-height: 0;\" class=\"mce_SELRES_start\">\u{feff}</span>";
    let text = format!("Hola.\n\n{marker}\n\nNos vemos.");
    assert_eq!(
        import::prepare(&text).unwrap().lines,
        ["Hola.", "Nos vemos."]
    );
    assert!(import::prepare(marker).is_err());
    let visible = "<span data-mce-type='bookmark'>Hola</span>";
    assert_eq!(import::prepare(visible).unwrap().lines, [visible]);
    let db = database();
    let doc = import_local(&db, &text);
    assert_eq!(
        db::detail(&db, doc["id"].as_i64().unwrap()).unwrap()["source"],
        text
    );
}

#[test]
fn preserve_source_line_breaks_inside_a_wrapped_name() {
    for separator in ["\n", "\r\n"] {
        let line = format!(
            "En la imagen publicada en Instagram, Guillén Sánchez aparece abrazado de Peña{separator}Nieto."
        );
        let prepared = import::prepare(&format!("{line} Nos vemos.")).unwrap();
        assert_eq!(prepared.lines, [line, "Nos vemos.".into()]);
    }
    let title = "Conferencia de prensa del presidente de la República Mexicana";
    let article = format!("{title}\n\nCiudad de México.");
    assert_eq!(
        import::prepare(&article).unwrap().lines,
        [title, "Ciudad de México."]
    );
}

fn curate(db: &Connection, input: Value) -> anyhow::Result<Value> {
    crate::learning::edit(db, serde_json::from_value(input)?)
}

#[test]
fn word_forms_collapse_but_keep_ids_and_separate_senses() {
    let db = database();
    let mut ids = std::collections::BTreeMap::new();
    for (label, words) in [
        (
            "Noun",
            &[
                "iniciativa",
                "iniciativas",
                "luz",
                "luces",
                "esposa",
                "esposas",
            ][..],
        ),
        ("Adjective", &["bonito", "bonitas"][..]),
    ] {
        for w in words {
            let mut e = Entry::new("word", w);
            e.label = label.into();
            ids.insert(*w, db::add(&db, &e).unwrap());
        }
    }
    crate::learning::refresh(&db).unwrap();
    for (child, root) in [
        ("iniciativas", "iniciativa"),
        ("luces", "luz"),
        ("bonitas", "bonito"),
    ] {
        let hits = db::library(
            &db,
            db::Search {
                kind: Some("word".into()),
                q: Some(child.into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(hits["items"][0]["id"], ids[root], "{child}");
        assert_eq!(hits["items"][0]["match"]["id"], ids[child]);
        let forms = db::detail(&db, ids[root]).unwrap();
        assert!(
            forms["inflections"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["id"] == ids[child])
        );
    }
    assert!(db::detail(&db, ids["esposas"]).unwrap()["learning"]["family"].is_null());
    let id = ids["iniciativas"];
    let prereqs = crate::learning::prerequisites(&db, id).unwrap();
    assert_eq!(prereqs["items"][0]["id"], ids["iniciativa"]);
    curate(&db, json!({"id":id,"revision":0,"canonical":0})).unwrap();
    crate::learning::refresh(&db).unwrap();
    assert!(db::detail(&db, id).unwrap()["learning"]["family"].is_null());
    assert_eq!(
        crate::learning::prerequisites(&db, id).unwrap()["items"],
        json!([])
    );
}

#[test]
fn local_numbers_and_instances_stay_in_breakdowns() {
    use crate::learning::numbers::*;
    for (s, label) in [
        ("desde 2002", "instance"),
        ("desde el pasado 25 de noviembre", "instance"),
        ("25 de noviembre de 2024", "date"),
        ("09:30", "time"),
        ("30 pesos", "currency"),
        ("$13", "currency"),
        ("45%", "percentage"),
        ("13 por ciento", "percentage"),
        ("20 kilómetros", "measurement"),
        ("treinta y cinco", "constructed"),
        ("21.º", "ordinal literal"),
    ] {
        assert_eq!(classify(s).0, label, "{s}");
        assert!(gloss(s).is_some(), "{s}");
    }
    for w in [
        "así que",
        "mil",
        "quince",
        "primero",
        "dos y tres",
        "una vez",
        "modelo 2002",
        "siglo xix",
    ] {
        assert!(!predictable(w), "{w}");
    }
    assert_eq!(decomposition("35"), ["treinta", "y", "cinco"]);
    assert_eq!(decomposition("221000"), ["doscientos", "veintiún", "mil"]);
    assert_eq!(gloss("desde 2002").as_deref(), Some("since 2002"));
    let db = database();
    let line = "Vivo aquí desde 2002.";
    let words = import::prepare(line).unwrap();
    let lookup = import::lookup_targets(&db, &words, true).unwrap();
    assert!(
        !lookup[0]["needs_meaning"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w == "2002" || w == "desde 2002")
    );
    let id = import_local(&db, line)["id"].as_i64().unwrap();
    assert!(children(&db, id, "part").contains(&"desde 2002".into()));
    let search = |show| {
        db::library(
            &db,
            db::Search {
                q: Some("2002".into()),
                kind: Some("word".into()),
                show_instances: Some(show),
                ..Default::default()
            },
        )
        .unwrap()
    };
    assert_eq!(search(false)["items"], json!([]));
    assert_eq!(search(true)["items"][0]["text"], "2002");
}

#[test]
fn corpus_counts_positions_and_distinct_documents_across_reuse() {
    let db = database();
    let mut item = Entry::new("sentence", "Luz, luz y luces.");
    let mut single = Entry::new("word", "luz");
    single.label = "Noun".into();
    let mut plural = Entry::new("word", "luces");
    plural.label = "Noun".into();
    plural.base.push(single.clone());
    item.parts = vec![single.clone(), single, Entry::new("word", "y"), plural];
    let id = db::add(&db, &item).unwrap();
    for (name, n) in [("A", 2), ("B", 1)] {
        let doc = db::ensure_entry(&db, &Entry::new("document", name), name).unwrap();
        for pos in 0..n {
            db::link(&db, doc, id, "part", pos).unwrap();
        }
    }
    crate::learning::refresh(&db).unwrap();
    for (word, n) in [("luz", 9), ("luces", 3)] {
        let id = db::find(&db, "word", word, "").unwrap().unwrap();
        let entry = db::detail(&db, id).unwrap();
        let stats = &entry["statistics"];
        assert_eq!(stats["occurrences"], n);
        assert_eq!(stats["sentences"], 1);
        assert_eq!(stats["documents"], 2);
        assert!(stats["per_million"].as_f64().unwrap() > 0.0);
    }
}

#[test]
fn curation_is_versioned_survives_reimport_and_filters_both_directions() {
    let db = database();
    let mut pair = Entry::new("expression", "sin duda");
    pair.meaning = "surely".into();
    let id = db::add(&db, &pair).unwrap();
    let mut other = Entry::new("word", "ciertamente");
    other.meaning = "certainly".into();
    let second = db::add(&db, &other).unwrap();
    crate::learning::refresh(&db).unwrap();
    let review = json!({"id":id,"revision":0,"reviewer":"Ana","meaning":"certainly","notes":"checked","overrides":{"nonobvious":98},"pattern":"sin + sustantivo"});
    curate(&db, review.clone()).unwrap();
    assert!(curate(&db, review).is_err());
    assert!(
        curate(
            &db,
            json!({"id":id,"revision":1,"overrides":{"nonobvious":101}})
        )
        .is_err()
    );
    db::add(&db, &pair).unwrap();
    crate::learning::refresh(&db).unwrap();
    let entry = db::detail(&db, id).unwrap();
    assert_eq!(entry["meaning"], "certainly");
    assert_eq!(entry["learning"]["ratings"]["nonobvious"], 98);
    assert_eq!(entry["learning"]["history"][0]["reviewer"], "Ana");
    assert_eq!(reverse(&db, "surely")["counts"]["english"], 0);
    let high = db::Search {
        min_value: Some(100),
        q: Some("certainly".into()),
        kind: Some("english".into()),
        ..Default::default()
    };
    let translations = db::search(&db, high).unwrap();
    assert_eq!(
        translations["items"][0]["translations"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(translations["items"][0]["translations"][0]["id"], second);
    assert_eq!(
        reverse(&db, "certainly")["items"][0]["translations"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(entry["learning"].get("status").is_none());
    assert!(
        entry["learning"]["history"][0]["current"]
            .get("status")
            .is_none()
    );
}

#[test]
fn duplicate_redirects_preserve_original_entries_and_prevent_cycles() {
    let db = database();
    let a = db::add(&db, &Entry::new("expression", "por fa")).unwrap();
    let b = db::add(&db, &Entry::new("expression", "porfa")).unwrap();
    crate::learning::refresh(&db).unwrap();
    curate(&db, json!({"id":b,"revision":0,"merge_into":a})).unwrap();
    assert!(curate(&db, json!({"id":a,"revision":0,"merge_into":b})).is_err());
    assert_eq!(db::detail(&db, b).unwrap()["learning"]["headword"]["id"], a);
    let entry = curate(&db, json!({"id":b,"revision":1,"merge_into":0})).unwrap();
    assert!(entry["learning"]["family"].is_null());
}

#[test]
fn curated_patterns_create_navigable_examples_and_queue_only_new_candidates() {
    let db = database();
    let mut ids = vec![];
    for text in ["al llegar", "al terminar", "desde 2002", "por favor"] {
        ids.push(db::add(&db, &Entry::new("expression", text)).unwrap());
    }
    crate::learning::refresh(&db).unwrap();
    assert_eq!(crate::assessment::queue_new(&db, ids[0]).unwrap(), 1);
    assert_eq!(crate::assessment::queue_new(&db, ids[0]).unwrap(), 0);
    for id in &ids[..2] {
        curate(
            &db,
            json!({"id":id,"revision":0,"pattern":"al + infinitivo"}),
        )
        .unwrap();
    }
    let entry = db::detail(&db, ids[0]).unwrap();
    assert_eq!(entry["examples"][0]["id"], ids[1]);
}

#[test]
fn expression_rating_filters_use_manual_values_and_preserve_raw_search() {
    let db = database();
    let entry = Entry::new("expression", "bajo el sol");
    let id = db::add(&db, &entry).unwrap();
    crate::learning::refresh(&db).unwrap();
    let query = || db::Search {
        q: Some("bajo el sol".into()),
        min_value: Some(90),
        ..Default::default()
    };
    assert_eq!(db::search(&db, query()).unwrap()["items"], json!([]));
    curate(
        &db,
        json!({"id":id,"revision":0,
        "overrides":{"nonobvious":90}}),
    )
    .unwrap();
    let matches = db::search(&db, query()).unwrap();
    assert_eq!(matches["items"][0]["score"], 90);
    assert_eq!(matches["counts"]["expression"], 1);
    curate(&db, json!({"id":id,"revision":1,"overrides":{}})).unwrap();
    assert_eq!(db::search(&db, query()).unwrap()["items"], json!([]));
}

#[test]
fn vocabulary_is_included_and_grammar_needs_individual_evidence() {
    let db = database();
    import_local(&db, "Los niños quieren comer pan desde 2002.");
    for (kind, text) in [("verb", "comer"), ("word", "pan")] {
        let id = db::find(&db, kind, text, "").unwrap().unwrap();
        let info = &db::detail(&db, id).unwrap()["learning"];
        assert_eq!(info["score"], 100);
        assert_eq!(info["included"], true);
        assert_eq!(info["ratings"], json!({}));
        assert!(curate(&db, json!({"id":id,"revision":0,"overrides":{"reuse":5}})).is_err());
        let saved = curate(&db, json!({"id":id,"revision":0,"notes":"checked"})).unwrap();
        assert_eq!(saved["learning"]["score"], 100);
    }
    let year = db::find(&db, "word", "2002", "").unwrap().unwrap();
    assert_eq!(
        db::detail(&db, year).unwrap()["learning"]["included"],
        false
    );
    let rule = db::add(&db, &Entry::new("grammar", "Regla de prueba")).unwrap();
    crate::learning::refresh(&db).unwrap();
    let info = &db::detail(&db, rule).unwrap()["learning"];
    assert!(info["score"].is_null());
    assert_eq!(info["ratings"], json!({}));
    let partial = curate(
        &db,
        json!({"id":rule,"revision":0,"overrides":{"grammar":50}}),
    )
    .unwrap();
    assert!(partial["learning"]["score"].is_null());
    let rated=curate(&db,json!({"id":rule,"revision":1,"overrides":{"grammar":50,"reuse":80,"nonobvious":70,"production":90,"frequency":60}})).unwrap();
    assert_eq!(rated["learning"]["score"], 74);
}

#[test]
fn retire_editorial_status_preserving_scores_notes_and_history() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.sqlite").to_string_lossy().to_string();
    db::init(&path).unwrap();
    let db = db::open(&path).unwrap();
    let id = db::find(&db, "expression", "papas fritas", "")
        .unwrap()
        .unwrap();
    let item = curate(
        &db,
        json!({"id":id,"revision":0,"notes":"retain","overrides":{"nonobvious":96}}),
    )
    .unwrap();
    db.execute_batch("ALTER TABLE learning ADD COLUMN status TEXT NOT NULL DEFAULT 'excluded';
        UPDATE reviews SET previous=json_set(previous,'$.status','unreviewed'),current=json_set(current,'$.status','excluded');
        UPDATE learning SET local='{}' WHERE id IN (SELECT id FROM entries WHERE kind='verb');
        PRAGMA user_version=5;").unwrap();
    db::init(&path).unwrap();
    db::init(&path).unwrap();
    assert!(
        !db.prepare("SELECT 1 FROM pragma_table_info('learning') WHERE name='status'")
            .unwrap()
            .exists([])
            .unwrap()
    );
    assert_eq!(db::detail(&db, id).unwrap()["learning"], item["learning"]);
}

#[test]
fn expression_value_uses_only_inference_difficulty() {
    let db = database();
    let add = |text| db::add(&db, &Entry::new("expression", text)).unwrap();
    let idiom = add("me caes bien");
    let date = add("desde 2002");
    let unknown = add("una gran mesa verde");
    crate::learning::refresh(&db).unwrap();
    let learning = |id| db::detail(&db, id).unwrap()["learning"].clone();
    assert_eq!(learning(idiom)["score"], 95);
    assert_eq!(learning(date)["score"], 0);
    assert!(learning(unknown)["score"].is_null());
    // Older multi-dimensional estimates remain intact as provenance.
    db.execute(
        "UPDATE learning SET machine=? WHERE id=?",
        rusqlite::params![
            crate::assessment::scores([2, 88, 10, 1, 0]).to_string(),
            idiom
        ],
    )
    .unwrap();
    assert_eq!(learning(idiom)["score"], 88);
    assert_eq!(learning(idiom)["ratings"], json!({"nonobvious":88}));
    assert!(
        curate(
            &db,
            json!({"id":idiom,"revision":0,"overrides":{"frequency":99}})
        )
        .is_err()
    );
    curate(
        &db,
        json!({"id":idiom,"revision":0,"overrides":{"nonobvious":0}}),
    )
    .unwrap();
    assert_eq!(learning(idiom)["score"], 0);
    curate(&db, json!({"id":idiom,"revision":1,"overrides":{}})).unwrap();
    assert_eq!(learning(idiom)["score"], 88);
}

#[test]
fn source_flags_track_exact_occurrences_and_reject_stale_edits() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let store = crate::Store(dir.path().join("issues.sqlite").display().to_string());
    db::init(&store.0)?;
    let source = "¿Sí? Sí, sí.";
    let id = store.write(|db| db::add(db, &Entry::new("sentence", source)))?;
    let save = |value| {
        let change = serde_json::from_value(value)?;
        store.write(|db| crate::issues::edit(db, id, change))
    };
    let issue = json!({"before":"¿Sí? Sí, ", "text":"sí", "reason":"Misprint", "correction":"no"});
    let result = save(json!({"issue":issue}))?;
    assert_eq!(result[0]["before"], "¿Sí? Sí, ");
    assert_eq!(result[0]["correction"], "no");
    assert_eq!(result[0]["automatic"], false);
    let flagged = || {
        store.read(|db| {
            db::library(
                db,
                db::Search {
                    flagged: Some(true),
                    ..Default::default()
                },
            )
        })
    };
    assert_eq!(flagged()?["counts"], json!({"sentence":1}));
    let original = &result[0]["id"];
    assert!(save(json!({"issue":issue})).is_err());
    assert!(
        save(json!({"replace":original,"issue":{"before":"¿Sí? ","text":"no","reason":"test"}}))
            .is_err()
    );
    assert!(save(json!({"issue":{"before":"¿Sí? ","text":"Sí","reason":"  "}})).is_err());
    let changed = save(
        json!({"replace":original,"issue":{"before":"¿Sí? ","text":"Sí, sí","reason":"Two words"}}),
    )?;
    assert!(save(json!({"remove":original})).is_err());
    assert_eq!(changed.as_array().unwrap().len(), 1);
    let detail = store.read(|db| db::detail(db, id))?;
    assert_eq!(detail["issues"], changed);
    assert_eq!(detail["text"], source);
    assert_eq!(save(json!({"remove":changed[0]["id"]}))?, json!([]));
    assert_eq!(flagged()?["items"], json!([]));
    Ok(())
}

#[test]
fn explicit_import_errors_stay_out_of_grammar_and_respect_removals() -> anyhow::Result<()> {
    let db = database();
    let input = Import {
        text: "Rompió el jueves diplomáticas con Cuba.".into(),
        title: None,
    };
    let prepared = import::prepare(&input.text)?;
    let annotations = serde_json::from_value::<Vec<import::Annotations>>(json!([{
        "meaning":"It broke diplomatic ties with Cuba on Thursday.",
        "grammar":[["diplomáticas","Source error: Missing las relaciones."],
                   ["Cuba","Ellipsis is grammatical here."],
                   ["nonexistent","Source error: Not in this sentence."]]
    }]))?;
    let run = || import::run(&db, &input, &prepared, &annotations, None);
    let id = run()?["id"].as_i64().unwrap();
    let detail = db::detail(&db, id)?;
    assert_eq!(detail["issues"].as_array().unwrap().len(), 1);
    let issue = &detail["issues"][0];
    assert_eq!(issue["text"], "diplomáticas");
    assert_eq!(issue["automatic"], true);
    let rules = children(&db, id, "grammar");
    assert!(rules.contains(&"Cuba".to_owned()));
    assert!(!rules.contains(&"diplomáticas".to_owned()));
    crate::issues::edit(
        &db,
        id,
        serde_json::from_value(json!({"remove":issue["id"]}))?,
    )?;
    run()?;
    assert_eq!(db::detail(&db, id)?["issues"], json!([]));
    Ok(())
}

#[test]
fn both_modes_show_the_commit_that_produced_the_page() -> anyhow::Result<()> {
    assert_eq!(crate::build_label(None), "local");
    assert_eq!(crate::build_label(Some("abc123<script>")), "local");
    let dir = env!("CARGO_MANIFEST_DIR");
    let build = crate::build_label(Some("abc123456789abcdef0123456789abcdef012345"));
    let (page, revision) = crate::web_page(dir, build)?;
    assert_eq!(page.matches("Build abc123").count(), 2);
    assert!(!page.contains("{{build}}"));
    assert_ne!(revision, crate::web_page(dir, "000000")?.1);
    Ok(())
}
