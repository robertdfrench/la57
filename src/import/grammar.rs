mod contextual;
mod reviewed;
use super::{Token, db};

pub(super) struct Construction {
    pub(super) name: &'static str,
    pub(super) meaning: &'static str,
    pub(super) phrase: Option<String>,
    pub(super) compound: bool,
}

// Only collapse equivalent names. More specific rules keep their own identity.
const GROUPS: &[&[&str]] = &[
    &[
        "Incluido + grupo nominal",
        "Incluido + sustantivo",
        "incluido/a + noun",
        "Incluido + noun",
        "Incluidas + noun phrase",
    ],
    &[
        "Posesivo su + sustantivo",
        "Su + sustantivo",
        "Su + noun",
        "Posesivo su + noun",
    ],
    &["Según + fuente", "Según + source"],
    &[
        "El pasado + día de la semana",
        "El pasado + day of the week",
    ],
    &["Y → e ante sonido /i/", "Y → e"],
    &[
        "Derecho a + infinitivo",
        "Derecho a + infinitive",
        "El derecho a + infinitivo",
        "El derecho a + infinitive",
    ],
    &[
        "El derecho de alguien a + infinitivo",
        "El derecho de alguien a + infinitive",
        "Derecho de alguien a + infinitive",
        "Derecho de alguien a + infinitivo",
    ],
    &[
        "Importancia de + infinitivo",
        "Importancia de + infinitive",
        "La importancia de + infinitivo",
        "La importancia de + infinitive",
    ],
    &["Agradecer a alguien algo", "Agradecer algo a alguien"],
    &[
        "Solidaridad con + sustantivo",
        "Solidaridad con + persona o grupo",
        "Solidaridad con + noun",
    ],
    &[
        "Solidaridad hacia + sustantivo",
        "Solidaridad hacia + grupo",
        "Solidaridad hacia + noun",
    ],
    &[
        "Presente con valor futuro",
        "Presente con referencia futura",
        "Presente de indicativo con referencia futura",
    ],
    &[
        "Titulares sin artículo",
        "Omisión del artículo en titulares",
    ],
    &[
        "Discurso directo con verbo pospuesto",
        "Verbo de declaración pospuesto",
    ],
    &["Nombre propio en aposición", "Aposición de nombre propio"],
    &["Trasladar algo a + destino", "Trasladar algo a + lugar"],
    &[
        "Estar + gerund",
        "Estar + gerundio",
        "Present progressive",
        "Presente progresivo",
    ],
    &[
        "Haber + participle",
        "Haber + participio",
        "Haber + past participle",
    ],
    &[
        "Noun–adjective agreement",
        "Noun-adjective agreement",
        "Adjective agreement",
        "Concordancia nominal",
        "Concordancia de género y número",
    ],
    &[
        "Subject–verb agreement",
        "Subject-verb agreement",
        "Concordancia sujeto-verbo",
    ],
    &["Personal a", "A personal", "La a personal"],
    &["Passive se", "Se pasivo", "Pasiva refleja"],
    &[
        "Preterite",
        "Pretérito perfecto simple",
        "Pretérito indefinido",
    ],
    &["Simple future", "Futuro simple"],
    &["Direct object pronouns", "Pronombres de objeto directo"],
    &["Indirect object pronouns", "Pronombres de objeto indirecto"],
    &[
        "Subject pronoun omission",
        "Sujeto tácito",
        "Sujeto omitido",
    ],
];

pub(crate) fn aliases(name: &str) -> Vec<String> {
    let key = db::normalize(name);
    if let Some(group) = GROUPS
        .iter()
        .find(|g| g.iter().any(|x| x.to_lowercase() == key))
    {
        return group.iter().map(|x| x.to_string()).collect();
    }
    for (primary, other) in [
        ("+ infinitive", "+ infinitivo"),
        ("+ gerund", "+ gerundio"),
        ("+ participle", "+ participio"),
        ("+ sustantivo", "+ noun"),
        ("+ indicativo", "+ indicative"),
    ] {
        if let Some(stem) = key
            .strip_suffix(primary)
            .or_else(|| key.strip_suffix(other))
        {
            let stem = name
                .trim()
                .rsplit_once('+')
                .map_or(stem, |x| x.0)
                .trim_end();
            return vec![format!("{stem} {primary}"), format!("{stem} {other}")];
        }
    }
    vec![name.trim().into()]
}

pub(super) fn canonical(name: &str) -> String {
    db::normalize(&aliases(name)[0])
}

// Detect constructions from the same contextual tags used for insertion.
// A punctuation mark or excluded token breaks adjacency.
pub(super) fn constructions(tokens: &[Token]) -> Vec<Construction> {
    let mut rules = Vec::new();
    for (i, t) in tokens.iter().enumerate() {
        let at = |offset: usize| {
            tokens
                .get(i + offset)
                .filter(|n| n.index == t.index + offset)
        };
        let w = |k| at(k).map_or("", |n| n.word.as_str());
        let has = |k, feature: &str| at(k).is_some_and(|n| n.feats.contains(feature));
        let inf = |k| has(k, "VerbForm=Inf");
        let ger = has(1, "VerbForm=Ger");
        let mut add = |name, meaning, length: usize, compound| {
            let phrase = (length > 0).then(|| (0..length).map(w).collect::<Vec<_>>().join(" "));
            rules.push(Construction {
                name,
                meaning,
                phrase,
                compound,
            });
        };
        if let Some((word, _)) = &t.expansion {
            match word.as_str() {
                "al" => add(
                    "A + el → al",
                    "Contract a and the masculine singular article el to al.",
                    0,
                    false,
                ),
                "del" => add(
                    "De + el → del",
                    "Contract de and the masculine singular article el to del.",
                    0,
                    false,
                ),
                _ if t.is_verb => add(
                    "Attached object pronouns",
                    "Object pronouns attach to infinitives, gerunds and affirmative commands.",
                    0,
                    false,
                ),
                _ => {}
            }
        }
        if t.diminutive.is_some() {
            add(
                "Diminutive",
                "A diminutive can signal small size, affection or emphasis.",
                0,
                false,
            );
        }
        if t.object_meaning().is_some() {
            add(
                "Direct object pronouns",
                "A pronoun replaces the person or thing directly affected by the verb.",
                0,
                false,
            );
        }
        if t.is_verb && has(0, "Mood=Sub") && has(0, "Tense=Imp") {
            add(
                "Imperfect subjunctive",
                "A past subjunctive form used in subordinate clauses or hypothetical situations.",
                0,
                false,
            );
        }
        if w(0) == "ojalá" && w(1) == "que" && has(2, "Mood=Sub") {
            add(
                "Ojalá que + subjunctive",
                "Use the subjunctive to express a hope or wish.",
                0,
                false,
            );
        }
        if t.pos == "ADP" && w(0) == "para" && inf(1) {
            add(
                "Para + infinitive",
                "To express the purpose of an action.",
                0,
                false,
            );
        }
        if t.pos == "PRON" && has(0, "PronType=Rel") {
            add(
                "Relative clause",
                "A relative pronoun links a clause to the noun it describes.",
                0,
                false,
            );
        }
        if t.is_verb && has(0, "Mood=Ind") && has(0, "Tense=Fut") {
            add(
                "Simple future",
                "The future indicative expresses a prediction, intention or conjecture.",
                0,
                false,
            );
        }
        if t.is_verb && has(0, "Mood=Ind") && has(0, "Tense=Past") {
            add(
                "Preterite",
                "The preterite presents a past event as completed.",
                0,
                false,
            );
        }
        if t.pos == "ADJ"
            && has(0, "VerbForm=Part")
            && i > 0
            && tokens[i - 1].index + 1 == t.index
            && (matches!(tokens[i - 1].pos.as_str(), "NOUN" | "PROPN")
                || (tokens[i - 1].guessed && !tokens[i - 1].is_verb && tokens[i - 1].pos == "VERB"))
        {
            add(
                "Participial adjective",
                "A participle modifies a noun and agrees with it.",
                0,
                false,
            );
        }
        if t.pos == "NOUN"
            && at(1).is_some_and(|n| n.pos == "ADJ")
            && ["Gender=Fem", "Gender=Masc"]
                .iter()
                .any(|f| has(0, f) && has(1, f))
            && ["Number=Sing", "Number=Plur"]
                .iter()
                .any(|f| has(0, f) && has(1, f))
        {
            add(
                "Noun–adjective agreement",
                "An adjective agrees with its noun in gender and number.",
                0,
                false,
            );
        }
        if t.is_verb
            && has(0, "Person=3")
            && (has(0, "Mood=Imp")
                || (i == 0
                    && matches!(w(0), "disculpe" | "perdone" | "pase" | "permítame")
                    && (w(1).is_empty() || w(1) == "usted")))
        {
            add(
                "Formal imperative",
                "Address usted or ustedes with a present subjunctive form used as a command.",
                0,
                false,
            );
        }
        if w(0) == "si"
            && i == 0
            && tokens
                .iter()
                .skip(1)
                .any(|n| n.is_verb && n.feats.contains("VerbForm=Fin"))
        {
            if tokens.iter().any(|n| n.feats.contains("Mood=Cnd"))
                && tokens.iter().any(|n| n.feats.contains("Mood=Sub"))
            {
                add(
                    "Si + subjunctive + conditional",
                    "A hypothetical condition takes the subjunctive and its result takes the conditional.",
                    0,
                    false,
                );
            } else if tokens
                .iter()
                .skip(1)
                .find(|n| n.is_verb)
                .is_some_and(|n| n.feats.contains("Mood=Ind"))
            {
                add(
                    "Si + indicative",
                    "An indicative si clause sets a possible condition.",
                    0,
                    false,
                );
            }
        }
        if matches!(w(0), "después" | "luego" | "antes") && w(1) == "de" && w(2) == "que" {
            add(
                "Temporal clause with de que",
                "A time expression ending in de que introduces a finite subordinate clause.",
                0,
                false,
            );
        }
        if w(0) == "mientras" && w(1) == "que" {
            add(
                "Mientras que",
                "Connect simultaneous events or contrast two statements.",
                0,
                false,
            );
        }
        if w(0) == "no" && (1..=10).any(|j| w(j) == "ni") {
            add(
                "No … ni",
                "A single negative extends to another item with ni.",
                0,
                false,
            );
        }
        if t.pos == "PRON" && at(1).is_some_and(|n| n.is_verb) {
            let next = &tokens[i + 1];
            if w(0) == "se"
                && has(1, "Number=Plur")
                && matches!(
                    next.lemma.as_str(),
                    "vender"
                        | "alquilar"
                        | "rentar"
                        | "comprar"
                        | "ofrecer"
                        | "necesitar"
                        | "fabricar"
                )
                && at(2).is_some_and(|n| n.pos == "NOUN")
                && has(2, "Number=Plur")
            {
                add(
                    "Passive se",
                    "Se plus a verb agreeing with the thing affected expresses a passive meaning.",
                    0,
                    false,
                );
            }
            if matches!(w(0), "me" | "te" | "se" | "nos")
                && has(0, "Reflex=Yes")
                && matches!(
                    next.lemma.as_str(),
                    "lavar" | "vestir" | "peinar" | "bañar" | "afeitar" | "preparar"
                )
                && ["Person=1", "Person=2", "Person=3"]
                    .iter()
                    .any(|f| has(0, f) && has(1, f))
            {
                add(
                    "Reflexive pronoun + verb",
                    "The subject acts on itself.",
                    0,
                    false,
                );
            }
            if w(0) == "se" && next.lemma == "negar" && w(2) == "a" && inf(3) {
                add(
                    "Negarse a + infinitive",
                    "To refuse to do something.",
                    0,
                    false,
                );
            }
        }
        if t.is_verb
            && matches!(
                t.lemma.as_str(),
                "ver" | "visitar" | "atender" | "conocer" | "saludar" | "ayudar" | "buscar"
            )
            && w(1) == "a"
        {
            let object = if at(2).is_some_and(|n| n.pos == "DET") {
                3
            } else {
                2
            };
            if at(object).is_some_and(|n| {
                matches!(
                    n.lemma.as_str(),
                    "cliente"
                        | "madre"
                        | "padre"
                        | "persona"
                        | "hijo"
                        | "amigo"
                        | "hermano"
                        | "maestro"
                        | "doctor"
                ) || matches!(n.word.as_str(), "él" | "ella" | "ellos" | "ellas")
                    || (n.pos == "PROPN"
                        && matches!(
                            t.lemma.as_str(),
                            "saludar" | "ayudar" | "ver" | "conocer" | "buscar" | "atender"
                        ))
            }) {
                add(
                    "Personal a",
                    "Use a before a specific person who is a direct object.",
                    0,
                    false,
                );
            }
        }
        if t.lemma == "corresponder" && w(1) == "a" && (2..=8).any(inf) {
            add(
                "Corresponder a alguien + infinitive",
                "It falls to someone to perform the action expressed by the infinitive.",
                0,
                false,
            );
        }
        if t.is_verb
            && t.lemma == "haber"
            && (w(0) == "hay" || inf(0) || has(0, "Person=3") && has(0, "Number=Sing"))
            && (at(1).is_some_and(|n| n.pos == "NOUN")
                || at(1).is_some_and(|n| n.pos == "DET") && at(2).is_some_and(|n| n.pos == "NOUN"))
        {
            add(
                "Impersonal haber",
                "Use singular haber to express existence, even with a plural noun.",
                0,
                false,
            );
        }
        if w(0) == "si"
            && has(1, "VerbForm=Fin")
            && tokens[..i]
                .iter()
                .rev()
                .take(6)
                .find(|n| n.is_verb)
                .is_some_and(|n| {
                    matches!(
                        n.lemma.as_str(),
                        "decidir" | "preguntar" | "averiguar" | "desconocer" | "saber"
                    )
                })
        {
            add(
                "Indirect yes/no question with si",
                "Si introduces a question meaning whether or if.",
                0,
                false,
            );
        }
        if t.pos == "PROPN"
            && i < 3
            && tokens[..i]
                .iter()
                .all(|n| matches!(n.pos.as_str(), "DET" | "PROPN"))
            && w(1) == "y"
        {
            let next = if has(2, "PronType=Art") { 3 } else { 2 };
            if at(next).is_some_and(|n| n.pos == "PROPN") && has(next + 1, "VerbForm=Fin") {
                add(
                    "Compound subject",
                    "Subjects joined by y normally take a plural verb. A singular verb may treat them as a unit.",
                    0,
                    false,
                );
            }
        }
        if !t.is_verb {
            continue;
        }
        match (t.lemma.as_str(), w(1)) {
            ("gustar", _) => add(
                "The gustar construction",
                "Use an indirect object pronoun to say who likes something.",
                0,
                false,
            ),
            ("acabar", "de") if inf(2) => add(
                "Acabar de + infinitive",
                "To have just done something.",
                3,
                false,
            ),
            ("tener", "que") if inf(2) => add(
                "Tener que + infinitive",
                "To have to do something.",
                3,
                false,
            ),
            ("volver", "a") if inf(2) => {
                add("Volver a + infinitive", "To do something again.", 3, false)
            }
            ("ir", "a") if inf(2) => {
                add("Ir a + infinitive", "To be going to do something.", 3, true)
            }
            ("estar", _) if ger => add("Estar + gerund", "An action in progress.", 2, true),
            ("haber", _) if has(1, "VerbForm=Part") => add(
                "Haber + participle",
                "A compound tense formed with haber and the past participle.",
                2,
                true,
            ),
            ("seguir", _) if ger => add("Seguir + gerund", "To keep doing something.", 2, true),
            ("continuar", _) if ger => add(
                "Continuar + gerund",
                "To continue doing something.",
                2,
                true,
            ),
            ("venir", _) if ger => add(
                "Venir + gerund",
                "An action that has been developing over time.",
                2,
                true,
            ),
            ("poder", _) if inf(1) => add(
                "Poder + infinitive",
                "To be able to do something.",
                0,
                false,
            ),
            ("saber", _) if inf(1) => add(
                "Saber + infinitive",
                "To know how to do something.",
                0,
                false,
            ),
            ("deber", _) if inf(1) => add(
                "Deber + infinitive",
                "To express an obligation or expectation.",
                0,
                false,
            ),
            ("llamar", "a") if inf(2) => {
                add("Llamar a + infinitive", "To call for an action.", 0, false)
            }
            ("tener", "hambre") => add("Tener hambre", "To be hungry.", 2, false),
            ("tener", "sed") => add("Tener sed", "To be thirsty.", 2, false),
            ("echar", "de") if w(2) == "menos" => {
                add("Echar de menos", "To miss someone or something.", 3, false)
            }
            _ => {}
        }
    }
    reviewed::detect(tokens, &mut rules);
    contextual::detect(tokens, &mut rules);
    rules
}

// Use surface forms, with original adjacency, to ask for a phrase gloss
// without having the model rediscover each noun group.
pub(super) fn collocations(tokens: &[Token]) -> Vec<String> {
    let mut result = Vec::new();
    for (i, t) in tokens.iter().enumerate() {
        let at = |offset: usize| {
            tokens
                .get(i + offset)
                .filter(|n| n.index == t.index + offset && n.expansion.is_none())
        };
        let noun = |offset| at(offset).is_some_and(|n| n.pos == "NOUN");
        let adjective = |offset| at(offset).is_some_and(|n| n.pos == "ADJ");
        let length = if noun(0) && adjective(1) {
            2
        } else if noun(0)
            && at(1).is_some_and(|n| n.word == "de")
            && at(2).is_some_and(|n| n.feats.contains("PronType=Art"))
            && noun(3)
        {
            4
        } else if (t.is_verb && t.feats.contains("VerbForm=Inf")
            || t.word == "sin" && t.pos == "ADP")
            && noun(1)
            && adjective(2)
        {
            3
        } else {
            continue;
        };
        result.push(
            tokens[i..i + length]
                .iter()
                .map(|n| n.word.as_str())
                .collect::<Vec<_>>()
                .join(" "),
        );
    }
    result
}
