# WinGet distribution

Proposed package identifier: `shaqaruden.AgentSbx`.

The versioned manifests in this directory are prepared for submission to
[microsoft/winget-pkgs](https://github.com/microsoft/winget-pkgs). Each points
to an immutable, version-specific Windows release asset with its SHA-256 hash.
The package exposes the portable `agent-sbx` command, requires Windows 11 x64,
and declares Docker Sandboxes and Git as dependencies. Those dependencies may
require elevated installation even though agent-sbx itself is portable.

## First submission (maintainer, Windows)

From the repository root:

```powershell
winget install --id Microsoft.WingetCreate --exact
winget validate --manifest ./packaging/winget/0.3.2
wingetcreate submit ./packaging/winget/0.3.2
```

If a first-submission PR is already open, coordinate the version change in that
PR rather than opening a duplicate submission. WingetCreate prompts for GitHub authentication if needed. Do not put tokens
in the manifests or command-line arguments. Microsoft may request a CLA
and will run automated schema, security and installation validation on the PR.

Once Microsoft has accepted and indexed the package, users can install it with
`winget install --id shaqaruden.AgentSbx --exact`. Until then, use the
[release installers](../../README.md#install).

For future releases, after the first package is accepted, use
`wingetcreate update shaqaruden.AgentSbx --version VERSION --urls WINDOWS_ZIP_URL --submit`
or prepare updated manifests and submit them. Confirm the exact release asset,
hash, license and architecture before submitting each version.

The initial v0.1.1 upstream PR was closed without merging. Windows releases from v0.3.1 onward include an Authenticode-signed and timestamped executable.
The v0.3.2 manifests use the published release asset SHA-256 digest; run native
WinGet validation and installation testing on Windows before submitting.
