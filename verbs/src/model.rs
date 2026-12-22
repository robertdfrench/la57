use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    env,
    fs::{self, File},
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

pub fn ask(
    log: &Path,
    prompt: &str,
    schema: &Value,
    review: bool,
    edit: Option<(&Path, &str)>,
) -> Result<Value> {
    let dir = tempfile::tempdir()?;
    let schema_file = dir.path().join("schema.json");
    let result = dir.path().join("result.json");
    fs::write(&schema_file, serde_json::to_vec(schema)?)?;
    let (key, default) = if review {
        ("REVIEW_MODEL", "gpt-6-sol")
    } else {
        ("GENERATION_MODEL", "gpt-6-luna")
    };
    let model = env::var(key).unwrap_or_else(|_| default.into());
    let mut cmd = Command::new(env::var_os("SRMEESEEKS_CODEX").unwrap_or_else(|| "codex".into()));
    cmd.args([
        "exec",
        "--ignore-user-config",
        "--ephemeral",
        "--skip-git-repo-check",
        "--sandbox",
        "read-only",
        "--json",
        "--model",
        &model,
        "--cd",
    ])
    .arg(dir.path());
    if let Some((path, session)) = edit {
        let exe = serde_json::to_string(&env::current_exe()?)?;
        let args = serde_json::to_string(&("mcp", path.canonicalize()?, session))?;
        cmd.arg("-c")
            .arg(format!("mcp_servers.verbgen.command={exe}"))
            .arg("-c")
            .arg(format!("mcp_servers.verbgen.args={args}"))
            .args([
                "-c",
                "mcp_servers.verbgen.required=true",
                "-c",
                r#"mcp_servers.verbgen.default_tools_approval_mode="approve""#,
            ]);
    }
    let output = File::create(log)?;
    let mut child = cmd
        .arg("--output-schema")
        .arg(schema_file)
        .arg("--output-last-message")
        .arg(&result)
        .arg("-")
        .stdin(Stdio::piped())
        .stderr(output.try_clone()?)
        .stdout(output)
        .spawn()
        .context("starting Codex")?;
    let sent = child.stdin.take().unwrap().write_all(prompt.as_bytes());
    let status = child.wait()?;
    ensure!(
        status.success(),
        "Codex exited with {status}, see {}",
        log.display()
    );
    sent?;
    crate::load(&result)
}
