set -eu
src=$1
kind=$2
if [ "$kind" = pi ]; then
  dest=${PI_CODING_AGENT_DIR:-$HOME/.pi/agent}
elif [ "$kind" = copilot ]; then
  dest=${COPILOT_HOME:-$HOME/.copilot}
elif [ "$kind" = codex ]; then
  dest=${CODEX_HOME:-$HOME/.codex}
elif [ "$kind" = claude ]; then
  dest=${CLAUDE_CONFIG_DIR:-$HOME/.claude}
else
  echo "Unsupported agent: $kind" >&2
  exit 1
fi
# A freshly booted sandbox may still be running its own apt-get.
# Retry only lock contention, never delete locks or kill package managers.
# apt-get update has its own lists lock, which DPkg::Lock::Timeout doesn't cover.
apt_retry() {
  local output attempt=1
  while :; do
    if output=$(LC_ALL=C sudo -n apt-get "$@" 2>&1); then
      printf '%s\n' "$output"
      return 0
    fi
    printf '%s\n' "$output" >&2
    case "$output" in
      *lock*) ;;
      *) return 1 ;;
    esac
    case "$output" in
      *"held by process"*|*"Resource temporarily unavailable"*|*"another process using it"*|*"another process is using it"*) ;;
      *) return 1 ;;
    esac
    if [ "$attempt" -ge 25 ]; then
      echo "APT is still busy after 120 seconds of retries; retry sync when the package manager is idle." >&2
      return 1
    fi
    echo "APT is busy; retrying in 5 seconds ($attempt/24)..." >&2
    sleep 5
    attempt=$((attempt + 1))
  done
}
apt_install() {
  apt_retry update && apt_retry install -y "$@"
}
# Copilot ships as a standalone binary; its kit may have neither Node nor npm.
# Provisioning uses Node for JSON and npm is useful for npx-based MCP servers.
# Bootstrap before touching configuration so failures are safe to retry.
if ! command -v node >/dev/null || ! command -v npm >/dev/null; then
  if [ "$kind" = pi ]; then
    echo "The Pi kit must provide Node.js and npm; repair its runtime and retry sync." >&2
    exit 1
  fi
  echo "Installing Node.js and npm for guest provisioning..."
  if ! command -v apt-get >/dev/null || ! command -v sudo >/dev/null ||
     ! apt_install nodejs npm; then
    echo "Unable to install Node.js and npm. Install them inside this sandbox and retry sync." >&2
    exit 1
  fi
fi
if ! command -v node >/dev/null || ! command -v npm >/dev/null; then
  echo "Node.js or npm is still missing from the sandbox PATH." >&2
  exit 1
fi
if [ "$kind" = codex ] && ! python3 -c 'import tomllib' >/dev/null 2>&1; then
  if ! (apt_install python3 && python3 -c 'import tomllib'); then
    echo "Codex provisioning requires Python 3.11+ for TOML merging." >&2; exit 1
  fi
fi
mkdir -p "$dest"
cd "$dest"
skip() { node -e 'process.exit(JSON.parse(require("fs").readFileSync(process.argv[1])).exclude.includes(process.argv[2])?0:1)' "$src/plan.json" "$1"; }
# Test the actual mount with a temporary file: permission bits alone
# cannot detect Docker's read-only mount. Gortex also writes this path.
if [ "$kind" = codex ] && { [ -f "$src/shared.tar" ] || [ -f "$src/global-skills.tar" ] || ! skip gortex; }; then
  if ! mkdir -p "$HOME/.agents/skills" 2>/dev/null ||
     ! skill_probe=$(mktemp "$HOME/.agents/skills/.agent-sbx-write-test.XXXXXXXX" 2>/dev/null); then
    echo "Codex skills directory is not writable. Recreate this sandbox with --skills=off (agent-sbx remove LABEL --agent codex --keep-registration, then agent-sbx open --agent codex LABEL)." >&2
    exit 1
  fi
  rm -f -- "$skill_probe"
fi
if [ "$kind" = claude ] && { [ -f "$src/shared.tar" ] || [ -f "$src/global-skills.tar" ] || ! skip skills || ! skip gortex; }; then
  if ! mkdir -p "$dest/skills" 2>/dev/null ||
     ! skill_probe=$(mktemp "$dest/skills/.agent-sbx-write-test.XXXXXXXX" 2>/dev/null); then
    echo "Claude skills directory is not writable. Recreate with agent-sbx remove LABEL --agent claude --keep-registration, then agent-sbx open --agent claude LABEL." >&2
    exit 1
  fi
  rm -f -- "$skill_probe"
fi
backup=$(mktemp -d "$HOME/agent-sync-backup.XXXXXXXX")
echo "Configuration backup: $backup"
for item in CLAUDE.md RTK.md commands config.toml hooks.json rules AGENTS.override.md settings.json mcp.json mcp-config.json lsp-config.json AGENTS.md copilot-instructions.md instructions skills extensions prompts themes hooks agents hide-providers.json local/pi-open-tui-styled; do
  if [ -e "$item" ]; then
    mkdir -p "$backup/$(dirname "$item")"
    cp -a "$item" "$backup/$item"
  fi
done
unpack() {
  if tar -tvf "$1" | grep -Eq "^[lh]"; then echo "Linked files found. Use real files instead." >&2; exit 1; fi
  tar -xf "$1" -C "$2" --no-same-owner
}
if [ "$kind" = codex ]; then
  if [ -f "$src/shared.tar" ] || [ -f "$src/global-skills.tar" ]; then
    mkdir -p "$HOME/.agents"
    if [ -e "$HOME/.agents/skills" ]; then cp -a "$HOME/.agents/skills" "$backup/agents-skills"; fi
    if [ -f "$src/shared.tar" ]; then unpack "$src/shared.tar" "$HOME/.agents"; fi
    if [ -f "$src/global-skills.tar" ]; then unpack "$src/global-skills.tar" "$HOME/.agents"; fi
  fi
else
  if [ -f "$src/shared.tar" ]; then unpack "$src/shared.tar" .; fi
  if [ -f "$src/global-skills.tar" ]; then unpack "$src/global-skills.tar" .; fi
fi
if [ -f "$src/agent.tar" ]; then unpack "$src/agent.tar" .; fi
if [ -f "$src/shared-instructions.md" ]; then
  mkdir -p instructions
  cp "$src/shared-instructions.md" instructions/shared-pi.instructions.md
fi
if [ -f "$src/local.tar" ]; then
  mkdir -p local/pi-open-tui-styled
  unpack "$src/local.tar" local/pi-open-tui-styled
  (cd local/pi-open-tui-styled
   if [ -f package-lock.json ]; then npm ci; else npm install --no-package-lock; fi)
fi
if [ "$kind" = codex ]; then
  python3 "$src/merge-codex.py" "$src/plan.json" "$dest"
elif [ "$kind" = claude ]; then
  global="$HOME/.claude.json"
  if [ -n "${CLAUDE_CONFIG_DIR:-}" ]; then global="$dest/.claude.json"; fi
  node "$src/merge-claude.js" "$src/plan.json" "$dest" "$global" "$backup"
else
node - "$src" "$kind" <<'JS'
const fs = require("fs");
const [dir,kind] = process.argv.slice(2);
const read = p => {
  // Preserve string literals while stripping JSONC comments and trailing commas.
  const text = fs.readFileSync(p,"utf8").replace(/^\uFEFF/,"");
  return JSON.parse(text.replace(/"(?:\\.|[^"\\])*"|\/\*[\s\S]*?\*\/|\/\/[^\r\n]*/g,m=>m[0]==='"'?m:"").replace(/"(?:\\.|[^"\\])*"|,(?=\s*[}\]])/g,m=>m[0]==='"'?m:""));
};
const write = (p,obj) => { const tmp=p+".agent-sbx-tmp"; fs.writeFileSync(tmp,JSON.stringify(obj,null,2)+"\n"); fs.renameSync(tmp,p); };
const plan = read(dir+"/plan.json");
const old = fs.existsSync("settings.json") ? read("settings.json") : {};
let next = {...old,...plan.prefs};
if (kind==="pi") {
  const key = p => typeof p === "string" ? p : p.source;
  const all = new Map((old.packages||[]).map(p=>[key(p),p]));
  for (const p of plan.packages) all.set(key(p),p);
  if (fs.existsSync(dir+"/local.tar")) {
    const local = process.cwd()+"/local/pi-open-tui-styled";
    for (const k of all.keys()) if (k.endsWith("/pi-open-tui-styled") && k.startsWith("/")) all.delete(k);
    all.set(local,local);
  }
  next.packages=[...all.values()];
}
if (JSON.stringify(next)!==JSON.stringify(old)) write("settings.json",next);
const file=kind==="pi"?"mcp.json":"mcp-config.json";
if (Object.keys(plan.mcp.mcpServers).length) {
  const current=fs.existsSync(file)?read(file):{};
  write(file,{...current,mcpServers:{...(current.mcpServers||{}),...plan.mcp.mcpServers}});
}
JS
fi
if ! skip gh && ! command -v gh >/dev/null; then
  # Most kits already include gh. Use the distro package when available.
  if command -v apt-get >/dev/null && command -v sudo >/dev/null; then
    apt_install gh
  else
    echo "GitHub CLI is missing; install gh in this sandbox or exclude gh." >&2; exit 1
  fi
fi
if [ "$kind" = pi ]; then
  if ! skip claude-code && ! command -v claude >/dev/null; then npm install -g @anthropic-ai/claude-code; fi
  if ! skip plugins; then pi update --extensions; fi
  if ! skip claude-bridge && ! grep -q "npm:pi-claude-bridge" settings.json 2>/dev/null; then pi install npm:pi-claude-bridge; fi
elif [ "$kind" = copilot ]; then
  node -e 'for(const p of JSON.parse(require("fs").readFileSync(process.argv[1])).plugins) console.log(p)' "$src/plan.json" | while IFS= read -r plugin; do
    if ! copilot plugin install "$plugin"; then
      echo "Plugin $plugin could not be restored; check marketplace/source and authentication." >&2
    fi
  done
elif [ "$kind" = codex ]; then
  node -e 'for(const p of JSON.parse(require("fs").readFileSync(process.argv[1])).plugins) console.log(p)' "$src/plan.json" | while IFS= read -r plugin; do
    if ! codex plugin add "$plugin"; then
      echo "Plugin $plugin could not be restored; configure its marketplace and authentication inside the sandbox." >&2
    fi
  done
fi
if ! skip rtk; then
# Install into a directory already visible to Pi, even after a restart.
if ! command -v rtk >/dev/null; then
  bindir=
  for candidate in "$HOME/.local/bin" "$HOME/bin" /usr/local/bin; do
    case ":$PATH:" in
      *":$candidate:"*) if mkdir -p "$candidate" && [ -w "$candidate" ]; then
        bindir="$candidate"
        break
      fi ;;
    esac
  done
  if [ -z "$bindir" ] && command -v npm >/dev/null; then
    if prefix=$(npm prefix -g); then
      candidate="$prefix/bin"
      case ":$PATH:" in
        *":$candidate:"*) if mkdir -p "$candidate" && [ -w "$candidate" ]; then bindir="$candidate"; fi ;;
      esac
    fi
  fi
  if [ -z "$bindir" ]; then
    echo "No writable RTK installation directory on PATH." >&2; exit 1
  fi
  installer=$(mktemp)
  trap 'rm -f "$installer"' EXIT
  curl -fsSL https://raw.githubusercontent.com/rtk-ai/rtk/master/install.sh -o "$installer"
  RTK_INSTALL_DIR="$bindir" RTK_SKIP_CHECKSUM=0 sh "$installer" </dev/null
fi
rtk --version

  if [ "$kind" = pi ]; then
    if [ ! -e extensions/rtk.ts ]; then rtk init --agent pi --global </dev/null; fi
    test -s extensions/rtk.ts || { echo "RTK Pi extension missing" >&2; exit 1; }
  elif [ "$kind" = codex ]; then
    rtk init --global --codex </dev/null
  elif [ "$kind" = claude ]; then
    rtk init --global --agent claude --auto-patch </dev/null
  else
    rtk init --global --copilot </dev/null
  fi
fi
if ! skip gortex; then
if ! command -v gortex >/dev/null; then
  echo "Installing Gortex..."
  (
    set -eu
    case "$(uname -m)" in
      x86_64|amd64) arch=amd64 ;;
      arm64|aarch64) arch=arm64 ;;
      *) echo "Unsupported Gortex architecture" >&2; exit 1 ;;
    esac
    tmpdir=$(mktemp -d)
    trap 'rm -rf "$tmpdir"' EXIT
    cd "$tmpdir"
    asset="gortex_linux_${arch}.tar.gz"
    url=https://github.com/zzet/gortex/releases/latest/download
    curl -fsSL "$url/$asset" -o "$asset"
    curl -fsSL "$url/checksums.txt" -o checksums.txt
    hash=$(awk -v f="$asset" '$2==f || $2=="*"f {print $1;exit}' checksums.txt)
    printf '%s  %s\n' "$hash" "$asset" | sha256sum -c -
    tar -xzf "$asset"
    mkdir -p "$HOME/.local/bin"
    install -m 755 gortex "$HOME/.local/bin/gortex"
  )
fi
version=$(gortex version)
echo "$version"
node -e 'const m=process.argv[1].match(/(\d+)\.(\d+)\.(\d+)/);if(m && +m[1]===0 && (+m[2]<61 || (+m[2]===61 && +m[3]<2))){console.error("Run gortex upgrade and sync again");process.exit(1)}' "$version"

  if [ "$kind" = pi ]; then
    node -e 'if (+process.versions.node.split(".")[0]<24) {console.error("pi-gortex requires Node 24+");process.exit(1)}'
    if [ ! -f extensions/pi-gortex.ts ] && [ ! -f extensions/pi-gortex/index.ts ] && [ ! -f extensions/gortex.ts ]; then
      pkgs=$(pi list)
      if ! printf '%s\n' "$pkgs" | grep -Eq '(^|[[:space:]])npm:pi-gortex(@[^[:space:]]+)?[[:space:]]*$|/pi-gortex/?$'; then pi install npm:pi-gortex; fi
    fi
  elif [ "$kind" = codex ]; then
    gortex install --agents=codex </dev/null
  elif [ "$kind" = claude ]; then
    gortex install --agents=claude-code </dev/null
  else
    gortex install --agents=copilot-cli </dev/null
  fi
fi
if [ "$kind" = pi ]; then pi list; elif [ "$kind" = codex ]; then codex --version; elif [ "$kind" = claude ]; then claude --version; else copilot --version; fi


