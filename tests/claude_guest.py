import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]

class TestClaudeProvision(unittest.TestCase):
    def test_guest_merge_and_tools(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            home, stage, bin_dir = [root / name for name in ("home", "stage", "bin")]
            for d in (home, stage, bin_dir):
                d.mkdir()
            dest = home / ".claude"
            dest.mkdir()
            global_file = home / ".claude.json"
            global_file.write_text(json.dumps({"oauthAccount":{"emailAddress":"guest"},"projects":{"guest":{"trusted":True}},
                "mcpServers":{"docker":{"command":"docker"}}}))
            settings = dest / "settings.json"
            guest_hook = {"type":"command","command":"guest hook"}
            host_hook = {"type":"command","command":"echo portable"}
            settings.write_text(json.dumps({"env":{"EXISTING":"guest"},"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[guest_hook]}]}}))
            plan = {"prefs":{"model":"opus"},"globalPrefs":{"theme":"dark"},
                "hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[host_hook]}]},
                "mcp":{"mcpServers":{"docker":{"command":"wrong"},"safe":{"type":"http","url":"https://example.org/mcp"}}},
                "plugins":["plugin@claude-plugins-official"],"marketplaces":[],"exclude":["gh"]}
            (stage / "plan.json").write_text(json.dumps(plan))
            shutil.copy(ROOT / "src/merge_claude.js", stage / "merge-claude.js")
            for tool in ("claude","rtk","gortex","npm"):
                script = bin_dir / tool
                script.write_text('#!/bin/sh\nprintf "%s\\n" "$(basename "$0") $*" >> "$MOCK_LOG"\ncase "$*" in version) echo "gortex 0.64.14";; esac\n')
                script.chmod(0o755)
            env = dict(os.environ, HOME=str(home), PATH=str(bin_dir)+os.pathsep+os.environ["PATH"], MOCK_LOG=str(root/"log"))
            env.pop("CLAUDE_CONFIG_DIR",None)
            for _ in range(2):
                subprocess.run(["bash",str(ROOT/"src/provision_guest.sh"),str(stage),"claude"],env=env,check=True)
            current = json.loads(global_file.read_text())
            self.assertEqual(current["oauthAccount"]["emailAddress"],"guest")
            self.assertTrue(current["projects"]["guest"]["trusted"])
            self.assertEqual(current["mcpServers"]["docker"]["command"],"docker")
            self.assertEqual(current["mcpServers"]["safe"]["type"],"http")
            self.assertEqual(current["theme"],"dark")
            actual=json.loads(settings.read_text())
            self.assertEqual(actual["model"],"opus")
            self.assertEqual(actual["env"],{"EXISTING":"guest"})
            self.assertEqual(actual["hooks"]["PreToolUse"][0]["hooks"],[guest_hook,host_hook])
            log=(root/"log").read_text()
            self.assertIn("rtk init --global --agent claude --auto-patch",log)
            self.assertIn("gortex install --agents=claude-code",log)
            self.assertIn("claude plugin marketplace add anthropics/claude-plugins-official",log)
            self.assertIn("claude plugin install plugin@claude-plugins-official --scope user",log)
            self.assertIn("claude --version",log)

if __name__ == "__main__":
    unittest.main()
