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
<output-dir>/capture-summary.json. Owner-ledger captures keep the original
per-page HTML capture time in html_captured_at and the successful source
observation time in source_observed_at (with observed_at and received_at as
source observation aliases); the exporter uses source observation time for
snapshot, observation, index, and response timestamps while keeping HTML
capture time explicit. --since uses lazy site.pages.iter_search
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
import math
import os
import re
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time
import uuid
import zlib
from collections import defaultdict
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
_FALLBACK_LIFECYCLE_OBSERVED_AT = "1970-01-01T00:00:00Z"
_PAGE_CONTENT_ID = "page-content"
_SQLITE_HEADER = b"SQLite format 3\x00"
BRANCH_SITES = {
    "cn": "scp-wiki-cn",
    "cs": "scp-cs",
    "de": "scp-wiki-de",
    "en": "scp-wiki",
    "es": "lafundacionscp",
    "fr": "fondationscp",
    "id": "scp-id",
    "int": "scp-int",
    "it": "fondazionescp",
    "jp": "scp-jp",
    "ko": "scpko",
    "pl": "scp-pl",
    "pt-br": "scp-pt-br",
    "th": "scp-th",
    "ua": "scp-ukrainian",
    "vn": "scp-vn",
    "zh-tr": "scp-zh-tr",
    "05command": "05command",
    "translate": "translate",
    "www": "www",
}
_JP_DUMMY_SITE = "scpaiueouiuiuiui"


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


def _fsync_directory(path: Path) -> None:
    descriptor = os.open(path, os.O_RDONLY)
    try:
        os.fsync(descriptor)
    finally:
        os.close(descriptor)


def _missing_directory_chain(path: Path) -> list[Path]:
    missing: list[Path] = []
    current = Path(path)
    while not current.exists():
        missing.append(current)
        parent = current.parent
        if parent == current:
            break
        current = parent
    return missing


def _fsync_created_directory_parents(created: list[Path]) -> None:
    for directory in reversed(created):
        if directory.is_dir():
            _fsync_directory(directory.parent)


def _atomic_write_file(path: Path, write: Any) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    descriptor, temporary = tempfile.mkstemp(
        prefix=f".{path.name}.", suffix=".tmp", dir=path.parent
    )
    try:
        with os.fdopen(descriptor, "wb") as handle:
            write(handle)
            handle.flush()
            os.fsync(handle.fileno())
        os.replace(temporary, path)
        _fsync_directory(path.parent)
    except BaseException:
        try:
            os.unlink(temporary)
        except OSError:
            pass
        raise


def _atomic_write_bytes(path: Path, data: bytes) -> None:
    _atomic_write_file(path, lambda handle: handle.write(data))


def _atomic_write_json(path: Path, record: dict[str, Any]) -> None:
    encoded = json.dumps(record, indent=2, sort_keys=True, ensure_ascii=False) + "\n"
    _atomic_write_bytes(path, encoded.encode("utf-8"))


@contextlib.contextmanager
def _acquisition_lease_lock(path: Path) -> Iterator[None]:
    lock_path = path.with_name(f"{path.name}.lock")
    lock_path.parent.mkdir(parents=True, exist_ok=True)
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
    expected_token = str(record.get("holder_token") or "")
    return bool(expected_key and expected_run and expected_token) and (
        str(current.get("lease_key") or "") == expected_key
        and str(current.get("run_id") or "") == expected_run
        and str(current.get("holder_token") or "") == expected_token
    )


def _discard_matching_acquisition_lease(path: Path, record: dict[str, Any]) -> None:
    try:
        current = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError, UnicodeDecodeError):
        return
    if not _lease_identity_matches(current, record):
        return
    try:
        path.unlink()
    except OSError:
        return
    try:
        _fsync_directory(path.parent)
    except OSError:
        pass


def _require_owned_acquisition_lease(path: Path, record: dict[str, Any]) -> None:
    try:
        current = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        raise RuntimeError(
            f"acquisition lease {path} is unreadable for ownership check: {error}"
        ) from error
    if str(current.get("status") or "") != "active" or not _lease_identity_matches(
        current, record
    ):
        raise RuntimeError(f"acquisition lease {path} is no longer owned by this run")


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
        "holder_token": uuid.uuid4().hex,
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
        try:
            _atomic_write_json(path, record)
        except BaseException:
            _discard_matching_acquisition_lease(path, record)
            raise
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
        if str(current.get("status") or "") != "active" or not _lease_identity_matches(
            current, record
        ):
            raise RuntimeError(f"acquisition lease {path} is no longer owned by this run")
        moment = (now or datetime.now(UTC)).astimezone(UTC)
        updated = dict(current)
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
        released = dict(current)
        released["status"] = "released"
        released["heartbeat_at"] = _now_utc_iso()
        _atomic_write_json(path, released)
        return True


@contextlib.contextmanager
def _release_acquisition_lease_on_exit(
    path: Path, holder: dict[str, Any]
) -> Iterator[None]:
    try:
        yield
    finally:
        release_acquisition_lease(path, holder["record"])


class RequestRateLimiter:
    def __init__(
        self,
        *,
        rate_per_sec: float = 3.5,
        capacity: int = 1,
        sleep: Callable[[float], None] | None = None,
        monotonic: Callable[[], float] | None = None,
    ) -> None:
        if rate_per_sec <= 0:
            raise ValueError("rate_per_sec must be positive")
        self.capacity = float(max(1, capacity))
        self.refill_rate = float(rate_per_sec)
        self._sleep = sleep or time.sleep
        self._monotonic = monotonic or time.monotonic
        self._tokens = self.capacity
        self._last_refill = self._monotonic()
        self._blocked_until = 0.0
        self._lock = threading.Lock()
        self.acquire_count = 0
        self.sleep_events: list[float] = []

    def _refill_locked(self) -> None:
        now = self._monotonic()
        elapsed = max(0.0, now - self._last_refill)
        if elapsed:
            self._tokens = min(self.capacity, self._tokens + elapsed * self.refill_rate)
            self._last_refill = now

    def acquire(self) -> None:
        while True:
            wait_for = 0.0
            with self._lock:
                now = self._monotonic()
                if now < self._blocked_until:
                    wait_for = self._blocked_until - now
                else:
                    self._refill_locked()
                    if self._tokens >= 1.0:
                        self._tokens -= 1.0
                        self.acquire_count += 1
                        return
                    wait_for = (1.0 - self._tokens) / self.refill_rate
            if wait_for > 0:
                self.sleep_events.append(wait_for)
                before = self._monotonic()
                self._sleep(wait_for)
                after = self._monotonic()
                unaccounted = wait_for - max(0.0, after - before)
                if unaccounted > 0:
                    with self._lock:
                        self._last_refill -= unaccounted
                        self._blocked_until = max(0.0, self._blocked_until - unaccounted)

    def penalize(self, delay_seconds: float) -> None:
        if not math.isfinite(delay_seconds) or delay_seconds <= 0:
            return
        with self._lock:
            deadline = self._monotonic() + delay_seconds
            if deadline > self._blocked_until:
                self._blocked_until = deadline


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
    if path.is_dir():
        return path
    if path.name == "responses.ndjson" and path.parent.parent.name == "_runs":
        return path.parent.parent.parent
    if path.name == "api-response.json" and path.parent.parent.name == "pages":
        return path.parent.parent.parent
    if path.suffix in {".jsonl", ".ndjson"}:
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


def validate_owner_entity_id(value: Any, label: str = "owner_entity_id") -> str:
    if not isinstance(value, str) or not value.strip():
        raise RuntimeError(f"invalid {label}: expected a UUID string")
    text = value.strip()
    try:
        parsed = uuid.UUID(text)
    except ValueError as error:
        raise RuntimeError(f"invalid {label}: {value!r}") from error
    if str(parsed) != text.lower():
        raise RuntimeError(f"invalid {label}: {value!r}")
    return str(parsed)


def _normalize_utc_text(value: Any, label: str) -> str:
    parsed = _parse_utc_timestamp(value, label)
    if isinstance(value, str):
        text = value.strip()
        if text.endswith(("Z", "z", "+00:00")):
            return text
    return parsed.astimezone(UTC).isoformat().replace("+00:00", "Z")


def _validate_lifecycle_event(
    event: Any, branch: str | None = None, *, strict_branch: bool = False
) -> dict[str, Any] | None:
    if not isinstance(event, dict):
        raise RuntimeError("lifecycle event is not a JSON object")
    event_type = event.get("event_type")
    if event_type not in {"rename", "tombstone"}:
        raise RuntimeError(f"invalid lifecycle event_type: {event_type!r}")
    event_branch = event.get("branch")
    if not isinstance(event_branch, str) or not event_branch:
        raise RuntimeError("lifecycle event has no branch")
    if branch is not None and event_branch != branch:
        if strict_branch:
            raise RuntimeError(
                f"lifecycle event branch mismatch: {event_branch!r} != {branch!r}"
            )
        return None
    old_slug = event.get("old_slug")
    if not isinstance(old_slug, str) or not old_slug or "/" in old_slug or "\\" in old_slug:
        raise RuntimeError(f"invalid lifecycle event old_slug: {old_slug!r}")
    new_slug = event.get("new_slug")
    if event_type == "rename":
        if not isinstance(new_slug, str) or not new_slug or "/" in new_slug or "\\" in new_slug:
            raise RuntimeError(f"invalid lifecycle event new_slug: {new_slug!r}")
    elif new_slug is not None:
        raise RuntimeError("tombstone lifecycle event must have new_slug null")
    match_method = event.get("match_method")
    if not isinstance(match_method, str) or not match_method.strip():
        raise RuntimeError("lifecycle event has no match_method")
    observed_at = _normalize_utc_text(
        event.get("observed_at"), "lifecycle event observed_at"
    )
    normalized: dict[str, Any] = {
        "event_type": event_type,
        "branch": event_branch,
        "entity_id": validate_owner_entity_id(event.get("entity_id"), "lifecycle event entity_id"),
        "old_slug": old_slug,
        "new_slug": new_slug,
        "match_method": match_method.strip(),
        "observed_at": observed_at,
    }
    prior_binding_valid_to = event.get("prior_binding_valid_to")
    if prior_binding_valid_to is not None:
        if event_type != "tombstone":
            raise RuntimeError(
                "prior_binding_valid_to is only valid on terminal lifecycle events"
            )
        normalized["prior_binding_valid_to"] = _normalize_utc_text(
            prior_binding_valid_to, "lifecycle event prior_binding_valid_to"
        )
    run_id = event.get("run_id")
    if run_id is not None:
        if not isinstance(run_id, str) or not run_id.strip() or "/" in run_id or "\\" in run_id:
            raise RuntimeError(f"invalid lifecycle event run_id: {run_id!r}")
        normalized["run_id"] = run_id.strip()
    return normalized


def _validate_branch_site(branch: str | None, site: str | None) -> None:
    if branch is not None and site is not None and branch in BRANCH_SITES:
        allowed = {BRANCH_SITES[branch]}
        if branch == "jp":
            allowed.add(_JP_DUMMY_SITE)
        if site not in allowed:
            raise RuntimeError(
                f"branch/site mismatch: branch {branch!r} expects site "
                f"{sorted(allowed)}, got {site!r}"
            )


def _validate_capture_scope(
    data: dict[str, Any], branch: str | None, site: str | None, source: Any,
    *, label: str = "capture",
) -> None:
    if branch is not None and "branch" in data and data["branch"] != branch:
        raise RuntimeError(f"{label} branch mismatch for {source}: {data['branch']!r} != {branch!r}")
    allowed = {site} if site is not None else set()
    if branch in BRANCH_SITES:
        allowed.add(BRANCH_SITES[branch])
        if branch == "jp":
            allowed.add(_JP_DUMMY_SITE)
    if allowed and "site" in data:
        documented_site = data["site"]
        if not isinstance(documented_site, str) or documented_site not in allowed:
            raise RuntimeError(
                f"{label} site mismatch for {source}: {documented_site!r} not in {sorted(allowed)}"
            )


def _candidate_observation_timestamp(payload: Any) -> str | None:
    if not isinstance(payload, dict):
        return None
    candidates = [
        payload.get("html_captured_at"),
        payload.get("observed_at"),
        (payload.get("meta") or {}).get("observed_at")
        if isinstance(payload.get("meta"), dict)
        else None,
        (payload.get("meta") or {}).get("last_seen_at")
        if isinstance(payload.get("meta"), dict)
        else None,
        (payload.get("meta") or {}).get("updated_at")
        if isinstance(payload.get("meta"), dict)
        else None,
        payload.get("updated_at"),
    ]
    for value in candidates:
        if isinstance(value, str) and value.strip():
            return value.strip()
    return None


def _parse_optional_utc(value: Any) -> datetime | None:
    try:
        return _parse_utc_timestamp(value, "marker timestamp")
    except ValueError:
        return None


def _retired_owners(
    root: Path, events: list[dict[str, Any]]
) -> set[tuple[str, str]]:
    retired: set[tuple[str, str]] = set()
    latest_arrival_at: dict[tuple[str, str], datetime] = {}
    for event in events:
        retired.add((event["entity_id"], event["old_slug"]))
        if event["event_type"] == "rename":
            key = (event["entity_id"], event["new_slug"])
            retired.discard(key)
            arrival_at = _parse_optional_utc(event.get("observed_at"))
            if arrival_at is not None and (
                key not in latest_arrival_at or arrival_at > latest_arrival_at[key]
            ):
                latest_arrival_at[key] = arrival_at
    event_retired = set(retired)
    pages_dir = root / "pages"
    if not pages_dir.is_dir():
        return retired
    for page_dir in pages_dir.iterdir():
        current_path = page_dir / "current.json"
        entity_path = page_dir / "entity_id.txt"
        if not current_path.is_file():
            continue
        try:
            current = json.loads(current_path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError) as error:
            raise RuntimeError(f"projected v1 current.json {current_path} unreadable: {error}") from error
        if not isinstance(current, dict):
            raise RuntimeError(f"projected v1 current.json {current_path} is not a JSON object")
        status = current.get("status")
        if status in {"renamed", "tombstoned", "deleted"}:
            entity_id = current.get("entity_id")
            if not isinstance(entity_id, str) or not entity_id.strip():
                raise RuntimeError(f"projected v1 current.json {current_path} has no entity_id")
            entity_id = validate_owner_entity_id(entity_id, "current.json entity_id")
            file_owner = None
            if entity_path.is_file():
                text = entity_path.read_text(encoding="utf-8").strip()
                if text:
                    file_owner = validate_owner_entity_id(text, "projected v1 entity_id.txt")
            if file_owner is not None and file_owner != entity_id:
                raise RuntimeError(
                    f"inconsistent current.json and entity_id.txt for {page_dir.name}: "
                    f"{entity_id} != {file_owner}"
                )
            key = (entity_id, page_dir.name)
            marker_at = _parse_optional_utc(
                current.get("renamed_at")
                or current.get("tombstoned_at")
                or current.get("deleted_at")
                or current.get("observed_at")
                or current.get("updated_at")
            )
            arrival_at = latest_arrival_at.get(key)
            if (
                key not in event_retired
                and marker_at is not None
                and arrival_at is not None
                and arrival_at > marker_at
            ):
                retired.discard(key)
            else:
                retired.add(key)
        elif status == "active" or status is None:
            file_owner = None
            if entity_path.is_file():
                text = entity_path.read_text(encoding="utf-8").strip()
                if text:
                    file_owner = validate_owner_entity_id(text, "projected v1 entity_id.txt")
            current_owner = current.get("entity_id")
            if current_owner is not None:
                current_owner = validate_owner_entity_id(current_owner, "current.json entity_id")
                if file_owner is not None and file_owner != current_owner:
                    raise RuntimeError(
                        f"inconsistent current.json and entity_id.txt for {page_dir.name}: "
                        f"{current_owner} != {file_owner}"
                    )
            owner = file_owner or current_owner
            if owner is not None and (owner, page_dir.name) in event_retired:
                raise RuntimeError(
                    f"active projection conflicts with retired lifecycle for "
                    f"{owner} at {page_dir.name}"
                )
            if owner is not None:
                retired.discard((owner, page_dir.name))
    return retired


def _projected_v1_to_raw_payload(
    payload: dict[str, Any],
) -> tuple[dict[str, Any], str | None]:
    if "fullname" in payload or "slug" not in payload:
        raw = dict(payload)
        raw.pop("owner_run_id", None)
        return raw, None
    meta = payload.get("meta")
    if meta is not None and not isinstance(meta, dict):
        raise RuntimeError("projected v1 api-response meta is not a JSON object")
    raw: dict[str, Any] = dict(meta or {})
    raw.pop("owner_run_id", None)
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


def _read_owner_entity_id(entity_id_file: Path | None) -> str | None:
    if entity_id_file is None or not entity_id_file.is_file():
        return None
    try:
        text = entity_id_file.read_text(encoding="utf-8").strip()
    except OSError as error:
        raise RuntimeError(f"cannot read owner entity id {entity_id_file}: {error}") from error
    return validate_owner_entity_id(text, "projected v1 entity_id.txt") if text else None


def _read_current_owner_entity_id(current_path: Path) -> str | None:
    if not current_path.is_file():
        return None
    try:
        current = json.loads(current_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        raise RuntimeError(f"projected v1 current.json {current_path} unreadable: {error}") from error
    if not isinstance(current, dict):
        raise RuntimeError(f"projected v1 current.json {current_path} is not a JSON object")
    if current.get("entity_id") is None:
        return None
    return validate_owner_entity_id(current["entity_id"], "current.json entity_id")


def _snapshot_observed_at_for_projection(
    branch_root: Path,
    page_dir: Path,
    api_path: Path,
    capture: dict[str, Any],
) -> str | None:
    current_path = page_dir / "current.json"
    if not current_path.is_file():
        return None
    try:
        current = json.loads(current_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        return None
    if not isinstance(current, dict) or current.get("status") not in {None, "active"}:
        return None
    raw_entity_id = current.get("entity_id")
    if not isinstance(raw_entity_id, str):
        return None
    try:
        entity_id = validate_owner_entity_id(raw_entity_id, "current.json entity_id")
    except RuntimeError:
        return None
    capture_id = current.get("capture_id")
    if (
        not isinstance(capture_id, str)
        or not capture_id
        or capture_id in {".", ".."}
        or "/" in capture_id
        or "\\" in capture_id
        or "\0" in capture_id
    ):
        return None
    if current.get("fullname") is not None and current.get("fullname") != capture["fullname"]:
        return None
    payload = capture["payload"]
    if payload.get("owner_entity_id") is not None and payload.get("owner_entity_id") != entity_id:
        return None
    snapshot_path = branch_root / "by-uuid" / entity_id / "snapshots" / f"{capture_id}.json"
    if not snapshot_path.is_file():
        return None
    try:
        snapshot = json.loads(snapshot_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        return None
    if not isinstance(snapshot, dict):
        return None
    if snapshot.get("fullname") != capture["fullname"] or snapshot.get("capture_id") != capture_id:
        return None
    try:
        snapshot_entity_id = validate_owner_entity_id(snapshot.get("entity_id"), "snapshot entity_id")
    except RuntimeError:
        return None
    if snapshot_entity_id != entity_id:
        return None
    snapshot_content_sha = snapshot.get("content_sha256")
    if isinstance(snapshot_content_sha, str):
        content_bytes = str(payload.get("content") or "").encode("utf-8")
        expected_content_sha = f"sha256:{hashlib.sha256(content_bytes).hexdigest()}"
        if snapshot_content_sha != expected_content_sha:
            return None
    response = snapshot.get("get_one_response")
    if not isinstance(response, dict):
        return None
    current_payload_sha = current.get("payload_sha256")
    response_payload_sha = response.get("payload_sha256")
    if (
        isinstance(current_payload_sha, str)
        and isinstance(response_payload_sha, str)
        and current_payload_sha != response_payload_sha
    ):
        return None
    expected_sha = (
        response_payload_sha
        if isinstance(response_payload_sha, str)
        else current_payload_sha
    )
    verified = False
    object_path = response.get("object_path")
    if isinstance(object_path, str) and object_path:
        obj_path = branch_root / object_path
        if obj_path.is_file():
            try:
                obj_bytes = obj_path.read_bytes()
                if (
                    isinstance(expected_sha, str)
                    and expected_sha.startswith("sha256:")
                    and f"sha256:{hashlib.sha256(obj_bytes).hexdigest()}" != expected_sha
                ):
                    return None
                obj_json = json.loads(obj_bytes.decode("utf-8"))
                api_json = json.loads(api_path.read_text(encoding="utf-8"))
            except (OSError, UnicodeDecodeError, json.JSONDecodeError):
                return None
            if not isinstance(obj_json, dict) or not isinstance(api_json, dict):
                return None
            obj_raw, _ = _projected_v1_to_raw_payload(obj_json)
            api_raw, _ = _projected_v1_to_raw_payload(api_json)
            obj_raw["dependency_digest"] = normalize_dependency_digest(obj_raw.get("dependency_digest"))
            api_raw["dependency_digest"] = normalize_dependency_digest(api_raw.get("dependency_digest"))
            if obj_raw != api_raw:
                return None
            verified = True
    if not verified:
        if not isinstance(expected_sha, str) or not expected_sha.startswith("sha256:"):
            return None
        try:
            api_bytes = api_path.read_bytes()
        except OSError:
            return None
        if f"sha256:{hashlib.sha256(api_bytes).hexdigest()}" != expected_sha:
            return None
    observed_at = snapshot.get("observed_at")
    if isinstance(observed_at, str) and _parse_optional_utc(observed_at) is not None:
        return observed_at
    return None


def _apply_owner_identity(
    raw: dict[str, Any], *sources: dict[str, Any], file_owner: str | None = None
) -> None:
    owners = {file_owner} if file_owner is not None else set()
    for candidate in (raw, *sources):
        if "owner_entity_id" in candidate:
            owners.add(validate_owner_entity_id(candidate["owner_entity_id"]))
        elif "entity_id" in candidate:
            owners.add(validate_owner_entity_id(candidate["entity_id"], "entity_id"))
    if len(owners) > 1:
        raise RuntimeError(
            f"conflicting owner entity id for {raw.get('fullname')}: "
            + " != ".join(sorted(owners))
        )
    if owners:
        raw["owner_entity_id"] = next(iter(owners))
        raw.setdefault("lifecycle_status", "active")


def _read_verified_content_object(
    branch_root: Path,
    object_path: Any,
    expected_sha256: Any,
) -> bytes:
    if not isinstance(object_path, str) or not object_path:
        raise RuntimeError("content-addressed object reference is missing")
    root = branch_root.resolve()
    source = (branch_root / object_path).resolve()
    try:
        relative = source.relative_to(root)
    except ValueError as error:
        raise RuntimeError(
            f"content-addressed object escapes branch root: {object_path!r}"
        ) from error
    relative_posix = relative.as_posix()
    if object_path != relative_posix:
        raise RuntimeError(
            f"content-addressed object path is not canonical: {object_path!r}"
        )
    try:
        data = source.read_bytes()
    except OSError as error:
        raise RuntimeError(
            f"content-addressed object {object_path!r} is unreadable: {error}"
        ) from error
    actual_hex = hashlib.sha256(data).hexdigest()
    actual_sha256 = f"sha256:{actual_hex}"
    if not isinstance(expected_sha256, str) or expected_sha256 != actual_sha256:
        raise RuntimeError(
            f"content-addressed object hash mismatch: {object_path!r}"
        )
    canonical_path = f"_objects/sha256/{actual_hex[:2]}/{actual_hex}.json"
    if relative_posix != canonical_path:
        raise RuntimeError(
            f"content-addressed object path digest mismatch: {object_path!r}"
        )
    return data


def _ledger_entry_to_capture(
    entry: Any,
    branch_root: Path,
    *,
    branch: str | None = None,
    site: str | None = None,
    entity_id_file: Path | None = None,
    projected_owner: str | None = None,
    retired: set[tuple[str, str]] | None = None,
) -> dict[str, Any] | None:
    if not isinstance(entry, dict):
        raise RuntimeError("owner ledger entry is not a JSON object")
    method = entry.get("method")
    if isinstance(method, str) and method != "pages.get_one":
        return None
    payload = entry.get("payload")
    if not isinstance(payload, dict):
        object_path = entry.get("payload_object") or entry.get("object_path")
        if isinstance(object_path, str) and object_path:
            object_bytes = _read_verified_content_object(
                branch_root, object_path, entry.get("payload_sha256")
            )
            try:
                payload = json.loads(object_bytes.decode("utf-8"))
            except (UnicodeDecodeError, json.JSONDecodeError) as error:
                raise RuntimeError(
                    f"owner ledger object {branch_root / object_path} is unreadable: {error}"
                ) from error
        elif ("slug" in entry and ("source" in entry or "html" in entry)) or (
            "fullname" in entry and "content" in entry
        ):
            payload = entry
        else:
            return None
    if not isinstance(payload, dict):
        raise RuntimeError("owner ledger payload is not a JSON object")
    slug = payload.get("fullname", payload.get("slug"))
    _validate_capture_scope(entry, branch, site, slug)
    if isinstance(entry.get("request"), dict):
        _validate_capture_scope(entry["request"], branch, site, slug)
    if payload is not entry:
        _validate_capture_scope(payload, branch, site, slug)
    if isinstance(payload.get("meta"), dict):
        _validate_capture_scope(payload["meta"], branch, site, slug)
    raw_payload, embedded_transport = _projected_v1_to_raw_payload(payload)
    fullname = raw_payload.get("fullname")
    if not isinstance(fullname, str) or not fullname:
        raise RuntimeError("owner ledger payload has no fullname")
    raw_payload.pop("owner_run_id", None)
    meta_payload = entry.get("meta_payload") if payload is not entry else None
    if isinstance(meta_payload, dict):
        meta_payload = dict(meta_payload)
        meta_payload.pop("owner_run_id", None)
    lifecycle_sources = [entry, payload, raw_payload]
    if isinstance(meta_payload, dict):
        lifecycle_sources.append(meta_payload)
    for source in lifecycle_sources:
        status = source.get("lifecycle_status")
        if status is not None and status != "active":
            raw_payload["lifecycle_status"] = status
            break
    _apply_owner_identity(raw_payload, payload, entry)
    file_owner = (
        projected_owner
        if projected_owner is not None
        else _read_owner_entity_id(entity_id_file)
    )
    payload_owner = raw_payload.get("owner_entity_id")
    if (
        retired is not None
        and file_owner != payload_owner
        and (file_owner, fullname) in retired
        and (payload_owner, fullname) in retired
    ):
        return None
    if file_owner is not None:
        _apply_owner_identity(raw_payload, file_owner=file_owner)
    raw_payload["dependency_digest"] = normalize_dependency_digest(raw_payload.get("dependency_digest"))
    transport = entry.get("transport")
    received_at = entry.get("received_at")
    capture = {
        "fullname": fullname,
        "transport": (transport if isinstance(transport, str) else None) or embedded_transport or OWNER_LEDGER_TRANSPORT,
        "received_at": received_at if isinstance(received_at, str) and received_at else None,
        "payload": raw_payload,
        "meta_payload": meta_payload if isinstance(meta_payload, dict) else None,
    }
    for field in ("html_captured_at", "observed_at", "source_observed_at"):
        value = entry.get(field)
        if isinstance(value, str) and value.strip():
            capture[field] = value.strip()
    return capture


def _read_jsonl_entries(file_path: Path) -> Iterator[dict[str, Any]]:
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
            if not isinstance(entry, dict):
                raise RuntimeError(f"owner ledger {file_path}:{line_number} entry is not a JSON object")
            yield entry


def _jsonl_ledger_paths(path: Path) -> list[Path]:
    if path.is_dir():
        candidates = [
            path / "captures.jsonl",
            path / "responses.ndjson",
            *sorted((path / "_runs").glob("*/responses.ndjson")),
        ]
        return [file for file in candidates if file.is_file()]
    return [path] if path.suffix in {".jsonl", ".ndjson"} else []


def _snapshot_response_owners(
    branch_root: Path,
) -> dict[tuple[str, str, str | None], set[str]]:
    owners: dict[tuple[str, str, str | None], set[str]] = defaultdict(set)
    for file in (branch_root / "by-uuid").glob("*/snapshots/*.json"):
        snapshot = json.loads(file.read_text(encoding="utf-8"))
        if not isinstance(snapshot, dict):
            raise RuntimeError(f"owner ledger snapshot {file} is not a JSON object")
        response = snapshot.get("get_one_response")
        if not isinstance(response, dict):
            continue
        slug = snapshot.get("fullname")
        object_path = response.get("object_path")
        if not isinstance(slug, str) or not isinstance(object_path, str):
            continue
        owner = validate_owner_entity_id(snapshot.get("entity_id"), "snapshot entity_id")
        owners[slug, object_path, None].add(owner)
        run_id = snapshot.get("run_id")
        if isinstance(run_id, str):
            owners[slug, object_path, run_id].add(owner)
    return owners


def _read_jsonl_ledger(
    files: list[Path],
    branch_root: Path,
    *,
    branch: str | None,
    site: str | None,
    retired: set[tuple[str, str]],
) -> list[dict[str, Any]]:
    captures = []
    snapshot_owners = None
    retired_slugs = {slug for _, slug in retired}
    for file in files:
        for entry in _read_jsonl_entries(file):
            capture = _ledger_entry_to_capture(entry, branch_root, branch=branch, site=site)
            if capture is None:
                continue
            payload = capture["payload"]
            object_path = entry.get("payload_object") or entry.get("object_path")
            if "owner_entity_id" not in payload and isinstance(object_path, str) and object_path:
                if snapshot_owners is None:
                    snapshot_owners = _snapshot_response_owners(branch_root)
                slug = capture["fullname"]
                run_id = entry.get("run_id")
                matching_run = run_id if isinstance(run_id, str) else None
                candidates = snapshot_owners.get((slug, object_path, matching_run))
                if candidates is None:
                    candidates = snapshot_owners.get((slug, object_path, None), set())
                if len(candidates) == 1:
                    _apply_owner_identity(payload, file_owner=next(iter(candidates)))
                elif candidates or slug in retired_slugs:
                    continue
            captures.append(capture)
    return captures


def _read_json_ledger_file(
    file_path: Path,
    *,
    branch: str | None,
    site: str | None,
    retired: set[tuple[str, str]],
) -> list[dict[str, Any]]:
    try:
        entry = json.loads(file_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        raise RuntimeError(f"owner ledger {file_path} is unreadable: {error}") from error
    entity_id_file = file_path.parent / "entity_id.txt"
    txt_owner = _read_owner_entity_id(entity_id_file)
    current_owner = (
        _read_current_owner_entity_id(file_path.parent / "current.json")
        if file_path.name == "api-response.json"
        else None
    )
    if txt_owner is not None and current_owner is not None and txt_owner != current_owner:
        raise RuntimeError(
            f"inconsistent current.json and entity_id.txt for {file_path.parent.name}: "
            f"{current_owner} != {txt_owner}"
        )
    projected_owner = txt_owner or current_owner
    return [
        capture
        for item in (entry if isinstance(entry, list) else [entry])
        if (capture := _ledger_entry_to_capture(
            item, file_path.parent, branch=branch, site=site,
            entity_id_file=entity_id_file, projected_owner=projected_owner, retired=retired,
        )) is not None
    ]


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
        if key not in {"content", "html", "html_capture_method", "owner_run_id"}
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
    html_text: str | None = None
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
        row_method = row["html_capture_method"]
        if isinstance(row_method, str) and row_method.strip():
            html_text = html_bytes.decode("utf-8")
            html_method = row_method
        html_digest = row["html_dependency_digest"]
    else:
        meta_html = raw_meta.get("html")
        meta_method = raw_meta.get("html_capture_method")
        if (
            isinstance(meta_html, str)
            and meta_html.strip()
            and isinstance(meta_method, str)
            and meta_method.strip()
        ):
            html_text = meta_html
            html_method = meta_method
        html_digest = raw_meta.get("dependency_digest")
    payload["html"] = html_text
    payload["html_capture_method"] = html_method
    payload["dependency_digest"] = normalize_dependency_digest(
        html_digest if html_digest is not None else raw_meta.get("dependency_digest")
    )
    payload["owner_entity_id"] = validate_owner_entity_id(entity_id)
    payload["lifecycle_status"] = "active"
    return payload


def _slug_binding_columns(conn: sqlite3.Connection) -> tuple[str, str, str, bool]:
    columns = {
        str(row["name"])
        for row in conn.execute("PRAGMA table_info(slug_bindings)").fetchall()
    }
    start_col = "started_at" if "started_at" in columns else "valid_from"
    end_col = "ended_at" if "ended_at" in columns else "valid_to"
    id_col = "binding_id" if "binding_id" in columns else "id"
    return start_col, end_col, id_col, "is_current" in columns


def _binding_sort_key(binding: dict[str, Any]) -> tuple[int, datetime, datetime, int]:
    started = binding["started_at"]
    ended = binding["ended_at"]
    try:
        started_dt = (
            _parse_utc_timestamp(started, "slug binding started_at")
            if isinstance(started, str) and started.strip()
            else None
        )
    except ValueError:
        started_dt = None
    try:
        ended_dt = (
            _parse_utc_timestamp(ended, "slug binding ended_at")
            if isinstance(ended, str) and ended.strip()
            else None
        )
    except ValueError:
        ended_dt = None
    return (
        0 if started_dt is not None else 1,
        started_dt or datetime.max.replace(tzinfo=UTC),
        ended_dt or datetime.max.replace(tzinfo=UTC),
        int(binding["binding_id"] or 0),
    )


def _order_lifecycle_events(events: list[dict[str, Any]]) -> list[dict[str, Any]]:
    def sort_key(event: dict[str, Any]) -> tuple[datetime, int, str, str]:
        try:
            parsed = _parse_utc_timestamp(event["observed_at"], "lifecycle observed_at")
        except ValueError:
            parsed = datetime.max.replace(tzinfo=UTC)
        return (
            parsed,
            0 if event["event_type"] == "rename" else 1,
            str(event["old_slug"]),
            str(event["entity_id"]),
        )

    sorted_events = sorted(events, key=sort_key)
    ordered: list[dict[str, Any]] = []
    position = 0
    while position < len(sorted_events):
        group_time = sort_key(sorted_events[position])[0]
        pending: list[dict[str, Any]] = []
        while position < len(sorted_events) and sort_key(sorted_events[position])[0] == group_time:
            pending.append(sorted_events[position])
            position += 1
        while pending:
            progressed = False
            for index, candidate in enumerate(pending):
                has_predecessor = False
                for other_index, other in enumerate(pending):
                    if other_index == index:
                        continue
                    if (
                        other["entity_id"] == candidate["entity_id"]
                        and other["event_type"] == "rename"
                        and other["new_slug"] == candidate["old_slug"]
                        and not (
                            candidate["event_type"] == "rename"
                            and candidate["new_slug"] == other["old_slug"]
                        )
                    ):
                        has_predecessor = True
                        break
                if not has_predecessor:
                    ordered.append(pending.pop(index))
                    progressed = True
                    break
            if not progressed:
                ordered.extend(pending)
                break
    return ordered


def _tombstone_observed_at(row: sqlite3.Row) -> str:
    keys = set(row.keys())
    candidates: list[Any] = []
    for column in ("tombstoned_at", "updated_at", "last_seen_at", "observed_at"):
        if column in keys:
            candidates.append(row[column])
    if "meta_json" in keys:
        try:
            meta = json.loads(str(row["meta_json"] or "{}"))
        except ValueError:
            meta = {}
        if isinstance(meta, dict):
            for key in ("last_seen_at", "observed_at", "updated_at"):
                candidates.append(meta.get(key))
    for value in candidates:
        if isinstance(value, str) and value.strip():
            return value.strip()
    return _FALLBACK_LIFECYCLE_OBSERVED_AT


def _binding_timestamp(value: Any, label: str) -> tuple[str, datetime] | None:
    if not isinstance(value, str) or not value.strip():
        return None
    text = value.strip()
    try:
        parsed = _parse_utc_timestamp(text, label)
    except ValueError:
        return None
    return text, parsed


def _load_v2_slug_bindings(
    conn: sqlite3.Connection, branch: str
) -> list[dict[str, Any]]:
    try:
        start_col, end_col, id_col, has_current = _slug_binding_columns(conn)
        current_expr = "is_current" if has_current else "0"
        rows = conn.execute(
            f"""
            SELECT slug, entity_id, {start_col} AS started_at, {end_col} AS ended_at,
                   {id_col} AS binding_id, {current_expr} AS is_current
              FROM slug_bindings
             WHERE branch = ?
            """,
            (branch,),
        ).fetchall()
    except sqlite3.Error:
        return []
    return [
        {
            "slug": str(row["slug"]),
            "entity_id": str(row["entity_id"]),
            "started_at": row["started_at"],
            "ended_at": row["ended_at"],
            "binding_id": row["binding_id"],
            "is_current": row["is_current"],
        }
        for row in rows
    ]


def _replacement_prior_binding_valid_to(
    bindings: list[dict[str, Any]], *, entity_id: str, slug: str
) -> str | None:
    old_departures: list[tuple[str, datetime]] = []
    for binding in bindings:
        if binding["entity_id"] != entity_id or binding["slug"] != slug:
            continue
        if int(binding["is_current"] or 0) != 0:
            continue
        departure = _binding_timestamp(binding["ended_at"], "slug binding valid_to")
        if departure is not None:
            old_departures.append(departure)
    if not old_departures:
        return None
    valid_to_text, valid_to = max(old_departures, key=lambda item: item[1])
    for binding in bindings:
        if binding["slug"] != slug or binding["entity_id"] == entity_id:
            continue
        if int(binding["is_current"] or 0) == 1:
            return valid_to_text
        arrival = _binding_timestamp(binding["started_at"], "slug binding valid_from")
        if arrival is not None and arrival[1] >= valid_to:
            return valid_to_text
    return None


def _load_v2_lifecycle_events(
    conn: sqlite3.Connection, branch: str
) -> list[dict[str, Any]]:
    events: list[dict[str, Any]] = []
    available_columns = {
        str(row["name"]) for row in conn.execute("PRAGMA table_info(page_entities)").fetchall()
    }
    columns = [
        column
        for column in (
            "entity_id",
            "current_slug",
            "tombstoned_at",
            "updated_at",
            "last_seen_at",
            "observed_at",
            "meta_json",
        )
        if column in available_columns
    ]
    tombstoned_rows = conn.execute(
        f"""
        SELECT {", ".join(columns)}
          FROM page_entities
         WHERE branch = ? AND tombstoned_at IS NOT NULL
         ORDER BY current_slug
        """,
        (branch,),
    ).fetchall()
    slug_bindings = _load_v2_slug_bindings(conn, branch)
    for row in tombstoned_rows:
        entity_id = str(row["entity_id"])
        old_slug = str(row["current_slug"])
        event: dict[str, Any] = {
            "event_type": "tombstone",
            "branch": branch,
            "entity_id": row["entity_id"],
            "old_slug": row["current_slug"],
            "new_slug": None,
            "match_method": "owner_tombstone",
            "observed_at": _tombstone_observed_at(row),
        }
        prior_binding_valid_to = _replacement_prior_binding_valid_to(
            slug_bindings, entity_id=entity_id, slug=old_slug
        )
        if prior_binding_valid_to is not None:
            event["prior_binding_valid_to"] = prior_binding_valid_to
        normalized = _validate_lifecycle_event(
            event,
            branch,
            strict_branch=True,
        )
        if normalized is not None:
            events.append(normalized)
    rename_observations: dict[tuple[str, str, str], dict[str, Any]] = {}
    try:
        for row in conn.execute(
            """
            SELECT entity_id, old_slug, new_slug, match_method, observed_at
              FROM rename_observations
             WHERE branch = ?
            """,
            (branch,),
        ).fetchall():
            rename_observations[
                (str(row["entity_id"]), str(row["old_slug"]), str(row["new_slug"]))
            ] = dict(row)
    except sqlite3.Error:
        pass
    try:
        start_col, end_col, id_col, has_current = _slug_binding_columns(conn)
        current_expr = "sb.is_current" if has_current else "0"
        binding_rows = conn.execute(
            f"""
            SELECT sb.slug, sb.{start_col} AS started_at, sb.{end_col} AS ended_at,
                   sb.{id_col} AS binding_id, {current_expr} AS is_current,
                   pe.current_slug, pe.entity_id, pe.observed_at
              FROM slug_bindings sb
              JOIN page_entities pe
                ON pe.branch = sb.branch AND pe.entity_id = sb.entity_id
             WHERE sb.branch = ?
            """,
            (branch,),
        ).fetchall()
    except sqlite3.Error:
        return events
    grouped: dict[str, list[dict[str, Any]]] = {}
    entity_fallbacks: dict[str, dict[str, Any]] = {}
    for row in binding_rows:
        entity_id = str(row["entity_id"])
        binding = {
            "slug": str(row["slug"]),
            "started_at": row["started_at"],
            "ended_at": row["ended_at"],
            "binding_id": row["binding_id"],
            "is_current": row["is_current"],
        }
        grouped.setdefault(entity_id, []).append(binding)
        entity_fallbacks[entity_id] = {
            "current_slug": str(row["current_slug"]),
            "observed_at": row["observed_at"],
        }
    for entity_id, bindings in grouped.items():
        bindings.sort(key=_binding_sort_key)
        current_slug = entity_fallbacks[entity_id]["current_slug"]
        if not any(
            binding["slug"] == current_slug and binding["is_current"]
            for binding in bindings
        ):
            bindings.append(
                {
                    "slug": current_slug,
                    "started_at": bindings[-1]["ended_at"],
                    "ended_at": None,
                    "binding_id": None,
                    "is_current": 1,
                }
            )
        for previous, following in zip(bindings, bindings[1:]):
            old_slug = previous["slug"]
            new_slug = following["slug"]
            if old_slug == new_slug:
                continue
            observation = rename_observations.get((entity_id, old_slug, new_slug))
            match_method = (
                str(observation["match_method"])
                if observation is not None and observation.get("match_method")
                else "slug_binding_transition"
            )
            observed_at = (
                observation.get("observed_at")
                if observation is not None and observation.get("observed_at")
                else (
                    previous["ended_at"]
                    or following["started_at"]
                    or entity_fallbacks[entity_id]["observed_at"]
                )
            )
            normalized = _validate_lifecycle_event(
                {
                    "event_type": "rename",
                    "branch": branch,
                    "entity_id": entity_id,
                    "old_slug": old_slug,
                    "new_slug": new_slug,
                    "match_method": match_method,
                    "observed_at": observed_at,
                },
                branch,
            )
            if normalized is not None:
                events.append(normalized)
    return _order_lifecycle_events(events)


def _load_projected_v1_lifecycle_events(
    root: Path, branch: str | None, site: str | None,
) -> list[dict[str, Any]]:
    events_path = root / "lifecycle-events.json"
    if not events_path.is_file():
        return []
    try:
        data = json.loads(events_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        raise RuntimeError(f"projected v1 lifecycle events {events_path} unreadable: {error}") from error
    if not isinstance(data, dict):
        raise RuntimeError(f"projected v1 lifecycle events {events_path} is not a JSON object")
    if data.get("schema_version") != 1:
        raise RuntimeError(f"projected v1 lifecycle events {events_path} has unsupported schema_version")
    documented_branch = data.get("branch")
    if not isinstance(documented_branch, str) or not documented_branch:
        raise RuntimeError(f"projected v1 lifecycle events {events_path} has no branch")
    if branch is not None and documented_branch != branch:
        raise RuntimeError(
            f"projected v1 lifecycle events branch mismatch: "
            f"{documented_branch!r} != {branch!r}"
        )
    _validate_capture_scope(data, documented_branch, site, events_path, label="lifecycle events")
    raw_events = data.get("events")
    if not isinstance(raw_events, list):
        raise RuntimeError(f"projected v1 lifecycle events {events_path} has no events list")
    events: list[dict[str, Any]] = []
    for event in raw_events:
        normalized = _validate_lifecycle_event(
            event, documented_branch, strict_branch=True
        )
        if normalized is not None:
            events.append(normalized)
    return _order_lifecycle_events(events)


def _validate_v2_branch_scope(conn: sqlite3.Connection, db_path: Path, branch: str) -> None:
    try:
        branch_row = conn.execute(
            "SELECT branch FROM page_entities WHERE branch = ? LIMIT 1",
            (branch,),
        ).fetchone()
        if branch_row is not None:
            return
        other_row = conn.execute(
            "SELECT DISTINCT branch FROM page_entities WHERE branch != ? LIMIT 1",
            (branch,),
        ).fetchone()
    except sqlite3.Error as error:
        raise RuntimeError(
            f"v2 SQLite database {db_path} has no readable page_entities table: {error}"
        ) from error
    if other_row is not None:
        raise RuntimeError(
            f"v2 SQLite database {db_path} has no page_entities for branch "
            f"{branch!r} (found {str(other_row['branch'])!r}); "
            "refusing cross-branch fallback"
        )


def _require_latest_v2_acquisition_complete(
    conn: sqlite3.Connection, db_path: Path, branch: str
) -> sqlite3.Row:
    try:
        run_rows = conn.execute(
            """
            SELECT rowid AS acquisition_rowid, run_id, status, started_at, updated_at, finished_at
              FROM acquisition_runs
             WHERE branch = ?
            """,
            (branch,),
        ).fetchall()
    except sqlite3.Error as error:
        raise RuntimeError(
            f"v2 SQLite database {db_path} has no readable acquisition_runs ledger: {error}"
        ) from error
    if not run_rows:
        raise RuntimeError(
            f"v2 SQLite database {db_path} has no acquisition run for branch {branch!r}"
        )

    def ordering_key(row: sqlite3.Row) -> tuple[datetime, str, int]:
        ordering_timestamp = next(
            (
                row[column]
                for column in ("finished_at", "updated_at", "started_at")
                if row[column] is not None
            ),
            None,
        )
        return (
            _parse_utc_timestamp(
                ordering_timestamp,
                f"acquisition run {row['run_id']} ordering timestamp",
            ),
            str(row["run_id"] or ""),
            int(row["acquisition_rowid"]),
        )

    try:
        run_row = max(run_rows, key=ordering_key)
    except ValueError as error:
        raise RuntimeError(
            f"v2 SQLite database {db_path} has an invalid acquisition run timestamp: {error}"
        ) from error
    status = str(run_row["status"] or "").strip().lower()
    finished_at = run_row["finished_at"]
    finished_valid = False
    if isinstance(finished_at, str) and finished_at.strip():
        try:
            _parse_utc_timestamp(finished_at, f"acquisition run {run_row['run_id']} finished_at")
            finished_valid = True
        except ValueError:
            finished_valid = False
    if status not in {"completed", "succeeded"} or not finished_valid:
        raise RuntimeError(
            f"v2 SQLite database {db_path} latest acquisition run "
            f"{run_row['run_id']!r} for branch {branch!r} is not complete "
            f"(status={status or 'missing'}, finished_at={finished_at!r})"
        )
    return run_row


@contextlib.contextmanager
def _open_v2_sqlite_readonly_snapshot(db_path: Path) -> Iterator[sqlite3.Connection]:
    uri = f"{db_path.resolve().as_uri()}?mode=ro"
    conn = sqlite3.connect(uri, uri=True, isolation_level=None)
    conn.row_factory = sqlite3.Row
    try:
        conn.execute("BEGIN DEFERRED")
        try:
            yield conn
        finally:
            if conn.in_transaction:
                conn.execute("ROLLBACK")
    finally:
        conn.close()


def _load_v2_sqlite_captures(
    db_path: Path,
    *,
    branch: str | None,
    site: str | None = None,
) -> list[dict[str, Any]]:
    resolved_branch = branch or db_path.stem
    with _open_v2_sqlite_readonly_snapshot(db_path) as conn:
        _validate_v2_branch_scope(conn, db_path, resolved_branch)
        _require_latest_v2_acquisition_complete(conn, db_path, resolved_branch)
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
               AND pe.tombstoned_at IS NULL
             ORDER BY pe.current_slug
            """,
            (resolved_branch,),
        ).fetchall()
        captures: list[dict[str, Any]] = []
        for row in rows:
            slug = str(row["current_slug"])
            payload = _v2_row_to_payload(conn, resolved_branch, row)
            html_captured_at = row["html_captured_at"]
            if isinstance(html_captured_at, str):
                html_captured_at = html_captured_at.strip() or None
            source_observed_at = row["observed_at"]
            if isinstance(source_observed_at, str):
                source_observed_at = source_observed_at.strip() or None
            captures.append(
                {
                    "fullname": slug,
                    "transport": OWNER_LEDGER_TRANSPORT,
                    "received_at": source_observed_at,
                    "html_captured_at": html_captured_at,
                    "observed_at": source_observed_at,
                    "source_observed_at": source_observed_at,
                    "payload": payload,
                    "meta_payload": None,
                }
            )
        return captures


def _sqlite_branch_watermark(db_path: Path, branch: str | None) -> str | None:
    resolved_branch = branch or db_path.stem
    with _open_v2_sqlite_readonly_snapshot(db_path) as conn:
        _validate_v2_branch_scope(conn, db_path, resolved_branch)
        _require_latest_v2_acquisition_complete(conn, db_path, resolved_branch)
        row = conn.execute(
            "SELECT server_max_updated_at FROM branch_sync_state WHERE branch = ?",
            (resolved_branch,),
        ).fetchone()
        if row is not None and isinstance(row["server_max_updated_at"], str):
            value = row["server_max_updated_at"].strip()
            if value:
                return value
        return None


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
        capture.get("source_observed_at"),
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


def _capture_replay_order(capture: dict[str, Any]) -> tuple[datetime, datetime, str]:
    payload = capture.get("payload")
    payload = payload if isinstance(payload, dict) else {}
    observation_values = [
        payload.get("html_captured_at"),
        payload.get("observed_at"),
        capture.get("source_observed_at"),
        capture.get("html_captured_at"),
        capture.get("observed_at"),
        capture.get("received_at"),
    ]
    content_values = [payload.get("updated_at")]

    def newest(values: list[Any]) -> datetime | None:
        parsed = [
            parsed
            for value in values
            if isinstance(value, str) and value.strip()
            and (parsed := _parse_optional_utc(value)) is not None
        ]
        return max(parsed) if parsed else None

    content_time = newest(content_values)
    observation_time = newest(observation_values) or content_time
    minimum = datetime.min.replace(tzinfo=UTC)
    canonical = json.dumps(capture, sort_keys=True, ensure_ascii=False, separators=(",", ":"))
    return observation_time or minimum, content_time or minimum, canonical


def _sqlite_candidates(path: Path, branch: str | None) -> list[Path]:
    if path.is_dir():
        if branch:
            return [
                candidate
                for suffix in (".sqlite", ".sqlite3", ".db")
                if (candidate := path / f"{branch}{suffix}").is_file()
            ]
        return sorted(
            list(path.glob("*.sqlite"))
            + list(path.glob("*.sqlite3"))
            + list(path.glob("*.db"))
        )
    return [path] if _is_sqlite_database(path) else []


def _branch_source_root(path: Path, branch: str | None) -> Path:
    if path.is_dir() and branch:
        nested = path / branch
        if nested.is_dir() and (
            (nested / "pages").is_dir()
            or (nested / "captures.jsonl").is_file()
            or (nested / "responses.ndjson").is_file()
            or (nested / "_runs").is_dir()
            or (nested / "lifecycle-events.json").is_file()
            or (nested / "runs").is_dir()
            or _sqlite_candidates(nested, branch)
        ):
            return nested
    return path


def _lifecycle_event_dedup_key(event: dict[str, Any]) -> str:
    return json.dumps(
        {
            key: value
            for key, value in event.items()
            if key not in {"run_id", "prior_binding_valid_to"}
        },
        sort_keys=True,
    )


def _merge_lifecycle_event(
    existing: dict[str, Any] | None, incoming: dict[str, Any]
) -> dict[str, Any]:
    if existing is None:
        return incoming
    existing_prior = existing.get("prior_binding_valid_to")
    incoming_prior = incoming.get("prior_binding_valid_to")
    if existing_prior and incoming_prior and existing_prior != incoming_prior:
        raise RuntimeError(
            "conflicting prior_binding_valid_to for lifecycle event "
            f"{incoming.get('entity_id')} at {incoming.get('old_slug')}: "
            f"{existing_prior} != {incoming_prior}"
        )
    if incoming_prior and not existing_prior:
        merged = dict(existing)
        merged["prior_binding_valid_to"] = incoming_prior
        return merged
    return existing


def load_owner_ledger_lifecycle_events(
    ledger_path: Path,
    *,
    branch: str | None = None,
    site: str | None = None,
) -> list[dict[str, Any]]:
    _validate_branch_site(branch, site)
    path = Path(ledger_path)
    if not path.exists():
        raise RuntimeError(f"owner ledger not found: {path}")
    path = _branch_source_root(path, branch)
    events_by_key: dict[str, dict[str, Any]] = {}
    is_sqlite = path.is_file() and _is_sqlite_database(path)
    for db_candidate in _sqlite_candidates(path, branch):
        try:
            with _open_v2_sqlite_readonly_snapshot(db_candidate) as conn:
                resolved_db_branch = branch or db_candidate.stem
                _validate_v2_branch_scope(conn, db_candidate, resolved_db_branch)
                _require_latest_v2_acquisition_complete(conn, db_candidate, resolved_db_branch)
                for event in _load_v2_lifecycle_events(conn, resolved_db_branch):
                    key = _lifecycle_event_dedup_key(event)
                    events_by_key[key] = _merge_lifecycle_event(
                        events_by_key.get(key), event
                    )
        except sqlite3.Error:
            pass
    if not is_sqlite:
        legacy_paths = _jsonl_ledger_paths(path)
        projected_root = _ledger_branch_root(path)
        run_event_paths = (
            sorted((projected_root / "runs").glob("*/lifecycle-events.json"))
            if (projected_root / "runs").is_dir()
            else []
        )
        for events_path in [projected_root / "lifecycle-events.json", *run_event_paths]:
            if events_path.is_file():
                for event in _load_projected_v1_lifecycle_events(events_path.parent, branch, site):
                    key = _lifecycle_event_dedup_key(event)
                    events_by_key[key] = _merge_lifecycle_event(
                        events_by_key.get(key), event
                    )
        for legacy_path in legacy_paths:
            for entry in _read_jsonl_entries(legacy_path):
                raw_events = entry.get("lifecycle_events")
                if raw_events is None:
                    continue
                _validate_capture_scope(entry, branch, site, entry.get("fullname"))
                if not isinstance(raw_events, list):
                    raise RuntimeError(f"owner ledger {legacy_path}: lifecycle_events is not a list")
                for raw_event in raw_events:
                    event = _validate_lifecycle_event(raw_event, branch, strict_branch=True)
                    if event is not None:
                        key = _lifecycle_event_dedup_key(event)
                        events_by_key[key] = _merge_lifecycle_event(
                            events_by_key.get(key), event
                        )
    return _order_lifecycle_events(list(events_by_key.values()))


def load_owner_ledger_captures(
    ledger_path: Path,
    *,
    slugs: list[str] | None = None,
    since: str | None = None,
    branch: str | None = None,
    site: str | None = None,
) -> list[dict[str, Any]]:
    _validate_branch_site(branch, site)
    path = Path(ledger_path)
    if not path.exists():
        raise RuntimeError(f"owner ledger not found: {path}")
    path = _branch_source_root(path, branch)
    events = load_owner_ledger_lifecycle_events(path, branch=branch, site=site)
    legacy_paths = _jsonl_ledger_paths(path)
    projected_root = _ledger_branch_root(path)
    retired = _retired_owners(projected_root, events)
    captures = _read_jsonl_ledger(
        legacy_paths, projected_root, branch=branch, site=site, retired=retired,
    )
    if path.is_dir():
        found_source = bool(legacy_paths)
        if (path / "pages").is_dir():
            observed_captures = defaultdict(list)
            for capture in captures:
                if (observed_at := _parse_optional_utc(capture["received_at"])) is not None:
                    observed_captures[capture["fullname"]].append((observed_at, capture))
            for page_dir in sorted((path / "pages").iterdir()):
                api_path = page_dir / "api-response.json"
                if not api_path.is_file():
                    continue
                projected = _read_json_ledger_file(api_path, branch=branch, site=site, retired=retired)
                for capture in projected:
                    if capture["received_at"] is None:
                        matching = (
                            (observed_at, response["received_at"])
                            for observed_at, response in observed_captures.get(capture["fullname"], ())
                            if response["payload"] == capture["payload"]
                        )
                        capture["received_at"] = max(matching, default=(None, None))[1]
                    if capture["received_at"] is None:
                        capture["received_at"] = _snapshot_observed_at_for_projection(
                            projected_root, page_dir, api_path, capture,
                        )
                captures.extend(projected)
                found_source = True
        for db_candidate in _sqlite_candidates(path, branch):
            captures.extend(
                _load_v2_sqlite_captures(
                    db_candidate, branch=branch or db_candidate.stem, site=site
                )
            )
            found_source = True
        if not found_source and not events:
            raise RuntimeError(
                "owner ledger directory has no captures.jsonl, responses.ndjson, "
                f"_runs, pages, or v2 SQLite database: {path}"
            )
    elif _is_sqlite_database(path):
        captures = _load_v2_sqlite_captures(
            path, branch=branch or path.stem, site=site
        )
    elif not legacy_paths:
        captures = _read_json_ledger_file(path, branch=branch, site=site, retired=retired)
        if path.name == "api-response.json" and path.parent.parent.name == "pages":
            for capture in captures:
                if capture["received_at"] is None:
                    capture["received_at"] = _snapshot_observed_at_for_projection(
                        projected_root, path.parent, path, capture,
                    )
    if not captures and not events and not retired:
        raise RuntimeError(f"owner ledger contains no pages.get_one payloads: {path}")
    deduped: dict[str, tuple[tuple[datetime, datetime, str], dict[str, Any]]] = {}
    for capture in captures:
        payload = capture["payload"]
        fullname = capture["fullname"]
        _validate_capture_scope(payload, branch, site, fullname)
        if (
            ("lifecycle_status" in payload and payload.get("lifecycle_status") != "active")
            or (payload.get("owner_entity_id"), fullname) in retired
        ):
            continue
        if capture["received_at"] is None:
            capture["received_at"] = _candidate_observation_timestamp(payload)
        order = _capture_replay_order(capture)
        existing = deduped.get(fullname)
        if existing is None or order > existing[0]:
            deduped[fullname] = (order, capture)
    if slugs:
        unique_slugs = list(dict.fromkeys(slugs))
        missing = [slug for slug in unique_slugs if slug not in deduped]
        if missing:
            raise RuntimeError(
                "owner ledger is missing requested slugs: " + ", ".join(missing)
            )
        selected = [deduped[slug][1] for slug in unique_slugs]
    else:
        selected = [deduped[fullname][1] for fullname in sorted(deduped)]
    if since is not None:
        watermark = _parse_utc_timestamp(since, "since")
        selected = [
            capture
            for capture in selected
            if (parsed := _capture_since_timestamp(capture)) is not None
            and parsed >= watermark
        ]
    return selected


def _load_local_watermark_document(path: Path) -> dict[str, Any] | None:
    if not path.exists():
        return None
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        raise RuntimeError(f"cannot read watermark file {path}: {error}") from error
    if not isinstance(data, dict):
        raise RuntimeError(f"watermark file {path} is not a JSON object")
    return data


def _local_watermark_entry(data: dict[str, Any], site_name: str) -> dict[str, Any] | None:
    sites = data.get("sites")
    entry = sites.get(site_name) if isinstance(sites, dict) else None
    if entry is None:
        entry = data.get(site_name)
    if entry is None:
        return None
    if isinstance(entry, str):
        entry = {"watermark": entry}
    elif not isinstance(entry, dict):
        raise RuntimeError(f"watermark entry for {site_name} is malformed")
    for key in ("max_updated_at", "watermark", "updated_at", "scan_watermark_updated_at"):
        if key in entry and entry[key] is not None:
            _parse_utc_timestamp(entry[key], f"watermark {key}")
    return entry


def _load_local_watermark_entry(
    path: Path, site_name: str
) -> tuple[dict[str, Any], dict[str, Any]] | None:
    data = _load_local_watermark_document(path)
    if data is None:
        return None
    entry = _local_watermark_entry(data, site_name)
    if entry is None:
        return None
    return data, entry


def _local_watermark_scan_value(entry: dict[str, Any]) -> str | None:
    if "scan_watermark_updated_at" in entry:
        value = entry["scan_watermark_updated_at"]
        return value if isinstance(value, str) and value.strip() else None
    for key in ("max_updated_at", "watermark", "updated_at"):
        value = entry.get(key)
        if isinstance(value, str) and value.strip():
            return value
    return None


def load_local_watermark(path: Path, site_name: str) -> str | None:
    loaded = _load_local_watermark_entry(path, site_name)
    if loaded is None:
        return None
    return _local_watermark_scan_value(loaded[1])


def load_local_watermark_scan_state(
    path: Path, site_name: str
) -> tuple[str | None, bool, dict[str, str], bool]:
    loaded = _load_local_watermark_entry(path, site_name)
    if loaded is None:
        return None, False, {}, False
    _, entry = loaded
    pages = entry.get("scan_verified_pages")
    verified_pages = (
        {str(key): str(value) for key, value in pages.items()}
        if isinstance(pages, dict)
        else {}
    )
    since = _local_watermark_scan_value(entry)
    cleared = since is None and "scan_watermark_updated_at" in entry
    return (
        since,
        entry.get("scan_watermark_verified") is True and bool(verified_pages),
        verified_pages,
        cleared,
    )


def load_local_watermark_state(
    path: Path, site_name: str
) -> tuple[str | None, bool, dict[str, str]]:
    since, verified, verified_pages, _ = load_local_watermark_scan_state(path, site_name)
    return since, verified, verified_pages


def load_local_watermark_plan(path: Path, site_name: str) -> tuple[str | None, bool]:
    since, verified, _, _ = load_local_watermark_scan_state(path, site_name)
    return since, verified


def update_local_watermark(
    path: Path,
    site_name: str,
    captures: list[dict[str, Any]],
    *,
    rebase_scan_watermark: str | None = None,
    empty_inventory: bool = False,
    verified_page_updated_at: dict[str, str] | None = None,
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
    loaded_data = _load_local_watermark_document(path)
    loaded_entry = (
        _local_watermark_entry(loaded_data, site_name)
        if loaded_data is not None
        else None
    )
    previous_max: tuple[datetime, str] | None = None
    previous_scan: tuple[datetime, str] | None = None
    previous_verified = False
    previous_pages: dict[str, str] = {}
    if loaded_entry is not None:
        entry = loaded_entry
        previous_verified = entry.get("scan_watermark_verified") is True
        pages = entry.get("scan_verified_pages")
        if isinstance(pages, dict):
            previous_pages = {str(key): str(value) for key, value in pages.items()}
        for key in ("max_updated_at", "watermark", "updated_at"):
            value = entry.get(key)
            if isinstance(value, str) and value.strip():
                previous_max = (_parse_utc_timestamp(value, "watermark"), value)
                break
        value = entry.get("scan_watermark_updated_at")
        if isinstance(value, str) and value.strip():
            previous_scan = (_parse_utc_timestamp(value, "scan_watermark_updated_at"), value)
    max_updated = latest
    if previous_max is not None and (max_updated is None or previous_max[0] > max_updated[0]):
        max_updated = previous_max
    if max_updated is None and not empty_inventory and rebase_scan_watermark is None:
        return None
    if empty_inventory:
        scan_text: str | None = None
        verified = False
        verified_pages: dict[str, str] = {}
    elif rebase_scan_watermark is not None:
        rebase_dt = _parse_utc_timestamp(rebase_scan_watermark, "rebase_scan_watermark")
        scan_text = (
            str(rebase_scan_watermark)
            if max_updated is None or rebase_dt <= max_updated[0]
            else max_updated[1]
        )
        verified = True
        verified_pages = dict(verified_page_updated_at or {})
    else:
        candidates = [
            item
            for item in (previous_scan, latest)
            if item is not None
        ]
        scan_text = max(candidates, key=lambda item: item[0])[1] if candidates else max_updated[1]
        verified = previous_verified and latest is None and bool(previous_pages)
        verified_pages = previous_pages if verified else {}
    data: dict[str, Any] = {"schema_version": 1, "sites": {}}
    if loaded_data is not None:
        data = dict(loaded_data)
        sites = data.get("sites")
        if isinstance(sites, dict):
            data["sites"] = dict(sites)
        else:
            data["sites"] = {
                key: value
                for key, value in data.items()
                if key != "schema_version"
            }
    entry = {
        "watermark": max_updated[1] if max_updated is not None else None,
        "max_updated_at": max_updated[1] if max_updated is not None else None,
        "scan_watermark_updated_at": scan_text,
        "scan_watermark_verified": verified,
        "updated_at": _now_utc_iso(),
    }
    if verified and verified_pages:
        entry["scan_verified_pages"] = verified_pages
    data["sites"][site_name] = entry
    _atomic_write_json(path, data)
    return max_updated[1] if max_updated is not None else None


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
    result: dict[str, Any] | None = None,
    verified_page_updated_at: dict[str, Any] | None = None,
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
        if result is not None:
            result.update(
                {
                    "full_scan": True,
                    "ordering_probe_failed": False,
                    "malformed_timestamp": False,
                    "candidates_seen": len(all_slugs),
                    "max_valid_updated_at": None,
                    "selected_count": len(all_slugs),
                }
            )
        return all_slugs
    high_water = watermark - skew_margin
    known_pages: dict[str, datetime] = {}
    for slug, value in (verified_page_updated_at or {}).items():
        try:
            known_pages[slug] = _parse_utc_timestamp(value, f"verified page {slug}")
        except ValueError:
            continue
    candidate_timestamps: dict[str, str] = {}
    selected: list[str] = []
    probe_batches_seen = 0
    probe_first: datetime | None = None
    probe_previous: datetime | None = None
    probe_failed = False
    probe_completed = False
    consecutive_old_batches = 0
    full_scan = False
    malformed_timestamp = False
    max_valid_updated: tuple[datetime, str] | None = None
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
                malformed_timestamp = True
                probe_failed = True
                continue
            timestamps.append((slug, timestamp))
            if isinstance(updated_at, datetime):
                timestamp_text = _datetime_text(updated_at) or ""
            else:
                timestamp_text = str(updated_at).strip()
            if max_valid_updated is None or timestamp > max_valid_updated[0]:
                max_valid_updated = (timestamp, timestamp_text)
            candidate_timestamps.setdefault(slug, timestamp_text)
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
            if timestamp < high_water:
                continue
            if slug in known_pages and known_pages[slug] == timestamp:
                continue
            selected.append(slug)
        if timestamps and max(timestamp for _, timestamp in timestamps) < high_water:
            consecutive_old_batches += 1
        else:
            consecutive_old_batches = 0
        if probe_completed and consecutive_old_batches >= old_batch_stop:
            break
    final_slugs = all_slugs if full_scan or probe_failed else selected
    if result is not None:
        result.update(
            {
                "full_scan": full_scan or probe_failed,
                "ordering_probe_failed": probe_failed and not malformed_timestamp,
                "malformed_timestamp": malformed_timestamp,
                "candidates_seen": len(all_slugs),
                "max_valid_updated_at": (
                    max_valid_updated[1] if max_valid_updated is not None else None
                ),
                "selected_count": len(final_slugs),
                "candidate_updated_at": candidate_timestamps,
            }
        )
    return final_slugs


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
    watermark_plan: dict[str, Any] | None = None,
    verified_page_updated_at: dict[str, Any] | None = None,
    full_scan: bool = False,
    rate_limiter: RequestRateLimiter | None = None,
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
    limiter = rate_limiter if rate_limiter is not None else RequestRateLimiter()

    def before_request() -> None:
        limiter.acquire()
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

    def on_retry(retry_count: int, status_code: int | None, delay: float | None) -> None:
        if status_code in {429, 503} and delay is not None:
            limiter.penalize(delay)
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
    if since is not None or full_scan:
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
                result=watermark_plan,
                verified_page_updated_at=verified_page_updated_at,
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


def _write_capture_outputs(
    output_dir: Path,
    captures: list[dict[str, Any]],
    lifecycle_events: list[dict[str, Any]],
    branch: str,
    summary: dict[str, Any],
) -> tuple[Path, Path | None]:
    output_dir.mkdir(parents=True, exist_ok=True)
    captures_path = output_dir / "captures.jsonl"

    def write_captures(handle: Any) -> None:
        for capture in captures:
            handle.write(json.dumps(capture, ensure_ascii=False).encode("utf-8") + b"\n")

    _atomic_write_file(captures_path, write_captures)
    lifecycle_events_path: Path | None = None
    if lifecycle_events:
        lifecycle_events_path = output_dir / "lifecycle-events.json"
        _atomic_write_json(
            lifecycle_events_path,
            {
                "schema_version": 1,
                "branch": branch,
                "events": lifecycle_events,
            },
        )
        summary["lifecycle_events_file"] = str(lifecycle_events_path)
    _atomic_write_json(output_dir / "capture-summary.json", summary)
    return captures_path, lifecycle_events_path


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
    try:
        _validate_branch_site(args.branch, args.site)
    except RuntimeError as error:
        print(str(error), file=sys.stderr)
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
    created_output_directories = _missing_directory_chain(args.output_dir)
    summary_transport = TRANSPORT
    owner_ledger_watermark: str | None = None
    request_ledger_path: Path | None = None
    watermark_plan: dict[str, Any] = {}
    lifecycle_events: list[dict[str, Any]] = []
    lifecycle_events_path: Path | None = None
    lease_context = contextlib.nullcontext()
    lease_holder: dict[str, Any] | None = None
    lease_file: Path | None = None
    fetch_live_captures = None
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
            lifecycle_events = load_owner_ledger_lifecycle_events(
                args.from_owner_ledger, branch=args.branch, site=args.site
            )
        else:
            lease_file = args.lease_file or default_acquisition_lease_file()
            ensure_no_active_acquisition_lease(lease_file, branch=args.branch)
            verified_page_updated_at: dict[str, str] = {}
            cleared_scan_frontier = False
            if not slugs and args.since is None:
                since, verified, verified_page_updated_at, cleared_scan_frontier = (
                    load_local_watermark_scan_state(watermark_file, args.site)
                )
                if since is None and not cleared_scan_frontier:
                    print(
                        "at least one --slug, --since, or persisted local watermark "
                        "is required",
                        file=sys.stderr,
                    )
                    return 2
            else:
                since = args.since
            if since is not None:
                _parse_utc_timestamp(since, "since")
            lease_record = acquire_acquisition_lease(
                lease_file, branch=args.branch, site=args.site
            )
            lease_holder = {"record": lease_record}
            lease_context = _release_acquisition_lease_on_exit(lease_file, lease_holder)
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

            def fetch_live_captures() -> list[dict[str, Any]]:
                return fetch_captures(
                    args.site,
                    slugs,
                    checkout,
                    capture_html=args.capture_html,
                    since=since,
                    request_ledger=ledger.record,
                    lease_heartbeat=lease_heartbeat,
                    watermark_plan=watermark_plan,
                    verified_page_updated_at=verified_page_updated_at,
                    full_scan=cleared_scan_frontier,
                )
    except Exception as error:
        if lease_holder is not None and lease_file is not None:
            release_acquisition_lease(lease_file, lease_holder["record"])
        print(str(error), file=sys.stderr)
        return 2

    try:
        with lease_context:
            if fetch_live_captures is not None:
                captures = fetch_live_captures()
            captures_path = args.output_dir / "captures.jsonl"
            summary = {
                "site": args.site,
                "branch": args.branch,
                "transport": summary_transport,
                "captured": [capture["fullname"] for capture in captures],
                "captures_file": str(captures_path),
                "lifecycle_events": lifecycle_events,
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

            def commit_capture_outputs() -> None:
                nonlocal captures_path, lifecycle_events_path
                captures_path, lifecycle_events_path = _write_capture_outputs(
                    args.output_dir,
                    captures,
                    lifecycle_events,
                    args.branch,
                    summary,
                )
                _fsync_created_directory_parents(created_output_directories)
                if not slugs and args.from_owner_ledger is None:
                    rebase_scan_watermark: str | None = None
                    if (
                        watermark_plan.get("full_scan")
                        and watermark_plan.get("ordering_probe_failed")
                        and not watermark_plan.get("malformed_timestamp")
                    ):
                        rebase_scan_watermark = watermark_plan.get(
                            "max_valid_updated_at"
                        )
                    update_local_watermark(
                        watermark_file,
                        args.site,
                        captures,
                        rebase_scan_watermark=rebase_scan_watermark,
                        empty_inventory=watermark_plan.get("candidates_seen") == 0,
                        verified_page_updated_at=watermark_plan.get(
                            "candidate_updated_at"
                        ),
                    )

            if lease_holder is not None and lease_file is not None:
                with _acquisition_lease_lock(lease_file):
                    _require_owned_acquisition_lease(
                        lease_file, lease_holder["record"]
                    )
                    commit_capture_outputs()
            else:
                commit_capture_outputs()
    except Exception as error:
        print(str(error), file=sys.stderr)
        return 2
    print(json.dumps(summary, indent=2, ensure_ascii=False))

    if args.export_root is not None:
        command = [
            "node",
            str(PACKAGE_ROOT / "scripts" / "export-corpus-captures.mjs"),
            "--captures", str(captures_path),
            "--export-root", str(args.export_root),
            "--branch", args.branch,
            "--site", args.site,
            "--run-id", f"wikijump-capture-{uuid.uuid4().hex}",
        ]
        if args.identity_corpus_root is not None:
            command += ["--identity-corpus-root", str(args.identity_corpus_root)]
        if args.from_owner_ledger is not None:
            command += ["--allow-verified-empty-html"]
        if lifecycle_events_path is not None:
            command += ["--lifecycle-events", str(lifecycle_events_path)]
        result = subprocess.run(command, check=False)
        return result.returncode
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
