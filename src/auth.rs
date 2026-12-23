use crate::{agent::Agent, config::Project, lifecycle, sbx::Sbx};
use anyhow::{bail, Context, Result};
use std::{ffi::OsString, process::{Command, Stdio}};

/// Resolve the host credential only after checking the selected GitHub account.
/// Never print the token or forward it as a command-line argument.
fn gh_token() -> Result<Vec<u8>> {
    let status = Command::new("gh")
        .args(["auth", "status", "--active", "--hostname", "github.com"])
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .status().context("Install GitHub CLI (gh) on the host first")?;
    if !status.success() {
        bail!("Host GitHub CLI is not authenticated. Run gh auth login --hostname github.com, then retry.");
    }
    let output = Command::new("gh")
        .args(["auth", "token", "--hostname", "github.com"])
        .stdin(Stdio::null()).output()
        .context("Cannot obtain the host GitHub CLI token")?;
    if !output.status.success() {
        bail!("GitHub CLI could not retrieve a token. Run gh auth status on the host and retry.");
    }
    let token = std::str::from_utf8(&output.stdout)
        .map_err(|_| anyhow::anyhow!("GitHub CLI returned an invalid token"))?.trim();
    if token.is_empty() || token.chars().any(char::is_whitespace) {
        bail!("GitHub CLI returned an empty or invalid token; no secret was changed.");
    }
    if token.starts_with("ghp_") {
        bail!("Copilot CLI does not support classic GitHub PATs. Use a supported OAuth or fine-grained token.");
    }
    let mut value = token.as_bytes().to_vec();
    value.push(b'\n');
    Ok(value)
}

pub fn login(project: &mut Project, sbx: &Sbx, agent: Agent, provider: Option<&str>,
             label: Option<&str>, gh: bool, device_code: bool, no_browser: bool, api_key: bool) -> Result<()> {
    if agent == Agent::Codex {
        if provider.is_some() || gh || device_code || no_browser || label.is_some() {
            bail!("Codex uses Docker host credentials (shared across Codex sandboxes); use login --agent codex [--api-key], without a sandbox label.");
        }
        project.release_lock();
        return if api_key { sbx.run(["secret", "set", "openai"]) }
            else { sbx.run(["secret", "set", "openai", "--oauth"]) };
    }
    if agent == Agent::Claude {
        if provider.is_some() || gh || device_code || no_browser {
            bail!("Claude login takes no provider; use login --agent claude [--api-key] [--sandbox LABEL].");
        }
        let name = lifecycle::ready(project, agent, label, sbx, true)?;
        if api_key {
            project.release_lock();
            return sbx.run(["secret", "set", "anthropic", "--sandbox", &name]);
        }
        sbx.start(&name)?;
        project.release_lock();
        return sbx.exec(&name, &["claude".into(), "auth".into(), "login".into()], true);
    }
    if api_key { bail!("--api-key is a Codex or Claude login option"); }
    // Validate options before starting a sandbox or retrieving a secret.
    let native: Vec<OsString> = match agent {
        Agent::Copilot => {
            if provider.is_some() {
                bail!("Copilot login takes no provider; use --gh or native OAuth.");
            }
            if gh && (device_code || no_browser) {
                bail!("Choose --gh or native OAuth.");
            }
            if gh { Vec::new() } else {
                ["copilot", "login", if device_code || no_browser { "--device-code" } else { "--web-flow" }]
                    .map(OsString::from).to_vec()
            }
        }
        Agent::Codex | Agent::Claude => unreachable!(),
        Agent::Pi => {
            if gh || device_code {
                bail!("--gh and --device-code are Copilot login options.");
            }
            match provider.unwrap_or("claude") {
                "claude" if !no_browser => ["claude", "auth", "login"].map(OsString::from).to_vec(),
                "codex" => {
                    let mut args = ["pi", "auth", "login", "openai-codex"].map(OsString::from).to_vec();
                    if no_browser { args.push("--no-browser".into()); }
                    args
                }
                "claude" => bail!("--no-browser only applies to Pi Codex sign-in."),
                _ => bail!("Pi login supports claude or codex."),
            }
        }
    };
    let name = lifecycle::ready(project, agent, label, sbx, true)?;
    if gh {
        let token = gh_token()?;
        sbx.set_github_secret(&name, &token)?;
        println!("GitHub token saved in Docker's secret store for {name}.");
        println!("Reopen Copilot. Repeat this login command when the host token expires or refreshes.");
        Ok(())
    } else {
        sbx.start(&name)?;
        project.release_lock();
        sbx.exec(&name, &native, true)
    }
}

