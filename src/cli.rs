use crate::agent::Agent;
use clap::{Args, Parser, Subcommand};
use std::{ffi::OsString, path::PathBuf};

#[derive(Debug, Parser)]
#[command(version, about = "Manage Pi, Copilot, Codex and Claude Code Docker Sandboxes (Rust preview)", long_about = None)]
pub struct Cli {
    /// Agent override; otherwise use the project's remembered agent.
    #[arg(long, global = true, value_enum)]
    pub agent: Option<Agent>,
    /// Project directory (or a subdirectory).
    #[arg(long, global = true, default_value = ".")]
    pub workspace: PathBuf,
    #[command(subcommand)]
    pub command: Action,
}

#[derive(Debug, Subcommand)]
pub enum Action {
    /// Open or provision a registered sandbox (default command).
    Open(Launch),
    /// Open the session picker, or resume a specific session.
    Resume(Launch),
    /// Continue the most recent session.
    Continue(Launch),
    /// Show registered sandboxes and whether they exist.
    List,
    /// Set the agent's default sandbox and remember the agent.
    Default {
        label: Option<String>,
    },
    /// Show or set agent-specific launch preferences.
    Preferences {
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        effort: Option<String>,
        #[arg(long)]
        reasoning_summary: Option<String>,
        #[arg(long)]
        personality: Option<String>,
        #[arg(long)]
        service_tier: Option<String>,
        #[arg(long, conflicts_with_all = ["model", "effort", "reasoning_summary", "personality", "service_tier"])]
        clear: bool,
    },
    /// Migrate legacy project metadata without recreating sandboxes.
    Migrate,
    /// Open Bash in an existing sandbox.
    Shell {
        label: Option<String>,
    },
    /// Pass a command directly to an existing sandbox.
    Exec {
        #[arg(long)]
        sandbox: Option<String>,
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<OsString>,
    },
    /// Run the selected agent's native updater.
    Update {
        #[arg(long)]
        sandbox: Option<String>,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<OsString>,
    },
    /// Create and provision another sandbox for the selected agent.
    New(Launch),
    /// Synchronize configuration and tooling for existing sandboxes.
    Sync(SyncArgs),
    /// Authenticate the selected agent (Codex uses Docker host credentials).
    Login {
        /// Pi login provider: claude (default) or codex. Omit for standalone agents.
        provider: Option<String>,
        #[arg(long)]
        sandbox: Option<String>,
        /// Copilot: securely store the authenticated host gh token in Docker.
        #[arg(long, conflicts_with_all = ["device_code", "no_browser"])]
        gh: bool,
        /// Copilot: use the native OAuth device code flow.
        #[arg(long)]
        device_code: bool,
        /// Copilot device code or Pi Codex manual login.
        #[arg(long)]
        no_browser: bool,
        /// Codex or Claude: use Docker's interactive API-key prompt instead of OAuth.
        #[arg(long, conflicts_with_all = ["gh", "device_code", "no_browser"])]
        api_key: bool,
    },
    /// Delete a registered sandbox and remove its project association.
    Remove {
        /// Registered label or full sandbox name (required).
        label: String,
        /// Skip Docker's confirmation; may delete an in-use sandbox.
        #[arg(long, short)]
        force: bool,
        /// Retain the project association and exclusions for recreation.
        #[arg(long)]
        keep_registration: bool,
    },
}

#[derive(Debug, Args)]
pub struct Launch {
    pub label: Option<String>,
    #[arg(long, short = 'r', conflicts_with = "continue_last")]
    pub resume: bool,
    #[arg(long = "continue", short = 'c', conflicts_with = "session")]
    pub continue_last: bool,
    #[arg(long)]
    pub session: Option<String>,
    #[arg(long)]
    pub model: Option<String>,
    #[arg(long)]
    pub effort: Option<String>,
    #[arg(long)]
    pub reasoning_summary: Option<String>,
    #[arg(long)]
    pub personality: Option<String>,
    #[arg(long)]
    pub service_tier: Option<String>,
    /// Codex or Claude: retain session history through Docker's session mixin.
    /// Creation only; existing sandboxes must be recreated to change this.
    #[arg(long)]
    pub persist_sessions: bool,
    /// Link an existing unregistered sandbox with the generated name.
    /// Verify that it belongs to this project and agent before using.
    #[arg(long)]
    pub adopt: bool,
    #[command(flatten)]
    pub provision: ProvisionArgs,
}

#[derive(Debug, Default, Args)]
pub struct ProvisionArgs {
    /// Exclusions (comma-separated, or repeat the flag).
    #[arg(long, value_delimiter = ',', conflicts_with = "include_all")]
    pub exclude: Vec<String>,
    /// Reset previously saved exclusions.
    #[arg(long)]
    pub include_all: bool,
    #[arg(long)]
    pub pi_dir: Option<PathBuf>,
    #[arg(long)]
    pub copilot_dir: Option<PathBuf>,
    #[arg(long)]
    pub codex_dir: Option<PathBuf>,
    #[arg(long)]
    pub claude_dir: Option<PathBuf>,
    #[arg(long)]
    pub extension: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct SyncArgs {
    #[arg(conflicts_with = "all")]
    pub label: Option<String>,
    /// All project sandboxes, or all sandboxes of --agent.
    #[arg(long)]
    pub all: bool,
    /// Preview the inputs without writing metadata or modifying sandboxes.
    #[arg(long)]
    pub dry_run: bool,
    #[command(flatten)]
    pub provision: ProvisionArgs,
}

/// Preserve the existing bare launch and bare label UX without placing
/// ambiguous positional arguments alongside Clap subcommands. Global options
/// may precede or follow an explicit command.
pub fn normalize(mut args: Vec<OsString>) -> Vec<OsString> {
    let mut i = 1;
    while let Some(arg) = args.get(i).and_then(|arg| arg.to_str()) {
        match arg {
            "--agent" | "--workspace" => i += 2,
            s if s.starts_with("--agent=") || s.starts_with("--workspace=") => i += 1,
            "-h" | "--help" | "-V" | "--version" | "help" => return args,
            "open" | "resume" | "continue" | "list" | "default" | "preferences"
            | "migrate" | "shell" | "exec" | "update" | "new" | "sync"
            | "login" | "remove" => return args,
            _ => break,
        }
    }
    args.insert(1, "open".into());
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Cli {
        Cli::try_parse_from(normalize(args.iter().map(OsString::from).collect())).unwrap()
    }

    #[test]
    fn bare_launch_and_label_remain_supported() {
        assert!(matches!(parse(&["agent-sbx"]).command, Action::Open(_)));
        let cli = parse(&["agent-sbx", "review", "--agent", "copilot", "--resume"]);
        assert_eq!(cli.agent, Some(Agent::Copilot));
        assert!(matches!(cli.command, Action::Open(Launch { label: Some(label), resume: true, .. }) if label == "review"));
    }

    #[test]
    fn global_flags_and_resume_id_parse() {
        let cli = parse(&["agent-sbx", "--agent", "pi", "resume", "--session", "abc"]);
        assert!(matches!(cli.command, Action::Resume(Launch { session: Some(id), .. }) if id == "abc"));
    }

    #[test]
    fn exec_keeps_native_arguments() {
        let cli = parse(&["agent-sbx", "exec", "--agent", "pi", "--sandbox", "review", "--", "gh", "--version"]);
        assert!(matches!(cli.command, Action::Exec { sandbox: Some(name), args }
            if name == "review" && args == ["gh", "--version"].map(OsString::from)));
    }

    #[test]
    fn update_flags_can_be_forwarded() {
        let cli = parse(&["agent-sbx", "update", "--agent", "pi", "--", "--all"]);
        assert!(matches!(cli.command, Action::Update { args, .. } if args == ["--all"].map(OsString::from)));
    }
}

