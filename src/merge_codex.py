"""Merge the filtered host plan with guest Codex configuration.
No host credential or session data is passed to this script.
"""
import datetime
import json
import math
import os
from pathlib import Path
import sys
import subprocess
import tempfile
import tomllib


def toml_value(value):
    if isinstance(value, str):
        return json.dumps(value, ensure_ascii=False).replace("\x7f", "\\u007F")
    if isinstance(value, bool):
        return "true" if value else "false"
    if isinstance(value, int):
        return str(value)
    if isinstance(value, float):
        if math.isnan(value):
            return "nan"
        return repr(value)
    if isinstance(value, (datetime.datetime, datetime.date, datetime.time)):
        return value.isoformat()
    if isinstance(value, list):
        return "[" + ", ".join(map(toml_value, value)) + "]"
    if isinstance(value, dict):
        return "{ " + ", ".join(f"{toml_value(k)} = {toml_value(v)}" for k, v in value.items()) + " }"
    raise ValueError("Unsupported TOML value")


def write_atomic(path, content):
    if path.is_symlink():
        raise RuntimeError(f"Refusing to replace linked configuration: {path.name}")
    with tempfile.NamedTemporaryFile(mode="w", encoding="utf-8", dir=path.parent, delete=False) as temp:
        try:
            temp.write(content)
            temp.flush()
            os.fsync(temp.fileno())
            temp.close()
            os.replace(temp.name, path)
        finally:
            if os.path.exists(temp.name):
                os.unlink(temp.name)


def merge_config(plan, root):
    path = root / "config.toml"
    if not plan["prefs"] and not plan["mcp"]["mcpServers"]:
        return
    current = tomllib.loads(path.read_text(encoding="utf-8")) if path.exists() else {}
    # Preserve Docker-managed provider, permissions, project trust, and
    # credentials. Existing MCP entries win on name collision.
    updated = {**current, **plan["prefs"]}
    if plan["mcp"]["mcpServers"]:
        updated["mcp_servers"] = {**plan["mcp"]["mcpServers"], **current.get("mcp_servers", {})}
    if current == updated:
        return
    content = "".join(f"{toml_value(k)} = {toml_value(v)}\n" for k, v in updated.items())
    # Parse before replacing; round-trip equivalence for all values except NaN.
    parsed = tomllib.loads(content)
    if list(parsed) != list(updated) or content != "".join(
        f"{toml_value(k)} = {toml_value(v)}\n" for k, v in parsed.items()
    ):
        raise RuntimeError("TOML round-trip failed; existing config unchanged")
    write_atomic(path, content)


def merge_hooks(plan, root):
    hooks = plan.get("hooks", {})
    if not hooks:
        return
    path = root / "hooks.json"
    current = json.loads(path.read_text(encoding="utf-8")) if path.exists() else {}
    existing = current.setdefault("hooks", {})
    for event, entries in hooks.items():
        if not isinstance(entries, list):
            continue
        dest = existing.setdefault(event, [])
        for entry in entries:
            if entry not in dest:
                dest.append(entry)
    write_atomic(path, json.dumps(current, indent=2) + "\n")
    print("Review imported Codex hooks in the agent before trusting them.")


def restore_marketplaces(plan, root):
    if not plan.get("marketplaces"):
        return
    path = root / "config.toml"
    existing = tomllib.loads(path.read_text(encoding="utf-8")).get("marketplaces", {}) if path.exists() else {}
    for entry in plan["marketplaces"]:
        if entry["name"] in existing:
            continue
        args = ["codex", "plugin", "marketplace", "add", entry["source"]]
        if entry.get("ref"):
            args.extend(["--ref", entry["ref"]])
        for sparse in entry.get("sparse_paths", []):
            args.extend(["--sparse", sparse])
        if subprocess.run(args).returncode:
            print(f"Could not restore Codex marketplace {entry['name']}; configure it manually.", file=sys.stderr)


if __name__ == "__main__":
    plan = json.loads(Path(sys.argv[1]).read_text(encoding="utf-8"))
    root = Path(sys.argv[2])
    merge_config(plan, root)
    merge_hooks(plan, root)
    restore_marketplaces(plan, root)
