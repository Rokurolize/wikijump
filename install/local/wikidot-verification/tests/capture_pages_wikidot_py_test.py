import fcntl
import hashlib
import importlib.util
import io
import json
import os
import sqlite3
import subprocess
import sys
import tempfile
import unittest
from datetime import datetime, timedelta, timezone
from pathlib import Path
from types import ModuleType, SimpleNamespace
from typing import Any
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
    watermark = "2026-01-02T00:00:00Z"

    def test_none_watermark_returns_all_in_order(self):
        candidates = [
            ("a", "2026-01-03T00:00:00Z"),
            {"slug": "b", "updated_at": "2026-01-02T00:00:00Z"},
            ("c", "2026-01-01T00:00:00Z"),
        ]
        self.assertEqual(MODULE.plan_watermarked_slugs(candidates, None), ["a", "b", "c"])

    def test_skew_margin_includes_inclusive_tie_and_orders_batches(self):
        batches = [
            [
                ("new", "2026-01-03T00:00:00Z"),
                ("tie", "2026-01-02T00:00:00Z"),
            ],
            [
                ("margin-tie", "2026-01-01T23:00:00Z"),
                ("older", "2026-01-01T22:59:59Z"),
            ],
        ]
        result = MODULE.plan_watermarked_slugs(batches, self.watermark)
        self.assertEqual(result, ["new", "tie", "margin-tie"])

    def test_two_old_batches_stop_consuming_later_candidates(self):
        consumed = []

        def batches():
            for batch in [
                [
                    ("new", "2026-01-03T00:00:00Z"),
                    ("tie", "2026-01-02T00:00:00Z"),
                ],
                [
                    ("recent", "2026-01-01T23:30:00Z"),
                    ("margin", "2026-01-01T23:00:00Z"),
                ],
                [
                    ("old-1", "2026-01-01T22:00:00Z"),
                    ("old-2", "2026-01-01T21:00:00Z"),
                ],
                [
                    ("old-3", "2026-01-01T20:00:00Z"),
                    ("old-4", "2026-01-01T19:00:00Z"),
                ],
                [
                    ("never-1", "2026-01-01T18:00:00Z"),
                    ("never-2", "2026-01-01T17:00:00Z"),
                ],
            ]:
                consumed.append(batch[0][0])
                yield batch

        result = MODULE.plan_watermarked_slugs(batches(), self.watermark)
        self.assertEqual(result, ["new", "tie", "recent", "margin"])
        self.assertEqual(
            consumed, ["new", "recent", "old-1", "old-3"]
        )

    def test_exact_watermark_tie_is_included_across_offsets_and_naive_utc(self):
        batches = [
            [
                ("newer", datetime(2026, 1, 2, 0, 0, 1, tzinfo=timezone.utc)),
                {"slug": "offset-tie", "updated_at": "2026-01-01T19:00:00-05:00"},
            ],
            [
                ("naive-tie", "2026-01-02T00:00:00"),
                ("older", "2026-01-01T22:00:00Z"),
            ],
            [
                ("not-consumed", "2026-01-01T00:00:00Z"),
                ("also-not", "2026-01-01T00:00:00Z"),
            ],
        ]
        result = MODULE.plan_watermarked_slugs(
            batches, "2026-01-02T01:00:00+01:00"
        )
        self.assertEqual(result, ["newer", "offset-tie", "naive-tie"])

    def test_ordering_probe_first_page_older_than_watermark_forces_full_scan(self):
        batches = [
            [
                ("late", "2026-01-01T12:00:00Z"),
                ("earlier", "2026-01-01T11:00:00Z"),
            ],
            [
                ("older", "2026-01-01T10:00:00Z"),
                ("oldest", "2026-01-01T09:00:00Z"),
            ],
        ]
        self.assertEqual(
            MODULE.plan_watermarked_slugs(batches, self.watermark),
            ["late", "earlier", "older", "oldest"],
        )

    def test_ordering_probe_out_of_order_batches_forces_full_scan(self):
        batches = [
            [
                ("new", "2026-01-03T00:00:00Z"),
                ("older", "2026-01-02T12:00:00Z"),
            ],
            [
                ("out-of-order", "2026-01-02T18:00:00Z"),
                ("old", "2026-01-01T00:00:00Z"),
            ],
        ]
        self.assertEqual(
            MODULE.plan_watermarked_slugs(batches, self.watermark),
            ["new", "older", "out-of-order", "old"],
        )

    def test_missing_or_malformed_updated_at_fails_safe_to_full_scan(self):
        missing = [
            [
                ("new", "2026-01-03T00:00:00Z"),
                {"slug": "missing"},
            ],
            [
                ("old", "2026-01-01T00:00:00Z"),
                ("older", "2025-12-31T00:00:00Z"),
            ],
        ]
        self.assertEqual(
            MODULE.plan_watermarked_slugs(missing, self.watermark),
            ["new", "missing", "old", "older"],
        )
        malformed = [
            [
                ("new", "yesterday"),
                ("tie", "2026-01-02T00:00:00Z"),
            ],
            [
                ("old", "2026-01-01T00:00:00Z"),
                ("older", "2025-12-31T00:00:00Z"),
            ],
        ]
        self.assertEqual(
            MODULE.plan_watermarked_slugs(malformed, self.watermark),
            ["new", "tie", "old", "older"],
        )

    def test_short_stream_scans_all_and_keeps_watermark_selection(self):
        batches = [
            [
                ("new", "2026-01-03T00:00:00Z"),
                ("old", "2026-01-01T00:00:00Z"),
            ]
        ]
        self.assertEqual(
            MODULE.plan_watermarked_slugs(batches, self.watermark),
            ["new"],
        )

    def test_flat_stream_groups_by_batch_size(self):
        candidates = [
            ("new", "2026-01-03T00:00:00Z"),
            ("tie", "2026-01-02T00:00:00Z"),
            ("old-1", "2026-01-01T00:00:00Z"),
            ("old-2", "2025-12-31T00:00:00Z"),
        ]
        self.assertEqual(
            MODULE.plan_watermarked_slugs(
                candidates, self.watermark, batch_size=2
            ),
            ["new", "tie"],
        )

    def test_invalid_watermark_and_candidate_shape_raise(self):
        with self.assertRaisesRegex(ValueError, "invalid watermark timestamp"):
            MODULE.plan_watermarked_slugs([], "not-a-date")
        with self.assertRaisesRegex(ValueError, "invalid watermark timestamp"):
            MODULE.plan_watermarked_slugs([], 12345)
        with self.assertRaisesRegex(ValueError, "invalid candidate slug"):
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
        self._html = None
        self._source_text = source
        self._source_loaded = False
        self._tracker = tracker if tracker is not None else {}

    @property
    def id(self):
        return self._id

    @id.setter
    def id(self, value):
        self._id = value

    @property
    def html(self):
        if self._html is None:
            raise RuntimeError("no rendered HTML (html or soup)")
        return self._html

    @property
    def source(self):
        self._tracker.setdefault("source_accesses", []).append(self.fullname)
        if self._id is None:
            self._tracker.setdefault("identity_requests", []).append(self.fullname)
        return SimpleNamespace(wiki_text=self._source_text)


def page_document_markup(slug="alpha", page_id=123, content="<p>alpha</p>", extra=""):
    return (
        "<!DOCTYPE html><html><head><script>"
        f"WIKIREQUEST.info.pageUnixName = {json.dumps(slug)};\n"
        f"WIKIREQUEST.info.pageId = {page_id};"
        f"</script>{extra}</head><body>"
        f'<div id="page-content">{content}</div>'
        "</body></html>"
    )


class FetchCapturesOfflineTest(unittest.TestCase):
    def install_fake_wikidot(
        self,
        pages,
        iter_candidates=None,
        tracker=None,
        rendered_html=None,
        page_ids=None,
    ):
        requests = []
        tracker = tracker if tracker is not None else {}
        tracker.setdefault("full_page_gets", [])

        class FakeAmcConfig:
            def __init__(self, **kwargs):
                self.kwargs = kwargs
                self.semaphore_limit = kwargs.get("semaphore_limit", 10)
                self.before_request = kwargs.get("before_request")
                self.on_retry = kwargs.get("on_retry")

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

        class FakeWikidotPageCollection:
            def __init__(self, site, page_list):
                self.site = site
                self._pages = list(page_list)

            def __iter__(self):
                return iter(self._pages)

            def get_page_contents(self):
                tracker.setdefault("content_collection_calls", []).append(
                    [page.fullname for page in self._pages]
                )
                config = tracker.get("amc_config")
                for _ in self._pages:
                    if config is not None and config.before_request is not None:
                        config.before_request()
                if tracker.get("content_error"):
                    raise tracker["content_error"]
                for page in self._pages:
                    tracker["full_page_gets"].append(page.fullname)
                    page.id = (page_ids or {}).get(
                        page.fullname, 9000 + len(tracker["full_page_gets"])
                    )
                    value = (
                        rendered_html if rendered_html is not None else {}
                    ).get(page.fullname, f"<p>rendered {page.fullname}</p>")
                    if isinstance(value, Exception):
                        raise value
                    page._html = value
                return self

            def get_page_sources(self):
                tracker.setdefault("source_collection_calls", []).append(
                    [page.fullname for page in self._pages]
                )
                config = tracker.get("amc_config")
                if config is not None and config.before_request is not None:
                    config.before_request()
                for page in self._pages:
                    page._source_loaded = True
                return self

        class FakeSite:
            def __init__(self):
                self.page = FakePageCollection()
                self.pages = FakePages()

        class FakeSiteCollection:
            def get(self, site_name):
                tracker["site_name"] = site_name
                return FakeSite()

        class FakeClient:
            def __init__(self, **kwargs):
                requests.append(kwargs)
                tracker["amc_config"] = kwargs.get("amc_config")
                self.site = FakeSiteCollection()

        wikidot = ModuleType("wikidot")
        wikidot.Client = FakeClient
        connector = ModuleType("wikidot.connector")
        ajax = ModuleType("wikidot.connector.ajax")
        ajax.AjaxModuleConnectorConfig = FakeAmcConfig
        module = ModuleType("wikidot.module")
        page_module = ModuleType("wikidot.module.page")
        page_module.PageCollection = FakeWikidotPageCollection
        wikidot.connector = connector
        wikidot.module = module
        patches = mock.patch.dict(
            sys.modules,
            {
                "wikidot": wikidot,
                "wikidot.connector": connector,
                "wikidot.connector.ajax": ajax,
                "wikidot.module": module,
                "wikidot.module.page": page_module,
            },
        )
        return patches, requests, tracker

    def test_request_rate_limiter_uses_fake_clock_and_shared_cooldown(self):
        clock = [1000.0]

        def sleep(seconds):
            clock[0] += seconds

        limiter = MODULE.RequestRateLimiter(
            rate_per_sec=2.0,
            sleep=sleep,
            monotonic=lambda: clock[0],
        )
        limiter.acquire()
        limiter.acquire()
        self.assertEqual(len(limiter.sleep_events), 1)
        self.assertAlmostEqual(limiter.sleep_events[0], 0.5)
        limiter.acquire()
        self.assertEqual(len(limiter.sleep_events), 2)
        self.assertAlmostEqual(limiter.sleep_events[1], 0.5)
        self.assertEqual(limiter.acquire_count, 3)

        limiter.penalize(3.0)
        limiter.acquire()
        self.assertAlmostEqual(limiter.sleep_events[-1], 3.0)
        limiter.acquire()
        self.assertAlmostEqual(limiter.sleep_events[-1], 0.5)
        self.assertEqual(limiter.acquire_count, 5)

    def test_fetch_captures_shares_rate_limiter_and_applies_retry_cooldown(self):
        clock = [1000.0]

        def sleep(seconds):
            clock[0] += seconds

        limiter = MODULE.RequestRateLimiter(
            rate_per_sec=2.0,
            sleep=sleep,
            monotonic=lambda: clock[0],
        )
        tracker = {}
        pages = {
            "alpha": FakeFetchPage("alpha", "source alpha", tracker=tracker),
            "beta": FakeFetchPage("beta", "source beta", tracker=tracker),
        }
        patches, _, tracker = self.install_fake_wikidot(pages, tracker=tracker)
        with patches, mock.patch.object(MODULE.sys, "path", list(sys.path)):
            captures = MODULE.fetch_captures(
                "scp-wiki", ["alpha", "beta"], rate_limiter=limiter
            )
        self.assertEqual(len(captures), 2)
        self.assertEqual(limiter.acquire_count, 3)
        self.assertEqual(len(limiter.sleep_events), 2)
        self.assertTrue(all(abs(event - 0.5) < 1e-9 for event in limiter.sleep_events))

        config = tracker["amc_config"]
        config.on_retry(1, 429, 2.0)
        config.before_request()
        self.assertAlmostEqual(limiter.sleep_events[-1], 2.0)
        config.on_retry(2, 500, 4.0)
        config.before_request()
        self.assertAlmostEqual(limiter.sleep_events[-1], 0.5)
        config.on_retry(3, 503, 1.5)
        config.before_request()
        self.assertAlmostEqual(limiter.sleep_events[-1], 1.5)
        config.on_retry(4, 429, None)
        config.before_request()
        self.assertAlmostEqual(limiter.sleep_events[-1], 0.5)

    def test_fetch_captures_default_captures_html_and_records_method(self):
        tracker = {}
        pages = {
            "alpha": FakeFetchPage("alpha", "source alpha", tracker=tracker),
            "beta": FakeFetchPage("beta", "source beta", tracker=tracker),
        }
        patches, requests, tracker = self.install_fake_wikidot(
            pages, tracker=tracker, rendered_html={"alpha": "<p>rendered</p>"}
        )
        with patches, mock.patch.object(
            MODULE.sys, "path", list(sys.path)
        ), mock.patch.dict(
            MODULE.os.environ,
            {"WIKIDOT_USERNAME": "", "WIKIDOT_PASSWORD": ""},
        ):
            captures = MODULE.fetch_captures("scp-wiki", ["alpha", "beta"])
        self.assertEqual(
            [item["payload"]["html"] for item in captures],
            ["<p>rendered</p>", "<p>rendered beta</p>"],
        )
        self.assertEqual(
            [item["payload"]["html_capture_method"] for item in captures],
            ["single-page-get", "single-page-get"],
        )
        self.assertIsNone(captures[0]["payload"]["dependency_digest"])
        self.assertEqual(captures[0]["payload"]["content"], "source alpha")
        self.assertEqual(len(requests), 1)
        self.assertNotIn("username", requests[0])
        config = tracker["amc_config"]
        self.assertEqual(config.semaphore_limit, 4)
        self.assertTrue(callable(config.before_request))
        self.assertTrue(callable(config.on_retry))
        self.assertEqual(
            tracker["content_collection_calls"], [["alpha", "beta"]]
        )
        self.assertEqual(
            tracker["source_collection_calls"], [["alpha", "beta"]]
        )

    def test_fetch_captures_uses_one_full_page_get_per_page_and_batched_sources(self):
        tracker = {}
        slugs = ["alpha", "beta", "gamma"]
        pages = {
            slug: FakeFetchPage(slug, f"source {slug}", tracker=tracker)
            for slug in slugs
        }
        patches, _, tracker = self.install_fake_wikidot(
            pages, tracker=tracker, page_ids={"alpha": 11, "beta": 22, "gamma": 33}
        )
        with patches, mock.patch.object(MODULE.sys, "path", list(sys.path)):
            captures = MODULE.fetch_captures("scp-wiki", slugs)
        self.assertEqual(len(captures), 3)
        self.assertEqual(tracker["full_page_gets"], slugs)
        self.assertEqual(tracker["content_collection_calls"], [slugs])
        self.assertEqual(tracker["source_collection_calls"], [slugs])
        self.assertEqual(tracker.get("identity_requests", []), [])
        self.assertEqual(tracker.get("source_accesses"), slugs)
        self.assertEqual(tracker.get("metadata_gets"), slugs)
        self.assertEqual([pages[slug].id for slug in slugs], [11, 22, 33])
        self.assertEqual(tracker.get("eager_search_calls", 0), 0)

    def test_since_retains_iter_search_pages_with_no_metadata_regets(self):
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
        with patches, mock.patch.object(MODULE.sys, "path", list(sys.path)):
            captures = MODULE.fetch_captures(
                "scp-wiki",
                [],
                since="2026-01-02T00:00:00Z",
                watermark_batch_size=2,
            )
        self.assertEqual([item["fullname"] for item in captures], ["new", "tie"])
        self.assertEqual(tracker.get("metadata_gets", []), [])
        self.assertEqual(tracker.get("iter_search_kwargs"), [{"order": "updated_at desc", "perPage": 250}])
        self.assertEqual(tracker["iter_yields"], ["new", "tie", "old", "never"])
        self.assertEqual(tracker["full_page_gets"], ["new", "tie"])
        self.assertEqual(tracker["content_collection_calls"], [["new", "tie"]])
        self.assertEqual(tracker["source_collection_calls"], [["new", "tie"]])
        self.assertEqual(tracker.get("eager_search_calls", 0), 0)

    def test_fetch_captures_legacy_no_capture_html_keeps_empty_html(self):
        tracker = {}
        pages = {"alpha": FakeFetchPage("alpha", "ok", tracker=tracker)}
        patches, _, tracker = self.install_fake_wikidot(pages, tracker=tracker)
        with patches, mock.patch.object(MODULE.sys, "path", list(sys.path)):
            captures = MODULE.fetch_captures(
                "scp-wiki", ["alpha"], capture_html=False
            )
        self.assertEqual(captures[0]["payload"]["html"], "")
        self.assertIsNone(captures[0]["payload"]["html_capture_method"])
        self.assertEqual(tracker["full_page_gets"], [])
        self.assertEqual(tracker["source_collection_calls"], [["alpha"]])

    def test_fetch_captures_fails_closed_on_missing_page_or_html(self):
        tracker = {}
        pages = {"alpha": FakeFetchPage("alpha", "ok", tracker=tracker)}
        patches, _, tracker = self.install_fake_wikidot(
            pages, tracker=tracker, rendered_html={"alpha": None}
        )
        with patches, mock.patch.object(
            MODULE.sys, "path", list(sys.path)
        ), mock.patch.dict(
            MODULE.os.environ,
            {"WIKIDOT_USERNAME": "", "WIKIDOT_PASSWORD": ""},
        ):
            with self.assertRaisesRegex(
                RuntimeError, "missing \\(page does not exist\\)"
            ):
                MODULE.fetch_captures("scp-wiki", ["alpha", "missing"])
            with self.assertRaisesRegex(RuntimeError, "alpha.*no rendered HTML"):
                MODULE.fetch_captures(
                    "scp-wiki", ["alpha"], capture_html=True
                )

    def test_fetch_captures_rejects_page_document_identity_mismatch(self):
        tracker = {}
        pages = {"alpha": FakeFetchPage("alpha", "ok", tracker=tracker)}
        patches, _, tracker = self.install_fake_wikidot(pages, tracker=tracker)
        tracker["content_error"] = RuntimeError("page identity mismatch for alpha: resolved beta")
        with patches, mock.patch.object(MODULE.sys, "path", list(sys.path)):
            with self.assertRaisesRegex(RuntimeError, "identity mismatch"):
                MODULE.fetch_captures("scp-wiki", ["alpha"])

    def test_since_refuses_when_lazy_iter_search_is_unavailable(self):
        tracker = {}
        pages = {"alpha": FakeFetchPage("alpha", tracker=tracker)}
        patches, _, tracker = self.install_fake_wikidot(pages, tracker=tracker)
        with patches, mock.patch.object(MODULE.sys, "path", list(sys.path)):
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
                with self.assertRaisesRegex(
                    RuntimeError, "iter_search is unavailable"
                ):
                    MODULE.fetch_captures(
                        "scp-wiki",
                        [],
                        since="2026-01-01T00:00:00Z",
                    )
            finally:
                wikidot.Client = original
        self.assertEqual(tracker.get("eager_search_calls", 0), 0)

    def test_fetch_captures_sends_credentials_when_configured(self):
        tracker = {}
        pages = {"alpha": FakeFetchPage("alpha", "ok", tracker=tracker)}
        patches, requests, tracker = self.install_fake_wikidot(pages, tracker=tracker)
        with patches, mock.patch.object(
            MODULE.sys, "path", list(sys.path)
        ), mock.patch.dict(
            MODULE.os.environ,
            {"WIKIDOT_USERNAME": "member", "WIKIDOT_PASSWORD": "secret"},
        ):
            MODULE.fetch_captures("scp-wiki", ["alpha"])
            self.assertEqual(requests[0]["username"], "member")
            self.assertEqual(requests[0]["password"], "secret")
            self.assertIsNotNone(requests[0]["amc_config"])

    def test_fetch_captures_records_request_ledger_and_heartbeats(self):
        tracker = {}
        pages = {
            "alpha": FakeFetchPage("alpha", tracker=tracker),
            "beta": FakeFetchPage("beta", tracker=tracker),
        }
        patches, _, tracker = self.install_fake_wikidot(pages, tracker=tracker)
        entries = []
        heartbeats = []
        with patches, mock.patch.object(MODULE.sys, "path", list(sys.path)):
            MODULE.fetch_captures(
                "scp-wiki",
                ["alpha", "beta"],
                request_ledger=entries.append,
                lease_heartbeat=lambda: heartbeats.append(1),
            )
        events = [entry["event"] for entry in entries]
        self.assertGreaterEqual(events.count("request"), 3)
        self.assertIn("operation", events)
        self.assertEqual(len(heartbeats), events.count("request"))
        self.assertEqual(
            {
                entry["method"]
                for entry in entries
                if entry["event"] == "operation"
            },
            {"pages.get_meta", "pages.get_page_contents", "pages.get_page_sources"},
        )

    def test_checkout_import_requires_explicit_env_opt_in(self):
        with mock.patch.dict(
            MODULE.os.environ,
            {"WIKIDOT_PY_CHECKOUT": "/tmp/explicit-checkout"},
            clear=False,
        ):
            MODULE.os.environ.pop(MODULE.CHECKOUT_IMPORT_OPT_IN_ENV, None)
            self.assertIsNone(MODULE.resolve_wikidot_py_checkout(None))
            with mock.patch.dict(
                MODULE.os.environ,
                {MODULE.CHECKOUT_IMPORT_OPT_IN_ENV: "1"},
            ):
                self.assertEqual(
                    MODULE.resolve_wikidot_py_checkout(None),
                    Path("/tmp/explicit-checkout"),
                )


def create_v2_owner_db(
    db_path,
    *,
    branch="en",
    pages=None,
    watermark=None,
    run_id="owner-run-1",
    slug_bindings=None,
    rename_observations=None,
):
    if pages is None:
        pages = [
            {
                "slug": "scp-173",
                "entity_id": "11111111-1111-1111-1111-111111111111",
                "source": "source alpha",
                "html": "<p>alpha</p>",
                "capture_method": "xmlrpc-zero-extra",
                "dependency_digest": hashlib.sha256(b"dep-alpha").hexdigest(),
                "updated_at": "2026-02-01T00:00:00+00:00",
                "created_at": "2026-01-01T00:00:00+00:00",
                "title": "SCP-173",
                "rev_no": 3,
            }
        ]
    conn = sqlite3.connect(str(db_path))
    conn.executescript(
        """
        CREATE TABLE page_entities (
            branch TEXT NOT NULL,
            entity_id TEXT NOT NULL,
            wikidot_page_id INTEGER,
            current_slug TEXT NOT NULL,
            parent_fullname TEXT,
            title TEXT NOT NULL DEFAULT '',
            title_shown TEXT,
            rating INTEGER,
            revisions_count INTEGER NOT NULL DEFAULT 0,
            comments_count INTEGER NOT NULL DEFAULT 0,
            created_at TEXT,
            created_by TEXT,
            updated_at TEXT,
            updated_by TEXT,
            commented_at TEXT,
            commented_by TEXT,
            tags_json TEXT NOT NULL DEFAULT '[]',
            meta_json TEXT NOT NULL DEFAULT '{}',
            latest_rev_no INTEGER NOT NULL DEFAULT 0,
            latest_source_sha256 TEXT,
            latest_source_bytes INTEGER NOT NULL DEFAULT 0,
            completeness_mask INTEGER NOT NULL DEFAULT 0,
            tombstoned_at TEXT,
            observed_at TEXT NOT NULL,
            PRIMARY KEY (branch, entity_id)
        );
        CREATE TABLE page_revisions (
            branch TEXT NOT NULL,
            entity_id TEXT NOT NULL,
            rev_no INTEGER NOT NULL,
            is_keyframe INTEGER NOT NULL DEFAULT 1,
            base_rev_no INTEGER,
            codec TEXT NOT NULL,
            payload_blob BLOB NOT NULL,
            source_sha256 TEXT NOT NULL,
            byte_len INTEGER NOT NULL,
            author TEXT,
            created_at TEXT,
            comment TEXT,
            PRIMARY KEY (branch, entity_id, rev_no)
        );
        CREATE TABLE page_html (
            branch TEXT NOT NULL,
            entity_id TEXT NOT NULL,
            sha256 TEXT NOT NULL,
            byte_len INTEGER NOT NULL,
            codec TEXT NOT NULL,
            payload_blob BLOB NOT NULL,
            capture_method TEXT NOT NULL,
            dependency_digest TEXT,
            captured_at TEXT NOT NULL,
            PRIMARY KEY (branch, entity_id)
        );
        CREATE TABLE acquisition_runs (
            run_id TEXT PRIMARY KEY,
            branch TEXT NOT NULL,
            owner TEXT NOT NULL,
            mode TEXT NOT NULL,
            status TEXT NOT NULL,
            started_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            finished_at TEXT,
            metadata_json TEXT NOT NULL DEFAULT '{}'
        );
        CREATE TABLE branch_sync_state (
            branch TEXT PRIMARY KEY,
            server_max_updated_at TEXT,
            cycle_count INTEGER NOT NULL DEFAULT 0,
            cycles_since_sweep INTEGER NOT NULL DEFAULT 0,
            last_sweep_at TEXT,
            last_run_id TEXT,
            pending_reconciliation INTEGER NOT NULL DEFAULT 0,
            updated_at TEXT NOT NULL
        );
        """
    )
    conn.execute(
        """
        INSERT INTO acquisition_runs (
            run_id, branch, owner, mode, status, started_at, updated_at,
            finished_at, metadata_json
        ) VALUES (?, ?, 'delta_ingest.py', 'full', 'completed',
                  '2026-02-01T00:00:00Z', '2026-02-01T01:00:00Z',
                  '2026-02-01T01:00:00Z', '{}')
        """,
        (run_id, branch),
    )
    max_updated = watermark
    for page in pages:
        entity_id = page["entity_id"]
        slug = page["slug"]
        source_bytes = page["source"].encode("utf-8")
        source_sha = hashlib.sha256(source_bytes).hexdigest()
        html_bytes = (page["html"] or "").encode("utf-8")
        html_sha = hashlib.sha256(html_bytes).hexdigest()
        meta = {
            "page_id": 12345,
            "created_by_id": 7,
            "updated_by_id": 8,
            "owner_run_id": run_id,
        }
        observed_at = page.get("observed_at", page["updated_at"])
        conn.execute(
            """
            INSERT INTO page_entities (
                branch, entity_id, wikidot_page_id, current_slug,
                parent_fullname, title, title_shown, rating, revisions_count,
                comments_count, created_at, created_by, updated_at, updated_by,
                commented_at, commented_by, tags_json, meta_json, latest_rev_no,
                latest_source_sha256, latest_source_bytes, completeness_mask,
                tombstoned_at, observed_at
            ) VALUES (?, ?, 12345, ?, NULL, ?, NULL, 5, ?, 0, ?, 'alice',
                      ?, 'bob', NULL, NULL, '["tag"]', ?, ?, ?, ?, 3, ?,
                      ?)
            """,
            (
                branch,
                entity_id,
                slug,
                page.get("title", slug),
                page.get("rev_no", 3),
                page.get("created_at", "2026-01-01T00:00:00+00:00"),
                page["updated_at"],
                json.dumps(meta),
                page.get("rev_no", 3),
                source_sha,
                len(source_bytes),
                page.get("tombstoned_at"),
                observed_at,
            ),
        )
        conn.execute(
            """
            INSERT INTO page_revisions (
                branch, entity_id, rev_no, is_keyframe, base_rev_no, codec,
                payload_blob, source_sha256, byte_len, author, created_at, comment
            ) VALUES (?, ?, ?, 1, NULL, 'raw', ?, ?, ?, 'bob', ?, '')
            """,
            (
                branch,
                entity_id,
                page.get("rev_no", 3),
                source_bytes,
                source_sha,
                len(source_bytes),
                page["updated_at"],
            ),
        )
        if page.get("html", "<p>placeholder</p>") is not None:
            conn.execute(
                """
                INSERT INTO page_html (
                    branch, entity_id, sha256, byte_len, codec, payload_blob,
                    capture_method, dependency_digest, captured_at
                ) VALUES (?, ?, ?, ?, 'raw', ?, ?, ?, ?)
                """,
                (
                    branch,
                    entity_id,
                    html_sha,
                    len(html_bytes),
                    html_bytes,
                    page.get("capture_method", "xmlrpc-zero-extra"),
                    page.get("dependency_digest"),
                    page.get("html_captured_at", page["updated_at"]),
                ),
            )
        if watermark is None and page.get("tombstoned_at") is None:
            if max_updated is None or page["updated_at"] > max_updated:
                max_updated = page["updated_at"]
    conn.execute(
        """
        INSERT INTO branch_sync_state (
            branch, server_max_updated_at, cycle_count, cycles_since_sweep,
            last_sweep_at, last_run_id, pending_reconciliation, updated_at
        ) VALUES (?, ?, 1, 1, NULL, ?, 0, '2026-02-01T01:00:00Z')
        """,
        (branch, max_updated, run_id),
    )
    if slug_bindings is not None or rename_observations is not None:
        conn.executescript(
            """
            CREATE TABLE slug_bindings (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                branch TEXT NOT NULL,
                slug TEXT NOT NULL,
                entity_id TEXT NOT NULL,
                valid_from TEXT NOT NULL,
                valid_to TEXT,
                is_current INTEGER NOT NULL DEFAULT 1
            );
            CREATE TABLE rename_observations (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                branch TEXT NOT NULL,
                entity_id TEXT NOT NULL,
                old_slug TEXT NOT NULL,
                new_slug TEXT NOT NULL,
                match_method TEXT NOT NULL,
                observed_at TEXT NOT NULL
            );
            """
        )
        for binding in slug_bindings or []:
            conn.execute(
                """
                INSERT INTO slug_bindings (
                    branch, slug, entity_id, valid_from, valid_to, is_current
                ) VALUES (?, ?, ?, ?, ?, ?)
                """,
                (
                    branch,
                    binding["slug"],
                    binding["entity_id"],
                    binding.get("valid_from", "2026-01-01T00:00:00+00:00"),
                    binding.get("valid_to"),
                    binding.get("is_current", 0),
                ),
            )
        for observation in rename_observations or []:
            conn.execute(
                """
                INSERT INTO rename_observations (
                    branch, entity_id, old_slug, new_slug, match_method, observed_at
                ) VALUES (?, ?, ?, ?, ?, ?)
                """,
                (
                    branch,
                    observation["entity_id"],
                    observation["old_slug"],
                    observation["new_slug"],
                    observation["match_method"],
                    observation["observed_at"],
                ),
            )
    conn.commit()
    conn.close()
    return db_path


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

    def test_integrated_export_receives_unique_capture_run_id(self):
        captures = [{
            "fullname": "alpha",
            "transport": MODULE.TRANSPORT,
            "received_at": "2026-01-01T00:00:00+00:00",
            "payload": {"fullname": "alpha", "html": "<p>alpha</p>"},
            "meta_payload": None,
        }]
        with mock.patch.object(MODULE, "fetch_captures", return_value=captures), mock.patch.object(
            MODULE.subprocess, "run", return_value=SimpleNamespace(returncode=0)
        ) as export:
            code = MODULE.main(
                self.base_args()
                + ["--slug", "alpha", "--export-root", str(self.root / "export")]
            )
        self.assertEqual(code, 0)
        command = export.call_args.args[0]
        run_id = command[command.index("--run-id") + 1]
        self.assertRegex(run_id, r"^wikijump-capture-[0-9a-f]{32}$")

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

    def test_update_local_watermark_preserves_existing_sites(self):
        updates = [
            ("scp-wiki", "2026-03-01T00:00:00Z"),
            ("scp-jp", "2026-03-02T00:00:00Z"),
            ("scp-pl", "2026-03-03T00:00:00Z"),
        ]
        for site, updated_at in updates:
            MODULE.update_local_watermark(
                self.watermark_file,
                site,
                [
                    {
                        "fullname": "alpha",
                        "payload": {"fullname": "alpha", "updated_at": updated_at},
                    }
                ],
            )
        persisted = json.loads(self.watermark_file.read_text(encoding="utf-8"))
        self.assertEqual(set(persisted["sites"]), {"scp-wiki", "scp-jp", "scp-pl"})
        for site, updated_at in updates:
            self.assertEqual(persisted["sites"][site]["watermark"], updated_at)

    def test_update_local_watermark_preserves_root_level_site_entries(self):
        self.watermark_file.write_text(
            json.dumps(
                {
                    "schema_version": 1,
                    "scp-jp": {"watermark": "2026-03-02T00:00:00Z"},
                }
            ),
            encoding="utf-8",
        )
        MODULE.update_local_watermark(
            self.watermark_file,
            "scp-wiki",
            [
                {
                    "fullname": "alpha",
                    "payload": {"fullname": "alpha", "updated_at": "2026-03-01T00:00:00Z"},
                }
            ],
        )
        self.assertEqual(
            MODULE.load_local_watermark(self.watermark_file, "scp-jp"),
            "2026-03-02T00:00:00Z",
        )
        self.assertEqual(
            MODULE.load_local_watermark(self.watermark_file, "scp-wiki"),
            "2026-03-01T00:00:00Z",
        )

    def test_main_writes_outputs_before_watermark_and_lease_release(self):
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
        order = []
        real_update = MODULE.update_local_watermark
        real_release = MODULE.release_acquisition_lease

        def checking_update(*args, **kwargs):
            self.assertTrue((self.output_dir / "captures.jsonl").is_file())
            self.assertTrue((self.output_dir / "capture-summary.json").is_file())
            order.append("watermark")
            return real_update(*args, **kwargs)

        def checking_release(*args, **kwargs):
            self.assertTrue((self.output_dir / "captures.jsonl").is_file())
            self.assertTrue((self.output_dir / "capture-summary.json").is_file())
            order.append("release")
            return real_release(*args, **kwargs)

        with mock.patch.object(MODULE, "fetch_captures", return_value=captures), mock.patch.object(
            MODULE, "update_local_watermark", side_effect=checking_update
        ), mock.patch.object(
            MODULE, "release_acquisition_lease", side_effect=checking_release
        ):
            code = MODULE.main(self.base_args())
        self.assertEqual(code, 0)
        self.assertEqual(order, ["watermark", "release"])
        lease = json.loads(self.lease_file.read_text(encoding="utf-8"))
        self.assertEqual(lease["status"], "released")

    def test_capture_output_write_failure_leaves_watermark_unchanged(self):
        original_watermark = (
            json.dumps(
                {
                    "schema_version": 1,
                    "sites": {
                        "scp-wiki": {"watermark": "2026-03-01T00:00:00Z"},
                    },
                },
                indent=2,
                sort_keys=True,
            )
            + "\n"
        )
        self.watermark_file.write_text(original_watermark, encoding="utf-8")
        self.output_dir.mkdir()
        (self.output_dir / "captures.jsonl").mkdir()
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
        with mock.patch.object(MODULE, "fetch_captures", return_value=captures):
            with mock.patch.object(MODULE.sys, "stderr", io.StringIO()):
                code = MODULE.main(self.base_args())
        self.assertEqual(code, 2)
        self.assertEqual(self.watermark_file.read_text(encoding="utf-8"), original_watermark)
        self.assertFalse((self.output_dir / "capture-summary.json").exists())
        self.assertEqual(
            [path for path in self.output_dir.iterdir() if path.name.startswith(".captures.jsonl.")],
            [],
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
        object_bytes = json.dumps(payload).encode("utf-8")
        object_hex = hashlib.sha256(object_bytes).hexdigest()
        object_rel = f"_objects/sha256/{object_hex[:2]}/{object_hex}.json"
        object_path = branch_root / object_rel
        object_path.parent.mkdir(parents=True, exist_ok=True)
        object_path.write_bytes(object_bytes)
        object_sha = f"sha256:{object_hex}"
        run_dir = branch_root / "_runs" / "run-1"
        run_dir.mkdir(parents=True)
        (run_dir / "responses.ndjson").write_text(
            "\n".join(
                [
                    json.dumps(
                        {
                            "method": "pages.get_meta",
                            "payload_object": object_rel,
                            "payload_sha256": object_sha,
                            "received_at": "2026-02-01T00:00:00Z",
                        }
                    ),
                    json.dumps(
                        {
                            "method": "pages.get_one",
                            "payload_object": object_rel,
                            "payload_sha256": object_sha,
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

        self.assertEqual(
            records[0]["payload"], {**payload, "dependency_digest": None}
        )
        self.assertEqual(records[0]["payload"]["html_capture_method"], "xmlrpc-zero-extra")
        self.assertEqual(records[0]["received_at"], "2026-02-01T00:00:05Z")
        summary = json.loads(
            (self.output_dir / "capture-summary.json").read_text()
        )
        self.assertEqual(summary["transport"], "owner-ledger")
        self.assertFalse(self.watermark_file.exists())

    def test_owner_ledger_object_payload_requires_digest_and_canonical_path(self):
        payload = {
            "fullname": "alpha",
            "updated_at": "2026-02-01T00:00:00+00:00",
            "content": "source alpha",
            "html": "<p>alpha</p>",
            "html_capture_method": "xmlrpc-zero-extra",
        }
        original_bytes = json.dumps(payload).encode("utf-8")
        original_hex = hashlib.sha256(original_bytes).hexdigest()
        canonical_rel = f"_objects/sha256/{original_hex[:2]}/{original_hex}.json"
        cases = [
            ("tampered", canonical_rel, f"sha256:{original_hex}", True, "hash mismatch"),
            (
                "noncanonical",
                "_objects/sha256/ab/digest.json",
                f"sha256:{original_hex}",
                False,
                "path digest mismatch",
            ),
            ("missing-sha", canonical_rel, None, False, "hash mismatch"),
        ]
        for name, object_rel, payload_sha, tamper, expected in cases:
            with self.subTest(case=name):
                branch_root = self.root / f"object-{name}"
                object_path = branch_root / object_rel
                object_path.parent.mkdir(parents=True)
                object_path.write_bytes(original_bytes)
                if tamper:
                    object_path.write_bytes(b'{"fullname":"alpha","content":"wrong"}')
                entry = {
                    "method": "pages.get_one",
                    "payload_object": object_rel,
                    "received_at": "2026-02-01T00:00:05Z",
                }
                if payload_sha is not None:
                    entry["payload_sha256"] = payload_sha
                run_dir = branch_root / "_runs" / "run-1"
                run_dir.mkdir(parents=True)
                ledger = run_dir / "responses.ndjson"
                ledger.write_text(json.dumps(entry) + "\n", encoding="utf-8")
                with self.assertRaisesRegex(RuntimeError, expected):
                    MODULE.load_owner_ledger_captures(
                        ledger, branch="en", site="scp-wiki"
                    )

    def test_owner_ledger_object_payload_rejects_branch_escape(self):
        payload = {"fullname": "alpha", "content": "source", "html": "<p>x</p>"}
        data = json.dumps(payload).encode("utf-8")
        digest = hashlib.sha256(data).hexdigest()
        branch_root = self.root / "object-escape"
        canonical_rel = f"_objects/sha256/{digest[:2]}/{digest}.json"
        object_path = branch_root / canonical_rel
        object_path.parent.mkdir(parents=True)
        object_path.write_bytes(data)
        run_dir = branch_root / "_runs" / "run-1"
        run_dir.mkdir(parents=True)
        entry = {
            "method": "pages.get_one",
            "payload_object": f"_objects/sha256/../sha256/{digest[:2]}/{digest}.json",
            "payload_sha256": f"sha256:{digest}",
        }
        ledger = run_dir / "responses.ndjson"
        ledger.write_text(json.dumps(entry) + "\n", encoding="utf-8")
        with self.assertRaisesRegex(RuntimeError, "not canonical"):
            MODULE.load_owner_ledger_captures(ledger, branch="en", site="scp-wiki")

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

    def test_cross_entry_active_lease_refuses_live_and_owner_ledger_consumes_v2_db(self):
        v2_root = self.root / "v2"
        v2_root.mkdir()
        db_path = create_v2_owner_db(v2_root / "en.sqlite")
        digest = hashlib.sha256(b"dep-alpha").hexdigest()
        shared_lease = self.root / "shared-lease.json"
        shared_lease.write_text(
            json.dumps(
                {
                    "schema_version": 1,
                    "lease_key": "wikidot-acquisition:en",
                    "branch": "en",
                    "site": "scp-wiki",
                    "run_id": "owner-run-1",
                    "owner": "delta_ingest.py",
                    "pid": os.getpid(),
                    "status": "active",
                    "acquired_at": "2026-02-01T00:00:00+00:00",
                    "heartbeat_at": "2026-02-01T00:00:00+00:00",
                    "expires_at": (
                        datetime.now(timezone.utc) + timedelta(hours=1)
                    ).isoformat(),
                }
            ),
            encoding="utf-8",
        )
        live_output = self.root / "out-live"
        live_args = [
            "--site",
            "scp-wiki",
            "--branch",
            "en",
            "--slug",
            "scp-173",
            "--output-dir",
            str(live_output),
            "--watermark-file",
            str(self.watermark_file),
            "--wikidot-py-checkout",
            str(self.checkout),
        ]
        with mock.patch.dict(
            MODULE.os.environ,
            {"WIKIDOT_ACQUISITION_LEASE_FILE": str(shared_lease)},
        ), mock.patch.object(MODULE, "fetch_captures") as fetch:
            with mock.patch.object(MODULE.sys, "stderr", io.StringIO()) as stderr:
                code = MODULE.main(live_args)
        self.assertEqual(code, 2)
        self.assertFalse(fetch.called)
        self.assertIn("acquisition lease is active", stderr.getvalue())
        self.assertFalse(live_output.exists())
        lease_record = json.loads(shared_lease.read_text(encoding="utf-8"))
        self.assertEqual(lease_record["status"], "active")
        self.assertEqual(lease_record["run_id"], "owner-run-1")

        ledger_output = self.root / "out-ledger"
        ledger_args = [
            "--site",
            "scp-wiki",
            "--branch",
            "en",
            "--slug",
            "scp-173",
            "--output-dir",
            str(ledger_output),
            "--from-owner-ledger",
            str(db_path),
        ]
        with mock.patch.dict(
            MODULE.os.environ,
            {"WIKIDOT_ACQUISITION_LEASE_FILE": str(shared_lease)},
        ), mock.patch.object(
            MODULE,
            "fetch_captures",
            side_effect=AssertionError("owner ledger must not crawl Wikidot"),
        ):
            code = MODULE.main(ledger_args)
        self.assertEqual(code, 0)
        records = [
            json.loads(line)
            for line in (ledger_output / "captures.jsonl").read_text().splitlines()
        ]
        self.assertEqual(len(records), 1)
        payload = records[0]["payload"]
        self.assertEqual(payload["fullname"], "scp-173")
        self.assertEqual(payload["content"], "source alpha")
        self.assertEqual(payload["html"], "<p>alpha</p>")
        self.assertEqual(payload["html_capture_method"], "xmlrpc-zero-extra")
        self.assertEqual(payload["dependency_digest"], f"sha256:{digest}")
        self.assertEqual(payload["title"], "SCP-173")
        self.assertEqual(payload["updated_at"], "2026-02-01T00:00:00+00:00")
        self.assertNotIn("owner_run_id", payload)
        summary = json.loads(
            (ledger_output / "capture-summary.json").read_text()
        )
        self.assertEqual(summary["transport"], MODULE.OWNER_LEDGER_TRANSPORT)
        self.assertEqual(summary["transport"], "owner-ledger")

    def test_v2_sqlite_reader_fails_closed_for_failed_or_unfinished_latest_run(self):
        cases = [
            ("failed", "2026-02-01T01:00:00Z"),
            ("running", None),
            ("completed", None),
            ("pending", "2026-02-01T01:00:00Z"),
        ]
        for status, finished_at in cases:
            with self.subTest(status=status, finished_at=finished_at):
                db_path = create_v2_owner_db(self.root / f"v2-{status}-{finished_at is None}.sqlite")
                conn = sqlite3.connect(str(db_path))
                try:
                    conn.execute(
                        "UPDATE acquisition_runs SET status = ?, finished_at = ? WHERE run_id = ?",
                        (status, finished_at, "owner-run-1"),
                    )
                    conn.commit()
                finally:
                    conn.close()
                with self.assertRaisesRegex(RuntimeError, "not complete"):
                    MODULE.load_owner_ledger_captures(
                        db_path, branch="en", site="scp-wiki"
                    )

    def test_v2_sqlite_reader_uses_latest_acquisition_run_status(self):
        db_path = create_v2_owner_db(self.root / "v2-latest-run.sqlite")
        conn = sqlite3.connect(str(db_path))
        try:
            conn.execute(
                """
                INSERT INTO acquisition_runs (
                    run_id, branch, owner, mode, status, started_at, updated_at,
                    finished_at, metadata_json
                ) VALUES ('owner-run-running', 'en', 'delta_ingest.py', 'full', 'running',
                          '2026-02-02T00:00:00Z', '2026-02-02T01:00:00Z', NULL, '{}')
                """
            )
            conn.commit()
        finally:
            conn.close()
        with self.assertRaisesRegex(RuntimeError, "owner-run-running.*not complete"):
            MODULE.load_owner_ledger_captures(db_path, branch="en", site="scp-wiki")

        conn = sqlite3.connect(str(db_path))
        try:
            conn.execute(
                """
                INSERT INTO acquisition_runs (
                    run_id, branch, owner, mode, status, started_at, updated_at,
                    finished_at, metadata_json
                ) VALUES ('owner-run-complete', 'en', 'delta_ingest.py', 'full', 'completed',
                          '2026-02-03T00:00:00Z', '2026-02-03T01:00:00Z',
                          '2026-02-03T01:00:00Z', '{}')
                """
            )
            conn.commit()
        finally:
            conn.close()
        loaded = MODULE.load_owner_ledger_captures(db_path, branch="en", site="scp-wiki")
        self.assertEqual([item["fullname"] for item in loaded], ["scp-173"])

    def test_v2_sqlite_reader_orders_whole_and_fractional_seconds_as_instants(self):
        db_path = create_v2_owner_db(self.root / "v2-fractional-latest.sqlite")
        conn = sqlite3.connect(str(db_path))
        try:
            conn.execute(
                "UPDATE acquisition_runs SET finished_at = ?, updated_at = ? WHERE run_id = ?",
                ("2026-01-01T00:00:00Z", "2026-01-01T00:00:00Z", "owner-run-1"),
            )
            conn.execute(
                """
                INSERT INTO acquisition_runs (
                    run_id, branch, owner, mode, status, started_at, updated_at,
                    finished_at, metadata_json
                ) VALUES ('owner-run-fractional-running', 'en', 'delta_ingest.py', 'full', 'running',
                          '2026-01-01T00:00:00.100000Z', '2026-01-01T00:00:00.100000Z', NULL, '{}')
                """
            )
            conn.commit()
        finally:
            conn.close()
        with self.assertRaisesRegex(RuntimeError, "owner-run-fractional-running.*not complete"):
            MODULE.load_owner_ledger_captures(db_path, branch="en", site="scp-wiki")

    def test_v2_sqlite_reader_holds_consistent_wal_snapshot_across_concurrent_writer(self):
        db_path = create_v2_owner_db(
            self.root / "v2-wal-snapshot.sqlite",
            watermark="2026-02-01T00:00:00Z",
        )
        writer = sqlite3.connect(str(db_path))
        try:
            writer.execute("PRAGMA journal_mode=WAL")
            writer.commit()
        finally:
            writer.close()

        original_check = MODULE._require_latest_v2_acquisition_complete
        state = {"mutated": False}

        def check_then_mutate(conn, path, branch):
            result = original_check(conn, path, branch)
            if not state["mutated"]:
                state["mutated"] = True
                concurrent = sqlite3.connect(str(db_path))
                try:
                    concurrent.execute(
                        """
                        INSERT INTO acquisition_runs (
                            run_id, branch, owner, mode, status, started_at, updated_at,
                            finished_at, metadata_json
                        ) VALUES ('owner-run-running', 'en', 'delta_ingest.py', 'full', 'running',
                                  '2026-02-02T00:00:00Z', '2026-02-02T01:00:00Z', NULL, '{}')
                        """
                    )
                    concurrent.execute(
                        "UPDATE page_entities SET title = 'Alpha NEW' WHERE branch = 'en' AND current_slug = 'scp-173'"
                    )
                    concurrent.execute(
                        "UPDATE branch_sync_state SET server_max_updated_at = '2026-02-02T01:00:00Z' WHERE branch = 'en'"
                    )
                    concurrent.commit()
                finally:
                    concurrent.close()
            return result

        with unittest.mock.patch.object(
            MODULE, "_require_latest_v2_acquisition_complete", side_effect=check_then_mutate
        ):
            loaded = MODULE._load_v2_sqlite_captures(db_path, branch="en", site="scp-wiki")
            self.assertEqual([item["fullname"] for item in loaded], ["scp-173"])
            self.assertNotEqual(loaded[0]["payload"]["title"], "Alpha NEW")

        with self.assertRaisesRegex(RuntimeError, "owner-run-running.*not complete"):
            MODULE.load_owner_ledger_captures(db_path, branch="en", site="scp-wiki")

        wm_db = create_v2_owner_db(
            self.root / "v2-wal-watermark.sqlite",
            watermark="2026-02-01T00:00:00Z",
        )
        writer = sqlite3.connect(str(wm_db))
        try:
            writer.execute("PRAGMA journal_mode=WAL")
            writer.commit()
        finally:
            writer.close()

        state["mutated"] = False

        def check_then_mutate_wm(conn, path, branch):
            result = original_check(conn, path, branch)
            if not state["mutated"]:
                state["mutated"] = True
                concurrent = sqlite3.connect(str(wm_db))
                try:
                    concurrent.execute(
                        """
                        INSERT INTO acquisition_runs (
                            run_id, branch, owner, mode, status, started_at, updated_at,
                            finished_at, metadata_json
                        ) VALUES ('owner-run-running', 'en', 'delta_ingest.py', 'full', 'running',
                                  '2026-02-02T00:00:00Z', '2026-02-02T01:00:00Z', NULL, '{}')
                        """
                    )
                    concurrent.execute(
                        "UPDATE branch_sync_state SET server_max_updated_at = '2026-02-02T01:00:00Z' WHERE branch = 'en'"
                    )
                    concurrent.commit()
                finally:
                    concurrent.close()
            return result

        with unittest.mock.patch.object(
            MODULE, "_require_latest_v2_acquisition_complete", side_effect=check_then_mutate_wm
        ):
            self.assertEqual(
                MODULE._sqlite_branch_watermark(wm_db, "en"),
                "2026-02-01T00:00:00Z",
            )

        with self.assertRaisesRegex(RuntimeError, "owner-run-running.*not complete"):
            MODULE.load_owner_ledger_watermark(wm_db, "en")

    def test_heartbeat_acquisition_lease_rejects_released_lease(self):
        lease_path = self.root / "lease.json"
        record = MODULE.acquire_acquisition_lease(
            lease_path, branch="en", site="scp-wiki"
        )
        self.assertTrue(MODULE.release_acquisition_lease(lease_path, record))
        with self.assertRaisesRegex(RuntimeError, "no longer owned"):
            MODULE.heartbeat_acquisition_lease(lease_path, record)

    def test_owner_ledger_duplicate_captures_resolve_newest_independent_of_input_order(self):
        owner = "11111111-1111-1111-1111-111111111111"

        def capture(content, updated_at, received_at):
            return {
                "fullname": "alpha",
                "transport": "xmlrpc",
                "received_at": received_at,
                "payload": {
                    "fullname": "alpha",
                    "title": "Alpha",
                    "created_at": "2026-01-01T00:00:00+00:00",
                    "updated_at": updated_at,
                    "content": content,
                    "html": f"<p>{content}</p>",
                    "html_capture_method": "xmlrpc-zero-extra",
                    "owner_entity_id": owner,
                    "lifecycle_status": "active",
                },
                "meta_payload": None,
            }

        older = capture("older source", "2026-02-01T00:00:00+00:00", "2026-02-01T00:00:01Z")
        newer = capture("newer source", "2026-02-02T00:00:00+00:00", "2026-02-02T00:00:01Z")
        outcomes = []
        for name, ordered in (("newest-first", [newer, older]), ("oldest-first", [older, newer])):
            ledger_dir = self.root / name
            ledger_dir.mkdir()
            (ledger_dir / "captures.jsonl").write_text(
                "".join(json.dumps(item) + "\n" for item in ordered),
                encoding="utf-8",
            )
            loaded = MODULE.load_owner_ledger_captures(ledger_dir)
            self.assertEqual(len(loaded), 1)
            self.assertEqual(loaded[0]["payload"]["content"], "newer source")
            outcomes.append(loaded)
        self.assertEqual(outcomes[0], outcomes[1])

    def test_v2_zero_fetch_reacquisition_keeps_capture_identity_stable(self):
        db_path = create_v2_owner_db(self.root / "v2-zero-fetch.sqlite")
        first = MODULE.load_owner_ledger_captures(db_path, branch="en", site="scp-wiki")
        conn = sqlite3.connect(str(db_path))
        try:
            conn.execute(
                """
                INSERT INTO acquisition_runs (
                    run_id, branch, owner, mode, status, started_at, updated_at,
                    finished_at, metadata_json
                ) VALUES ('owner-run-zero-fetch', 'en', 'delta_ingest.py', 'delta', 'completed',
                          '2026-02-03T00:00:00Z', '2026-02-03T01:00:00Z',
                          '2026-02-03T01:00:00Z', '{}')
                """
            )
            conn.execute(
                "UPDATE branch_sync_state SET last_run_id = 'owner-run-zero-fetch' WHERE branch = 'en'"
            )
            conn.commit()
        finally:
            conn.close()
        second = MODULE.load_owner_ledger_captures(db_path, branch="en", site="scp-wiki")
        self.assertEqual(first, second)
        self.assertNotIn("owner_run_id", second[0]["payload"])

    def test_owner_ledger_active_capture_survives_newer_non_active_duplicate(self):
        owner = "11111111-1111-1111-1111-111111111111"
        base_payload = {
            "fullname": "alpha",
            "title": "Alpha",
            "created_at": "2026-01-01T00:00:00+00:00",
            "content": "active source",
            "html": "<p>active</p>",
            "html_capture_method": "xmlrpc-zero-extra",
            "owner_entity_id": owner,
        }
        for status in ("deleted", "renamed"):
            with self.subTest(status=status):
                ledger_dir = self.root / f"non-active-{status}"
                ledger_dir.mkdir()
                captures = [
                    {
                        "fullname": "alpha",
                        "received_at": "2026-02-01T00:00:00Z",
                        "payload": {
                            **base_payload,
                            "updated_at": "2026-02-01T00:00:00+00:00",
                            "lifecycle_status": "active",
                        },
                    },
                    {
                        "fullname": "alpha",
                        "received_at": "2026-02-02T00:00:00Z",
                        "payload": {
                            **base_payload,
                            "content": "non-active source",
                            "updated_at": "2026-02-02T00:00:00+00:00",
                            "lifecycle_status": status,
                        },
                    },
                ]
                (ledger_dir / "captures.jsonl").write_text(
                    "".join(json.dumps(item) + "\n" for item in captures),
                    encoding="utf-8",
                )
                loaded = MODULE.load_owner_ledger_captures(ledger_dir)
                self.assertEqual(len(loaded), 1)
                self.assertEqual(loaded[0]["payload"]["content"], "active source")

    def test_owner_ledger_top_level_non_active_duplicate_does_not_replace_active_capture(self):
        owner = "11111111-1111-1111-1111-111111111111"
        base_payload = {
            "fullname": "alpha",
            "title": "Alpha",
            "created_at": "2026-01-01T00:00:00+00:00",
            "content": "active source",
            "html": "<p>active</p>",
            "html_capture_method": "xmlrpc-zero-extra",
            "owner_entity_id": owner,
            "lifecycle_status": "active",
        }
        for status in ("deleted", "renamed", "tombstoned"):
            with self.subTest(status=status):
                ledger_dir = self.root / f"top-level-non-active-{status}"
                ledger_dir.mkdir()
                captures = [
                    {
                        "fullname": "alpha",
                        "received_at": "2026-02-01T00:00:00Z",
                        "payload": {
                            **base_payload,
                            "updated_at": "2026-02-01T00:00:00+00:00",
                        },
                    },
                    {
                        "fullname": "alpha",
                        "received_at": "2026-02-02T00:00:00Z",
                        "lifecycle_status": status,
                        "payload": {
                            **base_payload,
                            "content": "non-active source",
                            "updated_at": "2026-02-02T00:00:00+00:00",
                        },
                    },
                ]
                (ledger_dir / "captures.jsonl").write_text(
                    "".join(json.dumps(item) + "\n" for item in captures),
                    encoding="utf-8",
                )
                loaded = MODULE.load_owner_ledger_captures(ledger_dir)
                self.assertEqual(len(loaded), 1)
                self.assertEqual(loaded[0]["payload"]["content"], "active source")
        ledger_dir = self.root / "meta-non-active-deleted"
        ledger_dir.mkdir()
        captures = [
            {
                "fullname": "alpha",
                "received_at": "2026-02-01T00:00:00Z",
                "payload": {
                    **base_payload,
                    "updated_at": "2026-02-01T00:00:00+00:00",
                },
            },
            {
                "fullname": "alpha",
                "received_at": "2026-02-02T00:00:00Z",
                "meta_payload": {"lifecycle_status": "deleted"},
                "payload": {
                    **base_payload,
                    "content": "non-active source",
                    "updated_at": "2026-02-02T00:00:00+00:00",
                },
            },
        ]
        (ledger_dir / "captures.jsonl").write_text(
            "".join(json.dumps(item) + "\n" for item in captures),
            encoding="utf-8",
        )
        loaded = MODULE.load_owner_ledger_captures(ledger_dir)
        self.assertEqual(len(loaded), 1)
        self.assertEqual(loaded[0]["payload"]["content"], "active source")

    def test_owner_ledger_reads_projected_v1_api_response_directory(self):
        projected = self.root / "projected"
        page_dir = projected / "en" / "pages" / "scp-173"
        page_dir.mkdir(parents=True)
        digest = hashlib.sha256(b"dep-projected").hexdigest()
        api_response = {
            "slug": "scp-173",
            "site": "scp-wiki",
            "source": "projected source",
            "html": "<p>projected</p>",
            "html_capture_method": "xmlrpc-zero-extra",
            "dependency_digest": f"sha256:{digest}",
            "meta": {
                "title": "SCP-173",
                "created_at": "2026-01-01T00:00:00+00:00",
                "updated_at": "2026-02-01T00:00:00+00:00",
                "created_by": "alice",
                "updated_by": "bob",
                "tags": ["tag"],
                "rating": 5,
                "revisions": 3,
                "parent_fullname": None,
                "children": 0,
                "comments": 0,
                "commented_at": None,
                "commented_by": None,
            },
            "owner_run_id": "owner-run-9",
            "transport": "xmlrpc",
        }
        (page_dir / "api-response.json").write_text(
            json.dumps(api_response), encoding="utf-8"
        )
        branch_root = projected / "en"
        loaded = MODULE.load_owner_ledger_captures(
            branch_root, slugs=["scp-173"], branch="en", site="scp-wiki"
        )
        self.assertEqual(len(loaded), 1)
        payload = loaded[0]["payload"]
        self.assertEqual(payload["fullname"], "scp-173")
        self.assertEqual(payload["content"], "projected source")
        self.assertEqual(payload["html"], "<p>projected</p>")
        self.assertEqual(payload["html_capture_method"], "xmlrpc-zero-extra")
        self.assertEqual(payload["dependency_digest"], f"sha256:{digest}")
        self.assertEqual(loaded[0]["transport"], "xmlrpc")
        output_dir = self.root / "out-projected"
        with mock.patch.object(
            MODULE,
            "fetch_captures",
            side_effect=AssertionError("owner ledger must not crawl Wikidot"),
        ):
            code = MODULE.main(
                [
                    "--site",
                    "scp-wiki",
                    "--branch",
                    "en",
                    "--slug",
                    "scp-173",
                    "--output-dir",
                    str(output_dir),
                    "--from-owner-ledger",
                    str(branch_root),
                ]
            )
        self.assertEqual(code, 0)
        summary = json.loads((output_dir / "capture-summary.json").read_text())
        self.assertEqual(summary["transport"], "owner-ledger")

    def test_owner_ledger_reads_db_watermark_from_branch_sync_state(self):
        v2_root = self.root / "v2-watermark"
        v2_root.mkdir()
        db_path = create_v2_owner_db(
            v2_root / "en.sqlite",
            pages=[
                {
                    "slug": "older-page",
                    "entity_id": "aaaaaaaa-1111-1111-1111-111111111111",
                    "source": "older source",
                    "html": "<p>older</p>",
                    "capture_method": "xmlrpc-zero-extra",
                    "dependency_digest": hashlib.sha256(b"older").hexdigest(),
                    "updated_at": "2025-05-01T00:00:00+00:00",
                    "created_at": "2025-04-01T00:00:00+00:00",
                    "title": "Older",
                },
                {
                    "slug": "component:helper",
                    "entity_id": "bbbbbbbb-1111-1111-1111-111111111111",
                    "source": "helper source",
                    "html": "<p>helper</p>",
                    "capture_method": "xmlrpc-zero-extra",
                    "dependency_digest": hashlib.sha256(b"helper").hexdigest(),
                    "updated_at": "2026-06-01T00:00:00+00:00",
                    "html_captured_at": "2026-12-15T00:00:00+00:00",
                    "created_at": "2026-01-01T00:00:00+00:00",
                    "title": "Helper",
                },
                {
                    "slug": "alpha",
                    "entity_id": "cccccccc-1111-1111-1111-111111111111",
                    "source": "alpha source",
                    "html": "<p>alpha</p>",
                    "capture_method": "xmlrpc-zero-extra",
                    "dependency_digest": hashlib.sha256(b"alpha").hexdigest(),
                    "updated_at": "2026-12-31T10:00:00+00:00",
                    "created_at": "2026-01-01T00:00:00+00:00",
                    "title": "Alpha",
                },
            ],
        )
        self.assertEqual(
            MODULE.load_owner_ledger_watermark(db_path, "en"),
            "2026-12-31T10:00:00+00:00",
        )
        output_dir = self.root / "out-watermark"
        with mock.patch.object(
            MODULE,
            "fetch_captures",
            side_effect=AssertionError("owner ledger must not crawl Wikidot"),
        ):
            code = MODULE.main(
                [
                    "--site",
                    "scp-wiki",
                    "--branch",
                    "en",
                    "--output-dir",
                    str(output_dir),
                    "--from-owner-ledger",
                    str(db_path),
                ]
            )
        self.assertEqual(code, 0)
        records = [
            json.loads(line)
            for line in (output_dir / "captures.jsonl").read_text().splitlines()
        ]
        self.assertEqual(
            [record["fullname"] for record in records],
            ["alpha", "component:helper", "older-page"],
        )
        summary = json.loads((output_dir / "capture-summary.json").read_text())
        self.assertEqual(
            summary["owner_ledger_watermark"], "2026-12-31T10:00:00+00:00"
        )

    def test_owner_ledger_with_tombstoned_max_updated_exports_all_active_pages(self):
        v2_root = self.root / "v2-tombstone"
        v2_root.mkdir()
        db_path = create_v2_owner_db(
            v2_root / "en.sqlite",
            pages=[
                {
                    "slug": "older-page",
                    "entity_id": "aaaaaaaa-2222-2222-2222-222222222222",
                    "source": "older source",
                    "html": "<p>older</p>",
                    "capture_method": "xmlrpc-zero-extra",
                    "updated_at": "2025-05-01T00:00:00+00:00",
                },
                {
                    "slug": "reverse-dep",
                    "entity_id": "bbbbbbbb-2222-2222-2222-222222222222",
                    "source": "reverse source",
                    "html": "<p>reverse</p>",
                    "capture_method": "xmlrpc-zero-extra",
                    "updated_at": "2026-06-01T00:00:00+00:00",
                    "html_captured_at": "2026-12-20T00:00:00+00:00",
                },
                {
                    "slug": "newest",
                    "entity_id": "cccccccc-2222-2222-2222-222222222222",
                    "source": "newest source",
                    "html": "<p>newest</p>",
                    "capture_method": "xmlrpc-zero-extra",
                    "updated_at": "2026-12-31T10:00:00+00:00",
                },
                {
                    "slug": "deleted:gone",
                    "entity_id": "dddddddd-2222-2222-2222-222222222222",
                    "source": "tombstoned source",
                    "html": "<p>gone</p>",
                    "capture_method": "xmlrpc-zero-extra",
                    "updated_at": "2027-01-01T00:00:00+00:00",
                    "tombstoned_at": "2027-01-01T00:00:00+00:00",
                },
            ],
        )
        output_dir = self.root / "out-tombstone"
        with mock.patch.object(
            MODULE,
            "fetch_captures",
            side_effect=AssertionError("owner ledger must not crawl Wikidot"),
        ):
            code = MODULE.main(
                [
                    "--site",
                    "scp-wiki",
                    "--branch",
                    "en",
                    "--output-dir",
                    str(output_dir),
                    "--from-owner-ledger",
                    str(db_path),
                ]
            )
        self.assertEqual(code, 0)
        records = [
            json.loads(line)
            for line in (output_dir / "captures.jsonl").read_text().splitlines()
        ]
        self.assertEqual(
            [record["fullname"] for record in records],
            ["newest", "older-page", "reverse-dep"],
        )

    def test_owner_ledger_explicit_since_uses_max_of_updated_html_and_observed(self):
        v2_root = self.root / "v2-since"
        v2_root.mkdir()
        db_path = create_v2_owner_db(
            v2_root / "en.sqlite",
            pages=[
                {
                    "slug": "stale",
                    "entity_id": "aaaaaaaa-3333-3333-3333-333333333333",
                    "source": "stale source",
                    "html": "<p>stale</p>",
                    "capture_method": "xmlrpc-zero-extra",
                    "updated_at": "2025-05-01T00:00:00+00:00",
                    "html_captured_at": "2025-05-02T00:00:00+00:00",
                    "observed_at": "2025-05-03T00:00:00+00:00",
                },
                {
                    "slug": "html-recaptured",
                    "entity_id": "bbbbbbbb-3333-3333-3333-333333333333",
                    "source": "recaptured source",
                    "html": "<p>recaptured</p>",
                    "capture_method": "xmlrpc-zero-extra",
                    "updated_at": "2026-06-01T00:00:00+00:00",
                    "html_captured_at": "2026-11-10T00:00:00+00:00",
                },
                {
                    "slug": "html-backfilled",
                    "entity_id": "cccccccc-3333-3333-3333-333333333333",
                    "source": "backfilled source",
                    "html": None,
                    "capture_method": None,
                    "updated_at": "2026-07-01T00:00:00+00:00",
                    "observed_at": "2026-11-20T00:00:00+00:00",
                },
                {
                    "slug": "newest",
                    "entity_id": "dddddddd-3333-3333-3333-333333333333",
                    "source": "newest source",
                    "html": "<p>newest</p>",
                    "capture_method": "xmlrpc-zero-extra",
                    "updated_at": "2026-12-31T10:00:00+00:00",
                },
            ],
        )
        captured = MODULE.load_owner_ledger_captures(
            db_path, since="2026-11-01T00:00:00Z"
        )
        self.assertEqual(
            [item["fullname"] for item in captured],
            ["html-backfilled", "html-recaptured", "newest"],
        )
        output_dir = self.root / "out-since"
        with mock.patch.object(
            MODULE,
            "fetch_captures",
            side_effect=AssertionError("owner ledger must not crawl Wikidot"),
        ):
            code = MODULE.main(
                [
                    "--site",
                    "scp-wiki",
                    "--branch",
                    "en",
                    "--output-dir",
                    str(output_dir),
                    "--from-owner-ledger",
                    str(db_path),
                    "--since",
                    "2026-11-01T00:00:00Z",
                ]
            )
        self.assertEqual(code, 0)
        records = [
            json.loads(line)
            for line in (output_dir / "captures.jsonl").read_text().splitlines()
        ]
        self.assertEqual(
            [record["fullname"] for record in records],
            ["html-backfilled", "html-recaptured", "newest"],
        )

    def test_live_capture_acquires_and_releases_lease_and_writes_request_ledger(self):
        observed = {}

        def fake_fetch(site_name, slugs, checkout, **kwargs):
            observed["lease"] = json.loads(self.lease_file.read_text(encoding="utf-8"))
            kwargs["request_ledger"](
                {
                    "event": "request",
                    "method": "pages.get_page_contents",
                    "target": ["alpha"],
                }
            )
            kwargs["request_ledger"](
                {
                    "event": "operation",
                    "method": "pages.get_page_contents",
                    "target": ["alpha"],
                }
            )
            kwargs["lease_heartbeat"]()
            return []

        with mock.patch.object(MODULE, "fetch_captures", side_effect=fake_fetch):
            code = MODULE.main(self.base_args() + ["--slug", "alpha"])
        self.assertEqual(code, 0)
        lease = observed["lease"]
        self.assertEqual(lease["schema_version"], 1)
        self.assertEqual(lease["lease_key"], "wikidot-acquisition:en")
        self.assertEqual(lease["branch"], "en")
        self.assertEqual(lease["site"], "scp-wiki")
        self.assertEqual(lease["owner"], "capture-pages-wikidot-py.py")
        self.assertEqual(lease["pid"], os.getpid())
        self.assertEqual(lease["status"], "active")
        for field in ("run_id", "acquired_at", "heartbeat_at", "expires_at"):
            self.assertTrue(lease[field])
        self.assertFalse(
            MODULE.acquisition_lease_status(self.lease_file, branch="en")[0]
        )
        released = json.loads(self.lease_file.read_text(encoding="utf-8"))
        self.assertEqual(released["status"], "released")
        ledger_path = self.output_dir / "request-ledger.ndjson"
        rows = [
            json.loads(line)
            for line in ledger_path.read_text(encoding="utf-8").splitlines()
        ]
        self.assertEqual([row["event"] for row in rows], ["request", "operation"])
        self.assertEqual(rows[0]["run_id"], lease["run_id"])
        self.assertEqual(rows[0]["branch"], "en")
        self.assertEqual(rows[0]["site"], "scp-wiki")
        summary = json.loads(
            (self.output_dir / "capture-summary.json").read_text()
        )
        self.assertEqual(summary["request_ledger_file"], str(ledger_path))

    def test_acquisition_lease_is_host_wide_and_acquire_release(self):
        now = datetime(2027, 1, 1, tzinfo=timezone.utc)
        canonical = self.root / "canonical-lease.json"
        canonical.write_text(
            json.dumps(
                {
                    "schema_version": 1,
                    "lease_key": "wikidot-acquisition:en",
                    "branch": "en",
                    "site": "scp-wiki",
                    "run_id": "run-en",
                    "owner": "delta_ingest.py",
                    "pid": os.getpid(),
                    "status": "active",
                    "acquired_at": now.isoformat(),
                    "heartbeat_at": now.isoformat(),
                    "expires_at": (now + timedelta(hours=1)).isoformat(),
                }
            ),
            encoding="utf-8",
        )
        self.assertTrue(
            MODULE.acquisition_lease_status(canonical, now=now, branch="en")[0]
        )
        self.assertTrue(
            MODULE.acquisition_lease_status(canonical, now=now, branch="jp")[0]
        )
        global_lease = self.root / "global-lease.json"
        global_lease.write_text(
            json.dumps(
                {
                    "schema_version": 1,
                    "status": "active",
                    "run_id": "global-run",
                    "pid": os.getpid(),
                    "expires_at": (now + timedelta(hours=1)).isoformat(),
                }
            ),
            encoding="utf-8",
        )
        self.assertTrue(
            MODULE.acquisition_lease_status(global_lease, now=now, branch="jp")[0]
        )
        acquired_path = self.root / "acquired.json"
        record = MODULE.acquire_acquisition_lease(
            acquired_path,
            branch="en",
            site="scp-wiki",
            run_id="capture-run-1",
            now=now,
        )
        self.assertEqual(record["lease_key"], "wikidot-acquisition:en")
        self.assertEqual(record["status"], "active")
        with self.assertRaisesRegex(RuntimeError, "acquisition lease is active"):
            MODULE.acquire_acquisition_lease(
                acquired_path, branch="en", site="scp-wiki", now=now
            )
        with self.assertRaisesRegex(RuntimeError, "acquisition lease is active"):
            MODULE.acquire_acquisition_lease(
                acquired_path, branch="jp", site="scp-wiki", now=now
            )
        heartbeated = MODULE.heartbeat_acquisition_lease(
            acquired_path, record, now=now + timedelta(minutes=10)
        )
        self.assertEqual(
            MODULE._parse_utc_timestamp(heartbeated["expires_at"], "expires"),
            now + timedelta(minutes=10) + timedelta(seconds=MODULE.LEASE_TTL_SECONDS),
        )
        self.assertTrue(MODULE.release_acquisition_lease(acquired_path, record))
        self.assertFalse(
            MODULE.acquisition_lease_status(acquired_path, now=now, branch="en")[0]
        )

    def test_cross_branch_owner_lease_refuses_live_crawl_without_touching_lease(self):
        shared_lease = self.root / "wikidot-acquisition-lease.json"
        lease_bytes = (
            json.dumps(
                {
                    "schema_version": 1,
                    "lease_key": "wikidot-acquisition:es",
                    "branch": "es",
                    "site": "scp-wiki",
                    "run_id": "delta-ingest-es-run",
                    "owner": "delta_ingest.py",
                    "pid": os.getpid(),
                    "status": "active",
                    "acquired_at": "2026-12-31T09:00:00+00:00",
                    "heartbeat_at": "2026-12-31T09:30:00+00:00",
                    "expires_at": (
                        datetime.now(timezone.utc) + timedelta(hours=1)
                    ).isoformat(),
                },
                indent=2,
                sort_keys=True,
            )
            + "\n"
        ).encode("utf-8")
        shared_lease.write_bytes(lease_bytes)
        live_output = self.root / "out-cross-branch"
        with mock.patch.dict(
            MODULE.os.environ,
            {"WIKIDOT_ACQUISITION_LEASE_FILE": str(shared_lease)},
        ), mock.patch.object(MODULE, "fetch_captures") as fetch:
            with mock.patch.object(MODULE.sys, "stderr", io.StringIO()) as stderr:
                code = MODULE.main(
                    [
                        "--site",
                        "scp-wiki",
                        "--branch",
                        "en",
                        "--slug",
                        "scp-173",
                        "--output-dir",
                        str(live_output),
                        "--watermark-file",
                        str(self.watermark_file),
                        "--wikidot-py-checkout",
                        str(self.checkout),
                    ]
                )
        self.assertEqual(code, 2)
        self.assertFalse(fetch.called)
        self.assertIn("acquisition lease is active", stderr.getvalue())
        self.assertIn("delta-ingest-es-run", stderr.getvalue())
        self.assertEqual(shared_lease.read_bytes(), lease_bytes)
        self.assertFalse(live_output.exists())
        self.assertFalse((shared_lease.parent / f"{shared_lease.name}.lock").exists())

    def test_default_acquisition_lease_file_handles_empty_env_override(self):
        default_path = Path.home() / ".local/state/wikijump/wikidot-acquisition-lease.json"
        for override in (None, "", "   "):
            env = dict(MODULE.os.environ)
            if override is None:
                env.pop(MODULE.ACQUISITION_LEASE_ENV, None)
            else:
                env[MODULE.ACQUISITION_LEASE_ENV] = override
            with mock.patch.dict(MODULE.os.environ, env, clear=True):
                self.assertEqual(MODULE.default_acquisition_lease_file(), default_path)
        with mock.patch.dict(
            MODULE.os.environ,
            {MODULE.ACQUISITION_LEASE_ENV: f"  {self.root / 'lease.json'}  "},
        ):
            self.assertEqual(
                MODULE.default_acquisition_lease_file(), self.root / "lease.json"
            )

    def test_acquire_acquisition_lease_writes_atomically_in_same_directory(self):
        lease_path = self.root / "atomic" / "lease.json"
        real_replace = os.replace
        replacements = []

        def spy_replace(source, destination):
            temporary = Path(source)
            target = Path(destination)
            self.assertEqual(temporary.parent, lease_path.parent)
            self.assertEqual(target, lease_path)
            self.assertEqual(json.loads(temporary.read_text(encoding="utf-8"))["status"], "active")
            replacements.append((temporary, target))
            return real_replace(source, destination)

        with mock.patch.object(MODULE.os, "replace", side_effect=spy_replace):
            record = MODULE.acquire_acquisition_lease(
                lease_path,
                branch="en",
                site="scp-wiki",
                run_id="atomic-run",
            )
        self.assertEqual(len(replacements), 1)
        self.assertEqual(json.loads(lease_path.read_text(encoding="utf-8"))["run_id"], record["run_id"])
        self.assertEqual(
            set(lease_path.parent.iterdir()),
            {lease_path, lease_path.with_name("lease.json.lock")},
        )

    def test_dead_pid_active_store_lease_blocks_live_crawl(self):
        dead_pid = 999999
        with self.assertRaises(ProcessLookupError):
            os.kill(dead_pid, 0)
        shared_lease = self.root / "wikidot-acquisition-lease.json"
        lease_bytes = (
            json.dumps(
                {
                    "schema_version": 1,
                    "lease_key": "wikidot-acquisition:es",
                    "branch": "es",
                    "site": "scp-wiki",
                    "run_id": "delta-ingest-es-dead-pid",
                    "owner": "scp-wiki-translation:delta_ingest",
                    "pid": dead_pid,
                    "status": "active",
                    "acquired_at": "2026-12-31T09:00:00+00:00",
                    "heartbeat_at": "2026-12-31T09:30:00+00:00",
                    "expires_at": (
                        datetime.now(timezone.utc) + timedelta(hours=1)
                    ).isoformat(),
                },
                indent=2,
                sort_keys=True,
            )
            + "\n"
        ).encode("utf-8")
        shared_lease.write_bytes(lease_bytes)
        live_output = self.root / "out-dead-pid"
        with mock.patch.dict(
            MODULE.os.environ,
            {"WIKIDOT_ACQUISITION_LEASE_FILE": str(shared_lease)},
        ), mock.patch.object(MODULE, "fetch_captures") as fetch:
            with mock.patch.object(MODULE.sys, "stderr", io.StringIO()) as stderr:
                code = MODULE.main(
                    [
                        "--site",
                        "scp-wiki",
                        "--branch",
                        "en",
                        "--slug",
                        "scp-173",
                        "--output-dir",
                        str(live_output),
                        "--watermark-file",
                        str(self.watermark_file),
                        "--wikidot-py-checkout",
                        str(self.checkout),
                    ]
                )
        self.assertEqual(code, 2)
        self.assertFalse(fetch.called)
        self.assertIn("acquisition lease is active", stderr.getvalue())
        self.assertIn("scp-wiki-translation:delta_ingest", stderr.getvalue())
        self.assertEqual(shared_lease.read_bytes(), lease_bytes)
        self.assertFalse(live_output.exists())

    def test_heartbeat_and_release_require_matching_lease_key_run_id_and_holder_token(self):
        now = datetime(2027, 1, 1, tzinfo=timezone.utc)
        lease_path = self.root / "ownership.json"
        record = MODULE.acquire_acquisition_lease(
            lease_path,
            branch="en",
            site="scp-wiki",
            run_id="owner-run-1",
            now=now,
        )
        original = lease_path.read_bytes()
        mismatched_key = dict(record, lease_key="wikidot-acquisition:jp")
        mismatched_run = dict(record, run_id="owner-run-2")
        mismatched_token = dict(record, holder_token="translation-holder-token")
        for wrong in (mismatched_key, mismatched_run, mismatched_token):
            with self.assertRaisesRegex(RuntimeError, "no longer owned by this run"):
                MODULE.heartbeat_acquisition_lease(
                    lease_path, wrong, now=now + timedelta(minutes=5)
                )
            self.assertFalse(MODULE.release_acquisition_lease(lease_path, wrong))
            self.assertEqual(lease_path.read_bytes(), original)
        heartbeated = MODULE.heartbeat_acquisition_lease(
            lease_path, record, now=now + timedelta(minutes=10)
        )
        self.assertEqual(
            MODULE._parse_utc_timestamp(heartbeated["expires_at"], "expires"),
            now + timedelta(minutes=10) + timedelta(seconds=MODULE.LEASE_TTL_SECONDS),
        )
        self.assertTrue(MODULE.release_acquisition_lease(lease_path, record))
        self.assertFalse(MODULE.acquisition_lease_status(lease_path, now=now)[0])

    def test_stale_wikijump_record_cannot_adopt_or_release_translation_holder_lease(self):
        lease_path = self.root / "shared-ownership.json"
        expired_now = datetime(2026, 1, 1, tzinfo=timezone.utc)
        stale = MODULE.acquire_acquisition_lease(
            lease_path,
            branch="en",
            site="scp-wiki",
            run_id="shared-run-1",
            now=expired_now,
        )
        translation_now = datetime(2027, 1, 1, tzinfo=timezone.utc)
        translation_record = {
            "schema_version": 1,
            "lease_key": stale["lease_key"],
            "branch": "en",
            "site": "scp-wiki",
            "run_id": stale["run_id"],
            "owner": "scp-wiki-translation:delta_ingest",
            "pid": 4242,
            "holder_token": "fresh-translation-holder-token",
            "status": "active",
            "acquired_at": translation_now.isoformat(),
            "heartbeat_at": translation_now.isoformat(),
            "expires_at": (translation_now + timedelta(hours=1)).isoformat(),
        }
        self.assertNotEqual(stale["holder_token"], translation_record["holder_token"])
        lease_path.write_text(
            json.dumps(translation_record, indent=2, sort_keys=True) + "\n",
            encoding="utf-8",
        )
        original = lease_path.read_bytes()
        with self.assertRaisesRegex(RuntimeError, "no longer owned by this run"):
            MODULE.heartbeat_acquisition_lease(
                lease_path, stale, now=translation_now + timedelta(minutes=5)
            )
        self.assertEqual(lease_path.read_bytes(), original)
        self.assertFalse(MODULE.release_acquisition_lease(lease_path, stale))
        self.assertEqual(lease_path.read_bytes(), original)
        current = json.loads(lease_path.read_text(encoding="utf-8"))
        self.assertEqual(current["holder_token"], translation_record["holder_token"])
        self.assertEqual(current["status"], "active")
        with self.assertRaisesRegex(RuntimeError, "acquisition lease is active"):
            MODULE.acquire_acquisition_lease(
                lease_path,
                branch="jp",
                site="scp-jp",
                run_id="other-branch-run",
                now=translation_now + timedelta(minutes=10),
            )
        self.assertEqual(lease_path.read_bytes(), original)

    def test_default_acquisition_lease_file_expands_user(self):
        with mock.patch.dict(
            MODULE.os.environ,
            {MODULE.ACQUISITION_LEASE_ENV: "  ~/state/wikidot-acquisition-lease.json  "},
        ):
            self.assertEqual(
                MODULE.default_acquisition_lease_file(),
                Path.home() / "state/wikidot-acquisition-lease.json",
            )

    def test_acquire_cleans_matching_lease_when_directory_fsync_fails(self):
        lease_path = self.root / "lease-fsync.json"
        real_fsync = MODULE._fsync_directory
        failed = {"done": False}

        def flaky_fsync(path):
            if not failed["done"] and lease_path.exists():
                failed["done"] = True
                raise OSError("directory fsync failed")
            return real_fsync(path)

        with mock.patch.object(MODULE, "_fsync_directory", side_effect=flaky_fsync):
            with self.assertRaisesRegex(OSError, "directory fsync failed"):
                MODULE.acquire_acquisition_lease(
                    lease_path,
                    branch="en",
                    site="scp-wiki",
                    run_id="partial-run",
                )
        self.assertFalse(lease_path.exists())
        record = MODULE.acquire_acquisition_lease(
            lease_path,
            branch="en",
            site="scp-wiki",
            run_id="retry-run",
        )
        self.assertEqual(record["run_id"], "retry-run")
        self.assertEqual(
            json.loads(lease_path.read_text(encoding="utf-8"))["run_id"],
            "retry-run",
        )

    def test_acquire_fsync_failure_does_not_delete_foreign_lease(self):
        lease_path = self.root / "lease-foreign.json"
        real_write = MODULE._atomic_write_json
        foreign = {
            "schema_version": 1,
            "lease_key": "wikidot-acquisition:en",
            "branch": "en",
            "site": "scp-wiki",
            "run_id": "foreign-run",
            "owner": "other",
            "pid": os.getpid(),
            "holder_token": "foreign-token",
            "status": "active",
            "acquired_at": "2026-03-01T00:00:00+00:00",
            "heartbeat_at": "2026-03-01T00:00:00+00:00",
            "expires_at": (datetime.now(timezone.utc) + timedelta(hours=1)).isoformat(),
        }

        def write_then_replace(path, record):
            real_write(path, record)
            path.write_text(json.dumps(foreign, indent=2, sort_keys=True) + "\n", encoding="utf-8")
            raise OSError("directory fsync failed")

        with mock.patch.object(MODULE, "_atomic_write_json", side_effect=write_then_replace):
            with self.assertRaisesRegex(OSError, "directory fsync failed"):
                MODULE.acquire_acquisition_lease(
                    lease_path,
                    branch="en",
                    site="scp-wiki",
                    run_id="partial-run",
                )
        kept = json.loads(lease_path.read_text(encoding="utf-8"))
        self.assertEqual(kept["run_id"], "foreign-run")
        self.assertEqual(kept["holder_token"], "foreign-token")

    def test_main_acquire_fsync_failure_allows_retry(self):
        self.watermark_file.write_text(
            json.dumps(
                {
                    "schema_version": 1,
                    "sites": {"scp-wiki": {"watermark": "2026-03-01T00:00:00Z"}},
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
        real_fsync = MODULE._fsync_directory
        failed = {"done": False}

        def flaky_fsync(path):
            if not failed["done"] and self.lease_file.exists():
                failed["done"] = True
                raise OSError("directory fsync failed")
            return real_fsync(path)

        with mock.patch.object(MODULE, "_fsync_directory", side_effect=flaky_fsync), mock.patch.object(
            MODULE, "fetch_captures", return_value=captures
        ) as fetch:
            with mock.patch.object(MODULE.sys, "stderr", io.StringIO()):
                first = MODULE.main(self.base_args())
            self.assertEqual(first, 2)
            self.assertFalse(fetch.called)
            self.assertFalse(self.lease_file.exists())
            second = MODULE.main(self.base_args())
        self.assertEqual(second, 0)
        self.assertTrue(fetch.called)

    def test_main_fsyncs_new_output_directory_parents_before_watermark(self):
        nested_output = self.root / "fresh" / "nested" / "out"
        self.watermark_file.write_text(
            json.dumps(
                {
                    "schema_version": 1,
                    "sites": {"scp-wiki": {"watermark": "2026-03-01T00:00:00Z"}},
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
        fsynced: list[Path] = []
        real_fsync = MODULE._fsync_directory
        real_update = MODULE.update_local_watermark

        def spy_fsync(path):
            fsynced.append(Path(path).resolve())
            return real_fsync(path)

        def checking_update(*args, **kwargs):
            self.assertIn(nested_output.resolve(), fsynced)
            self.assertIn((self.root / "fresh" / "nested").resolve(), fsynced)
            self.assertIn((self.root / "fresh").resolve(), fsynced)
            self.assertIn(self.root.resolve(), fsynced)
            return real_update(*args, **kwargs)

        args = self.base_args()
        args[args.index(str(self.output_dir))] = str(nested_output)
        with mock.patch.object(MODULE, "fetch_captures", return_value=captures), mock.patch.object(
            MODULE, "_fsync_directory", side_effect=spy_fsync
        ), mock.patch.object(MODULE, "update_local_watermark", side_effect=checking_update):
            code = MODULE.main(args)
        self.assertEqual(code, 0)
        self.assertTrue((nested_output / "captures.jsonl").is_file())

    def test_main_refuses_commit_when_lease_ownership_is_lost(self):
        original_watermark = (
            json.dumps(
                {
                    "schema_version": 1,
                    "sites": {"scp-wiki": {"watermark": "2026-03-01T00:00:00Z"}},
                }
            )
            + "\n"
        )
        self.watermark_file.write_text(original_watermark, encoding="utf-8")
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

        def steal_lease(*_args, **_kwargs):
            stolen = {
                "schema_version": 1,
                "lease_key": "wikidot-acquisition:en",
                "branch": "en",
                "site": "scp-wiki",
                "run_id": "takeover-run",
                "owner": "other",
                "pid": os.getpid(),
                "holder_token": "takeover-token",
                "status": "active",
                "acquired_at": "2026-03-05T00:00:00+00:00",
                "heartbeat_at": "2026-03-05T00:00:00+00:00",
                "expires_at": (datetime.now(timezone.utc) + timedelta(hours=1)).isoformat(),
            }
            self.lease_file.write_text(
                json.dumps(stolen, indent=2, sort_keys=True) + "\n",
                encoding="utf-8",
            )
            return captures

        with mock.patch.object(MODULE, "fetch_captures", side_effect=steal_lease):
            with mock.patch.object(MODULE.sys, "stderr", io.StringIO()) as stderr:
                code = MODULE.main(self.base_args())
        self.assertEqual(code, 2)
        self.assertIn("no longer owned by this run", stderr.getvalue())
        self.assertFalse((self.output_dir / "captures.jsonl").exists())
        self.assertEqual(self.watermark_file.read_text(encoding="utf-8"), original_watermark)
        kept = json.loads(self.lease_file.read_text(encoding="utf-8"))
        self.assertEqual(kept["run_id"], "takeover-run")
        self.assertEqual(kept["status"], "active")

    def test_main_holds_acquisition_lock_across_output_and_watermark(self):
        self.watermark_file.write_text(
            json.dumps(
                {
                    "schema_version": 1,
                    "sites": {"scp-wiki": {"watermark": "2026-03-01T00:00:00Z"}},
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
        lock_path = self.lease_file.with_name(f"{self.lease_file.name}.lock")
        held_during: list[str] = []
        real_write = MODULE._write_capture_outputs
        real_update = MODULE.update_local_watermark
        real_release = MODULE.release_acquisition_lease

        def assert_lock_held(label: str) -> None:
            with lock_path.open("a+", encoding="utf-8") as handle:
                with self.assertRaises(BlockingIOError):
                    fcntl.flock(handle.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
            held_during.append(label)

        def checking_write(*args, **kwargs):
            assert_lock_held("write")
            return real_write(*args, **kwargs)

        def checking_update(*args, **kwargs):
            assert_lock_held("watermark")
            return real_update(*args, **kwargs)

        def checking_release(*args, **kwargs):
            with lock_path.open("a+", encoding="utf-8") as handle:
                fcntl.flock(handle.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
                fcntl.flock(handle.fileno(), fcntl.LOCK_UN)
            held_during.append("release")
            return real_release(*args, **kwargs)

        with mock.patch.object(MODULE, "fetch_captures", return_value=captures), mock.patch.object(
            MODULE, "_write_capture_outputs", side_effect=checking_write
        ), mock.patch.object(
            MODULE, "update_local_watermark", side_effect=checking_update
        ), mock.patch.object(
            MODULE, "release_acquisition_lease", side_effect=checking_release
        ):
            code = MODULE.main(self.base_args())
        self.assertEqual(code, 0)
        self.assertEqual(held_during, ["write", "watermark", "release"])

    def _latest_export_manifest(self, export_root: Path) -> dict[str, Any]:
        manifests = sorted((export_root / "en" / "_runs").glob("*/manifest.json"))
        self.assertEqual(len(manifests), 1)
        return json.loads(manifests[0].read_text(encoding="utf-8"))

    def test_owner_ledger_verified_empty_html_exports_cleanly(self):
        db_path = create_v2_owner_db(
            self.root / "empty-html.sqlite",
            pages=[
                {
                    "slug": "theme:ct-dark",
                    "entity_id": "aaaaaaaa-4444-4444-4444-444444444444",
                    "source": "[[module CSS]]\n.foo { color: red; }\n[[/module]]",
                    "html": "",
                    "capture_method": "single-page-get",
                    "updated_at": "2026-06-01T00:00:00+00:00",
                },
                {
                    "slug": "fragment:halaman-depan-loginissue",
                    "entity_id": "bbbbbbbb-4444-4444-4444-444444444444",
                    "source": "[!-- comment --]",
                    "html": "\n",
                    "capture_method": "xmlrpc-zero-extra",
                    "updated_at": "2026-06-01T00:00:00+00:00",
                },
            ],
        )
        loaded = MODULE.load_owner_ledger_captures(db_path, branch="en")
        payloads = {item["fullname"]: item["payload"] for item in loaded}
        self.assertEqual(payloads["theme:ct-dark"]["html"], "")
        self.assertEqual(payloads["theme:ct-dark"]["html_capture_method"], "single-page-get")
        self.assertEqual(payloads["fragment:halaman-depan-loginissue"]["html"], "\n")
        export_root = self.root / "export-empty"
        with mock.patch.object(
            MODULE,
            "fetch_captures",
            side_effect=AssertionError("owner ledger must not crawl Wikidot"),
        ):
            code = MODULE.main(
                [
                    "--site", "scp-wiki",
                    "--branch", "en",
                    "--output-dir", str(self.root / "out-empty"),
                    "--from-owner-ledger", str(db_path),
                    "--export-root", str(export_root),
                ]
            )
        self.assertEqual(code, 0)
        manifest = self._latest_export_manifest(export_root)
        self.assertEqual(manifest["counts"]["pages_not_exportable"], 0)
        self.assertEqual(manifest["counts"]["pages_committed"], 2)
        self.assertEqual(
            (export_root / "en" / "pages" / "theme:ct-dark" / "html.xmlrpc.html").read_text(
                encoding="utf-8"
            ),
            "",
        )
        self.assertEqual(
            (
                export_root / "en" / "pages" / "fragment:halaman-depan-loginissue" / "html.xmlrpc.html"
            ).read_text(encoding="utf-8"),
            "\n",
        )

    def test_owner_ledger_missing_or_unverified_page_html_is_not_exported(self):
        db_path = create_v2_owner_db(
            self.root / "missing-html.sqlite",
            pages=[
                {
                    "slug": "scp-173",
                    "entity_id": "cccccccc-4444-4444-4444-444444444444",
                    "source": "captured source",
                    "html": "<p>captured</p>",
                    "capture_method": "single-page-get",
                    "updated_at": "2026-06-01T00:00:00+00:00",
                },
                {
                    "slug": "fragment:uncaptured",
                    "entity_id": "dddddddd-4444-4444-4444-444444444444",
                    "source": "metadata only",
                    "html": None,
                    "updated_at": "2026-06-01T00:00:00+00:00",
                },
            ],
        )
        loaded = MODULE.load_owner_ledger_captures(db_path, branch="en")
        payloads = {item["fullname"]: item["payload"] for item in loaded}
        self.assertIsNone(payloads["fragment:uncaptured"]["html"])
        self.assertIsNone(payloads["fragment:uncaptured"]["html_capture_method"])
        export_root = self.root / "export-missing"
        with mock.patch.object(
            MODULE,
            "fetch_captures",
            side_effect=AssertionError("owner ledger must not crawl Wikidot"),
        ):
            code = MODULE.main(
                [
                    "--site", "scp-wiki",
                    "--branch", "en",
                    "--output-dir", str(self.root / "out-missing"),
                    "--from-owner-ledger", str(db_path),
                    "--export-root", str(export_root),
                ]
            )
        self.assertEqual(code, 0)
        manifest = self._latest_export_manifest(export_root)
        self.assertEqual(manifest["counts"]["pages_committed"], 1)
        self.assertEqual(manifest["counts"]["pages_not_exportable"], 1)
        self.assertTrue((export_root / "en" / "pages" / "scp-173" / "html.xmlrpc.html").is_file())
        self.assertFalse((export_root / "en" / "pages" / "fragment:uncaptured").exists())

    def test_owner_ledger_empty_html_capture_method_is_not_exported(self):
        db_path = create_v2_owner_db(
            self.root / "empty-method.sqlite",
            pages=[
                {
                    "slug": "scp-173",
                    "entity_id": "cccccccc-4444-4444-4444-444444444444",
                    "source": "captured source",
                    "html": "<p>captured</p>",
                    "capture_method": "single-page-get",
                    "updated_at": "2026-06-01T00:00:00+00:00",
                },
                {
                    "slug": "fragment:empty-method",
                    "entity_id": "eeeeeeee-4444-4444-4444-444444444444",
                    "source": "empty method",
                    "html": "",
                    "capture_method": "",
                    "updated_at": "2026-06-01T00:00:00+00:00",
                },
            ],
        )
        loaded = MODULE.load_owner_ledger_captures(db_path, branch="en")
        payloads = {item["fullname"]: item["payload"] for item in loaded}
        self.assertIsNone(payloads["fragment:empty-method"]["html"])
        self.assertIsNone(payloads["fragment:empty-method"]["html_capture_method"])
        export_root = self.root / "export-empty-method"
        with mock.patch.object(
            MODULE,
            "fetch_captures",
            side_effect=AssertionError("owner ledger must not crawl Wikidot"),
        ):
            code = MODULE.main(
                [
                    "--site", "scp-wiki",
                    "--branch", "en",
                    "--output-dir", str(self.root / "out-empty-method"),
                    "--from-owner-ledger", str(db_path),
                    "--export-root", str(export_root),
                ]
            )
        self.assertEqual(code, 0)
        manifest = self._latest_export_manifest(export_root)
        self.assertEqual(manifest["counts"]["pages_committed"], 1)
        self.assertEqual(manifest["counts"]["pages_not_exportable"], 1)
        self.assertFalse((export_root / "en" / "pages" / "fragment:empty-method").exists())

    def test_owner_ledger_meta_json_empty_html_without_page_html_is_not_exported(self):
        for html_value, slug, entity_id in (
            ("", "fragment:meta-empty-html", "ffffffff-4444-4444-4444-444444444444"),
            ("   ", "fragment:meta-whitespace-html", "99999999-4444-4444-4444-444444444444"),
        ):
            with self.subTest(html=html_value):
                db_path = create_v2_owner_db(
                    self.root / f"{slug.replace(':', '-')}.sqlite",
                    pages=[
                        {
                            "slug": "scp-173",
                            "entity_id": "cccccccc-4444-4444-4444-444444444444",
                            "source": "captured source",
                            "html": "<p>captured</p>",
                            "capture_method": "single-page-get",
                            "updated_at": "2026-06-01T00:00:00+00:00",
                        },
                        {
                            "slug": slug,
                            "entity_id": entity_id,
                            "source": "metadata only",
                            "html": None,
                            "updated_at": "2026-06-01T00:00:00+00:00",
                        },
                    ],
                )
                conn = sqlite3.connect(str(db_path))
                try:
                    meta_row = conn.execute(
                        "SELECT meta_json FROM page_entities WHERE current_slug = ?",
                        (slug,),
                    ).fetchone()
                    meta = json.loads(meta_row[0])
                    meta["html"] = html_value
                    meta["html_capture_method"] = "single-page-get"
                    conn.execute(
                        "UPDATE page_entities SET meta_json = ? WHERE current_slug = ?",
                        (json.dumps(meta), slug),
                    )
                    conn.commit()
                    page_html_row = conn.execute(
                        "SELECT 1 FROM page_html WHERE entity_id = ?",
                        (entity_id,),
                    ).fetchone()
                    self.assertIsNone(page_html_row)
                finally:
                    conn.close()
                loaded = MODULE.load_owner_ledger_captures(db_path, branch="en")
                payloads = {item["fullname"]: item["payload"] for item in loaded}
                self.assertIsNone(payloads[slug]["html"])
                self.assertIsNone(payloads[slug]["html_capture_method"])
                export_root = self.root / f"export-{slug.replace(':', '-')}"
                with mock.patch.object(
                    MODULE,
                    "fetch_captures",
                    side_effect=AssertionError("owner ledger must not crawl Wikidot"),
                ):
                    code = MODULE.main(
                        [
                            "--site", "scp-wiki",
                            "--branch", "en",
                            "--output-dir", str(self.root / f"out-{slug.replace(':', '-')}"),
                            "--from-owner-ledger", str(db_path),
                            "--export-root", str(export_root),
                        ]
                    )
                self.assertEqual(code, 0)
                manifest = self._latest_export_manifest(export_root)
                self.assertEqual(manifest["counts"]["pages_committed"], 1)
                self.assertEqual(manifest["counts"]["pages_not_exportable"], 1)
                self.assertTrue((export_root / "en" / "pages" / "scp-173" / "html.xmlrpc.html").is_file())
                self.assertFalse((export_root / "en" / "pages" / slug).exists())


class ScanWatermarkRebaseTest(unittest.TestCase):
    def test_deleted_max_watermark_fail_closed_full_scan_rebases_for_next_cycle(self):
        deleted_max = "2026-12-31T10:00:00Z"
        max_active = "2026-12-30T12:00:00+00:00"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            checkout = root / "wikidot.py"
            (checkout / "src" / "wikidot").mkdir(parents=True)
            lease_file = root / "lease.json"
            watermark_file = root / "watermark.json"
            watermark_file.write_text(
                json.dumps(
                    {
                        "schema_version": 1,
                        "sites": {
                            "scp-wiki": {
                                "watermark": deleted_max,
                                "max_updated_at": deleted_max,
                                "scan_watermark_updated_at": deleted_max,
                            }
                        },
                    }
                ),
                encoding="utf-8",
            )
            tracker = {}
            base = datetime(2026, 12, 30, 12, 0, 0, tzinfo=timezone.utc)
            candidates = [
                FakeFetchPage(
                    f"page-{index:02d}",
                    source=f"source-{index}",
                    updated_at=(base - timedelta(hours=index)).isoformat(),
                    tracker=tracker,
                )
                for index in range(30)
            ]
            pages = {page.fullname: page for page in candidates}
            patches, _, tracker = FetchCapturesOfflineTest().install_fake_wikidot(
                pages, iter_candidates=candidates, tracker=tracker
            )
            batches = [
                [(page.fullname, page.updated_at) for page in candidates[start:start + 10]]
                for start in range(0, 30, 10)
            ]
            first_plan = {}
            self.assertEqual(
                MODULE.plan_watermarked_slugs(
                    batches, deleted_max, batch_size=10, result=first_plan
                ),
                [page.fullname for page in candidates],
            )
            self.assertTrue(first_plan["full_scan"])
            self.assertTrue(first_plan["ordering_probe_failed"])
            self.assertFalse(first_plan["malformed_timestamp"])
            self.assertEqual(first_plan["max_valid_updated_at"], max_active)

            base_args = [
                "--site", "scp-wiki",
                "--branch", "en",
                "--output-dir", str(root / "out-cycle-1"),
                "--wikidot-py-checkout", str(checkout),
                "--lease-file", str(lease_file),
                "--watermark-file", str(watermark_file),
            ]
            with patches, mock.patch.object(
                MODULE.sys, "path", list(sys.path)
            ), mock.patch.dict(
                MODULE.os.environ,
                {"WIKIDOT_USERNAME": "", "WIKIDOT_PASSWORD": ""},
            ):
                self.assertEqual(MODULE.main(base_args), 0)
                persisted = json.loads(watermark_file.read_text(encoding="utf-8"))
                entry = persisted["sites"]["scp-wiki"]
                self.assertEqual(entry["max_updated_at"], deleted_max)
                self.assertEqual(entry["watermark"], deleted_max)
                self.assertEqual(entry["scan_watermark_updated_at"], max_active)
                self.assertTrue(entry["scan_watermark_verified"])
                self.assertEqual(len(tracker["full_page_gets"]), 30)

                second_args = [
                    "--site", "scp-wiki",
                    "--branch", "en",
                    "--output-dir", str(root / "out-cycle-2"),
                    "--wikidot-py-checkout", str(checkout),
                    "--lease-file", str(lease_file),
                    "--watermark-file", str(watermark_file),
                ]
                tracker["full_page_gets"].clear()
                self.assertEqual(MODULE.main(second_args), 0)

            self.assertEqual(tracker["full_page_gets"], [])
            second_summary = json.loads(
                (root / "out-cycle-2" / "capture-summary.json").read_text(encoding="utf-8")
            )
            self.assertEqual(second_summary["captured"], [])
            second_since, second_verified = MODULE.load_local_watermark_plan(
                watermark_file, "scp-wiki"
            )
            self.assertTrue(second_verified)
            second_plan = {}
            self.assertEqual(
                MODULE.plan_watermarked_slugs(
                    batches,
                    second_since,
                    batch_size=10,
                    result=second_plan,
                    verified_page_updated_at=persisted["sites"]["scp-wiki"]["scan_verified_pages"],
                ),
                [],
            )
            self.assertFalse(second_plan["full_scan"])
            self.assertEqual(second_plan["selected_count"], 0)

    def test_malformed_timestamp_never_rebases_scan_watermark(self):
        plan = {}
        batches = [
            [("late", "2026-01-01T12:00:00Z"), ("bad", "yesterday")],
            [("older", "2026-01-01T10:00:00Z")],
        ]
        result = MODULE.plan_watermarked_slugs(
            batches, "2026-01-02T00:00:00Z", batch_size=2, result=plan
        )
        self.assertEqual(result, ["late", "bad", "older"])
        self.assertTrue(plan["full_scan"])
        self.assertFalse(plan["ordering_probe_failed"])
        self.assertTrue(plan["malformed_timestamp"])


class OwnerIdentityAndLifecycleTest(unittest.TestCase):
    def setUp(self):
        self._temp = tempfile.TemporaryDirectory()
        self.root = Path(self._temp.name)
        self.branch = "11111111-1111-1111-1111-111111111111"
        self.renamed = "22222222-2222-2222-2222-222222222222"
        self.gone = "33333333-3333-3333-3333-333333333333"

    def tearDown(self):
        self._temp.cleanup()

    def test_v2_row_emits_validated_owner_entity_id_and_active_lifecycle_status(self):
        db_path = create_v2_owner_db(
            self.root / "en.sqlite",
            pages=[
                {
                    "slug": "alpha",
                    "entity_id": self.branch,
                    "source": "source alpha",
                    "html": "<p>alpha</p>",
                    "updated_at": "2026-02-01T00:00:00+00:00",
                }
            ],
        )
        captures = MODULE.load_owner_ledger_captures(db_path, branch="en")
        self.assertEqual(len(captures), 1)
        payload = captures[0]["payload"]
        self.assertEqual(payload["owner_entity_id"], self.branch)
        self.assertEqual(payload["lifecycle_status"], "active")
        with self.assertRaisesRegex(RuntimeError, "invalid owner_entity_id"):
            MODULE.validate_owner_entity_id("not-a-uuid")

    def test_v2_lifecycle_events_cover_renames_and_tombstones(self):
        entity_id = self.branch
        db_path = create_v2_owner_db(
            self.root / "en.sqlite",
            pages=[
                {
                    "slug": "new-name",
                    "entity_id": entity_id,
                    "source": "new source",
                    "html": "<p>new</p>",
                    "updated_at": "2026-06-02T00:00:00+00:00",
                },
                {
                    "slug": "deleted:gone",
                    "entity_id": self.gone,
                    "source": "gone source",
                    "html": "<p>gone</p>",
                    "updated_at": "2026-06-01T00:00:00+00:00",
                    "tombstoned_at": "2026-06-03T00:00:00+00:00",
                },
            ],
            slug_bindings=[
                {
                    "slug": "old-name",
                    "entity_id": entity_id,
                    "is_current": 0,
                    "valid_to": "2026-06-02T00:00:00+00:00",
                }
            ],
            rename_observations=[
                {
                    "entity_id": entity_id,
                    "old_slug": "old-name",
                    "new_slug": "new-name",
                    "match_method": "site_created_at",
                    "observed_at": "2026-06-02T00:00:00+00:00",
                }
            ],
        )
        captures = MODULE.load_owner_ledger_captures(db_path, branch="en")
        self.assertEqual([capture["fullname"] for capture in captures], ["new-name"])
        events = MODULE.load_owner_ledger_lifecycle_events(db_path, branch="en")
        self.assertEqual(
            events,
            [
                {
                    "event_type": "rename",
                    "branch": "en",
                    "entity_id": entity_id,
                    "old_slug": "old-name",
                    "new_slug": "new-name",
                    "match_method": "site_created_at",
                    "observed_at": "2026-06-02T00:00:00+00:00",
                },
                {
                    "event_type": "tombstone",
                    "branch": "en",
                    "entity_id": self.gone,
                    "old_slug": "deleted:gone",
                    "new_slug": None,
                    "match_method": "owner_tombstone",
                    "observed_at": "2026-06-03T00:00:00+00:00",
                },
            ],
        )
        output_dir = self.root / "out-v2"
        with mock.patch.object(
            MODULE,
            "fetch_captures",
            side_effect=AssertionError("owner ledger must not crawl Wikidot"),
        ):
            code = MODULE.main(
                [
                    "--site", "scp-wiki",
                    "--branch", "en",
                    "--output-dir", str(output_dir),
                    "--from-owner-ledger", str(db_path),
                ]
            )
        self.assertEqual(code, 0)
        summary = json.loads((output_dir / "capture-summary.json").read_text())
        self.assertEqual(summary["lifecycle_events"], events)
        written_events = json.loads(
            (output_dir / "lifecycle-events.json").read_text(encoding="utf-8")
        )
        self.assertEqual(
            written_events, {"schema_version": 1, "branch": "en", "events": events}
        )
        records = [
            json.loads(line)
            for line in (output_dir / "captures.jsonl").read_text().splitlines()
        ]
        self.assertNotIn("lifecycle_events", records[0])

    def test_projected_v1_sibling_entity_id_and_lifecycle_events(self):
        page_dir = self.root / "projected" / "en" / "pages" / "scp-173"
        page_dir.mkdir(parents=True)
        (page_dir / "entity_id.txt").write_text(f"{self.renamed}\n", encoding="utf-8")
        (page_dir / "api-response.json").write_text(
            json.dumps(
                {
                    "slug": "scp-173",
                    "source": "projected source",
                    "html": "<p>projected</p>",
                    "html_capture_method": "xmlrpc-zero-extra",
                    "meta": {
                        "title": "SCP-173",
                        "created_at": "2026-01-01T00:00:00+00:00",
                        "updated_at": "2026-02-01T00:00:00+00:00",
                    },
                    "owner_run_id": "owner-run-9",
                    "transport": "xmlrpc",
                }
            ),
            encoding="utf-8",
        )
        events = [
            {
                "event_type": "rename",
                "branch": "en",
                "entity_id": self.renamed,
                "old_slug": "old-173",
                "new_slug": "scp-173",
                "match_method": "site_created_at",
                "observed_at": "2026-02-01T00:00:00Z",
            }
        ]
        branch_root = self.root / "projected" / "en"
        (branch_root / "lifecycle-events.json").write_text(
            json.dumps({"schema_version": 1, "branch": "en", "events": events}),
            encoding="utf-8",
        )
        loaded = MODULE.load_owner_ledger_captures(
            branch_root, branch="en", site="scp-wiki"
        )
        self.assertEqual(len(loaded), 1)
        self.assertEqual(loaded[0]["payload"]["owner_entity_id"], self.renamed)
        self.assertEqual(loaded[0]["payload"]["lifecycle_status"], "active")
        self.assertNotIn("lifecycle_events", loaded[0])
        self.assertEqual(
            MODULE.load_owner_ledger_lifecycle_events(branch_root, branch="en"), events
        )
        (page_dir / "api-response.json").write_text(
            json.dumps(
                {
                    "slug": "scp-173",
                    "source": "projected source",
                    "html": "<p>projected</p>",
                    "html_capture_method": "xmlrpc-zero-extra",
                    "owner_entity_id": self.gone,
                    "meta": {
                        "title": "SCP-173",
                        "created_at": "2026-01-01T00:00:00+00:00",
                        "updated_at": "2026-02-01T00:00:00+00:00",
                    },
                }
            ),
            encoding="utf-8",
        )
        with self.assertRaisesRegex(RuntimeError, "conflicting owner entity id"):
            MODULE.load_owner_ledger_captures(
                branch_root, branch="en", site="scp-wiki"
            )

    def test_owner_ledger_capture_export_preserves_single_renamed_entity(self):
        entity_id = self.branch
        v2_dir = self.root / "v2"
        v2_dir.mkdir()
        db_path = create_v2_owner_db(
            v2_dir / "en.sqlite",
            pages=[
                {
                    "slug": "new-name",
                    "entity_id": entity_id,
                    "source": "new source",
                    "html": "<p>new</p>",
                    "updated_at": "2026-06-02T00:00:00+00:00",
                }
            ],
            slug_bindings=[
                {
                    "slug": "old-name",
                    "entity_id": entity_id,
                    "is_current": 0,
                    "valid_to": "2026-06-02T00:00:00+00:00",
                }
            ],
        )
        export_root = self.root / "export"
        first_capture = {
            "fullname": "old-name",
            "transport": "owner-ledger",
            "received_at": "2026-06-01T00:00:00+00:00",
            "payload": {
                "fullname": "old-name",
                "title": "Old",
                "created_at": "2026-01-01T00:00:00+00:00",
                "updated_at": "2026-06-01T00:00:00+00:00",
                "content": "old source",
                "html": "<p>old</p>",
                "html_capture_method": "xmlrpc-zero-extra",
                "owner_entity_id": entity_id,
                "lifecycle_status": "active",
            },
            "meta_payload": None,
        }
        first_dir = self.root / "first"
        first_dir.mkdir()
        (first_dir / "captures.jsonl").write_text(
            json.dumps(first_capture) + "\n", encoding="utf-8"
        )
        subprocess.run(
            [
                "node",
                str(SCRIPT.parents[1] / "scripts" / "export-corpus-captures.mjs"),
                "--captures", str(first_dir / "captures.jsonl"),
                "--export-root", str(export_root),
                "--branch", "en",
                "--site", "scp-wiki",
                "--run-id", "first-export",
            ],
            check=True,
            capture_output=True,
        )
        with mock.patch.object(
            MODULE,
            "fetch_captures",
            side_effect=AssertionError("owner ledger must not crawl Wikidot"),
        ):
            code = MODULE.main(
                [
                    "--site", "scp-wiki",
                    "--branch", "en",
                    "--output-dir", str(self.root / "out-e2e"),
                    "--from-owner-ledger", str(db_path),
                    "--export-root", str(export_root),
                ]
            )
        self.assertEqual(code, 0)
        index = json.loads((export_root / "en" / "index.json").read_text())
        self.assertEqual(list(index["entities"]), [entity_id])
        self.assertEqual(index["entities"][entity_id]["current_fullname"], "new-name")
        self.assertEqual(index["entities"][entity_id]["status"], "active")
        self.assertIn("old-name", index["entities"][entity_id]["aliases"]["fullnames"])
        old_current = json.loads(
            (export_root / "en" / "pages" / "old-name" / "current.json").read_text()
        )
        self.assertEqual(old_current["status"], "renamed")
        self.assertEqual(old_current["renamed_to"], "new-name")
        self.assertEqual(old_current["entity_id"], entity_id)
        new_current = json.loads(
            (export_root / "en" / "pages" / "new-name" / "current.json").read_text()
        )
        self.assertEqual(new_current["status"], "active")
        self.assertEqual(new_current["entity_id"], entity_id)

    def test_v2_chained_renames_emit_immediate_transition_edges(self):
        entity_id = self.branch
        db_path = create_v2_owner_db(
            self.root / "chain.sqlite",
            pages=[
                {
                    "slug": "C",
                    "entity_id": entity_id,
                    "source": "source C",
                    "html": "<p>C</p>",
                    "updated_at": "2026-06-03T00:00:00+00:00",
                }
            ],
            slug_bindings=[
                {
                    "slug": "A",
                    "entity_id": entity_id,
                    "valid_from": "2026-06-01T00:00:00+00:00",
                    "valid_to": "2026-06-02T00:00:00+00:00",
                    "is_current": 0,
                },
                {
                    "slug": "B",
                    "entity_id": entity_id,
                    "valid_from": "2026-06-02T00:00:00+00:00",
                    "valid_to": "2026-06-03T00:00:00+00:00",
                    "is_current": 0,
                },
                {
                    "slug": "C",
                    "entity_id": entity_id,
                    "valid_from": "2026-06-03T00:00:00+00:00",
                    "is_current": 1,
                },
            ],
        )
        captures = MODULE.load_owner_ledger_captures(db_path, branch="en")
        self.assertEqual(
            [capture["fullname"] for capture in captures], ["C"]
        )
        self.assertEqual(
            MODULE.load_owner_ledger_lifecycle_events(db_path, branch="en"),
            [
                {
                    "event_type": "rename",
                    "branch": "en",
                    "entity_id": entity_id,
                    "old_slug": "A",
                    "new_slug": "B",
                    "match_method": "slug_binding_transition",
                    "observed_at": "2026-06-02T00:00:00+00:00",
                },
                {
                    "event_type": "rename",
                    "branch": "en",
                    "entity_id": entity_id,
                    "old_slug": "B",
                    "new_slug": "C",
                    "match_method": "slug_binding_transition",
                    "observed_at": "2026-06-03T00:00:00+00:00",
                },
            ],
        )

    def test_v2_chained_renames_support_started_at_ended_at_binding_id_columns(self):
        entity_id = self.branch
        db_path = create_v2_owner_db(
            self.root / "chain-alt.sqlite",
            pages=[
                {
                    "slug": "C",
                    "entity_id": entity_id,
                    "source": "source C",
                    "html": "<p>C</p>",
                    "updated_at": "2026-06-03T00:00:00+00:00",
                }
            ],
        )
        conn = sqlite3.connect(str(db_path))
        conn.executescript(
            """
            CREATE TABLE slug_bindings (
                binding_id INTEGER PRIMARY KEY AUTOINCREMENT,
                branch TEXT NOT NULL,
                slug TEXT NOT NULL,
                entity_id TEXT NOT NULL,
                started_at TEXT NOT NULL,
                ended_at TEXT,
                is_current INTEGER NOT NULL DEFAULT 1
            );
            """
        )
        for binding_id, slug, started_at, ended_at, is_current in (
            (1, "A", "2026-06-01T00:00:00+00:00", "2026-06-02T00:00:00+00:00", 0),
            (2, "B", "2026-06-02T00:00:00+00:00", "2026-06-03T00:00:00+00:00", 0),
            (3, "C", "2026-06-03T00:00:00+00:00", None, 1),
        ):
            conn.execute(
                """
                INSERT INTO slug_bindings (
                    binding_id, branch, slug, entity_id, started_at, ended_at, is_current
                ) VALUES (?, 'en', ?, ?, ?, ?, ?)
                """,
                (binding_id, slug, entity_id, started_at, ended_at, is_current),
            )
        conn.commit()
        conn.close()
        events = MODULE.load_owner_ledger_lifecycle_events(db_path, branch="en")
        self.assertEqual(
            [(event["old_slug"], event["new_slug"], event["observed_at"]) for event in events],
            [
                ("A", "B", "2026-06-02T00:00:00+00:00"),
                ("B", "C", "2026-06-03T00:00:00+00:00"),
            ],
        )

    def test_v2_rename_then_tombstone_emits_both_events_chronologically(self):
        entity_id = self.branch
        db_path = create_v2_owner_db(
            self.root / "rename-tombstone.sqlite",
            pages=[
                {
                    "slug": "B",
                    "entity_id": entity_id,
                    "source": "source B",
                    "html": "<p>B</p>",
                    "updated_at": "2026-06-02T00:00:00+00:00",
                    "tombstoned_at": "2026-06-03T00:00:00+00:00",
                },
                {
                    "slug": "sentinel",
                    "entity_id": self.renamed,
                    "source": "sentinel source",
                    "html": "<p>sentinel</p>",
                    "updated_at": "2026-06-01T00:00:00+00:00",
                },
            ],
            slug_bindings=[
                {
                    "slug": "A",
                    "entity_id": entity_id,
                    "valid_from": "2026-06-01T00:00:00+00:00",
                    "valid_to": "2026-06-02T00:00:00+00:00",
                    "is_current": 0,
                },
                {
                    "slug": "B",
                    "entity_id": entity_id,
                    "valid_from": "2026-06-02T00:00:00+00:00",
                    "is_current": 1,
                },
            ],
        )
        captures = MODULE.load_owner_ledger_captures(db_path, branch="en")
        self.assertEqual([capture["fullname"] for capture in captures], ["sentinel"])
        self.assertEqual(
            MODULE.load_owner_ledger_lifecycle_events(db_path, branch="en"),
            [
                {
                    "event_type": "rename",
                    "branch": "en",
                    "entity_id": entity_id,
                    "old_slug": "A",
                    "new_slug": "B",
                    "match_method": "slug_binding_transition",
                    "observed_at": "2026-06-02T00:00:00+00:00",
                },
                {
                    "event_type": "tombstone",
                    "branch": "en",
                    "entity_id": entity_id,
                    "old_slug": "B",
                    "new_slug": None,
                    "match_method": "owner_tombstone",
                    "observed_at": "2026-06-03T00:00:00+00:00",
                },
            ],
        )

    def test_v2_chained_renames_then_tombstone_emits_full_chain(self):
        entity_id = self.branch
        db_path = create_v2_owner_db(
            self.root / "chain-tombstone.sqlite",
            pages=[
                {
                    "slug": "C",
                    "entity_id": entity_id,
                    "source": "source C",
                    "html": "<p>C</p>",
                    "updated_at": "2026-06-03T00:00:00+00:00",
                    "tombstoned_at": "2026-06-04T00:00:00+00:00",
                },
                {
                    "slug": "sentinel",
                    "entity_id": self.renamed,
                    "source": "sentinel source",
                    "html": "<p>sentinel</p>",
                    "updated_at": "2026-06-01T00:00:00+00:00",
                },
            ],
            slug_bindings=[
                {
                    "slug": "A",
                    "entity_id": entity_id,
                    "valid_from": "2026-06-01T00:00:00+00:00",
                    "valid_to": "2026-06-02T00:00:00+00:00",
                    "is_current": 0,
                },
                {
                    "slug": "B",
                    "entity_id": entity_id,
                    "valid_from": "2026-06-02T00:00:00+00:00",
                    "valid_to": "2026-06-03T00:00:00+00:00",
                    "is_current": 0,
                },
                {
                    "slug": "C",
                    "entity_id": entity_id,
                    "valid_from": "2026-06-03T00:00:00+00:00",
                    "is_current": 1,
                },
            ],
        )
        events = MODULE.load_owner_ledger_lifecycle_events(db_path, branch="en")
        self.assertEqual(
            [
                (event["event_type"], event["old_slug"], event["new_slug"], event["observed_at"])
                for event in events
            ],
            [
                ("rename", "A", "B", "2026-06-02T00:00:00+00:00"),
                ("rename", "B", "C", "2026-06-03T00:00:00+00:00"),
                ("tombstone", "C", None, "2026-06-04T00:00:00+00:00"),
            ],
        )

    def test_owner_ledger_preserves_html_capture_and_source_observation_times(self):
        html_captured_at = "2027-01-02T01:59:08Z"
        source_observed_at = "2027-01-02T02:07:26Z"
        db_path = create_v2_owner_db(
            self.root / "pl.sqlite",
            branch="pl",
            pages=[
                {
                    "slug": "scp-pl-286",
                    "entity_id": self.branch,
                    "source": "source 286",
                    "html": "<p>286</p>",
                    "capture_method": "single-page-get",
                    "updated_at": "2026-12-14T16:10:05Z",
                    "observed_at": source_observed_at,
                    "html_captured_at": html_captured_at,
                },
                {
                    "slug": "scp-pl-287",
                    "entity_id": self.renamed,
                    "source": "source 287",
                    "html": "<p>287</p>",
                    "capture_method": "single-page-get",
                    "updated_at": "2026-12-14T16:10:05Z",
                    "observed_at": source_observed_at,
                    "html_captured_at": html_captured_at,
                },
                {
                    "slug": "scp-pl-286",
                    "entity_id": self.gone,
                    "source": "prior source 286",
                    "html": "<p>prior 286</p>",
                    "updated_at": "2026-12-14T16:10:05Z",
                    "tombstoned_at": "2026-12-14T18:26:46Z",
                    "observed_at": "2026-12-14T16:10:05Z",
                    "html_captured_at": "2026-12-14T16:10:05Z",
                },
            ],
            slug_bindings=[
                {
                    "slug": "scp-pl-286",
                    "entity_id": self.gone,
                    "valid_from": "2026-12-14T16:10:05Z",
                    "valid_to": html_captured_at,
                    "is_current": 0,
                },
                {
                    "slug": "scp-pl-286",
                    "entity_id": self.branch,
                    "valid_from": source_observed_at,
                    "is_current": 1,
                },
                {
                    "slug": "scp-pl-287",
                    "entity_id": self.renamed,
                    "valid_from": source_observed_at,
                    "is_current": 1,
                },
            ],
        )
        out_dir = self.root / "out-pl"
        export_root = self.root / "export-pl"
        with mock.patch.object(
            MODULE,
            "fetch_captures",
            side_effect=AssertionError("owner ledger must not crawl Wikidot"),
        ):
            code = MODULE.main([
                "--site", "scp-pl", "--branch", "pl",
                "--from-owner-ledger", str(db_path),
                "--output-dir", str(out_dir),
                "--export-root", str(export_root),
            ])
        self.assertEqual(code, 0)
        records = {
            record["fullname"]: record
            for record in (
                json.loads(line)
                for line in (out_dir / "captures.jsonl").read_text().splitlines()
            )
        }
        for slug in ("scp-pl-286", "scp-pl-287"):
            record = records[slug]
            self.assertEqual(record["html_captured_at"], html_captured_at)
            self.assertEqual(record["observed_at"], source_observed_at)
            self.assertEqual(record["source_observed_at"], source_observed_at)
            self.assertEqual(record["received_at"], source_observed_at)
            self.assertNotIn("html_captured_at", record["payload"])
            self.assertNotIn("observed_at", record["payload"])

        branch_root = export_root / "pl"
        for slug, entity_id in (
            ("scp-pl-286", self.branch),
            ("scp-pl-287", self.renamed),
        ):
            current = json.loads(
                (branch_root / "pages" / slug / "current.json").read_text()
            )
            snapshot = json.loads(
                (
                    branch_root
                    / "by-uuid"
                    / entity_id
                    / "snapshots"
                    / f"{current['capture_id']}.json"
                ).read_text()
            )
            self.assertEqual(snapshot["observed_at"], source_observed_at)
            self.assertEqual(snapshot["html_captured_at"], html_captured_at)
            self.assertEqual(snapshot["html_capture_method"], "single-page-get")
            observations = [
                json.loads(line)
                for line in (
                    branch_root / "by-uuid" / entity_id / "observations.ndjson"
                ).read_text().splitlines()
                if line.strip()
            ]
            self.assertEqual(
                [item["observed_at"] for item in observations], [source_observed_at]
            )
            index = json.loads((branch_root / "index.json").read_text())
            entity = index["entities"][entity_id]
            self.assertEqual(entity["last_observed_at"], source_observed_at)
            self.assertEqual(entity["last_status_confirmed_at"], source_observed_at)
        response_times = set()
        for responses_path in (branch_root / "_runs").glob("*/responses.ndjson"):
            for line in responses_path.read_text().splitlines():
                if line.strip():
                    response_times.add(json.loads(line)["received_at"])
        self.assertTrue(response_times)
        self.assertEqual(response_times, {source_observed_at})

        lifecycle = json.loads(
            (branch_root / "lifecycle-events.json").read_text()
        )["events"]
        tombstones = [
            event for event in lifecycle if event["event_type"] == "tombstone"
        ]
        self.assertEqual(len(tombstones), 1)
        self.assertEqual(tombstones[0]["entity_id"], self.gone)
        self.assertEqual(tombstones[0]["prior_binding_valid_to"], html_captured_at)

    def test_v2_tombstone_prior_binding_valid_to_requires_proven_replacement(self):
        prior_departure = "2027-01-02T01:59:08Z"
        extra = "44444444-4444-4444-4444-444444444444"
        db_path = create_v2_owner_db(
            self.root / "replacement.sqlite",
            pages=[
                {
                    "slug": "reused",
                    "entity_id": self.branch,
                    "source": "replacement source",
                    "html": "<p>replacement</p>",
                    "updated_at": "2026-12-14T16:10:05Z",
                    "observed_at": "2027-01-02T02:07:26Z",
                },
                {
                    "slug": "reused",
                    "entity_id": self.gone,
                    "source": "old source",
                    "html": "<p>old</p>",
                    "updated_at": "2026-12-14T16:10:05Z",
                    "tombstoned_at": "2026-12-14T18:26:46Z",
                    "observed_at": "2026-12-14T16:10:05Z",
                },
                {
                    "slug": "orphan",
                    "entity_id": self.renamed,
                    "source": "orphan source",
                    "html": "<p>orphan</p>",
                    "updated_at": "2026-12-14T16:10:05Z",
                    "tombstoned_at": "2026-12-14T18:26:46Z",
                    "observed_at": "2026-12-14T16:10:05Z",
                },
                {
                    "slug": "early",
                    "entity_id": extra,
                    "source": "early source",
                    "html": "<p>early</p>",
                    "updated_at": "2026-12-14T16:10:05Z",
                    "tombstoned_at": "2026-12-14T18:26:46Z",
                    "observed_at": "2026-12-14T16:10:05Z",
                },
            ],
            slug_bindings=[
                {
                    "slug": "reused",
                    "entity_id": self.gone,
                    "valid_from": "2026-12-14T16:10:05Z",
                    "valid_to": prior_departure,
                    "is_current": 0,
                },
                {
                    "slug": "reused",
                    "entity_id": self.branch,
                    "valid_from": "2027-01-02T02:07:26Z",
                    "is_current": 1,
                },
                {
                    "slug": "orphan",
                    "entity_id": self.renamed,
                    "valid_from": "2026-12-14T16:10:05Z",
                    "valid_to": prior_departure,
                    "is_current": 0,
                },
                {
                    "slug": "early",
                    "entity_id": extra,
                    "valid_from": "2026-12-14T16:10:05Z",
                    "valid_to": prior_departure,
                    "is_current": 0,
                },
                {
                    "slug": "early",
                    "entity_id": self.branch,
                    "valid_from": "2026-01-01T00:00:00Z",
                    "valid_to": "2026-02-01T00:00:00Z",
                    "is_current": 0,
                },
            ],
        )
        events = MODULE.load_owner_ledger_lifecycle_events(db_path, branch="en")
        by_slug = {
            event["old_slug"]: event
            for event in events
            if event["event_type"] == "tombstone"
        }
        self.assertEqual(
            by_slug["reused"]["prior_binding_valid_to"], prior_departure
        )
        self.assertNotIn("prior_binding_valid_to", by_slug["orphan"])
        self.assertNotIn("prior_binding_valid_to", by_slug["early"])
        with self.assertRaisesRegex(
            RuntimeError, "prior_binding_valid_to is only valid on terminal"
        ):
            MODULE._validate_lifecycle_event(
                {
                    "event_type": "rename",
                    "branch": "en",
                    "entity_id": self.branch,
                    "old_slug": "reused",
                    "new_slug": "renamed",
                    "match_method": "slug_binding_transition",
                    "observed_at": "2027-01-02T02:07:26Z",
                    "prior_binding_valid_to": prior_departure,
                },
                "en",
                strict_branch=True,
            )

    def test_v2_equal_time_replacement_keeps_prior_binding_departure_without_fabrication(self):
        equal_time = "2027-01-02T01:59:08Z"
        db_path = create_v2_owner_db(
            self.root / "equal-time.sqlite",
            branch="pl",
            pages=[
                {
                    "slug": "scp-pl-286",
                    "entity_id": self.branch,
                    "source": "replacement source",
                    "html": "<p>replacement</p>",
                    "capture_method": "single-page-get",
                    "updated_at": "2026-12-14T16:10:05Z",
                    "observed_at": equal_time,
                    "html_captured_at": equal_time,
                },
                {
                    "slug": "scp-pl-286",
                    "entity_id": self.gone,
                    "source": "old source",
                    "html": "<p>old</p>",
                    "updated_at": "2026-12-14T16:10:05Z",
                    "tombstoned_at": "2026-12-14T18:26:46Z",
                    "observed_at": "2026-12-14T16:10:05Z",
                },
            ],
            slug_bindings=[
                {
                    "slug": "scp-pl-286",
                    "entity_id": self.gone,
                    "valid_from": "2026-12-14T16:10:05Z",
                    "valid_to": equal_time,
                    "is_current": 0,
                },
                {
                    "slug": "scp-pl-286",
                    "entity_id": self.branch,
                    "valid_from": equal_time,
                    "is_current": 1,
                },
            ],
        )
        captures = MODULE.load_owner_ledger_captures(db_path, branch="pl")
        self.assertEqual(captures[0]["source_observed_at"], equal_time)
        self.assertEqual(captures[0]["html_captured_at"], equal_time)
        events = MODULE.load_owner_ledger_lifecycle_events(db_path, branch="pl")
        tombstones = [event for event in events if event["event_type"] == "tombstone"]
        self.assertEqual(len(tombstones), 1)
        self.assertEqual(tombstones[0]["prior_binding_valid_to"], equal_time)
        self.assertEqual(tombstones[0]["observed_at"], "2026-12-14T18:26:46Z")


class R11PerPageEvidenceRegressionTest(unittest.TestCase):
    def test_rebased_frontier_selects_unknown_ties_and_skew_window_updates(self):
        base = "2026-12-30T10:00:00+00:00"
        unchanged = [
            (f"known-{index}", (datetime(2026, 12, 30, 10, 0, tzinfo=timezone.utc)
                               - timedelta(minutes=index)).isoformat())
            for index in range(30)
        ]
        evidence = dict(unchanged)
        self.assertEqual(
            MODULE.plan_watermarked_slugs(
                [unchanged[:10], unchanged[10:20], unchanged[20:]],
                base,
                batch_size=10,
                verified_page_updated_at=evidence,
            ),
            [],
        )
        rebased = [
            ("unknown-exact", "2026-12-30T10:00:00+00:00"),
            ("unknown-skew", "2026-12-30T09:59:00+00:00"),
            ("known-updated", "2026-12-30T09:30:00+00:00"),
            *unchanged,
        ]
        rebased.sort(key=lambda item: item[1], reverse=True)
        self.assertEqual(
            MODULE.plan_watermarked_slugs(
                [rebased[:10], rebased[10:20], rebased[20:]],
                base,
                batch_size=10,
                verified_page_updated_at=evidence,
            ),
            ["unknown-exact", "unknown-skew", "known-updated"],
        )

    def test_empty_inventory_clears_verified_scan_frontier(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "watermark.json"
            MODULE.update_local_watermark(
                path, "scp-wiki",
                [{"payload": {"fullname": "alpha", "updated_at": "2026-12-30T11:00:00+00:00"}}],
                rebase_scan_watermark="2026-12-30T10:00:00+00:00",
                verified_page_updated_at={"alpha": "2026-12-30T10:00:00+00:00"},
            )
            since, verified, pages = MODULE.load_local_watermark_state(path, "scp-wiki")
            self.assertEqual(since, "2026-12-30T10:00:00+00:00")
            self.assertEqual(
                json.loads(path.read_text())["sites"]["scp-wiki"]["max_updated_at"],
                "2026-12-30T11:00:00+00:00",
            )
            self.assertTrue(verified)
            self.assertEqual(pages, {"alpha": "2026-12-30T10:00:00+00:00"})
            MODULE.update_local_watermark(path, "scp-wiki", [], empty_inventory=True)
            since, verified, pages = MODULE.load_local_watermark_state(path, "scp-wiki")
            self.assertIsNone(since)
            self.assertEqual(MODULE.load_local_watermark(path, "scp-wiki"), None)
            self.assertFalse(verified)
            self.assertEqual(pages, {})
            entry = json.loads(path.read_text())["sites"]["scp-wiki"]
            self.assertEqual(entry["max_updated_at"], "2026-12-30T11:00:00+00:00")
            self.assertIsNone(entry["scan_watermark_updated_at"])
            self.assertNotIn("scan_verified_pages", entry)

    def test_legacy_watermark_without_scan_key_still_falls_back(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "watermark.json"
            path.write_text(
                json.dumps({"schema_version": 1, "sites": {
                    "scp-wiki": {"max_updated_at": "2026-12-30T11:00:00+00:00"},
                }}),
                encoding="utf-8",
            )
            self.assertEqual(
                MODULE.load_local_watermark_state(path, "scp-wiki"),
                ("2026-12-30T11:00:00+00:00", False, {}),
            )


class R13RetiredProjectionRegressionTest(unittest.TestCase):
    def setUp(self):
        self._temp = tempfile.TemporaryDirectory()
        self.root = Path(self._temp.name)
        self.owner_a = "aaaaaaaa-1111-1111-1111-111111111111"
        self.owner_b = "bbbbbbbb-2222-2222-2222-222222222222"

    def tearDown(self):
        self._temp.cleanup()

    def _write_v1_page(self, branch_root, slug, entity_id, *, status="active"):
        page_dir = branch_root / "pages" / slug
        page_dir.mkdir(parents=True, exist_ok=True)
        (page_dir / "entity_id.txt").write_text(f"{entity_id}\n", encoding="utf-8")
        meta = {"title": slug, "created_at": "2026-01-01T00:00:00+00:00",
                "updated_at": "2026-02-01T00:00:00+00:00"}
        (page_dir / "api-response.json").write_text(
            json.dumps({"slug": slug, "site": "scp-wiki", "source": f"source {slug}",
                        "html": f"<p>{slug}</p>", "html_capture_method": "xmlrpc-zero-extra",
                        "meta": meta}),
            encoding="utf-8",
        )
        current = {"schema_version": 1, "run_id": "run-1", "entity_id": entity_id,
                   "fullname": slug, "status": status}
        if status == "renamed":
            current["renamed_to"] = "C"
        if status == "tombstoned":
            current["tombstoned_at"] = "2026-06-04T00:00:00+00:00"
        (page_dir / "current.json").write_text(json.dumps(current), encoding="utf-8")

    def test_reused_v1_directory_suppresses_retired_pairs_and_preserves_distinct_owner(self):
        branch_root = self.root / "en"
        self._write_v1_page(branch_root, "A", self.owner_a, status="renamed")
        self._write_v1_page(branch_root, "B", self.owner_a, status="renamed")
        self._write_v1_page(branch_root, "C", self.owner_a)
        self._write_v1_page(branch_root, "A-new-owner", self.owner_b)
        (branch_root / "lifecycle-events.json").write_text(
            json.dumps({
                "schema_version": 1, "branch": "en", "run_id": "run-1",
                "events": [
                    {"event_type": "rename", "branch": "en", "entity_id": self.owner_a,
                     "old_slug": "A", "new_slug": "B", "match_method": "slug_binding_transition",
                     "observed_at": "2026-06-02T00:00:00+00:00", "run_id": "run-1"},
                    {"event_type": "rename", "branch": "en", "entity_id": self.owner_a,
                     "old_slug": "B", "new_slug": "C", "match_method": "slug_binding_transition",
                     "observed_at": "2026-06-03T00:00:00+00:00", "run_id": "run-1"},
                ],
            }),
            encoding="utf-8",
        )
        captures = MODULE.load_owner_ledger_captures(branch_root, branch="en", site="scp-wiki")
        self.assertEqual(
            [capture["fullname"] for capture in captures], ["A-new-owner", "C"]
        )
        events = MODULE.load_owner_ledger_lifecycle_events(branch_root, branch="en")
        self.assertEqual([event["old_slug"] for event in events], ["A", "B"])

    def test_run_ledger_payloads_ignore_stale_retired_entity_id_file(self):
        root = self.root / "reused-ledger"
        page_dir = root / "pages" / "reused"
        page_dir.mkdir(parents=True)
        (page_dir / "entity_id.txt").write_text(f"{self.owner_a}\n", encoding="utf-8")
        (page_dir / "current.json").write_text(
            json.dumps({
                "schema_version": 1, "run_id": "prior-run", "fullname": "reused",
                "entity_id": self.owner_a, "status": "tombstoned",
                "tombstoned_at": "2026-06-04T00:00:00+00:00",
            }),
            encoding="utf-8",
        )
        (root / "lifecycle-events.json").write_text(
            json.dumps({
                "schema_version": 1, "branch": "en", "run_id": "prior-run",
                "events": [{
                    "event_type": "tombstone", "branch": "en", "entity_id": self.owner_a,
                    "old_slug": "reused", "new_slug": None,
                    "match_method": "owner_tombstone",
                    "observed_at": "2026-06-04T00:00:00+00:00",
                }],
            }),
            encoding="utf-8",
        )
        payload_b = {
            "fullname": "reused", "title": "Reused",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-06-05T00:00:00Z",
            "content": "new owner source", "html": "<p>new</p>",
            "html_capture_method": "single-page-get",
            "owner_entity_id": self.owner_b,
        }
        payload_anonymous = {
            **{key: value for key, value in payload_b.items() if key != "owner_entity_id"},
            "fullname": "reused-ownerless",
        }
        records = [
            {"method": "pages.get_one", "payload": payload_b},
            {"method": "pages.get_one", "payload": payload_anonymous},
        ]
        (root / "captures.jsonl").write_text(
            "\n".join(json.dumps(record) for record in records) + "\n",
            encoding="utf-8",
        )
        raw_captures = MODULE._read_jsonl_ledger(
            [root / "captures.jsonl"], root, branch=None, site=None, retired=set(),
        )
        self.assertEqual(raw_captures[0]["payload"]["owner_entity_id"], self.owner_b)
        self.assertNotIn("owner_entity_id", raw_captures[1]["payload"])
        captures = MODULE.load_owner_ledger_captures(root, branch="en", site="scp-wiki")
        self.assertEqual(len(captures), 2)
        self.assertEqual(captures[0]["payload"]["owner_entity_id"], self.owner_b)
        self.assertNotIn("owner_entity_id", captures[1]["payload"])

    def test_retired_capture_is_filtered_before_fullname_deduplication(self):
        root = self.root / "retired-first"
        root.mkdir(parents=True)
        (root / "lifecycle-events.json").write_text(
            json.dumps({
                "schema_version": 1, "branch": "en",
                "events": [{
                    "event_type": "tombstone", "branch": "en", "entity_id": self.owner_a,
                    "old_slug": "reused", "new_slug": None,
                    "match_method": "owner_tombstone",
                    "observed_at": "2026-06-04T00:00:00+00:00",
                }],
            }),
            encoding="utf-8",
        )
        base_payload = {
            "fullname": "reused", "title": "Reused",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-06-05T00:00:00Z",
            "content": "source", "html": "<p>source</p>",
            "html_capture_method": "single-page-get",
        }
        records = [
            {"method": "pages.get_one", "payload": {**base_payload, "owner_entity_id": self.owner_a}},
            {"method": "pages.get_one", "payload": {**base_payload, "owner_entity_id": self.owner_b}},
        ]
        (root / "captures.jsonl").write_text(
            "\n".join(json.dumps(record) for record in records) + "\n",
            encoding="utf-8",
        )
        captures = MODULE.load_owner_ledger_captures(root, branch="en", site="scp-wiki")
        self.assertEqual(len(captures), 1)
        self.assertEqual(captures[0]["payload"]["owner_entity_id"], self.owner_b)

    def test_active_projection_conflicting_with_retired_event_fails_closed(self):
        branch_root = self.root / "en"
        self._write_v1_page(branch_root, "A", self.owner_a)
        (branch_root / "lifecycle-events.json").write_text(
            json.dumps({
                "schema_version": 1, "branch": "en",
                "events": [{
                    "event_type": "tombstone", "branch": "en", "entity_id": self.owner_a,
                    "old_slug": "A", "new_slug": None, "match_method": "owner_tombstone",
                    "observed_at": "2026-06-04T00:00:00+00:00",
                }],
            }),
            encoding="utf-8",
        )
        with self.assertRaisesRegex(RuntimeError, "active projection conflicts with retired lifecycle"):
            MODULE.load_owner_ledger_captures(branch_root, branch="en", site="scp-wiki")


class R15R16R17R19OwnerLedgerRegressionTest(unittest.TestCase):
    def setUp(self):
        self._temp = tempfile.TemporaryDirectory()
        self.root = Path(self._temp.name)
        self.owner_a = "aaaaaaaa-1111-1111-1111-111111111111"
        self.owner_b = "bbbbbbbb-2222-2222-2222-222222222222"

    def tearDown(self):
        self._temp.cleanup()

    def test_empty_tombstoned_at_uses_fallback_chain_and_is_never_active(self):
        db_path = create_v2_owner_db(
            self.root / "empty-tombstone.sqlite",
            pages=[{
                "slug": "doomed", "entity_id": self.owner_a,
                "source": "doomed source", "html": "<p>doomed</p>",
                "updated_at": "2026-05-01T00:00:00+00:00",
                "tombstoned_at": "",
                "observed_at": "2026-05-02T00:00:00+00:00",
            }],
        )
        self.assertEqual(MODULE.load_owner_ledger_captures(db_path, branch="en"), [])
        events = MODULE.load_owner_ledger_lifecycle_events(db_path, branch="en")
        self.assertEqual(len(events), 1)
        self.assertEqual(events[0]["event_type"], "tombstone")
        self.assertEqual(events[0]["observed_at"], "2026-05-01T00:00:00+00:00")
        conn = sqlite3.connect(str(db_path))
        conn.execute("UPDATE page_entities SET updated_at = NULL, observed_at = ''")
        conn.commit()
        conn.close()
        events = MODULE.load_owner_ledger_lifecycle_events(db_path, branch="en")
        self.assertEqual(events[0]["observed_at"], MODULE._FALLBACK_LIFECYCLE_OBSERVED_AT)

    def test_lifecycle_only_run_exports_end_to_end_without_active_captures(self):
        db_path = create_v2_owner_db(
            self.root / "lifecycle-only.sqlite",
            pages=[{
                "slug": "doomed", "entity_id": self.owner_a,
                "source": "doomed source", "html": "<p>doomed</p>",
                "updated_at": "2026-05-01T00:00:00+00:00",
                "tombstoned_at": "2026-06-04T00:00:00+00:00",
            }],
        )
        out_dir = self.root / "out"
        export_root = self.root / "export"
        with mock.patch.object(
            MODULE,
            "fetch_captures",
            side_effect=AssertionError("owner ledger must not crawl Wikidot"),
        ):
            code = MODULE.main([
                "--site", "scp-wiki", "--branch", "en",
                "--from-owner-ledger", str(db_path),
                "--output-dir", str(out_dir),
                "--export-root", str(export_root),
            ])
        self.assertEqual(code, 0)
        self.assertEqual((out_dir / "captures.jsonl").read_text().strip(), "")
        summary = json.loads((out_dir / "capture-summary.json").read_text())
        self.assertEqual(summary["captured"], [])
        self.assertEqual(len(summary["lifecycle_events"]), 1)
        branch_root = export_root / "en"
        current = json.loads((branch_root / "pages" / "doomed" / "current.json").read_text())
        self.assertEqual(current["status"], "tombstoned")
        run_id = current["run_id"]
        self.assertTrue(run_id)
        index = json.loads((branch_root / "index.json").read_text())
        entity = index["entities"][self.owner_a]
        self.assertEqual(entity["status"], "tombstoned")
        self.assertNotIn("tombstoned_at", entity)
        run_events = json.loads(
            (branch_root / "runs" / run_id / "lifecycle-events.json").read_text()
        )
        self.assertEqual(run_events["run_id"], run_id)
        self.assertEqual(run_events["events"][0]["run_id"], run_id)
        merged = json.loads((branch_root / "lifecycle-events.json").read_text())
        self.assertEqual(merged["events"], run_events["events"])

    def test_wrong_sqlite_branch_and_branch_site_mismatch_are_rejected(self):
        db_path = create_v2_owner_db(
            self.root / "en.sqlite",
            pages=[{
                "slug": "alpha", "entity_id": self.owner_a,
                "source": "alpha", "html": "<p>alpha</p>",
                "updated_at": "2026-05-01T00:00:00+00:00",
            }],
        )
        with self.assertRaisesRegex(RuntimeError, "refusing cross-branch fallback"):
            MODULE.load_owner_ledger_captures(db_path, branch="jp", site="scp-jp")
        with mock.patch.object(
            MODULE,
            "fetch_captures",
            side_effect=AssertionError("owner ledger must not crawl Wikidot"),
        ):
            self.assertEqual(MODULE.main([
                "--site", "scp-jp", "--branch", "jp",
                "--from-owner-ledger", str(db_path),
                "--output-dir", str(self.root / "out-jp"),
                "--export-root", str(self.root / "export-jp"),
            ]), 2)
            self.assertEqual(MODULE.main([
                "--site", "scp-jp", "--branch", "en",
                "--from-owner-ledger", str(db_path),
                "--output-dir", str(self.root / "out-mismatch"),
                "--export-root", str(self.root / "export-mismatch"),
            ]), 2)
        self.assertFalse((self.root / "export-jp").exists())
        self.assertFalse((self.root / "export-mismatch").exists())

    def test_projected_v1_preserves_source_observation_timestamp(self):
        page_dir = self.root / "projected" / "en" / "pages" / "alpha"
        page_dir.mkdir(parents=True)
        (page_dir / "entity_id.txt").write_text(f"{self.owner_a}\n", encoding="utf-8")
        (page_dir / "api-response.json").write_text(
            json.dumps({
                "slug": "alpha", "site": "scp-wiki", "source": "alpha",
                "html": "<p>alpha</p>", "html_capture_method": "xmlrpc-zero-extra",
                "meta": {"title": "Alpha", "created_at": "2026-01-01T00:00:00Z",
                         "updated_at": "2026-04-05T06:07:08Z"},
            }),
            encoding="utf-8",
        )
        captures = MODULE.load_owner_ledger_captures(
            self.root / "projected", branch="en", site="scp-wiki"
        )
        self.assertEqual(captures[0]["received_at"], "2026-04-05T06:07:08Z")

    def test_scoped_lifecycle_stream_has_no_per_page_fanout(self):
        source_dir = self.root / "bulk"
        source_dir.mkdir()
        capture_lines = []
        for index in range(1000):
            capture_lines.append(json.dumps({
                "method": "pages.get_one",
                "payload": {
                    "fullname": f"page-{index:04d}",
                    "title": "t", "created_at": "2026-01-01T00:00:00Z",
                    "updated_at": "2026-01-01T00:00:00Z",
                    "content": "", "html": "<p>x</p>",
                    "html_capture_method": "single-page-get",
                },
            }))
        (source_dir / "captures.jsonl").write_text("\n".join(capture_lines) + "\n", encoding="utf-8")
        events = [{
            "event_type": "rename", "branch": "en",
            "entity_id": self.owner_a,
            "old_slug": f"old-{index:03d}", "new_slug": f"new-{index:03d}",
            "match_method": "slug_binding_transition",
            "observed_at": f"2026-06-{1 + (index % 28):02d}T00:00:00+00:00",
        } for index in range(100)]
        (source_dir / "lifecycle-events.json").write_text(
            json.dumps({"schema_version": 1, "branch": "en", "events": events}),
            encoding="utf-8",
        )
        out_dir = self.root / "bulk-out"
        with mock.patch.object(
            MODULE,
            "fetch_captures",
            side_effect=AssertionError("owner ledger must not crawl Wikidot"),
        ):
            code = MODULE.main([
                "--site", "scp-wiki", "--branch", "en",
                "--from-owner-ledger", str(source_dir),
                "--output-dir", str(out_dir),
            ])
        self.assertEqual(code, 0)
        summary = json.loads((out_dir / "capture-summary.json").read_text())
        self.assertEqual(len(summary["captured"]), 1000)
        self.assertEqual(len(summary["lifecycle_events"]), 100)
        records = [
            json.loads(line)
            for line in (out_dir / "captures.jsonl").read_text().splitlines()
        ]
        self.assertTrue(all("lifecycle_events" not in record for record in records))
        total_capture_bytes = (out_dir / "captures.jsonl").stat().st_size
        self.assertLess(total_capture_bytes, 2_000_000)


class CodeRabbitR13ReaderRegressionTest(unittest.TestCase):
    def setUp(self):
        self._temp = tempfile.TemporaryDirectory()
        self.root = Path(self._temp.name)
        self.owner_a = "aaaaaaaa-1111-1111-1111-111111111111"
        self.owner_b = "bbbbbbbb-2222-2222-2222-222222222222"

    def tearDown(self):
        self._temp.cleanup()

    def test_rename_back_to_previous_slug_restores_active_capture(self):
        db_path = create_v2_owner_db(
            self.root / "rename-back.sqlite",
            pages=[{
                "slug": "A", "entity_id": self.owner_a,
                "source": "returned source", "html": "<p>returned</p>",
                "updated_at": "2026-06-04T00:00:00+00:00",
            }],
            slug_bindings=[
                {"slug": "A", "entity_id": self.owner_a,
                 "valid_from": "2026-06-01T00:00:00+00:00",
                 "valid_to": "2026-06-02T00:00:00+00:00", "is_current": 0},
                {"slug": "B", "entity_id": self.owner_a,
                 "valid_from": "2026-06-02T00:00:00+00:00",
                 "valid_to": "2026-06-03T00:00:00+00:00", "is_current": 0},
                {"slug": "A", "entity_id": self.owner_a,
                 "valid_from": "2026-06-03T00:00:00+00:00", "is_current": 1},
            ],
        )
        captures = MODULE.load_owner_ledger_captures(db_path, branch="en")
        self.assertEqual([capture["fullname"] for capture in captures], ["A"])
        events = MODULE.load_owner_ledger_lifecycle_events(db_path, branch="en")
        self.assertEqual(
            [(event["old_slug"], event["new_slug"]) for event in events],
            [("A", "B"), ("B", "A")],
        )

    def test_directory_discovers_branch_scoped_sqlite3_and_db(self):
        for suffix in (".sqlite3", ".db"):
            with self.subTest(suffix=suffix):
                root = self.root / f"dir-{suffix.lstrip('.')}"
                root.mkdir()
                create_v2_owner_db(
                    root / f"en{suffix}",
                    pages=[{
                        "slug": "alpha", "entity_id": self.owner_a,
                        "source": "alpha", "html": "<p>alpha</p>",
                        "updated_at": "2026-05-01T00:00:00+00:00",
                    }],
                )
                captures = MODULE.load_owner_ledger_captures(root, branch="en", site="scp-wiki")
                self.assertEqual([capture["fullname"] for capture in captures], ["alpha"])

    def test_branch_directory_resolves_captures_and_lifecycle_events_together(self):
        branch_root = self.root / "en"
        page_dir = branch_root / "pages" / "alpha"
        page_dir.mkdir(parents=True)
        (page_dir / "entity_id.txt").write_text(f"{self.owner_a}\n", encoding="utf-8")
        (page_dir / "api-response.json").write_text(
            json.dumps({
                "slug": "alpha", "site": "scp-wiki", "source": "alpha",
                "html": "<p>alpha</p>", "html_capture_method": "xmlrpc-zero-extra",
                "meta": {"title": "Alpha", "created_at": "2026-01-01T00:00:00Z",
                         "updated_at": "2026-02-01T00:00:00Z"},
            }),
            encoding="utf-8",
        )
        (branch_root / "lifecycle-events.json").write_text(
            json.dumps({
                "schema_version": 1, "branch": "en",
                "events": [{
                    "event_type": "tombstone", "branch": "en", "entity_id": self.owner_b,
                    "old_slug": "gone", "new_slug": None,
                    "match_method": "owner_tombstone",
                    "observed_at": "2026-06-04T00:00:00+00:00",
                }],
            }),
            encoding="utf-8",
        )
        captures = MODULE.load_owner_ledger_captures(self.root, branch="en", site="scp-wiki")
        self.assertEqual([capture["fullname"] for capture in captures], ["alpha"])
        events = MODULE.load_owner_ledger_lifecycle_events(self.root, branch="en")
        self.assertEqual([event["old_slug"] for event in events], ["gone"])


class CrossOwnerLedgerRegressionTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.owner_a = "aaaaaaaa-1111-1111-1111-111111111111"
        self.owner_d = "dddddddd-4444-4444-4444-444444444444"
        self.payload = {
            "fullname": "x", "title": "X",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-06-02T00:00:00Z",
            "content": "source", "html": "<p>source</p>",
            "html_capture_method": "single-page-get",
        }
        self.events = [
            {
                "event_type": "rename", "branch": "en", "entity_id": owner,
                "old_slug": old_slug, "new_slug": new_slug,
                "match_method": "slug_binding_transition",
                "observed_at": f"2026-06-{day:02d}T00:00:00+00:00",
            }
            for owner, old_slug, new_slug, day in (
                (self.owner_a, "x", "w", 3),
                (self.owner_d, "q", "x", 4),
                (self.owner_d, "x", "z", 5),
            )
        ]

    def test_node_export_of_separate_cross_owner_moves_can_be_read(self):
        cli = SCRIPT.with_name("export-corpus-captures.mjs")
        captures_file = self.root / "input.jsonl"
        events_file = self.root / "events.json"
        export_root = self.root / "export"
        command = [
            "node", str(cli), "--captures", str(captures_file),
            "--export-root", str(export_root), "--branch", "en", "--site", "scp-wiki",
        ]
        captures_file.write_text(json.dumps({
            "received_at": self.payload["updated_at"],
            "payload": {**self.payload, "owner_entity_id": self.owner_a},
        }) + "\n", encoding="utf-8")
        subprocess.run([*command, "--run-id", "seed"], check=True, capture_output=True)
        projection_file = export_root / "en" / "pages" / "x" / "api-response.json"
        old_payload = projection_file.read_bytes()
        captures_file.write_text("", encoding="utf-8")
        for i, event in enumerate(self.events):
            events_file.write_text(json.dumps({
                "schema_version": 1, "branch": "en", "events": [event],
            }), encoding="utf-8")
            subprocess.run([
                *command, "--run-id", f"move-{i}", "--lifecycle-events", str(events_file),
            ], check=True, capture_output=True)
        self.assertEqual(MODULE.load_owner_ledger_captures(
            export_root, branch="en", site="scp-wiki"
        ), [])
        projection_file.write_bytes(old_payload)
        self.assertEqual(MODULE.load_owner_ledger_captures(
            export_root, branch="en", site="scp-wiki"
        ), [])

    def test_branch_projection_preserves_receipt_evidence_for_slug_reuse(self):
        cli = SCRIPT.with_name("export-corpus-captures.mjs")
        captures_file = self.root / "input.jsonl"
        events_file = self.root / "events.json"
        scope = {"branch": "en", "site": "scp-wiki"}
        departed, arrival, departure = self.events
        received_at = arrival["observed_at"]
        edited_at = "2026-06-01T00:00:00Z"
        capture = {
            "received_at": received_at,
            "payload": {**self.payload, "owner_entity_id": self.owner_d, "updated_at": edited_at},
        }

        def export(root, run_id, captures, events):
            captures_file.write_text(
                "".join(json.dumps(item) + "\n" for item in captures), encoding="utf-8",
            )
            events_file.write_text(json.dumps({**scope, "events": events}), encoding="utf-8")
            result = subprocess.run([
                "node", str(cli), "--captures", str(captures_file),
                "--lifecycle-events", str(events_file), "--export-root", str(root),
                "--branch", "en", "--site", "scp-wiki", "--run-id", run_id,
            ], capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)

        source = self.root / "source"
        export(source, "r1", [], [departed])
        export(source, "r2", [capture], [])
        branch_root = source / "en"
        direct = MODULE.load_owner_ledger_captures(branch_root / "_runs/r2/responses.ndjson", **scope)
        projected = MODULE.load_owner_ledger_captures(branch_root, **scope)
        self.assertEqual([item["received_at"] for item in direct], [received_at])
        self.assertEqual([item["received_at"] for item in projected], [received_at])
        self.assertEqual(projected[0]["payload"]["updated_at"], edited_at)

        export(source, "r3", [], [departure])
        for name, captures in (("direct", direct), ("projected", projected)):
            with self.subTest(source=name):
                replay = self.root / name
                export(replay, "replay", captures, [departed])
                export(replay, "r3", [], [departure])
                current = json.loads((replay / "en/pages/x/current.json").read_text(encoding="utf-8"))
                self.assertEqual((current["status"], current["entity_id"]), ("renamed", self.owner_d))

    def test_stored_responses_keep_resolved_owners_through_slug_reuse(self):
        captures_file = self.root / "input.jsonl"
        events_file = self.root / "events.json"
        scope = {"branch": "en", "site": "scp-wiki"}
        payload = {**self.payload, "updated_at": "2026-06-01T00:00:00Z"}
        seed = {
            "owner_entity_id": self.owner_a,
            "received_at": payload["updated_at"], "payload": payload,
        }
        incoming = {"received_at": self.events[1]["observed_at"], "payload": payload}
        runs = (
            ("seed", seed, [], self.owner_a),
            ("depart-a", None, self.events[:1], None),
            ("arrive-d", None, self.events[1:2], None),
            ("capture-d", incoming, [], self.owner_d),
            ("depart-d", None, self.events[2:], None),
        )
        for legacy in (False, True):
            with self.subTest(legacy=legacy):
                export_root = self.root / f"export-{legacy}"
                command = [
                    "node", str(SCRIPT.with_name("export-corpus-captures.mjs")),
                    "--captures", str(captures_file), "--lifecycle-events", str(events_file),
                    "--export-root", str(export_root), "--branch", "en", "--site", "scp-wiki",
                ]
                for run_id, entry, events, expected_owner in runs:
                    with self.subTest(run_id=run_id):
                        captures_file.write_text(json.dumps(entry) + "\n" if entry else "", encoding="utf-8")
                        events_file.write_text(json.dumps({
                            "schema_version": 1, **scope, "events": events,
                        }), encoding="utf-8")
                        subprocess.run([*command, "--run-id", run_id], check=True, capture_output=True)
                        if entry is not None:
                            ledger = export_root / "en" / "_runs" / run_id / "responses.ndjson"
                            records = [json.loads(line) for line in ledger.read_text(encoding="utf-8").splitlines()]
                            response = next(record for record in records if record["method"] == "pages.get_one")
                            if legacy:
                                response.pop("owner_entity_id", None)
                                ledger.write_text("".join(json.dumps(record) + "\n" for record in records), encoding="utf-8")
                            else:
                                self.assertEqual(response.get("owner_entity_id"), expected_owner)
                            stored = MODULE.load_owner_ledger_captures(ledger, **scope)
                            self.assertEqual(stored[0]["payload"]["owner_entity_id"], expected_owner)
                        captures = MODULE.load_owner_ledger_captures(export_root, **scope)
                        self.assertEqual(
                            [(capture["fullname"], capture["payload"].get("owner_entity_id")) for capture in captures],
                            [("x", expected_owner)] if expected_owner else [],
                        )

    def test_nested_run_inline_lifecycle_events_retire_the_payload(self):
        root = self.root / "en"
        run_dir = root / "_runs" / "legacy"
        run_dir.mkdir(parents=True)
        event = self.events[0]
        (run_dir / "responses.ndjson").write_text(json.dumps({
            "method": "pages.get_one", "owner_entity_id": self.owner_a,
            "payload": self.payload, "lifecycle_events": [event],
        }) + "\n", encoding="utf-8")
        scope = {"branch": "en", "site": "scp-wiki"}
        self.assertEqual(MODULE.load_owner_ledger_lifecycle_events(root, **scope), [event])
        self.assertEqual(MODULE.load_owner_ledger_captures(root, **scope), [])

    def test_lifecycle_envelope_rejects_foreign_site_with_local_event(self):
        (self.root / "lifecycle-events.json").write_text(json.dumps({
            "schema_version": 1, "branch": "en", "site": "scp-jp", "events": self.events[:1],
        }), encoding="utf-8")
        scope = {"branch": "en", "site": "scp-wiki"}
        for load in (MODULE.load_owner_ledger_lifecycle_events, MODULE.load_owner_ledger_captures):
            with self.subTest(load=load.__name__):
                with self.assertRaisesRegex(RuntimeError, "lifecycle events site mismatch"):
                    load(self.root, **scope)

    def test_lifecycle_events_deduplicate_across_distinct_run_ids(self):
        root = self.root / "dedup"
        root.mkdir()
        base_event = dict(self.events[0])
        (root / "lifecycle-events.json").write_text(json.dumps({
            "schema_version": 1, "branch": "en", "site": "scp-wiki",
            "events": [{**base_event, "run_id": "run-1"}],
        }), encoding="utf-8")
        for run_id in ("run-2", "run-3"):
            run_dir = root / "runs" / run_id
            run_dir.mkdir(parents=True)
            (run_dir / "lifecycle-events.json").write_text(json.dumps({
                "schema_version": 1, "branch": "en", "site": "scp-wiki",
                "events": [{**base_event, "run_id": run_id}],
            }), encoding="utf-8")
        loaded = MODULE.load_owner_ledger_lifecycle_events(root, branch="en", site="scp-wiki")
        self.assertEqual(loaded, [{**base_event, "run_id": "run-1"}])

    def test_legacy_capture_events_and_top_level_owner_retire_the_payload(self):
        event = self.events[0]
        for inline in (True, False):
            with self.subTest(inline=inline):
                root = self.root / str(inline)
                root.mkdir()
                entry = {"payload": dict(self.payload)}
                if inline:
                    entry["payload"]["owner_entity_id"] = self.owner_a
                    entry["lifecycle_events"] = [event]
                else:
                    entry["owner_entity_id"] = self.owner_a
                    (root / "lifecycle-events.json").write_text(json.dumps({
                        "schema_version": 1, "branch": "en", "events": [event],
                    }), encoding="utf-8")
                (root / "captures.jsonl").write_text(json.dumps(entry) + "\n", encoding="utf-8")
                self.assertEqual(MODULE.load_owner_ledger_lifecycle_events(
                    root, branch="en", site="scp-wiki"
                ), [event])
                self.assertEqual(MODULE.load_owner_ledger_captures(
                    root, branch="en", site="scp-wiki"
                ), [])

    def test_foreign_projected_v1_scope_is_rejected_before_conversion(self):
        page_dir = self.root / "en" / "pages" / "x"
        page_dir.mkdir(parents=True)
        for branch, site, field in (
            ("jp", "scp-jp", "branch"), ("en", "scp-jp", "site"),
        ):
            with self.subTest(branch=branch, site=site):
                (page_dir / "api-response.json").write_text(json.dumps({
                    "slug": "x", "branch": branch, "site": site,
                    "source": "source", "html": "<p>source</p>",
                    "meta": {"title": "X", "branch": "en", "site": "scp-wiki"},
                }), encoding="utf-8")
                with self.assertRaisesRegex(RuntimeError, f"capture {field} mismatch"):
                    MODULE.load_owner_ledger_captures(self.root, branch="en", site="scp-wiki")

    def test_tombstoned_payload_does_not_become_active_without_a_sidecar(self):
        raw = {**self.payload, "owner_entity_id": self.owner_a, "lifecycle_status": "tombstoned"}
        projected = {
            "slug": raw["fullname"], "source": raw["content"], "html": raw["html"],
            "html_capture_method": raw["html_capture_method"],
            "owner_entity_id": self.owner_a, "lifecycle_status": "tombstoned",
            "meta": {key: raw[key] for key in ("title", "created_at", "updated_at")},
        }
        ledger = self.root / "captures.jsonl"
        page_file = self.root / "pages/x/api-response.json"
        page_file.parent.mkdir(parents=True)
        for capture_file, payload in ((ledger, raw), (page_file, projected)):
            with self.subTest(path=capture_file.name):
                entry = {"payload": payload} if capture_file == ledger else payload
                capture_file.write_text(json.dumps(entry) + "\n", encoding="utf-8")
                self.assertEqual(MODULE.load_owner_ledger_captures(
                    capture_file, branch="en", site="scp-wiki",
                ), [])

    def test_branch_projection_recovers_snapshot_timestamp_without_run_responses(self):
        cli = SCRIPT.with_name("export-corpus-captures.mjs")
        captures_file = self.root / "input.jsonl"
        events_file = self.root / "events.json"
        scope = {"branch": "en", "site": "scp-wiki"}
        departed, arrival, departure = self.events
        received_at = arrival["observed_at"]
        edited_at = "2026-06-01T00:00:00Z"
        capture = {
            "received_at": received_at,
            "payload": {**self.payload, "owner_entity_id": self.owner_d, "updated_at": edited_at},
        }

        def export(root, run_id, captures, events):
            captures_file.write_text(
                "".join(json.dumps(item) + "\n" for item in captures), encoding="utf-8",
            )
            events_file.write_text(json.dumps({**scope, "events": events}), encoding="utf-8")
            result = subprocess.run([
                "node", str(cli), "--captures", str(captures_file),
                "--lifecycle-events", str(events_file), "--export-root", str(root),
                "--branch", "en", "--site", "scp-wiki", "--run-id", run_id,
            ], capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)

        source = self.root / "source"
        export(source, "r1", [], [departed])
        export(source, "r2", [capture], [])
        branch_root = source / "en"
        (branch_root / "_runs" / "r2" / "responses.ndjson").unlink()
        projected = MODULE.load_owner_ledger_captures(branch_root, **scope)
        self.assertEqual([item["received_at"] for item in projected], [received_at])
        self.assertEqual(projected[0]["payload"]["updated_at"], edited_at)

        replay = self.root / "replay"
        export(replay, "replay", projected, [departed])
        export(replay, "r3", [], [departure])
        current = json.loads((replay / "en/pages/x/current.json").read_text(encoding="utf-8"))
        self.assertEqual((current["status"], current["entity_id"]), ("renamed", self.owner_d))

        page_current = json.loads((branch_root / "pages/x/current.json").read_text(encoding="utf-8"))
        snapshot_path = (
            branch_root / "by-uuid" / self.owner_d / "snapshots" / f"{page_current['capture_id']}.json"
        )
        snapshot = json.loads(snapshot_path.read_text(encoding="utf-8"))
        snapshot["content_sha256"] = "sha256:" + ("0" * 64)
        snapshot_path.write_text(json.dumps(snapshot), encoding="utf-8")
        mismatched = MODULE.load_owner_ledger_captures(branch_root, **scope)
        self.assertEqual([item["received_at"] for item in mismatched], [edited_at])

    def test_legacy_retired_current_marker_binds_owner_for_projected_api_response(self):
        cli = SCRIPT.with_name("export-corpus-captures.mjs")
        captures_file = self.root / "input.jsonl"
        events_file = self.root / "events.json"
        scope = {"branch": "en", "site": "scp-wiki"}
        export_root = self.root / "legacy-marker"
        captures_file.write_text(json.dumps({
            "owner_entity_id": self.owner_a,
            "received_at": "2026-06-01T00:00:00Z",
            "payload": self.payload,
        }) + "\n", encoding="utf-8")
        events_file.write_text(json.dumps({"schema_version": 1, **scope, "events": []}), encoding="utf-8")
        subprocess.run([
            "node", str(cli), "--captures", str(captures_file),
            "--lifecycle-events", str(events_file), "--export-root", str(export_root),
            "--branch", "en", "--site", "scp-wiki", "--run-id", "seed",
        ], check=True, capture_output=True)
        captures_file.write_text("", encoding="utf-8")
        events_file.write_text(json.dumps({"schema_version": 1, **scope, "events": self.events[:1]}), encoding="utf-8")
        subprocess.run([
            "node", str(cli), "--captures", str(captures_file),
            "--lifecycle-events", str(events_file), "--export-root", str(export_root),
            "--branch", "en", "--site", "scp-wiki", "--run-id", "depart-a",
        ], check=True, capture_output=True)
        page_dir = export_root / "en" / "pages" / "x"
        api_path = page_dir / "api-response.json"
        expected_events = [{**self.events[0], "run_id": "depart-a"}]
        self.assertEqual(MODULE.load_owner_ledger_lifecycle_events(api_path, **scope), expected_events)
        self.assertEqual(MODULE.load_owner_ledger_captures(api_path, **scope), [])
        marker = json.loads((page_dir / "current.json").read_text(encoding="utf-8"))
        marker.pop("capture_id", None)
        marker.pop("payload_sha256", None)
        (page_dir / "current.json").write_text(json.dumps(marker), encoding="utf-8")
        (page_dir / "entity_id.txt").unlink()
        self.assertEqual(MODULE.load_owner_ledger_captures(export_root, **scope), [])
        self.assertEqual(MODULE.load_owner_ledger_lifecycle_events(api_path, **scope), expected_events)
        self.assertEqual(MODULE.load_owner_ledger_captures(api_path, **scope), [])

        owner_c = "cccccccc-3333-3333-3333-333333333333"
        api_payload = json.loads(api_path.read_text(encoding="utf-8"))
        api_payload["owner_entity_id"] = owner_c
        api_path.write_text(json.dumps(api_payload), encoding="utf-8")
        with self.assertRaisesRegex(RuntimeError, "conflicting owner entity id"):
            MODULE.load_owner_ledger_captures(export_root, **scope)

    def test_missing_get_one_object_rejects_mismatched_projection_timestamp(self):
        cli = SCRIPT.with_name("export-corpus-captures.mjs")
        captures_file = self.root / "input.jsonl"
        events_file = self.root / "events.json"
        scope = {"branch": "en", "site": "scp-wiki"}
        departed, _, departure = self.events
        edited_old = "2026-06-01T00:00:00Z"
        received_old = "2026-06-02T00:00:00Z"
        edited_new = "2026-06-04T00:00:00Z"

        def export(root, run_id, captures, events):
            captures_file.write_text(
                "".join(json.dumps(item) + "\n" for item in captures), encoding="utf-8",
            )
            events_file.write_text(json.dumps({**scope, "events": events}), encoding="utf-8")
            result = subprocess.run([
                "node", str(cli), "--captures", str(captures_file),
                "--lifecycle-events", str(events_file), "--export-root", str(root),
                "--branch", "en", "--site", "scp-wiki", "--run-id", run_id,
            ], capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)

        source = self.root / "source-missing-obj"
        export(source, "old", [{
            "received_at": received_old,
            "payload": {
                **self.payload, "owner_entity_id": self.owner_d,
                "title": "X", "content": "source", "updated_at": edited_old,
            },
        }], [])
        branch_root = source / "en"
        (branch_root / "_runs" / "old" / "responses.ndjson").unlink()
        page_current = json.loads((branch_root / "pages/x/current.json").read_text(encoding="utf-8"))
        snapshot_path = (
            branch_root / "by-uuid" / self.owner_d / "snapshots" / f"{page_current['capture_id']}.json"
        )
        snapshot = json.loads(snapshot_path.read_text(encoding="utf-8"))
        object_path = branch_root / snapshot["get_one_response"]["object_path"]
        object_path.unlink()
        unmodified = MODULE.load_owner_ledger_captures(branch_root, **scope)
        self.assertEqual([item["received_at"] for item in unmodified], [received_old])

        replacement_root = self.root / "replacement-new"
        export(replacement_root, "new", [{
            "received_at": edited_new,
            "payload": {
                **self.payload, "owner_entity_id": self.owner_d,
                "title": "New", "content": "source", "updated_at": edited_new,
            },
        }], [])
        (branch_root / "pages/x/api-response.json").write_bytes(
            (replacement_root / "en/pages/x/api-response.json").read_bytes()
        )
        replaced = MODULE.load_owner_ledger_captures(branch_root, **scope)
        self.assertEqual([item["received_at"] for item in replaced], [edited_new])

        replay = self.root / "replay-missing-obj"
        export(replay, "replay", replaced, [departed])
        export(replay, "depart-d", [], [departure])
        current = json.loads((replay / "en/pages/x/current.json").read_text(encoding="utf-8"))
        self.assertEqual((current["status"], current["entity_id"]), ("renamed", self.owner_d))

        new_current = json.loads((replacement_root / "en/pages/x/current.json").read_text(encoding="utf-8"))
        new_snapshot_path = (
            replacement_root / "en/by-uuid" / self.owner_d / "snapshots" / f"{new_current['capture_id']}.json"
        )
        new_snapshot = json.loads(new_snapshot_path.read_text(encoding="utf-8"))
        new_object_rel = new_snapshot["get_one_response"]["object_path"]
        snapshot["get_one_response"].pop("payload_sha256", None)
        snapshot["get_one_response"]["object_path"] = new_object_rel
        snapshot_path.write_text(json.dumps(snapshot), encoding="utf-8")
        new_object_dest = branch_root / new_object_rel
        new_object_dest.parent.mkdir(parents=True, exist_ok=True)
        new_object_dest.write_bytes((replacement_root / "en" / new_object_rel).read_bytes())
        for target in (branch_root, branch_root / "pages/x/api-response.json"):
            loaded = MODULE.load_owner_ledger_captures(target, **scope)
            self.assertEqual([item["received_at"] for item in loaded], [edited_new])
        replay_conflict = self.root / "replay-current-sha-conflict"
        export(replay_conflict, "replay", loaded, [departed])
        export(replay_conflict, "depart-d", [], [departure])
        current = json.loads((replay_conflict / "en/pages/x/current.json").read_text(encoding="utf-8"))
        self.assertEqual((current["status"], current["entity_id"]), ("renamed", self.owner_d))

    def test_standalone_response_checks_request_site_for_inline_and_object_payloads(self):
        ledger = self.root / "responses.ndjson"
        object_bytes = json.dumps(self.payload).encode("utf-8")
        object_hex = hashlib.sha256(object_bytes).hexdigest()
        object_rel = f"_objects/sha256/{object_hex[:2]}/{object_hex}.json"
        object_path = self.root / object_rel
        object_path.parent.mkdir(parents=True)
        object_path.write_bytes(object_bytes)
        scope = {"branch": "en", "site": "scp-wiki"}
        object_body = {
            "payload_object": object_rel,
            "payload_sha256": f"sha256:{object_hex}",
        }
        for body in ({"payload": self.payload}, object_body):
            with self.subTest(fields=list(body)):
                record = {"method": "pages.get_one", "request": {"site": "scp-jp", "page": "x"}, **body}
                ledger.write_text(json.dumps(record) + "\n", encoding="utf-8")
                with self.assertRaisesRegex(RuntimeError, "capture site mismatch"):
                    MODULE.load_owner_ledger_captures(ledger, **scope)
                captures = MODULE.load_owner_ledger_captures(ledger, branch="jp", site="scp-jp")
                self.assertEqual([capture["fullname"] for capture in captures], ["x"])


class CodeRabbitR11ClearedFrontierTest(unittest.TestCase):
    def test_cleared_scan_frontier_starts_full_inventory_scan(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            checkout = root / "wikidot.py"
            (checkout / "src" / "wikidot").mkdir(parents=True)
            watermark_file = root / "watermark.json"
            watermark_file.write_text(
                json.dumps({
                    "schema_version": 1,
                    "sites": {
                        "scp-wiki": {
                            "max_updated_at": "2026-12-30T11:00:00Z",
                            "watermark": "2026-12-30T11:00:00Z",
                            "scan_watermark_updated_at": None,
                            "scan_watermark_verified": False,
                        },
                    },
                }),
                encoding="utf-8",
            )
            tracker = {}
            page = FakeFetchPage(
                "alpha", source="alpha source",
                updated_at="2026-12-30T10:00:00+00:00", tracker=tracker,
            )
            patches, _, tracker = FetchCapturesOfflineTest().install_fake_wikidot(
                {"alpha": page}, iter_candidates=[page], tracker=tracker,
            )
            args = [
                "--site", "scp-wiki", "--branch", "en",
                "--output-dir", str(root / "out"),
                "--wikidot-py-checkout", str(checkout),
                "--lease-file", str(root / "lease.json"),
                "--watermark-file", str(watermark_file),
            ]
            with patches, mock.patch.object(
                MODULE.sys, "path", list(sys.path)
            ), mock.patch.dict(
                MODULE.os.environ,
                {"WIKIDOT_USERNAME": "", "WIKIDOT_PASSWORD": ""},
            ):
                self.assertEqual(MODULE.main(args), 0)
            self.assertEqual(tracker["full_page_gets"], ["alpha"])
            ledger_entries = [
                json.loads(line)
                for line in (root / "out" / "request-ledger.ndjson").read_text().splitlines()
            ]
            self.assertTrue(
                any(entry.get("method") == "pages.iter_search" for entry in ledger_entries)
            )


class TerminalRenameBackRegressionTest(unittest.TestCase):
    def setUp(self):
        self._temp = tempfile.TemporaryDirectory()
        self.root = Path(self._temp.name)
        self.owner_a = "aaaaaaaa-1111-1111-1111-111111111111"
        self.owner_b = "bbbbbbbb-2222-2222-2222-222222222222"
        self.events = [
            {
                "event_type": "rename", "branch": "en", "entity_id": self.owner_a,
                "old_slug": "x", "new_slug": "y", "match_method": "slug_binding_transition",
                "observed_at": "2026-06-01T00:00:00+00:00",
            },
            {
                "event_type": "rename", "branch": "en", "entity_id": self.owner_a,
                "old_slug": "y", "new_slug": "x", "match_method": "slug_binding_transition",
                "observed_at": "2026-06-02T00:00:00+00:00",
            },
        ]

    def tearDown(self):
        self._temp.cleanup()

    def _write_stale_renamed_x(self, branch_root: Path, *, include_api_response: bool = True) -> None:
        page_dir = branch_root / "pages" / "x"
        page_dir.mkdir(parents=True)
        (page_dir / "entity_id.txt").write_text(f"{self.owner_a}\n", encoding="utf-8")
        (page_dir / "current.json").write_text(
            json.dumps({
                "schema_version": 1, "run_id": "prior-run", "fullname": "x",
                "entity_id": self.owner_a, "status": "renamed", "renamed_to": "y",
                "observed_at": "2026-06-01T00:00:00+00:00",
            }),
            encoding="utf-8",
        )
        if include_api_response:
            (page_dir / "api-response.json").write_text(
                json.dumps({
                    "slug": "x", "site": "scp-wiki", "source": "healed source",
                    "html": "<p>healed</p>", "html_capture_method": "xmlrpc-zero-extra",
                    "meta": {"title": "X", "created_at": "2026-01-01T00:00:00Z",
                             "updated_at": "2026-06-03T00:00:00Z"},
                }),
                encoding="utf-8",
            )
        (branch_root / "lifecycle-events.json").write_text(
            json.dumps({"schema_version": 1, "branch": "en", "events": self.events}),
            encoding="utf-8",
        )

    def test_stale_renamed_marker_does_not_block_later_active_capture(self):
        branch_root = self.root / "en"
        self._write_stale_renamed_x(branch_root)
        self.assertNotIn(
            (self.owner_a, "x"),
            MODULE._retired_owners(branch_root, self.events),
        )
        captured = MODULE.load_owner_ledger_captures(branch_root, branch="en", site="scp-wiki")
        self.assertEqual([capture["fullname"] for capture in captured], ["x"])
        self.assertEqual(captured[0]["payload"]["owner_entity_id"], self.owner_a)

    def test_active_rename_back_rejects_distinct_incoming_owner(self):
        branch_root = self.root / "en"
        self._write_stale_renamed_x(branch_root, include_api_response=False)
        record = {
            "method": "pages.get_one",
            "payload": {
                "fullname": "x", "title": "X", "created_at": "2026-01-01T00:00:00Z",
                "updated_at": "2026-06-03T00:00:00Z", "content": "other",
                "html": "<p>other</p>", "html_capture_method": "single-page-get",
                "owner_entity_id": self.owner_b,
            },
        }
        (branch_root / "captures.jsonl").write_text(
            json.dumps(record) + "\n", encoding="utf-8"
        )
        captured = MODULE.load_owner_ledger_captures(branch_root, branch="en", site="scp-wiki")
        self.assertEqual([capture["fullname"] for capture in captured], ["x"])
        self.assertEqual(captured[0]["payload"]["owner_entity_id"], self.owner_b)
        with mock.patch.object(
            MODULE,
            "fetch_captures",
            side_effect=AssertionError("owner ledger must not crawl Wikidot"),
        ):
            code = MODULE.main([
                "--site", "scp-wiki", "--branch", "en",
                "--from-owner-ledger", str(branch_root),
                "--output-dir", str(self.root / "out"),
                "--export-root", str(self.root / "export"),
            ])
        self.assertEqual(code, 2)
        self.assertFalse((self.root / "export" / "en" / "pages" / "x").exists())


class DiskMarkerTimestampRegressionTest(unittest.TestCase):
    def setUp(self):
        self._temp = tempfile.TemporaryDirectory()
        self.root = Path(self._temp.name)
        self.owner_a = "aaaaaaaa-1111-1111-1111-111111111111"
        self.owner_b = "bbbbbbbb-2222-2222-2222-222222222222"

    def tearDown(self):
        self._temp.cleanup()

    def _write_marker(self, branch_root: Path, status: str, timestamp: str | None) -> None:
        page_dir = branch_root / "pages" / "x"
        page_dir.mkdir(parents=True)
        (page_dir / "entity_id.txt").write_text(f"{self.owner_a}\n", encoding="utf-8")
        marker = {
            "schema_version": 1, "run_id": "marker-run", "fullname": "x",
            "entity_id": self.owner_a, "status": status,
        }
        if status == "renamed":
            marker["renamed_to"] = "y"
            if timestamp is not None:
                marker["renamed_at"] = timestamp
        elif status == "tombstoned":
            if timestamp is not None:
                marker["tombstoned_at"] = timestamp
        if timestamp is not None:
            marker["observed_at"] = timestamp
        (page_dir / "current.json").write_text(json.dumps(marker), encoding="utf-8")
        (page_dir / "api-response.json").write_text(
            json.dumps({
                "slug": "x", "site": "scp-wiki", "source": "returned source",
                "html": "<p>returned</p>", "html_capture_method": "xmlrpc-zero-extra",
                "meta": {"title": "X", "created_at": "2026-01-01T00:00:00Z",
                         "updated_at": "2026-06-03T00:00:00Z"},
            }),
            encoding="utf-8",
        )

    def _arrival(self, old_slug: str, new_slug: str, observed_at: str) -> dict[str, Any]:
        return {
            "event_type": "rename", "branch": "en", "entity_id": self.owner_a,
            "old_slug": old_slug, "new_slug": new_slug,
            "match_method": "slug_binding_transition", "observed_at": observed_at,
        }

    def test_later_disk_marker_keeps_slug_retired(self):
        for status in ("renamed", "tombstoned", None):
            with self.subTest(status=status):
                root = self.root / f"later-{status}"
                branch_root = root / "en"
                self._write_marker(branch_root, status or "tombstoned", "2026-06-02T00:00:00+00:00")
                events = [self._arrival("y", "x", "2026-06-01T00:00:00+00:00")]
                (branch_root / "lifecycle-events.json").write_text(
                    json.dumps({"schema_version": 1, "branch": "en", "events": events}),
                    encoding="utf-8",
                )
                self.assertIn((self.owner_a, "x"), MODULE._retired_owners(branch_root, events))
                self.assertEqual(
                    MODULE.load_owner_ledger_captures(root, branch="en", site="scp-wiki"), []
                )

    def test_strictly_later_arrival_heals_stale_disk_marker(self):
        root = self.root / "heal"
        branch_root = root / "en"
        self._write_marker(branch_root, "renamed", "2026-06-01T00:00:00+00:00")
        events = [
            self._arrival("x", "y", "2026-06-01T00:00:00+00:00"),
            self._arrival("y", "x", "2026-06-02T00:00:00+00:00"),
        ]
        (branch_root / "lifecycle-events.json").write_text(
            json.dumps({"schema_version": 1, "branch": "en", "events": events}),
            encoding="utf-8",
        )
        self.assertNotIn((self.owner_a, "x"), MODULE._retired_owners(branch_root, events))
        captured = MODULE.load_owner_ledger_captures(root, branch="en", site="scp-wiki")
        self.assertEqual([capture["fullname"] for capture in captured], ["x"])


class CodeRabbitChronologicalAndDiscoveryRegressionTest(unittest.TestCase):
    def setUp(self):
        self._temp = tempfile.TemporaryDirectory()
        self.root = Path(self._temp.name)
        self.owner_a = "aaaaaaaa-1111-1111-1111-111111111111"

    def tearDown(self):
        self._temp.cleanup()

    def test_four_step_rename_cycle_stays_chronological_and_keeps_active_capture(self):
        events = [
            {"event_type": "rename", "branch": "en", "entity_id": self.owner_a,
             "old_slug": "x", "new_slug": "y", "match_method": "slug_binding_transition",
             "observed_at": "2026-06-01T00:00:00+00:00"},
            {"event_type": "rename", "branch": "en", "entity_id": self.owner_a,
             "old_slug": "y", "new_slug": "x", "match_method": "slug_binding_transition",
             "observed_at": "2026-06-02T00:00:00+00:00"},
            {"event_type": "rename", "branch": "en", "entity_id": self.owner_a,
             "old_slug": "x", "new_slug": "z", "match_method": "slug_binding_transition",
             "observed_at": "2026-06-03T00:00:00+00:00"},
            {"event_type": "rename", "branch": "en", "entity_id": self.owner_a,
             "old_slug": "z", "new_slug": "x", "match_method": "slug_binding_transition",
             "observed_at": "2026-06-04T00:00:00+00:00"},
        ]
        ordered = MODULE._order_lifecycle_events(list(reversed(events)))
        self.assertEqual(
            [(event["old_slug"], event["new_slug"]) for event in ordered],
            [("x", "y"), ("y", "x"), ("x", "z"), ("z", "x")],
        )
        branch_root = self.root / "en"
        page_dir = branch_root / "pages" / "x"
        page_dir.mkdir(parents=True)
        (page_dir / "entity_id.txt").write_text(f"{self.owner_a}\n", encoding="utf-8")
        (page_dir / "api-response.json").write_text(
            json.dumps({
                "slug": "x", "site": "scp-wiki", "source": "final source",
                "html": "<p>final</p>", "html_capture_method": "xmlrpc-zero-extra",
                "meta": {"title": "X", "created_at": "2026-01-01T00:00:00Z",
                         "updated_at": "2026-06-04T00:00:00Z"},
            }),
            encoding="utf-8",
        )
        (branch_root / "lifecycle-events.json").write_text(
            json.dumps({"schema_version": 1, "branch": "en", "events": ordered}),
            encoding="utf-8",
        )
        self.assertNotIn((self.owner_a, "x"), MODULE._retired_owners(branch_root, ordered))
        captured = MODULE.load_owner_ledger_captures(self.root, branch="en", site="scp-wiki")
        self.assertEqual([capture["fullname"] for capture in captured], ["x"])

    def test_branch_directory_discovers_captures_jsonl_only(self):
        branch_root = self.root / "en"
        branch_root.mkdir(parents=True)
        record = {
            "method": "pages.get_one",
            "payload": {
                "fullname": "alpha", "title": "Alpha",
                "created_at": "2026-01-01T00:00:00Z",
                "updated_at": "2026-02-01T00:00:00Z",
                "content": "alpha", "html": "<p>alpha</p>",
                "html_capture_method": "single-page-get",
                "owner_entity_id": self.owner_a,
            },
        }
        (branch_root / "captures.jsonl").write_text(json.dumps(record) + "\n", encoding="utf-8")
        captured = MODULE.load_owner_ledger_captures(self.root, branch="en", site="scp-wiki")
        self.assertEqual([capture["fullname"] for capture in captured], ["alpha"])


if __name__ == "__main__":
    unittest.main()
