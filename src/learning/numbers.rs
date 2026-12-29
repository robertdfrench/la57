// Only standalone, predictable quantities belong here. A proper name
// containing digits or an idiom containing "dos" is still vocabulary.
const ONES: [&str; 30] = [
    "cero",
    "uno",
    "dos",
    "tres",
    "cuatro",
    "cinco",
    "seis",
    "siete",
    "ocho",
    "nueve",
    "diez",
    "once",
    "doce",
    "trece",
    "catorce",
    "quince",
    "dieciséis",
    "diecisiete",
    "dieciocho",
    "diecinueve",
    "veinte",
    "veintiuno",
    "veintidós",
    "veintitrés",
    "veinticuatro",
    "veinticinco",
    "veintiséis",
    "veintisiete",
    "veintiocho",
    "veintinueve",
];
const TENS: [&str; 10] = [
    "",
    "",
    "veinte",
    "treinta",
    "cuarenta",
    "cincuenta",
    "sesenta",
    "setenta",
    "ochenta",
    "noventa",
];
const HUNDREDS: [&str; 10] = [
    "",
    "ciento",
    "doscientos",
    "trescientos",
    "cuatrocientos",
    "quinientos",
    "seiscientos",
    "setecientos",
    "ochocientos",
    "novecientos",
];
const MONTHS: [&str; 12] = [
    "enero",
    "febrero",
    "marzo",
    "abril",
    "mayo",
    "junio",
    "julio",
    "agosto",
    "septiembre",
    "octubre",
    "noviembre",
    "diciembre",
];

fn cardinal(n: u64) -> String {
    if n < 30 {
        return ONES[n as usize].into();
    }
    if n == 100 {
        return "cien".into();
    }
    let (first, rest, sep) = if n < 100 {
        (TENS[(n / 10) as usize].to_owned(), n % 10, " y ")
    } else if n < 1000 {
        (HUNDREDS[(n / 100) as usize].to_owned(), n % 100, " ")
    } else {
        let (scale, name) = if n < 1_000_000 {
            (1000, "mil")
        } else {
            (1_000_000, "millones")
        };
        let prefix = match (n / scale, scale) {
            (1, 1000) => "mil".into(),
            (1, _) => "un millón".into(),
            (x, _) => {
                let mut s = cardinal(x);
                if s.ends_with("veintiuno") {
                    s.truncate(s.len() - "veintiuno".len());
                    s.push_str("veintiún")
                } else if s.ends_with("uno") {
                    s.pop();
                }
                format!("{s} {name}")
            }
        };
        (prefix, n % scale, " ")
    };
    if rest == 0 {
        first
    } else {
        format!("{first}{sep}{}", cardinal(rest))
    }
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}
fn literal(s: &str) -> bool {
    let s = s.trim_start_matches(['-', '+']);
    let mut split = s.split('.');
    let mut groups = split.next().unwrap_or_default().split(',');
    let first = groups.next().unwrap_or_default();
    digits(first)
        && (first.len() <= 3 || !s.contains(','))
        && groups.all(|x| x.len() == 3 && digits(x))
        && split.next().is_none_or(digits)
        && split.next().is_none()
}

fn number_word(w: &str) -> bool {
    !w.is_empty()
        && (ONES.contains(&w)
            || TENS.contains(&w)
            || HUNDREDS.contains(&w)
            || matches!(w, "mil" | "cien" | "millón" | "millones" | "veintiún"))
}
fn ordinal(w: &str) -> bool {
    let stem = w.trim_end_matches('s').trim_end_matches(['a', 'o']);
    matches!(
        stem,
        "primer"
            | "segund"
            | "tercer"
            | "cuart"
            | "quint"
            | "sext"
            | "séptim"
            | "octav"
            | "noven"
            | "décim"
            | "vigésim"
            | "trigésim"
            | "centésim"
            | "milésim"
    )
}
fn unit(w: &str) -> bool {
    matches!(
        w,
        "km" | "kg"
            | "m"
            | "cm"
            | "mm"
            | "g"
            | "ml"
            | "l"
            | "°c"
            | "kilómetros"
            | "kilómetro"
            | "metros"
            | "metro"
            | "centímetros"
            | "kilos"
            | "kilogramos"
            | "gramos"
            | "toneladas"
            | "litros"
            | "grados"
            | "años"
            | "meses"
            | "semanas"
            | "minutos"
            | "segundos"
            | "días"
            | "hectáreas"
    )
}
fn quantity(w: &str) -> bool {
    literal(w) || number_word(w)
}
fn date(s: &str) -> bool {
    if s.contains(['/', '-']) {
        let pieces = s.split(['/', '-']).collect::<Vec<_>>();
        return pieces.len() == 3 && pieces.iter().all(|p| digits(p) && p.len() <= 4);
    }
    let words = s.split_whitespace().collect::<Vec<_>>();
    match words.as_slice() {
        [a, "de", b] => (quantity(a) && MONTHS.contains(b)) || (MONTHS.contains(a) && digits(b)),
        [d, "de", m, "de", y] => quantity(d) && MONTHS.contains(m) && digits(y),
        _ => false,
    }
}
pub fn classify(s: &str) -> (&'static str, &'static str) {
    let text = s.trim_start_matches("el ");
    if literal(s) {
        return ("literal", "Número");
    }
    if s.strip_prefix('$').is_some_and(|v| literal(v.trim())) {
        return ("currency", "cantidad + moneda");
    }
    if s.strip_suffix('%').is_some_and(|v| literal(v.trim())) {
        return ("percentage", "cantidad + por ciento");
    }
    if let Some((h, m)) = s.split_once(':')
        && digits(h)
        && h.len() <= 2
        && digits(m)
        && m.len() == 2
        && h.parse::<u8>().unwrap() < 24
        && m.parse::<u8>().unwrap() < 60
    {
        return ("time", "hora + minutos");
    }
    if let Some(v) = s.strip_suffix(['º', 'ª', '°'])
        && digits(v.trim_end_matches('.'))
    {
        return ("ordinal literal", "ordinal");
    }
    if date(text) {
        return ("date", "día + de + mes + de + año");
    }
    for prefix in [
        "desde ",
        "hasta ",
        "a principios de ",
        "a finales de ",
        "en ",
    ] {
        if let Some(rest) = s.strip_prefix(prefix) {
            let value = rest.trim_start_matches("el ").trim_start_matches("pasado ");
            if date(value) || (digits(value) && value.len() == 4) {
                return (
                    "instance",
                    match prefix {
                        "desde " => "desde + fecha",
                        "hasta " => "hasta + fecha",
                        "en " => "en + fecha",
                        "a principios de " => "a principios de + fecha",
                        _ => "a finales de + fecha",
                    },
                );
            }
        }
    }
    let parts = s.split_whitespace().collect::<Vec<_>>();
    if let [first, .., last] = parts.as_slice() {
        if quantity(first) && s.ends_with(" por ciento") {
            return ("percentage", "cantidad + por ciento");
        }
        if quantity(first)
            && parts[..parts.len() - 1]
                .iter()
                .all(|w| quantity(w) || matches!(*w, "de" | "y"))
        {
            if matches!(
                *last,
                "pesos" | "peso" | "dólares" | "dólar" | "mxn" | "usd" | "euros"
            ) {
                return ("currency", "cantidad + moneda");
            }
            if unit(last) {
                return ("measurement", "cantidad + unidad");
            }
            if *last == "horas" {
                return ("time", "cantidad + horas");
            }
            if quantity(last)
                && (written(s).is_some() || s.contains(" mil") || s.contains("millones"))
            {
                return ("constructed", "número compuesto");
            }
        }
        if parts.iter().all(|w| ordinal(w)) {
            return ("ordinal literal", "ordinal compuesto");
        }
    }
    ("", "")
}

pub fn decomposition(s: &str) -> Vec<String> {
    if literal(s) {
        let raw = s.replace(',', "");
        if let Ok(n) = raw.parse::<u64>()
            && n < 1_000_000_000_000
        {
            return cardinal(n).split_whitespace().map(String::from).collect();
        }
    }
    s.split([' ', ':', '/', '-', '%', '$'])
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect()
}

pub fn predictable(s: &str) -> bool {
    !classify(s).0.is_empty()
}

pub fn gloss(s: &str) -> Option<String> {
    let (kind, _) = classify(s);
    match kind {
        "literal" | "time" | "currency" | "percentage" | "date"
            if !s.chars().any(char::is_alphabetic) =>
        {
            Some(s.into())
        }
        "date" => date_gloss(s),
        "instance" => {
            for (from, to) in [
                ("desde ", "since"),
                ("hasta ", "until"),
                ("a principios de ", "in early"),
                ("a finales de ", "in late"),
                ("en ", "in"),
            ] {
                if let Some(rest) = s.strip_prefix(from) {
                    let d = rest.trim_start_matches("el ").trim_start_matches("pasado ");
                    let value = if digits(d) { d.into() } else { date_gloss(d)? };
                    return Some(format!("{to} {value}"));
                }
            }
            None
        }
        "constructed" => written(s).map(|n| n.to_string()),
        "currency" | "measurement" | "time" | "percentage" => {
            let (amount, unit) = s.rsplit_once(' ')?;
            let amount = amount.trim_end_matches(" por");
            let number = if literal(amount) {
                amount.to_string()
            } else {
                written(amount)?.to_string()
            };
            let en = match unit {
                "kilómetros" => "kilometers",
                "kilómetro" => "kilometer",
                "metros" => "meters",
                "metro" => "meter",
                "centímetros" => "centimeters",
                "kilos" | "kilogramos" => "kilograms",
                "gramos" => "grams",
                "toneladas" => "metric tons",
                "litros" => "liters",
                "grados" => "degrees",
                "años" => "years",
                "meses" => "months",
                "semanas" => "weeks",
                "días" => "days",
                "horas" => "hours",
                "minutos" => "minutes",
                "segundos" => "seconds",
                "hectáreas" => "hectares",
                "dólares" => "dollars",
                "dólar" => "dollar",
                "ciento" => return Some(format!("{number}%")),
                _ => unit,
            };
            Some(format!("{number} {en}"))
        }
        "ordinal literal" if s.chars().next()?.is_ascii_digit() => {
            let n = s.trim_end_matches(['.', 'º', 'ª', '°']);
            let v = n.parse::<u64>().ok()?;
            let suffix = match (v % 100, v % 10) {
                (11..=13, _) => "th",
                (_, 1) => "st",
                (_, 2) => "nd",
                (_, 3) => "rd",
                _ => "th",
            };
            Some(format!("{n}{suffix}"))
        }
        _ => None,
    }
}

// Convert a narrow, unambiguous written number by round-tripping the
// canonical spelling. This rejects ordinary coordination such as "dos y tres".
fn written(s: &str) -> Option<u64> {
    let mut total = 0u64;
    let mut group = 0u64;
    for w in s.split_whitespace() {
        match w {
            "y" => continue,
            "mil" => {
                total = total.checked_add(group.max(1).checked_mul(1000)?)?;
                group = 0;
            }
            "millón" | "millones" => {
                total = total.checked_add(group)?.max(1).checked_mul(1_000_000)?;
                group = 0;
            }
            _ => {
                let v = match w {
                    "un" => 1,
                    "veintiún" => 21,
                    "cien" => 100,
                    _ => ONES
                        .iter()
                        .position(|x| *x == w)
                        .or_else(|| TENS.iter().position(|x| *x == w).map(|v| v * 10))
                        .or_else(|| HUNDREDS.iter().position(|x| *x == w).map(|v| v * 100))?,
                };
                group = group.checked_add(v as u64)?;
            }
        }
    }
    let n = total.checked_add(group)?;
    (n < 1_000_000_000_000 && cardinal(n) == s).then_some(n)
}

fn date_gloss(s: &str) -> Option<String> {
    let months = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let month = |w: &str| MONTHS.iter().position(|m| *m == w).map(|i| months[i]);
    let parts = s
        .trim_start_matches("el ")
        .split(" de ")
        .collect::<Vec<_>>();
    match parts.as_slice() {
        [m, y] if digits(y) => Some(format!("{} {y}", month(m)?)),
        [d, m] => Some(format!("{} {d}", month(m)?)),
        [d, m, y] => Some(format!("{} {d}, {y}", month(m)?)),
        _ => None,
    }
}
