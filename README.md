# agent-sbx

Run Pi, GitHub Copilot, OpenAI Codex and Claude Code in Docker Sandboxes with one
shell-independent CLI. Create and reopen sandboxes, sync your local agent
configuration, authenticate, resume sessions and update the agent.

## 1. Prerequisites

- Install [Docker Sandboxes](https://docs.docker.com/get-docker/sandboxes/)
  and Git. Ensure `sbx` and `git` are on PATH.
- Sign in to Docker: `sbx login`.
- Have a subscription or API credentials for the agent you want to use.

## 2. Install agent-sbx

No repository clone, Rust, Cargo, Nushell or build tools are required.
These commands install the latest published prebuilt binary and verify its
SHA-256 checksum. Re-run the same command to update.

> Claude Code support is in the v0.3.0 preview branch until released. See
> [preview details](RUST-PORT.md#claude-code-preview-issue-2).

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

Verify the installation:

```sh
agent-sbx --version
agent-sbx --help
```

## 3. Set up your agent

Run the commands from your project directory. The first launch creates and
provisions a sandbox, synchronizing available host skills and portable
configuration and installing RTK, Gortex and GitHub CLI where applicable.
Exit the agent before running the login helper from your host shell.

### Pi Agent

1. Create the sandbox:

   ```sh
   agent-sbx --agent pi
   ```

2. Authenticate with your preferred subscription provider (choose one):

   ```sh
   agent-sbx login claude --agent pi
   agent-sbx login codex --agent pi
   ```

   For Claude subscriptions, the sandbox provisions Claude Code and the
   Pi Claude Bridge extension. Select the bridge provider in Pi if necessary.

3. Reopen Pi and select a model:

   ```sh
   agent-sbx --agent pi
   ```

### GitHub Copilot

1. Create the sandbox:

   ```sh
   agent-sbx --agent copilot
   ```

2. Authenticate using browser sign-in:

   ```sh
   agent-sbx login --agent copilot
   ```

   Alternatively, if you already have an authenticated GitHub CLI on the host:

   ```sh
   agent-sbx login --agent copilot --gh
   ```

   The helper checks host authentication and stores the token in Docker's
   sandbox-scoped secret store. Repeat when the token expires or changes.

3. Reopen Copilot:

   ```sh
   agent-sbx --agent copilot
   ```

### OpenAI Codex

1. Sign in using Docker's browser authentication:

   ```sh
   agent-sbx login --agent codex
   ```

   For API-key authentication, use `agent-sbx login --agent codex --api-key`
   instead. Docker manages these credentials across local Codex sandboxes.

2. Create and open the sandbox:

   ```sh
   agent-sbx --agent codex
   ```

3. Optionally, create another sandbox with persistent conversations:

   ```sh
   agent-sbx new review --agent codex --persist-sessions
   ```

### Claude Code (preview)

1. Create the sandbox:

   ```sh
   agent-sbx --agent claude
   ```

2. Sign in with your Claude subscription using `/login` inside Claude, or
   exit the agent and run:

   ```sh
   agent-sbx login --agent claude
   ```

   For an Anthropic API key instead, use
   `agent-sbx login --agent claude --api-key`.

3. Reopen Claude Code:

   ```sh
   agent-sbx --agent claude
   ```

   To create another sandbox with persistent conversations:

   ```sh
   agent-sbx new review --agent claude --persist-sessions
   ```

## Everyday commands

Pi is the default agent for a new project. After the first launch, the project
remembers the last selected agent and each agent's own default sandbox and
preferences in `.sandbox.json`.

| Command | Action |
| --- | --- |
| `agent-sbx` | Open the remembered agent and sandbox |
| `agent-sbx list` | List the project's sandboxes |
| `agent-sbx new review` | Create another sandbox for the selected agent |
| `agent-sbx default review` | Select a different default sandbox |
| `agent-sbx resume` | Open the session picker |
| `agent-sbx resume --session SESSION_ID` | Resume a specific session |
| `agent-sbx continue` | Continue the most recent session |
| `agent-sbx sync --dry-run` | Preview synchronization |
| `agent-sbx sync` | Sync the selected sandbox |
| `agent-sbx sync --all` | Sync all registered project sandboxes |
| `agent-sbx update` | Run the agent's native updater |
| `agent-sbx shell` | Open a shell inside the sandbox |
| `agent-sbx remove review` | Delete a sandbox and unregister it |

Add `--agent pi\|copilot\|codex\|claude` to target a specific agent. For more
commands and agent-specific flags, use `agent-sbx --help` or
`agent-sbx COMMAND --help`.

### Customize synchronization

```sh
agent-sbx preferences --model opus --effort high
agent-sbx sync --exclude shared-skills,hooks
agent-sbx sync --include-all
agent-sbx update --agent pi -- --all
```

Exclusions are remembered per sandbox; they prevent future synchronization but
do not uninstall previously provisioned resources. Host tokens and session
state are not copied. Review imported hooks/scripts for guest compatibility.
Docker's native permission-bypass defaults are retained: agents can modify the
mounted project files. Persistent sessions for Codex and Claude are optional
and must be enabled at creation.

## Migrating from the Nushell wrapper

Remove any old `agent-sbx` aliases so the installed executable is used.
Legacy `.pi-sandbox.json` metadata is migrated automatically to
`.sandbox.json`; the original is retained. Existing registered sandboxes and
their sessions are preserved. Do not run both wrappers against the same
project concurrently.

For advanced configuration and known limitations, see [Rust preview](RUST-PORT.md).
The [legacy Nushell documentation](NUSHELL.md) remains available until the
replacement is validated.

## License

[MIT](LICENSE)
