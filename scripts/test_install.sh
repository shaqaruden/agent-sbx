#!/usr/bin/env bash
set -euo pipefail
target=$1
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export MOCK_DIST="$PWD/dist"
export MOCK_TARGET="$target"
export AGENT_SBX_INSTALL_DIR="$tmp/bin"
export MOCK_VERSION
MOCK_VERSION=$(tar -xOf "dist/agent-sbx-$target.tar.gz" agent-sbx > "$tmp/agent-sbx"; chmod +x "$tmp/agent-sbx"; "$tmp/agent-sbx" --version | cut -d ' ' -f 2)
export PATH="$tmp/mock:$PATH"
mkdir -p "$tmp/mock"
cat > "$tmp/mock/gh" <<'MOCK'
#!/bin/sh
set -eu
if [ "$2" = view ]; then printf 'v%s\n' "$MOCK_VERSION"; exit; fi
while [ "$#" -gt 0 ]; do
    case "$1" in --dir) dest=$2; shift ;; esac
    shift
done
cp "$MOCK_DIST/agent-sbx-$MOCK_TARGET.tar.gz" "$dest/"
cp "$MOCK_DIST/agent-sbx-$MOCK_TARGET.tar.gz.sha256" "$dest/"
if [ "${MOCK_BAD_CHECKSUM:-}" = 1 ]; then echo bad >> "$dest/agent-sbx-$MOCK_TARGET.tar.gz"; fi
MOCK
chmod +x "$tmp/mock/gh"
sh scripts/install.sh
test "$("$AGENT_SBX_INSTALL_DIR/agent-sbx" --version)" = "agent-sbx $MOCK_VERSION"
sh scripts/install.sh "v$MOCK_VERSION"
if MOCK_BAD_CHECKSUM=1 sh scripts/install.sh; then
    echo "Installer accepted corrupt archive" >&2
    exit 1
fi
test "$("$AGENT_SBX_INSTALL_DIR/agent-sbx" --version)" = "agent-sbx $MOCK_VERSION"
