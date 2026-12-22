mod agent;
mod cli;
mod config;
mod sbx;

use agent::Agent;
use anyhow::{bail, Result};
use clap::Parser;
use cli::{Action, Cli, Launch};
use config::{Preferences, Project};
use sbx::Sbx;
use std::ffi::OsString;

fn ready(project: &Project, agent: Agent, label: Option<&str>, sbx: &Sbx) -> Result<String> {
    let (_, sandbox) = project.config.agent(agent).resolve(label)?;
    if sandbox.pending {
        bail!(
            "Sandbox {} is pending provisioning; finish sync with the Nushell wrapper first",
            sandbox.name
        );
    }
    if !sbx.inventory()?.contains(&sandbox.name) {
        bail!(
            "Sandbox {} is missing. Creating/recreating sandboxes is not yet ported; use the Nushell wrapper",
            sandbox.name
        );
    }
    Ok(sandbox.name.clone())
}

fn launch(
    project: &mut Project,
    sbx: &Sbx,
    agent: Agent,
    opts: Launch,
    resume: bool,
    continue_last: bool,
) -> Result<()> {
    let name = ready(project, agent, opts.label.as_deref(), sbx)?;
    let prefs = &project.config.agent(agent).preferences;
    let args = agent.launch_args(
        opts.session.as_deref(),
        resume || opts.resume,
        continue_last || opts.continue_last,
        opts.model.as_deref().or(prefs.model.as_deref()),
        opts.effort.as_deref().or(prefs.effort.as_deref()),
    )?;
    if project.config.default_agent != agent {
        project.config.default_agent = agent;
        project.save()?;
    }
    sbx.reopen(&name, &args)
}

fn run(cli: Cli) -> Result<()> {
    // Reject unfinished commands before opening a project or mutating metadata.
    match &cli.command {
        Action::New { .. } | Action::Sync | Action::Login | Action::Remove { .. } => {
            bail!("This command is not yet ported. Use the existing Nushell wrapper.")
        }
        _ => {}
    }
    let mut project = Project::load(&cli.workspace)?;
    let agent = project.config.selected(cli.agent);
    let sbx = Sbx::new(&project.root);
    match cli.command {
        Action::Open(opts) => launch(&mut project, &sbx, agent, opts, false, false),
        Action::Resume(opts) => launch(&mut project, &sbx, agent, opts, true, false),
        Action::Continue(opts) => launch(&mut project, &sbx, agent, opts, false, true),
        Action::Migrate => {
            if project.has_config() {
                println!("Project metadata: {}", project.root.join(".sandbox.json").display());
            } else {
                println!("No project metadata to migrate. Use the Nushell wrapper to provision a sandbox.");
            }
            Ok(())
        }
        Action::List => {
            let names = sbx.inventory()?;
            println!("AGENT   LABEL    NAME    STATUS    DEFAULT    SELECTED");
            for kind in Agent::ALL {
                if cli.agent.is_some_and(|explicit| explicit != kind) {
                    continue;
                }
                let config = project.config.agent(kind);
                for (label, sandbox) in &config.sandboxes {
                    let status = if !names.contains(&sandbox.name) {
                        "missing"
                    } else if sandbox.pending {
                        "pending"
                    } else {
                        "present"
                    };
                    println!(
                        "{kind}\t{label}\t{}\t{status}\t{}\t{}",
                        sandbox.name,
                        label == &config.default,
                        kind == project.config.default_agent
                    );
                }
            }
            Ok(())
        }
        Action::Default { label } => {
            let (key, _) = project.config.agent(agent).resolve(label.as_deref())?;
            let key = key.to_owned();
            project.config.agent_mut(agent).default = key.clone();
            project.config.default_agent = agent;
            project.save()?;
            println!("Default: {agent}/{key}");
            Ok(())
        }
        Action::Preferences { model, effort, clear } => {
            if let Some(effort) = &effort {
                agent.validate_effort(effort)?;
            }
            if clear || model.is_some() || effort.is_some() {
                let preferences = &mut project.config.agent_mut(agent).preferences;
                if clear {
                    *preferences = Preferences::default();
                } else {
                    if let Some(model) = model {
                        preferences.model = Some(model);
                    }
                    if let Some(effort) = effort {
                        preferences.effort = Some(effort);
                    }
                }
                project.save()?;
            }
            println!("{}", serde_json::to_string_pretty(&project.config.agent(agent).preferences)?);
            Ok(())
        }
        Action::Shell { label } => {
            let name = ready(&project, agent, label.as_deref(), &sbx)?;
            sbx.start(&name)?;
            sbx.exec(&name, &[OsString::from("bash")], true)
        }
        Action::Exec { sandbox, args } => {
            let name = ready(&project, agent, sandbox.as_deref(), &sbx)?;
            sbx.start(&name)?;
            sbx.exec(&name, &args, true)
        }
        Action::Update { sandbox, args } => {
            let name = ready(&project, agent, sandbox.as_deref(), &sbx)?;
            let mut native: Vec<OsString> = [agent.to_string().into(), "update".into()].into();
            native.extend(args);
            sbx.start(&name)?;
            sbx.exec(&name, &native, false)
        }
        _ => unreachable!("unfinished commands were rejected before loading the project"),
    }
}

fn main() -> std::process::ExitCode {
    let cli = Cli::parse_from(cli::normalize(std::env::args_os().collect()));
    if let Err(error) = run(cli) {
        eprintln!("agent-sbx: {error:#}");
        std::process::ExitCode::FAILURE
    } else {
        std::process::ExitCode::SUCCESS
    }
}
