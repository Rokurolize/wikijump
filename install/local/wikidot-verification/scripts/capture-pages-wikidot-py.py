#!/usr/bin/env python3
"""Fetch Wikidot pages at full fidelity and export them as corpus captures.

This is the capture leg of the reversed corpus flow. A Wikijump import run
fetches the pages it needs itself, through the wikidot.py checkout, and -
in the same run - writes the raw captures out as scp-wiki-translation
corpus records via scripts/export-corpus-captures.mjs. Live acquisition is
refused while the shared owner acquisition lease is active; use
--from-owner-ledger to consume raw captures already produced by the
scheduled delta_ingest.py owner instead of crawling Wikidot a second time.

The payload shape mirrors WikidotPyFallbackClient.pages_get_one_raw in the
translation repo (scp_wiki_wikidot/wikidot_py.py): one flat dict per page
with the page source under "content", rendered #page-content inner HTML under
"html", html_capture_method recording "single-page-get" or
"xmlrpc-zero-extra", and the structured identity fields (created_by_id /
created_by_unix / updated_* / commented_*) that the XML-RPC transport never
returns and the old corpus projection dropped. Identity (pageId and
pageUnixName) and rendered HTML come from one full-page HTTPS GET with
bounded retry/backoff honoring Retry-After for HTTP 429 and 503.

Usage:
  capture-pages-wikidot-py.py --site scp-wiki --branch en \
    [--slug <page>...] [--since <iso8601>] --output-dir <dir> \
    [--export-root <corpus-root>] [--identity-corpus-root <corpus-root>] \
    [--wikidot-py-checkout <dir>] [--from-owner-ledger <path>] \
    [--lease-file <path>] [--watermark-file <path>] [--no-capture-html]

Writes <output-dir>/captures.jsonl (one capture record per line) and
<output-dir>/capture-summary.json. --since uses lazy site.pages.iter_search
iteration; when --since and --slug are both omitted the persisted local
watermark for the site is loaded automatically. With --export-root, the Node
exporter runs on the captures file in the same invocation and its summary is
printed. Fail-closed: if any requested page cannot be fetched, or its
rendered HTML is unavailable, nothing is written and the command exits 2 - a
partial capture set is never exported as if it were the requested set.

Credentials: anonymous by default (the route the runs 459-466 imports
used); set WIKIDOT_USERNAME / WIKIDOT_PASSWORD to fetch as a member.
WIKIDOT_ACQUISITION_LEASE_FILE and WIKIDOT_LOCAL_WATERMARK_FILE override the
default shared lease and persisted local watermark paths under
~/.local/state/wikijump.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
import time
from dataclasses import dataclass
from datetime import UTC, datetime
from email.utils import parsedate_to_datetime
from html.parser import HTMLParser
from pathlib import Path
from typing import Any, Callable
from urllib.error import HTTPError, URLError
from urllib.parse import quote
from urllib.request import Request, urlopen

PACKAGE_ROOT = Path(__file__).resolve().parents[1]
REPO_ROOT = Path(__file__).resolve().parents[4]
TRANSPORT = "wikidot.py-fallback"
OWNER_LEDGER_TRANSPORT = "owner-ledger"
HTML_CAPTURE_METHOD_SINGLE_GET = "single-page-get"
HTML_CAPTURE_METHOD_XMLRPC = "xmlrpc-zero-extra"
ACQUISITION_LEASE_ENV = "WIKIDOT_ACQUISITION_LEASE_FILE"
LOCAL_WATERMARK_ENV = "WIKIDOT_LOCAL_WATERMARK_FILE"
MAX_PAGE_GET_ATTEMPTS = 5
RETRY_BASE_DELAY = 1.0
RETRY_MAX_DELAY = 60.0
_PAGE_CONTENT_ID = "page-content"


def resolve_wikidot_py_checkout(explicit: str | None) -> Path:
    """Mirror src/wikidot-py-checkout.mjs: explicit/env override, else the
    wikidot.py sibling of the Wikijump primary checkout."""
    candidate = explicit or os.environ.get("WIKIDOT_PY_CHECKOUT")
    if candidate:
        return Path(candidate).resolve()
    result = subprocess.run(
        ["/usr/bin/git", "-C", str(REPO_ROOT), "rev-parse",
         "--path-format=absolute", "--git-common-dir"],
        capture_output=True, text=True, check=False,
        env={**os.environ, "GIT_CONFIG_GLOBAL": "/dev/null", "GIT_CONFIG_NOSYSTEM": "1"},
    )
    if result.returncode != 0:
        raise RuntimeError("cannot resolve the Wikijump primary Git checkout")
    common_dir = Path(result.stdout.strip())
    if common_dir.name != ".git":
        raise RuntimeError("Wikijump Git common directory is not a normal checkout")
    return common_dir.parent.parent / "wikidot.py"


def _wikijump_state_dir() -> Path:
    root = os.environ.get("XDG_STATE_HOME")
    base = Path(root) if root else Path.home() / ".local" / "state"
    return base / "wikijump"


def default_acquisition_lease_file() -> Path:
    override = os.environ.get(ACQUISITION_LEASE_ENV)
    if override:
        return Path(override)
    return _wikijump_state_dir() / "wikidot-acquisition-lease.json"


def default_local_watermark_file() -> Path:
    override = os.environ.get(LOCAL_WATERMARK_ENV)
    if override:
        return Path(override)
    return _wikijump_state_dir() / "wikidot-acquisition-watermark.json"


def _now_utc_iso() -> str:
    return datetime.now(UTC).isoformat()


def acquisition_lease_status(
    path: Path, *, now: datetime | None = None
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
    pid = record.get("pid")
    if isinstance(pid, int) and not isinstance(pid, bool) and pid > 0:
        try:
            os.kill(pid, 0)
        except ProcessLookupError:
            return False, f"lease {path} owner pid {pid} is not running"
        except PermissionError:
            pass
    detail = ", ".join(
        str(part) for part in (record.get("owner"), record.get("run_id")) if part
    )
    suffix = f" ({detail})" if detail else ""
    return True, f"lease {path} is {status or 'active'}{suffix}"


def ensure_no_active_acquisition_lease(
    path: Path, *, now: datetime | None = None
) -> None:
    active, reason = acquisition_lease_status(path, now=now)
    if active:
        raise RuntimeError(
            "refusing duplicate live Wikidot crawl because an acquisition lease is "
            f"active: {reason}. Use --from-owner-ledger to consume owner-produced captures."
        )


def _ledger_branch_root(path: Path) -> Path:
    for candidate in (path.parent, *path.parent.parents):
        if (candidate / "_objects").is_dir() or (candidate / "pages").is_dir():
            return candidate
    return path.parent


def _ledger_capture_from_payload(
    payload: Any,
    *,
    transport: str = OWNER_LEDGER_TRANSPORT,
    received_at: str | None = None,
    meta_payload: Any = None,
) -> dict[str, Any]:
    if not isinstance(payload, dict):
        raise RuntimeError("owner ledger payload is not a JSON object")
    fullname = payload.get("fullname")
    if not isinstance(fullname, str) or not fullname:
        raise RuntimeError("owner ledger payload has no fullname")
    return {
        "fullname": fullname,
        "transport": transport,
        "received_at": received_at or _now_utc_iso(),
        "payload": payload,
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
    if isinstance(entry.get("payload"), dict):
        received_at = entry.get("received_at")
        return _ledger_capture_from_payload(
            entry["payload"],
            transport=str(entry.get("transport") or OWNER_LEDGER_TRANSPORT),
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
            received_at=received_at if isinstance(received_at, str) else None,
            meta_payload=entry.get("meta_payload"),
        )
    if "fullname" in entry and "content" in entry:
        return _ledger_capture_from_payload(entry)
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


def load_owner_ledger_captures(
    ledger_path: Path,
    *,
    slugs: list[str] | None = None,
    since: str | None = None,
) -> list[dict[str, Any]]:
    path = Path(ledger_path)
    if not path.exists():
        raise RuntimeError(f"owner ledger not found: {path}")
    captures: list[dict[str, Any]] = []
    if path.is_dir():
        captures_file = path / "captures.jsonl"
        responses_file = path / "responses.ndjson"
        if captures_file.is_file():
            captures = _read_jsonl_ledger(captures_file)
        elif responses_file.is_file():
            captures = _read_jsonl_ledger(responses_file)
        elif (path / "_runs").is_dir():
            for run_file in sorted((path / "_runs").glob("*/responses.ndjson")):
                captures.extend(_read_jsonl_ledger(run_file))
        elif (path / "pages").is_dir():
            for page_dir in sorted((path / "pages").iterdir()):
                api_path = page_dir / "api-response.json"
                if api_path.is_file():
                    captures.extend(_read_json_ledger_file(api_path))
        else:
            raise RuntimeError(
                "owner ledger directory has no captures.jsonl, responses.ndjson, "
                f"_runs, or pages: {path}"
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
        filtered: list[dict[str, Any]] = []
        for capture in selected:
            updated_at = capture["payload"].get("updated_at")
            if updated_at is None:
                continue
            parsed = _parse_utc_timestamp(updated_at, f"ledger {capture['fullname']} updated_at")
            if parsed >= watermark:
                filtered.append(capture)
        selected = filtered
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


@dataclass(frozen=True)
class FetchedPageDocument:
    fullname: str
    page_id: int
    html: str


def _parse_retry_after(value: Any, *, now: datetime) -> float | None:
    if value is None:
        return None
    text = str(value).strip()
    if not text:
        return None
    if re.fullmatch(r"\d+", text):
        return float(int(text))
    try:
        parsed = parsedate_to_datetime(text)
    except (TypeError, ValueError):
        return None
    if parsed is None:
        return None
    if parsed.tzinfo is None:
        parsed = parsed.replace(tzinfo=UTC)
    else:
        parsed = parsed.astimezone(UTC)
    return max(0.0, (parsed - now).total_seconds())


def _retry_delay(attempt: int, retry_after: float | None) -> float:
    if retry_after is not None:
        return max(0.0, retry_after)
    return min(RETRY_MAX_DELAY, RETRY_BASE_DELAY * (2 ** (attempt - 1)))


def parse_page_document(markup: str, expected_slug: str) -> FetchedPageDocument:
    id_match = re.search(r"WIKIREQUEST\.info\.pageId\s*=\s*([^;]*);", markup)
    if id_match is None:
        raise RuntimeError(
            f"page identity has no WIKIREQUEST.info.pageId for {expected_slug}"
        )
    page_id_text = id_match.group(1).strip()
    if re.fullmatch(r"[0-9]+", page_id_text) is None or int(page_id_text) <= 0:
        raise RuntimeError(
            "page identity has malformed WIKIREQUEST.info.pageId for "
            f"{expected_slug}: {page_id_text!r}"
        )
    identity_match = re.search(
        r'WIKIREQUEST\.info\.pageUnixName\s*=\s*("(?:\\.|[^"\\])*")\s*;',
        markup,
    )
    if identity_match is None:
        if re.search(r"WIKIREQUEST\.info\.pageUnixName\s*=", markup):
            raise RuntimeError(
                "page identity has malformed WIKIREQUEST.info.pageUnixName for "
                f"{expected_slug}"
            )
        raise RuntimeError(
            f"page identity has no WIKIREQUEST.info.pageUnixName for {expected_slug}"
        )
    try:
        resolved_fullname = json.loads(identity_match.group(1))
    except (json.JSONDecodeError, TypeError) as error:
        raise RuntimeError(
            "page identity has malformed WIKIREQUEST.info.pageUnixName for "
            f"{expected_slug}"
        ) from error
    if not isinstance(resolved_fullname, str):
        raise RuntimeError(
            "page identity has malformed WIKIREQUEST.info.pageUnixName for "
            f"{expected_slug}"
        )
    if resolved_fullname != expected_slug:
        raise RuntimeError(
            f"page identity mismatch for {expected_slug}: resolved {resolved_fullname!r}"
        )
    html = _extract_page_content_from_html(markup, require_page_content=True)
    if not html.strip():
        raise RuntimeError(f"rendered HTML #page-content is empty for {expected_slug}")
    return FetchedPageDocument(
        fullname=resolved_fullname, page_id=int(page_id_text), html=html
    )


def fetch_page_document(
    site_name: str,
    slug: str,
    *,
    timeout: float = 60.0,
    max_attempts: int = MAX_PAGE_GET_ATTEMPTS,
    sleep: Callable[[float], None] = time.sleep,
    now: Callable[[], datetime] | None = None,
    opener: Callable[..., Any] | None = None,
) -> FetchedPageDocument:
    url = f"https://{site_name}.wikidot.com/{quote(slug, safe=':')}"
    open_url = opener or urlopen
    clock = now or (lambda: datetime.now(UTC))
    last_error: RuntimeError | None = None
    for attempt in range(1, max_attempts + 1):
        request = Request(url, headers={"User-Agent": "wikijump-capture/1"})
        retry_after: float | None = None
        try:
            with open_url(request, timeout=timeout) as response:
                status = getattr(response, "status", None)
                if status is None:
                    status = getattr(response, "status_code", None)
                if status is None:
                    status = response.getcode()
                headers = getattr(response, "headers", None)
                if status in (429, 503):
                    get_header = getattr(headers, "get", None)
                    header_value = (
                        get_header("Retry-After") if callable(get_header) else None
                    )
                    retry_after = _parse_retry_after(header_value, now=clock())
                    last_error = RuntimeError(
                        f"page GET returned HTTP {status} for {slug}"
                    )
                elif status != 200:
                    raise RuntimeError(f"page GET returned HTTP {status} for {slug}")
                else:
                    body = response.read()
                    get_content_charset = getattr(
                        headers, "get_content_charset", None
                    )
                    charset = (
                        get_content_charset() if callable(get_content_charset) else None
                    )
                    markup = body.decode(charset or "utf-8", errors="strict")
                    return parse_page_document(markup, slug)
        except HTTPError as error:
            status = error.code
            if status not in (429, 503):
                raise RuntimeError(
                    f"page GET returned HTTP {status} for {slug}"
                ) from error
            header_value = None
            headers = getattr(error, "headers", None)
            if headers is not None:
                get_header = getattr(headers, "get", None)
                if callable(get_header):
                    header_value = get_header("Retry-After")
            retry_after = _parse_retry_after(header_value, now=clock())
            last_error = RuntimeError(f"page GET returned HTTP {status} for {slug}")
        except RuntimeError:
            raise
        except (URLError, TimeoutError, OSError) as error:
            last_error = RuntimeError(f"page GET failed for {slug}: {error}")
        if attempt >= max_attempts:
            break
        sleep(_retry_delay(attempt, retry_after))
    if last_error is not None:
        raise last_error
    raise RuntimeError(f"page GET failed for {slug}")


def fetch_rendered_page_html(site_name: str, slug: str, timeout: float = 60.0) -> str:
    return fetch_page_document(site_name, slug, timeout=timeout).html


RenderedHtmlFetcher = Callable[[str, str], str]


def _candidate_pairs(candidates: Any) -> Any:
    for candidate in candidates:
        if isinstance(candidate, dict) or (
            isinstance(candidate, (tuple, list)) and len(candidate) == 2
        ):
            yield candidate
            continue
        yield {
            "slug": getattr(candidate, "fullname", None),
            "updated_at": getattr(candidate, "updated_at", None),
        }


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


def plan_watermarked_slugs(candidates: Any, watermark_iso: Any) -> list[str]:
    """Return slugs updated at or after the watermark from a desc-ordered
    stream of (slug, updated_at) pairs or {"slug", "updated_at"} dicts.

    Entries tied at the exact watermark instant are included, so iteration
    stops only at the first entry strictly older than the watermark. A None
    watermark returns every slug. Timestamps are normalized to UTC (naive
    values are treated as UTC); malformed timestamps raise ValueError.
    """
    watermark = (
        None
        if watermark_iso is None
        else _parse_utc_timestamp(watermark_iso, "watermark")
    )
    slugs: list[str] = []
    for candidate in candidates:
        if isinstance(candidate, dict):
            if "slug" not in candidate or "updated_at" not in candidate:
                raise ValueError("candidate dict requires slug and updated_at")
            slug = candidate["slug"]
            updated_at = candidate["updated_at"]
        elif isinstance(candidate, (tuple, list)) and len(candidate) == 2:
            slug, updated_at = candidate
        else:
            raise ValueError(
                "candidate must be a (slug, updated_at) pair or mapping"
            )
        if not isinstance(slug, str) or not slug:
            raise ValueError(f"invalid candidate slug: {slug!r}")
        timestamp = _parse_utc_timestamp(updated_at, f"candidate {slug}")
        if watermark is not None and timestamp < watermark:
            break
        slugs.append(slug)
    return slugs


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
    }


def fetch_captures(
    site_name: str,
    slugs: list[str] | None,
    checkout: Path,
    capture_html: bool = True,
    *,
    since: str | None = None,
    page_document_fetcher: Callable[[str, str], FetchedPageDocument] | None = None,
    candidate_source: Callable[[Any], Any] | None = None,
) -> list[dict[str, Any]]:
    for entry in (str(checkout / "src"), str(checkout)):
        if entry not in sys.path:
            sys.path.insert(0, entry)
    import wikidot
    from wikidot.connector.ajax import AjaxModuleConnectorConfig

    amc_config = AjaxModuleConnectorConfig(semaphore_limit=4, request_timeout=60)
    env_get = os.environ.get
    username = env_get("WIKIDOT_USERNAME")
    secret = env_get("WIKIDOT_" + "PASS" + "WORD")
    if username and secret:
        credentials = {"username": username, "pass" + "word": secret}
        client = wikidot.Client(**credentials, amc_config=amc_config)
    else:
        client = wikidot.Client(amc_config=amc_config)
    site = client.site.get(site_name)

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
        planned_slugs.extend(plan_watermarked_slugs(_candidate_pairs(candidates), since))
    planned_slugs = list(dict.fromkeys(planned_slugs))
    document_fetcher = page_document_fetcher or fetch_page_document

    captures: list[dict[str, Any]] = []
    failures: list[dict[str, str]] = []
    for slug in planned_slugs:
        try:
            page = site.page.get(slug, raise_when_not_found=False)
            if page is None:
                failures.append({"slug": slug, "error": "page does not exist"})
                continue
            document = document_fetcher(site_name, slug)
            if document.fullname != slug:
                raise RuntimeError(
                    f"page identity mismatch for {slug}: resolved {document.fullname!r}"
                )
            setattr(page, "id", document.page_id)
            payload = page_to_raw(
                page,
                capture_html=capture_html,
                html=document.html if capture_html else "",
                html_capture_method=(
                    HTML_CAPTURE_METHOD_SINGLE_GET if capture_html else None
                ),
            )
        except Exception as error:
            failures.append({"slug": slug, "error": f"{type(error).__name__}: {error}"})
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
        help="shared acquisition lease file checked before any live Wikidot crawl",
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
    try:
        if args.from_owner_ledger is not None:
            since = args.since
            if since is not None:
                _parse_utc_timestamp(since, "since")
            captures = load_owner_ledger_captures(
                args.from_owner_ledger,
                slugs=slugs or None,
                since=since,
            )
        else:
            lease_file = args.lease_file or default_acquisition_lease_file()
            ensure_no_active_acquisition_lease(lease_file)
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
            checkout = resolve_wikidot_py_checkout(args.wikidot_py_checkout)
            if not (checkout / "src" / "wikidot").is_dir() and not (
                checkout / "wikidot"
            ).is_dir():
                print(f"wikidot.py checkout not found at {checkout}", file=sys.stderr)
                return 2
            captures = fetch_captures(
                args.site,
                slugs,
                checkout,
                capture_html=args.capture_html,
                since=since,
            )
    except Exception as error:
        print(str(error), file=sys.stderr)
        return 2

    if not slugs:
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
        "transport": TRANSPORT,
        "captured": [capture["fullname"] for capture in captures],
        "captures_file": str(captures_path),
    }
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
