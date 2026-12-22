// Host-side staging. The guest applies a portable plan and the original
// provisioning script, never copying the host's authentication/session state.
use crate::{agent::Agent, cli::ProvisionArgs, sbx::Sbx};
use anyhow::{bail, Context, Result};
use serde_json::{json, Map, Value};
use std::{
    collections::BTreeSet,
    env, fs,
    io,
    path::{Path, PathBuf},
    process::Command,
};

const GUEST_SCRIPT: &str = include_str!("provision_guest.sh");
const EXCLUSIONS: &[&str] = &[
    "skills", "instructions", "settings", "mcp", "plugins", "agents", "extensions",
    "prompts", "themes", "hooks", "lsp", "local-tui", "claude-code", "claude-bridge",
    "rtk", "gortex", "gh",
];

pub fn exclusions(options: &ProvisionArgs, previous: &[String]) -> Result<Vec<String>> {
    let values = if options.include_all {
        Vec::new()
    } else if options.exclude.is_empty() {
        previous.to_vec()
    } else {
        options.exclude.clone()
    };
    let mut distinct = Vec::new();
    for value in values {
        if !EXCLUSIONS.contains(&value.as_str()) {
            bail!("Unknown exclusion {value:?}; valid exclusions: {}", EXCLUSIONS.join(", "));
        }
        if !distinct.contains(&value) {
            distinct.push(value);
        }
    }
    Ok(distinct)
}

fn enabled(exclude: &[String], name: &str) -> bool {
    !exclude.iter().any(|value| value == name)
}

struct Sources {
    pi: PathBuf,
    copilot: PathBuf,
    extension: Option<PathBuf>,
}

fn home() -> Result<PathBuf> {
    let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from)
        .with_context(|| format!("Cannot determine host home directory ({name})"))
}

fn expand(path: PathBuf) -> Result<PathBuf> {
    if let Ok(rest) = path.strip_prefix("~") {
        return Ok(home()?.join(rest));
    }
    Ok(std::path::absolute(path)?)
}

impl Sources {
    fn from_options(options: &ProvisionArgs) -> Result<Self> {
        let pi = if let Some(path) = options.pi_dir.clone().or_else(|| env::var_os("PI_CODING_AGENT_DIR").map(PathBuf::from)) {
            expand(path)?
        } else {
            home()?.join(".pi").join("agent")
        };
        let copilot = if let Some(path) = options.copilot_dir.clone().or_else(|| env::var_os("COPILOT_HOME").map(PathBuf::from)) {
            expand(path)?
        } else {
            home()?.join(".copilot")
        };
        let extension = options.extension.clone()
            .or_else(|| env::var_os("AGENT_SBX_PI_TUI_DIR").map(PathBuf::from))
            .or_else(|| cfg!(windows).then(|| PathBuf::from(r"G:\pi-open-tui-styled")))
            .map(expand).transpose()?;
        Ok(Self { pi, copilot, extension })
    }
}

fn exists(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => bail!("Linked sync resource: {}", path.display()),
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).with_context(|| format!("Inspecting {}", path.display())),
    }
}

fn read_object(path: &Path) -> Result<Map<String, Value>> {
    if !exists(path)? {
        return Ok(Map::new());
    }
    let raw = fs::read_to_string(path).with_context(|| format!("Reading {}", path.display()))?;
    let raw = raw.trim_start_matches('\u{feff}');
    let value: Value = match serde_json::from_str(raw) {
        Ok(value) => value,
        Err(_) => json5::from_str(raw)
            .with_context(|| format!("Reading JSON/JSONC configuration {}", path.display()))?,
    };
    value.as_object().cloned().with_context(|| format!("Expected object in {}", path.display()))
}

// Archive only explicitly selected resources. Check each entry independently
// instead of trusting tar wildcard differences across host platforms.
fn excluded_path(relative: &Path, pi_native: bool) -> bool {
    let lower = relative.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    if lower.contains("gitnexus")
        || matches!(lower.as_str(), "node_modules" | ".git" | ".npmrc" | "auth.json"
            | "credentials.json" | "config.json.bak" | "mcp-secrets" | "mcp-oauth-config"
            | "session-state" | "sessions" | "oauth-tokens.json")
        || lower.starts_with(".env") || lower.ends_with(".pem") || lower.ends_with(".key")
    {
        return true;
    }
    if pi_native && relative.starts_with("extensions") {
        let relative = relative.strip_prefix("extensions").unwrap_or(relative);
        return relative == Path::new("rtk.ts")
            || relative == Path::new("gortex.ts")
            || relative == Path::new("pi-gortex.ts")
            || relative.starts_with("pi-gortex");
    }
    false
}

fn archive_entry(builder: &mut tar::Builder<fs::File>, root: &Path, relative: &Path, pi_native: bool) -> Result<()> {
    if excluded_path(relative, pi_native) { return Ok(()); }
    let source = root.join(relative);
    let metadata = fs::symlink_metadata(&source)?;
    if metadata.file_type().is_symlink() {
        bail!("Linked sync resource {}; materialize it or exclude its category", source.display());
    }
    if metadata.is_dir() {
        builder.append_dir(relative, &source)?;
        for child in fs::read_dir(&source)? {
            archive_entry(builder, root, &relative.join(child?.file_name()), pi_native)?;
        }
    } else if metadata.is_file() {
        builder.append_path_with_name(&source, relative)?;
    } else {
        bail!("Unsupported sync resource {}", source.display());
    }
    Ok(())
}

fn archive(root: &Path, path: &Path, files: &[PathBuf], pi_native: bool) -> Result<()> {
    if files.is_empty() { return Ok(()); }
    let mut builder = tar::Builder::new(fs::File::create(path)?);
    for file in files {
        archive_entry(&mut builder, root, file, pi_native)?;
    }
    builder.finish()?;
    Ok(())
}

fn secret_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase().replace(['_', '-'], "");
    matches!(k.as_str(), "token" | "apikey" | "password" | "secret" | "credentials" | "authorization")
        || k.ends_with("token") || k.ends_with("secret") || k.ends_with("apikey")
}
fn windows_path(s: &str) -> bool {
    s.as_bytes().windows(3).any(|w| w[0].is_ascii_alphabetic() && w[1] == b':' && matches!(w[2], b'\\' | b'/'))
        || s.starts_with(r"\\")
}
fn credential_url(s: &str) -> bool {
    s.split_once("://").is_some_and(|(_, tail)| {
        tail.split(['/', '?', '#']).next().is_some_and(|authority| authority.contains('@'))
    }) || s.to_ascii_lowercase().contains("token=")
        || s.to_ascii_lowercase().contains("api_key=")
}
fn unsafe_value(value: &Value) -> bool {
    match value {
        Value::Object(map) => map.iter().any(|(key, value)| secret_key(key) || unsafe_value(value)),
        Value::Array(values) => values.iter().any(unsafe_value),
        Value::String(s) => {
            let lower = s.to_ascii_lowercase();
            windows_path(s) || credential_url(s)
                || (lower.contains("://") && lower.contains('?'))
                || ["--token", "--api-key", "--password", "--authorization", "authorization:", "bearer "]
                    .iter().any(|prefix| lower.starts_with(*prefix))
        },
        _ => false,
    }
}
fn portable_source(source: &str) -> bool {
    !source.is_empty() && !source.contains('?') && !source.contains(['\r', '\n'])
        && !windows_path(source) && !credential_url(source)
        && !source.to_ascii_lowercase().contains("gitnexus")
        && !source.starts_with(['.', '/'])
}
fn portable_mcp(path: &Path) -> Result<Map<String, Value>> {
    let cfg = read_object(path)?;
    let mut safe = Map::new();
    if let Some(servers) = cfg.get("mcpServers").and_then(Value::as_object) {
        for (name, spec) in servers {
            let n = name.to_ascii_lowercase();
            if n.contains("gitnexus") || n == "gortex" { continue; }
            let nonempty = |key| spec.get(key).is_some_and(|v| !v.is_null() && !v.as_object().is_some_and(Map::is_empty));
            if !spec.is_object() || nonempty("env") || nonempty("headers") || unsafe_value(spec) {
                eprintln!("Skipped MCP {name}: nonportable definition or credential/environment fields");
            } else {
                safe.insert(name.clone(), spec.clone());
            }
        }
    }
    Ok(safe)
}

fn collect_plugins(root: &Path) -> Vec<String> {
    let Ok(output) = Command::new("copilot").args(["plugin", "list", "--json"]).env("COPILOT_HOME", root).output() else {
        if root.join("installed-plugins").exists() {
            eprintln!("Host Copilot CLI unavailable; install its plugins inside the sandbox.");
        }
        return Vec::new();
    };
    if !output.status.success() {
        eprintln!("Unable to enumerate host Copilot plugins; install them inside the sandbox if needed.");
        return Vec::new();
    }
    let Ok(data) = serde_json::from_slice::<Value>(&output.stdout) else {
        eprintln!("Unable to parse host Copilot plugin list.");
        return Vec::new();
    };
    let rows = data.as_array().or_else(|| data.get("plugins").and_then(Value::as_array));
    let mut plugins = BTreeSet::new();
    for row in rows.into_iter().flatten() {
        let name = row.get("name").and_then(Value::as_str).unwrap_or("");
        if name.to_ascii_lowercase().contains("gitnexus") || row.get("enabled").and_then(Value::as_bool) == Some(false) { continue; }
        let marketplace = row.get("marketplace").and_then(Value::as_str).unwrap_or("");
        let source = row.get("installedFrom").and_then(Value::as_str)
            .or_else(|| row.get("source").and_then(Value::as_str)).unwrap_or("");
        let spec = if !name.is_empty() && !marketplace.is_empty() {
            format!("{name}@{marketplace}")
        } else if source.starts_with("https://") || source.starts_with("git@") || source.split('/').count() == 2 {
            source.to_owned()
        } else { String::new() };
        if portable_source(&spec) && !spec.starts_with("npm:") {
            plugins.insert(spec);
        } else { eprintln!("Skipped local or unknown Copilot plugin source for {name}"); }
    }
    plugins.into_iter().collect()
}

fn available(root: &Path, categories: &[(&str, &[&str])], exclude: &[String]) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for (category, names) in categories {
        if enabled(exclude, category) {
            for name in *names {
                if exists(&root.join(name))? { files.push(PathBuf::from(name)); }
            }
        }
    }
    Ok(files)
}

pub struct Plan {
    agent: Agent,
    exclude: Vec<String>,
    sources: Sources,
    files: Vec<PathBuf>,
    shared: bool,
    instructions: bool,
    tui: bool,
}

impl Plan {
    pub fn new(agent: Agent, exclude: Vec<String>, options: &ProvisionArgs) -> Result<Self> {
        let sources = Sources::from_options(options)?;
        let categories: &[(&str, &[&str])] = match agent {
            Agent::Pi => &[
                ("skills", &["skills"]), ("instructions", &["AGENTS.md"]),
                ("extensions", &["extensions", "hide-providers.json"]), ("prompts", &["prompts"]), ("themes", &["themes"]),
            ],
            Agent::Copilot => &[
                ("skills", &["skills"]), ("instructions", &["instructions", "copilot-instructions.md"]),
                ("agents", &["agents"]), ("extensions", &["extensions"]), ("hooks", &["hooks"]), ("lsp", &["lsp-config.json"]),
            ],
        };
        let native = match agent { Agent::Pi => &sources.pi, Agent::Copilot => &sources.copilot };
        let files = available(native, categories, &exclude)?;
        let shared = agent == Agent::Copilot && enabled(&exclude,"skills") && exists(&sources.pi.join("skills"))?;
        let instructions = agent == Agent::Copilot && enabled(&exclude,"instructions") && exists(&sources.pi.join("AGENTS.md"))?;
        let tui = if agent == Agent::Pi && enabled(&exclude, "local-tui") && enabled(&exclude, "extensions") {
            if let Some(path) = &sources.extension { exists(&path.join("package.json"))? } else { false }
        } else { false };
        Ok(Self { agent, exclude, sources, files, shared, instructions, tui })
    }

    fn native(&self) -> &Path {
        match self.agent { Agent::Pi => &self.sources.pi, Agent::Copilot => &self.sources.copilot }
    }

    pub fn describe(&self, name: &str) {
        println!("Sync {}/{name} | files: {} | excluded: {}", self.agent,
            self.files.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", "),
            self.exclude.join(", "));
        if self.shared { println!("  Include shared Pi skills"); }
        if self.instructions { println!("  Include shared Pi instructions"); }
        if self.tui { println!("  Include local Pi TUI"); }
    }

    fn data(&self) -> Result<Value> {
        let config = if enabled(&self.exclude, "settings") || (self.agent == Agent::Pi && enabled(&self.exclude, "plugins")) {
            read_object(&self.native().join("settings.json"))?
        } else { Map::new() };
        let mut prefs = Map::new();
        if enabled(&self.exclude, "settings") {
            for (key, value) in &config {
                let portable = match self.agent {
                    Agent::Pi => matches!(key.as_str(), "defaultProvider" | "defaultModel" | "defaultThinkingLevel"
                        | "enabledModels" | "theme" | "thinkingBudgets" | "modelThinkingLevels" | "hideThinkingBlock"),
                    Agent::Copilot => {
                        let k = key.to_ascii_lowercase();
                        !["auth","token","secret","key","credential","provider","permission","trust","path","directory"]
                            .iter().any(|blocked| k.contains(*blocked)) && k != "$schema"
                    }
                };
                if portable && !value.is_null() && !unsafe_value(value) { prefs.insert(key.clone(), value.clone()); }
            }
        }
        let mut packages = Vec::new();
        if self.agent == Agent::Pi && enabled(&self.exclude, "plugins") {
            if let Some(entries) = config.get("packages").and_then(Value::as_array) {
                for entry in entries {
                    let source = entry.as_str().or_else(|| entry.get("source").and_then(Value::as_str)).unwrap_or("");
                    if (!enabled(&self.exclude,"gortex") && source.contains("pi-gortex")) ||
                        (!enabled(&self.exclude,"claude-bridge") && source.contains("pi-claude-bridge")) { continue; }
                    if ["npm:", "git:", "https://", "git@"].iter().any(|prefix| source.starts_with(*prefix))
                        && portable_source(source) && !unsafe_value(entry) {
                        packages.push(entry.clone());
                    } else { eprintln!("Skipped local or nonportable Pi package reference."); }
                }
            }
        }
        let plugins = if self.agent == Agent::Copilot && enabled(&self.exclude, "plugins") {
            collect_plugins(&self.sources.copilot)
        } else { Vec::new() };
        let mut mcp = Map::new();
        if enabled(&self.exclude, "mcp") {
            let pi = portable_mcp(&self.sources.pi.join("mcp.json"))?;
            if self.agent == Agent::Pi { mcp = pi; } else {
                for (name, spec) in pi {
                    if let Some(command) = spec.get("command").and_then(Value::as_str) {
                        mcp.insert(name, json!({"type":"local","command":command,"args":spec.get("args").cloned().unwrap_or(json!([])),"tools":["*"]}));
                    } else if let Some(url) = spec.get("url").and_then(Value::as_str) {
                        mcp.insert(name, json!({"type":"http","url":url,"tools":["*"]}));
                    }
                }
                mcp.extend(portable_mcp(&self.sources.copilot.join("mcp-config.json"))?);
            }
        }
        Ok(json!({"prefs":prefs,"packages":packages,"plugins":plugins,"mcp":{"mcpServers":mcp},"exclude":self.exclude}))
    }

    pub fn stage(&self) -> Result<Stage> {
        let dir = tempfile::Builder::new().prefix("agent-sbx-").tempdir()?;
        let base = dir.path();
        archive(self.native(), &base.join("agent.tar"), &self.files, self.agent == Agent::Pi)?;
        if self.shared {
            archive(&self.sources.pi, &base.join("shared.tar"), &[PathBuf::from("skills")], false)?;
        }
        if self.instructions {
            fs::copy(self.sources.pi.join("AGENTS.md"), base.join("shared-instructions.md"))?;
        }
        if self.tui {
            let root = self.sources.extension.as_ref().context("Missing local TUI source")?;
            let files = fs::read_dir(root)?.map(|entry| entry.map(|e| PathBuf::from(e.file_name()))).collect::<io::Result<Vec<_>>>()?;
            archive(root, &base.join("local.tar"), &files, false)?;
        }
        fs::write(base.join("plan.json"), serde_json::to_vec(&self.data()?)?)?;
        Ok(Stage { dir, agent: self.agent })
    }
}

pub struct Stage {
    dir: tempfile::TempDir,
    agent: Agent,
}

impl Stage {
    pub fn apply(&self, sbx: &Sbx, name: &str) -> Result<()> {
        let suffix = self.dir.path().file_name().and_then(|name| name.to_str()).context("Invalid staging directory")?;
        let remote = format!("/tmp/guest-{suffix}");
        sbx.upload(name, self.dir.path(), &remote)?;
        sbx.guest_script(name, &remote, &self.agent.to_string(), &GUEST_SCRIPT.replace("\r\n", "\n"))
            .with_context(|| format!("Provisioning {name}; inspect {remote} inside the sandbox and retry sync"))?;
        // Provisioning has succeeded; cleanup failure must not mark a working
        // sandbox as pending again.
        if let Err(error) = sbx.cleanup_stage(name, &remote) {
            eprintln!("Provisioning succeeded; could not clean staging directory {remote}: {error:#}");
        }
        println!("Sync complete. Restart your agent session to pick up configuration changes.");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excludes_known_sensitive_and_agent_specific_files() {
        for path in ["skills/.env.local", "extensions/auth.json", "x/node_modules",
            "x/GitNexus", "x/api.key", "x/sessions"] {
            assert!(excluded_path(Path::new(path), false));
        }
        assert!(excluded_path(Path::new("extensions/rtk.ts"), true));
        assert!(!excluded_path(Path::new("extensions/rtk.ts"), false));
        assert!(!excluded_path(Path::new("skills/foo/SKILL.md"), true));
    }

    #[test]
    fn skips_unsafe_mcp_and_preserves_portable_entries() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mcp.json");
        fs::write(&path, r#"{
          // A portable server and sensitive definitions
          "mcpServers": {
            "safe": {"command": "npx", "args": ["example"]},
            "secret": {"command":"npx","env":{"KEY":"secret"}},
            "windows": {"command":"C:\\tools\\server.exe"},
            "gitnexus": {"command":"gitnexus"},
          }
        }"#).unwrap();
        let safe = portable_mcp(&path).unwrap();
        assert_eq!(safe.keys().collect::<Vec<_>>(), vec!["safe"]);
    }

    #[test]
    fn saved_exclusions_can_be_reset_and_validated() {
        let previous = vec!["skills".to_owned()];
        assert_eq!(exclusions(&ProvisionArgs::default(), &previous).unwrap(), previous);
        assert!(exclusions(&ProvisionArgs { include_all: true, ..Default::default() }, &previous).unwrap().is_empty());
        assert!(exclusions(&ProvisionArgs { exclude: vec!["bad".into()], ..Default::default() }, &previous).is_err());
    }
}
