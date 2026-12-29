use esmorph::{Dictionary, Source};

// Match the library's slot labels to Universal Dependencies features.
// The two endings of the imperfect subjunctive share one feature bundle.
fn matches_slot(tag: esmorph::UdTag<'_>, tense: &str, person: &str) -> bool {
    if tense == "Nonfinite" {
        return match person {
            "Gerund" => tag.feat("VerbForm") == Some("Ger"),
            "Past participle" => tag.feat("VerbForm") == Some("Part"),
            _ => false,
        };
    }
    let (p, n) = match person {
        "yo" => ("1", "Sing"),
        "tú" => ("2", "Sing"),
        "él / ella / usted" | "usted" => ("3", "Sing"),
        "nosotros" => ("1", "Plur"),
        "ellos / ellas / ustedes" | "ustedes" => ("3", "Plur"),
        _ => return false,
    };
    let (m, t) = match tense {
        "Present indicative" => ("Ind", Some("Pres")),
        "Imperfect indicative" => ("Ind", Some("Imp")),
        "Preterite" => ("Ind", Some("Past")),
        "Future indicative" => ("Ind", Some("Fut")),
        "Conditional" => ("Cnd", None),
        "Present subjunctive" | "Negative imperative" => ("Sub", Some("Pres")),
        "Imperfect subjunctive (ra)" | "Imperfect subjunctive (se)" => ("Sub", Some("Imp")),
        "Future subjunctive" => ("Sub", Some("Fut")),
        "Affirmative imperative" => ("Imp", None),
        _ => return false,
    };
    tag.feat("Person") == Some(p)
        && tag.feat("Number") == Some(n)
        && tag.feat("Mood") == Some(m)
        && t.is_none_or(|v| tag.feat("Tense") == Some(v))
}

pub fn verified(dict: &Dictionary, word: &str, lemma: &str, tense: &str, person: &str) -> bool {
    let bare = if tense == "Negative imperative" {
        word.strip_prefix("no ").unwrap_or("")
    } else {
        word
    };
    dict.analyze(bare).iter().any(|a| {
        a.source == Source::Dictionary
            && a.word == bare
            && a.lemma == lemma
            && dict.ud_tag(a.ud).is_some_and(|t| {
                matches!(t.pos(), "VERB" | "AUX") && matches_slot(t, tense, person)
            })
    })
}
