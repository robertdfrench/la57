import hashlib
import json
from pathlib import Path
import sqlite3
import tempfile
import unittest
from unittest.mock import patch

from benchmark_article import ROOT, capture_result, prepare_capture
from compare_grammar import titles


class CaptureTest(unittest.TestCase):
    def setUp(self):
        self.article = b"Hola."
        mock = patch("benchmark_article.ARTICLE")
        mock.start().read_bytes.return_value = self.article
        self.addCleanup(mock.stop)

    def test_replay_restores_deleted_checkpoint_and_preserves_model_evidence(self):
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            dbfile = directory / "trial.sqlite"
            analysis = [["Hola."], [{"meaning": "Hi.", "grammar": [
                {"text": "Saludo", "meaning": "Greeting", "note": "example"}
            ]}]]
            with sqlite3.connect(dbfile) as db:
                db.executescript((ROOT / "src/schema.sql").read_text())
                prepare_capture(db, "luna", None)
                db.execute("INSERT INTO imports(provider,label) VALUES('codex','test')")
                db.execute("INSERT INTO import_batches VALUES(1,0,?)", (json.dumps(analysis),))
                db.execute("DELETE FROM import_batches")
            capture_result(dbfile, "luna", {}, directory, None)
            capture_result(dbfile, "local", {}, directory, None)
            self.assertEqual(titles(directory, ["luna"]), [{"title": "Saludo", "luna": "1"}])
            with sqlite3.connect(":memory:") as db:
                db.executescript((ROOT / "src/schema.sql").read_text())
                prepare_capture(db, "luna", directory)
                db.execute("INSERT INTO imports(provider,label) VALUES('codex','test')")
                value = db.execute("SELECT analysis FROM import_batches").fetchone()[0]
                self.assertEqual(json.loads(value), analysis)
            with self.assertRaises(FileExistsError):
                capture_result(dbfile, "luna", {}, directory, None)

    def test_replay_rejects_source_and_provider_changes(self):
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            for model, digest in [("luna", "other"), ("sol", hashlib.sha256(self.article).hexdigest())]:
                (directory / "luna.json").write_text(json.dumps(
                    {"provider": model, "source_sha256": digest, "batches": []}))
                with sqlite3.connect(":memory:") as db:
                    db.executescript((ROOT / "src/schema.sql").read_text())
                    with self.assertRaises(ValueError):
                        prepare_capture(db, "luna", directory)


class CorpusTest(unittest.TestCase):
    def test_nested_senses_belong_to_the_relevant_sentence(self):
        from article_quality import corpus_checks
        with sqlite3.connect(":memory:") as db:
            db.executescript((ROOT / "src/schema.sql").read_text())
            db.executescript("""
                INSERT INTO entries(id,kind,text,normalized,meaning) VALUES
                (1,'document','test','test',''),
                (2,'sentence','Ingreso ilegal.','ingreso ilegal',''),
                (3,'sentence','Ingreso mensual.','ingreso mensual',''),
                (4,'expression','ingreso ilegal','ingreso ilegal','illegal entry'),
                (5,'word','ingreso','ingreso','entry');
                INSERT INTO entries(id,kind,text,normalized,sense,meaning)
                VALUES(6,'word','ingreso','ingreso','income','income');
                INSERT INTO links VALUES
                (1,2,'part',0),(1,3,'part',1),(2,4,'part',0),(4,5,'part',0),(3,6,'part',0);
            """)
            def score():
                return corpus_checks(db, 1, Path("article_9.md"))["context"]
            self.assertEqual(score()["passed"], 2)
            self.assertEqual(len(score()["misses"]), 1)
            db.execute("UPDATE links SET child=6 WHERE parent=4")
            self.assertEqual(score()["passed"], 0)
            self.assertIsNone(corpus_checks(db, 1, Path("unreviewed.md")))

    def test_selecting_another_article_checks_its_own_digest(self):
        with tempfile.TemporaryDirectory() as tmp, sqlite3.connect(":memory:") as db:
            directory = Path(tmp)
            source = directory / "other.md"
            source.write_text("Sin ayuda externa.")
            (directory / "luna.json").write_text(json.dumps({
                "provider": "luna", "source_sha256": hashlib.sha256(source.read_bytes()).hexdigest(),
                "batches": []}))
            db.executescript((ROOT / "src/schema.sql").read_text())
            prepare_capture(db, "luna", directory, source)
