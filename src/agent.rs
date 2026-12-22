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
}

impl fmt::Display for Agent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Pi => "pi",
            Self::Copilot => "copilot",
        })
    }
}

impl Agent {
    pub const ALL: [Self; 2] = [Self::Pi, Self::Copilot];

    pub fn kit(self) -> &'static str {
        match self {
            Self::Pi => "sbx/pi:latest",
            Self::Copilot => "copilot",
        }
    }

    pub fn validate_effort(self, effort: &str) -> Result<()> {
        let valid = matches!(effort, "low" | "medium" | "high" | "xhigh" | "max")
            || (self == Self::Pi && matches!(effort, "off" | "minimal"));
        if !valid {
            bail!("Invalid effort {effort:?} for {self}");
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
        if let Some(id) = session {
            if id.trim().is_empty() {
                bail!("Provide a nonempty session ID");
            }
            match self {
                Self::Pi => args.extend(["--session".into(), id.into()]),
                Self::Copilot => args.push(format!("--resume={id}").into()),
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
                Self::Copilot => "--effort",
            };
            args.extend([flag.into(), effort.into()]);
        }
        // The Copilot kit supplies --yolo itself. Docker preserves its default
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
