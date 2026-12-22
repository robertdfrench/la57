use serde_json::Value;
use std::{fs, path::Path, process::Command};

fn setup() -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("verbs");
    fs::create_dir(&root).unwrap();
    for f in ["schema.json", "parts.jq", "pronominal-extension.json"] {
        fs::copy(f, root.join(f)).unwrap();
    }
    temp
}

fn generator(root: &Path, args: &[&str], mode: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_verbgen"));
    command
        .args(args)
        .current_dir(root)
        .env(
            "SRMEESEEKS_CODEX",
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fake-codex.py"),
        )
        .env("SCENARIO", mode);
    command
}

fn wait_for(path: &Path) {
    for _ in 0..300 {
        if path.exists() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("timed out waiting for {}", path.display());
}

fn run(root: &Path, args: &[&str], mode: &str, success: bool) {
    let result = generator(root, args, mode).output().unwrap();
    assert_eq!(
        result.status.success(),
        success,
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn resumes_edits_review_repairs_and_publication() {
    let tmp = setup();
    let root = tmp.path().join("verbs");
    let command = ["build", "abrir/conjugations"];
    let output = root.join("database/abrir/conjugations.json");
    let mut child = generator(&root, &command, "pause").spawn().unwrap();
    wait_for(&root.join("saved"));
    // Simulate an unclean shutdown while the MCP editor is still connected.
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(!output.exists());
    run(&root, &command, "resume", true);
    fs::write(root.join("resumed"), "").unwrap();
    wait_for(&root.join("stale-blocked"));
    let bytes = fs::read(&output).unwrap();
    let table: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(table["conjugations"]["participle"], "abierto");
    assert_eq!(table["english"], serde_json::json!(["to open"]));
    // A lost installation after approval needs only the atomic publish.
    fs::remove_file(&output).unwrap();
    run(&root, &command, "", true);
    assert_eq!(fs::read(&output).unwrap(), bytes);
    run(&root, &command, "", true);
    assert_eq!(
        fs::read_to_string(root.join("calls")).unwrap(),
        "edit\nedit\nreview\n"
    );

    let examples = ["build", "abrir/indicative.present"];
    run(&root, &examples, "review-failure", false);
    run(&root, &examples, "", true);
    run(&root, &examples, "", true);
    let rows: Value = serde_json::from_slice(
        &fs::read(root.join("database/abrir/indicative.present.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(rows[0]["blanked"], "____ la puerta.");
    assert_eq!(
        fs::read_to_string(root.join("calls")).unwrap(),
        "edit\nedit\nreview\nexamples\nreview\nreview\n"
    );
}

#[test]
fn rejected_tables_remain_unpublished_and_get_feedback() {
    let tmp = setup();
    let root = tmp.path().join("verbs");
    let args = ["build", "abrir/conjugations"];
    run(&root, &args, "reject", false);
    assert!(!root.join("database/abrir").exists());
    run(&root, &args, "repair", true);
    assert_eq!(
        fs::read_to_string(root.join("calls")).unwrap(),
        "edit\nreview\nedit\nreview\n"
    );
}

#[test]
fn a_discovery_batch_is_selected_and_merged_once() {
    let tmp = setup();
    let root = tmp.path().join("verbs");
    fs::create_dir(tmp.path().join("data")).unwrap();
    fs::write(tmp.path().join("data/verb-clauses.tsv"), "abrir\tyo\n").unwrap();
    fs::write(root.join("manifest.txt"), "comer\n").unwrap();
    for _ in 0..2 {
        run(&root, &["discover", "one"], "", true);
    }
    assert_eq!(
        fs::read_to_string(root.join("manifest.txt")).unwrap(),
        "abrir\ncomer\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("calls")).unwrap(),
        "discover\n"
    );
}
