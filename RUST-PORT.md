# Rust port (work in progress)

Tracking [#1](https://github.com/shaqaruden/agent-sbx/issues/1). The existing
Nushell implementation remains the supported production wrapper. The Rust
binary is a preview, not a drop-in replacement yet.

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
four builds and archive smoke tests pass. No release is published automatically.
Binaries are not code-signed.

### One-line release installers

After a release is published, you can install or update without Rust. The
installers require GitHub CLI (`gh`), use the latest published release unless
a version is supplied, select the host architecture, verify the SHA-256
checksum and binary version, and replace the executable only after validation.
The PowerShell installer defaults to `~/.bin`; the Unix installer defaults to
`~/.local/bin`. They do not edit shell configuration or require admin rights.

From a repository checkout, after the first release is published:

```powershell
pwsh -NoProfile -File scripts/install.ps1
```

```sh
sh scripts/install.sh
```

To install without cloning, download the installer from an explicit release
tag, inspect it if desired, and run it. Example commands below use v0.1.0 as
an example tag, not an assertion that it is already published:

```powershell
$installer = Join-Path ([IO.Path]::GetTempPath()) ("agent-sbx-" + [guid]::NewGuid() + ".ps1"); gh api "repos/shaqaruden/agent-sbx/contents/scripts/install.ps1?ref=v0.1.0" -H "Accept: application/vnd.github.raw+json" | Set-Content -Encoding utf8 $installer; if ($LASTEXITCODE -eq 0) { pwsh -NoProfile -File $installer -Version v0.1.0 }
```

```sh
installer=$(mktemp) && gh api 'repos/shaqaruden/agent-sbx/contents/scripts/install.sh?ref=v0.1.0' -H 'Accept: application/vnd.github.raw+json' > "$installer" && sh "$installer" v0.1.0
```

Alternatively download and verify the matching archive from
[Releases](https://github.com/shaqaruden/agent-sbx/releases) manually, then
extract the executable into a directory on PATH.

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
- [ ] Add Claude Code and Codex as separate agent implementations (#2, #3)
  after the core design settles.

Metadata remains v2-compatible with the Nushell wrapper. The maintainer validated Pi and Copilot creation/provisioning, linked skills,
and Copilot authentication on Windows. CI runs on pushes to the WIP branch
and on PRs; mocked tests supplement rather than replace live validation.
