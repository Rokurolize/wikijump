"""Unit tests for WikiComma site/page importer and incremental backup synchronizer."""

from __future__ import annotations

import json
import sys
import tarfile
import tempfile
import threading
import unittest
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from typing import Any, Self

IMPORTER_DIR = Path(__file__).resolve().parent
if str(IMPORTER_DIR) not in sys.path:
    sys.path.insert(0, str(IMPORTER_DIR))

import import_wikicomma_site
import import_wikidot_pages
import sync_wikicomma_backups
from deepwell_common import Deepwell
from wikicomma import (
    SYNC_MANIFEST_FILENAME,
    WikicommaSiteImporter,
    load_site_dump,
    sha256_bytes,
    sync_wikicomma_backup,
)


def _create_sample_site_dump(root: Path) -> Path:
    root.mkdir(parents=True, exist_ok=True)
    (root / "pages").mkdir(exist_ok=True)
    (root / "files" / "start").mkdir(parents=True, exist_ok=True)

    logo_bytes = b"PNG-MOCK-LOGO-BYTES"
    logo_path = root / "files" / "start" / "logo.png"
    logo_path.write_bytes(logo_bytes)

    (root / "site.json").write_text(
        json.dumps(
            {
                "site_id": 5001,
                "created_at": "2020-01-01T00:00:00Z",
                "name": "Sample Wiki",
                "slug": "sample-wiki",
                "tagline": "A sample dumped site",
                "description": "Fixture for WikiComma importer tests",
                "license": "cc-by-sa-3.0",
                "locale": "en",
                "meta_tags": [{"name": "description", "content": "Sample"}],
            }
        ),
        encoding="utf-8",
    )

    (root / "users.json").write_text(
        json.dumps(
            [
                {
                    "user_id": 1001,
                    "created_at": "2019-06-01T00:00:00Z",
                    "fetched_at": "2026-01-01T00:00:00Z",
                    "deleted": False,
                    "name": "Author One",
                    "slug": "author-one",
                    "karma": 3,
                    "is_pro": True,
                }
            ]
        ),
        encoding="utf-8",
    )

    (root / "roster.json").write_text(
        json.dumps(
            {
                "fetched_at": "2026-01-01T00:00:00Z",
                "master_admin_user_id": 1001,
                "members": [
                    {
                        "user_id": 1001,
                        "joined_at": "2020-01-01T00:00:00Z",
                        "roles": ["admin"],
                    }
                ],
            }
        ),
        encoding="utf-8",
    )

    (root / "pages" / "start.json").write_text(
        json.dumps(
            {
                "page_id": 10,
                "created_at": "2020-01-02T00:00:00Z",
                "slug": "start",
                "locked": False,
                "meta_tags": [{"name": "robots", "content": "index"}],
                "revisions": [
                    {
                        "revision_id": 100,
                        "revision_number": 0,
                        "revision_type": "create",
                        "created_at": "2020-01-02T00:00:00Z",
                        "user_id": 1001,
                        "wikitext": "Welcome to Sample Wiki",
                        "comments": "Initial page",
                        "title": "Welcome",
                        "slug": "start",
                        "tags": ["hub"],
                    },
                    {
                        "revision_id": 101,
                        "revision_number": 1,
                        "revision_type": "regular",
                        "created_at": "2020-01-03T00:00:00Z",
                        "user_id": 1001,
                        "wikitext": "Welcome to Sample Wiki (v2)",
                        "comments": "Updated intro",
                        "title": "Welcome",
                        "slug": "start",
                        "tags": ["hub", "featured"],
                    },
                ],
                "votes": {
                    "rating_system": "points",
                    "votes": [{"user_id": 1001, "value": 1}],
                },
                "files": [
                    {
                        "name": "logo.png",
                        "size": len(logo_bytes),
                        "sha256": sha256_bytes(logo_bytes),
                        "user_id": 1001,
                        "created_at": "2020-01-02T01:00:00Z",
                    }
                ],
            }
        ),
        encoding="utf-8",
    )

    (root / "pages" / "about.json").write_text(
        json.dumps(
            {
                "page_id": 11,
                "created_at": "2020-01-04T00:00:00Z",
                "slug": "about",
                "locked": True,
                "revisions": [
                    {
                        "revision_id": 110,
                        "revision_number": 0,
                        "revision_type": "create",
                        "created_at": "2020-01-04T00:00:00Z",
                        "user_id": 1001,
                        "wikitext": "About this wiki",
                        "comments": "",
                        "title": "About",
                        "slug": "about",
                        "tags": [],
                    }
                ],
            }
        ),
        encoding="utf-8",
    )
    return root


class _MockDeepwellServer:
    def __init__(self) -> None:
        self.calls: list[tuple[str, dict[str, Any]]] = []
        self.auth_headers: list[str | None] = []
        calls = self.calls
        auth_headers = self.auth_headers

        class Handler(BaseHTTPRequestHandler):
            def do_POST(self) -> None:
                length = int(self.headers.get("Content-Length", "0"))
                raw = self.rfile.read(length)
                payload = json.loads(raw.decode("utf-8"))
                method = payload["method"]
                params = payload["params"]
                calls.append((method, params))
                auth_headers.append(self.headers.get("Authorization"))

                result: Any
                if method == "import_wikidot_site":
                    result = {"site_id": params["site_id"]}
                elif method == "import_wikidot_user":
                    result = {"user_id": params["user_id"]}
                elif method == "import_wikidot_site_roster":
                    result = {
                        "site_id": params["site_id"],
                        "members_created": len(params["members"]),
                    }
                elif method == "import_wikidot_wikicomma_page":
                    result = {
                        "site_id": params["site_id"],
                        "page_id": params["page_id"],
                        "page_created": True,
                        "revisions_imported": len(params["revisions"]),
                        "revisions_skipped": 0,
                        "meta_tags_stored": len(params["meta_tags"]),
                        "votes_inserted": 0
                        if params["votes"] is None
                        else len(params["votes"]["votes"]),
                    }
                elif method == "import_wikidot_page":
                    result = {
                        "site_id": params["site_id"],
                        "page_id": params["page_id"],
                    }
                elif method == "import_wikidot_page_revision":
                    result = {
                        "site_id": params["site_id"],
                        "page_id": params["page_id"],
                        "page_revision_id": params["revision_id"],
                        "page_revision_number": params["revision_number"],
                    }
                elif method == "import_wikidot_page_votes":
                    result = {
                        "site_id": params["site_id"],
                        "page_id": params["page_id"],
                        "inserted": len(params["votes"]),
                        "unchanged": 0,
                    }
                elif method == "import_wikidot_file":
                    result = {
                        "site_id": params["site_id"],
                        "page_id": params["page_id"],
                        "file_id": 1,
                        "file_revision_id": 1,
                        "file_revision_number": 0,
                    }
                else:
                    result = {}

                body = json.dumps(
                    {"jsonrpc": "2.0", "id": payload["id"], "result": result}
                ).encode("utf-8")
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, format: str, *args: Any) -> None:
                return None

        self._server = HTTPServer(("127.0.0.1", 0), Handler)
        self.port = self._server.server_address[1]
        self._thread = threading.Thread(target=self._server.serve_forever, daemon=True)

    def __enter__(self) -> Self:
        self._thread.start()
        return self

    def __exit__(self, *args: object) -> None:
        self._server.shutdown()
        self._server.server_close()
        self._thread.join(timeout=5)


class WikicommaImporterTests(unittest.TestCase):
    def test_import_sample_dumped_site_end_to_end(self) -> None:
        with tempfile.TemporaryDirectory() as tmp_str, _MockDeepwellServer() as server:
            tmp = Path(tmp_str)
            dump_dir = _create_sample_site_dump(tmp / "sample-dump")
            checkpoint = tmp / "checkpoint.json"

            deepwell = Deepwell("127.0.0.1", server.port, token="test-secret-token")
            importer = WikicommaSiteImporter(deepwell)
            dump = load_site_dump(dump_dir)
            report = importer.import_site_dump(dump, checkpoint_path=checkpoint)

            self.assertEqual(report.site_id, 5001)
            self.assertEqual(report.site_slug, "sample-wiki")
            self.assertEqual(report.users_imported, 1)
            self.assertTrue(report.roster_synced)
            self.assertEqual(report.pages_imported, 2)
            self.assertEqual(report.revisions_imported, 3)
            self.assertEqual(report.files_imported, 1)
            self.assertEqual(report.votes_inserted, 1)

            methods = [method for method, _ in server.calls]
            self.assertEqual(
                methods,
                [
                    "import_wikidot_site",
                    "import_wikidot_user",
                    "import_wikidot_site_roster",
                    "import_wikidot_wikicomma_page",
                    "import_wikidot_file",
                    "import_wikidot_wikicomma_page",
                ],
            )
            self.assertTrue(
                all(h == "Bearer test-secret-token" for h in server.auth_headers)
            )

            # Resuming with the same checkpoint skips already-completed pages
            server.calls.clear()
            resumed = importer.import_site_dump(dump, checkpoint_path=checkpoint)
            self.assertEqual(resumed.pages_imported, 0)
            self.assertEqual(resumed.pages_skipped, 2)

    def test_import_sample_site_from_tar_archive_cli(self) -> None:
        with tempfile.TemporaryDirectory() as tmp_str, _MockDeepwellServer() as server:
            tmp = Path(tmp_str)
            dump_dir = _create_sample_site_dump(tmp / "sample-dump")
            archive_path = tmp / "sample-dump.tar.gz"
            with tarfile.open(archive_path, "w:gz") as archive:
                archive.add(dump_dir, arcname="sample-dump")

            rc = import_wikicomma_site.main(
                ["--host", "127.0.0.1", "--port", str(server.port), str(archive_path)]
            )
            self.assertEqual(rc, 0)
            methods = [method for method, _ in server.calls]
            self.assertIn("import_wikidot_site", methods)
            self.assertEqual(methods.count("import_wikidot_wikicomma_page"), 2)

    def test_import_wikidot_pages_cli_slug_filter_and_per_revision_mode(self) -> None:
        with tempfile.TemporaryDirectory() as tmp_str, _MockDeepwellServer() as server:
            tmp = Path(tmp_str)
            dump_dir = _create_sample_site_dump(tmp / "sample-dump")

            rc = import_wikidot_pages.main(
                [
                    "--host",
                    "127.0.0.1",
                    "--port",
                    str(server.port),
                    "--site-id",
                    "5001",
                    "--slug",
                    "start",
                    "--per-revision-rpc",
                    str(dump_dir),
                ]
            )
            self.assertEqual(rc, 0)
            methods = [method for method, _ in server.calls]
            self.assertEqual(
                methods,
                [
                    "import_wikidot_page",
                    "import_wikidot_page_revision",
                    "import_wikidot_page_revision",
                    "import_wikidot_page_votes",
                    "import_wikidot_file",
                ],
            )

    def test_incremental_wikicomma_backup_sync_and_prune(self) -> None:
        with tempfile.TemporaryDirectory() as tmp_str, _MockDeepwellServer() as server:
            tmp = Path(tmp_str)
            source = _create_sample_site_dump(tmp / "source")
            stale_file = source / "files" / "about" / "stale.txt"
            stale_file.parent.mkdir(parents=True, exist_ok=True)
            stale_file.write_text("obsolete", encoding="utf-8")
            target = tmp / "mirror"

            # Initial sync copies everything
            first = sync_wikicomma_backup(source, target)
            self.assertEqual(len(first.added), 7)
            self.assertEqual(first.updated, [])
            self.assertEqual(first.removed, [])
            self.assertTrue((target / SYNC_MANIFEST_FILENAME).is_file())

            # Re-sync with no changes is a no-op
            second = sync_wikicomma_backup(source, target)
            self.assertTrue(second.is_empty)
            self.assertEqual(second.unchanged, 7)

            # Mutate one page and delete one stale file in source, then sync with --prune and --apply-to-deepwell
            about_path = source / "pages" / "about.json"
            about_data = json.loads(about_path.read_text(encoding="utf-8"))
            about_data["revisions"].append(
                {
                    "revision_id": 111,
                    "revision_number": 1,
                    "revision_type": "regular",
                    "created_at": "2020-01-05T00:00:00Z",
                    "user_id": 1001,
                    "wikitext": "About this wiki (updated)",
                    "comments": "Edit",
                    "title": "About",
                    "slug": "about",
                    "tags": ["info"],
                }
            )
            about_path.write_text(json.dumps(about_data), encoding="utf-8")
            stale_file.unlink()

            rc = sync_wikicomma_backups.main(
                [
                    "--prune",
                    "--apply-to-deepwell",
                    "--host",
                    "127.0.0.1",
                    "--port",
                    str(server.port),
                    str(source),
                    str(target),
                ]
            )
            self.assertEqual(rc, 0)
            self.assertFalse((target / "files" / "about" / "stale.txt").exists())
            # Only the updated page ("about") was pushed to Deepwell
            pushed_slugs = [
                params["slug"]
                for method, params in server.calls
                if method == "import_wikidot_wikicomma_page"
            ]
            self.assertEqual(pushed_slugs, ["about"])


if __name__ == "__main__":
    unittest.main()
