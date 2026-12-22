mod agent;
mod cli;
mod config;
mod sbx;
mod provision;
mod lifecycle;
mod auth;

use agent::Agent;
use anyhow::Result;
use clap::Parser;
use cli::{Action, Cli};
use config::{Preferences, Project};
use sbx::Sbx;
use std::ffi::OsString;

fn run(cli: Cli) -> Result<()> {
    let dry_run = matches!(&cli.command, Action::Sync(options) if options.dry_run);
    let mut project = Project::load_with_migration(&cli.workspace, !dry_run)?;
    let agent = project.config.selected(cli.agent);
    let sbx = Sbx::new(&project.root);
    match cli.command {
        Action::Open(opts) => lifecycle::launch(&mut project, &sbx, agent, opts, false, false, false),
        Action::Resume(opts) => lifecycle::launch(&mut project, &sbx, agent, opts, true, false, false),
        Action::Continue(opts) => lifecycle::launch(&mut project, &sbx, agent, opts, false, true, false),
        Action::New(opts) => lifecycle::launch(&mut project, &sbx, agent, opts, false, false, true),
        Action::Sync(opts) => lifecycle::sync(&mut project, &sbx, agent, cli.agent, opts),
        Action::Migrate => {
            if project.has_config() {
                println!("Project metadata: {}", project.root.join(".sandbox.json").display());
            } else {
                println!("No project metadata to migrate. Open or create a sandbox first.");
            }
            Ok(())
        }
        Action::List => {
            let names = sbx.inventory()?;
            let statuses = sbx.statuses();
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
                        statuses.get(&sandbox.name).map(String::as_str).unwrap_or("present")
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
        Action::Preferences { model, effort, reasoning_summary, personality, service_tier, clear } => {
            agent.validate_codex_preferences(reasoning_summary.as_deref(), personality.as_deref(), service_tier.as_deref())?;
            if let Some(effort) = &effort {
                agent.validate_effort(effort)?;
            }
            if clear || model.is_some() || effort.is_some() || reasoning_summary.is_some() || personality.is_some() || service_tier.is_some() {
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
                    if reasoning_summary.is_some() { preferences.reasoning_summary = reasoning_summary; }
                    if personality.is_some() { preferences.personality = personality; }
                    if service_tier.is_some() { preferences.service_tier = service_tier; }
                }
                project.save()?;
            }
            println!("{}", serde_json::to_string_pretty(&project.config.agent(agent).preferences)?);
            Ok(())
        }
        Action::Shell { label } => {
            let name = lifecycle::ready(&project, agent, label.as_deref(), &sbx, true)?;
            sbx.start(&name)?;
            project.release_lock();
            sbx.exec(&name, &[OsString::from("bash")], true)
        }
        Action::Exec { sandbox, args } => {
            let name = lifecycle::ready(&project, agent, sandbox.as_deref(), &sbx, true)?;
            sbx.start(&name)?;
            project.release_lock();
            sbx.exec(&name, &args, true)
        }
        Action::Login { provider, sandbox, gh, device_code, no_browser, api_key } => {
            auth::login(&mut project, &sbx, agent, provider.as_deref(),
                sandbox.as_deref(), gh, device_code, no_browser, api_key)
        }
        Action::Update { sandbox, args } => {
            let name = lifecycle::ready(&project, agent, sandbox.as_deref(), &sbx, false)?;
            let mut native: Vec<OsString> = [agent.to_string().into(), "update".into()].into();
            native.extend(args);
            sbx.start(&name)?;
            project.release_lock();
            sbx.exec(&name, &native, false)
        }
        Action::Remove { label, force, keep_registration } =>
            lifecycle::remove(&mut project, &sbx, agent, &label, force, keep_registration),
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
