"""Unit tests for the offline Wikidot _admin bridge parser."""

from __future__ import annotations

import json
import tempfile
import unittest
from pathlib import Path

from wikidot_admin_bridge import (
    build_bundle_from_exports,
    parse_wikidot_bans_html,
    parse_wikidot_settings_json,
)

SAMPLE_BANS_HTML = """
<table class="table">
  <tr><th>User</th><th>Reason</th><th>Expires</th><th>By</th></tr>
  <tr>
    <td><a href="#" onclick="WIKIDOT.page.listeners.userInfo(42001); return false;">SpammerA</a></td>
    <td>Link spam</td>
    <td>2027-01-15</td>
    <td>AdminOne</td>
  </tr>
  <tr>
    <td><a href="#" onclick="WIKIDOT.page.listeners.userInfo(42002); return false;">VandalB</a></td>
    <td>Blanking pages</td>
    <td>permanent</td>
    <td>ModTwo</td>
  </tr>
</table>
"""


class WikidotAdminBridgeTest(unittest.TestCase):
    def test_parse_wikidot_bans_html(self) -> None:
        bans = parse_wikidot_bans_html(SAMPLE_BANS_HTML)
        self.assertEqual(len(bans), 2)
        self.assertEqual(bans[0].username, "SpammerA")
        self.assertEqual(bans[0].wikidot_user_id, 42001)
        self.assertEqual(bans[0].banned_until, "2027-01-15")
        self.assertEqual(bans[0].banned_by, "AdminOne")
        self.assertEqual(bans[1].username, "VandalB")
        self.assertIsNone(bans[1].banned_until)

    def test_parse_wikidot_settings_and_build_bundle(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            settings_file = root / "settings.json"
            bans_file = root / "bans.html"
            settings_file.write_text(
                json.dumps(
                    {
                        "title": "SCP Foundation",
                        "subtitle": "Secure, Contain, Protect",
                        "access_policy": "apply",
                        "enable_data_forms": True,
                    }
                ),
                encoding="utf-8",
            )
            bans_file.write_text(SAMPLE_BANS_HTML, encoding="utf-8")

            bundle = build_bundle_from_exports(
                site_id=12,
                settings_json_path=settings_file,
                bans_html_path=bans_file,
                dry_run=True,
            )
            payload = bundle.to_payload()
            self.assertEqual(payload["site_id"], 12)
            self.assertTrue(payload["dry_run"])
            self.assertEqual(payload["settings"]["name"], "SCP Foundation")
            self.assertEqual(payload["settings"]["tagline"], "Secure, Contain, Protect")
            self.assertEqual(len(payload["bans"]), 2)

    def test_settings_parser_omits_none_fields(self) -> None:
        snap = parse_wikidot_settings_json({"title": "Wiki"})
        self.assertEqual(snap.to_payload(), {"name": "Wiki"})


if __name__ == "__main__":
    unittest.main()
