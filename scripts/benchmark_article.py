"""Compare Base import modes on one or more articles using private copies of one snapshot."""
from article_quality import assess, reviewed_grammar, corpus_checks
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import socket
import sqlite3
import subprocess
import tempfile
import time
from urllib.request import Request, urlopen

ROOT = Path(__file__).resolve().parents[1]
ARTICLE = ROOT / "article_1.md"
PHRASES = (
    "intervención militar", "asistencia humanitaria", "en medio de", "conforme a",
    "por encima de", "en particular", "redes sociales", "en torno a",
    "así como", "luego de que", "al menos", "de acuerdo con",
)


def report(database, elapsed, article=None):
    article = article or ARTICLE
    with sqlite3.connect(database.as_uri() + "?mode=ro", uri=True) as db:
        job, root, count = db.execute(
            "SELECT id,entry_id,total FROM imports WHERE status='completed' ORDER BY id DESC LIMIT 1"
        ).fetchone()
        calls, mcp, web, output = db.execute("""
            SELECT sum(requests),sum(searches+details),sum(web),sum(output)
            FROM import_metrics WHERE job_id=?""", (job,)).fetchone()
        rows = db.execute("""
            WITH RECURSIVE graph(id) AS (
                SELECT child FROM links WHERE parent=? AND role='part'
                UNION SELECT child FROM links JOIN graph ON parent=graph.id
            ) SELECT kind,normalized,meaning FROM entries JOIN graph USING(id)""", (root,)).fetchall()
        reference = article.resolve() == ARTICLE.resolve()
        quality = assess(db, root) if reference else corpus_checks(db, root, article)
        reviewed = reviewed_grammar(db, root) if reference else None
        if db.execute("PRAGMA foreign_key_check").fetchone():
            raise ValueError("Broken references after import")
        models = {}
        for model, turns, incoming, cached, generated, credits in db.execute("""
                SELECT coalesce(model, 'unknown'), count(*),
                    CASE WHEN count(input)=count(*) THEN sum(input) END,
                    CASE WHEN count(cached)=count(*) THEN sum(cached) END,
                    CASE WHEN count(output)=count(*) THEN sum(output) END,
                    CASE WHEN count(estimated_credits)=count(*) THEN sum(estimated_credits) END
                FROM import_turns WHERE job_id=? GROUP BY model ORDER BY model""", (job,)):
            models[model] = dict(turns=turns, input_tokens=incoming, cached_input_tokens=cached,
                                 output_tokens=generated, estimated_credits=credits)
        zero_calls = db.execute("""
            SELECT provider='local' OR (route IS NOT NULL AND NOT EXISTS (
              SELECT 1 FROM import_metrics WHERE job_id=imports.id))
            FROM imports WHERE id=?""", (job,)).fetchone()[0]

    def total(key):
        values = [item[key] for item in models.values()]
        if None in values or (not values and not zero_calls):
            return None
        return sum(values)

    incoming = total("input_tokens")
    generated = total("output_tokens")
    if generated is not None and generated != (output or 0):
        raise ValueError("Per-model and batch output token counts differ")
    tokens = None if incoming is None or generated is None else incoming + generated
    terms = [r for r in rows if r[0] in ("word", "form", "verb")]
    expressions = {text for kind, text, meaning in rows if kind == "expression" and meaning}
    return dict(
        quality=quality, reviewed_grammar=reviewed, seconds=round(elapsed, 2), segments=count,
        translated=sum(kind == "sentence" and bool(meaning) for kind, _, meaning in rows),
        model_calls=calls or 0, mcp=mcp or 0, web=web or 0, input_tokens=incoming,
        cached_input_tokens=total("cached_input_tokens"), output_tokens=generated, total_tokens=tokens,
        estimated_credits=total("estimated_credits"), by_model=models,
        grammar=sum(kind == "grammar" for kind, _, _ in rows),
        expressions=len(expressions), missing_phrases=[p for p in PHRASES if p not in expressions] if reference else None,
        vocabulary=len(terms), defined=sum(bool(meaning) for _, _, meaning in terms),
        missing_words=[word for _, word, meaning in terms if not meaning],
    )


COMPACT = ("luna", "terra", "sol", "astra", "selective")


def prepare_capture(db, provider, replay, article=None):
    article = article or ARTICLE
    # Only the temporary benchmark copy receives these triggers. Preserve
    # validated sentence annotations before the worker deletes its checkpoints.
    db.executescript("""
        CREATE TABLE captured(first_sentence INTEGER PRIMARY KEY, analysis TEXT);
        CREATE TRIGGER capture AFTER INSERT ON import_batches BEGIN
            INSERT OR REPLACE INTO captured VALUES(new.first_sentence, new.analysis);
        END;
    """)
    if replay:
        saved = json.loads((replay / (provider + ".json")).read_text())
        if (saved["provider"] != provider or saved["source_sha256"] !=
                hashlib.sha256(article.read_bytes()).hexdigest()):
            raise ValueError("Replay requires the same provider and the original article")
        db.executemany("INSERT INTO captured VALUES(?,?)", [
            (b["start"], json.dumps(b["analysis"], ensure_ascii=False)) for b in saved["batches"]
        ])
        db.execute("""CREATE TRIGGER restore AFTER INSERT ON imports BEGIN
            INSERT INTO import_batches SELECT new.id,first_sentence,analysis FROM captured;
        END""")


def capture_result(path, provider, metrics, directory, replay, article=None):
    article = article or ARTICLE
    with sqlite3.connect(path.as_uri() + "?mode=ro", uri=True) as db:
        batches = [dict(start=i, analysis=json.loads(a)) for i, a in db.execute(
            "SELECT * FROM captured ORDER BY first_sentence")]
        grammar = [dict(position=pos, title=title, meaning=meaning, note=note)
                   for pos, title, meaning, note in db.execute("""
            SELECT l.position+1,e.text,e.meaning,coalesce(u.note,'')
            FROM imports i JOIN links l ON l.parent=i.entry_id AND l.role='part'
            JOIN links g ON g.parent=l.child AND g.role='grammar'
            JOIN entries e ON e.id=g.child
            LEFT JOIN grammar_usage u ON u.parent=g.parent AND u.rule=g.child
            ORDER BY l.position,g.position""")]
    result = dict(provider=provider, source_sha256=hashlib.sha256(article.read_bytes()).hexdigest(),
                  replay=bool(replay), metrics=metrics, grammar=grammar, batches=batches)
    directory.mkdir(mode=0o700, parents=True, exist_ok=True)
    with (directory / (provider + ".json")).open("x") as stream:
        json.dump(result, stream, ensure_ascii=False, indent=2)
        stream.write("\n")


def trial(tmp, provider, binary, save=None, replay=None, article=None):
    article = article or ARTICLE
    path = tmp / (provider + ".sqlite")
    shutil.copyfile(tmp / "seed.sqlite", path)
    if save or replay:
        with sqlite3.connect(path) as db:
            prepare_capture(db, provider, replay, article)
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        port = str(listener.getsockname()[1])
    url = "http://127.0.0.1:" + port + "/api/"
    # Keep model comparisons isolated. A metered Luna trial must never
    # silently include a more expensive model or save its answer as Luna's.
    env = dict(os.environ, BASE_DB=str(path), BASE_PORT=port, BASE_LOG_TERMS="0",
               BASE_MODEL_FALLBACK="0", BASE_ASSESS_NEW="0")
    if replay:
        # Fail closed if segmentation or batch boundaries changed.
        env["BASE_CODEX_BIN"] = str(tmp / "offline-no-codex")
    log = tmp / (provider + ".log")
    with log.open("w") as stream:
        proc = subprocess.Popen([binary], cwd=ROOT, env=env, stdout=stream, stderr=stream)
        try:
            for _ in range(200):
                if proc.poll() is not None:
                    raise RuntimeError("Benchmark server failed to start")
                try:
                    with urlopen(url + "config", timeout=2) as response:
                        json.load(response)
                    break
                except OSError:
                    time.sleep(.05)
            else:
                raise TimeoutError("Benchmark server unavailable")
            req = Request(url + "import?provider=" + provider,
                          data=json.dumps({"text": article.read_text()}).encode(),
                          headers={"Content-Type": "application/json"})
            start = time.monotonic()
            with urlopen(req, timeout=15) as response:
                job = json.load(response)["job_id"]
            while time.monotonic() - start < 2700:
                with urlopen(url + "imports", timeout=15) as response:
                    status = next(row for row in json.load(response) if row["id"] == job)
                if status["status"] == "completed":
                    elapsed = time.monotonic() - start
                    break
                if status["status"] == "failed":
                    raise RuntimeError(status["error"])
                time.sleep(.05)
            else:
                raise TimeoutError("Import exceeded 45 minutes")
        finally:
            proc.terminate()
            proc.wait(timeout=15)
    metrics = report(path, elapsed, article)
    if replay:
        metrics["replayed"] = True
        if metrics["model_calls"] or metrics["by_model"]:
            raise ValueError("Replay did not match the saved batches")
        for key in ("input_tokens", "cached_input_tokens", "output_tokens", "total_tokens", "estimated_credits"):
            metrics[key] = 0
    if save:
        capture_result(path, provider, metrics, save, replay, article)
    return metrics


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("providers", nargs="+", choices=("local", "codex", "split", "luna", "terra", "sol", "astra", "selective"),
                        help="All modes except local send the article to your signed-in Codex account")
    parser.add_argument("--save", type=Path, help="Keep per-sentence responses and resulting grammar in a new directory")
    parser.add_argument("--replay", type=Path, help="Offline replay of saved compact annotations")
    sources = parser.add_mutually_exclusive_group()
    sources.add_argument("--article", type=Path, default=ARTICLE, help="One source file (default article_1.md)")
    sources.add_argument("--all-articles", action="store_true", help="Run each numbered article in its own library")
    args = parser.parse_args()
    articles = [args.article]
    if args.all_articles:
        articles = sorted((p for p in ROOT.glob("article_*.md") if p.stem[8:].isdigit()),
                          key=lambda p: int(p.stem[8:]))
    if not articles or any(not p.is_file() for p in articles):
        parser.error("Missing article file")

    def directory(base, article):
        return base / article.stem if base and args.all_articles else base

    if args.replay and any(p not in (*COMPACT, "local") for p in args.providers):
        parser.error("Replay supports compact providers and local only")
    if args.save and any((directory(args.save, a) / (p + ".json")).exists()
                         for p in args.providers for a in articles):
        parser.error("Choose a new output directory to preserve previous measurements")
    subprocess.run(["cargo", "build", "--bin", "base", "--target-dir", "target"], cwd=ROOT, check=True)
    source = Path(os.environ.get("BASE_DB", ROOT / "data/base.sqlite")).resolve()
    with tempfile.TemporaryDirectory() as name:
        tmp = Path(name).resolve()
        src = sqlite3.connect(source.as_uri() + "?mode=ro", uri=True)
        seed = sqlite3.connect(tmp / "seed.sqlite")
        try:
            src.backup(seed)
            seed.execute("PRAGMA foreign_keys=ON")
            seed.execute("DELETE FROM imports")
            if seed.execute("SELECT 1 FROM sqlite_master WHERE name='analyzed_sentences'").fetchone():
                seed.execute("DELETE FROM analyzed_sentences")
            seed.commit()
        finally:
            src.close()
            seed.close()
        for article in articles:
            with tempfile.TemporaryDirectory(dir=tmp) as scratch:
                work = Path(scratch)
                shutil.copyfile(tmp / "seed.sqlite", work / "seed.sqlite")
                for provider in dict.fromkeys(args.providers):
                    result = trial(work, provider, ROOT / "target/debug/base",
                                   directory(args.save, article), directory(args.replay, article), article)
                    if args.all_articles:
                        result["article"] = article.name
                    print(json.dumps({provider: result}, ensure_ascii=False, indent=2), flush=True)


if __name__ == "__main__":
    main()
