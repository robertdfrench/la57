"""Reviewed examples for article_1.md. Only the benchmark imports this module."""
import re
import unicodedata

# One-based source positions include the headline, the hashtag and both bylines.
# Require links from the relevant sentence, not just a match elsewhere in Base.
PHRASES = [
    (1, "intervención militar"), (3, "asistencia humanitaria"), (3, "en medio de"),
    (6, "conforme a"), (8, "por encima de"), (10, "en particular"),
    (11, "redes sociales"), (12, "en torno a"), (19, "así como"),
    (26, "luego de que"), (27, "al menos"), (29, "de acuerdo con"),
    (5, "uso de la fuerza"), (6, "sin injerencias externas"),
    (19, "después de que"), (20, "romper relaciones diplomáticas"),
    (26, "operación armada"), (27, "aviones cisterna"),
    (27, "mientras que"), (28, "frente a"),
]

# Patterns are applied to accent-folded rule titles, never the original sentence.
RULES = [
    (1, "call to action", r"llamar a .*infinit"),
    (2, "contraction del", r"de \+ el|contrac.*\bdel\b"),
    (3, "purpose", r"para .*infinit|finalidad|purpose"),
    (3, "continuative", r"continuar .*gerund"),
    (3, "future tense", r"futur"),
    (5, "relative clause", r"relativ|en el que"),
    (6, "contraction al", r"\ba \+ el|contrac.*\bal\b"),
    (6, "impersonal obligation or responsibility", r"correspond"),
    (8, "obligation", r"deber .*infinit"),
    (10, "participial modifier", r"particip"),
    (14, "continuation", r"seguir .*gerund"),
    (14, "compound subject", r"sujeto compuesto|compound subject|concordancia.*sujeto"),
    (19, "imperfect subjunctive", r"imperfect.*subj|subj.*imperfect"),
    (19, "temporal clause", r"despues de que|temporal"),
    (20, "refusal", r"negarse a|negarse .*infinit"),
    (26, "indirect yes/no question", r"interrogat.*indirect|indirect.*question|decidir .*si"),
    (27, "contrast or simultaneity", r"mientras que|simultane|contrast"),
    (29, "progressive", r"estar .*gerund|present.*progressiv"),
    (29, "perfect", r"haber .*particip|preterito perfecto compuesto|present perfect"),
    (29, "continuing action", r"venir .*gerund"),
    (29, "near future", r"ir a .*infinit|futuro perifrastico"),
    (29, "impersonal haber", r"haber.*impersonal|impersonal.*haber|existential.*haber"),
    (29, "negative coordination", r"\bno\b.*\bni\b|negativ.*coordin|coordin.*negativ"),
    (30, "future tense", r"futur"),
]

# Surface forms, with plausible English equivalents and explicitly wrong readings.
SENSES = [
    (1, "rechazo", r"reject|oppos|refusal", ""),
    (2, "pueblo", r"people|population", r"village|town"),
    (2, "derecho", r"right|entitlement", r"straight"),
    (3, "controversias", r"dispute|controvers|disagreement", ""),
    (3, "brindando", r"providing|offering|giving|extend|render", "toast"),
    (3, "ee.uu", r"united states|u\.?s\.?", ""),
    (5, "fuerza", r"force", ""),
    (6, "fin", r"end|conclusion|termination", "purpose"),
    (7, "bienes", r"goods|supplies|necessities|products", r"well"),
    (10, "vías", r"way|avenue|means|path|channel|route", r"rail"),
    (10, "proclama", r"proclamation|declaration|pronouncement", "proclaims"),
    (11, "postura", r"position|stance|stand", "posture"),
    (20, "partido", r"party", "match|game"),
    (26, "armada", r"armed|military", r"navy|fleet"),
    (27, "base", r"base", ""),
    (30, "escasez", r"shortage|scarcity|lack", ""),
]

TRANSLATIONS = [
    (1, "military intervention", r"military intervention|military action"),
    (3, "continued aid", r"continu|keep|still"),
    (5, "use of force", r"use of force|using force"),
    (8, "well-being", r"well.being|welfare|wellbeing"),
    (14, "continuing peace", r"remain|continu|keep|still"),
    (19, "lifting the blockade", r"lift|remov|end"),
    (20, "refusal", r"refus|declin|would not"),
    (26, "armed operation", r"armed operation|military operation"),
    (27, "aerial refueling", r"tankers?|refuel"),
    (29, "no surrender", r"(no|never|not|won.t).*surrender|no capitulation"),
]


def fold(value):
    return "".join(c for c in unicodedata.normalize("NFD", value.lower())
                   if not unicodedata.combining(c))


def assess(db, root):
    graph = {}
    for index, kind, word, meaning in db.execute("""
        WITH RECURSIVE reachable(pos,id) AS (
          SELECT position+1,child FROM links WHERE parent=? AND role='part'
          UNION SELECT pos,child FROM reachable JOIN links ON parent=reachable.id
        ) SELECT pos,kind,normalized,meaning FROM reachable JOIN entries USING(id)
    """, (root,)):
        graph.setdefault(index, []).append((kind, word, fold(meaning)))
    if len(graph) != 30:
        raise ValueError("The segmentation changed. Review the sentence positions in article_quality.py.")
    checks = {
        "phrases": [(pos, phrase, any(k == "expression" and w == phrase and m
                                      for k, w, m in graph[pos])) for pos, phrase in PHRASES],
        "grammar": [(pos, name, any(k == "grammar" and m and re.search(pattern, fold(w))
                                     for k, w, m in graph[pos])) for pos, name, pattern in RULES],
        "senses": [(pos, word, any(k in ("word", "form", "verb") and w == word
                                    and re.search(ok, m) and not (bad and re.search(bad, m))
                                    and not (word == "proclama" and k != "word")
                                    for k, w, m in graph[pos])) for pos, word, ok, bad in SENSES],
        "translations": [(pos, name, any(k == "sentence" and re.search(pattern, m)
                                         for k, w, m in graph[pos])) for pos, name, pattern in TRANSLATIONS],
    }
    return {section: dict(passed=sum(bool(ok) for _, _, ok in cases), total=len(cases),
                          misses=[f"{i} {name}" for i, name, ok in cases if not ok])
            for section, cases in checks.items()}


def reviewed_grammar(db, root):
    """Score the second review independently of the original 70 checks."""
    import csv
    from pathlib import Path

    linked = {}
    for pos, title, alias in db.execute("""
        SELECT s.position+1,e.normalized,a.alias FROM links s
        JOIN links g ON s.child=g.parent AND g.role='grammar'
        JOIN entries e ON e.id=g.child AND e.kind='grammar' AND trim(e.meaning)<>''
        LEFT JOIN grammar_aliases a ON a.entry_id=e.id
        WHERE s.parent=? AND s.role='part'""", (root,)):
        linked.setdefault(pos, set()).update((title, alias))
    checks = []
    review = Path(__file__).resolve().parents[1] / 'docs/grammar-review.csv'
    with review.open(encoding='utf-8') as stream:
        for row in csv.DictReader(stream):
            if row["decision"] != "local":
                continue
            positions = {int(i) for model in ("luna", "terra", "sol", "astra")
                         for i in row[model].split(",") if i.strip()}
            for pos in sorted(positions):
                checks.append((pos, row["title"], row["title"].lower() in linked.get(pos, set())))
    return dict(total=len(checks), passed=sum(hit for _, _, hit in checks),
                misses=[f"{pos} {title}" for pos, title, hit in checks if not hit])


# Each check must be reachable from the sentence containing the cited fragment.
# A leading ! rejects a specific misreading. Use word glosses to distinguish senses.
CORPUS = {
    "article_2": [("pena mayor", "word", "pena", "penalty|sentence"),
                  ("a través de", "expression", "a través de"),
                  ("ingresos propios", "word", "ingresos", "income|earnings")],
    "article_3": [("del partido verde", "word", "partido", "political party"),
                  ("expresidente enrique", "grammar", "Título seguido de nombre propio"),
                  ("reapareció este sábado", "grammar", "Complemento temporal sin preposición")],
    "article_4": [("en poder de agentes", "word", "poder", "custody|possession"),
                  ("al poder en enero", "word", "poder", "power"),
                  ("bajo custodia", "word", "bajo", "under")],
    "article_5": [("aseguró que ambos", "grammar", "Futuro en el discurso indirecto"),
                  ("aseguró que ambos", "!grammar", "Presente en el discurso indirecto"),
                  ("de acuerdo con", "expression", "de acuerdo con")],
    "article_6": [("como jefe militar", "grammar", "Como + sustantivo de función"),
                  ("cerca de beirut", "expression", "cerca de")],
    "article_7": [("peligro de extinción", "expression", "en peligro de extinción"),
                  ("alrededor de 726", "expression", "alrededor de"),
                  ("como resultado de", "expression", "como resultado de"),
                  ("pueblos originarios", "word", "pueblos", "peoples")],
    "article_8": [("es momento de", "grammar", "Ser + sustantivo sin artículo"),
                  ("para que nos compartan", "grammar", "Para que + presente de subjuntivo")],
    "article_9": [("ingreso ilegal", "word", "ingreso", "entry|admission"),
                  ("ingreso ilegal", "!word", "ingreso", "income"),
                  ("señaló que el inmueble", "grammar", "Presente en el discurso indirecto")],
    "article_10": [("bajo custodia", "expression", "bajo custodia"),
                   ("llegó este sábado", "grammar", "Complemento temporal sin preposición"),
                   ("anunció que solicitaría", "!grammar", "Futuro en el discurso indirecto")],
    "article_11": [("informó que brinda", "grammar", "Presente en el discurso indirecto"),
                   ("bajo custodia", "word", "custodia", "custody"),
                   ("bajo custodia", "!word", "bajo", "low")],
    "article_12": [("informó que monitorea", "grammar", "Presente en el discurso indirecto"),
                   ("a nivel nacional", "expression", "a nivel nacional"),
                   ("con corte al", "expression", "con corte al")],
    "article_13": [("de acuerdo con", "expression", "de acuerdo con"),
                   ("frente al 3.87", "expression", "frente al"),
                   ("respecto a la quincena", "expression", "respecto a")],
    "article_14": [("señaló que ambas", "grammar", "Futuro en el discurso indirecto"),
                   ("conforme a sus", "expression", "conforme a"),
                   ("señalaron en un comunicado", "grammar", "Discurso directo con verbo pospuesto")],
    "article_15": [("declaró este miércoles", "grammar", "Complemento temporal sin preposición"),
                   ("más de cuatro horas", "expression", "más de"),
                   ("como imputado", "!grammar", "Discurso directo con verbo pospuesto")],
}


def corpus_checks(db, root, article):
    if article.stem not in CORPUS:
        return None
    rows = db.execute("""
        WITH RECURSIVE graph(sentence,id) AS (
          SELECT child,child FROM links WHERE parent=? AND role='part'
          UNION SELECT sentence,child FROM graph JOIN links ON parent=graph.id
        ) SELECT s.text,e.kind,e.normalized,e.meaning FROM graph
          JOIN entries s ON s.id=sentence JOIN entries e ON e.id=graph.id
    """, (root,))
    graph = {}
    for text, kind, name, gloss in rows:
        graph.setdefault(" ".join(text.lower().split()), []).append((kind, name, gloss))
    misses = []
    cases = CORPUS[article.stem]
    for anchor, kind, name, *pattern in cases:
        targets = [entries for text, entries in graph.items() if anchor in text]
        def present(entries):
            return any(k == kind.lstrip("!") and w == name.lower() and m and
                       (not pattern or re.search(pattern[0], m, re.I)) for k, w, m in entries)
        if not targets or not all(bool(present(entries)) != kind.startswith("!") for entries in targets):
            misses.append(f"{anchor} / {kind} {name}")
    return {"context": dict(passed=len(cases) - len(misses), total=len(cases), misses=misses)}
