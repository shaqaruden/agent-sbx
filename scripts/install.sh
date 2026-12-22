#!/bin/sh
# Install a published agent-sbx binary over HTTPS.
set -eu
repo=shaqaruden/agent-sbx
version=${1:-}
case "$(uname -s):$(uname -m)" in
    Linux:x86_64) target=x86_64-unknown-linux-gnu ;;
    Linux:aarch64|Linux:arm64) target=aarch64-unknown-linux-gnu ;;
    Darwin:arm64) target=aarch64-apple-darwin ;;
    *) echo "Unsupported host platform. See the repository build instructions." >&2; exit 1 ;;
esac
command -v curl >/dev/null 2>&1 || { echo "Install curl first." >&2; exit 1; }
if [ -z "$version" ]; then
    # Resolve once so archive and checksum always come from the same release.
    release_url=$(curl -fsSL -o /dev/null -w '%{url_effective}' "https://github.com/$repo/releases/latest")
    case "$release_url" in
        "https://github.com/$repo/releases/tag/"*) version=${release_url##*/} ;;
        *) echo "No published release found." >&2; exit 1 ;;
    esac
fi
case "$version" in
    v[0-9]*) case "$version" in *[!a-zA-Z0-9.+-]*) echo "Invalid version tag." >&2; exit 1 ;; esac ;;
    *) echo "Expected a version tag (vX.Y.Z)." >&2; exit 1 ;;
esac
archive="agent-sbx-$target.tar.gz"
destination=${AGENT_SBX_INSTALL_DIR:-"$HOME/.local/bin"}
tmp=$(mktemp -d)
staging=
trap 'rm -rf "$tmp"; if [ -n "$staging" ]; then rm -f "$staging"; fi' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
base="https://github.com/$repo/releases/download/$version"
curl -fsSL "$base/$archive" -o "$tmp/$archive"
curl -fsSL "$base/$archive.sha256" -o "$tmp/$archive.sha256"
(
    cd "$tmp"
    # Check this archive only, not arbitrary filenames in the checksum file.
    expected=$(awk -v name="$archive" 'NF == 2 && $2 == name && length($1) == 64 && $1 ~ /^[0-9a-fA-F]+$/ { print tolower($1) }' "$archive.sha256")
    if [ "$(uname -s)" = Darwin ]; then
        actual=$(shasum -a 256 "$archive" | awk '{ print $1 }')
    else
        actual=$(sha256sum "$archive" | awk '{ print $1 }')
    fi
    [ -n "$expected" ] && [ "$expected" = "$actual" ] || { echo "Checksum verification failed." >&2; exit 1; }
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
