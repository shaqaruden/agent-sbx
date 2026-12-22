# Legacy Nushell wrapper — Pi and GitHub Copilot sandboxes

Requires Nushell, Docker Sandboxes (`sbx`), Git and tar on the host. Put
`agent-sandbox.nu` in `~/.bin`, then add these lines to your Nushell
`config.nu` (which you can open with `config nu`).

```nu
use ~/.bin/agent-sandbox.nu *

alias agent-sbx = launch-agent-sandbox
alias "agent-sbx open" = launch-agent-sandbox
alias "agent-sbx new" = launch-agent-sandbox --new
alias "agent-sbx resume" = launch-agent-sandbox --resume
alias "agent-sbx continue" = launch-agent-sandbox --continue
alias "agent-sbx list" = list-agent-sandboxes
alias "agent-sbx default" = default-agent-sandbox
alias "agent-sbx preferences" = agent-sandbox-preferences
alias "agent-sbx remove" = remove-agent-sandbox
alias "agent-sbx sync" = sync-agent-sandbox
alias "agent-sbx login" = login-agent-sandbox
alias "agent-sbx update" = update-agent-sandbox
alias "agent-sbx shell" = shell-agent-sandbox
alias "agent-sbx exec" = exec-agent-sandbox
alias "agent-sbx migrate" = migrate-agent-sandbox
```

Restart Nushell after editing. You may keep the old Pi module as a backup,
but use the new wrapper exclusively once a project's metadata has migrated.

## Migration and everyday use

From the project directory:

```nu
agent-sbx migrate                  # Optional; all project commands migrate automatically
agent-sbx list                     # Shows both agents' registered sandboxes
agent-sbx                          # Open remembered agent/default sandbox
agent-sbx --agent copilot          # Create/open Copilot; remember Copilot as project default
agent-sbx --agent pi               # Switch back to Pi
agent-sbx new review --agent copilot
agent-sbx open review --agent copilot
agent-sbx default review --agent copilot
agent-sbx remove review --agent copilot
```

The new `.sandbox.json` stores the selected agent, each agent's independent
default sandbox, labels, names, per-sandbox exclusions and per-agent preferences.
It is excluded locally from Git via `.git/info/exclude`. The old
`.pi-sandbox.json` remains as a backup; existing Pi sandbox names, files, sessions
and credentials are preserved. There is no need to delete or rebuild them.

For a new project, Pi is the default. For a project named `phanttym`, the
generated names are `phanttym-dev` and `phanttym-copilot-dev`. Named sandboxes
use labels such as `review`. A name that already exists but is not registered
triggers a confirmation to adopt it; check the displayed workspace before
confirming. A missing registered sandbox can be recreated by opening it,
but saved sessions from a deleted sandbox cannot be recovered.

## Sessions and preferences

```nu
agent-sbx resume
agent-sbx resume --session "SESSION_ID"
agent-sbx resume review --session "SESSION_ID" --agent copilot
agent-sbx --resume --session "SESSION_ID"
agent-sbx continue
agent-sbx preferences --agent copilot
agent-sbx preferences --agent copilot --model "MODEL_ID" --effort high
agent-sbx preferences --agent pi --clear
agent-sbx --model "MODEL_ID" --effort medium   # One launch only
```

Pi receives its native `--session`, `--resume`, `--continue`, and
`--thinking` flags; Copilot receives its native `--resume=ID`, `--continue`,
and `--effort` flags. The Docker Copilot kit supplies its standard `--yolo`
flag and trusted workspace. The existing Pi kit and Pi permissions behavior
are retained. Sessions and logins stay in their respective sandboxes.

## Authentication

Open the agent's sandbox first. From a second terminal in the same project:

```nu
agent-sbx login claude --agent pi
agent-sbx login codex --agent pi
agent-sbx login codex --agent pi --no-browser

agent-sbx login --agent copilot                 # Browser flow
agent-sbx login --agent copilot --device-code   # Fallback for VM/headless auth
agent-sbx login --agent copilot --gh            # Host gh auth token via sbx secrets
agent-sbx login --agent copilot --sandbox review
```

The `--gh` option requires an authenticated host GitHub CLI with Copilot access.
Docker registers the credential for the target sandbox instead of copying a
token into the sandbox's Copilot configuration. Restart/reopen after registering
it. The browser flow is preferred; use device code if the callback does not work.

## Sync and tooling

New sandboxes are provisioned automatically. Existing sandboxes only need sync
when you want to refresh configuration or install the added tooling.

```nu
agent-sbx sync
agent-sbx sync --agent pi
agent-sbx sync --agent copilot
agent-sbx sync --all
agent-sbx sync --all --dry-run
agent-sbx sync review --agent copilot --exclude [plugins mcp]
agent-sbx sync --agent copilot --exclude []       # Reset exclusions
```

Source defaults: Pi uses `PI_CODING_AGENT_DIR` or `~/.pi/agent`, Copilot uses
`COPILOT_HOME` or `~/.copilot`. Override with `--pi-dir` or `--copilot-dir`.
Pi's local TUI defaults to `G:\pi-open-tui-styled` (override with `--extension`).

| Component | Pi | Copilot |
|---|---|---|
| Skills | Pi | Shared Pi + native Copilot; native wins on name collisions |
| Instructions | Pi AGENTS.md | Shared Pi instructions + native Copilot instructions |
| Settings | Portable Pi preferences | Portable Copilot settings |
| MCP | Portable Pi MCP | Portable common Pi definitions + native Copilot definitions |
| Plugins | Portable Pi npm/git packages | Reinstall enabled Copilot plugins from supported sources |
| Custom agents/hooks/LSP | Native Pi extensions | Native Copilot resources |
| RTK and Gortex | Pi integrations | Copilot integrations |
| GitHub CLI | Yes | Yes |
| Claude Code, Claude Bridge, Pi TUI | Yes | No |
| GitNexus | Omitted for new installs | Omitted for new installs |

Available exclusions:

```nu
[skills instructions settings mcp plugins agents extensions prompts themes hooks lsp local-tui claude-code claude-bridge rtk gortex gh]
```

Exclusions are per sandbox and remembered. Supply `--exclude` when creating or
syncing. Existing sandbox data is never deleted by exclusions; remove unwanted
previously installed resources manually. RTK/Gortex provisioning is controlled
by their own exclusions, independently of copying native hooks or extensions.
Backups of pre-existing configuration are created inside the guest on each sync.

Sync is an overlay, not a full filesystem mirror. It does not copy
authentication files, internal config databases, sessions, node_modules, or
known credential files. MCP entries with environment values, headers or
Windows paths are skipped with a warning. Local and private plugin sources
may need manual setup or authentication; install them after login and sync again
if needed. Review your custom scripts/config before syncing trusted content,
and do not put secrets in instructions, skills, hooks or other source files.
Settings/skills from the host can overwrite their equivalents inside the sandbox.
A dry run previews resource copying only; it can still migrate old project
metadata.

## Maintenance

```nu
agent-sbx update                    # Native update command of remembered agent
agent-sbx update --agent pi --all   # Pi plus extensions/packages
agent-sbx update --agent pi --extensions
agent-sbx update --agent copilot
agent-sbx update --agent copilot --sandbox review
agent-sbx shell
agent-sbx shell review --agent copilot
agent-sbx exec gh --version
agent-sbx exec --agent copilot rtk --version
agent-sbx exec --agent pi gortex version
```

Additional arguments to `update` go to the native agent updater. Pi's
`--all` means all Pi packages, not all registered sandboxes. Tool management
outside the agent's update command can be done with `exec`.
Restart agent sessions after sync/update.

## Validation

Tested in Nushell 0.118.0 against a mocked Docker Sandboxes CLI and mocked
agent/tool binaries, running the actual Bash provisioning script in separate
temporary guest homes. Tests covered migration, independent defaults and names,
agent switching, explicit session IDs, preference isolation, exclusions,
copying skills and MCP definitions, credential-file omission, agent-specific
RTK/Gortex commands, login command routing, updates, removal, and alias syntax.
No actual Docker microVM, GitHub login, or remote tool installation was run in
the test environment. The first Copilot sandbox on your machine is the real
integration check.
