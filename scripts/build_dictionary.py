"""Build Base's separate CC BY-SA 4.0 reference database from English Wiktionary."""
import argparse
import datetime
import gzip
import hashlib
import json
import os
from pathlib import Path
import re
import sqlite3
import subprocess
import tempfile
import unicodedata

URL = "https://kaikki.org/dictionary/raw-wiktextract-data.jsonl.gz"
LICENSE = "https://creativecommons.org/licenses/by-sa/4.0/"
SKIP = set("obsolete archaic historical dated rare uncommon misspelling nonstandard "
           "with-voseo voseo proscribed no-gloss translation-hub romanization".split())
GENERAL = {"Mexico", "Latin-America"}
SIMPLE = GENERAL | set("masculine feminine invariable transitive intransitive countable "
                       "uncountable by-personal-gender idiomatic".split())
EXCLUDED = set("vos vosotros vosotras os vuestro vuestra vuestros vuestras".split())
SCHEMA = """
PRAGMA user_version=1;
CREATE TABLE metadata (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE senses (
    word TEXT NOT NULL, pos TEXT NOT NULL, gloss TEXT NOT NULL,
    tags TEXT NOT NULL, priority INTEGER NOT NULL, simple INTEGER NOT NULL
);
CREATE TABLE forms (word TEXT NOT NULL, pos TEXT NOT NULL, lemma TEXT NOT NULL, tags TEXT NOT NULL);
"""


def normalize(text):
    return unicodedata.normalize("NFC", " ".join(text.split())).lower()


def collect(db, record):
    if record.get("lang_code") != "es":
        return
    original = record.get("word", "")
    word = normalize(original)
    pos = record.get("pos")
    if (not word or not pos or original != word or set(word.split()) & EXCLUDED
            or pos in {"name", "suffix", "prefix", "character", "symbol"}):
        return
    for sense in record.get("senses", []):
        tags = set(sense.get("tags", []))
        if tags & SKIP or sense.get("raw_tags"):
            continue
        # Geographic qualifiers in the English extract are capitalized.
        # Err on the side of excluding unrecognized regional labels.
        if not tags & GENERAL and any(t[:1].isupper() for t in tags):
            continue
        if ("second-person" in tags and "plural" in tags) or "vosotros" in tags:
            continue
        labels = " ".join(sorted(tags))
        links = sense.get("form_of", []) + sense.get("alt_of", [])
        if links or tags & {"form-of", "alt-of"}:
            for link in links:
                lemma = normalize(link.get("word", ""))
                if lemma and lemma != word and not set(lemma.split()) & EXCLUDED:
                    db.execute("INSERT INTO forms VALUES(?,?,?,?)", (word, pos, lemma, labels))
            continue
        glosses = sense.get("glosses")
        if not glosses:
            continue
        gloss = " ".join(glosses[-1].split())
        if not gloss:
            continue
        # Only a short standalone equivalent can become a flashcard automatically.
        # A sense labelled both Mexico and Central America is still Mexican.
        usage = {t for t in tags if not t[:1].isupper()}
        simple = (usage <= SIMPLE and len(glosses) == 1 and not sense.get("topics")
                  and len(gloss) <= 60 and len(gloss.split()) <= 7
                  and re.fullmatch(r"[A-Za-z][A-Za-z ',;-]*", gloss) is not None
                  and (pos != "verb" or gloss.startswith("to ")))
        priority = 2 if "Mexico" in tags else int("Latin-America" in tags)
        db.execute("INSERT INTO senses VALUES(?,?,?,?,?,?)",
                   (word, pos, gloss, labels, priority, int(simple)))


def build(source, target, dump_date):
    target = Path(target)
    target.parent.mkdir(parents=True, exist_ok=True)
    if target.exists():
        existing = sqlite3.connect(target.resolve().as_uri() + "?mode=ro", uri=True)
        try:
            if not existing.execute("SELECT 1 FROM metadata WHERE key='format' AND value='base-es-en-v1'").fetchone():
                raise ValueError("Destination is not a Base reference dictionary")
        finally:
            existing.close()
    with tempfile.TemporaryDirectory(dir=target.parent) as temp:
        path = Path(temp) / "dictionary.sqlite"
        db = sqlite3.connect(path)
        try:
            db.executescript(SCHEMA)
            with gzip.open(source, "rb") as stream:
                for line in stream:
                    # Avoid decoding large unrelated records in the multilingual dump.
                    if b'"es"' in line:
                        collect(db, json.loads(line))
            db.executescript("""
                CREATE INDEX lookup ON senses(word, pos, priority DESC);
                CREATE INDEX by_form ON forms(word, pos, lemma);
            """)
            count = db.execute("SELECT count(*) FROM senses").fetchone()[0]
            if not count:
                raise ValueError("No Spanish definitions in source")
            digest = hashlib.sha256()
            with open(source, "rb") as f:
                for block in iter(lambda: f.read(1024 * 1024), b""):
                    digest.update(block)
            meta = {
                "format": "base-es-en-v1", "license": LICENSE,
                "credit": "English Wiktionary contributors, extracted by Wiktextract via Kaikki.org",
                "source": URL, "page": "https://en.wiktionary.org/wiki/{word}#Spanish",
                "changes": "Selected and normalized Spanish senses and forms for Mexican Spanish. Added lookup and selection flags.",
                "dump_date": dump_date, "source_sha256": digest.hexdigest(),
                "built_utc": datetime.datetime.now(datetime.timezone.utc).isoformat()
            }
            db.executemany("INSERT INTO metadata VALUES(?,?)", meta.items())
            db.commit()
            if db.execute("PRAGMA quick_check").fetchone() != ("ok",):
                raise ValueError("Invalid reference database")
        finally:
            db.close()
        path.chmod(0o444)
        os.replace(path, target)
        print(f"Built {target} with {count:,} senses")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", default=os.getenv("DICTIONARY_SOURCE"))
    parser.add_argument("--output", default="data/dictionary.sqlite")
    parser.add_argument("--dump-date", default=os.getenv("DICTIONARY_DATE", "unknown"))
    args = parser.parse_args()
    if args.source:
        build(args.source, args.output, args.dump_date)
    else:
        with tempfile.TemporaryDirectory() as tmp:
            archive = Path(tmp) / "wiktextract.jsonl.gz"
            subprocess.run(["curl", "-fL", "--retry", "2", "-o", archive, URL], check=True)
            build(archive, args.output, args.dump_date)
