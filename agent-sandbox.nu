# Agent sandbox manager for Nushell. See README.md for setup.
# Requires sbx, Git, tar; optionally the host copilot/gh CLI.
# Configuration and sessions stay in each sandbox. Only trusted portable resources
# are synchronized; syncing is an overlay, not a deletion/mirror operation.
def fail [msg: string] { error make {msg: $msg} }
def check-agent [kind: string] {
    if $kind not-in [pi copilot] { fail 'Choose pi or copilot.' }
    $kind
}
def valid [name: string] {
    if ($name !~ '^[a-zA-Z0-9][a-zA-Z0-9-]*$' or ($name | str ends-with '-') or ($name | str length) > 63) {
        fail $"Invalid sandbox name: ($name)"
    }
}
def kit [kind: string] {
    if $kind == pi { 'sbx/pi:latest' } else { 'copilot' }
}
def empty-agent [] { {default: dev, sandboxes: {}, preferences: {}} }
def empty-config [] { {version: 2, defaultAgent: pi, agents: {pi: (empty-agent), copilot: (empty-agent)}} }

def inventory [] {
    let r = (^sbx ls --quiet | complete)
    if $r.exit_code != 0 { fail $"Cannot list sandboxes: ($r.stderr)" }
    $r.stdout | lines | each {str trim} | where {|s| $s != ''}
}

def root-info [dir: path] {
    mut root = ($dir | path expand --strict)
    if ($root | path type) != dir { fail 'Expected a workspace directory.' }
    let git = (^git -C $root rev-parse --show-toplevel | complete)
    let boundary = if $git.exit_code == 0 { $git.stdout | str trim | path expand } else { null }
    let start = $root
    loop {
        let file = ($root | path join .sandbox.json)
        let old = ($root | path join .pi-sandbox.json)
        if ($file | path exists) or ($old | path exists) or ($file | path type) == symlink or ($old | path type) == symlink or $root == $boundary { break }
        let parent = ($root | path dirname)
        if $parent == $root { $root = $start; break }
        $root = $parent
    }
    let file = ($root | path join .sandbox.json)
    let old = ($root | path join .pi-sandbox.json)
    for path in [$file $old] {
        if ($path | path type) == symlink or (($path | path exists) and ($path | path type) != file) { fail $"Expected a regular file: ($path)" }
    }
    if $boundary != null {
        let tracked = (^git -C $root ls-files -- .sandbox.json .pi-sandbox.json | complete)
        if $tracked.exit_code != 0 or ($tracked.stdout | str trim) != '' { fail 'Configuration files must be untracked. Check git status.' }
    }
    {root: $root, file: $file, old: $old, git: ($boundary != null)}
}

def validate-config [p c] {
    if $c.version != 2 or $c.defaultAgent not-in [pi copilot] { fail 'Invalid .sandbox.json schema.' }
    if ($c.root? | default $p.root) != $p.root { fail 'Project moved. Verify workspace paths before changing the saved root.' }
    mut names = []
    for kind in [pi copilot] {
        let a = ($c.agents | get $kind)
        let labels = ($a.sandboxes | columns)
        if ($labels | is-not-empty) and $a.default not-in $labels { fail $"Invalid ($kind) default." }
        for item in ($a.sandboxes | transpose label spec) {
            valid $item.label
            valid $item.spec.name
            if $item.spec.kit != (kit $kind) { fail $"Unexpected kit for ($kind)/($item.label)." }
            if $item.spec.name in $names { fail 'Duplicate sandbox name in project.' }
            $names = ($names | append $item.spec.name)
        }
    }
}

def persist [p cfg] {
    if $p.git {
        let exclude = (^git -C $p.root rev-parse --path-format=absolute --git-path info/exclude | str trim)
        mkdir ($exclude | path dirname)
        for entry in ['.sandbox.json' '.pi-sandbox.json' '.sandbox-*.tmp'] {
            if not (($exclude | path exists) and ($entry in (open --raw $exclude | lines))) {
                $"(char nl)($entry)(char nl)" | save --append $exclude
            }
        }
    }
    let tmp = ($p.root | path join $".sandbox-(random uuid).tmp")
    $cfg | upsert root $p.root | to json --indent 2 | save $tmp
    mv -f $tmp $p.file
}

# An existing Pi file is retained as a migration backup. The new file takes precedence.
def project [dir: path] {
    let p = (root-info $dir)
    let cfg = if ($p.file | path exists) {
        open --raw $p.file | from json
    } else if ($p.old | path exists) {
        let old = (open --raw $p.old | from json)
        if $old.version != 1 or $old.default not-in ($old.sandboxes | columns) { fail 'Invalid legacy Pi configuration.' }
        if ($old.root? | default $p.root) != $p.root { fail 'Legacy project moved. Verify sandbox workspaces before migrating.' }
        let c = (empty-config | update agents.pi {default: $old.default, sandboxes: $old.sandboxes, preferences: {}} | upsert root $p.root)
        validate-config $p $c
        persist $p $c
        print 'Migrated .pi-sandbox.json to .sandbox.json. Original retained as backup; no sandbox was recreated.'
        $c
    } else { empty-config | upsert root $p.root }
    validate-config $p $cfg
    $p | upsert cfg $cfg
}

def selected [p explicit] { check-agent ($explicit | default $p.cfg.defaultAgent) }
def resolve [p kind label] {
    let a = ($p.cfg.agents | get $kind)
    let target = ($label | default $a.default)
    for item in ($a.sandboxes | transpose label spec) {
        if $item.label == $target or $item.spec.name == $target {
            return {key: $item.label, spec: $item.spec}
        }
    }
    fail $"Unknown ($kind) sandbox ($target). Use agent-sbx list."
}
def existing [p kind label] {
    let entry = (resolve $p $kind $label)
    if $entry.spec.name not-in (inventory) { fail $"Sandbox ($entry.spec.name) is missing. Open it first." }
    $entry
}
def generated [root kind label] {
    let raw = ($root | path basename | str lowercase | str replace -ar '[^a-z0-9]+' '-' | str trim -c '-')
    let base = if $raw == '' { 'project' } else { $raw }
    let suffix = if $kind == pi { $label } else { $"copilot-($label)" }
    let name = $"($base)-($suffix)"
    if ($name | str length) > 63 {
        let hash = ($root | hash sha256 | str substring 0..7)
        let short = ($name | str substring 0..53 | str trim -c '-')
        $"($short)-($hash)"
    } else { $name }
}

def exclusions [items] {
    let values = ($items | default [] | uniq)
    let allowed = [skills instructions settings mcp plugins agents extensions prompts themes hooks lsp local-tui claude-code claude-bridge rtk gortex gh]
    for item in $values { if $item not-in $allowed { fail $"Unknown exclusion ($item). Valid: ($allowed | str join ', ')" } }
    $values
}
def json-file [file: path] {
    if ($file | path exists) { open --raw $file | from json } else { {} }
}
def portable-source [s: string] {
    ($s =~ '^(npm:|git:|https://|git@|[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+(:[^\\]+)?$)') and ($s !~ '://[^/]*@|[?]|#.*token')
}
def archive [root: path dest: path files] {
    if ($files | is-empty) { return }
    # Refuse linked files at extraction; avoid Windows build products and credential files.
    let excludes = [--exclude=node_modules --exclude=*gitnexus* --exclude=*GitNexus* --exclude=.git --exclude=.env* --exclude=.npmrc --exclude=auth.json --exclude=*.pem --exclude=*.key --exclude=credentials.json --exclude=config.json.bak --exclude=mcp-secrets --exclude=mcp-oauth-config]
    ^tar -cf $dest ...$excludes -C $root ...$files
}
def available [root files] {
    $files | where {|f| $root | path join $f | path exists }
}

# Copy only portable MCP definitions. Do not export token-bearing headers, env values
# or host-specific commands and absolute Windows paths. Re-authenticate separately.
def portable-mcp [cfg] {
    let servers = ($cfg.mcpServers? | default {})
    mut safe = {}
    for row in ($servers | transpose name spec) {
        let spec = $row.spec
        let raw = ($spec | to json --raw)
        let secrets = (($spec.env? | default {} | columns | is-not-empty) or ($spec.headers? | default {} | columns | is-not-empty) or ($raw =~ '(?i)"(token|api[_-]?key|password|secret|credentials|authorization)"\s*:'))
        let windows = ($raw =~ '[A-Za-z]:[\\\\/]')
        if $row.name in [gitnexus gortex] or $row.name =~ '(?i)gitnexus' { continue }
        if $secrets or $windows {
            print $"Skipped MCP ($row.name): credentials/environment or Windows path. Configure it inside the sandbox."
        } else { $safe = ($safe | upsert $row.name $spec) }
    }
    {mcpServers: $safe}
}
def collect-plugins [root: path] {
    if (which copilot | is-empty) {
        if ($root | path join installed-plugins | path exists) { print 'Host Copilot CLI unavailable: cannot enumerate installed plugins. Use agent-sbx exec copilot plugin install SOURCE.' }
        return []
    }
    let r = (with-env {COPILOT_HOME: $root} { ^copilot plugin list --json | complete })
    if $r.exit_code != 0 { print 'Unable to enumerate host Copilot plugins. Install them inside the sandbox if needed.'; return [] }
    let rows = try {
        let parsed = ($r.stdout | from json)
        if ($parsed | describe) =~ '^record' { $parsed.plugins? | default [] } else { $parsed }
    } catch { print 'Unable to parse host Copilot plugin inventory.'; [] }
    mut specs = []
    for row in $rows {
        if ($row.name? | default '' | str contains -i 'gitnexus') { continue }
        if not ($row.enabled? | default true) { continue }
        let src = ($row.installedFrom? | default $row.source? | default '')
        let marketplace = ($row.marketplace? | default '')
        let spec = if $marketplace != '' { $"($row.name)@($marketplace)" } else if (($src | describe) == 'string') and (portable-source $src) and ($src !~ '^npm:') { $src } else { null }
        if $spec == null { print $"Skipped plugin ($row.name): local or unknown source. Install it inside the sandbox." } else { $specs = ($specs | append $spec) }
    }
    $specs | uniq
}

def provision [
    name: string
    kind: string
    exclude: list<string>
    pi_dir: path
    copilot_dir: path
    extension: path
    dry_run: bool
] {
    let pi_root = ($pi_dir | path expand)
    let cop_root = ($copilot_dir | path expand)
    let native = if $kind == pi { $pi_root } else { $cop_root }
    let map = if $kind == pi {
        {skills: [skills], instructions: [AGENTS.md], extensions: [extensions hide-providers.json], prompts: [prompts], themes: [themes]}
    } else {
        {skills: [skills], instructions: [instructions copilot-instructions.md], agents: [agents], extensions: [extensions], hooks: [hooks], lsp: [lsp-config.json]}
    }
    let files = (available $native ($map | transpose key val | where {|r| $r.key not-in $exclude } | get val | flatten))
    let shared = ($kind == copilot and 'skills' not-in $exclude and ($pi_root | path join skills | path exists))
    let instructions = ($kind == copilot and 'instructions' not-in $exclude and ($pi_root | path join AGENTS.md | path exists))
    let tui = ($kind == pi and 'local-tui' not-in $exclude and 'extensions' not-in $exclude and ($extension | path join package.json | path exists))
    print $"Sync ($kind)/($name) | files: ($files | str join ', ') | excluded: ($exclude | str join ', ')"
    if $dry_run { return }
    let id = (random uuid)
    let tmp = ($env.TEMP? | default ($env.TMPDIR? | default "/tmp") | path join $"agent-($id)")
    let remote = $"/tmp/guest-agent-($id)"
    mkdir $tmp
    try {
        if $kind == pi {
            # These integrations are re-created for the selected agent, not copied from Windows.
            if ($files | is-not-empty) {
                ^tar -cf ($tmp | path join agent.tar) --exclude=extensions/rtk.ts --exclude=extensions/gortex.ts --exclude=extensions/pi-gortex --exclude=*gitnexus* --exclude=node_modules --exclude=.git --exclude=.env* --exclude=.npmrc --exclude=auth.json --exclude=*.pem --exclude=*.key --exclude=credentials.json -C $native ...$files
            }
            if $tui { archive ($extension | path expand) ($tmp | path join local.tar) ['.'] }
        } else {
            archive $native ($tmp | path join agent.tar) $files
            if $shared { archive $pi_root ($tmp | path join shared.tar) [skills] }
            if $instructions { cp ($pi_root | path join AGENTS.md) ($tmp | path join shared-instructions.md) }
        }
        let cfg = (json-file ($native | path join settings.json))
        let prefs = if 'settings' in $exclude { {} } else if $kind == pi {
            $cfg | select -o defaultProvider defaultModel defaultThinkingLevel enabledModels theme thinkingBudgets modelThinkingLevels hideThinkingBlock | transpose key value | where value != null | reduce -f {} {|row acc| $acc | upsert $row.key $row.value }
        } else {
            # User-editable native settings only. Never copy the internal config.json,
            # permissions, account, provider registry, or authentication state.
            $cfg | transpose key value | where {|r| $r.key !~ '(?i)auth|token|secret|key|credential|provider|permission|trust|path|directory|^\$schema$'} | reduce -f {} {|row acc| $acc | upsert $row.key $row.value }
        }
        mut packages = []
        if $kind == pi and 'plugins' not-in $exclude {
            for entry in ($cfg.packages? | default []) {
                let src = if (($entry | describe) == 'string') { $entry } else { $entry.source }
                if $src =~ '(?i)gitnexus' or ('gortex' in $exclude and $src =~ 'pi-gortex') or ('claude-bridge' in $exclude and $src =~ 'pi-claude-bridge') { continue }
                if ($src =~ '^(npm:|git:|https://|git@)') and (portable-source $src) { $packages = ($packages | append $entry) } else { print 'Skipped local or nonportable Pi package reference.' }
            }
        }
        let plugins = if $kind == copilot and 'plugins' not-in $exclude { collect-plugins $cop_root } else { [] }
        mut mcp = {mcpServers: {}}
        if 'mcp' not-in $exclude {
            let from_pi = (portable-mcp (json-file ($pi_root | path join mcp.json)))
            if $kind == pi { $mcp = $from_pi } else {
                # Only common transport fields cross agent boundaries.
                mut bridged = {}
                for row in ($from_pi.mcpServers | transpose name spec) {
                    let x = $row.spec
                    if $x.command? != null {
                        $bridged = ($bridged | upsert $row.name {type: local, command: $x.command, args: ($x.args? | default []), tools: ['*']})
                    } else if $x.url? != null {
                        $bridged = ($bridged | upsert $row.name {type: http, url: $x.url, tools: ['*']})
                    }
                }
                let own = (portable-mcp (json-file ($cop_root | path join mcp-config.json)))
                $mcp = {mcpServers: ($bridged | merge $own.mcpServers)}
            }
        }
        {prefs: $prefs, packages: $packages, plugins: $plugins, mcp: $mcp, exclude: $exclude} | to json | save ($tmp | path join plan.json)
        ^sbx cp $tmp $"($name):($remote)"
        let script = r#'set -eu
src=$1
kind=$2
if [ "$kind" = pi ]; then
  dest=${PI_CODING_AGENT_DIR:-$HOME/.pi/agent}
else
  dest=${COPILOT_HOME:-$HOME/.copilot}
fi
mkdir -p "$dest"
cd "$dest"
skip() { node -e 'process.exit(JSON.parse(require("fs").readFileSync(process.argv[1])).exclude.includes(process.argv[2])?0:1)' "$src/plan.json" "$1"; }
backup=$(mktemp -d "$HOME/agent-sync-backup.XXXXXXXX")
echo "Configuration backup: $backup"
for item in settings.json mcp.json mcp-config.json lsp-config.json AGENTS.md copilot-instructions.md instructions skills extensions prompts themes hooks agents hide-providers.json local/pi-open-tui-styled; do
  if [ -e "$item" ]; then
    mkdir -p "$backup/$(dirname "$item")"
    cp -a "$item" "$backup/$item"
  fi
done
unpack() {
  if tar -tvf "$1" | grep -Eq "^[lh]"; then echo "Linked files found. Use real files instead." >&2; exit 1; fi
  tar -xf "$1" -C "$2" --no-same-owner
}
if [ -f "$src/shared.tar" ]; then unpack "$src/shared.tar" .; fi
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
if ! skip gh && ! command -v gh >/dev/null; then
  # Most kits already include gh. Use the distro package when available.
  if command -v apt-get >/dev/null && command -v sudo >/dev/null; then
    sudo -n apt-get update && sudo -n apt-get install -y gh
  else
    echo "GitHub CLI is missing; install gh in this sandbox or exclude gh." >&2; exit 1
  fi
fi
if [ "$kind" = pi ]; then
  if ! skip claude-code && ! command -v claude >/dev/null; then npm install -g @anthropic-ai/claude-code; fi
  if ! skip plugins; then pi update --extensions; fi
  if ! skip claude-bridge && ! grep -q "npm:pi-claude-bridge" settings.json 2>/dev/null; then pi install npm:pi-claude-bridge; fi
else
  node -e 'for(const p of JSON.parse(require("fs").readFileSync(process.argv[1])).plugins) console.log(p)' "$src/plan.json" | while IFS= read -r plugin; do
    if ! copilot plugin install "$plugin"; then
      echo "Plugin $plugin could not be restored; check marketplace/source and authentication." >&2
    fi
  done
fi
if ! skip rtk; then
# Install into a directory already visible to Pi, even after a restart.
if ! command -v rtk >/dev/null; then
  bindir="$(npm prefix -g)/bin"
  for candidate in "$HOME/.local/bin" "$bindir" "$HOME/bin"; do
    case ":$PATH:" in
      *":$candidate:"*) if mkdir -p "$candidate" && [ -w "$candidate" ]; then
        bindir="$candidate"
        break
      fi ;;
    esac
  done
  case ":$PATH:" in
    *":$bindir:"*) ;;
    *) echo "No writable RTK installation directory on PATH." >&2; exit 1 ;;
  esac
  installer=$(mktemp)
  trap 'rm -f "$installer"' EXIT
  curl -fsSL https://raw.githubusercontent.com/rtk-ai/rtk/master/install.sh -o "$installer"
  RTK_INSTALL_DIR="$bindir" RTK_SKIP_CHECKSUM=0 sh "$installer" </dev/null
fi
rtk --version

  if [ "$kind" = pi ]; then
    if [ ! -e extensions/rtk.ts ]; then rtk init --agent pi --global </dev/null; fi
    test -s extensions/rtk.ts || { echo "RTK Pi extension missing" >&2; exit 1; }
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
  else
    gortex install --agents=copilot-cli </dev/null
  fi
fi
if [ "$kind" = pi ]; then pi list; else copilot --version; fi
'#
        ($script | str replace -a "\r" "") | ^sbx exec -i $name bash -s -- $remote $kind
    } catch {|err|
        rm -rf $tmp
        error make {msg: $"Sync failed: ($err.msg). Check ($remote) inside ($name)."}
    }
    rm -rf $tmp
    ^sbx exec -u root $name rm -rf -- $remote
    print 'Sync complete. Restart your agent session to pick up configuration changes.'
}

def host-paths [pi_dir copilot_dir extension] {
    {
        pi: ($pi_dir | default ($env.PI_CODING_AGENT_DIR? | default ('~' | path expand | path join .pi agent))),
        copilot: ($copilot_dir | default ($env.COPILOT_HOME? | default ('~' | path expand | path join .copilot))),
        extension: ($extension | default 'G:\pi-open-tui-styled')
    }
}
def start-existing [name: string] { ^sbx run -d --name $name }

# Create/open a project's selected agent, or explicitly select --agent.
# --new creates a new label; --resume/-r uses the picker; --session selects ID.
export def launch-agent-sandbox [
    label?: string
    --agent: string
    --new
    --workspace: path = '.'
    --resume (-r)
    --continue (-c)
    --session: string
    --model: string
    --effort: string
    --exclude: list<string>
    --pi-dir: path
    --copilot-dir: path
    --extension: path
] {
    if $new and $label == null { fail 'Provide a label when creating a named sandbox.' }
    if $continue and ($resume or $session != null) { fail '--continue cannot be combined with --resume or --session.' }
    if $new and ($resume or $continue or $session != null) { fail 'A new sandbox has no sessions to resume.' }
    if $session != null and (($session | str trim) == '') { fail 'Provide a session ID.' }
    let p = (project $workspace)
    let kind = (selected $p $agent)
    mut cfg = $p.cfg
    let a = ($cfg.agents | get $kind)
    let labels = ($a.sandboxes | columns)
    let names = (inventory)
    let key = if $new {
        valid $label
        if $label in $labels { fail $"Sandbox ($label) already registered. Use agent-sbx open." }
        $label
    } else if ($labels | is-empty) { $label | default dev } else { (resolve $p $kind $label).key }
    valid $key
    let known = $key in $labels
    let spec = if $known { $a.sandboxes | get $key } else { {name: (generated $p.root $kind $key), kit: (kit $kind)} }
    let name = $spec.name
    let exists = $name in $names
    if not $exists and ($resume or $continue or $session != null) { fail $"Sandbox ($name) is missing. No saved sessions can be resumed." }
    if not $known {
        for k in [pi copilot] {
            for item in ($cfg.agents | get $k | get sandboxes | transpose label spec) {
                if $item.spec.name == $name or ($k == $kind and ($item.spec.name == $key or $item.label == $name)) { fail $"Sandbox name or label conflicts with ($k)/($item.label)." }
            }
        }
        if $exists {
            ^sbx ls
            let answer = (input $"Link existing ($name) as ($kind) for ($p.root)? Verify its workspace and agent above [y/N] ")
            if ($answer | str lowercase) not-in [y yes] { return }
        }
    }
    let skips = (exclusions ($exclude | default ($spec.exclude? | default [])))
    let paths = (host-paths $pi_dir $copilot_dir $extension)
    let boot = (not $exists) or ($spec.pending? | default false)
    # Explicit agent selection becomes the project's remembered default on launch.
    let first = ($labels | is-empty)
    let stored = ($spec | upsert exclude $skips | upsert pending $boot)
    let next = ($a | update default (if $first { $key } else { $a.default }) | update sandboxes ($a.sandboxes | upsert $key $stored))
    $cfg = ($cfg | update defaultAgent $kind | update agents ($cfg.agents | upsert $kind $next))
    persist $p $cfg
    if $boot {
        if $exists { start-existing $name } else { ^sbx run -d --name $name $spec.kit $p.root }
        provision $name $kind $skips $paths.pi $paths.copilot $paths.extension false
        let updated = ($next | update sandboxes ($next.sandboxes | upsert $key ($stored | reject pending)))
        $cfg = ($cfg | update agents ($cfg.agents | upsert $kind $updated))
        persist $p $cfg
        print $"Authenticate from another terminal with: agent-sbx login --agent ($kind) --sandbox ($key)"
    }
    let use_model = ($model | default $a.preferences.model?)
    let use_effort = ($effort | default $a.preferences.effort?)
    mut args = []
    if $session != null {
        $args = if $kind == pi { [--session $session] } else { [$"--resume=($session)"] }
    } else if $resume { $args = [--resume] } else if $continue { $args = [--continue] }
    if $use_model != null { $args = ($args | append [--model $use_model]) }
    if $use_effort != null {
        let flag = if $kind == pi { '--thinking' } else { '--effort' }
        $args = ($args | append [$flag $use_effort])
    }
    # The built-in Copilot kit already launches with --yolo; sbx preserves default
    # flags when the extra arguments begin with a flag.
    if ($args | is-empty) { ^sbx run --name $name } else { ^sbx run --name $name -- ...$args }
}

export def list-agent-sandboxes [--agent: string] {
    let p = (project .)
    let names = (inventory)
    let raw = (^sbx ls --json | complete)
    let rows = try {
        let data = ($raw.stdout | from json)
        if ($data | describe) =~ '^record' { $data.sandboxes? | default [] } else { $data | default [] }
    } catch { [] }
    let kinds = if $agent != null { [(check-agent $agent)] } else { [pi copilot] }
    $kinds | each {|kind|
        let a = ($p.cfg.agents | get $kind)
        $a.sandboxes | transpose label spec | each {|entry|
            let n = $entry.spec.name
            let row = ($rows | where {|r| ($r.name? | default $r.Name?) == $n } | get -o 0)
            let state = if $n not-in $names { missing } else { $row.status? | default $row.Status? | default $row.state? | default $row.State? | default present }
            {agent: $kind, label: $entry.label, name: $n, default: ($entry.label == $a.default), active: ($kind == $p.cfg.defaultAgent), status: $state, pending: ($entry.spec.pending? | default false)}
        }
    } | flatten
}
export def default-agent-sandbox [label?: string --agent: string] {
    let p = (project .)
    let kind = (selected $p $agent)
    let entry = (resolve $p $kind $label)
    let a = ($p.cfg.agents | get $kind | update default $entry.key)
    persist $p ($p.cfg | update defaultAgent $kind | update agents ($p.cfg.agents | upsert $kind $a))
    print $"Default: ($kind)/($entry.key)"
}
export def agent-sandbox-preferences [--agent: string --model: string --effort: string --clear] {
    let p = (project .)
    let kind = (selected $p $agent)
    let a = ($p.cfg.agents | get $kind)
    if not $clear and $model == null and $effort == null { return $a.preferences }
    if $clear and ($model != null or $effort != null) { fail 'Use --clear by itself.' }
    mut prefs = if $clear { {} } else { $a.preferences }
    if $model != null { $prefs = ($prefs | upsert model $model) }
    if $effort != null {
        let allowed = if $kind == pi { [off minimal low medium high xhigh max] } else { [low medium high xhigh max] }
        if $effort not-in $allowed { fail $"Invalid effort for ($kind)." }
        $prefs = ($prefs | upsert effort $effort)
    }
    persist $p ($p.cfg | update agents ($p.cfg.agents | upsert $kind ($a | update preferences $prefs)))
    $prefs
}
export def remove-agent-sandbox [label: string --agent: string] {
    let p = (project .)
    let kind = (selected $p $agent)
    let entry = (resolve $p $kind $label)
    let name = $entry.spec.name
    if $name in (inventory) {
        ^sbx rm $name
        if $name in (inventory) { fail 'Sandbox still exists. Association retained.' }
    }
    let a = ($p.cfg.agents | get $kind)
    let left = ($a.sandboxes | reject $entry.key)
    let next = if $entry.key == $a.default { $left | columns | get -o 0 | default dev } else { $a.default }
    let cfg = ($p.cfg | update agents ($p.cfg.agents | upsert $kind ($a | update default $next | update sandboxes $left)))
    # Keep even an empty project config to preserve preferences and prevent re-migration.
    persist $p $cfg
}
export def sync-agent-sandbox [
    label?: string
    --agent: string
    --all
    --exclude: list<string>
    --pi-dir: path
    --copilot-dir: path
    --extension: path
    --dry-run
] {
    if $all and $label != null { fail 'Choose a sandbox label or --all.' }
    let p = (project .)
    mut cfg = $p.cfg
    let kinds = if $all and $agent == null { [pi copilot] } else { [(selected $p $agent)] }
    let names = (inventory)
    let paths = (host-paths $pi_dir $copilot_dir $extension)
    for kind in $kinds {
        let a = ($cfg.agents | get $kind)
        let keys = if $all { $a.sandboxes | columns } else { [(resolve $p $kind $label).key] }
        mut next = $a
        for key in $keys {
            let spec = ($a.sandboxes | get $key)
            let name = $spec.name
            if $name not-in $names { print $"Missing ($name). Open it before syncing."; continue }
            let skips = (exclusions ($exclude | default ($spec.exclude? | default [])))
            if not $dry_run { start-existing $name }
            provision $name $kind $skips $paths.pi $paths.copilot $paths.extension $dry_run
            if not $dry_run {
                $next = ($next | update sandboxes ($next.sandboxes | upsert $key ($spec | reject -o pending | upsert exclude $skips)))
                $cfg = ($cfg | update agents ($cfg.agents | upsert $kind $next))
                persist $p $cfg
            }
        }
    }
}
export def login-agent-sandbox [
    provider?: string # Pi: claude or codex; Copilot: omit
    --agent: string
    --sandbox: string
    --gh # Use a host gh CLI token through Docker's secret proxy
    --device-code
    --no-browser
] {
    let p = (project .)
    let kind = (selected $p $agent)
    let entry = (existing $p $kind $sandbox)
    let name = $entry.spec.name
    if $kind == copilot {
        if $provider != null { fail 'Copilot login requires no provider. Use --gh for host token authentication.' }
        if $gh and ($device_code or $no_browser) { fail 'Choose --gh or browser/device authentication.' }
        if $gh {
            if (which gh | is-empty) { fail 'Install and authenticate gh on the host first.' }
            # Docker resolves the OAuth token on the host, avoiding copying it into ~/.copilot.
            ^sbx secret set github --sandbox $name --command 'gh auth token'
            print 'Scoped GitHub credential registered. Reopen the sandbox; Docker manages the token. If the login is not picked up, use browser login.'
        } else {
            start-existing $name
            if $device_code or $no_browser { ^sbx exec -it $name copilot login --device-code } else { ^sbx exec -it $name copilot login --web-flow }
        }
    } else {
        if $gh or $device_code { fail 'These options are for Copilot.' }
        let auth = ($provider | default claude)
        if $auth not-in [claude codex] { fail 'Pi login supports claude or codex.' }
        if $no_browser and $auth != codex { fail '--no-browser only applies to Pi Codex sign-in.' }
        start-existing $name
        if $auth == claude { ^sbx exec -it $name claude auth login } else if $no_browser { ^sbx exec -it $name pi auth login openai-codex --no-browser } else { ^sbx exec -it $name pi auth login openai-codex }
    }
}
export def shell-agent-sandbox [label?: string --agent: string] {
    let p = (project .)
    let name = (existing $p (selected $p $agent) $label).spec.name
    start-existing $name
    ^sbx exec -it $name bash
}
export def --wrapped exec-agent-sandbox [--agent: string --sandbox: string ...args: string] {
    if ($args | is-empty) { fail 'Supply a command to execute.' }
    let p = (project .)
    let name = (existing $p (selected $p $agent) $sandbox).spec.name
    start-existing $name
    ^sbx exec -it $name ...$args
}
export def --wrapped update-agent-sandbox [--agent: string --sandbox: string ...args: string] {
    let p = (project .)
    let kind = (selected $p $agent)
    let name = (existing $p $kind $sandbox).spec.name
    start-existing $name
    if $kind == pi { ^sbx exec $name pi update ...$args } else { ^sbx exec $name copilot update ...$args }
    print 'Update complete. Restart the agent to use the new version.'
}
export def migrate-agent-sandbox [] {
    let p = (project .)
    if ($p.file | path exists) { print $"Project configuration: ($p.file)" } else {
        print 'No Pi configuration to migrate. The file will be created on first launch.'
    }
}
