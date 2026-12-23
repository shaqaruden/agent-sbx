use crate::{
    agent::Agent,
    cli::{Launch, SyncArgs},
    config::{validate_name, Project, Sandbox},
    provision::{exclusions, Plan},
    sbx::Sbx,
};
use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};
use std::path::Path;

fn generated(root: &Path, agent: Agent, label: &str) -> String {
    let raw = root.file_name().unwrap_or_default().to_string_lossy();
    let mut base = String::new();
    for c in raw.chars() {
        if c.is_ascii_alphanumeric() {
            base.push(c.to_ascii_lowercase());
        } else if !base.is_empty() && !base.ends_with('-') {
            base.push('-');
        }
    }
    let base = base.trim_end_matches('-');
    let base = if base.is_empty() { "project" } else { base };
    let full = if agent == Agent::Pi {
        format!("{base}-{label}")
    } else {
        format!("{base}-{agent}-{label}")
    };
    if full.len() <= 63 { return full; }
    // Include both path and full label so two names with a common long prefix
    // cannot alias. Existing mappings (including those created by Nu) are unchanged.
    let mut hash = Sha256::new();
    hash.update(root.to_string_lossy().as_bytes());
    hash.update([0]);
    hash.update(full.as_bytes());
    let hash = format!("{:x}", hash.finalize());
    format!("{}-{}", full[..54].trim_end_matches('-'), &hash[..8])
}

pub fn ready(project: &Project, agent: Agent, label: Option<&str>, sbx: &Sbx, allow_pending: bool) -> Result<String> {
    let (_, sandbox) = project.config.agent(agent).resolve(label)?;
    if !sbx.inventory()?.contains(&sandbox.name) {
        bail!("Sandbox {} is missing. Open it to recreate it.", sandbox.name);
    }
    if sandbox.pending && !allow_pending {
        bail!("Sandbox {} is pending provisioning; retry with agent-sbx sync.", sandbox.name);
    }
    Ok(sandbox.name.clone())
}

pub fn launch(
    project: &mut Project,
    sbx: &Sbx,
    agent: Agent,
    opts: Launch,
    resume: bool,
    continue_last: bool,
    new: bool,
) -> Result<()> {
    let resume = resume || opts.resume;
    let continue_last = continue_last || opts.continue_last;
    let resuming = resume || continue_last || opts.session.is_some();
    if new && resuming { bail!("A new sandbox has no saved sessions."); }
    let config = project.config.agent(agent);
    let mut args = agent.launch_args(
        opts.session.as_deref(), resume, continue_last,
        opts.model.as_deref().or(config.preferences.model.as_deref()),
        opts.effort.as_deref().or(config.preferences.effort.as_deref()),
    )?;
    let prefs = &config.preferences;
    let summary = opts.reasoning_summary.as_deref().or(prefs.reasoning_summary.as_deref());
    let personality = opts.personality.as_deref().or(prefs.personality.as_deref());
    let tier = opts.service_tier.as_deref().or(prefs.service_tier.as_deref());
    agent.validate_codex_preferences(summary, personality, tier)?;
    if agent == Agent::Codex {
        // Put overrides before any positional session name.
        let id = if opts.session.is_some() { args.pop() } else { None };
        for (key, value) in [("model_reasoning_summary", summary), ("personality", personality), ("service_tier", tier)] {
            if let Some(value) = value { Agent::codex_override(&mut args, key, value); }
        }
        if let Some(id) = id { args.push(id); }
    }
    if opts.persist_sessions && !matches!(agent, Agent::Codex | Agent::Claude) { bail!("--persist-sessions supports Codex and Claude"); }
    let first = config.sandboxes.is_empty();
    let (label, mut spec, registered) = if new || first {
        let label = if new {
            opts.label.as_deref().context("Provide a label for agent-sbx new")?
        } else { opts.label.as_deref().unwrap_or(&config.default) };
        validate_name(label)?;
        if config.sandboxes.contains_key(label) {
            bail!("Sandbox {label} is already registered. Use agent-sbx open.");
        }
        let name = generated(&project.root, agent, label);
        validate_name(&name)?;
        for kind in Agent::ALL {
            for (key, sandbox) in &project.config.agent(kind).sandboxes {
                if sandbox.name == name || (kind == agent && (sandbox.name == label || key == &name)) {
                    bail!("Sandbox name or label conflicts with {kind}/{key}");
                }
            }
        }
        (label.to_owned(), Sandbox::new(name, agent), false)
    } else {
        let (key, spec) = config.resolve(opts.label.as_deref())?;
        (key.to_owned(), spec.clone(), true)
    };
    let names = sbx.inventory()?;
    let exists = names.contains(&spec.name);
    if opts.persist_sessions && (exists || registered) && !spec.persist_sessions {
        bail!("Session persistence is creation-only. Create a new sandbox with --persist-sessions.");
    }
    if opts.persist_sessions { spec.persist_sessions = true; }
    if !exists && resuming && !spec.persist_sessions {
        bail!("Sandbox {} is missing; no saved sessions can be resumed.", spec.name);
    }
    if !registered && exists && !opts.adopt {
        bail!("Sandbox {} already exists without a project association. Verify its workspace and agent using sbx ls, then retry with --adopt.", spec.name);
    }
    if opts.adopt && (registered || !exists) {
        bail!("--adopt only applies to an existing unregistered sandbox.");
    }

    let exclude = exclusions(&opts.provision, &spec.exclude)?;
    let boot = !exists || spec.pending;
    let changed = exclude != spec.exclude;
    spec.exclude = exclude;
    // Stage before persisting a new association/creating a VM, so a bad host
    // configuration cannot leave an incomplete sandbox. Persist pending before
    // starting sbx; a failed creation or provisioning can then safely be retried.
    let stage = if boot {
        let plan = Plan::new(agent, spec.exclude.clone(), &opts.provision)?;
        plan.describe(&spec.name);
        Some(plan.stage()?)
    } else { None };
    spec.pending = boot;
    if first || !registered || changed || boot || project.config.default_agent != agent {
        let config = project.config.agent_mut(agent);
        if first { config.default = label.clone(); }
        config.sandboxes.insert(label.clone(), spec.clone());
        project.config.default_agent = agent;
        project.save()?;
    }
    if let Some(stage) = stage {
        if exists { sbx.start(&spec.name)?; } else { sbx.create(&spec.name, &spec.kit, spec.persist_sessions)?; }
        stage.apply(sbx, &spec.name)?;
        spec.pending = false;
        project.config.agent_mut(agent).sandboxes.insert(label, spec.clone());
        project.save()?;
        if agent == Agent::Codex { println!("Sandbox provisioned. Use agent-sbx login --agent codex if authentication is needed."); } else { println!("Sandbox provisioned. Authenticate inside the agent if needed."); }
    } else if changed {
        println!("Exclusions saved. Run agent-sbx sync to apply them.");
    }
    project.release_lock();
    sbx.reopen(&spec.name, &args)
}

pub fn sync(project: &mut Project, sbx: &Sbx, agent: Agent, explicit: Option<Agent>, options: SyncArgs) -> Result<()> {
    let kinds = if options.all && explicit.is_none() { Agent::ALL.to_vec() } else { vec![agent] };
    let inventory = sbx.inventory()?;
    let mut targets = Vec::new();
    for kind in kinds {
        let config = project.config.agent(kind);
        if options.all {
            targets.extend(config.sandboxes.iter().map(|(label, spec)| (kind, label.clone(), spec.clone())));
        } else {
            if config.sandboxes.is_empty() {
                bail!("No registered {kind} sandbox for this project. Open one with agent-sbx --agent {kind} first.");
            }
            let (label, spec) = config.resolve(options.label.as_deref())?;
            targets.push((kind, label.to_owned(), spec.clone()));
        }
    }
    if targets.is_empty() { bail!("No registered project sandboxes. Open one first."); }
    let mut errors = Vec::new();
    for (kind, label, mut spec) in targets {
        if !inventory.contains(&spec.name) {
            eprintln!("Sandbox {} is missing. Open it before syncing.", spec.name);
            errors.push(spec.name.clone());
            continue;
        }
        let attempt = (|| -> Result<()> {
            let exclude = exclusions(&options.provision, &spec.exclude)?;
            let plan = Plan::new(kind, exclude.clone(), &options.provision)?;
            plan.describe(&spec.name);
            if options.dry_run { return Ok(()); }
            let stage = plan.stage()?;
            // A failed sync leaves its target marked pending and retains
            // exclusions; retry sync/open to finish it. Other targets are independent.
            spec.exclude = exclude;
            spec.pending = true;
            project.config.agent_mut(kind).sandboxes.insert(label.clone(), spec.clone());
            project.save()?;
            sbx.start(&spec.name)?;
            stage.apply(sbx, &spec.name)?;
            spec.pending = false;
            project.config.agent_mut(kind).sandboxes.insert(label.clone(), spec.clone());
            project.save()?;
            Ok(())
        })();
        if let Err(error) = attempt {
            eprintln!("Sync {kind}/{label}: {error:#}");
            errors.push(spec.name.clone());
        }
    }
    if !errors.is_empty() { bail!("Sync did not complete for: {}", errors.join(", ")); }
    Ok(())
}

/// Docker owns deletion/confirmation. Never unregister until a fresh inventory
/// proves the registered sandbox is gone. A stale association is safe to clean
/// up without issuing a destructive Docker command.
pub fn remove(project: &mut Project, sbx: &Sbx, agent: Agent, label: &str,
              force: bool, keep_registration: bool) -> Result<()> {
    let (key, spec) = project.config.agent(agent).resolve(Some(label))?;
    let key = key.to_owned();
    let name = spec.name.clone();
    if sbx.inventory()?.contains(&name) {
        println!("Removing {agent}/{key} ({name}) from project {}.", project.root.display());
        println!("Sandbox-local files, sessions and scoped secrets will be deleted; mounted project files remain.");
        if spec.persist_sessions { println!("Docker-managed session history may be retained and shared by this workspace's persistent agent sandboxes."); }
        sbx.remove(&name, force)?;
        if sbx.inventory()?.contains(&name) {
            bail!("Sandbox {name} still exists. Project association retained.");
        }
    } else {
        println!("Sandbox {name} is already missing.");
    }
    if keep_registration {
        println!("Registration retained; open {agent}/{key} to recreate the sandbox.");
        return Ok(());
    }
    let config = project.config.agent_mut(agent);
    config.sandboxes.remove(&key);
    if config.default == key {
        config.default = config.sandboxes.keys().next().cloned().unwrap_or_else(|| "dev".into());
    }
    // Preserve preferences and the migrated v2 file even when empty, so
    // the retained legacy backup is never accidentally imported again.
    project.save().with_context(|| format!(
        "Sandbox {name} is gone, but could not update project metadata; retry remove to clean the association"
    ))?;
    println!("Removed project association {agent}/{key} ({name}).");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_legacy_convention_and_long_names_are_distinct() {
        assert_eq!(generated(Path::new("My Project"), Agent::Pi, "dev"), "my-project-dev");
        assert_eq!(generated(Path::new("My Project"), Agent::Copilot, "dev"), "my-project-copilot-dev");
        let root = "a".repeat(70);
        let a = generated(Path::new(&root), Agent::Pi, "one");
        let b = generated(Path::new(&root), Agent::Pi, "two");
        assert!(a.len() <= 63);
        assert_ne!(a, b);
    }
}

