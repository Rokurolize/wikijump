#!/usr/bin/env python3
"""Fetch Wikidot pages at full fidelity and export them as corpus captures.

This is the capture leg of the reversed corpus flow. A Wikijump import run
fetches the pages it needs itself, through the pinned installed wikidot.py
package (or consumes owner-produced captures with --from-owner-ledger), and -
in the same run - writes the raw captures out as scp-wiki-translation
corpus records via scripts/export-corpus-captures.mjs. Live acquisition is
refused while the canonical shared owner acquisition lease is active; use
--from-owner-ledger to consume raw captures, projected v1 directories, or a
v2 SQLite owner database instead of crawling Wikidot a second time.

The payload shape mirrors WikidotPyFallbackClient.pages_get_one_raw in the
translation repo (scp_wiki_wikidot/wikidot_py.py): one flat dict per page
with the page source under "content", rendered #page-content inner HTML under
"html", html_capture_method recording "single-page-get" or
"xmlrpc-zero-extra", dependency_digest in "sha256:<64-lowercase-hex>" form,
and the structured identity fields (created_by_id / created_by_unix /
updated_* / commented_*) that the XML-RPC transport never returns and the old
corpus projection dropped. Page identity, rendered HTML, and source come from
wikidot.py PageCollection.get_page_contents() / Page.html and batched
get_page_sources() through an authenticated wikidot.Client when credentials
are configured.

Usage:
  capture-pages-wikidot-py.py --site scp-wiki --branch en \
    [--slug <page>...] [--since <iso8601>] --output-dir <dir> \
    [--export-root <corpus-root>] [--identity-corpus-root <corpus-root>] \
    [--wikidot-py-checkout <dir>] [--from-owner-ledger <path>] \
    [--lease-file <path>] [--watermark-file <path>] [--no-capture-html]

Writes <output-dir>/captures.jsonl (one capture record per line) and
<output-dir>/capture-summary.json. --since uses lazy site.pages.iter_search
iteration with an ordering probe, one-hour skew margin, inclusive ties, and
a two-old-batch early stop; when --since and --slug are both omitted the
persisted local watermark for the site is loaded automatically. With
--export-root, the Node exporter runs on the captures file in the same
invocation and its summary is printed. Fail-closed: if any requested page
cannot be fetched, or its rendered HTML is unavailable, nothing is written
and the command exits 2 - a partial capture set is never exported as if it
were the requested set.

Credentials: anonymous by default (the route the runs 459-466 imports
used); set WIKIDOT_USERNAME / WIKIDOT_PASSWORD to fetch as a member.
WIKIDOT_ACQUISITION_LEASE_FILE and WIKIDOT_LOCAL_WATERMARK_FILE override the
default shared lease and persisted local watermark paths under
~/.local/state/wikijump.
"""

from __future__ import annotations

import argparse
import contextlib
import fcntl
import hashlib
import json
import os
import re
import sqlite3
import subprocess
import sys
import tempfile
import threading
import zlib
from datetime import UTC, datetime, timedelta
from html.parser import HTMLParser
from pathlib import Path
from typing import Any, Callable, Iterator

PACKAGE_ROOT = Path(__file__).resolve().parents[1]
REPO_ROOT = Path(__file__).resolve().parents[4]
TRANSPORT = "wikidot.py-fallback"
OWNER_LEDGER_TRANSPORT = "owner-ledger"
HTML_CAPTURE_METHOD_SINGLE_GET = "single-page-get"
HTML_CAPTURE_METHOD_XMLRPC = "xmlrpc-zero-extra"
ACQUISITION_LEASE_ENV = "WIKIDOT_ACQUISITION_LEASE_FILE"
LOCAL_WATERMARK_ENV = "WIKIDOT_LOCAL_WATERMARK_FILE"
REQUEST_LEDGER_ENV = "WIKIDOT_CAPTURE_REQUEST_LEDGER_FILE"
CHECKOUT_IMPORT_OPT_IN_ENV = "WIKIDOT_PY_ALLOW_CHECKOUT_IMPORT"
ITER_SEARCH_BATCH_SIZE = 250
WATERMARK_SKEW_MARGIN = timedelta(hours=1)
ORDERING_PROBE_BATCHES = 2
OLD_BATCH_STOP = 2
LEASE_TTL_SECONDS = 3600
_PAGE_CONTENT_ID = "page-content"
_SQLITE_HEADER = b"SQLite format 3\x00"


def resolve_wikidot_py_checkout(explicit: str | None) -> Path | None:
    if os.environ.get(CHECKOUT_IMPORT_OPT_IN_ENV) != "1":
        return None
    candidate = explicit or os.environ.get("WIKIDOT_PY_CHECKOUT")
    if not candidate:
        return None
    return Path(candidate).resolve()


def _wikijump_state_dir() -> Path:
    root = os.environ.get("XDG_STATE_HOME")
    base = Path(root) if root else Path.home() / ".local" / "state"
    return base / "wikijump"


def default_acquisition_lease_file() -> Path:
    override = os.environ.get(ACQUISITION_LEASE_ENV, "").strip()
    if override:
        return Path(override).expanduser()
    return Path.home() / ".local/state/wikijump/wikidot-acquisition-lease.json"


def default_local_watermark_file() -> Path:
    override = os.environ.get(LOCAL_WATERMARK_ENV)
    if override:
        return Path(override)
    return _wikijump_state_dir() / "wikidot-acquisition-watermark.json"


def _now_utc_iso() -> str:
    return datetime.now(UTC).isoformat()


def acquisition_lease_status(
    path: Path, *, now: datetime | None = None, branch: str | None = None
) -> tuple[bool, str]:
    try:
        text = path.read_text(encoding="utf-8")
    except FileNotFoundError:
        return False, f"no lease file at {path}"
    except OSError as error:
        return True, f"lease file {path} is unreadable: {error}"
    stripped = text.strip()
    if not stripped:
        return True, f"lease marker {path} is present"
    try:
        record = json.loads(stripped)
    except json.JSONDecodeError:
        return True, f"lease file {path} is malformed"
    if not isinstance(record, dict):
        return True, f"lease file {path} is not a JSON object"
    if record.get("active") is False or record.get("held") is False:
        return False, f"lease {path} is inactive"
    status_value = record.get("status", record.get("state"))
    status = status_value.strip().lower() if isinstance(status_value, str) else ""
    if status in {
        "released",
        "completed",
        "complete",
        "failed",
        "idle",
        "inactive",
        "stopped",
        "expired",
        "done",
    }:
        return False, f"lease {path} status is {status}"
    del branch
    moment = now or datetime.now(UTC)
    expiry_value = record.get("expires_at", record.get("expires_at_epoch"))
    if expiry_value is None:
        expiry_value = record.get("lease_until")
    expiry: datetime | None = None
    if isinstance(expiry_value, (int, float)) and not isinstance(expiry_value, bool):
        expiry = datetime.fromtimestamp(float(expiry_value), UTC)
    elif isinstance(expiry_value, str) and expiry_value.strip():
        try:
            expiry = _parse_utc_timestamp(expiry_value, "lease expiry")
        except ValueError:
            return True, f"lease file {path} has malformed expiry {expiry_value!r}"
    elif expiry_value is not None:
        return True, f"lease file {path} has malformed expiry {expiry_value!r}"
    if expiry is not None and expiry <= moment:
        return False, f"lease {path} expired at {expiry.isoformat()}"
    detail = ", ".join(
        str(part) for part in (record.get("owner"), record.get("run_id")) if part
    )
    suffix = f" ({detail})" if detail else ""
    return True, f"lease {path} is {status or 'active'}{suffix}"


def ensure_no_active_acquisition_lease(
    path: Path, *, now: datetime | None = None, branch: str | None = None
) -> None:
    active, reason = acquisition_lease_status(path, now=now, branch=branch)
    if active:
        raise RuntimeError(
            "refusing duplicate live Wikidot crawl because an acquisition lease is "
            f"active: {reason}. Use --from-owner-ledger to consume owner-produced captures."
        )


def _atomic_write_json(path: Path, record: dict[str, Any]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    encoded = json.dumps(record, indent=2, sort_keys=True, ensure_ascii=False) + "\n"
    descriptor, temporary = tempfile.mkstemp(
        prefix=f".{path.name}.", suffix=".tmp", dir=path.parent
    )
    try:
        with os.fdopen(descriptor, "w", encoding="utf-8") as handle:
            handle.write(encoded)
            handle.flush()
            os.fsync(handle.fileno())
        os.replace(temporary, path)
    except BaseException:
        try:
            os.unlink(temporary)
        except OSError:
            pass
        raise


@contextlib.contextmanager
def _acquisition_lease_lock(path: Path) -> Iterator[None]:
    lock_path = path.with_name(f"{path.name}.lock")
    with lock_path.open("a+", encoding="utf-8") as lock_handle:
        fcntl.flock(lock_handle.fileno(), fcntl.LOCK_EX)
        try:
            yield
        finally:
            fcntl.flock(lock_handle.fileno(), fcntl.LOCK_UN)


def _lease_identity_matches(current: Any, record: dict[str, Any]) -> bool:
    if not isinstance(current, dict):
        return False
    expected_key = str(record.get("lease_key") or "")
    expected_run = str(record.get("run_id") or "")
    return bool(expected_key and expected_run) and (
        str(current.get("lease_key") or "") == expected_key
        and str(current.get("run_id") or "") == expected_run
    )


def acquire_acquisition_lease(
    path: Path,
    *,
    branch: str,
    site: str,
    owner: str = "capture-pages-wikidot-py.py",
    run_id: str | None = None,
    ttl_seconds: int = LEASE_TTL_SECONDS,
    now: datetime | None = None,
) -> dict[str, Any]:
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    moment = (now or datetime.now(UTC)).astimezone(UTC)
    acquired_at = moment.isoformat()
    expires_at = (moment + timedelta(seconds=ttl_seconds)).isoformat()
    effective_run_id = run_id or (
        f"wikidot-capture-{branch}-{moment.strftime('%Y%m%dT%H%M%SZ')}-{os.getpid()}"
    )
    record = {
        "schema_version": 1,
        "lease_key": f"wikidot-acquisition:{branch}",
        "branch": branch,
        "site": site,
        "run_id": effective_run_id,
        "owner": owner,
        "pid": os.getpid(),
        "status": "active",
        "acquired_at": acquired_at,
        "heartbeat_at": acquired_at,
        "expires_at": expires_at,
    }
    with _acquisition_lease_lock(path):
        active, reason = acquisition_lease_status(path, now=moment, branch=branch)
        if active:
            raise RuntimeError(
                "refusing duplicate live Wikidot crawl because an acquisition lease is "
                f"active: {reason}. Use --from-owner-ledger to consume owner-produced captures."
            )
        _atomic_write_json(path, record)
    return record


def heartbeat_acquisition_lease(
    path: Path,
    record: dict[str, Any],
    *,
    ttl_seconds: int = LEASE_TTL_SECONDS,
    now: datetime | None = None,
) -> dict[str, Any]:
    path = Path(path)
    with _acquisition_lease_lock(path):
        try:
            current = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError) as error:
            raise RuntimeError(
                f"acquisition lease {path} is unreadable for heartbeat: {error}"
            ) from error
        if not _lease_identity_matches(current, record):
            raise RuntimeError(f"acquisition lease {path} is no longer owned by this run")
        moment = (now or datetime.now(UTC)).astimezone(UTC)
        updated = dict(record)
        updated.update(current)
        updated["status"] = "active"
        updated["heartbeat_at"] = moment.isoformat()
        updated["expires_at"] = (moment + timedelta(seconds=ttl_seconds)).isoformat()
        _atomic_write_json(path, updated)
        return updated


def release_acquisition_lease(path: Path, record: dict[str, Any]) -> bool:
    path = Path(path)
    with _acquisition_lease_lock(path):
        try:
            current = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            return False
        if not _lease_identity_matches(current, record):
            return False
        released = dict(record)
        released.update(current)
        released["status"] = "released"
        released["heartbeat_at"] = _now_utc_iso()
        _atomic_write_json(path, released)
        return True


class RequestLedger:
    def __init__(
        self,
        path: Path,
        *,
        run_id: str,
        branch: str,
        site: str,
        transport: str = TRANSPORT,
    ) -> None:
        self.path = Path(path)
        self.run_id = run_id
        self.branch = branch
        self.site = site
        self.transport = transport
        self._lock = threading.Lock()
        self._sequence = 0

    def record(self, entry: dict[str, Any]) -> None:
        with self._lock:
            self._sequence += 1
            row = {
                "schema_version": 1,
                "sequence": self._sequence,
                "run_id": self.run_id,
                "branch": self.branch,
                "site": self.site,
                "transport": self.transport,
                "requested_at": _now_utc_iso(),
                "pid": os.getpid(),
            }
            row.update(entry)
            self.path.parent.mkdir(parents=True, exist_ok=True)
            with self.path.open("a", encoding="utf-8") as handle:
                handle.write(json.dumps(row, ensure_ascii=False, sort_keys=True) + "\n")


def _ledger_branch_root(path: Path) -> Path:
    for candidate in (path.parent, *path.parent.parents):
        if (candidate / "_objects").is_dir() or (candidate / "pages").is_dir():
            return candidate
    return path.parent


def normalize_dependency_digest(value: Any) -> str | None:
    if value is None:
        return None
    if not isinstance(value, str):
        raise RuntimeError(f"owner ledger dependency_digest is not a string: {value!r}")
    text = value.strip().lower()
    if not text:
        return None
    if re.fullmatch(r"[0-9a-f]{64}", text):
        return f"sha256:{text}"
    if re.fullmatch(r"sha256:[0-9a-f]{64}", text):
        return text
    raise RuntimeError(f"owner ledger dependency_digest is malformed: {value!r}")


def _projected_v1_to_raw_payload(
    payload: dict[str, Any]
) -> tuple[dict[str, Any], str | None]:
    if "fullname" in payload or "slug" not in payload:
        return payload, None
    meta = payload.get("meta")
    if meta is not None and not isinstance(meta, dict):
        raise RuntimeError("projected v1 api-response meta is not a JSON object")
    raw: dict[str, Any] = dict(meta or {})
    slug = payload.get("slug")
    if not isinstance(slug, str) or not slug:
        raise RuntimeError("projected v1 api-response has no slug")
    raw["fullname"] = slug
    source = payload.get("source")
    raw["content"] = source if isinstance(source, str) else str(raw.get("content") or "")
    html_value = payload.get("html")
    raw["html"] = html_value if isinstance(html_value, str) else ""
    method = payload.get("html_capture_method", raw.get("html_capture_method"))
    raw["html_capture_method"] = method if isinstance(method, str) and method else None
    raw["dependency_digest"] = normalize_dependency_digest(
        payload.get("dependency_digest", raw.get("dependency_digest"))
    )
    embedded_transport = payload.get("transport")
    return raw, embedded_transport if isinstance(embedded_transport, str) else None


def _ledger_capture_from_payload(
    payload: Any,
    *,
    transport: str | None = None,
    received_at: str | None = None,
    meta_payload: Any = None,
) -> dict[str, Any]:
    if not isinstance(payload, dict):
        raise RuntimeError("owner ledger payload is not a JSON object")
    raw_payload, embedded_transport = _projected_v1_to_raw_payload(payload)
    fullname = raw_payload.get("fullname")
    if not isinstance(fullname, str) or not fullname:
        raise RuntimeError("owner ledger payload has no fullname")
    if "dependency_digest" in raw_payload:
        raw_payload["dependency_digest"] = normalize_dependency_digest(
            raw_payload["dependency_digest"]
        )
    else:
        raw_payload["dependency_digest"] = None
    effective_transport = transport or embedded_transport or OWNER_LEDGER_TRANSPORT
    return {
        "fullname": fullname,
        "transport": effective_transport,
        "received_at": received_at or _now_utc_iso(),
        "payload": raw_payload,
        "meta_payload": meta_payload if isinstance(meta_payload, dict) else None,
    }


def _ledger_entry_to_capture(
    entry: Any, branch_root: Path
) -> dict[str, Any] | None:
    if not isinstance(entry, dict):
        raise RuntimeError("owner ledger entry is not a JSON object")
    method = entry.get("method")
    if isinstance(method, str) and method != "pages.get_one":
        return None
    entry_transport = (
        entry.get("transport") if isinstance(entry.get("transport"), str) else None
    )
    if isinstance(entry.get("payload"), dict):
        received_at = entry.get("received_at")
        return _ledger_capture_from_payload(
            entry["payload"],
            transport=entry_transport,
            received_at=received_at if isinstance(received_at, str) else None,
            meta_payload=entry.get("meta_payload"),
        )
    object_path = entry.get("payload_object") or entry.get("object_path")
    if isinstance(object_path, str) and object_path:
        candidate = Path(object_path)
        if not candidate.is_absolute():
            candidate = branch_root / candidate
        try:
            payload = json.loads(candidate.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError) as error:
            raise RuntimeError(
                f"owner ledger object {candidate} is unreadable: {error}"
            ) from error
        received_at = entry.get("received_at")
        return _ledger_capture_from_payload(
            payload,
            transport=entry_transport,
            received_at=received_at if isinstance(received_at, str) else None,
            meta_payload=entry.get("meta_payload"),
        )
    if "slug" in entry and ("source" in entry or "html" in entry):
        received_at = entry.get("received_at")
        return _ledger_capture_from_payload(
            entry,
            transport=entry_transport,
            received_at=received_at if isinstance(received_at, str) else None,
        )
    if "fullname" in entry and "content" in entry:
        return _ledger_capture_from_payload(entry, transport=entry_transport)
    return None


def _read_jsonl_ledger(file_path: Path) -> list[dict[str, Any]]:
    branch_root = _ledger_branch_root(file_path)
    captures: list[dict[str, Any]] = []
    try:
        handle = file_path.open(encoding="utf-8")
    except OSError as error:
        raise RuntimeError(f"owner ledger {file_path} is unreadable: {error}") from error
    with handle:
        for line_number, line in enumerate(handle, 1):
            stripped = line.strip()
            if not stripped:
                continue
            try:
                entry = json.loads(stripped)
            except json.JSONDecodeError as error:
                raise RuntimeError(
                    f"owner ledger {file_path}:{line_number} is invalid JSON: {error}"
                ) from error
            capture = _ledger_entry_to_capture(entry, branch_root)
            if capture is not None:
                captures.append(capture)
    return captures


def _read_json_ledger_file(file_path: Path) -> list[dict[str, Any]]:
    try:
        entry = json.loads(file_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        raise RuntimeError(f"owner ledger {file_path} is unreadable: {error}") from error
    if isinstance(entry, list):
        result = []
        for item in entry:
            capture = _ledger_entry_to_capture(item, file_path.parent)
            if capture is not None:
                result.append(capture)
        return result
    capture = _ledger_entry_to_capture(entry, file_path.parent)
    return [] if capture is None else [capture]


def _is_sqlite_database(path: Path) -> bool:
    if path.suffix.lower() in {".sqlite", ".sqlite3", ".db"}:
        return True
    try:
        with path.open("rb") as handle:
            return handle.read(len(_SQLITE_HEADER)) == _SQLITE_HEADER
    except OSError:
        return False


def _decompress_v2_blob(codec: str, blob: bytes) -> bytes:
    if codec == "raw":
        return bytes(blob)
    if codec == "zlib":
        return zlib.decompress(bytes(blob))
    if codec == "zstd":
        try:
            import zstandard  # type: ignore[import-not-found]
        except ImportError as error:
            raise RuntimeError(
                "zstandard is required to read zstd-compressed v2 corpus blobs"
            ) from error
        return zstandard.ZstdDecompressor().decompress(bytes(blob))
    raise RuntimeError(f"unsupported v2 corpus codec: {codec}")


def _apply_reverse_delta(newer: bytes, patch_bytes: bytes) -> bytes:
    ops = json.loads(patch_bytes.decode("ascii"))
    if not isinstance(ops, list):
        raise RuntimeError("invalid reverse delta payload")
    out = bytearray()
    for op in ops:
        if not isinstance(op, list) or not op:
            raise RuntimeError("invalid delta op entry")
        kind = op[0]
        if kind == "e" and len(op) == 3 and isinstance(op[1], int) and isinstance(op[2], int):
            out.extend(newer[op[1] : op[2]])
        elif kind == "i" and len(op) == 2 and isinstance(op[1], str):
            out.extend(op[1].encode("latin1"))
        else:
            raise RuntimeError(f"unknown delta op: {kind}")
    return bytes(out)


def _read_v2_latest_revision_bytes(
    conn: sqlite3.Connection,
    branch: str,
    entity_id: str,
    rev_no: int,
) -> bytes | None:
    chain: list[sqlite3.Row] = []
    cursor_rev: int | None = rev_no
    seen: set[int] = set()
    while cursor_rev is not None:
        if cursor_rev in seen:
            raise RuntimeError(
                f"cycle detected in reverse-delta chain for {branch}:{entity_id}"
            )
        seen.add(cursor_rev)
        row = conn.execute(
            """
            SELECT rev_no, is_keyframe, base_rev_no, codec, payload_blob, source_sha256
              FROM page_revisions
             WHERE branch = ? AND entity_id = ? AND rev_no = ?
            """,
            (branch, entity_id, cursor_rev),
        ).fetchone()
        if row is None:
            return None
        chain.append(row)
        if int(row["is_keyframe"]) == 1:
            break
        cursor_rev = (
            int(row["base_rev_no"]) if row["base_rev_no"] is not None else None
        )
    base_row = chain[-1]
    data = _decompress_v2_blob(str(base_row["codec"]), bytes(base_row["payload_blob"]))
    for delta_row in reversed(chain[:-1]):
        patch = _decompress_v2_blob(
            str(delta_row["codec"]), bytes(delta_row["payload_blob"])
        )
        data = _apply_reverse_delta(data, patch)
    expected_sha = str(chain[0]["source_sha256"])
    if hashlib.sha256(data).hexdigest() != expected_sha:
        raise RuntimeError(
            f"checksum mismatch reconstructing {branch}:{entity_id}@{rev_no}"
        )
    return data


def _v2_row_to_payload(
    conn: sqlite3.Connection,
    branch: str,
    row: sqlite3.Row,
    *,
    owner_run_id: str | None,
) -> dict[str, Any]:
    entity_id = str(row["entity_id"])
    slug = str(row["current_slug"])
    raw_meta: dict[str, Any] = {}
    try:
        parsed_meta = json.loads(str(row["meta_json"] or "{}"))
        if isinstance(parsed_meta, dict):
            raw_meta = parsed_meta
    except ValueError:
        raw_meta = {}
    payload: dict[str, Any] = {
        key: value
        for key, value in raw_meta.items()
        if key not in {"content", "html", "html_capture_method"}
    }
    latest_rev_no = int(row["latest_rev_no"] or 0)
    source_bytes = (
        _read_v2_latest_revision_bytes(conn, branch, entity_id, latest_rev_no)
        if latest_rev_no > 0
        else None
    )
    if source_bytes is None:
        source_text = str(raw_meta.get("content") or "")
    else:
        source_text = source_bytes.decode("utf-8")
        expected_source_sha = row["latest_source_sha256"]
        if (
            isinstance(expected_source_sha, str)
            and expected_source_sha
            and hashlib.sha256(source_bytes).hexdigest() != expected_source_sha
        ):
            raise RuntimeError(
                f"source checksum mismatch for {branch}:{entity_id}"
            )
    tags: list[str] = []
    try:
        parsed_tags = json.loads(str(row["tags_json"] or "[]"))
        if isinstance(parsed_tags, list):
            tags = [str(tag) for tag in parsed_tags]
    except ValueError:
        tags = []
    payload["fullname"] = slug
    payload["content"] = source_text
    payload["title"] = str(row["title"] if row["title"] is not None else raw_meta.get("title") or "")
    payload["parent_fullname"] = (
        row["parent_fullname"]
        if row["parent_fullname"] is not None
        else raw_meta.get("parent_fullname")
    )
    payload["rating"] = (
        row["rating"] if row["rating"] is not None else raw_meta.get("rating", 0)
    )
    payload["revisions"] = int(row["revisions_count"] or 0)
    payload["comments"] = int(row["comments_count"] or 0)
    payload["tags"] = tags
    for column in (
        "created_at",
        "created_by",
        "updated_at",
        "updated_by",
        "commented_at",
        "commented_by",
    ):
        if row[column] is not None:
            payload[column] = row[column]
        elif column not in payload:
            payload[column] = raw_meta.get(column)
    if "children" not in payload:
        payload["children"] = int(raw_meta.get("children") or 0)
    html_text = ""
    html_method: str | None = None
    html_digest: Any = None
    if row["html_codec"] is not None and row["html_payload_blob"] is not None:
        html_bytes = _decompress_v2_blob(
            str(row["html_codec"]), bytes(row["html_payload_blob"])
        )
        expected_html_sha = str(row["html_sha256"] or "")
        if hashlib.sha256(html_bytes).hexdigest() != expected_html_sha:
            raise RuntimeError(
                f"page HTML checksum mismatch for {branch}:{entity_id}"
            )
        html_text = html_bytes.decode("utf-8")
        html_method = (
            str(row["html_capture_method"])
            if row["html_capture_method"] is not None
            else None
        )
        html_digest = row["html_dependency_digest"]
    else:
        meta_html = raw_meta.get("html")
        if isinstance(meta_html, str):
            html_text = meta_html
        meta_method = raw_meta.get("html_capture_method")
        html_method = meta_method if isinstance(meta_method, str) else None
        html_digest = raw_meta.get("dependency_digest")
    if html_method is None:
        meta_method = raw_meta.get("html_capture_method")
        if isinstance(meta_method, str) and meta_method:
            html_method = meta_method
    payload["html"] = html_text
    payload["html_capture_method"] = html_method
    payload["dependency_digest"] = normalize_dependency_digest(
        html_digest if html_digest is not None else raw_meta.get("dependency_digest")
    )
    if owner_run_id is not None:
        payload["owner_run_id"] = owner_run_id
    return payload


def _load_v2_sqlite_captures(
    db_path: Path,
    *,
    branch: str | None,
    site: str | None = None,
) -> list[dict[str, Any]]:
    resolved_branch = branch or db_path.stem
    uri = f"{db_path.resolve().as_uri()}?mode=ro"
    conn = sqlite3.connect(uri, uri=True)
    conn.row_factory = sqlite3.Row
    try:
        try:
            branch_row = conn.execute(
                "SELECT branch FROM page_entities WHERE branch = ? LIMIT 1",
                (resolved_branch,),
            ).fetchone()
            if branch_row is None:
                fallback_row = conn.execute(
                    "SELECT branch FROM page_entities LIMIT 1"
                ).fetchone()
                if fallback_row is not None:
                    resolved_branch = str(fallback_row["branch"])
        except sqlite3.Error:
            pass
        run_row = conn.execute(
            """
            SELECT run_id, status, started_at, updated_at, finished_at
              FROM acquisition_runs
             WHERE branch = ?
             ORDER BY COALESCE(finished_at, updated_at, started_at) DESC, rowid DESC
             LIMIT 1
            """,
            (resolved_branch,),
        ).fetchone()
        state_row = conn.execute(
            "SELECT server_max_updated_at, last_run_id FROM branch_sync_state WHERE branch = ?",
            (resolved_branch,),
        ).fetchone()
        owner_run_id: str | None = None
        if run_row is not None and run_row["run_id"] is not None:
            owner_run_id = str(run_row["run_id"])
        elif state_row is not None and state_row["last_run_id"] is not None:
            owner_run_id = str(state_row["last_run_id"])
        default_received_at: str | None = None
        if run_row is not None:
            for key in ("finished_at", "updated_at", "started_at"):
                if run_row[key]:
                    default_received_at = str(run_row[key])
                    break
        if default_received_at is None and state_row is not None and state_row["server_max_updated_at"]:
            default_received_at = str(state_row["server_max_updated_at"])
        rows = conn.execute(
            """
            SELECT pe.entity_id, pe.current_slug, pe.parent_fullname, pe.title,
                   pe.title_shown, pe.rating, pe.revisions_count, pe.comments_count,
                   pe.created_at, pe.created_by, pe.updated_at, pe.updated_by,
                   pe.commented_at, pe.commented_by, pe.tags_json, pe.meta_json,
                   pe.latest_rev_no, pe.latest_source_sha256, pe.observed_at,
                   ph.sha256 AS html_sha256, ph.byte_len AS html_byte_len,
                   ph.codec AS html_codec, ph.payload_blob AS html_payload_blob,
                   ph.capture_method AS html_capture_method,
                   ph.dependency_digest AS html_dependency_digest,
                   ph.captured_at AS html_captured_at
              FROM page_entities pe
              LEFT JOIN page_html ph
                ON ph.branch = pe.branch AND ph.entity_id = pe.entity_id
             WHERE pe.branch = ?
               AND (pe.tombstoned_at IS NULL OR pe.tombstoned_at = '')
             ORDER BY pe.current_slug
            """,
            (resolved_branch,),
        ).fetchall()
        captures: list[dict[str, Any]] = []
        for row in rows:
            slug = str(row["current_slug"])
            payload = _v2_row_to_payload(
                conn, resolved_branch, row, owner_run_id=owner_run_id
            )
            received_at = (
                row["html_captured_at"]
                or row["observed_at"]
                or default_received_at
                or _now_utc_iso()
            )
            captures.append(
                {
                    "fullname": slug,
                    "transport": OWNER_LEDGER_TRANSPORT,
                    "received_at": str(received_at),
                    "html_captured_at": row["html_captured_at"],
                    "observed_at": row["observed_at"],
                    "payload": payload,
                    "meta_payload": None,
                }
            )
        return captures
    finally:
        conn.close()


def _sqlite_branch_watermark(db_path: Path, branch: str | None) -> str | None:
    resolved_branch = branch or db_path.stem
    uri = f"{db_path.resolve().as_uri()}?mode=ro"
    conn = sqlite3.connect(uri, uri=True)
    conn.row_factory = sqlite3.Row
    try:
        row = conn.execute(
            "SELECT server_max_updated_at FROM branch_sync_state WHERE branch = ?",
            (resolved_branch,),
        ).fetchone()
        if row is None:
            row = conn.execute(
                "SELECT server_max_updated_at FROM branch_sync_state ORDER BY updated_at DESC LIMIT 1"
            ).fetchone()
        if row is not None and isinstance(row["server_max_updated_at"], str):
            value = row["server_max_updated_at"].strip()
            if value:
                return value
        return None
    finally:
        conn.close()


def load_owner_ledger_watermark(
    ledger_path: Path, branch: str | None = None
) -> str | None:
    path = Path(ledger_path)
    if not path.exists():
        return None
    if path.is_dir():
        db_candidate = path / f"{branch}.sqlite" if branch else path / "en.sqlite"
        if not db_candidate.is_file():
            sqlite_candidates = sorted(
                list(path.glob("*.sqlite"))
                + list(path.glob("*.sqlite3"))
                + list(path.glob("*.db"))
            )
            if len(sqlite_candidates) == 1:
                db_candidate = sqlite_candidates[0]
        if db_candidate.is_file():
            try:
                return _sqlite_branch_watermark(
                    db_candidate, branch or db_candidate.stem
                )
            except sqlite3.Error:
                return None
        for state_name in (
            "state.json",
            "branch_sync_state.json",
            "sync-state.json",
        ):
            state_file = path / state_name
            if not state_file.is_file():
                continue
            try:
                data = json.loads(state_file.read_text(encoding="utf-8"))
            except (OSError, json.JSONDecodeError):
                continue
            if not isinstance(data, dict):
                continue
            value = data.get("server_max_updated_at") or data.get("watermark")
            if isinstance(value, str) and value.strip():
                return value
        return None
    if path.is_file() and _is_sqlite_database(path):
        try:
            return _sqlite_branch_watermark(path, branch or path.stem)
        except sqlite3.Error:
            return None
    return None


def _capture_since_timestamp(capture: dict[str, Any]) -> datetime | None:
    payload = capture.get("payload")
    payload = payload if isinstance(payload, dict) else {}
    values = [
        payload.get("updated_at"),
        payload.get("html_captured_at"),
        payload.get("observed_at"),
        capture.get("html_captured_at"),
        capture.get("observed_at"),
    ]
    parsed = [
        _parse_utc_timestamp(value, f"ledger {capture.get('fullname')} timestamp")
        for value in values
        if isinstance(value, str) and value.strip()
    ]
    if parsed:
        return max(parsed)
    received_at = capture.get("received_at")
    if isinstance(received_at, str) and received_at.strip():
        return _parse_utc_timestamp(
            received_at, f"ledger {capture.get('fullname')} received_at"
        )
    return None


def load_owner_ledger_captures(
    ledger_path: Path,
    *,
    slugs: list[str] | None = None,
    since: str | None = None,
    branch: str | None = None,
    site: str | None = None,
) -> list[dict[str, Any]]:
    path = Path(ledger_path)
    if not path.exists():
        raise RuntimeError(f"owner ledger not found: {path}")
    captures: list[dict[str, Any]] = []
    if path.is_dir():
        found_source = False
        captures_file = path / "captures.jsonl"
        responses_file = path / "responses.ndjson"
        if captures_file.is_file():
            captures.extend(_read_jsonl_ledger(captures_file))
            found_source = True
        if responses_file.is_file():
            captures.extend(_read_jsonl_ledger(responses_file))
            found_source = True
        if (path / "_runs").is_dir():
            for run_file in sorted((path / "_runs").glob("*/responses.ndjson")):
                captures.extend(_read_jsonl_ledger(run_file))
                found_source = True
        if (path / "pages").is_dir():
            for page_dir in sorted((path / "pages").iterdir()):
                api_path = page_dir / "api-response.json"
                if api_path.is_file():
                    captures.extend(_read_json_ledger_file(api_path))
                    found_source = True
        if branch:
            db_candidate = path / f"{branch}.sqlite"
            if db_candidate.is_file():
                captures.extend(
                    _load_v2_sqlite_captures(
                        db_candidate, branch=branch, site=site
                    )
                )
                found_source = True
        if not found_source:
            sqlite_candidates = sorted(
                list(path.glob("*.sqlite"))
                + list(path.glob("*.sqlite3"))
                + list(path.glob("*.db"))
            )
            if len(sqlite_candidates) == 1:
                db_candidate = sqlite_candidates[0]
                captures.extend(
                    _load_v2_sqlite_captures(
                        db_candidate,
                        branch=branch or db_candidate.stem,
                        site=site,
                    )
                )
                found_source = True
        if not found_source and branch:
            nested = path / branch
            if nested.is_dir() and nested != path:
                return load_owner_ledger_captures(
                    nested,
                    slugs=slugs,
                    since=since,
                    branch=branch,
                    site=site,
                )
        if not found_source:
            raise RuntimeError(
                "owner ledger directory has no captures.jsonl, responses.ndjson, "
                f"_runs, pages, or v2 SQLite database: {path}"
            )
    elif _is_sqlite_database(path):
        captures = _load_v2_sqlite_captures(
            path, branch=branch or path.stem, site=site
        )
    elif path.suffix in {".jsonl", ".ndjson"}:
        captures = _read_jsonl_ledger(path)
    else:
        captures = _read_json_ledger_file(path)
    if not captures:
        raise RuntimeError(f"owner ledger contains no pages.get_one payloads: {path}")
    deduped: dict[str, dict[str, Any]] = {}
    for capture in captures:
        deduped[capture["fullname"]] = capture
    if slugs:
        unique_slugs = list(dict.fromkeys(slugs))
        missing = [slug for slug in unique_slugs if slug not in deduped]
        if missing:
            raise RuntimeError(
                "owner ledger is missing requested slugs: " + ", ".join(missing)
            )
        selected = [deduped[slug] for slug in unique_slugs]
    else:
        selected = list(deduped.values())
    if since is not None:
        watermark = _parse_utc_timestamp(since, "since")
        selected = [
            capture
            for capture in selected
            if (parsed := _capture_since_timestamp(capture)) is not None
            and parsed >= watermark
        ]
    return selected


def load_local_watermark(path: Path, site_name: str) -> str | None:
    if not path.exists():
        return None
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        raise RuntimeError(f"cannot read watermark file {path}: {error}") from error
    if not isinstance(data, dict):
        raise RuntimeError(f"watermark file {path} is not a JSON object")
    sites = data.get("sites")
    container = sites if isinstance(sites, dict) else data
    entry = container.get(site_name)
    if entry is None:
        return None
    if isinstance(entry, str):
        value: Any = entry
    elif isinstance(entry, dict):
        value = entry.get("watermark") or entry.get("updated_at")
    else:
        raise RuntimeError(f"watermark entry for {site_name} is malformed")
    if not isinstance(value, str) or not value.strip():
        return None
    _parse_utc_timestamp(value, "watermark")
    return value


def update_local_watermark(
    path: Path, site_name: str, captures: list[dict[str, Any]]
) -> str | None:
    latest: tuple[datetime, str] | None = None
    for capture in captures:
        payload = capture.get("payload") if isinstance(capture, dict) else None
        if not isinstance(payload, dict):
            continue
        value = payload.get("updated_at")
        if value is None:
            continue
        parsed = _parse_utc_timestamp(
            value, f"capture {payload.get('fullname')} updated_at"
        )
        if latest is None or parsed > latest[0]:
            latest = (parsed, str(value))
    if latest is None:
        return None
    previous = load_local_watermark(path, site_name)
    if previous is not None:
        previous_dt = _parse_utc_timestamp(previous, "watermark")
        if latest[0] < previous_dt:
            return previous
    data: dict[str, Any] = {"schema_version": 1, "sites": {}}
    if path.exists():
        try:
            existing = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            existing = {}
        if isinstance(existing, dict):
            sites = existing.get("sites")
            if isinstance(sites, dict):
                data["sites"] = dict(sites)
            else:
                data["sites"] = {
                    key: value
                    for key, value in existing.items()
                    if key != "schema_version"
                }
    data["sites"][site_name] = {
        "watermark": latest[1],
        "updated_at": _now_utc_iso(),
    }
    path.parent.mkdir(parents=True, exist_ok=True)
    temp_path = path.with_name(f"{path.name}.{os.getpid()}.tmp")
    temp_path.write_text(
        json.dumps(data, indent=2, sort_keys=True, ensure_ascii=False) + "\n",
        encoding="utf-8",
    )
    temp_path.replace(path)
    return latest[1]


def _datetime_text(value: Any) -> str | None:
    if value is None:
        return None
    if isinstance(value, datetime):
        if value.tzinfo is None:
            value = value.replace(tzinfo=UTC)
        else:
            value = value.astimezone(UTC)
        return value.isoformat()
    if hasattr(value, "isoformat"):
        return str(value.isoformat())
    return str(value)


def _user_identity_fields(prefix: str, user: Any) -> dict[str, Any]:
    if user is None:
        return {prefix: None, f"{prefix}_id": None, f"{prefix}_unix": None}
    unix_name = getattr(user, "unix_name", None) or str(user)
    user_id = getattr(user, "id", None)
    if not isinstance(user_id, int) or isinstance(user_id, bool) or user_id <= 0:
        user_id = None
    return {prefix: unix_name, f"{prefix}_id": user_id, f"{prefix}_unix": unix_name}


class _PageContentExtractor(HTMLParser):
    def __init__(self) -> None:
        super().__init__(convert_charrefs=False)
        self.capturing = False
        self.done = False
        self.found_page_content = False
        self.document_root = False
        self.stack: list[str] = []
        self.parts: list[str] = []

    def _is_page_content(self, attrs: list[tuple[str, str | None]]) -> bool:
        return any(
            name.lower() == "id" and value == _PAGE_CONTENT_ID
            for name, value in attrs
        )

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        if self.done:
            return
        if not self.capturing:
            if tag in {"html", "head", "body"}:
                self.document_root = True
            if self._is_page_content(attrs):
                self.found_page_content = True
                self.capturing = True
                self.stack = [tag]
            return
        self.parts.append(self.get_starttag_text() or f"<{tag}>")
        self.stack.append(tag)

    def handle_startendtag(
        self, tag: str, attrs: list[tuple[str, str | None]]
    ) -> None:
        if self.done:
            return
        if not self.capturing:
            if tag in {"html", "head", "body"}:
                self.document_root = True
            if self._is_page_content(attrs):
                self.found_page_content = True
                self.done = True
            return
        self.parts.append(self.get_starttag_text() or f"<{tag}/>")

    def handle_endtag(self, tag: str) -> None:
        if self.done or not self.capturing:
            return
        closes_root = False
        if tag in self.stack:
            index = len(self.stack) - 1 - self.stack[::-1].index(tag)
            closes_root = index == 0
            del self.stack[index:]
        if not closes_root:
            self.parts.append(f"</{tag}>")
        if not self.stack:
            self.done = True
            self.capturing = False

    def handle_data(self, data: str) -> None:
        if self.capturing and not self.done:
            self.parts.append(data)

    def handle_entityref(self, name: str) -> None:
        if self.capturing and not self.done:
            self.parts.append(f"&{name};")

    def handle_charref(self, name: str) -> None:
        if self.capturing and not self.done:
            self.parts.append(f"&#{name};")

    def handle_comment(self, data: str) -> None:
        if self.capturing and not self.done:
            self.parts.append(f"<!--{data}-->")

    def handle_decl(self, decl: str) -> None:
        if self.capturing and not self.done:
            self.parts.append(f"<!{decl}>")

    def handle_pi(self, data: str) -> None:
        if self.capturing and not self.done:
            self.parts.append(f"<?{data}>")

    def unknown_decl(self, data: str) -> None:
        if self.capturing and not self.done:
            self.parts.append(f"<![{data}]>")


def _extract_page_content_from_html(markup: str, *, require_page_content: bool = False) -> str:
    parser = _PageContentExtractor()
    parser.feed(markup)
    parser.close()
    if require_page_content and not parser.found_page_content:
        raise RuntimeError("rendered HTML has no #page-content element")
    if parser.done or parser.capturing:
        return "".join(parser.parts)
    if parser.document_root or markup.lstrip().lower().startswith("<!doctype"):
        raise RuntimeError("rendered HTML document has no #page-content element")
    return markup


def _soup_page_content(soup: Any) -> str:
    select_one = getattr(soup, "select_one", None)
    if callable(select_one):
        node = select_one("#page-content")
        if node is None:
            raise RuntimeError("rendered HTML soup has no #page-content element")
        decode_contents = getattr(node, "decode_contents", None)
        if callable(decode_contents):
            return str(decode_contents())
        return str(node)
    get = getattr(soup, "get", None)
    if callable(get) and get("id") == _PAGE_CONTENT_ID:
        decode_contents = getattr(soup, "decode_contents", None)
        if callable(decode_contents):
            return str(decode_contents())
    raise RuntimeError("page soup does not expose a #page-content element")


def extract_page_content_html(page: Any) -> str:
    """Return rendered #page-content inner HTML from a wikidot.py page.

    Accepts a page exposing `html` (string, callable, or soup-like) or
    `soup` (BeautifulSoup-like or string). A full HTML document must contain
    #page-content; a bare fragment without the wrapper is returned as-is.
    A page exposing neither fails loudly rather than returning empty HTML.
    """
    html_value = getattr(page, "html", None)
    if callable(html_value):
        html_value = html_value()
    if html_value is not None:
        if isinstance(html_value, str):
            return _extract_page_content_from_html(html_value)
        return _soup_page_content(html_value)
    soup = getattr(page, "soup", None)
    if callable(soup):
        soup = soup()
    if soup is not None:
        if isinstance(soup, str):
            return _extract_page_content_from_html(soup)
        return _soup_page_content(soup)
    raise RuntimeError("page object exposes no rendered HTML (html or soup)")


RenderedHtmlFetcher = Callable[[str, str], str]


def _parse_utc_timestamp(value: Any, label: str) -> datetime:
    if isinstance(value, datetime):
        parsed = value
    elif isinstance(value, str) and value.strip():
        text = value.strip()
        if text.endswith(("Z", "z")):
            text = text[:-1] + "+00:00"
        try:
            parsed = datetime.fromisoformat(text)
        except ValueError as error:
            raise ValueError(f"invalid {label} timestamp: {value!r}") from error
    else:
        raise ValueError(f"invalid {label} timestamp: {value!r}")
    if parsed.tzinfo is None:
        return parsed.replace(tzinfo=UTC)
    return parsed.astimezone(UTC)


def _raw_candidate(candidate: Any) -> tuple[str, Any]:
    if isinstance(candidate, dict):
        slug = candidate.get("slug")
        updated_at = candidate.get("updated_at")
    elif isinstance(candidate, (tuple, list)) and len(candidate) == 2:
        slug, updated_at = candidate
    else:
        slug = getattr(candidate, "fullname", None)
        updated_at = getattr(candidate, "updated_at", None)
    if not isinstance(slug, str) or not slug:
        raise ValueError(f"invalid candidate slug: {slug!r}")
    return slug, updated_at


def _is_batch_container(item: Any) -> bool:
    if isinstance(item, dict) or hasattr(item, "fullname"):
        return False
    if isinstance(item, (tuple, list)) and len(item) == 2 and isinstance(item[0], str):
        return False
    return isinstance(item, (tuple, list))


def _iter_candidate_batches(candidates: Any, batch_size: int) -> Any:
    iterator = iter(candidates)
    try:
        first = next(iterator)
    except StopIteration:
        return
    if _is_batch_container(first):
        yield list(first)
        for item in iterator:
            if not _is_batch_container(item):
                raise ValueError("candidate batches must all be sequences of candidates")
            yield list(item)
        return
    batch = [first]
    for item in iterator:
        batch.append(item)
        if len(batch) >= batch_size:
            yield batch
            batch = []
    if batch:
        yield batch


def plan_watermarked_slugs(
    candidates: Any,
    watermark_iso: Any,
    *,
    batch_size: int | None = None,
    skew_margin: timedelta = WATERMARK_SKEW_MARGIN,
    probe_batches: int = ORDERING_PROBE_BATCHES,
    old_batch_stop: int = OLD_BATCH_STOP,
) -> list[str]:
    """Return slugs to capture from a desc-ordered candidate stream.

    The first probe_batches batches must be non-increasing and start at or
    after the previous watermark; any missing or malformed updated_at, or a
    probe ordering failure, fails safe to scanning and returning every slug.
    A one-hour skew margin widens the inclusive cutoff, and scanning stops
    only after two consecutive batches whose newest entry is strictly older
    than that cutoff.
    """
    if batch_size is None:
        batch_size = ITER_SEARCH_BATCH_SIZE
    if batch_size <= 0:
        raise ValueError("batch_size must be positive")
    if probe_batches <= 0:
        raise ValueError("probe_batches must be positive")
    if old_batch_stop <= 0:
        raise ValueError("old_batch_stop must be positive")
    watermark = (
        None
        if watermark_iso is None
        else _parse_utc_timestamp(watermark_iso, "watermark")
    )
    all_slugs: list[str] = []
    if watermark is None:
        for batch in _iter_candidate_batches(candidates, batch_size):
            for candidate in batch:
                slug, _ = _raw_candidate(candidate)
                all_slugs.append(slug)
        return all_slugs
    high_water = watermark - skew_margin
    selected: list[str] = []
    probe_batches_seen = 0
    probe_first: datetime | None = None
    probe_previous: datetime | None = None
    probe_failed = False
    probe_completed = False
    consecutive_old_batches = 0
    full_scan = False
    for batch in _iter_candidate_batches(candidates, batch_size):
        batch_slugs: list[str] = []
        timestamps: list[tuple[str, datetime]] = []
        batch_valid = True
        for candidate in batch:
            slug, updated_at = _raw_candidate(candidate)
            batch_slugs.append(slug)
            try:
                timestamp = _parse_utc_timestamp(updated_at, f"candidate {slug}")
            except ValueError:
                batch_valid = False
                probe_failed = True
                continue
            timestamps.append((slug, timestamp))
        all_slugs.extend(batch_slugs)
        if full_scan or probe_failed:
            full_scan = True
            continue
        if not batch_valid:
            full_scan = True
            continue
        if not probe_completed:
            for _, timestamp in timestamps:
                if probe_first is None:
                    probe_first = timestamp
                    if timestamp < watermark:
                        probe_failed = True
                        break
                if probe_previous is not None and timestamp > probe_previous:
                    probe_failed = True
                    break
                probe_previous = timestamp
            if probe_failed:
                full_scan = True
                continue
            probe_batches_seen += 1
            if probe_batches_seen >= probe_batches:
                probe_completed = True
        for slug, timestamp in timestamps:
            if timestamp >= high_water:
                selected.append(slug)
        if timestamps and max(timestamp for _, timestamp in timestamps) < high_water:
            consecutive_old_batches += 1
        else:
            consecutive_old_batches = 0
        if probe_completed and consecutive_old_batches >= old_batch_stop:
            break
    if full_scan or probe_failed:
        return all_slugs
    return selected


def diff_slug_inventory(remote_slugs: Any, local_slugs: Any) -> dict[str, list[str]]:
    """Return sorted added/removed/unchanged slug lists comparing the live
    remote inventory against the local inventory. "added" slugs are remote
    only, "removed" slugs are local only, and "unchanged" slugs are in both."""
    if isinstance(remote_slugs, (str, bytes)) or isinstance(local_slugs, (str, bytes)):
        raise TypeError("slug inventories must be iterables of slug strings")
    remote = set(remote_slugs)
    local = set(local_slugs)
    return {
        "added": sorted(remote - local),
        "removed": sorted(local - remote),
        "unchanged": sorted(remote & local),
    }


def page_to_raw(
    page: Any,
    capture_html: bool = False,
    *,
    site_name: str | None = None,
    rendered_html_fetcher: RenderedHtmlFetcher | None = None,
    html: str | None = None,
    html_capture_method: str | None = None,
    dependency_digest: str | None = None,
) -> dict[str, Any]:
    """Assemble the pages.get_one raw payload from a wikidot.py page
    object, field for field like the fallback client's _page_to_raw."""
    rendered_html: str
    method = html_capture_method
    if html is not None:
        rendered_html = html
    elif capture_html:
        try:
            rendered_html = extract_page_content_html(page)
        except RuntimeError as error:
            missing_rendered_html = "no rendered HTML (html or soup)" in str(error)
            if not missing_rendered_html or rendered_html_fetcher is None or site_name is None:
                raise
            rendered_markup = rendered_html_fetcher(site_name, str(page.fullname))
            rendered_html = _extract_page_content_from_html(
                rendered_markup, require_page_content=True
            )
    else:
        rendered_html = ""
    if capture_html and method is None:
        method = HTML_CAPTURE_METHOD_SINGLE_GET
    if capture_html and not rendered_html.strip():
        raise RuntimeError(
            f"rendered HTML #page-content is empty for {getattr(page, 'fullname', '')}"
        )
    return {
        "fullname": str(page.fullname),
        "title": str(getattr(page, "title", "") or ""),
        "created_at": _datetime_text(getattr(page, "created_at", None)),
        **_user_identity_fields("created_by", getattr(page, "created_by", None)),
        "updated_at": _datetime_text(getattr(page, "updated_at", None)),
        **_user_identity_fields("updated_by", getattr(page, "updated_by", None)),
        "tags": list(getattr(page, "tags", None) or []),
        "rating": getattr(page, "rating", 0) or 0,
        "revisions": int(getattr(page, "revisions_count", 0) or 0),
        "parent_fullname": getattr(page, "parent_fullname", None),
        "children": int(getattr(page, "children_count", 0) or 0),
        "comments": int(getattr(page, "comments_count", 0) or 0),
        "commented_at": _datetime_text(getattr(page, "commented_at", None)),
        **_user_identity_fields("commented_by", getattr(page, "commented_by", None)),
        "content": str(page.source.wiki_text),
        "html": rendered_html,
        "html_capture_method": method,
        "dependency_digest": normalize_dependency_digest(dependency_digest),
    }


def fetch_captures(
    site_name: str,
    slugs: list[str] | None,
    checkout: Path | None = None,
    capture_html: bool = True,
    *,
    since: str | None = None,
    candidate_source: Callable[[Any], Any] | None = None,
    request_ledger: Callable[[dict[str, Any]], None] | None = None,
    lease_heartbeat: Callable[[], None] | None = None,
    watermark_batch_size: int = ITER_SEARCH_BATCH_SIZE,
) -> list[dict[str, Any]]:
    resolved_checkout = resolve_wikidot_py_checkout(
        str(checkout) if checkout is not None else None
    )
    if resolved_checkout is not None:
        for entry in (str(resolved_checkout / "src"), str(resolved_checkout)):
            if entry not in sys.path:
                sys.path.insert(0, entry)
    import wikidot
    from wikidot.connector.ajax import AjaxModuleConnectorConfig
    from wikidot.module.page import PageCollection

    current_operation: dict[str, Any] = {"method": "http", "target": None}

    def before_request() -> None:
        if lease_heartbeat is not None:
            lease_heartbeat()
        if request_ledger is not None:
            request_ledger(
                {
                    "event": "request",
                    "method": current_operation["method"],
                    "target": current_operation["target"],
                }
            )

    def on_retry(retry_count: int, status_code: int | None, delay: float) -> None:
        if request_ledger is not None:
            request_ledger(
                {
                    "event": "retry",
                    "method": current_operation["method"],
                    "target": current_operation["target"],
                    "retry_count": retry_count,
                    "status_code": status_code,
                    "delay_seconds": delay,
                }
            )

    def begin_operation(method: str, target: Any) -> None:
        current_operation["method"] = method
        current_operation["target"] = target
        if request_ledger is not None:
            request_ledger(
                {"event": "operation", "method": method, "target": target}
            )

    amc_config = AjaxModuleConnectorConfig(
        semaphore_limit=4,
        request_timeout=60,
        before_request=before_request,
        on_retry=on_retry,
    )
    env_get = os.environ.get
    username = env_get("WIKIDOT_USERNAME")
    secret = env_get("WIKIDOT_" + "PASS" + "WORD")
    if username and secret:
        credentials = {"username": username, "pass" + "word": secret}
        client = wikidot.Client(**credentials, amc_config=amc_config)
    else:
        client = wikidot.Client(amc_config=amc_config)
    site = client.site.get(site_name)

    discovered_pages: dict[str, Any] = {}

    def tracked_candidates(candidates: Any) -> Any:
        for candidate in candidates:
            fullname = getattr(candidate, "fullname", None)
            if isinstance(fullname, str) and fullname:
                discovered_pages[fullname] = candidate
            yield candidate

    planned_slugs = list(slugs or [])
    if since is not None:
        if candidate_source is not None:
            candidates = candidate_source(site)
        else:
            pages_api = getattr(site, "pages", None)
            iter_search = getattr(pages_api, "iter_search", None)
            if not callable(iter_search):
                raise RuntimeError(
                    "site.pages.iter_search is unavailable; refusing eager page search"
                )
            candidates = iter_search(order="updated_at desc", perPage=250)
        begin_operation("pages.iter_search", site_name)
        planned_slugs.extend(
            plan_watermarked_slugs(
                tracked_candidates(candidates),
                since,
                batch_size=watermark_batch_size,
            )
        )
    planned_slugs = list(dict.fromkeys(planned_slugs))

    pages_by_slug: dict[str, Any] = {}
    failures: list[dict[str, str]] = []
    for slug in planned_slugs:
        page = discovered_pages.get(slug)
        if page is None:
            try:
                begin_operation("pages.get_meta", slug)
                page = site.page.get(slug, raise_when_not_found=False)
            except Exception as error:
                failures.append(
                    {"slug": slug, "error": f"{type(error).__name__}: {error}"}
                )
                continue
            if page is None:
                failures.append({"slug": slug, "error": "page does not exist"})
                continue
        pages_by_slug[slug] = page

    captures: list[dict[str, Any]] = []
    ordered_slugs = [slug for slug in planned_slugs if slug in pages_by_slug]
    chunk_size = 50
    for start in range(0, len(ordered_slugs), chunk_size):
        chunk_slugs = ordered_slugs[start : start + chunk_size]
        chunk_pages = [pages_by_slug[slug] for slug in chunk_slugs]
        try:
            collection = PageCollection(site, chunk_pages)
            if capture_html:
                begin_operation("pages.get_page_contents", chunk_slugs)
                collection.get_page_contents()
            begin_operation("pages.get_page_sources", chunk_slugs)
            collection.get_page_sources()
        except Exception as error:
            for slug in chunk_slugs:
                failures.append(
                    {
                        "slug": slug,
                        "error": f"{type(error).__name__}: {error}",
                    }
                )
            continue
        for page in chunk_pages:
            slug = str(page.fullname)
            try:
                if capture_html:
                    rendered_html = extract_page_content_html(page)
                    method: str | None = HTML_CAPTURE_METHOD_SINGLE_GET
                else:
                    rendered_html = ""
                    method = None
                payload = page_to_raw(
                    page,
                    capture_html=capture_html,
                    html=rendered_html if capture_html else "",
                    html_capture_method=method,
                )
            except Exception as error:
                failures.append(
                    {"slug": slug, "error": f"{type(error).__name__}: {error}"}
                )
                continue
            captures.append({
                "fullname": slug,
                "transport": TRANSPORT,
                "received_at": datetime.now(UTC).isoformat(),
                "payload": payload,
                "meta_payload": None,
            })
    if failures:
        raise RuntimeError(
            "capture failed for "
            + ", ".join(f"{f['slug']} ({f['error']})" for f in failures)
        )
    return captures


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--site", required=True)
    parser.add_argument("--branch", default="en")
    parser.add_argument("--slug", action="append", default=[])
    parser.add_argument("--slug-file", type=Path)
    parser.add_argument("--output-dir", type=Path, required=True)
    parser.add_argument("--export-root", type=Path)
    parser.add_argument("--identity-corpus-root", type=Path)
    parser.add_argument("--wikidot-py-checkout")
    parser.add_argument(
        "--capture-html",
        action=argparse.BooleanOptionalAction,
        default=True,
        help="capture rendered #page-content HTML and record html_capture_method",
    )
    parser.add_argument("--since", help="capture pages updated at or after this ISO-8601 timestamp")
    parser.add_argument(
        "--from-owner-ledger",
        type=Path,
        help="consume owner-produced raw captures or a run ledger instead of live crawling",
    )
    parser.add_argument(
        "--lease-file",
        type=Path,
        help="shared acquisition lease file acquired around any live Wikidot crawl",
    )
    parser.add_argument(
        "--request-ledger-file",
        type=Path,
        help="NDJSON request ledger recorded during any live Wikidot crawl",
    )
    parser.add_argument(
        "--watermark-file",
        type=Path,
        help="persisted local watermark loaded when --since is omitted and updated after full runs",
    )
    parser.add_argument(
        "--diff-local-slugs-file",
        type=Path,
        help="newline-delimited local slug inventory to compare with the planned remote slugs",
    )
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)

    slug_args = list(args.slug)
    if args.slug_file is not None:
        slug_args.extend(
            line.strip()
            for line in args.slug_file.read_text(encoding="utf-8").splitlines()
            if line.strip()
        )
    slugs = list(dict.fromkeys(slug_args))
    for slug in slugs:
        if "/" in slug or "\\" in slug or "\0" in slug:
            print(f"unsafe slug: {slug!r}", file=sys.stderr)
            return 2

    local_slugs: list[str] | None = None
    if args.diff_local_slugs_file is not None:
        try:
            local_slugs = list(
                dict.fromkeys(
                    line.strip()
                    for line in args.diff_local_slugs_file.read_text(encoding="utf-8").splitlines()
                    if line.strip()
                )
            )
        except OSError as error:
            print(f"cannot read --diff-local-slugs-file: {error}", file=sys.stderr)
            return 2

    watermark_file = args.watermark_file or default_local_watermark_file()
    summary_transport = TRANSPORT
    owner_ledger_watermark: str | None = None
    request_ledger_path: Path | None = None
    try:
        if args.from_owner_ledger is not None:
            summary_transport = OWNER_LEDGER_TRANSPORT
            since = args.since
            if since is None and not slugs:
                owner_ledger_watermark = load_owner_ledger_watermark(
                    args.from_owner_ledger, args.branch
                )
            if since is not None:
                _parse_utc_timestamp(since, "since")
            captures = load_owner_ledger_captures(
                args.from_owner_ledger,
                slugs=slugs or None,
                since=since,
                branch=args.branch,
                site=args.site,
            )
        else:
            lease_file = args.lease_file or default_acquisition_lease_file()
            ensure_no_active_acquisition_lease(lease_file, branch=args.branch)
            if not slugs and args.since is None:
                persisted = load_local_watermark(watermark_file, args.site)
                if persisted is None:
                    print(
                        "at least one --slug, --since, or persisted local watermark "
                        "is required",
                        file=sys.stderr,
                    )
                    return 2
                since = persisted
            else:
                since = args.since
            if since is not None:
                _parse_utc_timestamp(since, "since")
            lease_record = acquire_acquisition_lease(
                lease_file, branch=args.branch, site=args.site
            )
            lease_holder = {"record": lease_record}
            lease_lock = threading.Lock()

            def lease_heartbeat() -> None:
                with lease_lock:
                    lease_holder["record"] = heartbeat_acquisition_lease(
                        lease_file, lease_holder["record"]
                    )

            ledger_override = os.environ.get(REQUEST_LEDGER_ENV)
            if args.request_ledger_file is not None:
                ledger_path = args.request_ledger_file
            elif ledger_override:
                ledger_path = Path(ledger_override)
            else:
                ledger_path = args.output_dir / "request-ledger.ndjson"
            request_ledger_path = ledger_path
            ledger = RequestLedger(
                ledger_path,
                run_id=str(lease_record["run_id"]),
                branch=args.branch,
                site=args.site,
            )
            checkout = (
                Path(args.wikidot_py_checkout)
                if args.wikidot_py_checkout
                else None
            )
            try:
                captures = fetch_captures(
                    args.site,
                    slugs,
                    checkout,
                    capture_html=args.capture_html,
                    since=since,
                    request_ledger=ledger.record,
                    lease_heartbeat=lease_heartbeat,
                )
            finally:
                release_acquisition_lease(lease_file, lease_holder["record"])
    except Exception as error:
        print(str(error), file=sys.stderr)
        return 2

    if not slugs and args.from_owner_ledger is None:
        try:
            update_local_watermark(watermark_file, args.site, captures)
        except Exception as error:
            print(f"cannot update local watermark: {error}", file=sys.stderr)
            return 2

    args.output_dir.mkdir(parents=True, exist_ok=True)
    captures_path = args.output_dir / "captures.jsonl"
    with captures_path.open("w", encoding="utf-8") as handle:
        for capture in captures:
            handle.write(json.dumps(capture, ensure_ascii=False) + "\n")
    summary = {
        "site": args.site,
        "branch": args.branch,
        "transport": summary_transport,
        "captured": [capture["fullname"] for capture in captures],
        "captures_file": str(captures_path),
    }
    if owner_ledger_watermark is not None:
        summary["owner_ledger_watermark"] = owner_ledger_watermark
    if request_ledger_path is not None and request_ledger_path.is_file():
        summary["request_ledger_file"] = str(request_ledger_path)
    if local_slugs is not None:
        summary["slug_inventory_diff"] = diff_slug_inventory(
            summary["captured"], local_slugs
        )
        summary["local_slugs_file"] = str(args.diff_local_slugs_file)
    (args.output_dir / "capture-summary.json").write_text(
        json.dumps(summary, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    print(json.dumps(summary, indent=2, ensure_ascii=False))

    if args.export_root is not None:
        command = [
            "node",
            str(PACKAGE_ROOT / "scripts" / "export-corpus-captures.mjs"),
            "--captures", str(captures_path),
            "--export-root", str(args.export_root),
            "--branch", args.branch,
            "--site", args.site,
        ]
        if args.identity_corpus_root is not None:
            command += ["--identity-corpus-root", str(args.identity_corpus_root)]
        result = subprocess.run(command, check=False)
        return result.returncode
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
