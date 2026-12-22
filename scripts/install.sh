#!/bin/sh
# Install a published agent-sbx binary using authenticated GitHub CLI.
set -eu
repo=shaqaruden/agent-sbx
version=${1:-}
case "$(uname -s):$(uname -m)" in
    Linux:x86_64) target=x86_64-unknown-linux-gnu ;;
    Linux:aarch64|Linux:arm64) target=aarch64-unknown-linux-gnu ;;
    Darwin:arm64) target=aarch64-apple-darwin ;;
    *) echo "Unsupported host platform. See the repository build instructions." >&2; exit 1 ;;
esac
command -v gh >/dev/null 2>&1 || { echo "Install and authenticate GitHub CLI (gh) first." >&2; exit 1; }
if [ -z "$version" ]; then
    version=$(gh release view --repo "$repo" --json tagName --jq .tagName)
fi
case "$version" in v[0-9]*) ;; *) echo "Expected a version tag (vX.Y.Z)." >&2; exit 1 ;; esac
archive="agent-sbx-$target.tar.gz"
destination=${AGENT_SBX_INSTALL_DIR:-"$HOME/.local/bin"}
tmp=$(mktemp -d)
staging=
trap 'rm -rf "$tmp"; if [ -n "$staging" ]; then rm -f "$staging"; fi' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
gh release download "$version" --repo "$repo" --dir "$tmp" --pattern "$archive" --pattern "$archive.sha256"
(
    cd "$tmp"
    # Check this archive only, not arbitrary filenames in the checksum file.
    expected=$(awk -v name="$archive" 'NF == 2 && $2 == name { print $1 }' "$archive.sha256")
    if [ "$(uname -s)" = Darwin ]; then
        actual=$(shasum -a 256 "$archive" | awk '{ print $1 }')
    else
        actual=$(sha256sum "$archive" | awk '{ print $1 }')
    fi
    [ "$expected" = "$actual" ] || { echo "Checksum verification failed." >&2; exit 1; }
    tar -xOf "$archive" agent-sbx > agent-sbx
    chmod 755 agent-sbx
    [ "$(./agent-sbx --version)" = "agent-sbx ${version#v}" ] || { echo "Version verification failed." >&2; exit 1; }
)
mkdir -p "$destination"
staging=$(mktemp "$destination/.agent-sbx.XXXXXX")
install -m 755 "$tmp/agent-sbx" "$staging"
mv -f "$staging" "$destination/agent-sbx"
staging=
echo "Installed agent-sbx ${version#v} to $destination/agent-sbx"
case ":${PATH:-}:" in
    *":$destination:"*) ;;
    *) echo "Add $destination to PATH in your shell configuration." ;;
esac
