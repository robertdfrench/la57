#![cfg(unix)]
use anyhow::{Result, ensure};
use rusqlite::Connection;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    process::Command,
    time::{Duration, Instant},
};

#[test]
fn release_resumes_the_script_without_repeating_work() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let db = Connection::open(&path)?;
    db.execute_batch(include_str!("../src/schema.sql"))?;
    db.execute_batch(
        "PRAGMA user_version=7;
        INSERT INTO entries(id,kind,text,normalized,meaning) VALUES
        (1,'word','café','café',''),
        (2,'sentence','Un café.','un café.','A coffee.'),
        (3,'sentence','Café.','café.','Coffee.');
        INSERT INTO links VALUES(2,1,'part',0),(3,1,'part',0);",
    )?;
    let model = dir.path().join("codex");
    fs::write(
        &model,
        r#"#!/bin/sh
set -eu
cat >/dev/null
echo call >> "$0.calls"
echo '{"results":[{"index":0,"target":"Café","decision":"resolve","answer":"coffee","explanation":"A beverage."}]}' > result.json
"#,
    )?;
    fs::set_permissions(&model, fs::Permissions::from_mode(0o755))?;
    let base = env!("CARGO_BIN_EXE_base");
    let command = |program| {
        let mut cmd = Command::new(program);
        cmd.env("BASE_BIN", base)
            .env("BASE_DB", &path)
            .env("BASE_CODEX_BIN", &model)
            .env("BASE_ROOT", env!("CARGO_MANIFEST_DIR"))
            .env("BASE_LOG_TERMS", "0")
            .env("BASE_PORT", "0")
            .env("BASE_RELEASE", "1234567")
            .env("BASE_START_MODE", "repaso")
            .env_remove("BASE_RESOLVE_AMBIGUITIES");
        cmd
    };
    let script = "scripts/resolve-ambiguities";
    let preview = command(script).arg("--dry-run").output()?;
    assert!(String::from_utf8(preview.stdout)?.contains("2 eligible cards"));
    assert!(!dir.path().join("codex.calls").exists());
    ensure!(command(script).args(["--limit", "1"]).status()?.success());
    // The second sentence has a different target spelling. Fail closed on
    // the first run, then return a valid deferral during release startup.
    let failure = command(script).output()?;
    ensure!(!failure.status.success());
    assert!(String::from_utf8(failure.stderr)?.contains("Mismatched model result"));
    fs::write(
        &model,
        r#"#!/bin/sh
set -eu
cat >/dev/null
echo call >> "$0.calls"
echo '{"results":[{"index":0,"target":"café","decision":"ambiguous","answer":"","explanation":"Needs review."}]}' > result.json
"#,
    )?;
    let log = dir.path().join("release.log");
    let mut child = command(base).stderr(fs::File::create(&log)?).spawn()?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(10) {
        if fs::read_to_string(&log)?.contains("ambiguity pass complete")
            || child.try_wait()?.is_some()
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let _ = child.kill();
    child.wait()?;
    let logs = fs::read_to_string(log)?;
    assert!(logs.contains("ambiguity pass complete"), "{logs}");
    ensure!(command(script).status()?.success());
    assert_eq!(
        fs::read_to_string(dir.path().join("codex.calls"))?
            .lines()
            .count(),
        3
    );
    let counts = db.query_row(
        "SELECT count(*), count(prompt) FROM repaso_model_reviews",
        [],
        |r| Ok((r.get::<_, usize>(0)?, r.get::<_, usize>(1)?)),
    )?;
    assert_eq!(counts, (2, 1));
    assert!(!dir.path().join("library.sqlite.repaso.sqlite3").exists());
    Ok(())
}
