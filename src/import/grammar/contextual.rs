// Local evidence for the second grammar review. Only explicit punctuation
// rules may cross a gap between tokens.
use super::{Construction, Token, reviewed::weekday};

fn title(lemma: &str) -> bool {
    matches!(
        lemma,
        "presidente"
            | "presidenta"
            | "expresidente"
            | "gobernador"
            | "gobernadora"
            | "secretario"
            | "secretaria"
            | "ministro"
            | "ministra"
            | "director"
            | "directora"
            | "canciller"
            | "senador"
            | "senadora"
            | "doctor"
            | "doctora"
            | "alcalde"
            | "alcaldesa"
            | "diputado"
            | "diputada"
            | "fiscal"
    )
}

pub(super) fn detect(tokens: &[Token], rules: &mut Vec<Construction>) {
    for (i, t) in tokens.iter().enumerate() {
        let at = |k: usize| tokens.get(i + k).filter(|n| n.index == t.index + k);
        let word = |k| at(k).map_or("", |n| n.word.as_str());
        let pos = |k| at(k).map_or("", |n| n.pos.as_str());
        let lemma = |k| at(k).map_or("", |n| n.lemma.as_str());
        let feat = |k, f: &str| at(k).is_some_and(|n| n.feats.contains(f));
        let noun = |k| matches!(pos(k), "NOUN" | "PROPN");
        let verb = |k| at(k).is_some_and(|n| n.is_verb);
        let mut add = |name: &'static str, meaning: &'static str| {
            if !rules.iter().any(|r| r.name == name) {
                rules.push(Construction {
                    name,
                    meaning,
                    phrase: None,
                    compound: false,
                });
            }
        };
        if pos(0) == "ADV"
            && matches!(
                word(0),
                "muy"
                    | "sumamente"
                    | "bastante"
                    | "tan"
                    | "demasiado"
                    | "extremadamente"
                    | "más"
                    | "menos"
            )
            && pos(1) == "ADJ"
        {
            add(
                "Adverbio de grado + adjetivo",
                "An invariable adverb modifies the degree of the adjective that follows.",
            );
        }
        if pos(0) == "ADJ"
            && matches!(word(1), "y" | "e" | "o" | "u")
            && pos(2) == "ADJ"
            && ["Number=Sing", "Number=Plur"]
                .iter()
                .any(|f| feat(0, f) && feat(2, f))
        {
            add(
                "Coordinación de adjetivos",
                "A conjunction joins adjectives in parallel. Each normally agrees with the noun it describes.",
            );
        }
        if word(0) == "con" && pos(1) == "DET" && feat(1, "PronType=Dem") && pos(2) == "NOUN" {
            add(
                "Con + demostrativo + sustantivo",
                "Use con followed by a demonstrative and its noun to refer to a specific person, thing or circumstance.",
            );
        }
        if matches!(word(0), "este" | "esta")
            && pos(0) == "DET"
            && (weekday(word(1))
                || matches!(
                    word(1),
                    "mañana" | "tarde" | "noche" | "semana" | "mes" | "año"
                ))
            && (i == 0 || tokens[i - 1].pos != "ADP")
            && (i > 0 && tokens[i - 1].index + 1 == t.index && tokens[i - 1].is_verb || verb(2))
        {
            add(
                "Complemento temporal sin preposición",
                "A time phrase such as este lunes can locate an event without a preposition.",
            );
        }
        if matches!(pos(0), "NUM" | "DET")
            && matches!(
                lemma(1),
                "día" | "hora" | "semana" | "mes" | "año" | "minuto"
            )
            && word(2) == "después"
            && word(3) != "de"
        {
            add(
                "Cantidad de tiempo + después",
                "A time interval before después tells how much later something happens.",
            );
        }
        if word(0) == "en"
            && pos(1) == "PROPN"
            && (2..=5).any(|k| {
                word(k) == "en"
                    && (1..k).all(|j| pos(j) == "PROPN")
                    && word(k + 1)
                        .parse::<usize>()
                        .is_ok_and(|year| (1000..=2999).contains(&year))
            })
        {
            add(
                "En + lugar y en + año",
                "En can introduce both a location and a year, repeated before each complement.",
            );
        }
        if pos(0) == "NOUN" && title(lemma(0)) {
            let k = if pos(1) == "ADJ" { 2 } else { 1 };
            if pos(k) == "PROPN" {
                add(
                    "Título seguido de nombre propio",
                    "A title can directly precede the name that identifies its holder.",
                );
            } else if let Some(n) = tokens.get(i + k)
                && n.punctuation_before == ","
                && n.pos == "PROPN"
            {
                let length = tokens[i + k..]
                    .iter()
                    .enumerate()
                    .take_while(|(j, x)| x.index == n.index + j && x.pos == "PROPN")
                    .count();
                if tokens
                    .get(i + k + length)
                    .is_some_and(|x| x.punctuation_before == ",")
                {
                    add(
                        "Aposición entre comas",
                        "A name set off by commas supplies extra information about the person just mentioned.",
                    );
                }
            }
        }
        if pos(0) == "NOUN"
            && pos(1) == "NOUN"
            && feat(0, "Number=Plur")
            && feat(1, "Number=Sing")
            && matches!(
                word(1),
                "cisterna" | "clave" | "modelo" | "piloto" | "sede" | "bomba" | "fantasma"
            )
        {
            add(
                "Sustantivo en aposición especificativa",
                "A second noun can specify a type and remain singular after a plural noun.",
            );
        }
        if word(0) == "como"
            && pos(1) == "NOUN"
            && (title(lemma(1))
                || matches!(
                    lemma(1),
                    "jefe"
                        | "jurado"
                        | "comandante"
                        | "profesor"
                        | "maestro"
                        | "mesero"
                        | "cocinero"
                ))
        {
            add(
                "Como + sustantivo de función",
                "Como can introduce a role or occupation directly, without an article.",
            );
        }
        if pos(0) == "DET"
            && feat(0, "Poss=Yes")
            && pos(1) == "NOUN"
            && matches!(word(2), "y" | "e" | "o")
            && feat(3, "Poss=Yes")
            && pos(4) == "NOUN"
        {
            add(
                "Posesivo ante sustantivos coordinados",
                "Each coordinated noun can take its own possessive, agreeing with the thing possessed.",
            );
        }
        // Additional constructions found by comparing the short and long
        // responses. Check the governed preposition and its complement.
        if t.expansion
            .as_ref()
            .is_some_and(|(s, len)| s == "al" && feat(*len, "VerbForm=Inf"))
        {
            add(
                "Al + infinitivo",
                "Al followed by an infinitive often means when or upon doing something. It can also indicate a cause.",
            );
        }
        if !t.is_verb {
            continue;
        }
        if t.lemma == "consistir" && word(1) == "en" && feat(2, "VerbForm=Inf") {
            add(
                "Consistir en + infinitivo",
                "Use en before the infinitive to describe what an activity involves.",
            );
        }
        if t.lemma == "contribuir" && word(1) == "a" && (noun(2) || pos(2) == "DET" && noun(3)) {
            add(
                "Contribuir a + sustantivo",
                "A introduces what the subject contributes to.",
            );
        }
        if t.lemma == "contar"
            && word(1) == "con"
            && (pos(2) == "NUM" || word(2) == "alrededor" && word(3) == "de" && pos(4) == "NUM")
        {
            add(
                "Contar con + cantidad",
                "Contar con followed by a quantity describes how much or how many are available.",
            );
        }
        if feat(0, "VerbForm=Fin")
            && matches!(
                t.lemma.as_str(),
                "decir"
                    | "escribir"
                    | "preguntar"
                    | "declarar"
                    | "asegurar"
                    | "señalar"
                    | "afirmar"
                    | "añadir"
                    | "informar"
                    | "indicar"
                    | "explicar"
                    | "responder"
                    | "agregar"
                    | "precisar"
                    | "sostener"
                    | "advertir"
                    | "anunciar"
                    | "reiterar"
            )
        {
            if matches!(
                t.punctuation_before.as_str(),
                "”," | "»," | "’," | "\"," | ",\"" | ",”" | "',"
            ) {
                add(
                    "Discurso directo con verbo pospuesto",
                    "A reporting verb after the closing quotation identifies the speech or its speaker.",
                );
            }
            if word(1) == "que"
                && pos(1) == "SCONJ"
                && feat(0, "Mood=Ind")
                && (feat(0, "Tense=Past") || feat(0, "Tense=Imp"))
                && let Some(n) = (2..=10)
                    .map_while(at)
                    .take_while(|x| !matches!(x.pos.as_str(), "SCONJ" | "CCONJ"))
                    .find(|x| x.is_verb && x.feats.contains("VerbForm=Fin"))
                && n.feats.contains("Mood=Ind")
            {
                if n.feats.contains("Tense=Pres") {
                    add(
                        "Presente en el discurso indirecto",
                        "A reported statement may stay in the present after a past reporting verb.",
                    );
                } else if n.feats.contains("Tense=Fut") {
                    add(
                        "Futuro en el discurso indirecto",
                        "A future form inside reported speech can refer to something still to come.",
                    );
                }
            }
        }
        if t.lemma == "confirmar"
            && word(1) == "a"
            && pos(2) == "PROPN"
            && (3..=6).any(|k| {
                (2..k).all(|j| pos(j) == "PROPN") && word(k) == "que" && feat(k + 1, "Mood=Ind")
            })
        {
            add(
                "Confirmar a alguien que + indicativo",
                "A introduces who receives the confirmation. Que introduces what is confirmed.",
            );
        }
        if t.lemma == "estar" {
            let adj = if pos(1) == "ADV" { 2 } else { 1 };
            if lemma(adj) == "consciente"
                && word(adj + 1) == "de"
                && (noun(adj + 2) || pos(adj + 2) == "DET" && noun(adj + 3))
            {
                add(
                    "Estar consciente de + sustantivo",
                    "De introduces what someone is aware of.",
                );
            }
        }
        if t.lemma == "ser" && (pos(1) == "NOUN" || pos(1) == "DET" && pos(2) == "NOUN") {
            if pos(1) == "NOUN" {
                add(
                    "Ser + sustantivo sin artículo",
                    "A bare noun after ser can classify the subject or describe a role.",
                );
            } else {
                add(
                    "Ser + sustantivo",
                    "Ser connects a subject with a noun phrase that identifies or classifies it.",
                );
            }
        }
        if t.lemma == "preparar"
            && i > 0
            && tokens[i - 1].index + 1 == t.index
            && tokens[i - 1].feats.contains("Reflex=Yes")
            && word(1) == "para"
            && (noun(2) || pos(2) == "DET" && noun(3))
        {
            add(
                "Prepararse para + situación",
                "Para introduces the event or situation someone prepares for.",
            );
        }
        if feat(0, "VerbForm=Fin")
            && matches!(word(1), "y" | "e" | "o")
            && verb(2)
            && feat(2, "VerbForm=Fin")
            && ["Person=1", "Person=2", "Person=3"]
                .iter()
                .any(|f| feat(0, f) && feat(2, f))
            && ["Number=Sing", "Number=Plur"]
                .iter()
                .any(|f| feat(0, f) && feat(2, f))
        {
            add(
                "Coordinación de predicados",
                "A conjunction can connect two predicates without repeating the subject.",
            );
        }
    }
}
