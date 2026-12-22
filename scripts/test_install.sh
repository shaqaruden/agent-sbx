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
cat > "$tmp/mock/curl" <<'MOCK'
#!/bin/sh
set -eu
url=
destination=
while [ "$#" -gt 0 ]; do
    case "$1" in
        -o) destination=$2; shift ;;
        -w) shift ;;
        https://*) url=$1 ;;
    esac
    shift
done
if [ "$url" = "https://github.com/shaqaruden/agent-sbx/releases/latest" ]; then
    printf 'https://github.com/shaqaruden/agent-sbx/releases/tag/v%s' "$MOCK_VERSION"
    exit 0
fi
asset=${url##*/}
[ "$url" = "https://github.com/shaqaruden/agent-sbx/releases/download/v$MOCK_VERSION/$asset" ]
case "$asset" in
    "agent-sbx-$MOCK_TARGET.tar.gz"|"agent-sbx-$MOCK_TARGET.tar.gz.sha256") ;;
    *) exit 1 ;;
esac
cp "$MOCK_DIST/$asset" "$destination"
if [ "${MOCK_BAD_CHECKSUM:-}" = 1 ] && [ "$asset" = "agent-sbx-$MOCK_TARGET.tar.gz" ]; then echo bad >> "$destination"; fi
MOCK
chmod +x "$tmp/mock/curl"
sh scripts/install.sh
test "$("$AGENT_SBX_INSTALL_DIR/agent-sbx" --version)" = "agent-sbx $MOCK_VERSION"
sh scripts/install.sh "v$MOCK_VERSION"
if MOCK_BAD_CHECKSUM=1 sh scripts/install.sh; then
    echo "Installer accepted corrupt archive" >&2
    exit 1
fi
test "$("$AGENT_SBX_INSTALL_DIR/agent-sbx" --version)" = "agent-sbx $MOCK_VERSION"
