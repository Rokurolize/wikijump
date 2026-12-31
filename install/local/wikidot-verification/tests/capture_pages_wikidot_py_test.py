import importlib.util
import io
import json
import os
import sys
import tempfile
import unittest
from datetime import datetime, timedelta, timezone
from pathlib import Path
from types import ModuleType, SimpleNamespace
from urllib.error import HTTPError
from unittest import mock

SCRIPT = Path(__file__).parents[1] / "scripts" / "capture-pages-wikidot-py.py"
SPEC = importlib.util.spec_from_file_location("capture_pages_wikidot_py", SCRIPT)
MODULE = importlib.util.module_from_spec(SPEC)
assert SPEC.loader is not None
SPEC.loader.exec_module(MODULE)


def make_page(slug="scp-173", source="alpha", **extra):
    values = {
        "fullname": slug,
        "title": "SCP-173",
        "source": SimpleNamespace(wiki_text=source),
    }
    values.update(extra)
    return SimpleNamespace(**values)


class PageToRawHtmlTest(unittest.TestCase):
    def test_default_page_to_raw_keeps_html_empty(self):
        page = make_page(html='<div id="page-content"><p>alpha</p></div>')
        self.assertEqual(MODULE.page_to_raw(page)["html"], "")
        self.assertIsNone(MODULE.page_to_raw(page)["html_capture_method"])
        self.assertEqual(MODULE.page_to_raw(page, capture_html=False)["html"], "")

    def test_capture_html_extracts_inner_page_content_from_fragment(self):
        page = make_page(
            html='<div id="page-content" class="wiki"><p>Hi &amp; bye</p>'
            "<div>nested</div><!--keep--></div>"
        )
        payload = MODULE.page_to_raw(page, capture_html=True)
        self.assertEqual(
            payload["html"],
            '<p>Hi &amp; bye</p><div>nested</div><!--keep-->',
        )
        self.assertEqual(payload["html_capture_method"], "single-page-get")

    def test_page_to_raw_records_xmlrpc_html_method_from_override(self):
        page = make_page(html="unused")
        payload = MODULE.page_to_raw(
            page,
            capture_html=True,
            html="<p>from xmlrpc</p>",
            html_capture_method="xmlrpc-zero-extra",
        )
        self.assertEqual(payload["html"], "<p>from xmlrpc</p>")
        self.assertEqual(payload["html_capture_method"], "xmlrpc-zero-extra")

    def test_capture_html_extracts_page_content_from_full_document(self):
        page = make_page(
            html="<!DOCTYPE html><html><head><title>x</title></head>"
            '<body><nav>top</nav><div id="page-content">'
            "<p>body &#169; text</p></div><footer>end</footer></body></html>"
        )
        self.assertEqual(
            MODULE.page_to_raw(page, capture_html=True)["html"],
            "<p>body &#169; text</p>",
        )

    def test_capture_html_bare_fragment_is_returned_unchanged(self):
        page = make_page(html="<p>plain fragment</p>")
        self.assertEqual(
            MODULE.page_to_raw(page, capture_html=True)["html"],
            "<p>plain fragment</p>",
        )

    def test_capture_html_calls_callable_html(self):
        page = make_page(
            html=lambda: '<div id="page-content"><p>called</p></div>'
        )
        self.assertEqual(
            MODULE.page_to_raw(page, capture_html=True)["html"], "<p>called</p>"
        )

    def test_capture_html_uses_soup_page_content(self):
        node = SimpleNamespace(decode_contents=lambda: "<p>from soup</p>")
        soup = SimpleNamespace(select_one=lambda selector: node if selector == "#page-content" else None)
        page = make_page(html=None, soup=soup)
        self.assertEqual(
            MODULE.page_to_raw(page, capture_html=True)["html"], "<p>from soup</p>"
        )

    def test_capture_html_uses_soup_attribute_when_html_is_absent(self):
        node = SimpleNamespace(decode_contents=lambda: "<p>soup attr</p>")
        soup = SimpleNamespace(select_one=lambda selector: node)
        page = make_page(soup=soup)
        self.assertEqual(
            MODULE.page_to_raw(page, capture_html=True)["html"], "<p>soup attr</p>"
        )

    def test_capture_html_accepts_soup_like_html_value(self):
        node = SimpleNamespace(decode_contents=lambda: "<p>direct soup</p>")
        soup = SimpleNamespace(select_one=lambda selector: node)
        page = make_page(html=soup)
        self.assertEqual(
            MODULE.page_to_raw(page, capture_html=True)["html"], "<p>direct soup</p>"
        )

    def test_capture_html_missing_html_attribute_fails_closed(self):
        page = make_page()
        with self.assertRaisesRegex(RuntimeError, "no rendered HTML"):
            MODULE.extract_page_content_html(page)
        with self.assertRaisesRegex(RuntimeError, "no rendered HTML"):
            MODULE.page_to_raw(page, capture_html=True)

    def test_capture_html_full_document_without_page_content_fails(self):
        page = make_page(html="<html><body><p>no wrapper</p></body></html>")
        with self.assertRaisesRegex(RuntimeError, "#page-content"):
            MODULE.page_to_raw(page, capture_html=True)
        soup = SimpleNamespace(select_one=lambda selector: None)
        page = make_page(soup=soup)
        with self.assertRaisesRegex(RuntimeError, "#page-content"):
            MODULE.page_to_raw(page, capture_html=True)


class PlanWatermarkedSlugsTest(unittest.TestCase):
    def test_none_watermark_returns_all_in_order(self):
        candidates = [
            ("a", "2026-01-03T00:00:00Z"),
            {"slug": "b", "updated_at": "2026-01-02T00:00:00Z"},
            ("c", "2026-01-01T00:00:00Z"),
        ]
        self.assertEqual(MODULE.plan_watermarked_slugs(candidates, None), ["a", "b", "c"])

    def test_early_stop_stops_consuming_after_strictly_older_entry(self):
        consumed = []

        def candidates():
            for index, (slug, updated_at) in enumerate(
                [
                    ("new", "2026-01-03T00:00:00Z"),
                    ("tie", "2026-01-02T00:00:00Z"),
                    ("old", "2026-01-01T00:00:00Z"),
                    ("never", "2025-12-31T00:00:00Z"),
                ]
            ):
                consumed.append(index)
                yield (slug, updated_at)

        result = MODULE.plan_watermarked_slugs(
            candidates(), "2026-01-02T00:00:00Z"
        )
        self.assertEqual(result, ["new", "tie"])
        self.assertEqual(len(consumed), 3)

    def test_exact_watermark_tie_is_included_across_offsets_and_naive_utc(self):
        candidates = [
            {"slug": "offset-tie", "updated_at": "2026-01-01T19:00:00-05:00"},
            ("naive-tie", "2026-01-02T00:00:00"),
            ("newer", datetime(2026, 1, 2, 0, 0, 1, tzinfo=timezone.utc)),
            ("older", "2026-01-01T23:59:59Z"),
            ("not-consumed", "2026-01-01T00:00:00Z"),
        ]
        result = MODULE.plan_watermarked_slugs(
            candidates, "2026-01-02T01:00:00+01:00"
        )
        self.assertEqual(result, ["offset-tie", "naive-tie", "newer"])

    def test_invalid_watermark_and_candidate_timestamps_raise(self):
        with self.assertRaisesRegex(ValueError, "invalid watermark timestamp"):
            MODULE.plan_watermarked_slugs([], "not-a-date")
        with self.assertRaisesRegex(ValueError, "invalid watermark timestamp"):
            MODULE.plan_watermarked_slugs([], 12345)
        with self.assertRaisesRegex(ValueError, "invalid candidate alpha"):
            MODULE.plan_watermarked_slugs(
                [("alpha", "yesterday")], "2026-01-01T00:00:00Z"
            )
        with self.assertRaisesRegex(ValueError, "slug and updated_at"):
            MODULE.plan_watermarked_slugs(
                [{"slug": "alpha"}], "2026-01-01T00:00:00Z"
            )
        with self.assertRaisesRegex(ValueError, "pair or mapping"):
            MODULE.plan_watermarked_slugs(["alpha"], None)


class DiffSlugInventoryTest(unittest.TestCase):
    def test_diff_classifies_and_sorts_with_duplicates(self):
        diff = MODULE.diff_slug_inventory(
            ["z", "b", "z", "shared", "a"],
            ["removed-b", "shared", "a", "removed-a", "removed-a"],
        )
        self.assertEqual(
            diff,
            {
                "added": ["b", "z"],
                "removed": ["removed-a", "removed-b"],
                "unchanged": ["a", "shared"],
            },
        )

    def test_diff_empty_and_identical_inventories(self):
        self.assertEqual(
            MODULE.diff_slug_inventory([], []),
            {"added": [], "removed": [], "unchanged": []},
        )
        self.assertEqual(
            MODULE.diff_slug_inventory(["b", "a"], ["a", "b", "a"]),
            {"added": [], "removed": [], "unchanged": ["a", "b"]},
        )

    def test_diff_rejects_plain_string_inventory(self):
        with self.assertRaises(TypeError):
            MODULE.diff_slug_inventory("alpha", ["alpha"])
        with self.assertRaises(TypeError):
            MODULE.diff_slug_inventory(["alpha"], "alpha")


def page_document_markup(slug="alpha", page_id=123, content="<p>alpha</p>", extra=""):
    return (
        "<!DOCTYPE html><html><head><script>"
        f"WIKIREQUEST.info.pageUnixName = {json.dumps(slug)};\n"
        f"WIKIREQUEST.info.pageId = {page_id};"
        f"</script>{extra}</head><body>"
        f'<div id="page-content">{content}</div>'
        "</body></html>"
    )


class FakeResponse:
    def __init__(self, status, body, headers=None):
        self.status = status
        self._body = body
        self.headers = headers or {}

    def read(self):
        return self._body

    def getcode(self):
        return self.status

    def __enter__(self):
        return self

    def __exit__(self, *args):
        return False


class FakeFetchPage:
    def __init__(self, slug, source="alpha", *, tracker=None, updated_at=None):
        self.fullname = slug
        self.title = slug.upper()
        self.created_at = datetime(2025, 1, 1, tzinfo=timezone.utc)
        self.updated_at = updated_at or "2026-01-01T00:00:00Z"
        self.tags = ["tag"]
        self.rating = 5
        self.revisions_count = 2
        self.parent_fullname = None
        self.children_count = 0
        self.comments_count = 0
        self.commented_at = None
        self.commented_by = None
        self._id = None
        self._source_text = source
        self._tracker = tracker if tracker is not None else {}

    @property
    def id(self):
        return self._id

    @id.setter
    def id(self, value):
        self._id = value

    @property
    def source(self):
        self._tracker.setdefault("source_accesses", []).append(self.fullname)
        if self._id is None:
            self._tracker.setdefault("identity_requests", []).append(self.fullname)
        return SimpleNamespace(wiki_text=self._source_text)


class FetchCapturesOfflineTest(unittest.TestCase):
    def install_fake_wikidot(self, pages, iter_candidates=None, tracker=None):
        requests = []
        tracker = tracker if tracker is not None else {}

        class FakePages:
            def iter_search(self, **kwargs):
                tracker.setdefault("iter_search_kwargs", []).append(kwargs)
                for candidate in iter_candidates or ():
                    tracker.setdefault("iter_yields", []).append(candidate.fullname)
                    yield candidate

            def search(self, **kwargs):
                tracker["eager_search_calls"] = tracker.get("eager_search_calls", 0) + 1
                raise AssertionError("site.pages.search must not be called eagerly")

        class FakePageCollection:
            def get(self, slug, raise_when_not_found=True):
                tracker.setdefault("metadata_gets", []).append(slug)
                if slug not in pages:
                    if raise_when_not_found:
                        raise LookupError(slug)
                    return None
                return pages[slug]

        class FakeSite:
            def __init__(self):
                self.page = FakePageCollection()
                self.pages = FakePages()

        class FakeSiteCollection:
            def get(self, site_name):
                return FakeSite()

        class FakeClient:
            def __init__(self, **kwargs):
                requests.append(kwargs)
                self.site = FakeSiteCollection()

        wikidot = ModuleType("wikidot")
        wikidot.Client = FakeClient
        connector = ModuleType("wikidot.connector")
        ajax = ModuleType("wikidot.connector.ajax")
        ajax.AjaxModuleConnectorConfig = SimpleNamespace
        patches = mock.patch.dict(
            sys.modules,
            {
                "wikidot": wikidot,
                "wikidot.connector": connector,
                "wikidot.connector.ajax": ajax,
            },
        )
        return patches, requests, tracker

    def document_fetcher(self, documents, tracker, page_ids=None):
        page_ids = page_ids or {}

        def fetch(site_name, slug):
            tracker.setdefault("document_gets", []).append((site_name, slug))
            value = documents.get(slug, f"<p>rendered {slug}</p>")
            if isinstance(value, Exception):
                raise value
            if isinstance(value, MODULE.FetchedPageDocument):
                return value
            return MODULE.FetchedPageDocument(
                fullname=slug,
                page_id=page_ids.get(slug, 9000 + len(tracker["document_gets"])),
                html=value,
            )

        return fetch

    def test_fetch_captures_default_captures_html_and_records_method(self):
        tracker = {}
        pages = {
            "alpha": FakeFetchPage("alpha", "source alpha", tracker=tracker),
            "beta": FakeFetchPage("beta", "source beta", tracker=tracker),
        }
        patches, requests, tracker = self.install_fake_wikidot(pages, tracker=tracker)
        with tempfile.TemporaryDirectory() as root, patches, mock.patch.object(
            MODULE.sys, "path", list(sys.path)
        ), mock.patch.dict(
            MODULE.os.environ,
            {"WIKIDOT_USERNAME": "", "WIKIDOT_PASSWORD": ""},
        ):
            checkout = Path(root)
            (checkout / "src" / "wikidot").mkdir(parents=True)
            captures = MODULE.fetch_captures(
                "scp-wiki",
                ["alpha", "beta"],
                checkout,
                page_document_fetcher=self.document_fetcher(
                    {"alpha": "<p>rendered</p>"}, tracker
                ),
            )
        self.assertEqual(
            [item["payload"]["html"] for item in captures],
            ["<p>rendered</p>", "<p>rendered beta</p>"],
        )
        self.assertEqual(
            [item["payload"]["html_capture_method"] for item in captures],
            ["single-page-get", "single-page-get"],
        )
        self.assertEqual(captures[0]["payload"]["content"], "source alpha")
        self.assertEqual(len(requests), 1)
        self.assertNotIn("username", requests[0])

    def test_fetch_captures_uses_one_full_page_get_per_page_and_primes_id(self):
        tracker = {}
        slugs = ["alpha", "beta", "gamma"]
        pages = {
            slug: FakeFetchPage(slug, f"source {slug}", tracker=tracker)
            for slug in slugs
        }
        patches, _, tracker = self.install_fake_wikidot(pages, tracker=tracker)
        with tempfile.TemporaryDirectory() as root, patches, mock.patch.object(
            MODULE.sys, "path", list(sys.path)
        ):
            checkout = Path(root)
            (checkout / "src" / "wikidot").mkdir(parents=True)
            captures = MODULE.fetch_captures(
                "scp-wiki",
                slugs,
                checkout,
                page_document_fetcher=self.document_fetcher(
                    {}, tracker, {"alpha": 11, "beta": 22, "gamma": 33}
                ),
            )
        self.assertEqual(len(captures), 3)
        self.assertEqual(
            tracker["document_gets"],
            [("scp-wiki", slug) for slug in slugs],
        )
        self.assertEqual(tracker.get("identity_requests", []), [])
        self.assertEqual(tracker.get("source_accesses"), slugs)
        self.assertEqual(tracker.get("metadata_gets"), slugs)
        self.assertEqual([pages[slug].id for slug in slugs], [11, 22, 33])
        self.assertEqual(tracker.get("eager_search_calls", 0), 0)

    def test_fetch_captures_legacy_no_capture_html_keeps_empty_html(self):
        tracker = {}
        pages = {"alpha": FakeFetchPage("alpha", "ok", tracker=tracker)}
        patches, _, tracker = self.install_fake_wikidot(pages, tracker=tracker)
        with tempfile.TemporaryDirectory() as root, patches, mock.patch.object(
            MODULE.sys, "path", list(sys.path)
        ):
            checkout = Path(root)
            (checkout / "src" / "wikidot").mkdir(parents=True)
            captures = MODULE.fetch_captures(
                "scp-wiki",
                ["alpha"],
                checkout,
                capture_html=False,
                page_document_fetcher=self.document_fetcher({}, tracker),
            )
        self.assertEqual(captures[0]["payload"]["html"], "")
        self.assertIsNone(captures[0]["payload"]["html_capture_method"])
        self.assertEqual(len(tracker["document_gets"]), 1)

    def test_fetch_captures_fails_closed_on_missing_page_or_html(self):
        tracker = {}
        pages = {"alpha": FakeFetchPage("alpha", "ok", tracker=tracker)}
        patches, _, tracker = self.install_fake_wikidot(pages, tracker=tracker)
        with tempfile.TemporaryDirectory() as root, patches, mock.patch.object(
            MODULE.sys, "path", list(sys.path)
        ), mock.patch.dict(
            MODULE.os.environ,
            {"WIKIDOT_USERNAME": "", "WIKIDOT_PASSWORD": ""},
        ):
            checkout = Path(root)
            (checkout / "src" / "wikidot").mkdir(parents=True)
            with self.assertRaisesRegex(
                RuntimeError, "missing \\(page does not exist\\)"
            ):
                MODULE.fetch_captures(
                    "scp-wiki",
                    ["alpha", "missing"],
                    checkout,
                    page_document_fetcher=self.document_fetcher({}, tracker),
                )
            with self.assertRaisesRegex(RuntimeError, "alpha.*no rendered HTML"):
                MODULE.fetch_captures(
                    "scp-wiki",
                    ["alpha"],
                    checkout,
                    capture_html=True,
                    page_document_fetcher=self.document_fetcher(
                        {"alpha": RuntimeError("no rendered HTML")}, tracker
                    ),
                )

    def test_fetch_captures_rejects_page_document_identity_mismatch(self):
        tracker = {}
        pages = {"alpha": FakeFetchPage("alpha", "ok", tracker=tracker)}
        patches, _, tracker = self.install_fake_wikidot(pages, tracker=tracker)
        with tempfile.TemporaryDirectory() as root, patches, mock.patch.object(
            MODULE.sys, "path", list(sys.path)
        ):
            checkout = Path(root)
            (checkout / "src" / "wikidot").mkdir(parents=True)
            with self.assertRaisesRegex(RuntimeError, "identity mismatch"):
                MODULE.fetch_captures(
                    "scp-wiki",
                    ["alpha"],
                    checkout,
                    page_document_fetcher=self.document_fetcher(
                        {
                            "alpha": MODULE.FetchedPageDocument(
                                fullname="beta", page_id=5, html="<p>x</p>"
                            )
                        },
                        tracker,
                    ),
                )

    def test_fetch_page_document_retries_429_and_503_with_retry_after_seconds(self):
        sleeps = []
        attempts = []
        responses = [
            HTTPError(
                "https://scp-wiki.wikidot.com/alpha",
                429,
                "rate limited",
                {"Retry-After": "7"},
                None,
            ),
            HTTPError(
                "https://scp-wiki.wikidot.com/alpha",
                503,
                "busy",
                {"Retry-After": "3"},
                None,
            ),
            FakeResponse(200, page_document_markup("alpha", 123).encode("utf-8")),
        ]

        def opener(request, timeout=0):
            attempts.append(request.full_url)
            item = responses.pop(0)
            if isinstance(item, Exception):
                raise item
            return item

        document = MODULE.fetch_page_document(
            "scp-wiki", "alpha", opener=opener, sleep=sleeps.append
        )
        self.assertEqual(document.fullname, "alpha")
        self.assertEqual(document.page_id, 123)
        self.assertEqual(document.html, "<p>alpha</p>")
        self.assertEqual(sleeps, [7.0, 3.0])
        self.assertEqual(len(attempts), 3)

    def test_fetch_page_document_retries_with_http_date_retry_after(self):
        sleep_calls = []
        attempts = []
        now = datetime(2027, 1, 1, 0, 0, 0, tzinfo=timezone.utc)
        responses = [
            HTTPError(
                "https://scp-wiki.wikidot.com/alpha",
                503,
                "busy",
                {"Retry-After": "Fri, 01 Jan 2027 00:00:12 GMT"},
                None,
            ),
            FakeResponse(200, page_document_markup("alpha", 124).encode("utf-8")),
        ]

        def opener(request, timeout=0):
            attempts.append(request.full_url)
            item = responses.pop(0)
            if isinstance(item, Exception):
                raise item
            return item

        document = MODULE.fetch_page_document(
            "scp-wiki",
            "alpha",
            opener=opener,
            sleep=sleep_calls.append,
            now=lambda: now,
        )
        self.assertEqual(document.page_id, 124)
        self.assertEqual(sleep_calls, [12.0])
        self.assertEqual(len(attempts), 2)

    def test_fetch_page_document_exhausts_bounded_retries(self):
        sleeps = []
        attempts = []

        def opener(request, timeout=0):
            attempts.append(request.full_url)
            raise HTTPError(
                "https://scp-wiki.wikidot.com/alpha",
                429,
                "rate limited",
                {"Retry-After": "2"},
                None,
            )

        with self.assertRaisesRegex(RuntimeError, "HTTP 429"):
            MODULE.fetch_page_document(
                "scp-wiki",
                "alpha",
                opener=opener,
                sleep=sleeps.append,
                max_attempts=3,
            )
        self.assertEqual(len(attempts), 3)
        self.assertEqual(sleeps, [2.0, 2.0])

    def test_fetch_page_document_backoff_without_retry_after(self):
        sleeps = []
        attempts = []

        def opener(request, timeout=0):
            attempts.append(request.full_url)
            return FakeResponse(503, b"busy", {})

        with self.assertRaisesRegex(RuntimeError, "HTTP 503"):
            MODULE.fetch_page_document(
                "scp-wiki",
                "alpha",
                opener=opener,
                sleep=sleeps.append,
                max_attempts=4,
            )
        self.assertEqual(len(attempts), 4)
        self.assertEqual(sleeps, [1.0, 2.0, 4.0])

    def test_fetch_page_document_fails_fast_on_non_retry_status(self):
        sleeps = []
        attempts = []

        def opener(request, timeout=0):
            attempts.append(request.full_url)
            raise HTTPError(
                "https://scp-wiki.wikidot.com/alpha", 404, "missing", {}, None
            )

        with self.assertRaisesRegex(RuntimeError, "HTTP 404"):
            MODULE.fetch_page_document(
                "scp-wiki", "alpha", opener=opener, sleep=sleeps.append
            )
        self.assertEqual(len(attempts), 1)
        self.assertEqual(sleeps, [])

    def test_parse_page_document_validates_identity_and_html(self):
        document = MODULE.parse_page_document(page_document_markup("alpha", 55), "alpha")
        self.assertEqual(document.fullname, "alpha")
        self.assertEqual(document.page_id, 55)
        self.assertEqual(document.html, "<p>alpha</p>")
        with self.assertRaisesRegex(RuntimeError, "pageId"):
            MODULE.parse_page_document("<html><body></body></html>", "alpha")
        with self.assertRaisesRegex(RuntimeError, "malformed WIKIREQUEST.info.pageId"):
            MODULE.parse_page_document(
                '<script>WIKIREQUEST.info.pageUnixName = "alpha";'
                "WIKIREQUEST.info.pageId = nope;</script>",
                "alpha",
            )
        with self.assertRaisesRegex(RuntimeError, "pageUnixName"):
            MODULE.parse_page_document(
                "<script>WIKIREQUEST.info.pageId = 7;</script>", "alpha"
            )
        with self.assertRaisesRegex(RuntimeError, "identity mismatch"):
            MODULE.parse_page_document(
                page_document_markup("beta", 7), "alpha"
            )
        with self.assertRaisesRegex(RuntimeError, "#page-content"):
            MODULE.parse_page_document(
                '<script>WIKIREQUEST.info.pageUnixName = "alpha";'
                "WIKIREQUEST.info.pageId = 7;</script><html><body></body></html>",
                "alpha",
            )
        with self.assertRaisesRegex(RuntimeError, "empty"):
            MODULE.parse_page_document(
                page_document_markup("alpha", 7, content=" \n\t "), "alpha"
            )

    def test_since_uses_lazy_iter_search_and_stops_early(self):
        tracker = {}
        candidates = [
            FakeFetchPage("new", tracker=tracker, updated_at="2026-01-03T00:00:00Z"),
            FakeFetchPage("tie", tracker=tracker, updated_at="2026-01-02T00:00:00Z"),
            FakeFetchPage("old", tracker=tracker, updated_at="2026-01-01T00:00:00Z"),
            FakeFetchPage("never", tracker=tracker, updated_at="2025-12-31T00:00:00Z"),
        ]
        pages = {page.fullname: page for page in candidates}
        patches, _, tracker = self.install_fake_wikidot(
            pages, iter_candidates=candidates, tracker=tracker
        )
        with tempfile.TemporaryDirectory() as root, patches, mock.patch.object(
            MODULE.sys, "path", list(sys.path)
        ):
            checkout = Path(root)
            (checkout / "src" / "wikidot").mkdir(parents=True)
            captures = MODULE.fetch_captures(
                "scp-wiki",
                [],
                checkout,
                since="2026-01-02T00:00:00Z",
                page_document_fetcher=self.document_fetcher({}, tracker),
            )
        self.assertEqual([item["fullname"] for item in captures], ["new", "tie"])
        self.assertEqual(
            tracker.get("iter_search_kwargs"),
            [{"order": "updated_at desc", "perPage": 250}],
        )
        self.assertEqual(tracker.get("iter_yields"), ["new", "tie", "old"])
        self.assertEqual(tracker.get("eager_search_calls", 0), 0)

    def test_since_refuses_when_lazy_iter_search_is_unavailable(self):
        tracker = {}
        pages = {"alpha": FakeFetchPage("alpha", tracker=tracker)}
        patches, _, tracker = self.install_fake_wikidot(pages, tracker=tracker)
        with tempfile.TemporaryDirectory() as root, patches, mock.patch.object(
            MODULE.sys, "path", list(sys.path)
        ):
            checkout = Path(root)
            (checkout / "src" / "wikidot").mkdir(parents=True)
            real_site_get = MODULE.fetch_captures

            def run_without_iter_search():
                import wikidot

                original = wikidot.Client

                class NoIterSite:
                    page = SimpleNamespace(
                        get=lambda slug, raise_when_not_found=False: pages.get(slug)
                    )
                    pages = SimpleNamespace(
                        search=lambda **kwargs: (_ for _ in ()).throw(
                            AssertionError("eager search")
                        )
                    )

                class NoIterClient(original):
                    def __init__(self, **kwargs):
                        super().__init__(**kwargs)
                        self.site = SimpleNamespace(get=lambda name: NoIterSite())

                wikidot.Client = NoIterClient
                try:
                    MODULE.fetch_captures(
                        "scp-wiki",
                        [],
                        checkout,
                        since="2026-01-01T00:00:00Z",
                        page_document_fetcher=self.document_fetcher({}, tracker),
                    )
                finally:
                    wikidot.Client = original

            with self.assertRaisesRegex(RuntimeError, "iter_search is unavailable"):
                run_without_iter_search()
            self.assertEqual(tracker.get("eager_search_calls", 0), 0)
            self.assertIs(MODULE.fetch_captures, real_site_get)

    def test_fetch_captures_sends_credentials_when_configured(self):
        tracker = {}
        pages = {"alpha": FakeFetchPage("alpha", "ok", tracker=tracker)}
        patches, requests, tracker = self.install_fake_wikidot(pages, tracker=tracker)
        with tempfile.TemporaryDirectory() as root, patches, mock.patch.object(
            MODULE.sys, "path", list(sys.path)
        ), mock.patch.dict(
            MODULE.os.environ,
            {"WIKIDOT_USERNAME": "member", "WIKIDOT_PASSWORD": "secret"},
        ):
            checkout = Path(root)
            (checkout / "src" / "wikidot").mkdir(parents=True)
            MODULE.fetch_captures(
                "scp-wiki",
                ["alpha"],
                checkout,
                page_document_fetcher=self.document_fetcher({}, tracker),
            )
            self.assertEqual(requests[0]["username"], "member")
            self.assertEqual(requests[0]["password"], "secret")


class CliTest(unittest.TestCase):
    def setUp(self):
        self._temp = tempfile.TemporaryDirectory()
        self.root = Path(self._temp.name)
        self.checkout = self.root / "wikidot.py"
        (self.checkout / "src" / "wikidot").mkdir(parents=True)
        self.lease_file = self.root / "lease.json"
        self.watermark_file = self.root / "watermark.json"
        self.output_dir = self.root / "out"

    def tearDown(self):
        self._temp.cleanup()

    def base_args(self):
        return [
            "--site",
            "scp-wiki",
            "--output-dir",
            str(self.output_dir),
            "--wikidot-py-checkout",
            str(self.checkout),
            "--lease-file",
            str(self.lease_file),
            "--watermark-file",
            str(self.watermark_file),
        ]

    def test_parser_defaults_and_capture_html_flag(self):
        default = MODULE.build_parser().parse_args(
            ["--site", "scp-wiki", "--slug", "alpha", "--output-dir", "/tmp/out"]
        )
        self.assertTrue(default.capture_html)
        enabled = MODULE.build_parser().parse_args(
            [
                "--site",
                "scp-wiki",
                "--slug",
                "alpha",
                "--output-dir",
                "/tmp/out",
                "--capture-html",
            ]
        )
        self.assertTrue(enabled.capture_html)
        disabled = MODULE.build_parser().parse_args(
            [
                "--site",
                "scp-wiki",
                "--slug",
                "alpha",
                "--output-dir",
                "/tmp/out",
                "--no-capture-html",
            ]
        )
        self.assertFalse(disabled.capture_html)
        since = MODULE.build_parser().parse_args(
            [
                "--site",
                "scp-wiki",
                "--since",
                "2026-01-01T00:00:00Z",
                "--output-dir",
                "/tmp/out",
            ]
        )
        self.assertEqual(since.slug, [])
        self.assertEqual(since.since, "2026-01-01T00:00:00Z")

    def test_main_wires_capture_html_and_writes_outputs_offline(self):
        expected = [
            {
                "fullname": "alpha",
                "transport": MODULE.TRANSPORT,
                "received_at": "2026-01-01T00:00:00+00:00",
                "payload": {"html": "<p>alpha</p>"},
                "meta_payload": None,
            }
        ]
        with mock.patch.object(
            MODULE, "fetch_captures", return_value=expected
        ) as fetch:
            code = MODULE.main(
                self.base_args()
                + ["--slug", "alpha", "--capture-html"]
            )
        self.assertEqual(code, 0)
        self.assertEqual(fetch.call_args.args[0:2], ("scp-wiki", ["alpha"]))
        self.assertIs(fetch.call_args.kwargs["capture_html"], True)
        records = [
            json.loads(line)
            for line in (self.output_dir / "captures.jsonl").read_text().splitlines()
        ]
        self.assertEqual(records, expected)
        summary = json.loads(
            (self.output_dir / "capture-summary.json").read_text()
        )
        self.assertEqual(summary["captured"], ["alpha"])

        default_output = self.root / "out-default"
        with mock.patch.object(
            MODULE, "fetch_captures", return_value=[]
        ) as fetch:
            code = MODULE.main(
                [
                    "--site",
                    "scp-wiki",
                    "--slug",
                    "alpha",
                    "--output-dir",
                    str(default_output),
                    "--wikidot-py-checkout",
                    str(self.checkout),
                    "--lease-file",
                    str(self.lease_file),
                    "--watermark-file",
                    str(self.watermark_file),
                ]
            )
        self.assertEqual(code, 0)
        self.assertIs(fetch.call_args.kwargs["capture_html"], True)

    def test_main_fail_closed_writes_nothing_on_fetch_error(self):
        with mock.patch.object(
            MODULE,
            "fetch_captures",
            side_effect=RuntimeError("capture failed for alpha"),
        ):
            code = MODULE.main(
                self.base_args() + ["--slug", "alpha"]
            )
        self.assertEqual(code, 2)
        self.assertFalse(self.output_dir.exists())

    def test_main_since_without_slug_and_local_inventory_diff(self):
        local_file = self.root / "local-slugs.txt"
        local_file.write_text("alpha\nremoved\n", encoding="utf-8")
        expected = [
            {"fullname": "alpha", "payload": {"html": ""}},
            {"fullname": "added", "payload": {"html": ""}},
        ]
        with mock.patch.object(MODULE, "fetch_captures", return_value=expected) as fetch:
            code = MODULE.main(
                self.base_args()
                + [
                    "--since",
                    "2026-01-01T00:00:00Z",
                    "--diff-local-slugs-file",
                    str(local_file),
                ]
            )
        self.assertEqual(code, 0)
        self.assertEqual(fetch.call_args.args[1], [])
        self.assertEqual(fetch.call_args.kwargs["since"], "2026-01-01T00:00:00Z")
        summary = json.loads((self.output_dir / "capture-summary.json").read_text())
        self.assertEqual(summary["slug_inventory_diff"]["added"], ["added"])
        self.assertEqual(summary["slug_inventory_diff"]["removed"], ["removed"])
        self.assertEqual(summary["slug_inventory_diff"]["unchanged"], ["alpha"])

    def test_main_rejects_missing_slug_and_invalid_since(self):
        self.assertEqual(MODULE.main(self.base_args()), 2)
        self.assertEqual(
            MODULE.main(self.base_args() + ["--since", "invalid"]),
            2,
        )

    def test_main_refuses_live_capture_when_owner_lease_is_active(self):
        self.lease_file.write_text(
            json.dumps(
                {
                    "status": "running",
                    "owner": "delta_ingest.py",
                    "run_id": "run-123",
                    "pid": os.getpid(),
                    "expires_at": (
                        datetime.now(timezone.utc) + timedelta(hours=1)
                    ).isoformat(),
                }
            ),
            encoding="utf-8",
        )
        with mock.patch.object(MODULE, "fetch_captures") as fetch:
            with mock.patch.object(MODULE.sys, "stderr", io.StringIO()) as stderr:
                code = MODULE.main(self.base_args() + ["--slug", "alpha"])
        self.assertEqual(code, 2)
        self.assertFalse(fetch.called)
        self.assertIn("acquisition lease is active", stderr.getvalue())
        self.assertIn("run-123", stderr.getvalue())
        self.assertFalse(self.output_dir.exists())

    def test_acquisition_lease_status_handles_active_expired_released_and_marker(self):
        now = datetime(2027, 1, 1, tzinfo=timezone.utc)
        missing = self.root / "missing-lease.json"
        self.assertEqual(MODULE.acquisition_lease_status(missing, now=now)[0], False)
        active = self.root / "active.json"
        active.write_text(
            json.dumps(
                {
                    "status": "running",
                    "pid": os.getpid(),
                    "expires_at": (now + timedelta(minutes=5)).isoformat(),
                }
            ),
            encoding="utf-8",
        )
        self.assertEqual(MODULE.acquisition_lease_status(active, now=now)[0], True)
        expired = self.root / "expired.json"
        expired.write_text(
            json.dumps({"status": "running", "expires_at": (now - timedelta(seconds=1)).isoformat()}),
            encoding="utf-8",
        )
        self.assertEqual(MODULE.acquisition_lease_status(expired, now=now)[0], False)
        released = self.root / "released.json"
        released.write_text(json.dumps({"status": "completed"}), encoding="utf-8")
        self.assertEqual(MODULE.acquisition_lease_status(released, now=now)[0], False)
        marker = self.root / "marker"
        marker.write_text("", encoding="utf-8")
        self.assertEqual(MODULE.acquisition_lease_status(marker, now=now)[0], True)
        malformed = self.root / "malformed.json"
        malformed.write_text("{not-json", encoding="utf-8")
        self.assertEqual(MODULE.acquisition_lease_status(malformed, now=now)[0], True)

    def test_main_auto_loads_and_updates_persisted_watermark(self):
        self.watermark_file.write_text(
            json.dumps(
                {
                    "schema_version": 1,
                    "sites": {
                        "scp-wiki": {"watermark": "2026-03-01T00:00:00Z"},
                    },
                }
            ),
            encoding="utf-8",
        )
        captures = [
            {
                "fullname": "alpha",
                "transport": MODULE.TRANSPORT,
                "received_at": "2026-03-05T00:00:00+00:00",
                "payload": {
                    "fullname": "alpha",
                    "updated_at": "2026-03-05T00:00:00Z",
                    "html": "<p>alpha</p>",
                    "html_capture_method": "single-page-get",
                },
                "meta_payload": None,
            }
        ]
        with mock.patch.object(MODULE, "fetch_captures", return_value=captures) as fetch:
            code = MODULE.main(self.base_args())
        self.assertEqual(code, 0)
        self.assertEqual(fetch.call_args.args[1], [])
        self.assertEqual(fetch.call_args.kwargs["since"], "2026-03-01T00:00:00Z")
        persisted = json.loads(self.watermark_file.read_text(encoding="utf-8"))
        self.assertEqual(
            persisted["sites"]["scp-wiki"]["watermark"],
            "2026-03-05T00:00:00Z",
        )

    def test_main_owner_ledger_consumes_run_ledger_without_live_crawl(self):
        branch_root = self.root / "en"
        object_dir = branch_root / "_objects" / "sha256" / "ab"
        object_dir.mkdir(parents=True)
        payload = {
            "fullname": "alpha",
            "title": "Alpha",
            "created_at": "2026-01-01T00:00:00+00:00",
            "updated_at": "2026-02-01T00:00:00+00:00",
            "content": "source alpha",
            "html": "<p>alpha</p>",
            "html_capture_method": "xmlrpc-zero-extra",
        }
        object_path = object_dir / "digest.json"
        object_path.write_text(json.dumps(payload), encoding="utf-8")
        run_dir = branch_root / "_runs" / "run-1"
        run_dir.mkdir(parents=True)
        (run_dir / "responses.ndjson").write_text(
            "\n".join(
                [
                    json.dumps(
                        {
                            "method": "pages.get_meta",
                            "payload_object": "_objects/sha256/ab/digest.json",
                            "received_at": "2026-02-01T00:00:00Z",
                        }
                    ),
                    json.dumps(
                        {
                            "method": "pages.get_one",
                            "payload_object": "_objects/sha256/ab/digest.json",
                            "received_at": "2026-02-01T00:00:05Z",
                        }
                    ),
                ]
            )
            + "\n",
            encoding="utf-8",
        )
        self.lease_file.write_text(
            json.dumps({"status": "running", "pid": os.getpid()}),
            encoding="utf-8",
        )
        with mock.patch.object(
            MODULE,
            "fetch_captures",
            side_effect=AssertionError("owner ledger must not crawl"),
        ):
            code = MODULE.main(
                self.base_args()
                + [
                    "--from-owner-ledger",
                    str(branch_root),
                    "--slug",
                    "alpha",
                ]
            )
        self.assertEqual(code, 0)
        records = [
            json.loads(line)
            for line in (self.output_dir / "captures.jsonl").read_text().splitlines()
        ]
        self.assertEqual(len(records), 1)
        self.assertEqual(records[0]["fullname"], "alpha")
        self.assertEqual(records[0]["payload"], payload)
        self.assertEqual(records[0]["payload"]["html_capture_method"], "xmlrpc-zero-extra")
        self.assertEqual(records[0]["received_at"], "2026-02-01T00:00:05Z")
        self.assertFalse(self.watermark_file.exists())

    def test_owner_ledger_rejects_missing_requested_slug_and_supports_captures_file(self):
        ledger_dir = self.root / "ledger"
        ledger_dir.mkdir()
        payload = {
            "fullname": "alpha",
            "updated_at": "2026-02-01T00:00:00+00:00",
            "content": "source",
            "html": "<p>source</p>",
            "html_capture_method": "single-page-get",
        }
        (ledger_dir / "captures.jsonl").write_text(
            json.dumps(
                {
                    "fullname": "alpha",
                    "transport": "xmlrpc",
                    "received_at": "2026-02-01T00:00:00Z",
                    "payload": payload,
                    "meta_payload": None,
                }
            )
            + "\n",
            encoding="utf-8",
        )
        loaded = MODULE.load_owner_ledger_captures(ledger_dir)
        self.assertEqual(len(loaded), 1)
        self.assertEqual(loaded[0]["fullname"], "alpha")
        self.assertEqual(loaded[0]["transport"], "xmlrpc")
        with self.assertRaisesRegex(RuntimeError, "missing requested slugs: missing"):
            MODULE.load_owner_ledger_captures(ledger_dir, slugs=["missing"])
        filtered = MODULE.load_owner_ledger_captures(
            ledger_dir, since="2026-02-02T00:00:00Z"
        )
        self.assertEqual(filtered, [])
        selected = MODULE.load_owner_ledger_captures(
            ledger_dir, since="2026-02-01T00:00:00Z"
        )
        self.assertEqual([item["fullname"] for item in selected], ["alpha"])


if __name__ == "__main__":
    unittest.main()
