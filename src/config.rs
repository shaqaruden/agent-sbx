use crate::agent::Agent;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
};

const CURRENT: &str = ".sandbox.json";
const LEGACY: &str = ".pi-sandbox.json";
type Extra = BTreeMap<String, Value>;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Preferences {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub personality: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_tier: Option<String>,
    #[serde(flatten)]
    extra: Extra,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Sandbox {
    pub name: String,
    pub kit: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub pending: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub persist_sessions: bool,
    #[serde(flatten)]
    extra: Extra,
}
impl Sandbox {
    pub fn new(name: String, agent: Agent) -> Self {
        Self {
            name,
            kit: agent.kit().into(),
            exclude: Vec::new(),
            pending: true,
            persist_sessions: false,
            extra: Extra::new(),
        }
    }
}
fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AgentConfig {
    pub default: String,
    pub sandboxes: BTreeMap<String, Sandbox>,
    #[serde(default)]
    pub preferences: Preferences,
    #[serde(flatten)]
    extra: Extra,
}
impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            default: "dev".into(),
            sandboxes: BTreeMap::new(),
            preferences: Preferences::default(),
            extra: Extra::new(),
        }
    }
}
impl AgentConfig {
    pub fn resolve(&self, label: Option<&str>) -> Result<(&str, &Sandbox)> {
        let target = label.unwrap_or(&self.default);
        let mut matches = self
            .sandboxes
            .iter()
            .filter(|(label, sandbox)| label.as_str() == target || sandbox.name == target);
        let (label, sandbox) = matches
            .next()
            .with_context(|| format!("Unknown sandbox {target:?}; use agent-sbx list"))?;
        if matches.next().is_some() {
            bail!("Ambiguous sandbox label or name {target:?}");
        }
        Ok((label, sandbox))
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Agents {
    pi: AgentConfig,
    copilot: AgentConfig,
    #[serde(default)]
    codex: AgentConfig,
    #[serde(default)]
    claude: AgentConfig,
    #[serde(flatten)]
    extra: Extra,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    version: u32,
    pub default_agent: Agent,
    pub agents: Agents,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    root: Option<PathBuf>,
    #[serde(flatten)]
    extra: Extra,
}

#[derive(Deserialize)]
struct Legacy {
    version: u32,
    default: String,
    sandboxes: BTreeMap<String, Sandbox>,
    #[serde(default)]
    root: Option<PathBuf>,
}

impl Config {
    fn empty(root: &Path) -> Self {
        Self {
            version: 2,
            default_agent: Agent::Pi,
            agents: Agents::default(),
            root: Some(root.to_owned()),
            extra: Extra::new(),
        }
    }
    pub fn selected(&self, agent: Option<Agent>) -> Agent {
        agent.unwrap_or(self.default_agent)
    }
    pub fn agent(&self, agent: Agent) -> &AgentConfig {
        match agent {
            Agent::Pi => &self.agents.pi,
            Agent::Copilot => &self.agents.copilot,
            Agent::Codex => &self.agents.codex,
            Agent::Claude => &self.agents.claude,
        }
    }
    pub fn agent_mut(&mut self, agent: Agent) -> &mut AgentConfig {
        match agent {
            Agent::Pi => &mut self.agents.pi,
            Agent::Copilot => &mut self.agents.copilot,
            Agent::Codex => &mut self.agents.codex,
            Agent::Claude => &mut self.agents.claude,
        }
    }
    fn validate(&self, root: &Path) -> Result<()> {
        if self.version != 2 {
            bail!("Unsupported .sandbox.json version {}", self.version);
        }
        verify_root(self.root.as_deref(), root)?;
        let mut names = HashSet::new();
        for kind in Agent::ALL {
            let agent = self.agent(kind);
            if !agent.sandboxes.is_empty() && !agent.sandboxes.contains_key(&agent.default) {
                bail!("Invalid default for {kind}");
            }
            for (label, sandbox) in &agent.sandboxes {
                validate_name(label)?;
                validate_name(&sandbox.name)?;
                if sandbox.persist_sessions && !matches!(kind, Agent::Codex | Agent::Claude) {
                    bail!("Session persistence is unsupported for {kind}");
                }
                if sandbox.kit != kind.kit() {
                    bail!("Unexpected kit for {kind}/{label}: {}", sandbox.kit);
                }
                if !names.insert(&sandbox.name) {
                    bail!("Duplicate sandbox name {}", sandbox.name);
                }
            }
        }
        Ok(())
    }
}

pub fn validate_name(name: &str) -> Result<()> {
    let bytes = name.as_bytes();
    if bytes.is_empty()
        || bytes.len() > 63
        || !bytes[0].is_ascii_alphanumeric()
        || bytes.last() == Some(&b'-')
        || !bytes.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'-')
    {
        bail!("Invalid sandbox label or name {name:?}");
    }
    Ok(())
}

fn verify_root(saved: Option<&Path>, root: &Path) -> Result<()> {
    if let Some(saved) = saved {
        // Compare resolved paths to tolerate Windows path spelling differences.
        // Never use the canonicalized Windows verbatim path as an sbx argument.
        let same = saved == root
            || match (saved.canonicalize(), root.canonicalize()) {
                (Ok(saved), Ok(current)) => saved == current,
                _ => false,
            };
        if !same {
            bail!("Project moved: verify sandbox workspaces before changing the saved root");
        }
    }
    Ok(())
}

fn regular_file(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(info) if info.is_file() && !info.file_type().is_symlink() => Ok(true),
        Ok(_) => bail!("Expected a regular file, not a symlink: {}", path.display()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err).with_context(|| format!("Inspecting {}", path.display())),
    }
}

// Keep the lock outside the sandbox-mounted workspace. A persistent empty
// file is safe: the OS releases the lock when its handle closes, even on a
// crash. Never unlink it on release (another process may have opened it).
fn project_lock(root: &Path) -> Result<File> {
    let home_var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let home = std::env::var_os(home_var).filter(|v| !v.is_empty())
        .map(PathBuf::from).context("Cannot determine host home for project locking")?;
    if !home.is_absolute() { bail!("Host home directory must be absolute"); }
    let dir = home.join(".agent-sbx").join("locks");
    fs::create_dir_all(&dir).context("Creating host project lock directory")?;
    let canonical = root.canonicalize().context("Resolving project identity for locking")?;
    let hash = Sha256::digest(canonical.as_os_str().as_encoded_bytes());
    let path = dir.join(format!("{hash:x}.lock"));
    regular_file(&path)?;
    let file = OpenOptions::new().read(true).write(true).create(true).truncate(false)
        .open(&path).context("Opening project metadata lock")?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => bail!(
            "Another agent-sbx command is updating this project. Wait for it to finish and retry."
        ),
        Err(TryLockError::Error(error)) => Err(error).context("Acquiring project metadata lock"),
    }
}

pub struct Project {
    pub root: PathBuf,
    pub config: Config,
    git: bool,
    lock: Option<File>,
}

impl Project {
    pub fn load(workspace: &Path) -> Result<Self> {
        Self::load_with_migration(workspace, true)
    }
    pub fn load_with_migration(workspace: &Path, persist_migration: bool) -> Result<Self> {
        let start = std::path::absolute(workspace)?;
        if !start.is_dir() {
            bail!("Expected a workspace directory: {}", start.display());
        }
        let result = Command::new("git")
            .arg("-C")
            .arg(&start)
            .args(["rev-parse", "--show-toplevel"])
            .output()
            .context("Git is required for project discovery")?;
        let git_root = if result.status.success() {
            Some(PathBuf::from(String::from_utf8(result.stdout)?.trim_end()))
        } else {
            // Distinguish a normal non-Git directory from a broken or
            // inaccessible repository. Do not silently bypass tracked-file checks.
            let message = String::from_utf8_lossy(&result.stderr);
            if !message.contains("not a git repository") {
                bail!("Git project discovery failed: {}", message.trim());
            }
            None
        };
        let mut root = start.clone();
        for candidate in start.ancestors() {
            if regular_file(&candidate.join(CURRENT))?
                || regular_file(&candidate.join(LEGACY))?
                || git_root.as_ref().is_some_and(|boundary| {
                    candidate == boundary
                        || match (candidate.canonicalize(), boundary.canonicalize()) {
                            (Ok(a), Ok(b)) => a == b,
                            _ => false,
                        }
                })
            {
                root = candidate.to_owned();
                break;
            }
        }

        // The root is discovered without writing. Acquire before reading any
        // metadata or checking migration, so a concurrent writer cannot leave
        // us with an obsolete snapshot. Dry runs use the atomic read-only file.
        let lock = if persist_migration { Some(project_lock(&root)?) } else { None };
        let current = root.join(CURRENT);
        let legacy = root.join(LEGACY);
        let has_current = regular_file(&current)?;
        let has_legacy = regular_file(&legacy)?;
        if git_root.is_some() {
            let tracked = Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(["ls-files", "--", CURRENT, LEGACY])
                .output()?;
            if !tracked.status.success() || !tracked.stdout.is_empty() {
                bail!("Sandbox metadata must be untracked; check git status");
            }
        }
        let migrate = !has_current && has_legacy;
        let config = if has_current {
            serde_json::from_reader(File::open(&current)?).context("Parsing .sandbox.json")?
        } else if migrate {
            let old: Legacy =
                serde_json::from_reader(File::open(&legacy)?).context("Parsing .pi-sandbox.json")?;
            if old.version != 1 || !old.sandboxes.contains_key(&old.default) {
                bail!("Invalid legacy Pi metadata");
            }
            verify_root(old.root.as_deref(), &root)?;
            let mut config = Config::empty(&root);
            config.agents.pi.default = old.default;
            config.agents.pi.sandboxes = old.sandboxes;
            config
        } else {
            Config::empty(&root)
        };
        config.validate(&root)?;
        let mut project = Self {
            root,
            config,
            git: git_root.is_some(),
            lock,
        };
        if migrate && persist_migration {
            project.save()?;
            eprintln!("Migrated .pi-sandbox.json to .sandbox.json; original retained.");
        }
        Ok(project)
    }
    pub fn has_config(&self) -> bool {
        self.root.join(CURRENT).is_file()
    }
    pub fn release_lock(&mut self) {
        // No metadata writes after handing control to an interactive child.
        drop(self.lock.take());
    }
    pub fn save(&mut self) -> Result<()> {
        if self.lock.is_none() {
            bail!("Cannot write project metadata without holding its lock");
        }
        self.config.validate(&self.root)?;
        let path = self.root.join(CURRENT);
        regular_file(&path)?;
        if self.git {
            let tracked = Command::new("git")
                .arg("-C")
                .arg(&self.root)
                .args(["ls-files", "--", CURRENT, LEGACY])
                .output()?;
            if !tracked.status.success() || !tracked.stdout.is_empty() {
                bail!("Sandbox metadata must be untracked; check git status");
            }
            let exclude = Command::new("git")
                .arg("-C")
                .arg(&self.root)
                .args(["rev-parse", "--path-format=absolute", "--git-path", "info/exclude"])
                .output()?;
            if !exclude.status.success() {
                bail!("Cannot resolve Git's local exclude file");
            }
            let exclude = PathBuf::from(String::from_utf8(exclude.stdout)?.trim_end());
            if let Some(parent) = exclude.parent() {
                fs::create_dir_all(parent)?;
            }
            let existing = if regular_file(&exclude)? {
                fs::read_to_string(&exclude)?
            } else {
                String::new()
            };
            let mut file = OpenOptions::new().create(true).append(true).open(exclude)?;
            for pattern in [CURRENT, LEGACY, ".sandbox-*.tmp"] {
                if !existing.lines().any(|line| line == pattern) {
                    writeln!(file, "\n{pattern}")?;
                }
            }
        }
        self.config.root = Some(self.root.clone());
        // Stage on the same filesystem as the destination, then atomically
        // replace it, including on Windows. The original remains on write failure.
        let mut temp = tempfile::Builder::new()
            .prefix(".sandbox-")
            .suffix(".tmp")
            .tempfile_in(&self.root)?;
        serde_json::to_writer_pretty(&mut temp, &self.config)?;
        writeln!(temp)?;
        temp.as_file().sync_all()?;
        temp.persist(&path).with_context(|| format!("Saving {}", path.display()))?;
        Ok(())
    }
}

