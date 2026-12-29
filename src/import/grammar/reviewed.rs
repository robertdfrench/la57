// Patterns reviewed against sentence-level model proposals. Match the
// construction, without relying on a particular article or proper name.
use super::{Construction, Token};

pub(super) fn weekday(s: &str) -> bool {
    matches!(
        s,
        "lunes" | "martes" | "miércoles" | "jueves" | "viernes" | "sábado" | "domingo"
    )
}

pub(super) fn detect(tokens: &[Token], rules: &mut Vec<Construction>) {
    for (i, t) in tokens.iter().enumerate() {
        // Token indices include the punctuation omitted from the input slice.
        let at = |k: usize| tokens.get(i + k).filter(|n| n.index == t.index + k);
        let w = |k| at(k).map_or("", |n| n.word.as_str());
        let pos = |k| at(k).map_or("", |n| n.pos.as_str());
        let feat = |k, f: &str| at(k).is_some_and(|n| n.feats.contains(f));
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
        let head = |mut k| {
            if pos(k) == "DET" {
                k += 1;
            }
            if pos(k) == "ADJ" {
                k += 1;
            }
            k
        };
        let nominal = |k| matches!(pos(head(k)), "NOUN" | "PROPN");
        let indicative = |start: usize| {
            (start..start + 6)
                .map_while(at)
                .take_while(|n| !matches!(n.pos.as_str(), "SCONJ" | "CCONJ"))
                .find(|n| n.is_verb)
                .is_some_and(|n| n.feats.contains("Mood=Ind"))
        };
        if t.pos == "NOUN" && pos(1) == "ADP" {
            if nominal(2) {
                match (t.lemma.as_str(), w(1)) {
                    ("acceso", "a") => add(
                        "Acceso a + sustantivo",
                        "Use a to introduce what someone has access to.",
                    ),
                    ("rechazo", "a") => add(
                        "Rechazo a + sustantivo",
                        "A introduces the object of rejection or opposition.",
                    ),
                    ("respeto", "a") => add(
                        "Respeto a + sustantivo",
                        "A introduces the person or principle being respected.",
                    ),
                    ("respaldo", "a") => add(
                        "Respaldo a + sustantivo",
                        "A introduces the person or proposal receiving support.",
                    ),
                    ("compromiso", "con") => add(
                        "Compromiso con + sustantivo",
                        "Con introduces the person or cause someone is committed to.",
                    ),
                    ("solidaridad", "con") => add(
                        "Solidaridad con + sustantivo",
                        "Con identifies the person or group one stands with.",
                    ),
                    ("solidaridad", "hacia") => add(
                        "Solidaridad hacia + sustantivo",
                        "Hacia directs solidarity toward a person or group.",
                    ),
                    ("escasez", "de") => add(
                        "Escasez de + sustantivo",
                        "De introduces what is in short supply.",
                    ),
                    ("especulación", "sobre") => add(
                        "Especulaciones sobre + sustantivo",
                        "Sobre introduces the topic of speculation.",
                    ),
                    _ => {}
                }
            }
            if w(0) == "importancia" && w(1) == "de" && feat(2, "VerbForm=Inf") {
                add(
                    "Importancia de + infinitivo",
                    "Use de before the action whose importance is being discussed.",
                );
            }
            if w(0) == "derecho" {
                if w(1) == "a" && feat(2, "VerbForm=Inf") {
                    add(
                        "Derecho a + infinitivo",
                        "A introduces the action someone has a right to perform.",
                    );
                }
                if w(1) == "de" && nominal(2) {
                    let mut end = head(2) + 1;
                    if pos(end) == "ADJ" {
                        end += 1;
                    }
                    if w(end) == "a" && feat(end + 1, "VerbForm=Inf") {
                        add(
                            "Derecho a + infinitivo",
                            "A introduces the action someone has a right to perform.",
                        );
                        add(
                            "El derecho de alguien a + infinitivo",
                            "De identifies the right holder and a introduces what they have the right to do.",
                        );
                    }
                }
            }
        }
        if t.pos == "ADP" && nominal(1) {
            match w(0) {
                "sin" => add("Sin + sustantivo", "Sin marks the absence of something."),
                "durante" => add(
                    "Durante + sustantivo",
                    "Durante introduces the period or event during which something happens.",
                ),
                "ante" => add(
                    "Ante + sustantivo",
                    "Ante can mean before someone or in the face of a situation.",
                ),
                "según" => add(
                    "Según + fuente",
                    "Según introduces the source of a statement or information.",
                ),
                "entre" if feat(head(1), "Number=Plur") => add(
                    "Entre + sustantivo plural",
                    "Entre can express a relation between members of a group.",
                ),
                _ => {}
            }
        }
        if w(0) == "en"
            && pos(0) == "ADP"
            && pos(1) == "NUM"
            && w(1)
                .parse::<u16>()
                .is_ok_and(|n| (1000..=2999).contains(&n))
            && !matches!(pos(2), "NOUN" | "NUM")
        {
            add(
                "En + año",
                "Use en before a calendar year to say when something happened.",
            );
        }
        if w(0) == "el" && pos(0) == "DET" {
            if weekday(w(1)) {
                add(
                    "Artículo definido + día de la semana",
                    "El before a weekday can refer to a specific day.",
                );
            }
            if w(1) == "pasado" && weekday(w(2)) {
                add(
                    "El pasado + día de la semana",
                    "Use el pasado before a weekday for its most recent occurrence.",
                );
            }
        }
        if t.pos == "DET" && pos(head(0)) == "NOUN" {
            if w(0) == "cualquier" && feat(head(0), "Number=Sing") {
                add(
                    "Cualquier + sustantivo singular",
                    "Cualquiera shortens to cualquier before a singular noun of either gender.",
                );
            }
            if matches!(w(0), "este" | "esta") {
                add(
                    "Este, esta + sustantivo",
                    "The demonstrative agrees with its noun and can refer back to something just mentioned.",
                );
            }
            if w(0) == "su" && feat(0, "Poss=Yes") {
                add(
                    "Posesivo su + sustantivo",
                    "Su agrees in number with the thing possessed. Context identifies the owner.",
                );
            }
        }
        if pos(0) == "ADJ"
            && pos(1) == "NOUN"
            && i > 0
            && tokens[i - 1].index + 1 == t.index
            && tokens[i - 1].pos == "DET"
        {
            add(
                "Adjetivo antepuesto",
                "Some adjectives precede their noun to highlight a quality or give a particular reading.",
            );
        }
        if w(0) == "no"
            && pos(1) == "NOUN"
            && i > 0
            && tokens[i - 1].index + 1 == t.index
            && tokens[i - 1].pos == "DET"
        {
            add(
                "No + sustantivo",
                "No before a noun can express the absence or rejection of the concept.",
            );
        }
        if w(0) == "e"
            && t.pos == "CCONJ"
            && w(1).trim_start_matches('h').starts_with(['i', 'í'])
            && !w(1).starts_with("hie")
        {
            add(
                "Y → e ante sonido /i/",
                "Y changes to e before the vowel sound /i/, including after a silent h.",
            );
        }
        if matches!(w(0), "incluido" | "incluida" | "incluidos" | "incluidas")
            && nominal(1)
            && ["Number=Sing", "Number=Plur"]
                .iter()
                .any(|f| feat(0, f) && feat(head(1), f))
            && ["Gender=Fem", "Gender=Masc"]
                .iter()
                .any(|f| feat(0, f) && feat(head(1), f))
        {
            add(
                "Incluido + grupo nominal",
                "Incluido introduces an included example and agrees with the noun that follows.",
            );
        }
        if feat(0, "VerbForm=Part") && w(1) == "por" && matches!(pos(head(2)), "PROPN" | "PRON") {
            add(
                "Por + agente del participio",
                "Por can introduce the agent responsible for the action of a participle.",
            );
        }
        if t.is_verb
            && feat(0, "Mood=Ind")
            && feat(0, "Person=1")
            && feat(0, "Number=Plur")
            && t.lemma.ends_with("ar")
            && w(0).ends_with("amos")
            && crate::import::dictionary().is_ok_and(|dict| {
                ["Present indicative", "Preterite"].iter().all(|tense| {
                    crate::verification::verified(dict, w(0), &t.lemma, tense, "nosotros")
                })
            })
        {
            add(
                "Presente y pretérito en -amos",
                "Many -ar verbs share a nosotros form in the present and preterite. Context distinguishes the tenses.",
            );
        }
        if pos(0) == "PRON"
            && matches!(
                w(0),
                "me" | "te" | "nos" | "se" | "lo" | "la" | "los" | "las" | "le" | "les"
            )
            && feat(1, "VerbForm=Fin")
            && at(1).is_some_and(|v| v.lemma == "haber")
            && feat(2, "VerbForm=Part")
        {
            add(
                "Pronombre átono ante el auxiliar",
                "An unstressed object or reflexive pronoun goes before conjugated haber in compound tenses.",
            );
        }
        if w(0) == "porque" && indicative(1) {
            add(
                "Porque + indicativo",
                "Porque introduces a reason presented as fact with the indicative.",
            );
        }
        // Reporting predicates can have a short date adjunct before que.
        // The embedded verb determines the reported mood.
        let q = match (w(1), w(2), w(3)) {
            ("el", "pasado", day) if weekday(day) => 4,
            ("el" | "este", day, _) if weekday(day) => 3,
            _ => 1,
        };
        if t.is_verb
            && feat(0, "VerbForm=Fin")
            && w(q) == "que"
            && matches!(pos(q), "SCONJ" | "PRON")
            && indicative(q + 1)
            && !(i > 0 && tokens[i - 1].word == "no")
        {
            match t.lemma.as_str() {
                "afirmar" => add(
                    "Afirmar que + indicativo",
                    "An affirmative assertion can introduce a reported fact with que and the indicative.",
                ),
                "anunciar" => add(
                    "Anunciar que + indicativo",
                    "Que introduces the content of an announcement presented as fact.",
                ),
                "asegurar" => add(
                    "Asegurar que + indicativo",
                    "Use que and the indicative to report what someone asserts.",
                ),
                "recordar" => add(
                    "Recordar que + indicativo",
                    "Use que and the indicative to recall or point out a fact.",
                ),
                _ => {}
            }
        }
        if w(0) == "después" && w(1) == "de" && w(2) == "que" {
            if i >= 2
                && tokens[i - 2].index + 2 == t.index
                && matches!(tokens[i - 2].pos.as_str(), "NUM" | "DET")
                && matches!(
                    tokens[i - 1].lemma.as_str(),
                    "hora" | "día" | "semana" | "mes" | "año"
                )
            {
                add(
                    "Cantidad de tiempo + después de que",
                    "Put the elapsed time before después de que to locate an event relative to another.",
                );
            }
            if (3..7)
                .map_while(at)
                .find(|n| n.is_verb)
                .is_some_and(|n| n.feats.contains("Mood=Sub") && n.feats.contains("Tense=Imp"))
            {
                add(
                    "Después de que + imperfect subjunctive",
                    "In reporting past events, después de que may introduce a past subjunctive, especially in formal writing.",
                );
            }
        }
    }
}
