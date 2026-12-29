import gzip
import json
import sqlite3
import tempfile
import unittest
from pathlib import Path

from build_dictionary import build, LICENSE


class DictionaryTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.source = Path(temp.name) / "extract.gz"
        self.target = Path(temp.name) / "dictionary.sqlite"

    def write(self, *records):
        with gzip.open(self.source, "wt", encoding="utf-8") as archive:
            for record in records:
                archive.write(json.dumps(dict({"lang_code": "es", "pos": "noun"}, **record)) + "\n")

    def test_regional_filters_and_inflections(self):
        self.write(
            {"word": "mesero", "senses": [
                {"tags": ["Mexico", "Central-America"], "glosses": ["waiter"]},
                {"tags": ["Spain"], "glosses": ["excluded"]},
                {"tags": ["obsolete"], "glosses": ["obsolete"]}]},
            {"word": "meseros", "senses": [
                {"tags": ["form-of", "plural"], "form_of": [{"word": "mesero"}],
                 "glosses": ["plural of mesero"]}]},
            {"word": "chamba", "senses": [
                {"tags": ["Mexico", "informal"], "glosses": ["job"]}]},
            {"word": "vos", "senses": [{"glosses": ["you"]}]},
            {"word": "es", "lang_code": "fr", "senses": [{"glosses": ["are"]}]})
        build(self.source, self.target, "fixture")
        with sqlite3.connect(self.target.as_uri() + "?mode=ro", uri=True) as db:
            self.assertEqual(db.execute("SELECT word,gloss,priority,simple FROM senses ORDER BY word").fetchall(),
                             [("chamba", "job", 2, 0), ("mesero", "waiter", 2, 1)])
            self.assertEqual(db.execute("SELECT word,lemma FROM forms").fetchall(), [("meseros", "mesero")])
            meta = dict(db.execute("SELECT key,value FROM metadata"))
            self.assertEqual(meta["license"], LICENSE)
            self.assertEqual(meta["dump_date"], "fixture")
        self.assertFalse(self.target.stat().st_mode & 0o222)
        previous = self.target.read_bytes()
        self.write()
        with self.assertRaises(ValueError):
            build(self.source, self.target, "empty")
        self.assertEqual(previous, self.target.read_bytes())

    def test_refuses_to_replace_other_databases(self):
        with sqlite3.connect(self.target) as db:
            db.execute("CREATE TABLE entries(id INTEGER)")
        previous = self.target.read_bytes()
        with self.assertRaises(sqlite3.DatabaseError):
            build(self.source, self.target, "fixture")
        self.assertEqual(previous, self.target.read_bytes())
