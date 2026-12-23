// Merge selected host configuration, never host identity, tokens or project trust.
"use strict";
const fs = require("fs");
const path = require("path");
const {spawnSync} = require("child_process");
const [planFile, dest, globalFile, backup] = process.argv.slice(2);
const read = p => fs.existsSync(p) ? JSON.parse(fs.readFileSync(p,"utf8").replace(/^\uFEFF/,"")) : {};
const plan = read(planFile);
function write(p, value) {
  const temp = p + ".agent-sbx-tmp-" + process.pid;
  try {
    fs.writeFileSync(temp, JSON.stringify(value,null,2)+"\n", {mode:0o600,flag:"wx"});
    fs.renameSync(temp,p);
  } finally {
    if (fs.existsSync(temp)) fs.unlinkSync(temp);
  }
}
const settings = path.join(dest,"settings.json");
const old = read(settings);
const next = {...old,...plan.prefs};
const hooks = {...old.hooks};
const canonical = v => Array.isArray(v) ? v.map(canonical) : v && typeof v === "object" ?
  Object.fromEntries(Object.keys(v).sort().map(k=>[k,canonical(v[k])])) : v;
for (const [event, groups] of Object.entries(plan.hooks || {})) {
  const entries = Array.isArray(hooks[event]) ? hooks[event].slice() : [];
  for (const group of groups) {
    // Preserve existing guest hooks and avoid duplicate execution on re-sync.
    const index = entries.findIndex(e => (e.matcher || "") === (group.matcher || "") && Array.isArray(e.hooks));
    if (index < 0) { entries.push(group); continue; }
    const existing = entries[index];
    const seen = new Set(existing.hooks.map(h=>JSON.stringify(canonical(h))));
    const additions = group.hooks.filter(h=>{
      const key=JSON.stringify(canonical(h));
      if (seen.has(key)) return false;
      seen.add(key); return true;
    });
    entries[index]={...existing,hooks:[...existing.hooks,...additions]};
  }
  Object.defineProperty(hooks,event,{value:entries,enumerable:true,configurable:true,writable:true});
}
if (Object.keys(plan.hooks || {}).length) next.hooks=hooks;
if (JSON.stringify(old)!==JSON.stringify(next)) write(settings,next);
if (Object.keys(plan.mcp.mcpServers).length || Object.keys(plan.globalPrefs).length) {
  const current=read(globalFile);
  const merged={...current,...plan.globalPrefs};
  // Guest-defined providers take precedence, including Gortex and auth-backed MCP.
  if (Object.keys(plan.mcp.mcpServers).length)
    merged.mcpServers={...plan.mcp.mcpServers,...current.mcpServers};
  if (JSON.stringify(merged)!==JSON.stringify(current)) {
    if (fs.existsSync(globalFile)) fs.copyFileSync(globalFile,path.join(backup,"claude-global.json"));
    write(globalFile,merged);
  }
}
function claude(args) {
  const result=spawnSync("claude",args,{stdio:["ignore","inherit","inherit"]});
  if (result.status!==0) console.error("Failed to restore Claude plugin/marketplace; retry inside the sandbox:",args.join(" "));
}
const markets = [...plan.marketplaces];
if (plan.plugins.some(p=>p.endsWith("@claude-plugins-official")) && !markets.some(m=>m.name==="claude-plugins-official")) {
  markets.push({name:"claude-plugins-official",source:"anthropics/claude-plugins-official"});
}
for (const market of markets) {
  const known=read(path.join(dest,"plugins","known_marketplaces.json"));
  if (!Object.hasOwn(known,market.name)) claude(["plugin","marketplace","add",market.source]);
}
for (const plugin of plan.plugins) claude(["plugin","install",plugin,"--scope","user"]);
