# Rust port (work in progress)

Tracking [#1](https://github.com/shaqaruden/agent-sbx/issues/1). The Rust CLI is available as a preview; the legacy Nushell wrapper remains
available during the transition.

## Build and try

Install Rust 1.89 or newer (a current stable toolchain is recommended) and ensure Git and Docker Sandboxes
(`sbx`) are on PATH. From the repository:

```sh
cargo test --locked
cargo build --locked
cargo run --locked -- --help
```

To install from the checkout, without an alias:

```sh
cargo install --path . --locked
```

If a Nushell alias named `agent-sbx` still exists, remove it so the binary on
PATH is used. Cargo installs under `~/.cargo/bin` by default.

### Prebuilt binaries

The Release binaries workflow packages native executables for Windows x64,
Ubuntu 24.04+ x64 and ARM64, and macOS 14+ Apple silicon. These match Docker's
documented host platforms. Each archive is accompanied by a separate SHA-256 checksum
file. WIP builds are available as GitHub Actions artifacts; a pushed version
tag matching Cargo.toml creates an unpublished draft release only after all
four builds and archive smoke tests pass. Explicitly authorized release commits on main publish only after CI passes;
ordinary tag pushes continue to create drafts for manual approval.
Binaries are not code-signed.

### Install from releases

Use the copy-and-paste commands in the [main README](README.md). Neither a repository checkout nor GitHub CLI is
required. The two installers are attached to each draft alongside the native
archives and checksum files, and resolve a single published version before
downloading the archive and checksum. Windows updates the user PATH; Unix
reports when its destination needs to be added to PATH.

To install a specific published version, download that version's installer
from Releases and pass its tag (PowerShell: `-Version vX.Y.Z`; Unix:
`sh install.sh vX.Y.Z`).

The resulting binary in `target/debug` can run from PowerShell, Nushell, Bash,
Zsh or other shells; it directly invokes `sbx`, with no host shell interpolation.
In an existing project (use the absolute path to the compiled binary):

```sh
agent-sbx migrate
agent-sbx list
agent-sbx --agent pi
agent-sbx resume --agent copilot --session SESSION_ID
agent-sbx continue
agent-sbx default review --agent pi
agent-sbx preferences --agent copilot --model MODEL_ID --effort high
agent-sbx update --agent pi -- --all
agent-sbx exec --agent copilot -- gh --version
agent-sbx shell
```

Native updater/command flags can be separated using `--`.

## Implemented milestones

- Typed version-1 to version-2 migration and independent per-agent preferences.
- Existing project discovery from subdirectories and metadata safeguards:
  reject tracked or linked metadata, refuse moved workspaces, keep legacy
  backup, preserve unknown v2 fields and atomically replace the metadata file.
- Reopen registered, provisioned sandboxes, with native model, effort and
  session flags for Pi and Copilot. Missing sandboxes can be recreated on open;
  missing sessions cannot be resumed. Pending provisioning is retried.
- List current registered sandboxes (present/missing/pending); set remembered
  agent and default; open a guest shell, forward commands and native updates.
- Unit and integration tests for argument routing, migration, preference
  isolation, refusal of tracked metadata, and mock sandbox execution.

### Create and synchronize

New sandboxes are automatically provisioned. Existing sandbox associations
and sessions are preserved. Run from an existing or new project directory:

```sh
agent-sbx --agent copilot
agent-sbx new review --agent pi
agent-sbx sync
agent-sbx sync review --agent pi
agent-sbx sync --all
agent-sbx sync --all --dry-run
agent-sbx sync --agent pi --exclude skills,mcp
agent-sbx sync --agent pi --exclude plugins --exclude extensions
agent-sbx sync --agent pi --include-all
```

Exclusions are stored per sandbox, and an explicit list replaces the previous
list. `--include-all` clears that list. Exclusions never uninstall or delete
previously copied content. Opening an existing, fully provisioned sandbox
with new exclusions only saves them; use sync to apply them.

Available exclusions: `skills`, `instructions`, `settings`, `mcp`, `plugins`,
`agents`, `extensions`, `prompts`, `themes`, `hooks`, `lsp`, `local-tui`,
`claude-code`, `claude-bridge`, `rtk`, `gortex`, `gh`.

Host input defaults: `PI_CODING_AGENT_DIR` or `~/.pi/agent`, and `COPILOT_HOME`
or `~/.copilot`. Override either with `--pi-dir` or `--copilot-dir`. The
optional Pi TUI source uses `--extension`, then `AGENT_SBX_PI_TUI_DIR`, then
`G:\pi-open-tui-styled` on Windows. The Rust archiver does not require host tar.
Sync copies selected resources only. Top-level linked skill directories (with
a regular SKILL.md) and linked Markdown skill files are materialized as ordinary
archive files under their original skill name; nested and non-skill links remain
rejected. It skips known secret/session files and filters nonportable settings and MCP definitions.
Guest configuration is backed up before overlaying. The guest script restores
agent-specific tools using the original Nushell provisioning commands. The
Copilot kit may ship without Node.js or npm; provisioning installs both via
the guest's apt package manager if either is missing. Inspect
custom skills and extensions for secrets before synchronizing; the filter is
not a general-purpose secret scanner.

If an unregistered sandbox with the generated name already exists, verify its
actual workspace and agent using `sbx ls` before using `--adopt`. Adoption
provisions the existing sandbox without recreating it. If provisioning fails,
the saved association remains pending; retry `agent-sbx sync` (if the sandbox
exists) or `agent-sbx open`. Shell and exec are available to repair pending
sandboxes. Sync previews do not write metadata, start guests or install tools.

## Authentication

```sh
agent-sbx login --agent copilot --gh
agent-sbx login --agent copilot
agent-sbx login --agent copilot --device-code
agent-sbx login claude --agent pi
agent-sbx login codex --agent pi
```

Use `--sandbox LABEL` to choose another registered sandbox. Copilot `--gh`
requires an authenticated host GitHub CLI. It checks `gh auth status` first,
then pipes the current token into `sbx secret set github --sandbox NAME --force`.
The token is not printed, written to project metadata, or passed in arguments.
This replaces the scoped GitHub secret, not global credentials. The static
secret avoids the command-backed resolver issue observed on Windows; repeat
the login helper when the host token refreshes or expires. Native Copilot OAuth
may request plaintext storage in a headless guest. If a Docker-managed token
overrides native OAuth, remove that exact scoped secret before retrying native
login. Pi Claude and Codex native login remain independent.

## Removal

```sh
agent-sbx remove review --agent copilot
agent-sbx remove review --agent copilot --force
agent-sbx remove dev --agent pi --keep-registration
```

The first command uses Docker's normal confirmation. Removal destroys
sandbox-local files, session history and sandbox-scoped secrets, not the
mounted project. Docker may retain eligible kit volumes. `--force` skips the
confirmation and can delete an in-use sandbox. The association is removed only
after Docker confirms absence via its inventory. A missing sandbox's stale
association can also be removed. Removing the default selects the first
remaining label (alphabetically), or resets to `dev` if empty. The other agent,
preferences, and metadata file are preserved.

Use `--keep-registration` to delete only the sandbox, retaining its name and
exclusions so the next open recreates it. Concurrent Rust commands that write project metadata or provision/remove a
sandbox are serialized by an OS file lock in the host's
`~/.agent-sbx/locks/` directory. A competing command fails fast with a retry
message. Locks are released automatically on exit, and before attaching to
interactive sessions, so a second terminal can authenticate or sync. The empty
lock files are retained deliberately; do not delete them while commands are
running. The lock coordinates commands under the same host account, not
external `sbx` calls or the legacy Nushell wrapper. Dry-run sync is read-only
and does not acquire a lock.

## Nushell feature-parity review

All original public commands now have Rust equivalents, including session
selection, independent defaults/preferences, provisioning and exclusions,
sync, native and host-GitHub authentication, update, shell, exec, migration,
and removal. The list view reports Docker state when available (fallback:
present; pending and missing remain explicit).

Intentional differences: use the explicit `new` and `--adopt` commands/flags
rather than the old interactive adoption path; supply comma-separated exclusion
flags and `--include-all` to reset; separate native flags with `--` if they
conflict with wrapper flags. Dry runs never persist migration. Native OS links
in skill directories are materialized only under the existing safe rules.

Remaining release work: live Linux sandbox verification, further credential
filtering review, and validation of release artifacts. Credential filtering is not a comprehensive secret scanner.
Local/nonportable plugins may still require manual installation. Keep the
Nushell implementation available until the Rust release is ready.

## Next milestones before replacing the Nushell implementation

- [x] Implement create/adopt and recoverable pending provisioning.
- [x] Port configuration collection, tar staging, MCP/plugin filtering
  and guest provisioning (RTK, Gortex, Claude Bridge, Pi TUI, gh).
- [x] Restore sync exclusions, dry run and selection options.
- [ ] Verify complete provisioning and sync on live Windows/Linux sandboxes.
- [x] Port native login and scoped host gh-token authentication.
- [x] Port removal.
- [x] Verify removal and recreation against live Windows sandboxes.
- [x] Cross-process metadata locking.
- [ ] Further hardened credential filtering.
- [x] Commit Cargo.lock, enforce locked dependency resolution and document
  one-line source installation (#4).
- [x] Add PowerShell and Unix release installers (#4).
- [x] Configure release packaging for supported platforms (#4).
- [ ] Verify release build artifacts across all four targets.
- [x] Add Codex as a separate agent implementation (#3).
- [ ] Add Claude Code as a separate agent implementation (#2).

Metadata remains v2-compatible with the Nushell wrapper. The maintainer validated Pi and Copilot creation/provisioning, linked skills,
and Copilot authentication on Windows. CI runs on pushes to main and development branches; mocked tests supplement rather than replace live validation.

## Codex preview (issue #3)

The third agent uses Docker's built-in `codex` workload. New projects still
default to Pi; selecting Codex remembers that agent per project. Existing
version-2 project files acquire a default empty Codex section automatically.

Examples:

~~~sh
agent-sbx login --agent codex
agent-sbx login --agent codex --api-key
agent-sbx --agent codex
agent-sbx new review --agent codex --persist-sessions
agent-sbx resume --agent codex --session SESSION_ID
agent-sbx continue --agent codex
agent-sbx preferences --agent codex --effort high --reasoning-summary detailed --service-tier fast
agent-sbx sync --agent codex --exclude shared-skills,hooks
agent-sbx update --agent codex
~~~

Login uses Docker's host secret store (OpenAI OAuth by default, or its
interactive API-key prompt). The OpenAI secret is host-wide, not scoped to
one project; no raw token is copied by agent-sbx. Codex is launched with
Docker's normal bypass-permissions mode, including native resume commands.
A writable mounted project remains writable by the agent.

The sync source is `CODEX_HOME` (default `~/.codex`, override with
`--codex-dir`), plus native `~/.agents/skills` and shared Pi skills.
New Codex sandboxes use Docker's `--skills=off` to keep the native
skill directory writable and private to the sandbox. Older sandboxes
created with the shared mount may need removal and recreation; keep their
registration with `remove LABEL --agent codex --keep-registration`.
Sandbox-local sessions and other local state will be lost when removing.
Exclude `shared-skills` to keep only native skills. User instructions, rules,
agents, legacy prompts, and hooks are copied if present. Config TOML is
parsed on the host; only allowlisted model preferences and portable MCP
definitions are transferred. Existing guest MCP names take precedence to
protect Docker-managed entries. Guest config is backed up; TOML formatting
and comments may change during a merge. Host provider, credentials,
trust and sandbox settings aren't imported. Imported hooks require normal
Codex review/trust. Check user-authored scripts and Markdown for embedded
secrets before syncing. Plugin references and portable Git marketplaces
are restored through the native plugin CLI; local sources and unsupported
or failed installations require manual setup.

RTK, Gortex and gh use their agent-specific provisioning; Node/npm and
Python 3.11+ may be installed if missing. Personality is a deprecated
Codex compatibility setting; actual model support varies. Other preferences
not explicitly set are left to Codex.

`--persist-sessions` is opt-in on sandbox creation. It uses
`sbx/codex-sessions:1.0.0`, stores the selection in project metadata and
reuses it on recreation. Docker-managed history may be shared by persistent
sandboxes for the same workspace and can survive removal; it is not shared
with host Codex. Existing nonpersistent sandboxes cannot be retrofitted.
Use `remove LABEL --keep-registration` followed by `open` or `resume`
to recreate with the saved mixin. Review Docker's session retention before
enabling this feature. Initial live Windows provisioning and launch validation completed; live Linux and macOS verification remains pending.


## Claude Code preview (issue #2)

The fourth supported agent uses Docker's native `claude` kit. Project and
agent defaults remain independent and legacy v2 metadata still loads.

```sh
agent-sbx --agent claude
agent-sbx login --agent claude
agent-sbx login --agent claude --api-key
agent-sbx new review --agent claude --persist-sessions
agent-sbx resume --agent claude --session SESSION_ID
agent-sbx continue --agent claude
agent-sbx preferences --agent claude --model opus --effort high
agent-sbx sync --agent claude --exclude shared-skills,hooks
agent-sbx update --agent claude
```

Browser subscription login uses `claude auth login` within the selected
sandbox (or `/login` inside Claude). The API-key alternative prompts through
Docker's secret store, scoped to the registered sandbox. If a Docker Anthropic
API key is already set, remove that key before switching to subscription
billing. No host account, token, session history, or trust state is synced.
Docker supplies `--dangerously-skip-permissions` for launch; the wrapper does
not duplicate it. The agent can modify mounted workspace files.

Claude sync reads `~/.claude` and the user MCP/config file `~/.claude.json`.
Set `CLAUDE_CONFIG_DIR` or pass `--claude-dir` to use a different directory
(with its own `.claude.json`). Sync includes CLAUDE.md, native skills, agents,
commands, rules, hook files, selected settings and portable command-hook
definitions. Shared Pi skills are included by default, with Claude's own files
taking precedence. Exclude categories using `--exclude`, including
`commands`, `shared-skills`, `hooks`, `mcp` and `plugins`.
Settings are allowlisted; permissions, credential/env settings and host-local
MCP paths are not transferred. Existing guest MCP definitions win on collision.
Review synced hooks and scripts for Linux compatibility; the filter is not
a general secret scanner or a guarantee that a script is portable.
Public GitHub/HTTPS plugin marketplaces and enabled plugin references are
restored using the native CLI; local, pinned and unsupported sources are skipped.
Plugin failures are reported and can be retried in Claude after authentication.
Gortex/RTK hooks and plugin references are not imported; native setup runs
`rtk init --global --agent claude --auto-patch` and
`gortex install --agents=claude-code`. Node/npm and GitHub CLI are provisioned as needed.
As with other agents, excludes prevent future sync/provisioning but do not
delete already-installed resources.

New Claude sandboxes disable Docker's shared skills mount so per-sandbox
configuration remains writable. `--persist-sessions` is creation-only
and uses `sbx/claude-sessions:1.0.0`. Docker-managed persistent history can
survive sandbox deletion and be shared by persistent sandboxes for that
workspace. It does not import host Claude sessions. Use
`remove LABEL --agent claude --keep-registration` to preserve a mapping
when recreating; sandbox-local sessions and authentication may be lost.

Live Windows testing is pending, as is live Linux/macOS sandbox testing.
