use anyhow::{bail, Result};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use std::{ffi::OsString, fmt};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Agent {
    #[default]
    Pi,
    Copilot,
    Codex,
    Claude,
}

impl fmt::Display for Agent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Pi => "pi",
            Self::Copilot => "copilot",
            Self::Codex => "codex",
            Self::Claude => "claude",
        })
    }
}

impl Agent {
    pub const ALL: [Self; 4] = [Self::Pi, Self::Copilot, Self::Codex, Self::Claude];

    pub fn kit(self) -> &'static str {
        match self {
            Self::Pi => "sbx/pi:latest",
            Self::Copilot => "copilot",
            Self::Codex => "codex",
            Self::Claude => "claude",
        }
    }

    pub fn validate_effort(self, effort: &str) -> Result<()> {
        let valid = matches!(effort, "low" | "medium" | "high" | "xhigh" | "max")
            || (self == Self::Pi && matches!(effort, "off" | "minimal"))
            || (self == Self::Codex && matches!(effort, "none" | "minimal" | "ultra"))
            || (self == Self::Claude && effort == "ultracode");
        if !valid {
            bail!("Invalid effort {effort:?} for {self}");
        }
        Ok(())
    }

    pub fn codex_override(args: &mut Vec<OsString>, key: &str, value: &str) {
        // JSON string syntax is compatible with TOML basic strings for these
        // values, and never permits injection of additional config keys.
        args.extend(["--config".into(), format!("{key}={}", serde_json::to_string(value).unwrap()).into()]);
    }

    pub fn validate_codex_preferences(self, summary: Option<&str>, personality: Option<&str>, tier: Option<&str>) -> Result<()> {
        if self != Self::Codex && (summary.is_some() || personality.is_some() || tier.is_some()) {
            bail!("--reasoning-summary, --personality and --service-tier are Codex options");
        }
        if summary.is_some_and(|v| !matches!(v, "auto" | "concise" | "detailed" | "none")) {
            bail!("Invalid reasoning summary; choose auto, concise, detailed or none");
        }
        if personality.is_some_and(|v| !matches!(v, "none" | "friendly" | "pragmatic")) {
            bail!("Invalid personality; choose none, friendly or pragmatic");
        }
        if tier.is_some_and(|v| v.is_empty() || !v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')) {
            bail!("Invalid service tier");
        }
        Ok(())
    }

    pub fn launch_args(
        self,
        session: Option<&str>,
        resume: bool,
        continue_last: bool,
        model: Option<&str>,
        effort: Option<&str>,
    ) -> Result<Vec<OsString>> {
        if continue_last && (resume || session.is_some()) {
            bail!("--continue cannot be combined with --resume or --session");
        }
        let mut args = Vec::new();
        if self == Self::Codex {
            if resume || continue_last || session.is_some() {
                // Subcommands replace Docker's default command arguments.
                args.push("resume".into());
                args.push("--dangerously-bypass-approvals-and-sandbox".into());
            }
            // Normal launches use Docker's default bypass flag. Leading
            // model/config flags are appended to it, not a replacement.
            if continue_last { args.push("--last".into()); }
            if let Some(model) = model {
                args.extend(["--model".into(), model.into()]);
            }
            if let Some(effort) = effort {
                self.validate_effort(effort)?;
                Self::codex_override(&mut args, "model_reasoning_effort", effort);
            }
            if let Some(id) = session {
                if id.trim().is_empty() || id.starts_with('-') { bail!("Provide a valid session ID"); }
                args.push(id.into());
            }
            return Ok(args);
        }
        if let Some(id) = session {
            if id.trim().is_empty() || (self == Self::Claude && id.starts_with('-')) {
                bail!("Provide a nonempty session ID");
            }
            match self {
                Self::Pi => args.extend(["--session".into(), id.into()]),
                Self::Copilot => args.push(format!("--resume={id}").into()),
                Self::Claude => args.extend(["--resume".into(), id.into()]),
                Self::Codex => unreachable!(),
            }
        } else if resume {
            args.push("--resume".into());
        } else if continue_last {
            args.push("--continue".into());
        }
        if let Some(model) = model {
            args.extend(["--model".into(), model.into()]);
        }
        if let Some(effort) = effort {
            self.validate_effort(effort)?;
            let flag = match self {
                Self::Pi => "--thinking",
                Self::Copilot | Self::Claude => "--effort",
                Self::Codex => unreachable!(),
            };
            args.extend([flag.into(), effort.into()]);
        }
        // Copilot and Claude kits supply their own bypass flags. Docker preserves its default
        // flags when the extra arguments start with a flag.
        Ok(args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_and_effort_are_native_to_each_agent() {
        let pi = Agent::Pi
            .launch_args(Some("abc"), true, false, Some("model"), Some("high"))
            .unwrap();
        assert_eq!(pi, ["--session", "abc", "--model", "model", "--thinking", "high"].map(OsString::from));
        let copilot = Agent::Copilot
            .launch_args(Some("abc"), true, false, None, Some("high"))
            .unwrap();
        assert_eq!(copilot, ["--resume=abc", "--effort", "high"].map(OsString::from));
    }

    #[test]
    fn codex_open_uses_kit_default_bypass_flag() {
        assert!(Agent::Codex.launch_args(None, false, false, None, None).unwrap().is_empty());
        assert_eq!(Agent::Codex.launch_args(None, false, false, Some("model"), Some("high")).unwrap(),
            ["--model", "model", "--config", "model_reasoning_effort=\"high\""].map(OsString::from));
    }

    #[test]
    fn codex_resume_routes_to_native_subcommand() {
        let args = Agent::Codex.launch_args(Some("test-id"), true, false, Some("model"), Some("xhigh")).unwrap();
        assert_eq!(args, ["resume", "--dangerously-bypass-approvals-and-sandbox", "--model", "model", "--config", "model_reasoning_effort=\"xhigh\"", "test-id"].map(OsString::from));
        assert_eq!(Agent::Codex.launch_args(None, false, true, None, None).unwrap(),
            ["resume", "--dangerously-bypass-approvals-and-sandbox", "--last"].map(OsString::from));
        assert!(Agent::Codex.launch_args(Some("--last"), true, false, None, None).is_err());
    }

    #[test]
    fn claude_uses_native_flags_and_preserves_kit_permissions() {
        assert!(Agent::Claude.launch_args(None,false,false,None,None).unwrap().is_empty());
        assert_eq!(Agent::Claude.launch_args(Some("id"),true,false,Some("opus"),Some("high")).unwrap(),
            ["--resume","id","--model","opus","--effort","high"].map(OsString::from));
        assert_eq!(Agent::Claude.launch_args(None,true,false,None,None).unwrap(), ["--resume"].map(OsString::from));
        assert_eq!(Agent::Claude.launch_args(None,false,true,None,None).unwrap(), ["--continue"].map(OsString::from));
        assert!(Agent::Claude.launch_args(Some("--help"),true,false,None,None).is_err());
        assert!(Agent::Claude.validate_effort("ultracode").is_ok());
        assert!(Agent::Claude.validate_effort("minimal").is_err());
    }

    #[test]
    fn contradictory_session_flags_are_rejected() {
        assert!(Agent::Pi.launch_args(Some("abc"), false, true, None, None).is_err());
        assert!(Agent::Copilot.launch_args(Some(" "), false, false, None, None).is_err());
    }

    #[test]
    fn effort_validation_is_agent_specific() {
        assert!(Agent::Pi.validate_effort("minimal").is_ok());
        assert!(Agent::Copilot.validate_effort("minimal").is_err());
    }
}

