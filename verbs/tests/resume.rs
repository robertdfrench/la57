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
    let checkpoint = read(&root, "work/abrir/conjugations.json");
    assert_eq!(checkpoint["forms_approved"], true);
    assert_eq!(checkpoint["glosses_approved"], false);
    assert_eq!(calls(&root), "edit\nreview\n".repeat(3));
    run(&root, &args, "repair", true);
    assert_eq!(calls(&root), "edit\nreview\n".repeat(4));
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

fn read(root: &Path, path: &str) -> Value {
    serde_json::from_slice(&fs::read(root.join(path)).unwrap()).unwrap()
}

fn calls(root: &Path) -> String {
    fs::read_to_string(root.join("calls")).unwrap()
}

#[test]
fn only_the_rejected_section_can_change_during_retries() {
    for mode in ["retry-forms", "retry-gloss"] {
        let tmp = setup();
        let root = tmp.path().join("verbs");
        run(&root, &["build", "abrir/conjugations"], mode, true);
        assert_eq!(calls(&root), "edit\nreview\n".repeat(2));
        let result = read(&root, "database/abrir/conjugations.json");
        assert_eq!(result["conjugations"]["participle"], "abierto");
        assert_eq!(result["english"], serde_json::json!(["to open"]));
    }
}

const GROUP: [&str; 2] = ["build", "abrir/indicative.present"];
const PUBLISHED: &str = "database/abrir/indicative.present.json";
const DRAFT: &str = "work/abrir/indicative.present.json";

#[test]
fn validation_failure_gets_a_single_row_repair_and_fresh_review() {
    let tmp = setup();
    let root = tmp.path().join("verbs");
    run(&root, &GROUP, "row-fix", true);
    assert_eq!(calls(&root), "edit\nreview\nexamples\nreview\nreview\n");
    let rows = read(&root, PUBLISHED);
    assert_eq!(rows[1]["blanked"], "____ el portón.");
    assert_eq!(rows[1]["english"], "I open the gate.");
    assert_eq!(rows[0]["full"], "Abro la puerta.");
    assert_eq!(rows[4]["full"], "Abro el sobre.");
}

#[test]
fn row_approvals_survive_retry_limit_and_restart() {
    let tmp = setup();
    let root = tmp.path().join("verbs");
    run(&root, &GROUP, "row-reject", false);
    assert!(!root.join(PUBLISHED).exists());
    assert_eq!(
        calls(&root),
        "edit\nreview\nexamples\nreview\nreview\nreview\n"
    );
    let checkpoint = read(&root, DRAFT);
    assert_eq!(checkpoint["pending_rows"], serde_json::json!([2]));
    run(&root, &GROUP, "row-resume", true);
    assert_eq!(calls(&root).matches("examples\n").count(), 1);
    let rows = read(&root, PUBLISHED);
    for i in [0, 2, 3, 4] {
        for key in ["full", "subject", "english"] {
            assert_eq!(rows[i][key], checkpoint["draft"]["examples"][i][key]);
        }
    }
}

#[test]
fn interrupted_review_keeps_individual_edits_without_publishing() {
    let tmp = setup();
    let root = tmp.path().join("verbs");
    run(&root, &GROUP, "row-interrupt", false);
    assert!(!root.join(PUBLISHED).exists());
    let checkpoint = read(&root, DRAFT);
    assert_eq!(
        checkpoint["draft"]["examples"][1]["full"],
        "Abro el portón."
    );
    run(&root, &GROUP, "row-interrupt", true);
    assert_eq!(calls(&root), "edit\nreview\nexamples\nreview\nreview\n");
}

#[test]
fn audit_and_build_block_paired_conflicts_without_rewriting_either_file() {
    let tmp = setup();
    let root = tmp.path().join("verbs");
    for verb in ["abrir", "abrirse"] {
        let dir = format!("database/{verb}");
        fs::create_dir_all(root.join(&dir)).unwrap();
        let file = format!("{dir}/conjugations.json");
        fs::copy(&file, root.join(&file)).unwrap();
    }
    run(&root, &["audit"], "", true);
    let path = "database/abrirse/conjugations.json";
    let mut table = read(&root, path);
    table["conjugations"]["indicative"]["present"]["yo"] = serde_json::json!("me abre");
    fs::write(root.join(path), table.to_string()).unwrap();
    let output = generator(&root, &["audit"], "").output().unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("indicative.present yo"));
    run(&root, &["build", "abrir/conjugations"], "", false);
    assert_eq!(read(&root, path), table);
    assert!(!root.join("calls").exists());
}

#[test]
fn unresolved_forms_cannot_be_approved_or_published_even_from_old_checkpoints() {
    let tmp = setup();
    let root = tmp.path().join("verbs");
    let args = ["build", "abrir/conjugations"];
    run(&root, &args, "ignore-conflict", false);
    assert!(!root.join("database/abrir/conjugations.json").exists());
    let path = "work/abrir/conjugations.json";
    let mut state = read(&root, path);
    assert_eq!(state["glosses_approved"], true);
    assert_eq!(state["forms_approved"], false);
    assert!(state["feedback"].as_str().unwrap().contains("abierto"));
    assert_eq!(calls(&root), "edit\nreview\nedit\nedit\n");
    state["stage"] = serde_json::json!("Approved");
    state["forms_approved"] = serde_json::json!(true);
    fs::write(root.join(path), state.to_string()).unwrap();
    run(&root, &args, "resolve-conflict", true);
    let published = read(&root, "database/abrir/conjugations.json");
    assert_eq!(published["conjugations"]["participle"], "abierto");
    assert_eq!(calls(&root), "edit\nreview\nedit\nedit\nedit\nreview\n");
}
