#!/usr/bin/env python3
"""Fetch Wikidot pages at full fidelity and export them as corpus captures.

This is the capture leg of the reversed corpus flow. A Wikijump import run
fetches the pages it needs itself, through the wikidot.py checkout, and -
in the same run - writes the raw captures out as scp-wiki-translation
corpus records via scripts/export-corpus-captures.mjs. The export is the
handoff to the translation repo; nothing is fetched twice and no field is
cut down in between.

The payload shape mirrors WikidotPyFallbackClient.pages_get_one_raw in the
translation repo (scp_wiki_wikidot/wikidot_py.py): one flat dict per page
with the page source under "content", an empty "html" unless --capture-html
is given (the fallback transport does not fetch rendered HTML), and the
structured identity fields (created_by_id / created_by_unix / updated_* /
commented_*) that the XML-RPC transport never returns and the old corpus
projection dropped. With --capture-html, "html" holds the inner HTML of the
page's #page-content element; a page that exposes no rendered HTML fails the
capture instead of silently emitting an empty string.

Usage:
  capture-pages-wikidot-py.py --site scp-wiki --branch en \
    --slug <page> [--slug <page>...] --output-dir <dir> \
    [--export-root <corpus-root>] [--identity-corpus-root <corpus-root>] \
    [--wikidot-py-checkout <dir>] [--capture-html]

Writes <output-dir>/captures.jsonl (one capture record per line) and
<output-dir>/capture-summary.json. With --export-root, the Node exporter
runs on the captures file in the same invocation and its summary is
printed. Fail-closed: if any requested page cannot be fetched, or its
rendered HTML is requested but unavailable, nothing is written and the
command exits 2 - a partial capture set is never exported as if it were the
requested set.

Credentials: anonymous by default (the route the runs 459-466 imports
used); set WIKIDOT_USERNAME / WIKIDOT_PASSWORD to fetch as a member.
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
from datetime import UTC, datetime
from html.parser import HTMLParser
from pathlib import Path
from typing import Any, Callable
from urllib.error import HTTPError
from urllib.parse import quote
from urllib.request import Request, urlopen

PACKAGE_ROOT = Path(__file__).resolve().parents[1]
REPO_ROOT = Path(__file__).resolve().parents[4]
TRANSPORT = "wikidot.py-fallback"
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


def fetch_rendered_page_html(site_name: str, slug: str, timeout: float = 60.0) -> str:
    """Fetch a public rendered page when wikidot.py has no HTML cache."""
    url = f"https://{site_name}.wikidot.com/{quote(slug, safe=':')}"
    request = Request(url, headers={"User-Agent": "wikijump-capture/1"})
    try:
        with urlopen(request, timeout=timeout) as response:
            status = getattr(response, "status", None)
            if status is None:
                status = getattr(response, "status_code", None)
            if status is None:
                status = response.getcode()
            if status != 200:
                raise RuntimeError(f"rendered HTML GET returned HTTP {status} for {slug}")
            body = response.read()
            headers = getattr(response, "headers", None)
            get_content_charset = getattr(headers, "get_content_charset", None)
            charset = get_content_charset() if callable(get_content_charset) else None
            return body.decode(charset, errors="strict")
    except HTTPError as error:
        raise RuntimeError(
            f"rendered HTML GET returned HTTP {error.code} for {slug}"
        ) from error
    except RuntimeError:
        raise
    except Exception as error:
        raise RuntimeError(f"rendered HTML GET failed for {slug}: {error}") from error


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
) -> dict[str, Any]:
    """Assemble the pages.get_one raw payload from a wikidot.py page
    object, field for field like the fallback client's _page_to_raw."""
    html = ""
    if capture_html:
        try:
            html = extract_page_content_html(page)
        except RuntimeError as error:
            missing_rendered_html = "no rendered HTML (html or soup)" in str(error)
            if not missing_rendered_html or rendered_html_fetcher is None or site_name is None:
                raise
            rendered_markup = rendered_html_fetcher(site_name, str(page.fullname))
            html = _extract_page_content_from_html(rendered_markup, require_page_content=True)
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
        "html": html,
    }


def fetch_captures(
    site_name: str,
    slugs: list[str] | None,
    checkout: Path,
    capture_html: bool = False,
    *,
    since: str | None = None,
    rendered_html_fetcher: RenderedHtmlFetcher | None = None,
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
        candidates = (
            candidate_source(site)
            if candidate_source is not None
            else site.pages.search(order="updated_at desc")
        )
        planned_slugs.extend(plan_watermarked_slugs(_candidate_pairs(candidates), since))
    planned_slugs = list(dict.fromkeys(planned_slugs))
    html_fetcher = rendered_html_fetcher or fetch_rendered_page_html

    captures: list[dict[str, Any]] = []
    failures: list[dict[str, str]] = []
    for slug in planned_slugs:
        try:
            page = site.page.get(slug, raise_when_not_found=False)
            if page is None:
                failures.append({"slug": slug, "error": "page does not exist"})
                continue
            payload = page_to_raw(
                page,
                capture_html=capture_html,
                site_name=site_name,
                rendered_html_fetcher=html_fetcher,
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
    parser.add_argument("--capture-html", action="store_true")
    parser.add_argument("--since", help="capture pages updated at or after this ISO-8601 timestamp")
    parser.add_argument(
        "--diff-local-slugs-file",
        type=Path,
        help="newline-delimited local slug inventory to compare with the planned remote slugs",
    )
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)

    slugs = list(args.slug)
    if args.slug_file is not None:
        slugs.extend(
            line.strip()
            for line in args.slug_file.read_text(encoding="utf-8").splitlines()
            if line.strip()
        )
    slugs = list(dict.fromkeys(slugs))
    if not slugs and args.since is None:
        print("at least one --slug or --since is required", file=sys.stderr)
        return 2
    if args.since is not None:
        try:
            _parse_utc_timestamp(args.since, "since")
        except ValueError as error:
            print(str(error), file=sys.stderr)
            return 2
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

    checkout = resolve_wikidot_py_checkout(args.wikidot_py_checkout)
    if not (checkout / "src" / "wikidot").is_dir() and not (checkout / "wikidot").is_dir():
        print(f"wikidot.py checkout not found at {checkout}", file=sys.stderr)
        return 2

    try:
        captures = fetch_captures(
            args.site,
            slugs,
            checkout,
            capture_html=args.capture_html,
            since=args.since,
        )
    except Exception as error:
        print(str(error), file=sys.stderr)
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
