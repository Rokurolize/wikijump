import importlib.util
import io
import json
import sys
import tempfile
import unittest
from datetime import datetime, timezone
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


class FetchCapturesOfflineTest(unittest.TestCase):
    def install_fake_wikidot(self, pages, candidates=()):
        requests = []

        class FakePageCollection:
            def get(self, slug, raise_when_not_found=True):
                if raise_when_not_found and slug not in pages:
                    raise LookupError(slug)
                return pages.get(slug)

        class FakeSite:
            page = FakePageCollection()
            pages = SimpleNamespace(
                search=lambda **kwargs: list(candidates)
            )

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
        return patches, requests

    def test_fetch_captures_default_and_capture_html_plumbing(self):
        pages = {
            "alpha": make_page(
                slug="alpha",
                source="source alpha",
                html='<div id="page-content"><p>rendered</p></div>',
            ),
            "beta": make_page(slug="beta", source="source beta"),
        }
        patches, requests = self.install_fake_wikidot(pages)
        with tempfile.TemporaryDirectory() as root, patches, mock.patch.object(
            MODULE.sys, "path", list(sys.path)
        ), mock.patch.dict(
            MODULE.os.environ,
            {"WIKIDOT_USERNAME": "", "WIKIDOT_PASSWORD": ""},
        ):
            checkout = Path(root)
            (checkout / "src" / "wikidot").mkdir(parents=True)
            captures = MODULE.fetch_captures(
                "scp-wiki", ["alpha", "beta"], checkout
            )
            self.assertEqual([item["payload"]["html"] for item in captures], ["", ""])
            self.assertEqual(captures[0]["payload"]["content"], "source alpha")
            self.assertEqual(len(requests), 1)
            self.assertNotIn("username", requests[0])

            captures = MODULE.fetch_captures(
                "scp-wiki", ["alpha"], checkout, capture_html=True
            )
            self.assertEqual(captures[0]["payload"]["html"], "<p>rendered</p>")

    def test_fetch_captures_fails_closed_on_missing_page_or_html(self):
        pages = {"alpha": make_page(slug="alpha", source="ok")}
        patches, _ = self.install_fake_wikidot(pages)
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
                    "scp-wiki", ["alpha", "missing"], checkout
                )
            with self.assertRaisesRegex(RuntimeError, "alpha.*RuntimeError") as ctx:
                MODULE.fetch_captures(
                    "scp-wiki",
                    ["alpha"],
                    checkout,
                    capture_html=True,
                    rendered_html_fetcher=lambda site, slug: (
                        (_ for _ in ()).throw(RuntimeError("no rendered HTML"))
                    ),
                )
            self.assertIn("no rendered HTML", str(ctx.exception))

    def test_fetch_captures_uses_rendered_html_fallback(self):
        pages = {"alpha": make_page(slug="alpha", source="ok")}
        patches, _ = self.install_fake_wikidot(pages)
        calls = []
        with tempfile.TemporaryDirectory() as root, patches, mock.patch.object(
            MODULE.sys, "path", list(sys.path)
        ):
            checkout = Path(root)
            (checkout / "src" / "wikidot").mkdir(parents=True)
            captures = MODULE.fetch_captures(
                "scp-wiki",
                ["alpha"],
                checkout,
                capture_html=True,
                rendered_html_fetcher=lambda site, slug: calls.append((site, slug))
                or '<div id="page-content"><p>fallback</p></div>',
            )
        self.assertEqual(calls, [("scp-wiki", "alpha")])
        self.assertEqual(captures[0]["payload"]["html"], "<p>fallback</p>")

    def test_rendered_html_fetch_fails_closed_on_non_200(self):
        response = HTTPError(
            "https://scp-wiki.wikidot.com/alpha", 503, "busy", {}, io.BytesIO()
        )
        with mock.patch.object(MODULE, "urlopen", side_effect=response):
            with self.assertRaisesRegex(RuntimeError, "HTTP 503"):
                MODULE.fetch_rendered_page_html("scp-wiki", "alpha")

    def test_rendered_html_fallback_fails_closed_without_page_content(self):
        page = make_page(slug="alpha")
        with self.assertRaisesRegex(RuntimeError, "#page-content"):
            MODULE.page_to_raw(
                page,
                capture_html=True,
                site_name="scp-wiki",
                rendered_html_fetcher=lambda site, slug: "<html><body>empty</body></html>",
            )
        with self.assertRaisesRegex(RuntimeError, "#page-content"):
            MODULE.page_to_raw(
                page,
                capture_html=True,
                site_name="scp-wiki",
                rendered_html_fetcher=lambda site, slug: "<p>fragment without wrapper</p>",
            )

    def test_since_discovers_descending_candidates_and_stops_early(self):
        candidates = [
            make_page(slug="new", updated_at="2026-01-03T00:00:00Z"),
            make_page(slug="tie", updated_at="2026-01-02T00:00:00Z"),
            make_page(slug="old", updated_at="2026-01-01T00:00:00Z"),
        ]
        pages = {page.fullname: page for page in candidates}
        patches, _ = self.install_fake_wikidot(pages, candidates)
        with tempfile.TemporaryDirectory() as root, patches, mock.patch.object(
            MODULE.sys, "path", list(sys.path)
        ):
            checkout = Path(root)
            (checkout / "src" / "wikidot").mkdir(parents=True)
            captures = MODULE.fetch_captures(
                "scp-wiki", [], checkout, since="2026-01-02T00:00:00Z"
            )
        self.assertEqual([item["fullname"] for item in captures], ["new", "tie"])

    def test_fetch_captures_sends_credentials_when_configured(self):
        pages = {"alpha": make_page(slug="alpha", source="ok")}
        patches, requests = self.install_fake_wikidot(pages)
        with tempfile.TemporaryDirectory() as root, patches, mock.patch.object(
            MODULE.sys, "path", list(sys.path)
        ), mock.patch.dict(
            MODULE.os.environ,
            {"WIKIDOT_USERNAME": "member", "WIKIDOT_PASSWORD": "secret"},
        ):
            checkout = Path(root)
            (checkout / "src" / "wikidot").mkdir(parents=True)
            MODULE.fetch_captures("scp-wiki", ["alpha"], checkout)
            self.assertEqual(
                requests[0]["username"], "member"
            )
            self.assertEqual(requests[0]["password"], "secret")


class CliTest(unittest.TestCase):
    def test_parser_defaults_and_capture_html_flag(self):
        default = MODULE.build_parser().parse_args(
            ["--site", "scp-wiki", "--slug", "alpha", "--output-dir", "/tmp/out"]
        )
        self.assertFalse(default.capture_html)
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
        with tempfile.TemporaryDirectory() as root:
            checkout = Path(root) / "wikidot.py"
            (checkout / "src" / "wikidot").mkdir(parents=True)
            output_dir = Path(root) / "out"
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
                    [
                        "--site",
                        "scp-wiki",
                        "--slug",
                        "alpha",
                        "--output-dir",
                        str(output_dir),
                        "--wikidot-py-checkout",
                        str(checkout),
                        "--capture-html",
                    ]
                )
            self.assertEqual(code, 0)
            self.assertEqual(fetch.call_args.args[0:2], ("scp-wiki", ["alpha"]))
            self.assertIs(fetch.call_args.kwargs["capture_html"], True)
            records = [
                json.loads(line)
                for line in (output_dir / "captures.jsonl").read_text().splitlines()
            ]
            self.assertEqual(records, expected)
            summary = json.loads(
                (output_dir / "capture-summary.json").read_text()
            )
            self.assertEqual(summary["captured"], ["alpha"])

            default_output = Path(root) / "out-default"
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
                        str(checkout),
                    ]
                )
            self.assertEqual(code, 0)
            self.assertIs(fetch.call_args.kwargs["capture_html"], False)

    def test_main_fail_closed_writes_nothing_on_fetch_error(self):
        with tempfile.TemporaryDirectory() as root:
            checkout = Path(root) / "wikidot.py"
            (checkout / "src" / "wikidot").mkdir(parents=True)
            output_dir = Path(root) / "out"
            with mock.patch.object(
                MODULE,
                "fetch_captures",
                side_effect=RuntimeError("capture failed for alpha"),
            ):
                code = MODULE.main(
                    [
                        "--site",
                        "scp-wiki",
                        "--slug",
                        "alpha",
                        "--output-dir",
                        str(output_dir),
                        "--wikidot-py-checkout",
                        str(checkout),
                        "--capture-html",
                    ]
                )
            self.assertEqual(code, 2)
            self.assertFalse(output_dir.exists())

    def test_main_since_without_slug_and_local_inventory_diff(self):
        with tempfile.TemporaryDirectory() as root:
            root_path = Path(root)
            checkout = root_path / "wikidot.py"
            (checkout / "src" / "wikidot").mkdir(parents=True)
            local_file = root_path / "local-slugs.txt"
            local_file.write_text("alpha\nremoved\n", encoding="utf-8")
            output_dir = root_path / "out"
            expected = [
                {"fullname": "alpha", "payload": {"html": ""}},
                {"fullname": "added", "payload": {"html": ""}},
            ]
            with mock.patch.object(MODULE, "fetch_captures", return_value=expected) as fetch:
                code = MODULE.main(
                    [
                        "--site",
                        "scp-wiki",
                        "--since",
                        "2026-01-01T00:00:00Z",
                        "--output-dir",
                        str(output_dir),
                        "--wikidot-py-checkout",
                        str(checkout),
                        "--diff-local-slugs-file",
                        str(local_file),
                    ]
                )
            self.assertEqual(code, 0)
            self.assertEqual(fetch.call_args.args[1], [])
            self.assertEqual(fetch.call_args.kwargs["since"], "2026-01-01T00:00:00Z")
            summary = json.loads((output_dir / "capture-summary.json").read_text())
            self.assertEqual(summary["slug_inventory_diff"]["added"], ["added"])
            self.assertEqual(summary["slug_inventory_diff"]["removed"], ["removed"])
            self.assertEqual(summary["slug_inventory_diff"]["unchanged"], ["alpha"])

    def test_main_rejects_missing_slug_and_invalid_since(self):
        with tempfile.TemporaryDirectory() as root:
            checkout = Path(root) / "wikidot.py"
            (checkout / "src" / "wikidot").mkdir(parents=True)
            output_dir = Path(root) / "out"
            self.assertEqual(
                MODULE.main(
                    [
                        "--site",
                        "scp-wiki",
                        "--output-dir",
                        str(output_dir),
                        "--wikidot-py-checkout",
                        str(checkout),
                    ]
                ),
                2,
            )
            self.assertEqual(
                MODULE.main(
                    [
                        "--site",
                        "scp-wiki",
                        "--since",
                        "invalid",
                        "--output-dir",
                        str(output_dir),
                        "--wikidot-py-checkout",
                        str(checkout),
                    ]
                ),
                2,
            )


if __name__ == "__main__":
    unittest.main()
