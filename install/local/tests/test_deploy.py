import os
from pathlib import Path
import re
import stat
import sys
import tempfile
import unittest


LOCAL_INSTALL = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(LOCAL_INSTALL))

import deploy  # noqa: E402


TOKEN = "a" * 64


class DeployEnvironmentTest(unittest.TestCase):
    def test_missing_env_file_gets_a_generated_token(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / ".env"

            self.assertTrue(deploy.ensure_local_environment(path))

            content = path.read_text(encoding="utf-8")
            self.assertRegex(content, r"\ADEEPWELL_RPC_TOKEN=[0-9a-f]{64}\n\Z")
            self.assertEqual(stat.S_IMODE(path.stat().st_mode), 0o600)
            self.assertFalse(deploy.ensure_local_environment(path))
            self.assertEqual(path.read_text(encoding="utf-8"), content)

    def test_empty_token_is_replaced_without_losing_other_entries(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / ".env"
            path.write_text(
                "# local settings\nDEEPWELL_RPC_TOKEN=\nFRAMERAIL_MODE=built\n",
                encoding="utf-8",
            )

            self.assertTrue(deploy.ensure_local_environment(path))

            lines = path.read_text(encoding="utf-8").splitlines()
            self.assertEqual(lines[0], "# local settings")
            self.assertRegex(lines[1], r"\ADEEPWELL_RPC_TOKEN=[0-9a-f]{64}\Z")
            self.assertEqual(lines[2], "FRAMERAIL_MODE=built")

    def test_absent_token_is_appended_after_a_missing_final_newline(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / ".env"
            path.write_text("FRAMERAIL_MODE=built", encoding="utf-8")

            self.assertTrue(deploy.ensure_local_environment(path))

            self.assertRegex(
                path.read_text(encoding="utf-8"),
                r"\AFRAMERAIL_MODE=built\nDEEPWELL_RPC_TOKEN=[0-9a-f]{64}\n\Z",
            )

    def test_valid_quoted_and_exported_tokens_are_left_alone(self):
        for line in (
            f"DEEPWELL_RPC_TOKEN={TOKEN}\n",
            f'DEEPWELL_RPC_TOKEN="{TOKEN}"\n',
            f"export DEEPWELL_RPC_TOKEN='{TOKEN}'\n",
        ):
            with self.subTest(line=line), tempfile.TemporaryDirectory() as directory:
                path = Path(directory) / ".env"
                path.write_text(line, encoding="utf-8")

                self.assertFalse(deploy.ensure_local_environment(path))
                self.assertEqual(path.read_text(encoding="utf-8"), line)

    def test_invalid_token_is_rejected_without_rewriting_the_file(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / ".env"
            original = "DEEPWELL_RPC_TOKEN=not-a-token\n"
            path.write_text(original, encoding="utf-8")

            with self.assertRaisesRegex(SystemExit, "invalid DEEPWELL_RPC_TOKEN"):
                deploy.ensure_local_environment(path)

            self.assertEqual(path.read_text(encoding="utf-8"), original)

    def test_duplicate_tokens_are_rejected_without_rewriting_the_file(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / ".env"
            original = f"DEEPWELL_RPC_TOKEN={TOKEN}\nDEEPWELL_RPC_TOKEN=\n"
            path.write_text(original, encoding="utf-8")

            with self.assertRaisesRegex(SystemExit, "duplicate DEEPWELL_RPC_TOKEN"):
                deploy.ensure_local_environment(path)

            self.assertEqual(path.read_text(encoding="utf-8"), original)

    def test_rewrite_preserves_the_existing_file_mode(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / ".env"
            path.write_text("DEEPWELL_RPC_TOKEN=\n", encoding="utf-8")
            os.chmod(path, 0o640)

            self.assertTrue(deploy.ensure_local_environment(path))

            self.assertEqual(stat.S_IMODE(path.stat().st_mode), 0o640)


if __name__ == "__main__":
    unittest.main()
