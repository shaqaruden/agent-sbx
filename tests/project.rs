use serde_json::{json, Value};
use std::{fs, path::Path, process::{Command, Output}};
use tempfile::TempDir;

fn cli(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_agent-sbx"))
        .arg("--workspace").arg(root)
        .args(args)
        .output().unwrap()
}

fn git(root: &Path, args: &[&str]) {
    let result = Command::new("git").arg("-C").arg(root).args(args).output().unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
}

fn setup() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q"]);
    dir
}

fn legacy(root: &Path) -> Value {
    json!({
        "version": 1, "root": root, "default": "dev",
        "sandboxes": {
            "dev": {"name": "existing-dev", "kit": "sbx/pi:latest", "exclude": ["mcp"], "pending": false},
            "review": {"name": "existing-review", "kit": "sbx/pi:latest", "pending": true}
        }
    })
}

fn write(root: &Path, name: &str, value: &Value) {
    fs::write(root.join(name), serde_json::to_vec_pretty(value).unwrap()).unwrap();
}

fn read(root: &Path) -> Value {
    serde_json::from_slice(&fs::read(root.join(".sandbox.json")).unwrap()).unwrap()
}

fn expect_success(result: Output) {
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
}

#[test]
fn migrates_from_subdirectory_and_retains_original() {
    let dir = setup();
    let root = dir.path();
    write(root, ".pi-sandbox.json", &legacy(root));
    let original = fs::read(root.join(".pi-sandbox.json")).unwrap();
    fs::create_dir(root.join("src")).unwrap();
    expect_success(cli(&root.join("src"), &["migrate"]));
    let next = read(root);
    assert_eq!(next["version"], 2);
    assert_eq!(next["defaultAgent"], "pi");
    assert_eq!(next["agents"]["pi"]["sandboxes"]["dev"]["name"], "existing-dev");
    assert_eq!(next["agents"]["pi"]["sandboxes"]["dev"]["exclude"], json!(["mcp"]));
    assert_eq!(next["agents"]["pi"]["sandboxes"]["review"]["pending"], true);
    assert_eq!(next["agents"]["copilot"]["sandboxes"], json!({}));
    assert_eq!(fs::read(root.join(".pi-sandbox.json")).unwrap(), original);
    let ignored = Command::new("git").arg("-C").arg(root)
        .args(["check-ignore", ".sandbox.json"]).output().unwrap();
    assert!(ignored.status.success());
}

#[test]
fn preferences_are_isolated_and_unknown_fields_survive() {
    let dir = setup();
    let root = dir.path();
    write(root, ".pi-sandbox.json", &legacy(root));
    expect_success(cli(root, &["migrate"]));
    let mut config = read(root);
    config["futureField"] = json!({"enabled": true});
    config["agents"]["pi"]["sandboxes"]["dev"]["customField"] = json!("keep");
    config["agents"]["pi"]["preferences"]["model"] = json!("pi-model");
    write(root, ".sandbox.json", &config);
    expect_success(cli(root, &["preferences", "--agent", "copilot", "--model", "copilot-model", "--effort", "high"]));
    let next = read(root);
    assert_eq!(next["agents"]["pi"]["preferences"]["model"], "pi-model");
    assert_eq!(next["agents"]["copilot"]["preferences"]["model"], "copilot-model");
    assert_eq!(next["futureField"], json!({"enabled": true}));
    assert_eq!(next["agents"]["pi"]["sandboxes"]["dev"]["customField"], "keep");
    expect_success(cli(root, &["default", "existing-review", "--agent", "pi"]));
    assert_eq!(read(root)["agents"]["pi"]["default"], "review");
}

#[test]
fn refuses_tracked_legacy_metadata() {
    let dir = setup();
    let root = dir.path();
    write(root, ".pi-sandbox.json", &legacy(root));
    git(root, &["add", ".pi-sandbox.json"]);
    let result = cli(root, &["migrate"]);
    assert!(!result.status.success());
    assert!(!root.join(".sandbox.json").exists());
}

#[test]
fn refuses_invalid_metadata_and_unimplemented_new_without_writes() {
    let dir = setup();
    let root = dir.path();
    assert!(!cli(root, &["new", "dev"]).status.success());
    assert!(!root.join(".sandbox.json").exists());
    let mut old = legacy(root);
    old["version"] = json!(9);
    write(root, ".pi-sandbox.json", &old);
    assert!(!cli(root, &["migrate"]).status.success());
    assert!(!root.join(".sandbox.json").exists());
}

#[cfg(unix)]
#[test]
fn routes_sessions_and_update_through_sbx_without_shell_expansion() {
    use std::os::unix::fs::PermissionsExt;
    let dir = setup();
    let root = dir.path();
    write(root, ".pi-sandbox.json", &legacy(root));
    expect_success(cli(root, &["migrate"]));
    let mut config = read(root);
    config["agents"]["copilot"]["sandboxes"]["dev"] =
        json!({"name": "existing-copilot", "kit": "copilot"});
    write(root, ".sandbox.json", &config);
    let bin = root.join("bin");
    fs::create_dir(&bin).unwrap();
    let mock = bin.join("sbx");
    fs::write(&mock, r#"#!/bin/sh
if [ "$1" = ls ]; then
    printf '%s\n' existing-dev existing-review existing-copilot
else
    printf '%s\n' "$@" >> "$TRACE"
    printf '%s\n' '---' >> "$TRACE"
fi
"#).unwrap();
    fs::set_permissions(&mock, fs::Permissions::from_mode(0o755)).unwrap();
    let trace = root.join("trace");
    let path = std::env::join_paths(std::iter::once(bin).chain(
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
    )).unwrap();
    let call = |args: &[&str]| Command::new(env!("CARGO_BIN_EXE_agent-sbx"))
        .arg("--workspace").arg(root).args(args)
        .env("PATH", &path).env("TRACE", &trace).output().unwrap();
    expect_success(call(&["resume", "--agent", "pi", "--session", "id with spaces"]));
    expect_success(call(&["resume", "--agent", "copilot", "--session", "test-id"]));
    expect_success(call(&["update", "--agent", "pi", "--", "--all"]));
    let logs = fs::read_to_string(&trace).unwrap();
    assert!(logs.contains("run\n--name\nexisting-dev\n--\n--session\nid with spaces\n---"));
    assert!(logs.contains("run\n--name\nexisting-copilot\n--\n--resume=test-id\n---"));
    assert!(logs.contains("exec\nexisting-dev\npi\nupdate\n--all\n---"));
    assert_eq!(read(root)["defaultAgent"], "copilot");
    let before = fs::read(&trace).unwrap();
    assert!(!call(&["open", "review", "--agent", "pi"]).status.success());
    assert_eq!(fs::read(&trace).unwrap(), before);
}
