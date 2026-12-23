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
    "rtk", "gortex", "gh", "rules", "shared-skills", "commands",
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
    codex: PathBuf,
    global_skills: PathBuf,
    claude: PathBuf,
    claude_global: PathBuf,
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
        let codex = options.codex_dir.clone().or_else(|| env::var_os("CODEX_HOME").map(PathBuf::from))
            .map(expand).transpose()?.unwrap_or(home()?.join(".codex"));
        let global_skills = home()?.join(".agents");
        let claude_override = options.claude_dir.clone().or_else(|| env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from));
        let claude = claude_override.clone().map(expand).transpose()?.unwrap_or(home()?.join(".claude"));
        let claude_global = if claude_override.is_some() { claude.join(".claude.json") } else { home()?.join(".claude.json") };
        Ok(Self { pi, copilot, codex, global_skills, claude, claude_global, extension })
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
            | "credentials.json" | ".credentials.json" | ".claude.json" | "config.json.bak" | "mcp-secrets" | "mcp-oauth-config"
            | "session-state" | "sessions" | "oauth-tokens.json" | "history.jsonl" | "archived_sessions" | "state.sqlite" | "auth.toml" | "config.toml.bak")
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

// Permit only explicit top-level skill links. Resolve them on the host and
// preserve the logical skill name in the tar. Nested and non-skill links
// remain rejected so they cannot pull arbitrary host resources into a guest.
fn materialized_skill(source: &Path, relative: &Path) -> Result<PathBuf> {
    let target = source.canonicalize()
        .with_context(|| format!("Resolving linked skill {}", source.display()))?;
    if excluded_path(&target, false) {
        bail!("Linked skill points to an excluded resource: {}", source.display());
    }
    let metadata = fs::metadata(&target)?;
    let valid = if metadata.is_dir() {
        // A linked directory must be an actual skill, not a general host tree.
        fs::symlink_metadata(target.join("SKILL.md"))
            .is_ok_and(|m| m.is_file() && !m.file_type().is_symlink())
    } else {
        metadata.is_file()
            && relative.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
            && target.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
    };
    if !valid {
        bail!("Linked skill is not a directory containing a regular SKILL.md or a Markdown skill file: {}", source.display());
    }
    println!("  Materializing linked skill {}", relative.display());
    Ok(target)
}

fn archive_entry(
    builder: &mut tar::Builder<fs::File>,
    source: &Path,
    relative: &Path,
    pi_native: bool,
    allow_linked_skills: bool,
) -> Result<()> {
    if excluded_path(relative, pi_native) { return Ok(()); }
    let metadata = fs::symlink_metadata(source)?;
    let materialized;
    let source = if metadata.file_type().is_symlink() {
        if !allow_linked_skills || !relative.starts_with("skills") || relative.components().count() != 2 {
            bail!("Linked sync resource {}; materialize it or exclude its category", source.display());
        }
        materialized = materialized_skill(source, relative)?;
        materialized.as_path()
    } else { source };
    // Re-read metadata after resolution. Never emit a symlink in the archive.
    let metadata = fs::symlink_metadata(source)?;
    if metadata.file_type().is_symlink() {
        bail!("Linked sync resource {}", source.display());
    }
    if metadata.is_dir() {
        builder.append_dir(relative, source)?;
        for child in fs::read_dir(source)? {
            let child = child?;
            archive_entry(builder, &child.path(), &relative.join(child.file_name()), pi_native, allow_linked_skills)?;
        }
    } else if metadata.is_file() {
        builder.append_path_with_name(source, relative)?;
    } else {
        bail!("Unsupported sync resource {}", source.display());
    }
    Ok(())
}

fn archive(root: &Path, path: &Path, files: &[PathBuf], pi_native: bool, allow_linked_skills: bool) -> Result<()> {
    if files.is_empty() { return Ok(()); }
    let mut builder = tar::Builder::new(fs::File::create(path)?);
    for file in files {
        archive_entry(&mut builder, &root.join(file), file, pi_native, allow_linked_skills)?;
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
    s.as_bytes().windows(3).enumerate().any(|(i, w)| {
        w[0].is_ascii_alphabetic() && w[1] == b':' && matches!(w[2], b'\\' | b'/')
            && (i == 0 || !s.as_bytes()[i - 1].is_ascii_alphanumeric())
    })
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

fn codex_mcp(servers: &Map<String, Value>) -> Map<String, Value> {
    let mut result = Map::new();
    for (name, spec) in servers {
        let n = name.to_ascii_lowercase();
        if n.contains("gitnexus") || n == "gortex" { continue; }
        let Some(fields) = spec.as_object() else { continue };
        let allowed = ["command","args","url","enabled","startup_timeout_sec","tool_timeout_sec","enabled_tools","disabled_tools","required"];
        let command = fields.get("command").and_then(Value::as_str);
        let url = fields.get("url").and_then(Value::as_str);
        let portable = match (command, url) {
            (Some(c), None) => !c.is_empty() && c.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) && !c.starts_with(['-', '.']),
            (None, Some(u)) => u.starts_with("https://") && !u.contains('?') && !credential_url(u)
                && !["localhost", "127.0.0.1", "[::1]"].iter().any(|host| u.contains(host)),
            _ => false,
        };
        let portable_args = fields.get("args").is_none_or(|v| v.as_array().is_some_and(|args| args.iter().all(|arg|
            arg.as_str().is_some_and(|s| !s.starts_with(['/', '~', '.']) && !s.contains('\r') && !s.contains('\n')))));
        if !portable || !portable_args || fields.keys().any(|k| !allowed.contains(&k.as_str())) || unsafe_value(spec) {
            eprintln!("Skipped Codex MCP {name}: unsupported, nonportable or credential-bearing settings");
        } else {
            result.insert(name.clone(), spec.clone());
        }
    }
    result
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
    global_skills: bool,
    instructions: bool,
    tui: bool,
}

impl Plan {
    pub fn new(agent: Agent, exclude: Vec<String>, options: &ProvisionArgs) -> Result<Self> {
        Self::from_sources(agent, exclude, Sources::from_options(options)?)
    }

    fn from_sources(agent: Agent, exclude: Vec<String>, sources: Sources) -> Result<Self> {
        let categories: &[(&str, &[&str])] = match agent {
            Agent::Pi => &[
                ("skills", &["skills"]), ("instructions", &["AGENTS.md"]),
                ("extensions", &["extensions", "hide-providers.json"]), ("prompts", &["prompts"]), ("themes", &["themes"]),
            ],
            Agent::Codex => &[
                ("instructions", &["AGENTS.md", "AGENTS.override.md"]),
                ("skills", &["skills"]), ("agents", &["agents"]),
                ("prompts", &["prompts"]), ("rules", &["rules"]),
                ("hooks", &["hooks"]),
            ],
            Agent::Claude => &[
                ("instructions", &["CLAUDE.md"]), ("skills", &["skills"]),
                ("agents", &["agents"]), ("commands", &["commands"]),
                ("rules", &["rules"]), ("hooks", &["hooks"]),
            ],
            Agent::Copilot => &[
                ("skills", &["skills"]), ("instructions", &["instructions", "copilot-instructions.md"]),
                ("agents", &["agents"]), ("extensions", &["extensions"]), ("hooks", &["hooks"]), ("lsp", &["lsp-config.json"]),
            ],
        };
        let native = match agent { Agent::Pi => &sources.pi, Agent::Copilot => &sources.copilot, Agent::Codex => &sources.codex, Agent::Claude => &sources.claude };
        let files = available(native, categories, &exclude)?;
        let shared = agent != Agent::Pi && enabled(&exclude,"skills") && enabled(&exclude,"shared-skills") && exists(&sources.pi.join("skills"))?;
        // Pi and Codex discover ~/.agents/skills natively. For the other
        // agents this is a shared source, like the existing Pi skill source.
        let global_skills = enabled(&exclude,"skills")
            && (matches!(agent, Agent::Pi | Agent::Codex) || enabled(&exclude,"shared-skills"))
            && exists(&sources.global_skills.join("skills"))?;
        let instructions = agent == Agent::Copilot && enabled(&exclude,"instructions") && exists(&sources.pi.join("AGENTS.md"))?;
        let tui = if agent == Agent::Pi && enabled(&exclude, "local-tui") && enabled(&exclude, "extensions") {
            if let Some(path) = &sources.extension { exists(&path.join("package.json"))? } else { false }
        } else { false };
        Ok(Self { agent, exclude, sources, files, shared, global_skills, instructions, tui })
    }

    fn native(&self) -> &Path {
        match self.agent { Agent::Pi => &self.sources.pi, Agent::Copilot => &self.sources.copilot, Agent::Codex => &self.sources.codex, Agent::Claude => &self.sources.claude }
    }

    pub fn describe(&self, name: &str) {
        println!("Sync {}/{name} | files: {} | excluded: {}", self.agent,
            self.files.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", "),
            self.exclude.join(", "));
        if self.shared { println!("  Include shared Pi skills"); }
        if self.global_skills { println!("  Include ~/.agents/skills ({})", self.sources.global_skills.join("skills").display()); }
        if self.agent == Agent::Codex { println!("  Filter Codex TOML, MCP, plugin and hook settings; preserve guest-managed credentials and configuration"); }
        if self.agent == Agent::Claude { println!("  Filter Claude settings, hooks, MCP and plugin references; preserve guest account and project state"); }
        if self.instructions { println!("  Include shared Pi instructions"); }
        if self.tui { println!("  Include local Pi TUI"); }
    }

    fn codex_data(&self) -> Result<Value> {
        let path = self.native().join("config.toml");
        let mut prefs = Map::new();
        let mut mcp = Map::new();
        let mut plugins = Vec::new();
        let mut marketplaces = Vec::new();
        // Parse locally; the original TOML (which can contain secrets) never
        // enters the tar or staging directory.
        if (enabled(&self.exclude,"settings") || enabled(&self.exclude,"mcp") ||
            enabled(&self.exclude,"plugins")) && exists(&path)? {
            let raw = fs::read_to_string(&path)?;
            let config: toml::Value = toml::from_str(raw.trim_start_matches('\u{feff}'))
                .context("Invalid host Codex config.toml")?;
            let cfg = serde_json::to_value(config)?;
            if enabled(&self.exclude,"settings") {
                for key in ["model","model_reasoning_effort","model_reasoning_summary","personality",
                    "service_tier","model_verbosity","plan_mode_reasoning_effort","web_search"] {
                    if let Some(value) = cfg.get(key).filter(|v| v.is_string() && !unsafe_value(v)) {
                        prefs.insert(key.into(), value.clone());
                    }
                }
            }
            if enabled(&self.exclude,"mcp") {
                if let Some(servers) = cfg.get("mcp_servers").and_then(Value::as_object) {
                    mcp = codex_mcp(servers);
                }
            }
            if enabled(&self.exclude,"plugins") {
                if let Some(entries) = cfg.get("marketplaces").and_then(Value::as_object) {
                    for (name, spec) in entries {
                        let source = spec.get("source").and_then(Value::as_str).unwrap_or("");
                        let git = spec.get("source_type").and_then(Value::as_str) == Some("git")
                            && portable_source(source) && !source.starts_with('-')
                            && (source.starts_with("https://") ||
                                (source.split('/').count() == 2 && source.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_./".contains(&b))));
                        if !git { eprintln!("Skipped nonportable Codex marketplace {name}"); continue; }
                        let mut entry = json!({"name":name,"source":source});
                        if let Some(reference) = spec.get("ref").and_then(Value::as_str) {
                            if reference.starts_with('-') || !portable_source(reference) { continue; }
                            entry["ref"] = json!(reference);
                        }
                        if let Some(paths) = spec.get("sparse_paths").and_then(Value::as_array) {
                            if paths.iter().any(|p| !p.as_str().is_some_and(|s| portable_source(s) && !s.starts_with('-') && !s.split('/').any(|part| part == ".."))) { continue; }
                            entry["sparse_paths"] = json!(paths);
                        }
                        marketplaces.push(entry);
                    }
                }
                if let Some(entries) = cfg.get("plugins").and_then(Value::as_object) {
                    for (name, spec) in entries {
                        if spec.get("enabled").and_then(Value::as_bool) != Some(false)
                            && name.contains('@') && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"@-._".contains(&b))
                            && !name.starts_with('-') && !name.to_ascii_lowercase().contains("gitnexus") {
                            plugins.push(name.clone());
                        }
                    }
                }
            }
        }
        let hooks_path = self.native().join("hooks.json");
        let hooks = if enabled(&self.exclude,"hooks") {
            let mut config = read_object(&hooks_path)?;
            config.remove("hooks").filter(|v| v.is_object() && !unsafe_value(v)).unwrap_or(json!({}))
        } else { json!({}) };
        Ok(json!({"prefs":prefs,"packages":[],"plugins":plugins,"marketplaces":marketplaces,"mcp":{"mcpServers":mcp},"hooks":hooks,"exclude":self.exclude}))
    }

    fn claude_data(&self) -> Result<Value> {
        let config = if ["settings", "hooks", "plugins"].iter().any(|k| enabled(&self.exclude,k)) {
            read_object(&self.native().join("settings.json"))?
        } else { Map::new() };
        let global = if enabled(&self.exclude,"mcp") || enabled(&self.exclude,"settings") {
            read_object(&self.sources.claude_global)?
        } else { Map::new() };
        let mut prefs = Map::new();
        let mut global_prefs = Map::new();
        if enabled(&self.exclude,"settings") {
            // Never copy permissions, env, authentication, endpoints, or machine paths.
            for key in ["model","effortLevel","alwaysThinkingEnabled","outputStyle",
                "language","spinnerTipsEnabled","showTurnDuration","verbose","theme","editorMode"] {
                if let Some(v) = config.get(key).filter(|v| (v.is_string() || v.is_boolean()) && !unsafe_value(v)) {
                    prefs.insert(key.into(),v.clone());
                }
            }
            for key in ["theme","editorMode","verbose","showTurnDuration"] {
                if let Some(v) = global.get(key).filter(|v| (v.is_string() || v.is_boolean()) && !unsafe_value(v)) {
                    global_prefs.insert(key.into(),v.clone());
                }
            }
        }
        let mut mcp = Map::new();
        if enabled(&self.exclude,"mcp") {
            if let Some(servers) = global.get("mcpServers").and_then(Value::as_object) {
                for (name,spec) in servers {
                    let Some(fields) = spec.as_object() else { continue };
                    let kind = fields.get("type").and_then(Value::as_str);
                    let valid_kind = match kind {
                        None => true,
                        Some("stdio") => fields.contains_key("command"),
                        Some("sse" | "http") => fields.contains_key("url"),
                        _ => false,
                    };
                    let mut normalized = fields.clone();
                    normalized.remove("type");
                    for key in ["env","headers"] {
                        if normalized.get(key).and_then(Value::as_object).is_some_and(Map::is_empty) { normalized.remove(key); }
                    }
                    if valid_kind && normalized.keys().all(|k| matches!(k.as_str(),"command"|"args"|"url"))
                        && !codex_mcp(&Map::from_iter([(name.clone(),Value::Object(normalized))])).is_empty() {
                        mcp.insert(name.clone(),spec.clone());
                    } else { eprintln!("Skipped Claude MCP {name}: unsupported, nonportable or credential-bearing settings"); }
                }
            }
        }
        let mut hooks = Map::new();
        if enabled(&self.exclude,"hooks") {
            if let Some(events) = config.get("hooks").and_then(Value::as_object) {
                for (event,groups) in events {
                    let Some(groups) = groups.as_array() else { continue };
                    let mut safe = Vec::new();
                    for group in groups {
                        // Command hooks are deliberately synced only when portable;
                        // HTTP headers, host paths and agent/prompt hooks stay local.
                        let Some(entries) = group.get("hooks").and_then(Value::as_array) else { continue };
                        let entries: Vec<_> = entries.iter().filter(|hook| {
                            let cmd = hook.get("command").and_then(Value::as_str).unwrap_or("");
                            hook.get("type").and_then(Value::as_str) == Some("command") &&
                            !cmd.is_empty() && !cmd.contains(['\r','\n']) && !cmd.starts_with(['/', '~', '.']) &&
                            !["gortex","gitnexus","rtk"].iter().any(|tool| cmd.to_ascii_lowercase().contains(tool)) &&
                            !unsafe_value(hook)
                        }).cloned().collect();
                        if entries.is_empty() || unsafe_value(&json!(group.get("matcher"))) { continue; }
                        let mut entry = json!({"hooks":entries});
                        if let Some(matcher) = group.get("matcher").filter(|v| v.is_string()) { entry["matcher"] = matcher.clone(); }
                        safe.push(entry);
                    }
                    if !safe.is_empty() { hooks.insert(event.clone(),json!(safe)); }
                }
            }
        }
        let mut plugins = Vec::new();
        let mut marketplaces = Vec::new();
        if enabled(&self.exclude,"plugins") {
            let installed = read_object(&self.native().join("plugins/known_marketplaces.json"))?;
            let declared = config.get("extraKnownMarketplaces").and_then(Value::as_object);
            let mut sources = installed;
            if let Some(declared) = declared { sources.extend(declared.clone()); }
            let valid_name = |s: &str| !s.is_empty() && !s.starts_with('-') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
            for (name,entry) in sources {
                if !valid_name(&name) { continue; }
                let Some(source) = entry.get("source") else { continue };
                let spec = match source.get("source").and_then(Value::as_str) {
                    Some("github") => source.get("repo").and_then(Value::as_str).filter(|r| r.split('/').count() == 2 && r.split('/').all(valid_name)),
                    Some("git") => source.get("url").and_then(Value::as_str).filter(|r| r.starts_with("https://") && portable_source(r)),
                    _ => None,
                };
                if let Some(spec) = spec.filter(|_| source.get("ref").is_none() && source.get("path").is_none()) {
                    marketplaces.push(json!({"name":name,"source":spec}));
                } else { eprintln!("Skipped local, pinned or nonportable Claude marketplace {name}"); }
            }
            if let Some(entries) = config.get("enabledPlugins").and_then(Value::as_object) {
                for (name,active) in entries {
                    if active.as_bool() != Some(true) || ["gitnexus","gortex","rtk"].iter().any(|tool| name.to_ascii_lowercase().contains(tool)) { continue; }
                    if let Some((plugin,market)) = name.split_once('@') {
                        if valid_name(plugin) && valid_name(market) &&
                            (market == "claude-plugins-official" || marketplaces.iter().any(|v| v["name"].as_str() == Some(market))) {
                            plugins.push(name.clone());
                        } else { eprintln!("Skipped Claude plugin {name}: marketplace not portable"); }
                    }
                }
            }
        }
        Ok(json!({"prefs":prefs,"globalPrefs":global_prefs,"hooks":hooks,"plugins":plugins,
            "marketplaces":marketplaces,"mcp":{"mcpServers":mcp},"exclude":self.exclude}))
    }

    fn data(&self) -> Result<Value> {
        if self.agent == Agent::Codex { return self.codex_data(); }
        if self.agent == Agent::Claude { return self.claude_data(); }
        let config = if enabled(&self.exclude, "settings") || (self.agent == Agent::Pi && enabled(&self.exclude, "plugins")) {
            read_object(&self.native().join("settings.json"))?
        } else { Map::new() };
        let mut prefs = Map::new();
        if enabled(&self.exclude, "settings") {
            for (key, value) in &config {
                let portable = match self.agent {
                    Agent::Pi => matches!(key.as_str(), "defaultProvider" | "defaultModel" | "defaultThinkingLevel"
                        | "enabledModels" | "theme" | "thinkingBudgets" | "modelThinkingLevels" | "hideThinkingBlock"),
                    Agent::Codex | Agent::Claude => unreachable!(),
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
        archive(self.native(), &base.join("agent.tar"), &self.files, self.agent == Agent::Pi, true)?;
        if self.shared {
            archive(&self.sources.pi, &base.join("shared.tar"), &[PathBuf::from("skills")], false, true)?;
        }
        if self.global_skills {
            archive(&self.sources.global_skills, &base.join("global-skills.tar"), &[PathBuf::from("skills")], false, true)?;
        }
        if self.agent == Agent::Codex {
            fs::write(base.join("merge-codex.py"), include_str!("merge_codex.py"))?;
        }
        if self.agent == Agent::Claude {
            fs::write(base.join("merge-claude.js"), include_str!("merge_claude.js"))?;
        }
        if self.instructions {
            fs::copy(self.sources.pi.join("AGENTS.md"), base.join("shared-instructions.md"))?;
        }
        if self.tui {
            let root = self.sources.extension.as_ref().context("Missing local TUI source")?;
            let files = fs::read_dir(root)?.map(|entry| entry.map(|e| PathBuf::from(e.file_name()))).collect::<io::Result<Vec<_>>>()?;
            archive(root, &base.join("local.tar"), &files, false, false)?;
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

    #[cfg(unix)]
    fn link_dir(target: &Path, link: &Path) {
        std::os::unix::fs::symlink(target, link).unwrap();
    }

    #[cfg(windows)]
    fn link_dir(target: &Path, link: &Path) {
        // Junctions do not require Windows Developer Mode; reproduce the
        // linked directory pattern used by skill managers.
        use std::os::windows::process::CommandExt;
        // mklink treats forward slashes in unquoted/mixed-separator paths
        // as switches. Normalize the paths and quote both arguments.
        let link = link.to_string_lossy().replace('/', "\\");
        let target = target.to_string_lossy().replace('/', "\\");
        let command = format!(r#"mklink /J "{link}" "{target}""#);
        let output = std::process::Command::new("cmd.exe")
            .args(["/D", "/C"]).raw_arg(command).output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn materializes_linked_skills_without_archiving_links_or_secrets() {
        use std::io::Read;
        let dir = tempfile::tempdir().unwrap();
        let host = dir.path().join("agent");
        let target = dir.path().join("other-skill-store").join("code-review");
        fs::create_dir_all(host.join("skills")).unwrap();
        fs::create_dir_all(target.join("scripts")).unwrap();
        fs::write(target.join("SKILL.md"), "skill content").unwrap();
        fs::write(target.join("scripts/check.sh"), "echo check").unwrap();
        fs::write(target.join(".env"), "SECRET=private").unwrap();
        fs::write(target.join("auth.json"), "private").unwrap();
        link_dir(&target, &host.join("skills/code-review"));

        let tar_path = dir.path().join("skills.tar");
        archive(&host, &tar_path, &[PathBuf::from("skills")], true, true).unwrap();
        let mut archive = tar::Archive::new(fs::File::open(tar_path).unwrap());
        let mut found = false;
        let mut script_found = false;
        for entry in archive.entries().unwrap() {
            let mut entry = entry.unwrap();
            assert!(!entry.header().entry_type().is_symlink());
            assert!(!entry.header().entry_type().is_hard_link());
            let relative = entry.path().unwrap().into_owned();
            assert!(!relative.ends_with(".env"));
            assert!(!relative.ends_with("auth.json"));
            if relative == Path::new("skills/code-review/SKILL.md") {
                let mut body = String::new();
                entry.read_to_string(&mut body).unwrap();
                assert_eq!(body, "skill content");
                found = true;
            }
            if relative == Path::new("skills/code-review/scripts/check.sh") {
                script_found = true;
            }
        }
        assert!(found && script_found);
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn rejects_non_skill_links_and_nested_links() {
        let dir = tempfile::tempdir().unwrap();
        let host = dir.path().join("agent");
        let other = dir.path().join("unrelated");
        fs::create_dir_all(host.join("skills")).unwrap();
        fs::create_dir_all(&other).unwrap();
        link_dir(&other, &host.join("skills/not-a-skill"));
        let file = dir.path().join("test.tar");
        assert!(archive(&host, &file, &[PathBuf::from("skills")], true, true).is_err());

        fs::create_dir_all(host.join("extensions")).unwrap();
        link_dir(&other, &host.join("extensions/linked"));
        assert!(archive(&host, &file, &[PathBuf::from("extensions")], true, true).is_err());

        let regular = host.join("skills/local");
        fs::create_dir_all(&regular).unwrap();
        fs::write(regular.join("SKILL.md"), "local").unwrap();
        link_dir(&other, &regular.join("nested"));
        assert!(archive(&host, &file, &[PathBuf::from("skills/local")], true, true).is_err());
    }

    #[test]
    fn discovers_global_skills_for_all_agents_and_respects_exclusions() {
        let dir = tempfile::tempdir().unwrap();
        let global = dir.path().join(".agents");
        fs::create_dir_all(global.join("skills/ask-matt")).unwrap();
        fs::write(global.join("skills/ask-matt/SKILL.md"), "shared skill").unwrap();
        let sources = || Sources {
            pi: dir.path().join("pi"), copilot: dir.path().join("copilot"),
            codex: dir.path().join("codex"), global_skills: global.clone(),
            claude: dir.path().join("claude"), claude_global: dir.path().join(".claude.json"),
            extension: None,
        };
        for agent in Agent::ALL {
            let plan = Plan::from_sources(agent, vec![], sources()).unwrap();
            assert!(plan.global_skills);
            let stage = plan.stage().unwrap();
            let mut tar = tar::Archive::new(fs::File::open(stage.dir.path().join("global-skills.tar")).unwrap());
            assert!(tar.entries().unwrap().any(|entry| entry.unwrap().path().unwrap().into_owned() == Path::new("skills/ask-matt/SKILL.md")));
            let none = Plan::from_sources(agent, vec!["skills".into()], sources()).unwrap();
            assert!(!none.global_skills);
            assert!(!none.stage().unwrap().dir.path().join("global-skills.tar").exists());
            let native = Plan::from_sources(agent, vec!["shared-skills".into()], sources()).unwrap();
            assert_eq!(native.global_skills, matches!(agent, Agent::Pi | Agent::Codex));
        }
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
    fn codex_mcp_allows_only_portable_transport_definitions() {
        let source = json!({
            "safe": {"command":"npx","args":["-y","example"]},
            "remote": {"url":"https://example.com/mcp"},
            "secret": {"url":"https://example.com/mcp","http_headers":{"Authorization":"secret"}},
            "local": {"command":"C:\\tools\\mcp.exe"},
            "host": {"command":"python","args":["/home/user/script.py"]},
            "gitnexus": {"command":"gitnexus"},
            "gortex": {"command":"gortex"}
        });
        let safe = codex_mcp(source.as_object().unwrap());
        assert_eq!(safe.keys().collect::<Vec<_>>(), vec!["remote","safe"]);
    }

    #[test]
    fn saved_exclusions_can_be_reset_and_validated() {
        let previous = vec!["skills".to_owned()];
        assert_eq!(exclusions(&ProvisionArgs::default(), &previous).unwrap(), previous);
        assert!(exclusions(&ProvisionArgs { include_all: true, ..Default::default() }, &previous).unwrap().is_empty());
        assert!(exclusions(&ProvisionArgs { exclude: vec!["bad".into()], ..Default::default() }, &previous).is_err());
    }
}

