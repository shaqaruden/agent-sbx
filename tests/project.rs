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
fn refuses_invalid_metadata_and_invalid_new_without_writes() {
    let dir = setup();
    let root = dir.path();
    assert!(!cli(root, &["new", "bad label"]).status.success());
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
    config["agents"]["codex"]["sandboxes"]["dev"] =
        json!({"name": "existing-codex", "kit": "codex"});
    config["agents"]["claude"]["sandboxes"]["dev"] =
        json!({"name": "existing-claude", "kit": "claude"});
    write(root, ".sandbox.json", &config);
    let bin = root.join("bin");
    fs::create_dir(&bin).unwrap();
    let mock = bin.join("sbx");
    fs::write(&mock, r#"#!/bin/sh
if [ "$1" = ls ]; then
    printf '%s\n' existing-dev existing-review existing-copilot existing-codex existing-claude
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
    expect_success(call(&["resume", "--agent", "codex", "--session", "codex-id", "--effort", "high"]));
    expect_success(call(&["continue", "--agent", "codex"]));
    expect_success(call(&["update", "--agent", "codex"]));
    expect_success(call(&["login", "--agent", "codex"]));
    expect_success(call(&["login", "--agent", "codex", "--api-key"]));
    let logs = fs::read_to_string(&trace).unwrap();
    assert!(logs.contains("run\n--name\nexisting-codex\n--\nresume\n--dangerously-bypass-approvals-and-sandbox\n--config\nmodel_reasoning_effort=\"high\"\ncodex-id\n---"));
    assert!(logs.contains("resume\n--dangerously-bypass-approvals-and-sandbox\n--last\n---"));
    assert!(logs.contains("exec\nexisting-codex\ncodex\nupdate\n---"));
    assert!(logs.contains("secret\nset\nopenai\n--oauth\n---"));
    assert!(logs.contains("secret\nset\nopenai\n---"));
    assert_eq!(read(root)["defaultAgent"], "codex");
    expect_success(call(&["resume", "--agent", "claude", "--session", "claude-id", "--effort", "high"]));
    expect_success(call(&["continue", "--agent", "claude"]));
    expect_success(call(&["update", "--agent", "claude"]));
    expect_success(call(&["login", "--agent", "claude"]));
    expect_success(call(&["login", "--agent", "claude", "--api-key"]));
    let logs = fs::read_to_string(&trace).unwrap();
    assert!(logs.contains("run\n--name\nexisting-claude\n--\n--resume\nclaude-id\n--effort\nhigh\n---"));
    assert!(logs.contains("run\n--name\nexisting-claude\n--\n--continue\n---"));
    assert!(logs.contains("exec\nexisting-claude\nclaude\nupdate\n---"));
    assert!(logs.contains("exec\n-it\nexisting-claude\nclaude\nauth\nlogin\n---"));
    assert!(logs.contains("secret\nset\nanthropic\n--sandbox\nexisting-claude\n---"));
    assert!(!logs.contains("--dangerously-skip-permissions"));
    assert_eq!(read(root)["defaultAgent"], "claude");
    let before = fs::read(&trace).unwrap();
    assert!(!call(&["update", "--sandbox", "review", "--agent", "pi"]).status.success());
    assert_eq!(fs::read(&trace).unwrap(), before);
}

#[cfg(unix)]
#[test]
fn provisioning_failure_is_recoverable_and_dry_run_is_read_only() {
    use std::os::unix::fs::PermissionsExt;
    let dir = setup();
    let root = dir.path();
    // Isolate host input, including native credentials which must not be staged.
    let pi = root.join("host-pi");
    let copilot = root.join("host-copilot");
    fs::create_dir_all(pi.join("skills/example")).unwrap();
    fs::create_dir_all(&copilot).unwrap();
    fs::write(pi.join("skills/example/SKILL.md"), "skill").unwrap();
    fs::write(pi.join("skills/example/.env"), "TOKEN=private").unwrap();
    fs::write(pi.join("auth.json"), "private").unwrap();
    write(&pi, "settings.json", &json!({"defaultModel":"model","packages":["npm:pi-gitnexus","npm:test"]}));
    write(&pi, "mcp.json", &json!({"mcpServers": {"safe": {"command":"npx"}, "secret": {"command":"npx","env":{"TOKEN":"hidden"}}}}));
    let bin = root.join("bin");
    fs::create_dir(&bin).unwrap();
    let mock = bin.join("sbx");
    fs::write(&mock, r#"#!/bin/sh
set -eu
printf '%s\n' "$*" >> "$TRACE"
case "$1" in
  ls) cat "$INVENTORY";;
  run)
    if [ "$#" -ge 6 ] && [ "$2" = "-d" ]; then
      printf '%s\n' "$4" >> "$INVENTORY"
    fi;;
  cp)
    cp "$2/plan.json" "$PLAN"
    if [ -f "$2/agent.tar" ]; then tar -tf "$2/agent.tar" > "$MEMBERS"; else : > "$MEMBERS"; fi;;
  exec)
    if [ "$2" = "-i" ]; then
      cat > /dev/null
      if [ -f "$FAIL" ]; then exit 42; fi
    fi;;
esac
"#).unwrap();
    fs::set_permissions(&mock, fs::Permissions::from_mode(0o755)).unwrap();
    let inventory = root.join("inventory");
    let plan = root.join("plan.json");
    let members = root.join("members");
    let trace = root.join("trace");
    let fail = root.join("fail");
    fs::write(&inventory, "").unwrap();
    fs::write(&fail, "").unwrap();
    let path = std::env::join_paths(std::iter::once(bin).chain(
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
    )).unwrap();
    let call = |args: &[&str]| Command::new(env!("CARGO_BIN_EXE_agent-sbx"))
        .arg("--workspace").arg(root).args(args)
        .env("PATH", &path).env("TRACE", &trace).env("INVENTORY", &inventory)
        .env("PLAN", &plan).env("MEMBERS", &members).env("FAIL", &fail)
        .env("PI_CODING_AGENT_DIR", &pi).env("COPILOT_HOME", &copilot)
        .env("AGENT_SBX_PI_TUI_DIR", root.join("missing-tui"))
        .output().unwrap();
    let result = call(&["new", "dev", "--agent", "pi", "--exclude", "rtk,gortex,claude-code,claude-bridge,gh"]);
    assert!(!result.status.success());
    let config = read(root);
    let sandbox = &config["agents"]["pi"]["sandboxes"]["dev"];
    assert_eq!(sandbox["pending"], true);
    assert_eq!(sandbox["exclude"], json!(["rtk","gortex","claude-code","claude-bridge","gh"]));
    let staged: Value = serde_json::from_slice(&fs::read(&plan).unwrap()).unwrap();
    assert_eq!(staged["packages"], json!(["npm:test"]));
    assert!(staged["mcp"]["mcpServers"].get("secret").is_none());
    assert!(staged["mcp"]["mcpServers"].get("safe").is_some());
    let names = fs::read_to_string(&members).unwrap();
    assert!(names.contains("SKILL.md"));
    assert!(!names.contains(".env"));
    assert!(!names.contains("auth.json"));

    fs::remove_file(&fail).unwrap();
    expect_success(call(&["sync", "--agent", "pi"]));
    assert_ne!(read(root)["agents"]["pi"]["sandboxes"]["dev"]["pending"], true);
    let before = fs::read(root.join(".sandbox.json")).unwrap();
    let trace_before = fs::read_to_string(&trace).unwrap();
    expect_success(call(&["sync", "--dry-run", "--exclude", "skills"]));
    assert_eq!(fs::read(root.join(".sandbox.json")).unwrap(), before);
    assert_eq!(fs::read_to_string(&trace).unwrap(), format!("{trace_before}ls --quiet\n"));
    expect_success(call(&["sync", "--exclude", "skills"]));
    assert_eq!(read(root)["agents"]["pi"]["sandboxes"]["dev"]["exclude"], json!(["skills"]));
    assert!(fs::read_to_string(&members).unwrap().is_empty());

    // A second agent uses an independent mapping and preserves the Pi state.
    expect_success(call(&["new", "dev", "--agent", "copilot", "--exclude", "plugins,rtk,gortex,gh"]));
    let config = read(root);
    let pi_name = config["agents"]["pi"]["sandboxes"]["dev"]["name"].as_str().unwrap();
    let copilot_name = config["agents"]["copilot"]["sandboxes"]["dev"]["name"].as_str().unwrap();
    assert_ne!(pi_name, copilot_name);
    assert_eq!(config["defaultAgent"], "copilot");

    // Private Codex skills must not be placed in Docker's shared mount.
    // Explicitly scope host sources to the test and skip unrelated skills.
    let empty_codex = root.join("host-codex");
    fs::create_dir(&empty_codex).unwrap();
    let empty_codex_str = empty_codex.to_str().unwrap();
    expect_success(call(&["new", "dev", "--agent", "codex", "--codex-dir", empty_codex_str,
        "--exclude", "skills,plugins,rtk,gortex,gh", "--persist-sessions"]));
    let config = read(root);
    let spec = &config["agents"]["codex"]["sandboxes"]["dev"];
    assert_eq!(spec["persist_sessions"], true);
    let trace = fs::read_to_string(&trace).unwrap();
    assert!(trace.contains(&format!("run -d --name {} --skills=off codex --kit sbx/codex-sessions:1.0.0", spec["name"].as_str().unwrap())));
    assert!(!trace.lines().any(|line| line.contains("--skills=off") && line.contains("copilot")));
    let claude = root.join("host-claude");
    fs::create_dir_all(claude.join("commands")).unwrap();
    fs::write(claude.join("commands/review.md"), "Review").unwrap();
    fs::write(claude.join(".credentials.json"), "private").unwrap();
    write(&claude,"settings.json",&json!({
        "model":"opus","env":{"ANTHROPIC_API_KEY":"private"},"permissions":{"allow":["Bash(*)"]},
        "hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"echo portable"},{"type":"command","command":"C:\\host\\hook.exe"}]}]},
        "enabledPlugins":{"good@claude-plugins-official":true,"gortex@gortex":true}
    }));
    write(&claude,".claude.json",&json!({"oauthAccount":{"emailAddress":"private"},"projects":{"private":{}},
        "mcpServers":{"safe":{"type":"http","url":"https://example.org/mcp"},"secret":{"type":"stdio","command":"npx","env":{"TOKEN":"private"}}}}));
    expect_success(call(&["new","dev","--agent","claude","--claude-dir",claude.to_str().unwrap(),
        "--exclude","shared-skills,rtk,gortex,gh","--persist-sessions"]));
    let config = read(root);
    let spec = &config["agents"]["claude"]["sandboxes"]["dev"];
    assert_eq!(spec["persist_sessions"], true);
    let trace = fs::read_to_string(root.join("trace")).unwrap();
    assert!(trace.contains(&format!("run -d --name {} --skills=off claude --kit sbx/claude-sessions:1.0.0", spec["name"].as_str().unwrap())));
    let raw = fs::read_to_string(&plan).unwrap();
    assert!(!raw.contains("private"));
    let staged: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(staged["prefs"],json!({"model":"opus"}));
    assert_eq!(staged["plugins"],json!(["good@claude-plugins-official"]));
    assert_eq!(staged["mcp"]["mcpServers"],json!({"safe":{"type":"http","url":"https://example.org/mcp"}}));
    assert_eq!(staged["hooks"]["PreToolUse"][0]["hooks"],json!([{"type":"command","command":"echo portable"}]));
    let names = fs::read_to_string(&members).unwrap();
    assert!(names.contains("review.md"));
    assert!(!names.contains("credentials"));
}

#[cfg(unix)]
#[test]
fn gh_login_checks_auth_and_pipes_only_to_scoped_secret() {
    use std::os::unix::fs::PermissionsExt;
    let dir = setup();
    let root = dir.path();
    write(root, ".pi-sandbox.json", &legacy(root));
    expect_success(cli(root, &["migrate"]));
    let mut config = read(root);
    config["agents"]["copilot"]["sandboxes"]["dev"] =
        json!({"name":"existing-copilot","kit":"copilot"});
    write(root, ".sandbox.json", &config);
    let bin = root.join("bin");
    fs::create_dir(&bin).unwrap();
    let gh = bin.join("gh");
    let sbx = bin.join("sbx");
    fs::write(&gh, r#"#!/bin/sh
set -eu
printf '%s\n' "gh $*" >> "$TRACE"
case "$*" in
  "auth status --active --hostname github.com") test ! -f "$FAIL";;
  "auth token --hostname github.com")
    if [ ! -f "$EMPTY" ]; then printf '%s\n' 'gho_fake_test_token'; fi;;
  *) exit 1;;
esac
"#).unwrap();
    fs::write(&sbx, r#"#!/bin/sh
set -eu
printf '%s\n' "sbx $*" >> "$TRACE"
case "$*" in
  "ls --quiet") printf '%s\n' existing-dev existing-copilot;;
  "secret set github --sandbox existing-copilot --force")
    IFS= read -r token
    test "$token" = 'gho_fake_test_token'
    if [ -f "$SECRET_FAIL" ]; then exit 2; fi
    # Deliberately emit mock secret to verify the wrapper does not relay it.
    printf '%s\n' "$token";;
  "run -d --name existing-copilot"|"exec -it existing-copilot copilot login --web-flow"|"exec -it existing-copilot copilot login --device-code"|"run -d --name existing-dev"|"exec -it existing-dev claude auth login"|"exec -it existing-dev pi auth login openai-codex") ;;
  *) exit 1;;
esac
"#).unwrap();
    for mock in [&gh, &sbx] {
        fs::set_permissions(mock, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let trace = root.join("trace");
    let fail = root.join("fail");
    let empty = root.join("empty");
    let secret_fail = root.join("secret-fail");
    let path = std::env::join_paths(std::iter::once(bin).chain(
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
    )).unwrap();
    let call = |args: &[&str]| Command::new(env!("CARGO_BIN_EXE_agent-sbx"))
        .arg("--workspace").arg(root).args(args)
        .env("PATH", &path).env("TRACE", &trace).env("FAIL", &fail)
        .env("EMPTY", &empty).env("SECRET_FAIL", &secret_fail).output().unwrap();
    let args = ["login", "--agent", "copilot", "--gh"];

    fs::write(&fail, "").unwrap();
    let result = call(&args);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("not authenticated"));
    assert!(!fs::read_to_string(&trace).unwrap().contains("auth token"));
    assert!(!fs::read_to_string(&trace).unwrap().contains("secret set"));
    fs::remove_file(&fail).unwrap();

    fs::write(&empty, "").unwrap();
    assert!(!call(&args).status.success());
    assert!(!fs::read_to_string(&trace).unwrap().contains("secret set"));
    fs::remove_file(&empty).unwrap();

    let before = fs::read(root.join(".sandbox.json")).unwrap();
    let result = call(&args);
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    assert!(!String::from_utf8_lossy(&result.stdout).contains("gho_fake_test_token"));
    assert!(!String::from_utf8_lossy(&result.stderr).contains("gho_fake_test_token"));
    let log = fs::read_to_string(&trace).unwrap();
    assert!(log.contains("gh auth status --active --hostname github.com\ngh auth token --hostname github.com\nsbx secret set github --sandbox existing-copilot --force"));
    assert!(!log.contains("gho_fake_test_token"));
    assert_eq!(fs::read(root.join(".sandbox.json")).unwrap(), before);

    fs::write(&secret_fail, "").unwrap();
    assert!(!call(&args).status.success());
    fs::remove_file(&secret_fail).unwrap();

    expect_success(call(&["login", "--agent", "copilot"]));
    expect_success(call(&["login", "--agent", "copilot", "--device-code"]));
    expect_success(call(&["login", "claude", "--agent", "pi"]));
    expect_success(call(&["login", "codex", "--agent", "pi"]));
    let before = fs::read(&trace).unwrap();
    assert!(!call(&["login", "--agent", "pi", "--gh"]).status.success());
    assert!(!call(&["login", "--agent", "copilot", "--gh", "--device-code"]).status.success());
    assert_eq!(fs::read(&trace).unwrap(), before);
}

#[cfg(unix)]
#[test]
fn remove_checks_deletion_and_preserves_independent_project_state() {
    use std::os::unix::fs::PermissionsExt;
    let dir = setup();
    let root = dir.path();
    write(root, ".pi-sandbox.json", &legacy(root));
    expect_success(cli(root, &["migrate"]));
    let mut config = read(root);
    config["defaultAgent"] = json!("copilot");
    config["agents"]["pi"]["preferences"]["model"] = json!("pi-model");
    config["agents"]["copilot"]["sandboxes"]["dev"] =
        json!({"name":"existing-copilot","kit":"copilot"});
    config["agents"]["copilot"]["preferences"]["model"] = json!("copilot-model");
    write(root, ".sandbox.json", &config);
    let bin = root.join("bin");
    fs::create_dir(&bin).unwrap();
    let mock = bin.join("sbx");
    fs::write(&mock, r#"#!/bin/sh
set -eu
printf '%s\n' "$*" >> "$TRACE"
case "$1" in
  ls)
    if [ "$2" = "--json" ]; then
      printf '%s\n' '[{"name":"existing-dev","status":"running"},{"name":"existing-review","status":"stopped"},{"name":"existing-copilot","status":"stopped"}]'
    else
      cat "$INVENTORY"
    fi;;
  rm)
    if [ -f "$FAIL" ]; then exit 42; fi
    if [ -f "$CANCEL" ]; then exit 0; fi
    shift
    if [ "$1" = "--force" ]; then shift; fi
    test "$#" = 1
    # Only the intended registered name is removed.
    grep -Fxv "$1" "$INVENTORY" > "$INVENTORY.next" || test "$?" -eq 1
    mv "$INVENTORY.next" "$INVENTORY";;
  *) exit 1;;
esac
"#).unwrap();
    fs::set_permissions(&mock, fs::Permissions::from_mode(0o755)).unwrap();
    let trace = root.join("trace");
    let inventory = root.join("inventory");
    let fail = root.join("fail");
    let cancel = root.join("cancel");
    fs::write(&inventory, "existing-dev\nexisting-review\nexisting-copilot\nunrelated\n").unwrap();
    let path = std::env::join_paths(std::iter::once(bin).chain(
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
    )).unwrap();
    let call = |args: &[&str]| Command::new(env!("CARGO_BIN_EXE_agent-sbx"))
        .arg("--workspace").arg(root).args(args)
        .env("PATH", &path).env("TRACE", &trace).env("INVENTORY", &inventory)
        .env("FAIL", &fail).env("CANCEL", &cancel).output().unwrap();
    let original = fs::read(root.join(".sandbox.json")).unwrap();
    let remove = ["remove", "dev", "--agent", "pi"];
    let list = call(&["list"]);
    assert!(list.status.success());
    let list = String::from_utf8_lossy(&list.stdout);
    assert!(list.contains("pi\tdev\texisting-dev\trunning"));
    assert!(list.contains("pi\treview\texisting-review\tpending"));
    assert!(list.contains("copilot\tdev\texisting-copilot\tstopped"));

    fs::write(&fail, "").unwrap();
    assert!(!call(&remove).status.success());
    assert_eq!(fs::read(root.join(".sandbox.json")).unwrap(), original);
    fs::remove_file(&fail).unwrap();
    fs::write(&cancel, "").unwrap();
    let result = call(&remove);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("still exists"));
    assert_eq!(fs::read(root.join(".sandbox.json")).unwrap(), original);
    fs::remove_file(&cancel).unwrap();

    // Never send unregistered names to Docker.
    let before = fs::read(&trace).unwrap();
    assert!(!call(&["remove", "unrelated", "--agent", "pi", "--force"]).status.success());
    assert_eq!(fs::read(&trace).unwrap(), before);

    // A retained association preserves metadata byte-for-byte and can be
    // removed later as stale state, without sending another deletion.
    expect_success(call(&["remove", "existing-dev", "--agent", "pi", "--force", "--keep-registration"]));
    assert!(fs::read_to_string(&trace).unwrap().contains("rm --force existing-dev"));
    assert_eq!(fs::read(root.join(".sandbox.json")).unwrap(), original);
    let count = fs::read_to_string(&trace).unwrap().lines().filter(|l| l.starts_with("rm ")).count();
    expect_success(call(&remove));
    assert_eq!(fs::read_to_string(&trace).unwrap().lines().filter(|l| l.starts_with("rm ")).count(), count);
    let config = read(root);
    assert_eq!(config["agents"]["pi"]["default"], "review");
    assert_eq!(config["agents"]["pi"]["preferences"]["model"], "pi-model");
    assert_eq!(config["agents"]["copilot"]["sandboxes"]["dev"]["name"], "existing-copilot");
    assert_eq!(config["defaultAgent"], "copilot");

    expect_success(call(&["remove", "review", "--agent", "pi"]));
    let config = read(root);
    assert_eq!(config["agents"]["pi"]["default"], "dev");
    assert_eq!(config["agents"]["pi"]["sandboxes"], json!({}));
    assert_eq!(config["agents"]["pi"]["preferences"]["model"], "pi-model");
    expect_success(call(&["remove", "dev"]));
    let config = read(root);
    assert_eq!(config["agents"]["copilot"]["sandboxes"], json!({}));
    assert_eq!(config["agents"]["copilot"]["preferences"]["model"], "copilot-model");
    assert!(root.join(".pi-sandbox.json").exists());
    assert_eq!(fs::read_to_string(&inventory).unwrap(), "unrelated\n");
}

#[test]
fn project_lock_blocks_other_processes_and_is_reusable() {
    use sha2::{Digest, Sha256};
    use std::fs::OpenOptions;
    let dir = setup();
    let root = dir.path();
    let host = tempfile::tempdir().unwrap();
    write(root, ".pi-sandbox.json", &legacy(root));
    let call = |args: &[&str]| Command::new(env!("CARGO_BIN_EXE_agent-sbx"))
        .arg("--workspace").arg(root).args(args)
        .env("HOME", host.path()).env("USERPROFILE", host.path()).output().unwrap();
    let original = fs::read(root.join(".pi-sandbox.json")).unwrap();
    let lock_dir = host.path().join(".agent-sbx/locks");
    fs::create_dir_all(&lock_dir).unwrap();
    let canonical = root.canonicalize().unwrap();
    let hash = Sha256::digest(canonical.as_os_str().as_encoded_bytes());
    let lock_path = lock_dir.join(format!("{hash:x}.lock"));
    let lock = OpenOptions::new().read(true).write(true).create_new(true).open(&lock_path).unwrap();
    lock.try_lock().unwrap();

    // Migration and metadata writes must be rejected before changing anything.
    let result = call(&["migrate"]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("Another agent-sbx command"));
    assert!(!root.join(".sandbox.json").exists());
    assert_eq!(fs::read(root.join(".pi-sandbox.json")).unwrap(), original);

    drop(lock);
    expect_success(call(&["migrate"]));
    let original = fs::read(root.join(".sandbox.json")).unwrap();
    let lock = OpenOptions::new().read(true).write(true).open(&lock_path).unwrap();
    lock.try_lock().unwrap();
    let result = call(&["preferences", "--agent", "pi", "--model", "changed"]);
    assert!(!result.status.success());
    assert_eq!(fs::read(root.join(".sandbox.json")).unwrap(), original);

    // The persistent lock file is not a stale lock after its owner closes.
    drop(lock);
    expect_success(call(&["preferences", "--agent", "pi", "--model", "changed"]));
    assert_eq!(read(root)["agents"]["pi"]["preferences"]["model"], "changed");
    assert!(lock_path.is_file());
}

#[cfg(unix)]
#[test]
fn opening_an_interactive_session_releases_project_lock() {
    use std::{os::unix::fs::PermissionsExt, thread, time::{Duration, Instant}};
    let dir = setup();
    let root = dir.path();
    write(root, ".pi-sandbox.json", &legacy(root));
    expect_success(cli(root, &["migrate"]));
    let bin = root.join("bin");
    fs::create_dir(&bin).unwrap();
    let mock = bin.join("sbx");
    fs::write(&mock, r#"#!/bin/sh
set -eu
case "$*" in
  "ls --quiet") printf '%s\n' existing-dev;;
  "run --name existing-dev")
    : > "$ATTACHED"
    # Keep the mock session attached until the test finishes or times out.
    tries=0
    while [ ! -f "$DONE" ] && [ "$tries" -lt 100 ]; do
      sleep 0.1
      tries=$((tries+1))
    done;;
  *) exit 1;;
esac
"#).unwrap();
    fs::set_permissions(&mock, fs::Permissions::from_mode(0o755)).unwrap();
    let attached = root.join("attached");
    let done = root.join("done");
    let path = std::env::join_paths(std::iter::once(bin).chain(
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
    )).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_agent-sbx"))
        .arg("--workspace").arg(root).args(["open", "--agent", "pi"])
        .env("PATH", &path).env("ATTACHED", &attached).env("DONE", &done)
        .spawn().unwrap();
    let start = Instant::now();
    while !attached.exists() && start.elapsed() < Duration::from_secs(5) {
        thread::sleep(Duration::from_millis(25));
    }
    let was_attached = attached.exists();
    let result = cli(root, &["preferences", "--agent", "pi", "--model", "concurrent"]);
    fs::write(&done, "").unwrap();
    let status = child.wait().unwrap();
    assert!(was_attached && status.success());
    expect_success(result);
    assert_eq!(read(root)["agents"]["pi"]["preferences"]["model"], "concurrent");
}

#[test]
fn codex_preferences_are_independent_and_legacy_v2_loads() {
    let dir = setup();
    let root = dir.path();
    write(root, ".pi-sandbox.json", &legacy(root));
    expect_success(cli(root, &["migrate"]));
    let mut config = read(root);
    config["agents"].as_object_mut().unwrap().remove("codex");
    config["agents"].as_object_mut().unwrap().remove("claude");
    config["agents"]["pi"]["preferences"]["model"] = json!("pi-model");
    write(root, ".sandbox.json", &config);
    expect_success(cli(root, &["preferences", "--agent", "codex", "--model", "codex-model",
        "--effort", "xhigh", "--reasoning-summary", "detailed", "--personality", "none",
        "--service-tier", "fast"]));
    let result = read(root);
    assert_eq!(result["agents"]["pi"]["preferences"]["model"], "pi-model");
    assert_eq!(result["agents"]["codex"]["preferences"]["model"], "codex-model");
    assert_eq!(result["agents"]["codex"]["preferences"]["service_tier"], "fast");
    assert_eq!(result["defaultAgent"], "pi");
    expect_success(cli(root, &["preferences", "--agent", "claude", "--model", "opus", "--effort", "high"]));
    let result = read(root);
    assert_eq!(result["agents"]["claude"]["preferences"]["model"], "opus");
    assert_eq!(result["agents"]["codex"]["preferences"]["model"], "codex-model");
    assert_eq!(result["defaultAgent"], "pi");
    assert!(!cli(root, &["preferences", "--agent", "copilot", "--personality", "none"]).status.success());
}

