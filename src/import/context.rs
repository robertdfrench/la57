// Short local cues for frequent polysemes. Leave uncertain readings to the
// contextual pass. A cue selects a separate entry even if a generic one exists.
use super::Token;

#[derive(Clone, Copy)]
pub(super) struct Reading {
    pub key: &'static str,
    pub gloss: &'static str,
}

// In “Cuídate, viejo” the comma separates a form of address from the
// command. esMorph splits attached pronouns off the imperative verb.
fn after_command(row: &[Token], i: usize) -> bool {
    i + 1 == row.len()
        && row[i].punctuation_before == ","
        && row[..i]
            .iter()
            .rev()
            .take(3)
            .find(|t| t.pos != "PRON")
            .is_some_and(|t| t.feats.contains("Mood=Imp"))
}

// esMorph can choose an adjective for a Mexican noun in a determiner
// phrase. Apply overrides only with an explicit local cue.
pub(super) fn refine(row: &mut [Token]) {
    for i in 0..row.len() {
        let prev = i
            .checked_sub(1)
            .and_then(|j| row.get(j))
            .filter(|t| t.index + 1 == row[i].index);
        let next = row.get(i + 1).filter(|t| t.index == row[i].index + 1);
        let weather = || {
            row[i.saturating_sub(8)..(i + 9).min(row.len())]
                .iter()
                .any(|t| {
                    matches!(
                        t.lemma.as_str(),
                        "temperatura" | "clima" | "frío" | "lluvia" | "nevada" | "invierno"
                    )
                })
        };
        let correction = match row[i].word.as_str() {
            "viejo" if after_command(row, i) => Some(("NOUN", "viejo")),
            "bajo" if next.is_some_and(|n| n.word == "custodia") => Some(("ADP", "bajo")),
            "indagatoria" | "indagatorias"
                if prev.is_some_and(|n| n.pos == "DET")
                    && !next.is_some_and(|n| n.pos == "NOUN") =>
            {
                Some(("NOUN", "indagatoria"))
            }
            "heladas"
                if prev.is_some_and(|n| n.pos == "CCONJ" || n.pos == "DET")
                    && weather()
                    && !next.is_some_and(|n| n.pos == "NOUN") =>
            {
                Some(("NOUN", "helada"))
            }
            "crecientes" if next.is_some_and(|n| n.pos == "NOUN") => Some(("ADJ", "creciente")),
            "hechizos"
                if prev.is_some_and(|n| n.lemma == "ser")
                    && next.is_some_and(|n| n.word == "y")
                    && row.get(i + 2).is_some_and(|n| n.pos == "ADJ") =>
            {
                Some(("ADJ", "hechizo"))
            }
            "sureste"
                if prev.is_some_and(|n| {
                    matches!(
                        n.lemma.as_str(),
                        "costa" | "zona" | "región" | "extremo" | "sector"
                    )
                }) =>
            {
                Some(("ADJ", "sureste"))
            }
            _ => None,
        };
        if let Some((pos, lemma)) = correction {
            let t = &mut row[i];
            t.pos = pos.into();
            t.lemma = lemma.into();
            t.is_verb = false;
            t.guessed = false;
        }
    }
}

pub(super) fn select(row: &[Token], i: usize) -> Option<Reading> {
    let token = &row[i];
    let prev = i
        .checked_sub(1)
        .and_then(|j| row.get(j))
        .filter(|t| t.index + 1 == token.index)
        .map_or("", |n| n.word.as_str());
    let next = row
        .get(i + 1)
        .filter(|t| t.index == token.index + 1)
        .map_or("", |n| n.word.as_str());
    let fixed = match (token.word.as_str(), token.pos.as_str()) {
        ("viejo", "NOUN") if after_command(row, i) => Some(("direct address", "old man")),
        ("sureste", "ADJ") => Some(("directional", "southeastern")),
        ("sureste", "NOUN") => Some(("direction", "southeast")),
        ("bajo", "ADP") => Some(("preposition", "under")),
        ("partido", "PROPN")
            if matches!(
                next,
                "verde" | "político" | "revolucionario" | "acción" | "del"
            ) =>
        {
            Some(("politics", "political party"))
        }
        ("indagatorias", "NOUN") => Some(("", "investigations, inquiries")),
        ("indagatoria", "NOUN") => Some(("", "investigation, inquiry")),
        ("heladas", "NOUN") => Some(("", "frost, freezes")),
        ("pueblos", "NOUN") if matches!(next, "originarios" | "indígenas") => {
            Some(("population", "peoples"))
        }
        _ => None,
    };
    if let Some((key, gloss)) = fixed {
        return Some(Reading { key, gloss });
    }
    if token.pos != "NOUN" {
        return None;
    }
    // Assign nearby cues to the closest occurrence. Ignore equidistant cues.
    let mut start = i.saturating_sub(6);
    let mut end = row.len().min(i + 7);
    if let Some(j) = row[start..i].iter().rposition(|t| t.pos == "CCONJ") {
        start += j + 1;
    }
    if let Some(j) = row[i + 1..end].iter().position(|t| t.pos == "CCONJ") {
        end = i + 1 + j;
    }
    if let Some(prev) = row[start..i].iter().rposition(|t| t.word == token.word) {
        start = (start + prev + i) / 2 + 1;
    }
    if let Some(next) = row[i + 1..end].iter().position(|t| t.word == token.word) {
        end = i + 1 + next / 2;
    }
    let window = &row[start..end];
    let near = |cues: &[&str]| {
        window.iter().enumerate().any(|(j, t)| {
            t.index.abs_diff(token.index) == (start + j).abs_diff(i)
                && (cues.contains(&t.word.as_str()) || cues.contains(&t.lemma.as_str()))
        })
    };
    let (key, gloss) = match token.word.as_str() {
        "ingreso"
            if matches!(next, "ilegal" | "al" | "a") || near(&["entrar", "acceso", "inmueble"]) =>
        {
            ("entry", "entry, admission")
        }
        "ingreso"
            if near(&[
                "mensual",
                "anual",
                "salario",
                "dinero",
                "impuesto",
                "económico",
            ]) =>
        {
            ("income", "income")
        }
        "pena"
            if near(&[
                "cárcel",
                "prisión",
                "delito",
                "condenar",
                "condena",
                "fiscalía",
                "sentencia",
            ]) || matches!(next, "mayor" | "máxima" | "mínima") =>
        {
            ("legal", "sentence, penalty")
        }
        "pena" if near(&["vergüenza", "dar"]) => ("feeling", "embarrassment, shame"),
        "poder" if prev == "en" && next == "de" => ("possession", "possession, custody"),
        "poder"
            if near(&[
                "gobierno",
                "presidente",
                "político",
                "regreso",
                "elecciones",
            ]) =>
        {
            ("authority", "power")
        }
        "custodia" if prev == "bajo" || near(&["detención", "agente", "autoridad", "policía"]) => {
            ("detention", "custody")
        }
        "cargo"
            if near(&[
                "elección",
                "contender",
                "público",
                "político",
                "funcionario",
                "desempeñar",
            ]) =>
        {
            ("office", "position, office")
        }
        "cargo" if near(&["tarjeta", "cobro", "banco", "pago"]) => ("billing", "charge"),
        "cargo" if near(&["penal", "acusar", "delito", "fiscal"]) => {
            ("accusation", "charge, accusation")
        }
        "cuenta" if near(&["banco", "ahorro", "bancario", "depósito"]) => ("finance", "account"),
        "cuenta" if near(&["mesero", "restaurante", "propina", "pedir"]) => ("bill", "check, bill"),

        "banco" if near(&["sentar", "asiento", "banca", "plaza", "parque", "madera"]) => {
            ("seat", "bench")
        }
        "banco"
            if near(&[
                "dinero",
                "préstamo",
                "crédito",
                "depositar",
                "retirar",
                "cuenta",
                "ahorro",
                "cheque",
                "efectivo",
            ]) =>
        {
            ("finance", "bank")
        }
        "tiempo"
            if near(&["pronóstico", "meteorológico"])
                || (near(&["hacer"]) && near(&["buen", "mal", "buenísimo"])) =>
        {
            ("weather", "weather")
        }
        "tiempo"
            if near(&[
                "tener",
                "faltar",
                "mucho",
                "poco",
                "perder",
                "ahorrar",
                "suficiente",
            ]) =>
        {
            ("duration", "time")
        }
        "turno"
            if near(&[
                "trabajar",
                "trabajo",
                "empleo",
                "nocturno",
                "matutino",
                "vespertino",
                "tarde",
                "noche",
            ]) =>
        {
            ("work", "shift")
        }
        "turno" if near(&["esperar", "tocar", "juego", "jugar"]) => ("sequence", "turn"),
        "partido"
            if near(&[
                "presidente",
                "presidenta",
                "elecciones",
                "político",
                "candidato",
                "electoral",
            ]) =>
        {
            ("politics", "political party")
        }
        "partido" if near(&["fútbol", "jugar", "ganar", "empatar", "gol"]) => {
            ("sports", "game, match")
        }
        "pueblo"
            if near(&[
                "solidaridad",
                "derecho",
                "humanitaria",
                "soberanía",
                "corresponder",
            ]) =>
        {
            ("population", "people")
        }
        "pueblo" if near(&["pequeño", "pintoresco", "mágico", "aldea"]) => {
            ("settlement", "town, village")
        }
        "derecho" if near(&["tener", "reconocer", "refrendar", "ejercer", "garantizar"]) => {
            ("entitlement", "right")
        }
        "derecho" if near(&["estudiar", "facultad", "carrera"]) => ("discipline", "law"),
        _ => return None,
    };
    Some(Reading { key, gloss })
}

// Supply the matching singular reading only when a local plural sense is
// known. A plural gloss must never be copied to the singular lemma.
pub(super) fn base_gloss(t: &Token) -> Option<&'static str> {
    match (t.word.as_str(), t.reading?.key, t.lemma.as_str()) {
        ("pueblos", "population", "pueblo") => Some("people"),
        ("indagatorias", "", "indagatoria") => Some("investigation, inquiry"),
        ("heladas", "", "helada") => Some("frost, freeze"),
        _ => None,
    }
}
