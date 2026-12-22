# agent-sbx

Manage Docker Sandboxes for Pi, GitHub Copilot and Codex from any shell. Create, resume,
sync, authenticate, and update agents using a single CLI.

## Install

No repository clone, build tools, Rust, Cargo, Nushell, or GitHub login needed.
The commands download the installer from the latest published release, select
the correct prebuilt binary for your platform, check its SHA-256 checksum and
version, and install it for the current user. Re-run the same command to update.

> The Rust CLI is currently in preview. See [Rust preview](RUST-PORT.md) for
> tested features and known limitations; the [legacy Nushell wrapper](NUSHELL.md)
> remains available.

### Windows 11 (x64)

Copy into Windows PowerShell 5.1 or PowerShell 7:

```powershell
$p = [IO.Path]::GetTempFileName(); try { Invoke-WebRequest -UseBasicParsing 'https://github.com/shaqaruden/agent-sbx/releases/latest/download/install.ps1' -OutFile $p -ErrorAction Stop; & ([scriptblock]::Create((Get-Content -Raw -LiteralPath $p))) } finally { Remove-Item -LiteralPath $p -Force }
```

Installs `agent-sbx.exe` to `~/.bin` and adds it to the user and current
PowerShell PATH if needed. Restart other terminals to pick up the new PATH.

### Linux (Ubuntu 24.04+, x64/ARM64) and macOS (14+, Apple silicon)

Copy into a POSIX shell (Bash, Zsh, or sh; requires curl):

```sh
( p=$(mktemp) && trap 'rm -f "$p"' EXIT && curl -fsSL https://github.com/shaqaruden/agent-sbx/releases/latest/download/install.sh -o "$p" && sh "$p" )
```

Installs to `~/.local/bin` (override with `AGENT_SBX_INSTALL_DIR`). If the
directory is not already on PATH, add it to your shell's PATH configuration.

You can inspect the installer source in [scripts/](scripts/) or download an
archive and its checksum manually from [Releases](https://github.com/shaqaruden/agent-sbx/releases).
The checksum detects corruption; the binaries are not code-signed.

### Verify and get started

Install [Docker Sandboxes](https://docs.docker.com/get-docker/sandboxes/) and
Git on the host, and ensure both are on PATH. Sign in to Docker with
`sbx login`. Then from your project directory:

```sh
agent-sbx --version
agent-sbx --help
agent-sbx --agent pi
agent-sbx --agent copilot
agent-sbx --agent codex
```

Pi is the default for a new project; subsequent launches remember the selected
agent. Each agent has independent defaults, sandboxes and preferences.

## Everyday use

```sh
agent-sbx
agent-sbx list
agent-sbx new review --agent copilot
agent-sbx resume --session SESSION_ID
agent-sbx continue
agent-sbx sync --all --dry-run
agent-sbx sync --all
agent-sbx login --agent copilot
agent-sbx login --agent copilot --gh
agent-sbx login claude --agent pi
agent-sbx login codex --agent pi
agent-sbx update --agent pi -- --all
agent-sbx shell
agent-sbx remove review --agent copilot
```

Codex support (v0.2.0): use `agent-sbx login --agent codex` for Docker-managed browser authentication, or add `--api-key`. See [Codex preview](RUST-PORT.md#codex-preview-issue-3) for preferences, sync and persistent sessions.

Host GitHub CLI is optional: it is needed only for Copilot's `--gh`
authentication helper, not installation or native browser login.

## Existing Nushell users

Remove old `agent-sbx` aliases so your shell uses the new executable.
Project metadata is migrated automatically from `.pi-sandbox.json` if needed;
the original is retained. Existing registered sandboxes and sessions are kept.
Do not use both wrappers concurrently on the same project.

See [Rust preview](RUST-PORT.md) for detailed configuration, provisioning,
exclusions, authentication, session flags, limitations and contributor build
instructions. The [legacy Nushell documentation](NUSHELL.md) remains available
during the migration.

## License

[MIT](LICENSE)
