"""Offline unit tests for Wikidot importer helpers and standalone scripts."""

from __future__ import annotations

import contextlib
import csv
import io
import json
import logging
import lzma
import os
import runpy
import shlex
import sqlite3
import subprocess
import sys
import tarfile
import tempfile
import threading
import unittest
from datetime import UTC, date, datetime
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from typing import Any, Self, cast
from unittest import mock

import requests

IMPORTER_DIR = Path(__file__).resolve().parent
if str(IMPORTER_DIR) not in sys.path:
    sys.path.insert(0, str(IMPORTER_DIR))

import deepwell_common
import import_missing_wikidot_users
import import_wikidot_pages
import import_wikidot_users_and_avatars
import log_common
import wikicomma
from deepwell_common import (
    Deepwell,
    DeepwellError,
    ImportDeletedUser,
    ImportExistingUser,
    ImportFileData,
    ImportMetaTagData,
    ImportPageData,
    ImportPageRevisionData,
    ImportPageVoteData,
    ImportPageVotesData,
    ImportSiteData,
    ImportSiteMemberData,
    ImportSiteRosterData,
    ImportUserData,
    ImportWikicommaPageData,
    JsonrpcError,
    UploadBlobData,
    map_null,
    remap_connection,
    remap_connection_for_s3,
)


class _RawHttpResponse:
    def __init__(
        self,
        status: int,
        body: bytes,
        content_type: str = "application/json",
    ) -> None:
        self.status = status
        self.body = body
        self.content_type = content_type


class _RpcError:
    def __init__(self, error: dict[str, Any]) -> None:
        self.error = error


_MISSING = object()


class _MockDeepwellServer:
    def __init__(self) -> None:
        self.calls: list[tuple[str, dict[str, Any]]] = []
        self.request_ids: list[int] = []
        self.auth_headers: list[str | None] = []
        self.put_requests: list[tuple[str, dict[str, str], bytes]] = []
        self.put_status = 200
        self.responses: dict[str, Any] = {}
        server = self

        class Handler(BaseHTTPRequestHandler):
            def do_POST(self) -> None:
                length = int(self.headers.get("Content-Length", "0"))
                raw = self.rfile.read(length)
                payload = json.loads(raw.decode("utf-8"))
                method = payload["method"]
                params = payload["params"]
                server.calls.append((method, params))
                server.request_ids.append(payload["id"])
                server.auth_headers.append(self.headers.get("Authorization"))

                response = server.responses.get(method, _MISSING)
                if isinstance(response, _RawHttpResponse):
                    self._send(
                        response.status,
                        response.body,
                        response.content_type,
                    )
                    return
                if isinstance(response, _RpcError):
                    body = json.dumps(
                        {
                            "jsonrpc": "2.0",
                            "id": payload["id"],
                            "error": response.error,
                        }
                    ).encode("utf-8")
                    self._send(200, body, "application/json")
                    return

                if response is _MISSING:
                    result = server.default_result(method, params)
                elif callable(response):
                    result = response(params)
                else:
                    result = response

                body = json.dumps(
                    {
                        "jsonrpc": "2.0",
                        "id": payload["id"],
                        "result": result,
                    }
                ).encode("utf-8")
                self._send(200, body, "application/json")

            def do_PUT(self) -> None:
                length = int(self.headers.get("Content-Length", "0"))
                raw = self.rfile.read(length)
                headers = {key.lower(): value for key, value in self.headers.items()}
                server.put_requests.append((self.path, headers, raw))
                status = server.put_status
                body = b"" if status < 400 else b"upload failed"
                self.send_response(status)
                if body:
                    self.send_header("Content-Type", "text/plain")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def _send(self, status: int, body: bytes, content_type: str) -> None:
                self.send_response(status)
                self.send_header("Content-Type", content_type)
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, format: str, *args: Any) -> None:
                return None

        self._server = HTTPServer(("127.0.0.1", 0), Handler)
        self.port = self._server.server_address[1]
        self._thread = threading.Thread(target=self._server.serve_forever, daemon=True)

    def default_result(self, method: str, params: dict[str, Any]) -> Any:
        match method:
            case "blob_upload":
                return {
                    "pending_blob_id": "blob-1",
                    "presign_url": f"http://files:{self.port}/upload/blob-1",
                }
            case "user_get":
                return None
            case "import_wikidot_user":
                return {"user_id": params["user_id"]}
            case "import_wikidot_site":
                return {"site_id": params["site_id"]}
            case "import_wikidot_site_roster":
                return {
                    "site_id": params["site_id"],
                    "members_created": len(params["members"]),
                }
            case "import_wikidot_page":
                return {
                    "site_id": params["site_id"],
                    "page_id": params["page_id"],
                }
            case "import_wikidot_page_revision":
                return {
                    "site_id": params["site_id"],
                    "page_id": params["page_id"],
                    "revision_id": params["revision_id"],
                }
            case "import_wikidot_wikicomma_page":
                votes = params.get("votes")
                return {
                    "site_id": params["site_id"],
                    "page_id": params["page_id"],
                    "page_created": True,
                    "revisions_imported": len(params["revisions"]),
                    "revisions_skipped": 0,
                    "meta_tags_stored": len(params.get("meta_tags", [])),
                    "votes_inserted": 0 if votes is None else len(votes["votes"]),
                }
            case "import_wikidot_file":
                return {
                    "site_id": params["site_id"],
                    "page_id": params["page_id"],
                    "file_id": 1,
                    "file_revision_id": 1,
                    "file_revision_number": 0,
                }
            case "import_wikidot_page_votes":
                return {
                    "site_id": params["site_id"],
                    "page_id": params["page_id"],
                    "inserted": len(params["votes"]),
                    "unchanged": 0,
                }
            case "import_wikidot_page_meta_tags":
                return {
                    "site_id": params["site_id"],
                    "page_id": params["page_id"],
                }
            case _:
                return {}

    def __enter__(self) -> Self:
        self._thread.start()
        return self

    def __exit__(self, *args: object) -> None:
        self._server.shutdown()
        self._server.server_close()
        self._thread.join(timeout=5)


def _create_pages_dump(root: Path) -> Path:
    root.mkdir(parents=True, exist_ok=True)
    pages_dir = root / "pages"
    pages_dir.mkdir()
    for index, slug in enumerate(("alpha", "beta", "gamma")):
        page_id = 10 + index
        revision_id = 100 + index
        page_data: dict[str, Any] = {
            "page_id": page_id,
            "created_at": f"2020-01-0{index + 2}T00:00:00Z",
            "slug": slug,
            "locked": index == 0,
            "meta_tags": [{"name": "robots", "content": "index"}],
            "revisions": [
                {
                    "revision_id": revision_id,
                    "revision_number": 0,
                    "revision_type": "create",
                    "created_at": f"2020-01-0{index + 2}T00:00:00Z",
                    "user_id": 1001,
                    "wikitext": f"Page {slug}",
                    "comments": "Initial",
                    "title": slug.title(),
                    "slug": slug,
                    "tags": ["tag"],
                }
            ],
        }
        if index == 0:
            file_path = root / "files" / slug / f"{slug}.txt"
            file_path.parent.mkdir(parents=True)
            file_path.write_bytes(f"content-{slug}".encode())
            page_data["votes"] = {
                "rating_system": "points",
                "votes": [{"user_id": 1001, "value": 1}],
            }
            page_data["files"] = [
                {
                    "name": f"{slug}.txt",
                    "user_id": 1001,
                    "created_at": "2020-01-02T01:00:00Z",
                }
            ]
        (pages_dir / f"{slug}.json").write_text(
            json.dumps(page_data),
            encoding="utf-8",
        )
    return root


def _init_avatar_store(root: Path) -> None:
    root.mkdir(parents=True, exist_ok=True)
    (root / "files").mkdir(exist_ok=True)
    connection = sqlite3.connect(root / "avatars.db")
    try:
        connection.execute(
            "CREATE TABLE avatars (user_id INTEGER, avatar_md5_hash TEXT)"
        )
        connection.commit()
    finally:
        connection.close()


def _insert_avatar(
    root: Path,
    user_id: int,
    md5_hash: str | None,
    *,
    blob: bytes = b"",
    content_type: str = "image/png",
    write_files: bool = True,
) -> None:
    connection = sqlite3.connect(root / "avatars.db")
    try:
        connection.execute(
            "INSERT INTO avatars (user_id, avatar_md5_hash) VALUES (?, ?)",
            (user_id, md5_hash),
        )
        connection.commit()
    finally:
        connection.close()
    if md5_hash is not None and write_files:
        files_dir = root / "files"
        files_dir.mkdir(exist_ok=True)
        (files_dir / md5_hash).write_bytes(blob)
        (files_dir / f"{md5_hash}.content-type").write_text(
            content_type,
            encoding="utf-8",
        )


def _wikicomma_user_record(
    user_id: int,
    name: str,
    slug: str,
    extra: dict[str, Any] | None = None,
) -> dict[str, Any]:
    record: dict[str, Any] = {
        "user_id": user_id,
        "full_name": name,
        "username": slug,
        "wikidot_user_since": 1600000000,
        "account_type": "Free",
        "activity": 1,
        "fetched_at": 1700000000000,
    }
    if extra:
        record.update(extra)
    return record


def _user_request(**overrides: Any) -> ImportUserData:
    values: dict[str, Any] = {
        "user_id": 501,
        "created_at": datetime(2020, 1, 2, 3, 4, 5, tzinfo=UTC),
        "fetched_at": datetime(2026, 1, 2, 3, 4, 5, tzinfo=UTC),
        "wikidot_user_type": ImportExistingUser("Alice", "alice"),
        "avatar_uploaded_blob_id": "blob-1",
        "real_name": "Alice Real",
        "gender": "female",
        "birthday": date(1990, 5, 6),
        "location": "Somewhere",
        "biography": "Bio",
        "website": "https://example.invalid/alice",
        "karma": 4,
        "is_pro": True,
        "upsert": True,
        "delete_old_if_same_name": True,
        "importing_user_id": -2,
        "ip_address": "127.0.0.255",
    }
    values.update(overrides)
    return ImportUserData(**values)


class DeepwellUtilityTests(unittest.TestCase):
    def test_map_null_skips_callback_for_none(self) -> None:
        callback = mock.Mock(return_value="unused")
        self.assertIsNone(map_null(None, callback))
        callback.assert_not_called()
        self.assertEqual(map_null(5, lambda value: value + 1), 6)

    def test_remap_connection_maps_and_restores_on_exit_and_error(self) -> None:
        original = mock.Mock(return_value="socket")

        with mock.patch.object(
            deepwell_common.connection, "create_connection", original
        ):
            self.assertIs(deepwell_common.connection.create_connection, original)

            with remap_connection(
                lambda host, port: (
                    ("localhost", port) if host == "files" else (host, port)
                )
            ):
                wrapped = deepwell_common.connection.create_connection
                self.assertIsNot(wrapped, original)
                self.assertEqual(
                    wrapped(("files", 9000), timeout=5, source_address=None),
                    "socket",
                )
                original.assert_called_once_with(
                    ("localhost", 9000),
                    timeout=5,
                    source_address=None,
                )
                self.assertEqual(wrapped(("db", 2747)), "socket")
                self.assertEqual(original.call_args.args[0], ("db", 2747))

            self.assertIs(deepwell_common.connection.create_connection, original)

            with (
                self.assertRaises(RuntimeError),
                remap_connection(lambda host, port: (host, port)),
            ):
                raise RuntimeError("boom")
            self.assertIs(deepwell_common.connection.create_connection, original)

    def test_remap_connection_for_s3_rewrites_only_files_host(self) -> None:
        original = mock.Mock(return_value="socket")
        with (
            mock.patch.object(
                deepwell_common.connection, "create_connection", original
            ),
            remap_connection_for_s3(),
        ):
            wrapped = deepwell_common.connection.create_connection
            wrapped(("files", 8080))
            wrapped(("storage.example.invalid", 443))
        self.assertEqual(
            original.call_args_list,
            [
                mock.call(("localhost", 8080)),
                mock.call(("storage.example.invalid", 443)),
            ],
        )

    def test_deepwell_error_prefers_call_trace_and_falls_back_to_message(self) -> None:
        error_data: JsonrpcError = {
            "code": -32000,
            "message": "fallback message",
            "data": {
                "call_trace": "trace line 1\ntrace line 2",
                "code_trace": "code trace",
                "extra": None,
            },
        }
        error = DeepwellError(error_data)
        self.assertEqual(
            str(error),
            "Request failure (with trace):\ntrace line 1\ntrace line 2",
        )
        self.assertIs(error.error_data, error_data)

        fallback_cases = [
            cast(
                JsonrpcError,
                {
                    "code": -32000,
                    "message": "fallback message",
                    "data": "plain details",
                },
            ),
            cast(
                JsonrpcError,
                {
                    "code": -32000,
                    "message": "fallback message",
                    "data": None,
                },
            ),
            cast(
                JsonrpcError,
                {
                    "code": -32000,
                    "message": "fallback message",
                    "data": {"code_trace": "only code"},
                },
            ),
        ]
        for fallback_data in fallback_cases:
            fallback = DeepwellError(fallback_data)
            self.assertEqual(str(fallback), "fallback message")

    def test_deepwell_init_token_precedence_and_endpoint(self) -> None:
        with mock.patch.dict(os.environ, {}, clear=True):
            plain = Deepwell("example.local", 2747)
            try:
                self.assertEqual(
                    plain.endpoint,
                    "http://example.local:2747/jsonrpc",
                )
                self.assertNotIn("Authorization", plain.session.headers)
            finally:
                plain.session.close()

            explicit = Deepwell("example.local", 2747, token="explicit-token")
            try:
                self.assertEqual(
                    explicit.session.headers["Authorization"],
                    "Bearer explicit-token",
                )
            finally:
                explicit.session.close()

            empty = Deepwell("example.local", 2747, token="")
            try:
                self.assertNotIn("Authorization", empty.session.headers)
            finally:
                empty.session.close()

            with mock.patch.dict(
                os.environ,
                {"DEEPWELL_RPC_TOKEN": "env-token"},
                clear=True,
            ):
                from_env = Deepwell("example.local", 2747)
                try:
                    self.assertEqual(
                        from_env.session.headers["Authorization"],
                        "Bearer env-token",
                    )
                finally:
                    from_env.session.close()

                override = Deepwell("example.local", 2747, token="explicit-token")
                try:
                    self.assertEqual(
                        override.session.headers["Authorization"],
                        "Bearer explicit-token",
                    )
                finally:
                    override.session.close()

    def test_deepwell_request_loopback_success_errors_and_user_lookup(self) -> None:
        with _MockDeepwellServer() as server:
            server.responses["echo"] = lambda params: {"echo": params}
            server.responses["user_get"] = lambda params: (
                None if params["user"] == 404 else {"user_id": params["user"]}
            )
            server.responses["fail"] = _RpcError(
                {
                    "code": -32000,
                    "message": "boom",
                    "data": {
                        "call_trace": "trace-line",
                        "code_trace": "code-line",
                        "extra": None,
                    },
                }
            )
            server.responses["unexpected"] = _RawHttpResponse(
                200,
                json.dumps({"jsonrpc": "2.0", "result": 5}).encode("utf-8"),
            )
            server.responses["http_error"] = _RawHttpResponse(
                500,
                b"server error",
                "text/plain",
            )

            deepwell = Deepwell("127.0.0.1", server.port, token="secret-token")
            try:
                self.assertEqual(
                    deepwell.request("echo", {"a": 1}, id=7),
                    {"echo": {"a": 1}},
                )
                self.assertEqual(server.calls[-1], ("echo", {"a": 1}))
                self.assertEqual(server.request_ids[-1], 7)
                self.assertEqual(server.auth_headers[-1], "Bearer secret-token")

                self.assertEqual(deepwell.get_user(42001), {"user_id": 42001})
                self.assertTrue(deepwell.user_exists(42001))
                self.assertIsNone(deepwell.get_user(404))
                self.assertFalse(deepwell.user_exists(404))

                with self.assertRaises(DeepwellError) as caught:
                    deepwell.request("fail", {})
                self.assertEqual(
                    str(caught.exception),
                    "Request failure (with trace):\ntrace-line",
                )

                with self.assertRaises(requests.HTTPError):
                    deepwell.request("http_error", {})

                with self.assertRaisesRegex(
                    ValueError,
                    "^Unexpected JSONRPC response:",
                ):
                    deepwell.request("unexpected", {})
            finally:
                deepwell.session.close()

    def test_upload_blob_streams_through_s3_host_remap_and_raises_on_put_error(
        self,
    ) -> None:
        blob = b"avatar-bytes"
        with _MockDeepwellServer() as server:
            deepwell = Deepwell("127.0.0.1", server.port, token="tok")
            try:
                blob_id = deepwell.upload_blob(
                    UploadBlobData(
                        uploading_user_id=-2,
                        blob=blob,
                        mime_type="image/png",
                    )
                )
                self.assertEqual(blob_id, "blob-1")
                self.assertEqual(
                    server.calls[0],
                    (
                        "blob_upload",
                        {"user_id": -2, "blob_size": len(blob)},
                    ),
                )
                self.assertEqual(len(server.put_requests), 1)
                path, headers, body = server.put_requests[0]
                self.assertEqual(path, "/upload/blob-1")
                self.assertEqual(headers["content-type"], "image/png")
                self.assertEqual(body, blob)

                server.put_status = 500
                with self.assertRaises(requests.HTTPError):
                    deepwell.upload_blob(
                        UploadBlobData(
                            uploading_user_id=-2,
                            blob=blob,
                            mime_type="image/png",
                        )
                    )
            finally:
                deepwell.session.close()

    def test_import_user_extant_deleted_and_output_validation(self) -> None:
        deepwell = Deepwell("127.0.0.1", 1)
        try:
            user = _user_request()
            expected_payload = {
                "user_id": 501,
                "created_at": "2020-01-02T03:04:05+00:00",
                "fetched_at": "2026-01-02T03:04:05+00:00",
                "avatar_uploaded_blob_id": "blob-1",
                "real_name": "Alice Real",
                "gender": "female",
                "birthday": "1990-05-06",
                "location": "Somewhere",
                "biography": "Bio",
                "website": "https://example.invalid/alice",
                "karma": 4,
                "is_pro": True,
                "upsert": True,
                "delete_old_if_same_name": True,
                "importing_user_id": -2,
                "ip_address": "127.0.0.255",
                "user_type": "extant",
                "name": "Alice",
                "slug": "alice",
            }

            with mock.patch.object(
                deepwell,
                "request",
                return_value={"user_id": 501},
            ) as request:
                self.assertEqual(deepwell.import_user(user, index=7), 501)
                request.assert_called_once_with("import_wikidot_user", expected_payload)

                deleted_user = user._replace(
                    user_id=502,
                    wikidot_user_type=ImportDeletedUser(),
                    birthday=None,
                    avatar_uploaded_blob_id=None,
                )
                deleted_payload = {
                    key: value
                    for key, value in expected_payload.items()
                    if key not in ("name", "slug")
                }
                deleted_payload.update(
                    user_id=502,
                    birthday=None,
                    avatar_uploaded_blob_id=None,
                    user_type="deleted",
                )
                request.reset_mock()
                request.return_value = {"user_id": 502}
                self.assertEqual(deepwell.import_user(deleted_user), 502)
                request.assert_called_once_with(
                    "import_wikidot_user",
                    deleted_payload,
                )

                request.reset_mock()
                request.return_value = {"user_id": 999}
                with self.assertRaisesRegex(
                    AssertionError,
                    "User ID doesn't match output",
                ):
                    deepwell.import_user(user)

                request.return_value = {"other": 1}
                with self.assertRaisesRegex(
                    ValueError,
                    "Unexpected success output from import_wikidot_user",
                ):
                    deepwell.import_user(user)
        finally:
            deepwell.session.close()

    def test_import_site_payload_and_output_validation(self) -> None:
        deepwell = Deepwell("127.0.0.1", 1)
        try:
            site = ImportSiteData(
                site_id=12,
                created_at=datetime(2020, 1, 2, 3, 4, 5, tzinfo=UTC),
                name="Sample",
                slug="sample",
                tagline="Tag",
                description="Desc",
                license="cc-by-sa-3.0",
                locale="en",
                ip_address="127.0.0.255",
                meta_tags=(
                    ImportMetaTagData("description", "Sample desc"),
                    ImportMetaTagData("robots", "index"),
                ),
            )
            expected_payload = {
                "site_id": 12,
                "created_at": "2020-01-02T03:04:05+00:00",
                "name": "Sample",
                "slug": "sample",
                "tagline": "Tag",
                "description": "Desc",
                "license": "cc-by-sa-3.0",
                "locale": "en",
                "ip_address": "127.0.0.255",
                "meta_tags": [
                    {"name": "description", "content": "Sample desc"},
                    {"name": "robots", "content": "index"},
                ],
            }
            with mock.patch.object(
                deepwell,
                "request",
                return_value={"site_id": 12},
            ) as request:
                self.assertEqual(deepwell.import_site(site), 12)
                request.assert_called_once_with("import_wikidot_site", expected_payload)

                request.return_value = {"site_id": 13}
                with self.assertRaisesRegex(
                    AssertionError,
                    "Site ID doesn't match output",
                ):
                    deepwell.import_site(site)

                request.return_value = {"other": 12}
                with self.assertRaisesRegex(
                    ValueError,
                    "Unexpected output from import_wikidot_site",
                ):
                    deepwell.import_site(site)
        finally:
            deepwell.session.close()

    def test_import_site_roster_payload_and_type_validation(self) -> None:
        deepwell = Deepwell("127.0.0.1", 1)
        try:
            roster = ImportSiteRosterData(
                site_id=12,
                fetched_at=datetime(2026, 1, 2, 3, 4, 5, tzinfo=UTC),
                master_admin_user_id=1001,
                members=(
                    ImportSiteMemberData(
                        user_id=1001,
                        joined_at=datetime(2020, 1, 1, tzinfo=UTC),
                        roles=("admin", "moderator"),
                    ),
                    ImportSiteMemberData(
                        user_id=1002,
                        joined_at=datetime(2020, 2, 1, tzinfo=UTC),
                    ),
                ),
                importing_user_id=-2,
                ip_address="127.0.0.255",
            )
            expected_payload = {
                "site_id": 12,
                "fetched_at": "2026-01-02T03:04:05+00:00",
                "master_admin_user_id": 1001,
                "members": [
                    {
                        "user_id": 1001,
                        "joined_at": "2020-01-01T00:00:00+00:00",
                        "roles": ["admin", "moderator"],
                    },
                    {
                        "user_id": 1002,
                        "joined_at": "2020-02-01T00:00:00+00:00",
                        "roles": [],
                    },
                ],
                "importing_user_id": -2,
                "ip_address": "127.0.0.255",
            }
            output = {"site_id": 12, "members_created": 2}
            with mock.patch.object(
                deepwell,
                "request",
                return_value=output,
            ) as request:
                self.assertEqual(deepwell.import_site_roster(roster), output)
                request.assert_called_once_with(
                    "import_wikidot_site_roster",
                    expected_payload,
                )

                request.return_value = []
                with self.assertRaisesRegex(
                    TypeError,
                    "Unexpected output from import_wikidot_site_roster",
                ):
                    deepwell.import_site_roster(roster)
        finally:
            deepwell.session.close()

    def test_import_page_payload_and_output_validation(self) -> None:
        deepwell = Deepwell("127.0.0.1", 1)
        try:
            page = ImportPageData(
                page_id=10,
                site_id=12,
                created_at=datetime(2020, 1, 2, tzinfo=UTC),
                slug="start",
                locked=True,
                discussion_thread_id=None,
                ip_address="127.0.0.255",
                meta_tags=(ImportMetaTagData("robots", "noindex"),),
            )
            expected_payload = {
                "page_id": 10,
                "site_id": 12,
                "created_at": "2020-01-02T00:00:00+00:00",
                "slug": "start",
                "locked": True,
                "discussion_thread_id": None,
                "ip_address": "127.0.0.255",
                "meta_tags": [{"name": "robots", "content": "noindex"}],
            }
            with mock.patch.object(
                deepwell,
                "request",
                return_value={"site_id": "12", "page_id": "10"},
            ) as request:
                self.assertEqual(deepwell.import_page(page), (12, 10))
                request.assert_called_once_with("import_wikidot_page", expected_payload)

                request.return_value = {"site_id": 12}
                with self.assertRaisesRegex(
                    ValueError,
                    "Unexpected output from import_wikidot_page",
                ):
                    deepwell.import_page(page)
        finally:
            deepwell.session.close()

    def test_import_page_revision_payload_and_type_validation(self) -> None:
        deepwell = Deepwell("127.0.0.1", 1)
        try:
            revision = ImportPageRevisionData(
                revision_id=100,
                revision_type="create",
                created_at=datetime(2020, 1, 2, tzinfo=UTC),
                updated_at=datetime(2020, 1, 3, tzinfo=UTC),
                revision_number=0,
                page_id=10,
                site_id=12,
                user_id=None,
                anonymous_ip="127.0.0.2",
                wikitext="Text",
                comments="Comment",
                title="Title",
                slug="start",
                tags=("tag1", "tag2"),
            )
            expected_payload = {
                "revision_id": 100,
                "revision_type": "create",
                "created_at": "2020-01-02T00:00:00+00:00",
                "updated_at": "2020-01-03T00:00:00+00:00",
                "revision_number": 0,
                "page_id": 10,
                "site_id": 12,
                "user_id": None,
                "anonymous_ip": "127.0.0.2",
                "wikitext": "Text",
                "comments": "Comment",
                "title": "Title",
                "slug": "start",
                "tags": ["tag1", "tag2"],
            }
            output = {"page_id": 10, "revision_id": 100}
            with mock.patch.object(
                deepwell,
                "request",
                return_value=output,
            ) as request:
                self.assertEqual(deepwell.import_page_revision(revision), output)
                request.assert_called_once_with(
                    "import_wikidot_page_revision",
                    expected_payload,
                )

                revision_without_update = revision._replace(
                    revision_id=101,
                    updated_at=None,
                )
                request.reset_mock()
                deepwell.import_page_revision(revision_without_update)
                self.assertIsNone(
                    request.call_args.args[1]["updated_at"],
                )

                request.return_value = "not-a-dict"
                with self.assertRaisesRegex(
                    TypeError,
                    "Unexpected output from import_wikidot_page_revision",
                ):
                    deepwell.import_page_revision(revision)
        finally:
            deepwell.session.close()

    def test_import_wikicomma_page_bundled_payload_and_type_validation(self) -> None:
        deepwell = Deepwell("127.0.0.1", 1)
        try:
            page = ImportPageData(
                page_id=10,
                site_id=12,
                created_at=datetime(2020, 1, 2, tzinfo=UTC),
                slug="start",
                locked=True,
                discussion_thread_id=None,
                ip_address="127.0.0.255",
                meta_tags=(ImportMetaTagData("robots", "noindex"),),
            )
            revision = ImportPageRevisionData(
                revision_id=100,
                revision_type="create",
                created_at=datetime(2020, 1, 2, tzinfo=UTC),
                updated_at=None,
                revision_number=0,
                page_id=10,
                site_id=12,
                user_id=None,
                anonymous_ip="127.0.0.2",
                wikitext="Text",
                comments="Comment",
                title="Title",
                slug="start",
                tags=("tag1", "tag2"),
            )
            votes = ImportPageVotesData(
                site_id=12,
                page_id=10,
                rating_system="points",
                votes=(
                    ImportPageVoteData(user_id=1001, value=1),
                    ImportPageVoteData(user_id=1002, value=-1),
                ),
            )
            bundle = ImportWikicommaPageData(
                page=page,
                revisions=(revision,),
                votes=votes,
            )
            expected_payload = {
                "page_id": 10,
                "site_id": 12,
                "created_at": "2020-01-02T00:00:00+00:00",
                "slug": "start",
                "locked": True,
                "discussion_thread_id": None,
                "ip_address": "127.0.0.255",
                "meta_tags": [{"name": "robots", "content": "noindex"}],
                "revisions": [
                    {
                        "revision_id": 100,
                        "revision_type": "create",
                        "created_at": "2020-01-02T00:00:00+00:00",
                        "updated_at": None,
                        "revision_number": 0,
                        "user_id": None,
                        "anonymous_ip": "127.0.0.2",
                        "wikitext": "Text",
                        "comments": "Comment",
                        "title": "Title",
                        "slug": "start",
                        "tags": ["tag1", "tag2"],
                    }
                ],
                "votes": {
                    "rating_system": "points",
                    "votes": [
                        {"user_id": 1001, "value": 1},
                        {"user_id": 1002, "value": -1},
                    ],
                },
            }
            output = {"page_created": True}
            with mock.patch.object(
                deepwell,
                "request",
                return_value=output,
            ) as request:
                self.assertEqual(deepwell.import_wikicomma_page(bundle), output)
                request.assert_called_once_with(
                    "import_wikidot_wikicomma_page",
                    expected_payload,
                )

                request.reset_mock()
                bundle_without_votes = ImportWikicommaPageData(
                    page=page,
                    revisions=(revision,),
                    votes=None,
                )
                deepwell.import_wikicomma_page(bundle_without_votes)
                self.assertIsNone(request.call_args.args[1]["votes"])

                request.return_value = []
                with self.assertRaisesRegex(
                    TypeError,
                    "Unexpected output from import_wikidot_wikicomma_page",
                ):
                    deepwell.import_wikicomma_page(bundle)
        finally:
            deepwell.session.close()

    def test_import_file_payload_and_type_validation(self) -> None:
        deepwell = Deepwell("127.0.0.1", 1)
        try:
            file_request = ImportFileData(
                site_id=12,
                page_id=10,
                name="file.txt",
                data=b"\x00\x01\xff",
                size=3,
                s3_hash="abc123",
                user_id=1001,
                created_at=datetime(2020, 1, 2, tzinfo=UTC),
                revision_comments="upload",
                ip_address="127.0.0.255",
            )
            expected_payload = {
                "site_id": 12,
                "page_id": 10,
                "name": "file.txt",
                "data": [0, 1, 255],
                "size": 3,
                "s3_hash": "abc123",
                "user_id": 1001,
                "created_at": "2020-01-02T00:00:00+00:00",
                "revision_comments": "upload",
                "ip_address": "127.0.0.255",
            }
            output = {"file_id": 1}
            with mock.patch.object(
                deepwell,
                "request",
                return_value=output,
            ) as request:
                self.assertEqual(deepwell.import_file(file_request), output)
                request.assert_called_once_with(
                    "import_wikidot_file",
                    expected_payload,
                )

                request.return_value = None
                with self.assertRaisesRegex(
                    TypeError,
                    "Unexpected output from import_wikidot_file",
                ):
                    deepwell.import_file(file_request)
        finally:
            deepwell.session.close()

    def test_import_page_votes_and_meta_tags_payloads_and_validation(self) -> None:
        deepwell = Deepwell("127.0.0.1", 1)
        try:
            votes = ImportPageVotesData(
                site_id=12,
                page_id=10,
                rating_system="points",
                votes=(
                    ImportPageVoteData(user_id=1001, value=1),
                    ImportPageVoteData(user_id=1002, value=-1),
                ),
            )
            expected_votes_payload = {
                "site_id": 12,
                "page_id": 10,
                "rating_system": "points",
                "votes": [
                    {"user_id": 1001, "value": 1},
                    {"user_id": 1002, "value": -1},
                ],
            }
            votes_output = {"inserted": 2, "unchanged": 0}
            with mock.patch.object(
                deepwell,
                "request",
                return_value=votes_output,
            ) as request:
                self.assertEqual(deepwell.import_page_votes(votes), votes_output)
                request.assert_called_once_with(
                    "import_wikidot_page_votes",
                    expected_votes_payload,
                )

                request.return_value = "bad"
                with self.assertRaisesRegex(
                    TypeError,
                    "Unexpected output from import_wikidot_page_votes",
                ):
                    deepwell.import_page_votes(votes)

                tags = (
                    ImportMetaTagData("description", "Desc"),
                    ImportMetaTagData("robots", "index"),
                )
                expected_tags_payload = {
                    "site_id": 12,
                    "page_id": 10,
                    "meta_tags": [
                        {"name": "description", "content": "Desc"},
                        {"name": "robots", "content": "index"},
                    ],
                }
                tags_output = {"site_id": 12, "page_id": 10}
                request.reset_mock()
                request.return_value = tags_output
                self.assertEqual(
                    deepwell.import_page_meta_tags(12, 10, tags),
                    tags_output,
                )
                request.assert_called_once_with(
                    "import_wikidot_page_meta_tags",
                    expected_tags_payload,
                )

                request.return_value = []
                with self.assertRaisesRegex(
                    TypeError,
                    "Unexpected output from import_wikidot_page_meta_tags",
                ):
                    deepwell.import_page_meta_tags(12, 10, tags)
        finally:
            deepwell.session.close()


class LogCommonTests(unittest.TestCase):
    def setUp(self) -> None:
        self.root = logging.getLogger()
        self.original_handlers = list(self.root.handlers)
        self.original_level = self.root.level
        for handler in list(self.root.handlers):
            self.root.removeHandler(handler)

    def tearDown(self) -> None:
        for handler in list(self.root.handlers):
            self.root.removeHandler(handler)
            handler.close()
        for handler in self.original_handlers:
            self.root.addHandler(handler)
        self.root.setLevel(self.original_level)

    def test_setup_logging_info_level_and_formatting(self) -> None:
        stream = io.StringIO()
        with mock.patch.object(sys, "stdout", stream):
            logger = log_common.setup_logging()

        self.assertIs(logger, self.root)
        self.assertEqual(logger.level, logging.INFO)
        self.assertEqual(len(logger.handlers), 1)
        handler = logger.handlers[0]
        assert isinstance(handler, logging.StreamHandler)
        self.assertIs(handler.stream, stream)
        assert handler.formatter is not None
        self.assertEqual(handler.formatter._fmt, log_common.LOG_FORMAT)
        self.assertEqual(handler.formatter.datefmt, log_common.LOG_DATE_FORMAT)

        logger.info("hello %s", "world")
        logger.debug("hidden detail")
        output = stream.getvalue()
        self.assertRegex(
            output,
            r"^\[INFO\] \d{4}/\d{2}/\d{2} \d{2}:\d{2}:\d{2} hello world\n$",
        )
        self.assertNotIn("hidden detail", output)

    def test_setup_logging_debug_level(self) -> None:
        stream = io.StringIO()
        with mock.patch.object(sys, "stdout", stream):
            logger = log_common.setup_logging(debug=True)

        self.assertEqual(logger.level, logging.DEBUG)
        logger.debug("debug detail")
        self.assertRegex(
            stream.getvalue(),
            r"^\[DEBUG\] \d{4}/\d{2}/\d{2} \d{2}:\d{2}:\d{2} debug detail\n$",
        )


class ImportWikidotPagesTests(unittest.TestCase):
    def test_build_argparser_defaults_and_explicit_options(self) -> None:
        with mock.patch.dict(os.environ, {"SCP_CORPUS_SYNC_CMD": "sync-env"}):
            defaults = import_wikidot_pages.build_argparser().parse_args(
                ["--site-id", "42", "dump-dir"]
            )
        self.assertFalse(defaults.debug)
        self.assertEqual(defaults.host, "localhost")
        self.assertEqual(defaults.port, 2747)
        self.assertIsNone(defaults.token)
        self.assertEqual(defaults.site_id, 42)
        self.assertEqual(defaults.slug, [])
        self.assertEqual(defaults.offset, 0)
        self.assertIsNone(defaults.limit)
        self.assertEqual(defaults.importer_ip_address, "127.0.0.255")
        self.assertIsNone(defaults.checkpoint)
        self.assertFalse(defaults.per_revision_rpc)
        self.assertFalse(defaults.dry_run)
        self.assertEqual(defaults.sync_corpus_cmd, "sync-env")
        self.assertEqual(defaults.dump_path, Path("dump-dir"))

        parsed = import_wikidot_pages.build_argparser().parse_args(
            [
                "--debug",
                "--host",
                "db.local",
                "--port",
                "1234",
                "--token",
                "tok",
                "--site-id",
                "7",
                "--slug",
                "alpha",
                "--slug",
                "beta",
                "--offset",
                "2",
                "--limit",
                "5",
                "--importer-ip-address",
                "10.0.0.1",
                "--checkpoint",
                "checkpoint.json",
                "--per-revision-rpc",
                "--dry-run",
                "--sync-corpus-cmd",
                "echo sync",
                "dump.tar.gz",
            ]
        )
        self.assertTrue(parsed.debug)
        self.assertEqual(parsed.host, "db.local")
        self.assertEqual(parsed.port, 1234)
        self.assertEqual(parsed.token, "tok")
        self.assertEqual(parsed.site_id, 7)
        self.assertEqual(parsed.slug, ["alpha", "beta"])
        self.assertEqual(parsed.offset, 2)
        self.assertEqual(parsed.limit, 5)
        self.assertEqual(parsed.importer_ip_address, "10.0.0.1")
        self.assertEqual(parsed.checkpoint, Path("checkpoint.json"))
        self.assertTrue(parsed.per_revision_rpc)
        self.assertTrue(parsed.dry_run)
        self.assertEqual(parsed.sync_corpus_cmd, "echo sync")
        self.assertEqual(parsed.dump_path, Path("dump.tar.gz"))

        with (
            contextlib.redirect_stderr(io.StringIO()),
            self.assertRaises(SystemExit),
        ):
            import_wikidot_pages.build_argparser().parse_args(["--site-id", "42"])

    def test_main_dry_run_prints_report_without_requests_or_hook(self) -> None:
        with tempfile.TemporaryDirectory() as tmp_str:
            tmp = Path(tmp_str)
            dump_dir = _create_pages_dump(tmp / "dump")
            checkpoint = tmp / "checkpoint.json"
            stdout = io.StringIO()
            logger = logging.getLogger("test.pages.dry_run")
            with (
                mock.patch.object(
                    import_wikidot_pages,
                    "setup_logging",
                    return_value=logger,
                ) as setup_logging,
                mock.patch.object(import_wikidot_pages.subprocess, "run") as run,
                contextlib.redirect_stdout(stdout),
            ):
                rc = import_wikidot_pages.main(
                    [
                        "--debug",
                        "--site-id",
                        "5001",
                        "--dry-run",
                        "--checkpoint",
                        str(checkpoint),
                        "--sync-corpus-cmd",
                        "echo sync",
                        str(dump_dir),
                    ]
                )
            self.assertEqual(rc, 0)
            setup_logging.assert_called_once_with(True)
            run.assert_not_called()
            self.assertFalse(checkpoint.exists())
            report = json.loads(stdout.getvalue().strip().splitlines()[-1])
            self.assertEqual(report["site_id"], 5001)
            self.assertTrue(report["dry_run"])
            self.assertEqual(report["pages_imported"], 3)
            self.assertEqual(report["revisions_imported"], 3)
            self.assertEqual(report["files_imported"], 1)
            self.assertEqual(report["votes_inserted"], 1)

    def test_main_slug_filter_repeated_slug_and_offset_limit(self) -> None:
        with (
            tempfile.TemporaryDirectory() as tmp_str,
            _MockDeepwellServer() as server,
        ):
            tmp = Path(tmp_str)
            dump_dir = _create_pages_dump(tmp / "dump")
            logger = logging.getLogger("test.pages.filters")

            with (
                mock.patch.object(
                    import_wikidot_pages,
                    "setup_logging",
                    return_value=logger,
                ),
                contextlib.redirect_stdout(io.StringIO()),
            ):
                self.assertEqual(
                    import_wikidot_pages.main(
                        [
                            "--host",
                            "127.0.0.1",
                            "--port",
                            str(server.port),
                            "--site-id",
                            "5001",
                            "--slug",
                            "beta",
                            str(dump_dir),
                        ]
                    ),
                    0,
                )
                self.assertEqual(
                    [
                        params["slug"]
                        for method, params in server.calls
                        if method == "import_wikidot_wikicomma_page"
                    ],
                    ["beta"],
                )

                server.calls.clear()
                self.assertEqual(
                    import_wikidot_pages.main(
                        [
                            "--host",
                            "127.0.0.1",
                            "--port",
                            str(server.port),
                            "--site-id",
                            "5001",
                            "--slug",
                            "alpha",
                            "--slug",
                            "gamma",
                            str(dump_dir),
                        ]
                    ),
                    0,
                )
                self.assertEqual(
                    [
                        params["slug"]
                        for method, params in server.calls
                        if method == "import_wikidot_wikicomma_page"
                    ],
                    ["alpha", "gamma"],
                )

                server.calls.clear()
                self.assertEqual(
                    import_wikidot_pages.main(
                        [
                            "--host",
                            "127.0.0.1",
                            "--port",
                            str(server.port),
                            "--site-id",
                            "5001",
                            "--offset",
                            "1",
                            "--limit",
                            "1",
                            str(dump_dir),
                        ]
                    ),
                    0,
                )
                self.assertEqual(
                    [
                        params["slug"]
                        for method, params in server.calls
                        if method == "import_wikidot_wikicomma_page"
                    ],
                    ["beta"],
                )

    def test_main_checkpoint_resume_persists_completed_slugs(self) -> None:
        with (
            tempfile.TemporaryDirectory() as tmp_str,
            _MockDeepwellServer() as server,
        ):
            tmp = Path(tmp_str)
            dump_dir = _create_pages_dump(tmp / "dump")
            checkpoint = tmp / "checkpoint.json"
            checkpoint.write_text(
                json.dumps({"completed_slugs": ["alpha"]}),
                encoding="utf-8",
            )
            logger = logging.getLogger("test.pages.checkpoint")

            with (
                mock.patch.object(
                    import_wikidot_pages,
                    "setup_logging",
                    return_value=logger,
                ),
                contextlib.redirect_stdout(io.StringIO()),
            ):
                rc = import_wikidot_pages.main(
                    [
                        "--host",
                        "127.0.0.1",
                        "--port",
                        str(server.port),
                        "--site-id",
                        "5001",
                        "--checkpoint",
                        str(checkpoint),
                        str(dump_dir),
                    ]
                )
                self.assertEqual(rc, 0)
                pushed = [
                    params["slug"]
                    for method, params in server.calls
                    if method == "import_wikidot_wikicomma_page"
                ]
                self.assertEqual(pushed, ["beta", "gamma"])
                self.assertEqual(
                    json.loads(checkpoint.read_text(encoding="utf-8")),
                    {"completed_slugs": ["alpha", "beta", "gamma"]},
                )

                server.calls.clear()
                stdout = io.StringIO()
                with contextlib.redirect_stdout(stdout):
                    import_wikidot_pages.main(
                        [
                            "--host",
                            "127.0.0.1",
                            "--port",
                            str(server.port),
                            "--site-id",
                            "5001",
                            "--checkpoint",
                            str(checkpoint),
                            str(dump_dir),
                        ]
                    )
                self.assertEqual(server.calls, [])
                report = json.loads(stdout.getvalue().strip().splitlines()[-1])
                self.assertEqual(report["pages_skipped"], 3)
                self.assertEqual(report["pages_imported"], 0)

                empty_checkpoint = tmp / "empty-checkpoint.json"
                empty_checkpoint.write_text("{}", encoding="utf-8")
                server.calls.clear()
                import_wikidot_pages.main(
                    [
                        "--host",
                        "127.0.0.1",
                        "--port",
                        str(server.port),
                        "--site-id",
                        "5001",
                        "--slug",
                        "alpha",
                        "--checkpoint",
                        str(empty_checkpoint),
                        str(dump_dir),
                    ]
                )
                self.assertEqual(
                    [
                        params["slug"]
                        for method, params in server.calls
                        if method == "import_wikidot_wikicomma_page"
                    ],
                    ["alpha"],
                )
                self.assertEqual(
                    json.loads(empty_checkpoint.read_text(encoding="utf-8")),
                    {"completed_slugs": ["alpha"]},
                )

    def test_main_per_revision_mode_corpus_hook_success_and_failure(self) -> None:
        with (
            tempfile.TemporaryDirectory() as tmp_str,
            _MockDeepwellServer() as server,
        ):
            tmp = Path(tmp_str)
            dump_dir = _create_pages_dump(tmp / "dump")
            marker = tmp / "hook-ran.txt"
            hook_script = tmp / "hook.py"
            hook_script.write_text(
                "from pathlib import Path\n"
                f"Path({str(marker)!r}).write_text('synced', encoding='utf-8')\n",
                encoding="utf-8",
            )
            hook_cmd = f"{shlex.quote(sys.executable)} {shlex.quote(str(hook_script))}"
            failing_cmd = (
                f"{shlex.quote(sys.executable)} -c "
                f"{shlex.quote('import sys; sys.exit(3)')}"
            )
            logger = logging.getLogger("test.pages.hook")

            with (
                mock.patch.object(
                    import_wikidot_pages,
                    "setup_logging",
                    return_value=logger,
                ),
                contextlib.redirect_stdout(io.StringIO()),
                mock.patch.dict(os.environ, {"DEEPWELL_RPC_TOKEN": ""}),
            ):
                rc = import_wikidot_pages.main(
                    [
                        "--host",
                        "127.0.0.1",
                        "--port",
                        str(server.port),
                        "--site-id",
                        "5001",
                        "--slug",
                        "alpha",
                        "--per-revision-rpc",
                        "--sync-corpus-cmd",
                        hook_cmd,
                        str(dump_dir),
                    ]
                )
                self.assertEqual(rc, 0)
                self.assertEqual(
                    [method for method, _ in server.calls],
                    [
                        "import_wikidot_page",
                        "import_wikidot_page_revision",
                        "import_wikidot_page_votes",
                        "import_wikidot_file",
                    ],
                )
                self.assertEqual(marker.read_text(encoding="utf-8"), "synced")

                server.calls.clear()
                with self.assertRaises(subprocess.CalledProcessError) as caught:
                    import_wikidot_pages.main(
                        [
                            "--host",
                            "127.0.0.1",
                            "--port",
                            str(server.port),
                            "--site-id",
                            "5001",
                            "--slug",
                            "beta",
                            "--per-revision-rpc",
                            "--sync-corpus-cmd",
                            failing_cmd,
                            str(dump_dir),
                        ]
                    )
                self.assertEqual(caught.exception.returncode, 3)
                self.assertEqual(
                    [method for method, _ in server.calls],
                    [
                        "import_wikidot_page",
                        "import_wikidot_page_revision",
                    ],
                )

    def test_main_tar_archive_reports_and_cleans_tempdir(self) -> None:
        with tempfile.TemporaryDirectory() as tmp_str:
            tmp = Path(tmp_str)
            dump_dir = _create_pages_dump(tmp / "dump-source")
            archive_path = tmp / "dump.tar.gz"
            with tarfile.open(archive_path, "w:gz") as archive:
                archive.add(dump_dir, arcname="dump-source")

            created: list[tempfile.TemporaryDirectory[str]] = []
            original_temporary_directory = tempfile.TemporaryDirectory

            def tracking_temporary_directory(
                *args: Any, **kwargs: Any
            ) -> tempfile.TemporaryDirectory[str]:
                directory = original_temporary_directory(*args, **kwargs)
                created.append(directory)
                return directory

            stdout = io.StringIO()
            with (
                mock.patch.object(
                    wikicomma.tempfile,
                    "TemporaryDirectory",
                    side_effect=tracking_temporary_directory,
                ),
                mock.patch.object(
                    import_wikidot_pages,
                    "setup_logging",
                    return_value=logging.getLogger("test.pages.tar"),
                ),
                contextlib.redirect_stdout(stdout),
            ):
                rc = import_wikidot_pages.main(
                    [
                        "--site-id",
                        "5001",
                        "--dry-run",
                        str(archive_path),
                    ]
                )
            self.assertEqual(rc, 0)
            self.assertEqual(len(created), 1)
            self.assertFalse(Path(created[0].name).exists())
            report = json.loads(stdout.getvalue().strip().splitlines()[-1])
            self.assertEqual(report["pages_imported"], 3)

    def test_main_tar_archive_cleans_tempdir_when_import_fails(self) -> None:
        with tempfile.TemporaryDirectory() as tmp_str:
            tmp = Path(tmp_str)
            bad_dump = tmp / "bad-source"
            (bad_dump / "pages").mkdir(parents=True)
            (bad_dump / "site.json").write_text("{}", encoding="utf-8")
            (bad_dump / "pages" / "broken.json").write_text(
                "{",
                encoding="utf-8",
            )
            archive_path = tmp / "bad.tar.gz"
            with tarfile.open(archive_path, "w:gz") as archive:
                archive.add(bad_dump, arcname="bad-source")

            created: list[tempfile.TemporaryDirectory[str]] = []
            original_temporary_directory = tempfile.TemporaryDirectory

            def tracking_temporary_directory(
                *args: Any, **kwargs: Any
            ) -> tempfile.TemporaryDirectory[str]:
                directory = original_temporary_directory(*args, **kwargs)
                created.append(directory)
                return directory

            with (
                mock.patch.object(
                    wikicomma.tempfile,
                    "TemporaryDirectory",
                    side_effect=tracking_temporary_directory,
                ),
                mock.patch.object(
                    import_wikidot_pages,
                    "setup_logging",
                    return_value=logging.getLogger("test.pages.tar_fail"),
                ),
                self.assertRaises(json.JSONDecodeError),
            ):
                import_wikidot_pages.main(
                    [
                        "--site-id",
                        "5001",
                        "--dry-run",
                        str(archive_path),
                    ]
                )
            self.assertEqual(len(created), 1)
            self.assertFalse(Path(created[0].name).exists())

    def test_main_invalid_dump_path_raises(self) -> None:
        with tempfile.TemporaryDirectory() as tmp_str:
            missing = Path(tmp_str) / "missing-dump"
            with (
                mock.patch.object(
                    import_wikidot_pages,
                    "setup_logging",
                    return_value=logging.getLogger("test.pages.invalid"),
                ),
                self.assertRaisesRegex(
                    FileNotFoundError,
                    "Unsupported WikiComma dump path",
                ),
            ):
                import_wikidot_pages.main(
                    [
                        "--site-id",
                        "5001",
                        "--dry-run",
                        str(missing),
                    ]
                )


class ImportWikidotUsersAndAvatarsTests(unittest.TestCase):
    def test_parse_boolean(self) -> None:
        self.assertTrue(import_wikidot_users_and_avatars.parse_boolean("true"))
        self.assertFalse(import_wikidot_users_and_avatars.parse_boolean("false"))
        for invalid in ("True", "yes", ""):
            with self.assertRaises(ValueError) as caught:
                import_wikidot_users_and_avatars.parse_boolean(invalid)
            self.assertEqual(caught.exception.args, (invalid,))

    def test_parse_karma(self) -> None:
        cases = {
            "none": 0,
            "": 0,
            "low": 1,
            "medium": 2,
            "high": 3,
            "very high": 4,
            "guru": 5,
        }
        for raw, expected in cases.items():
            self.assertEqual(
                import_wikidot_users_and_avatars.parse_karma(raw),
                expected,
            )
        with self.assertRaises(ValueError) as caught:
            import_wikidot_users_and_avatars.parse_karma("legendary")
        self.assertEqual(caught.exception.args, ("legendary",))

    def test_parse_timestamp_and_empty_str_as_none(self) -> None:
        parsed = import_wikidot_users_and_avatars.parse_timestamp("2026-01-21T12:34:56")
        self.assertEqual(
            parsed,
            datetime(2026, 1, 21, 12, 34, 56, tzinfo=UTC),
        )
        self.assertIs(parsed.tzinfo, UTC)
        with self.assertRaises(ValueError):
            import_wikidot_users_and_avatars.parse_timestamp("not-a-timestamp")
        with self.assertRaises(AssertionError):
            import_wikidot_users_and_avatars.parse_timestamp(
                "2026-01-21T12:34:56+00:00"
            )

        empty_as_none = import_wikidot_users_and_avatars.empty_str_as_none
        self.assertIsNone(empty_as_none(""))
        self.assertEqual(empty_as_none("value"), "value")

    def test_open_csv_file_plain_and_xz_paths(self) -> None:
        with tempfile.TemporaryDirectory() as tmp_str:
            tmp = Path(tmp_str)
            plain_path = tmp / "users.csv"
            xz_path = tmp / "users.csv.xz"
            upper_xz_path = tmp / "USERS.CSV.XZ"
            content = "a,b\n1,2\n"
            plain_path.write_text(content, encoding="utf-8")
            with lzma.open(xz_path, "wt", encoding="utf-8") as stream:
                stream.write(content)
            with lzma.open(upper_xz_path, "wt", encoding="utf-8") as stream:
                stream.write(content)

            for path in (plain_path, xz_path, upper_xz_path):
                with import_wikidot_users_and_avatars.open_csv_file(str(path)) as f:
                    self.assertEqual(f.read(), content)

    def test_avatar_reader_reads_files_and_handles_missing_or_default(self) -> None:
        with tempfile.TemporaryDirectory() as tmp_str:
            root = Path(tmp_str)
            _init_avatar_store(root)
            _insert_avatar(
                root,
                1001,
                "hash-1001",
                blob=b"AVATAR-BYTES",
                content_type="image/png \n",
            )
            _insert_avatar(root, 1002, None)

            with import_wikidot_users_and_avatars.AvatarReader(str(root)) as avatars:
                self.assertIsInstance(
                    avatars,
                    import_wikidot_users_and_avatars.AvatarReader,
                )
                self.assertEqual(avatars.get(1001), (b"AVATAR-BYTES", "image/png"))
                self.assertIsNone(avatars.get(1002))
                self.assertIsNone(avatars.get(9999))

            _insert_avatar(root, 1003, "missing-hash", write_files=False)
            with (
                import_wikidot_users_and_avatars.AvatarReader(str(root)) as avatars,
                self.assertRaises(FileNotFoundError),
            ):
                avatars.get(1003)

            inactive = import_wikidot_users_and_avatars.AvatarReader(str(root))
            with self.assertRaisesRegex(AssertionError, "no active connection"):
                inactive.get(1001)
            with self.assertRaisesRegex(AssertionError, "no active connection"):
                inactive.__exit__(None, None, None)

    def test_script_main_imports_rows_uploads_avatar_and_respects_offset(self) -> None:
        with (
            tempfile.TemporaryDirectory() as tmp_str,
            _MockDeepwellServer() as server,
        ):
            tmp = Path(tmp_str)
            avatars_dir = tmp / "avatars"
            _init_avatar_store(avatars_dir)
            avatar_bytes = b"AVATAR-BYTES-123"
            _insert_avatar(
                avatars_dir,
                1001,
                "hash-alice",
                blob=avatar_bytes,
                content_type="image/png\n",
            )
            csv_path = tmp / "wikidot_users.csv"
            with csv_path.open("w", encoding="utf-8", newline="") as stream:
                csv.writer(stream).writerows(
                    [
                        [
                            "user_id",
                            "fetched_at",
                            "created_at",
                            "deleted",
                            "user_name",
                            "user_slug",
                            "real_name",
                            "gender",
                            "birthday",
                            "location",
                            "about",
                            "website",
                            "account_type",
                            "karma_level",
                        ],
                        [
                            "1001",
                            "2026-01-01T00:00:00",
                            "2020-01-02T03:04:05",
                            "false",
                            "Alice",
                            "alice",
                            "Alice Real",
                            "female",
                            "1990-05-06",
                            "Earth",
                            "Bio",
                            "https://example.invalid/alice",
                            "Pro",
                            "high",
                        ],
                        [
                            "1002",
                            "2026-01-01T00:00:00",
                            "2020-01-03T00:00:00",
                            "true",
                            "",
                            "",
                            "",
                            "",
                            "",
                            "",
                            "",
                            "",
                            "Free",
                            "none",
                        ],
                    ]
                )

            script_path = IMPORTER_DIR / "import_wikidot_users_and_avatars.py"
            argv = [
                "import_wikidot_users_and_avatars.py",
                "--host",
                "127.0.0.1",
                "--port",
                str(server.port),
                "--importer-user-id",
                "-2",
                "--importer-ip-address",
                "127.0.0.255",
                str(csv_path),
                str(avatars_dir),
            ]
            mock_logger = logging.getLogger("test.users.script")
            with (
                mock.patch.object(sys, "argv", argv),
                mock.patch.object(
                    log_common,
                    "setup_logging",
                    return_value=mock_logger,
                ),
                mock.patch.dict(os.environ, {"DEEPWELL_RPC_TOKEN": ""}),
                contextlib.redirect_stdout(io.StringIO()),
            ):
                runpy.run_path(str(script_path), run_name="__main__")

            self.assertEqual(
                [method for method, _ in server.calls],
                [
                    "blob_upload",
                    "import_wikidot_user",
                    "import_wikidot_user",
                ],
            )
            self.assertEqual(
                server.calls[0],
                (
                    "blob_upload",
                    {"user_id": -2, "blob_size": len(avatar_bytes)},
                ),
            )
            imported = {
                params["user_id"]: params
                for method, params in server.calls
                if method == "import_wikidot_user"
            }
            self.assertEqual(
                imported[1001],
                {
                    "user_id": 1001,
                    "created_at": "2020-01-02T03:04:05+00:00",
                    "fetched_at": "2026-01-01T00:00:00+00:00",
                    "avatar_uploaded_blob_id": "blob-1",
                    "real_name": "Alice Real",
                    "gender": "female",
                    "birthday": "1990-05-06",
                    "location": "Earth",
                    "biography": "Bio",
                    "website": "https://example.invalid/alice",
                    "karma": 3,
                    "is_pro": True,
                    "upsert": True,
                    "delete_old_if_same_name": False,
                    "importing_user_id": -2,
                    "ip_address": "127.0.0.255",
                    "user_type": "extant",
                    "name": "Alice",
                    "slug": "alice",
                },
            )
            self.assertEqual(
                imported[1002],
                {
                    "user_id": 1002,
                    "created_at": "2020-01-03T00:00:00+00:00",
                    "fetched_at": "2026-01-01T00:00:00+00:00",
                    "avatar_uploaded_blob_id": None,
                    "real_name": None,
                    "gender": None,
                    "birthday": None,
                    "location": None,
                    "biography": None,
                    "website": None,
                    "karma": 0,
                    "is_pro": False,
                    "upsert": True,
                    "delete_old_if_same_name": False,
                    "importing_user_id": -2,
                    "ip_address": "127.0.0.255",
                    "user_type": "deleted",
                },
            )
            self.assertEqual(len(server.put_requests), 1)
            path, headers, body = server.put_requests[0]
            self.assertEqual(path, "/upload/blob-1")
            self.assertEqual(headers["content-type"], "image/png")
            self.assertEqual(body, avatar_bytes)

            server.calls.clear()
            server.put_requests.clear()
            with (
                mock.patch.object(
                    sys,
                    "argv",
                    [*argv[:-2], "--offset", "1", *argv[-2:]],
                ),
                mock.patch.object(
                    log_common,
                    "setup_logging",
                    return_value=mock_logger,
                ),
                mock.patch.dict(os.environ, {"DEEPWELL_RPC_TOKEN": ""}),
                contextlib.redirect_stdout(io.StringIO()),
            ):
                runpy.run_path(str(script_path), run_name="__main__")
            self.assertEqual(
                [params["user_id"] for _, params in server.calls],
                [1002],
            )
            self.assertEqual(server.put_requests, [])


class ImportMissingWikidotUsersTests(unittest.TestCase):
    def test_convert_gender_handles_strings_bools_and_none(self) -> None:
        convert = import_missing_wikidot_users.convert_gender
        self.assertEqual(convert("male"), "male")
        self.assertEqual(convert(True), "male")
        self.assertEqual(convert("female"), "female")
        self.assertEqual(convert(False), "female")
        self.assertIsNone(convert(None))
        with self.assertRaises(ValueError) as caught:
            convert("unknown")
        self.assertEqual(caught.exception.args, ("unknown",))
        with self.assertRaises(ValueError):
            convert(cast(Any, 1))

    def test_read_wikicomma_users_yields_values(self) -> None:
        with tempfile.TemporaryDirectory() as tmp_str:
            path = Path(tmp_str) / "1.json"
            users = {
                "1001": _wikicomma_user_record(1001, "User 1001", "user-1001"),
                "1002": _wikicomma_user_record(1002, "User 1002", "user-1002"),
            }
            path.write_text(json.dumps(users), encoding="utf-8")
            self.assertEqual(
                list(import_missing_wikidot_users.read_wikicomma_users(str(path))),
                list(users.values()),
            )

            path.write_text("{}", encoding="utf-8")
            self.assertEqual(
                list(import_missing_wikidot_users.read_wikicomma_users(str(path))),
                [],
            )

    def test_import_user_if_missing_skips_existing_user(self) -> None:
        class RecordingDeepwell:
            def __init__(self, existing: set[int]) -> None:
                self.existing = existing
                self.exists_calls: list[int | str] = []
                self.imported: list[ImportUserData] = []

            def user_exists(self, id_or_slug: int | str) -> bool:
                self.exists_calls.append(id_or_slug)
                return id_or_slug in self.existing

            def import_user(
                self,
                request: ImportUserData,
                index: int | None = None,
            ) -> int:
                self.imported.append(request)
                return request.user_id

        deepwell = RecordingDeepwell({77})
        user = _wikicomma_user_record(77, "Existing", "existing")
        with self.assertLogs(
            "import_missing_wikidot_users",
            level="DEBUG",
        ) as captured:
            import_missing_wikidot_users.import_user_if_missing(
                cast(Deepwell, deepwell),
                cast(import_missing_wikidot_users.WikicommaUserRecord, user),
                importer_user_id=-2,
                importer_ip_address="127.0.0.255",
            )
        self.assertEqual(deepwell.exists_calls, [77])
        self.assertEqual(deepwell.imported, [])
        self.assertIn(
            "Skipping user ID 77, already in dataset",
            captured.output[0],
        )

    def test_import_user_if_missing_minimal_and_full_records(self) -> None:
        class RecordingDeepwell:
            def __init__(self) -> None:
                self.exists_calls: list[int | str] = []
                self.imported: list[ImportUserData] = []

            def user_exists(self, id_or_slug: int | str) -> bool:
                self.exists_calls.append(id_or_slug)
                return False

            def import_user(
                self,
                request: ImportUserData,
                index: int | None = None,
            ) -> int:
                self.imported.append(request)
                return request.user_id

        deepwell = RecordingDeepwell()
        minimal = _wikicomma_user_record(2001, "Basic User", "basic-user")
        minimal["activity"] = 7
        import_missing_wikidot_users.import_user_if_missing(
            cast(Deepwell, deepwell),
            cast(import_missing_wikidot_users.WikicommaUserRecord, minimal),
            importer_user_id=-2,
            importer_ip_address="127.0.0.255",
        )

        full = _wikicomma_user_record(
            2002,
            "Full User",
            "full-user",
            extra={
                "real_name": "Full Real",
                "gender": False,
                "birthday": int(datetime(1995, 6, 15, tzinfo=UTC).timestamp() * 1000),
                "from": "Location",
                "website": "https://example.invalid/full",
            },
        )
        full["activity"] = 9
        import_missing_wikidot_users.import_user_if_missing(
            cast(Deepwell, deepwell),
            cast(import_missing_wikidot_users.WikicommaUserRecord, full),
            importer_user_id=-3,
            importer_ip_address="10.0.0.1",
        )

        self.assertEqual(deepwell.exists_calls, [2001, 2002])
        self.assertEqual(len(deepwell.imported), 2)
        minimal_request = deepwell.imported[0]
        self.assertEqual(
            minimal_request,
            ImportUserData(
                user_id=2001,
                created_at=datetime.fromtimestamp(1600000000, tz=UTC),
                fetched_at=datetime.fromtimestamp(1700000000, tz=UTC),
                wikidot_user_type=ImportExistingUser(
                    name="Basic User",
                    slug="basic-user",
                ),
                avatar_uploaded_blob_id=None,
                real_name=None,
                gender=None,
                birthday=None,
                location=None,
                biography=None,
                website=None,
                karma=7,
                is_pro=False,
                upsert=False,
                delete_old_if_same_name=True,
                importing_user_id=-2,
                ip_address="127.0.0.255",
            ),
        )
        full_request = deepwell.imported[1]
        self.assertEqual(
            full_request,
            ImportUserData(
                user_id=2002,
                created_at=datetime.fromtimestamp(1600000000, tz=UTC),
                fetched_at=datetime.fromtimestamp(1700000000, tz=UTC),
                wikidot_user_type=ImportExistingUser(
                    name="Full User",
                    slug="full-user",
                ),
                avatar_uploaded_blob_id=None,
                real_name="Full Real",
                gender="female",
                birthday=date(1995, 6, 15),
                location="Location",
                biography=None,
                website="https://example.invalid/full",
                karma=9,
                is_pro=False,
                upsert=False,
                delete_old_if_same_name=True,
                importing_user_id=-3,
                ip_address="10.0.0.1",
            ),
        )

    def test_script_main_skips_pending_and_applies_numeric_offset(self) -> None:
        with (
            tempfile.TemporaryDirectory() as tmp_str,
            _MockDeepwellServer() as server,
        ):
            users_dir = Path(tmp_str) / "_users"
            users_dir.mkdir()
            (users_dir / "pending.json").write_text(
                json.dumps(
                    {
                        "9999": _wikicomma_user_record(
                            9999,
                            "Pending User",
                            "pending-user",
                        )
                    }
                ),
                encoding="utf-8",
            )
            (users_dir / "1.json").write_text(
                json.dumps(
                    {
                        "1001": _wikicomma_user_record(
                            1001,
                            "User 1001",
                            "user-1001",
                        )
                    }
                ),
                encoding="utf-8",
            )
            record_2001 = _wikicomma_user_record(
                2001,
                "Full User 2001",
                "user-2001",
                extra={
                    "real_name": "Full Real",
                    "gender": "male",
                    "birthday": int(
                        datetime(1995, 6, 15, tzinfo=UTC).timestamp() * 1000
                    ),
                    "from": "Location",
                    "website": "https://example.invalid/2001",
                },
            )
            record_2001["activity"] = 5
            (users_dir / "2.json").write_text(
                json.dumps({"2001": record_2001}),
                encoding="utf-8",
            )
            (users_dir / "10.json").write_text(
                json.dumps(
                    {
                        "3001": _wikicomma_user_record(
                            3001,
                            "User 3001",
                            "user-3001",
                        )
                    }
                ),
                encoding="utf-8",
            )

            script_path = IMPORTER_DIR / "import_missing_wikidot_users.py"
            base_argv = [
                "import_missing_wikidot_users.py",
                "--host",
                "127.0.0.1",
                "--port",
                str(server.port),
                "--importer-user-id",
                "-2",
                "--importer-ip-address",
                "127.0.0.255",
            ]
            mock_logger = logging.getLogger("test.missing.script")
            with (
                mock.patch.object(
                    log_common,
                    "setup_logging",
                    return_value=mock_logger,
                ),
                mock.patch.dict(os.environ, {"DEEPWELL_RPC_TOKEN": ""}),
                contextlib.redirect_stdout(io.StringIO()),
            ):
                with mock.patch.object(
                    sys,
                    "argv",
                    [*base_argv, str(users_dir)],
                ):
                    runpy.run_path(str(script_path), run_name="__main__")

                user_gets = {
                    params["user"]
                    for method, params in server.calls
                    if method == "user_get"
                }
                imported = {
                    params["user_id"]: params
                    for method, params in server.calls
                    if method == "import_wikidot_user"
                }
                self.assertEqual(user_gets, {1001, 2001, 3001})
                self.assertEqual(set(imported), {1001, 2001, 3001})
                self.assertNotIn(9999, user_gets)
                self.assertEqual(
                    imported[2001],
                    {
                        "user_id": 2001,
                        "created_at": datetime.fromtimestamp(
                            1600000000, tz=UTC
                        ).isoformat(),
                        "fetched_at": datetime.fromtimestamp(
                            1700000000, tz=UTC
                        ).isoformat(),
                        "avatar_uploaded_blob_id": None,
                        "real_name": "Full Real",
                        "gender": "male",
                        "birthday": "1995-06-15",
                        "location": "Location",
                        "biography": None,
                        "website": "https://example.invalid/2001",
                        "karma": 5,
                        "is_pro": False,
                        "upsert": False,
                        "delete_old_if_same_name": True,
                        "importing_user_id": -2,
                        "ip_address": "127.0.0.255",
                        "user_type": "extant",
                        "name": "Full User 2001",
                        "slug": "user-2001",
                    },
                )

                server.calls.clear()
                with mock.patch.object(
                    sys,
                    "argv",
                    [*base_argv, "--offset", "2", str(users_dir)],
                ):
                    runpy.run_path(str(script_path), run_name="__main__")
                offset_user_gets = {
                    params["user"]
                    for method, params in server.calls
                    if method == "user_get"
                }
                offset_imported = {
                    params["user_id"]
                    for method, params in server.calls
                    if method == "import_wikidot_user"
                }
                self.assertEqual(offset_user_gets, {2001, 3001})
                self.assertEqual(offset_imported, {2001, 3001})


if __name__ == "__main__":
    unittest.main()
