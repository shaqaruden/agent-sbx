import json
from pathlib import Path
import subprocess
import tempfile
import tomllib
import unittest

SCRIPT = Path(__file__).resolve().parents[1] / "src" / "merge_codex.py"

class TestCodexMerge(unittest.TestCase):
    def test_merge_preserves_guest_config_and_deduplicates_hooks(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            config = root / "config.toml"
            config.write_text('model = "old"\nmodel_provider = "docker"\n[projects."/guest"]\ntrust_level = "trusted"\n[mcp_servers.docker]\ncommand = "docker"\n')
            plan = root / "plan.json"
            hook = {"matcher": "Bash", "hooks": [{"type": "command", "command": "rtk hook codex"}]}
            plan.write_text(json.dumps({
                "prefs": {"model": "new", "model_reasoning_effort": "high"},
                "mcp": {"mcpServers": {"docker": {"command": "wrong"}, "safe": {"command": "npx", "args": ["-y", "example"]}}},
                "hooks": {"PreToolUse": [hook]}
            }))
            for _ in range(2):
                subprocess.run(["python3", str(SCRIPT), str(plan), tmp], check=True)
            actual = tomllib.loads(config.read_text())
            self.assertEqual(actual["model"], "new")
            self.assertEqual(actual["model_provider"], "docker")
            self.assertEqual(actual["projects"]["/guest"]["trust_level"], "trusted")
            self.assertEqual(actual["mcp_servers"]["docker"]["command"], "docker")
            self.assertEqual(actual["mcp_servers"]["safe"]["args"], ["-y", "example"])
            self.assertEqual(json.loads((root / "hooks.json").read_text())["hooks"]["PreToolUse"], [hook])

if __name__ == "__main__":
    unittest.main()
