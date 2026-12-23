#!/usr/bin/env bash
# Regression: a native Copilot kit does not necessarily ship Node/npm.
set -eu
repo=$(cd "$(dirname "$0")/.." && pwd)
node=$(command -v node)
box=$(mktemp -d)
trap 'rm -rf "$box"' EXIT
export HOME="$box/home" MOCK_BIN="$box/bin" MOCK_NODE="$node" MOCK_LOG="$box/log"
mkdir -p "$MOCK_BIN" "$HOME/.local/bin" "$box/stage"
for cmd in bash sh mkdir dirname mktemp cp grep tar ln rm; do
  ln -s "$(command -v "$cmd")" "$MOCK_BIN/$cmd"
done
cat > "$MOCK_BIN/apt-get" <<'SH'
#!/bin/bash
exit 1 # apt-get must be invoked via sudo
SH
cat > "$MOCK_BIN/sudo" <<'SH'
#!/bin/bash
set -eu
echo "$*" >> "$MOCK_LOG"
case "$*" in
  "-n apt-get update")
    if [ "${MOCK_APT_MODE:-}" = error ]; then
      echo "E: Could not resolve host" >&2
      exit 100
    fi
    if [ "${MOCK_APT_MODE:-}" = permanent ] || [ ! -f "$MOCK_BIN/update-attempted" ]; then
      : > "$MOCK_BIN/update-attempted"
      echo "E: Could not get lock /var/lib/apt/lists/lock. It is held by process 474 (apt-get)" >&2
      exit 100
    fi
    ;;
  "-n apt-get install -y nodejs npm")
    if [ ! -f "$MOCK_BIN/install-attempted" ]; then
      : > "$MOCK_BIN/install-attempted"
      echo "E: Could not get lock /var/lib/dpkg/lock-frontend - open (11: Resource temporarily unavailable)" >&2
      exit 100
    fi
    ln -s "$MOCK_NODE" "$MOCK_BIN/node"
    printf '#!/bin/bash\nexit 1\n' > "$MOCK_BIN/npm"
    /bin/chmod +x "$MOCK_BIN/npm"
    ;;
  *) exit 1 ;;
esac
SH
cat > "$MOCK_BIN/sleep" <<'SH'
#!/bin/bash
echo "sleep $*" >> "$MOCK_LOG"
SH
cat > "$MOCK_BIN/copilot" <<'SH'
#!/bin/bash
echo "copilot $*" >> "$MOCK_LOG"
SH
cat > "$MOCK_BIN/gh" <<'SH'
#!/bin/bash
exit 0
SH
cat > "$MOCK_BIN/gortex" <<'SH'
#!/bin/bash
case "$*" in
  version) echo "gortex 0.61.2";;
  "install --agents=copilot-cli") echo "gortex installed" >> "$MOCK_LOG";;
  *) exit 1 ;;
esac
SH
cat > "$MOCK_BIN/curl" <<'SH'
#!/bin/bash
# Simulate the RTK installer download, not the network.
set -eu
while [ "$1" != -o ]; do shift; done
cat_script='#!/bin/sh
printf "#!/bin/sh\necho rtk \\\"\$@\\\"\n" > "$RTK_INSTALL_DIR/rtk"
/bin/chmod +x "$RTK_INSTALL_DIR/rtk"'
printf '%s\n' "$cat_script" > "$2"
SH
chmod +x "$MOCK_BIN"/{apt-get,sudo,sleep,copilot,gh,gortex,curl}
cat > "$box/stage/plan.json" <<'JSON'
{"prefs":{"theme":"test"},"packages":[],"plugins":["example/plugin"],"mcp":{"mcpServers":{"demo":{"type":"local","command":"npx","args":["example"]}}},"exclude":[]}
JSON
(
  export PATH="$MOCK_BIN:$HOME/.local/bin"
  unset COPILOT_HOME PI_CODING_AGENT_DIR
  ! command -v node
  ! command -v npm
  bash "$repo/src/provision_guest.sh" "$box/stage" copilot
  bash "$repo/src/provision_guest.sh" "$box/stage" copilot
)
test "$(grep -c 'apt-get install -y nodejs npm' "$MOCK_LOG")" -eq 2
test "$(grep -c 'apt-get update' "$MOCK_LOG")" -eq 2
test "$(grep -c 'sleep 5' "$MOCK_LOG")" -eq 2
test "$(grep -c 'copilot plugin install example/plugin' "$MOCK_LOG")" -eq 2
test "$(grep -c 'gortex installed' "$MOCK_LOG")" -eq 2
test -x "$HOME/.local/bin/rtk"
"$node" -e 'const assert=require("node:assert/strict"), fs=require("node:fs"); const home=process.env.HOME+"/.copilot/"; assert.equal(JSON.parse(fs.readFileSync(home+"settings.json")).theme,"test"); assert.equal(JSON.parse(fs.readFileSync(home+"mcp-config.json")).mcpServers.demo.command,"npx");'
echo "Copilot guest bootstrap and retry passed"


# An unrelated APT failure must not be retried; persistent lock contention
# must stop after the configured retry budget.
rm "$MOCK_BIN/node" "$MOCK_BIN/npm"
for mode in error permanent; do
  : > "$MOCK_LOG"
  if (
    export PATH="$MOCK_BIN:$HOME/.local/bin" MOCK_APT_MODE="$mode"
    unset COPILOT_HOME PI_CODING_AGENT_DIR
    bash "$repo/src/provision_guest.sh" "$box/stage" copilot
  ) > "$box/failure" 2>&1; then
    echo "Unexpected successful provisioning: $mode" >&2
    exit 1
  fi
  if [ "$mode" = error ]; then
    test "$(grep -c 'apt-get update' "$MOCK_LOG")" -eq 1
    ! grep -q 'sleep 5' "$MOCK_LOG"
  else
    test "$(grep -c 'apt-get update' "$MOCK_LOG")" -eq 25
    test "$(grep -c 'sleep 5' "$MOCK_LOG")" -eq 24
    grep -q 'APT is still busy' "$box/failure"
  fi
done
echo "APT contention retry budget and unrelated error handling passed"
