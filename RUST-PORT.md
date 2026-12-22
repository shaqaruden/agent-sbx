# Rust port (work in progress)

Tracking [#1](https://github.com/shaqaruden/agent-sbx/issues/1). The existing
Nushell implementation remains the supported production wrapper. The Rust
binary is a preview, not a drop-in replacement yet.

## Build and try

Install a current stable Rust toolchain and ensure Git and Docker Sandboxes
(`sbx`) are on PATH. From the repository:

```sh
cargo test
cargo build
cargo run -- --help
```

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

## Scope of this first milestone

- Typed version-1 to version-2 migration and independent per-agent preferences.
- Existing project discovery from subdirectories and metadata safeguards:
  reject tracked or linked metadata, refuse moved workspaces, keep legacy
  backup, preserve unknown v2 fields and atomically replace the metadata file.
- Reopen registered, provisioned sandboxes, with native model, effort and
  session flags for Pi and Copilot. Missing or pending sandboxes fail closed.
- List current registered sandboxes (present/missing/pending); set remembered
  agent and default; open a guest shell, forward commands and native updates.
- Unit and integration tests for argument routing, migration, preference
  isolation, refusal of tracked metadata, and mock sandbox execution.

The Rust binary **does not provision, adopt, remove or synchronize sandboxes
yet**; it explicitly rejects those commands. Browser/GitHub login helpers
have not been ported. Keep using the Nushell wrapper for these operations
(in particular to create/sync a sandbox before using the preview).

## Next milestones before replacing the Nushell implementation

- [ ] Implement create/adopt and recoverable pending provisioning, removal
  and cross-process metadata locking.
- [ ] Port safe configuration collection, tar staging, MCP/plugin filtering
  and the guest provisioning script (RTK, Gortex, Claude Bridge, Pi TUI, gh).
- [ ] Port native login and scoped host gh-token authentication.
- [ ] Restore all sync exclusions, dry run and selection options; confirm
  fidelity with real local Docker Sandboxes on Windows and Linux.
- [ ] Build/test on the supported platforms, pin dependencies with Cargo.lock,
  package binaries and document one-line installation (#4).
- [ ] Add Claude Code and Codex as separate agent implementations (#2, #3)
  after the core design settles.

Metadata remains v2-compatible with the Nushell wrapper. Do not run both
wrappers concurrently against the same project: cross-process locking is a
future milestone. No live Docker Sandboxes or Rust compiler was available in
the initial authoring environment; CI is intended to catch build/runtime
issues in the preview before it is merged.
