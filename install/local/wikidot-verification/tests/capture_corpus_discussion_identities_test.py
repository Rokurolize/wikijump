import asyncio
import contextlib
import hashlib
import importlib.util
import io
import json
import logging
import os
import sys
import tempfile
import unittest
from datetime import datetime, timedelta, timezone
from email.utils import parsedate_to_datetime
from pathlib import Path
from types import ModuleType, SimpleNamespace
from unittest import mock
from urllib.parse import urlsplit

SCRIPT = (
    Path(__file__).parents[1]
    / "scripts"
    / "capture-corpus-discussion-identities.py"
)
VALID_URL = "https://scp-wiki.wikidot.com/forum/t-123/alpha"
SOURCE = (
    b'<html><div id="header"><h1>SCP Wiki</h1></div>'
    b"<script>WIKIREQUEST.info.siteId = 42;</script></html>"
)
PLAN_OPERATION = (
    "ForumThread.posts high-level read; only ForumViewThreadPostsModule allowed; "
    "no action/event; attempt_limit=1; private response cache with durable barriers"
)


class FakeHeaders:
    def __init__(self, values=None):
        self._values = {}
        for key, value in (values or {}).items():
            self._values[str(key).lower()] = value

    def __getitem__(self, key):
        return self._values[key.lower()]

    def get(self, key, default=None):
        return self._values.get(key.lower(), default)

    def __contains__(self, key):
        return key.lower() in self._values

    def __iter__(self):
        return iter(self._values)

    def items(self):
        return self._values.items()

    def keys(self):
        return self._values.keys()


class FakeRequest:
    def __init__(self, method, url):
        self.method = method
        self.url = url


class FakeResponse:
    def __init__(self, status_code=200, headers=None, content=b"", request=None):
        self.status_code = status_code
        self.headers = FakeHeaders(headers)
        self.content = content
        self.request = request


class User:
    def __init__(self, id=1, name="member", unix_name="member"):
        self.id = id
        self.name = name
        self.unix_name = unix_name


_UNSET = object()


class Post:
    def __init__(
        self,
        id=11,
        parent_id=None,
        created_at=_UNSET,
        created_by=_UNSET,
        edited_at=_UNSET,
        edited_by=_UNSET,
        title="First",
        text="<p>alpha</p>",
    ):
        self.id = id
        self.parent_id = parent_id
        self.created_at = (
            created_at
            if created_at is not _UNSET
            else datetime(2026, 1, 1, 1, 0, 0)
        )
        self.created_by = (
            created_by
            if created_by is not _UNSET
            else User(id=10, name="Alice", unix_name="alice")
        )
        self.edited_at = (
            edited_at
            if edited_at is not _UNSET
            else datetime(2026, 1, 1, 2, 0, 0)
        )
        self.edited_by = (
            edited_by
            if edited_by is not _UNSET
            else User(id=11, name="Bob", unix_name="bob")
        )
        self.title = title
        self.text = text


class Thread:
    def __init__(
        self,
        id=123,
        title="Thread Title",
        description="Description",
        created_at=None,
        created_by=None,
        post_count=1,
        posts=None,
        posts_getter=None,
    ):
        self.id = id
        self.title = title
        self.description = description
        self.created_at = (
            created_at if created_at is not None else datetime(2026, 1, 1, 0, 0, 0)
        )
        self.created_by = (
            created_by
            if created_by is not None
            else User(id=7, name="ThreadOwner", unix_name="thread-owner")
        )
        self.post_count = post_count
        self._posts = posts
        self.posts_getter = posts_getter
        self.posts_reads = 0

    @property
    def posts(self):
        self.posts_reads += 1
        if self.posts_getter is not None:
            return self.posts_getter(self)
        return [] if self._posts is None else self._posts


def default_posts():
    return [Post()]


def expected_plan(
    source=SOURCE,
    source_url=VALID_URL,
    site_id=42,
    commit="a" * 40,
):
    return {
        "schema": "wikijump.source_discussion_acquisition_plan.v1",
        "source_document_sha256": hashlib.sha256(source).hexdigest(),
        "source_url": source_url,
        "source_site_id": site_id,
        "client_commit": commit,
        "actor": "anonymous",
        "operation": PLAN_OPERATION,
    }


def load_script(
    root,
    *,
    source=SOURCE,
    source_url=VALID_URL,
    output_dir=None,
    private_cache=None,
    has_fork=True,
    git_commit="a" * 40,
    git_status="",
    header_present=True,
    header_text="SCP Wiki",
    thread=None,
    fetch_posts=True,
    fetch_count=1,
    post_handler=None,
    fetch_headers=None,
    after_fetch=None,
    trace=None,
):
    root = Path(root)
    source_path = root / "source.html"
    source_path.write_bytes(source)
    output = Path(output_dir) if output_dir is not None else root / "out"
    cache = (
        Path(private_cache)
        if private_cache is not None
        else output / "private-anonymous-amc-cache"
    )
    if trace is not None:
        trace["record"] = {}
    if has_fork:
        repo = root / "wikidot-py"
        (repo / ".git").mkdir(parents=True)
        wikidot_file = repo / "src" / "wikidot" / "__init__.py"
        wikidot_file.parent.mkdir(parents=True)
        wikidot_file.write_text("")
    else:
        repo = None
        wikidot_file = (
            Path("/nonexistent-wikidot-client-checkout")
            / "src"
            / "wikidot"
            / "__init__.py"
        )

    record = {
        "soup_init": None,
        "soup_selectors": [],
        "node_get_text": [],
        "parse_calls": [],
        "site_kwargs": [],
        "client_kwargs": [],
        "clients": [],
        "ajax_configs": [],
        "git_calls": [],
        "post_calls": [],
    }
    if trace is not None:
        trace["record"] = record

    class FakeNode:
        def get_text(self, separator=None, strip=False):
            record["node_get_text"].append((separator, strip))
            return header_text

    class FakeSoup:
        def __init__(self, source_argument, parser):
            record["soup_init"] = {
                "source": source_argument,
                "parser": parser,
            }

        def select_one(self, selector):
            record["soup_selectors"].append(selector)
            if header_present and selector == "#header h1":
                return FakeNode()
            return None

    post_calls = record["post_calls"]

    def invoke_post_handler(url, kwargs, index):
        if post_handler is not None:
            result = post_handler(url, kwargs, index)
            if isinstance(result, BaseException):
                raise result
            return result
        body = b"<div>posts</div>"
        return FakeResponse(
            200,
            {"Content-Type": "text/html", "Content-Length": str(len(body))},
            body,
        )

    async def original_post(client, url, **kwargs):
        index = len(post_calls)
        post_calls.append({"self": client, "url": str(url), "kwargs": kwargs})
        return invoke_post_handler(url, kwargs, index)

    class FakeAsyncClient:
        post = original_post

        def __init__(self, headers=None, cookies=None):
            self.headers = FakeHeaders(headers)
            self.cookies = dict(cookies or {})

    httpx_mod = ModuleType("httpx")
    httpx_mod.AsyncClient = FakeAsyncClient
    httpx_mod.Response = FakeResponse
    httpx_mod.Request = FakeRequest

    if thread is None:
        thread = Thread()

    def attach_default_posts_getter(target):
        def getter(thread_object):
            hostname = urlsplit(source_url).hostname or ""
            endpoint = f"https://{hostname}/ajax-module-connector.php"
            headers = (
                fetch_headers
                if fetch_headers is not None
                else {"User-Agent": "test"}
            )

            async def perform():
                client = httpx_mod.AsyncClient()
                for index in range(fetch_count):
                    data = {
                        "moduleName": "forum/ForumViewThreadPostsModule",
                        "t": str(thread_object.id),
                        "pageNo": "1",
                        "wikidot_token7": f"token-{index}",
                    }
                    await httpx_mod.AsyncClient.post(
                        client, endpoint, data=data, headers=headers
                    )

            asyncio.run(perform())
            if after_fetch is not None:
                after_fetch(thread_object)
            if thread_object._posts is not None:
                return thread_object._posts
            return default_posts()

        target.posts_getter = getter

    if fetch_posts and thread.posts_getter is None:
        attach_default_posts_getter(thread)

    class FakeClient:
        def __init__(self, **kwargs):
            self.kwargs = kwargs
            self.entered = False
            self.exited = False
            self.exit_exception = None
            record["client_kwargs"].append(kwargs)
            record["clients"].append(self)

        def __enter__(self):
            self.entered = True
            return self

        def __exit__(self, exc_type, exc, tb):
            self.exited = True
            self.exit_exception = exc_type
            return False

    class FakeAjaxConfig:
        def __init__(self, **kwargs):
            self.kwargs = kwargs
            record["ajax_configs"].append(kwargs)

    class FakeSite:
        def __init__(self, **kwargs):
            self.kwargs = kwargs
            record["site_kwargs"].append(kwargs)
            for key, value in kwargs.items():
                setattr(self, key, value)

    class FakeForumThreadCollection:
        @staticmethod
        def _parse_thread_page(site, page):
            record["parse_calls"].append({"site": site, "page": page})
            return thread

    wikidot_mod = ModuleType("wikidot")
    wikidot_mod.__file__ = str(wikidot_file)
    wikidot_mod.Client = FakeClient
    connector_mod = ModuleType("wikidot.connector")
    ajax_mod = ModuleType("wikidot.connector.ajax")
    ajax_mod.AjaxModuleConnectorConfig = FakeAjaxConfig
    connector_mod.ajax = ajax_mod
    wikidot_mod.connector = connector_mod
    module_mod = ModuleType("wikidot.module")
    site_mod = ModuleType("wikidot.module.site")
    site_mod.Site = FakeSite
    thread_mod = ModuleType("wikidot.module.forum_thread")
    thread_mod.ForumThreadCollection = FakeForumThreadCollection
    module_mod.site = site_mod
    module_mod.forum_thread = thread_mod
    wikidot_mod.module = module_mod
    bs4_mod = ModuleType("bs4")
    bs4_mod.BeautifulSoup = FakeSoup
    fake_modules = {
        "httpx": httpx_mod,
        "bs4": bs4_mod,
        "wikidot": wikidot_mod,
        "wikidot.connector": connector_mod,
        "wikidot.connector.ajax": ajax_mod,
        "wikidot.module": module_mod,
        "wikidot.module.site": site_mod,
        "wikidot.module.forum_thread": thread_mod,
    }

    def fake_check_output(command, text=False, **kwargs):
        record["git_calls"].append(
            {"command": list(command), "text": text, "kwargs": kwargs}
        )
        if "rev-parse" in command:
            return git_commit + "\n"
        if "status" in command:
            return git_status
        raise AssertionError(f"unexpected git command: {command}")

    argv = [
        "capture-corpus-discussion-identities.py",
        "--source-document",
        str(source_path),
        "--source-url",
        source_url,
        "--output-dir",
        str(output),
    ]
    if private_cache is not None:
        argv += ["--private-response-cache", str(private_cache)]

    spec = importlib.util.spec_from_file_location(
        "capture_corpus_discussion_identities", SCRIPT
    )
    module = importlib.util.module_from_spec(spec)
    assert spec.loader is not None
    stdout = io.StringIO()
    with mock.patch.dict(sys.modules, fake_modules), mock.patch.object(
        sys, "argv", argv
    ), mock.patch(
        "subprocess.check_output", side_effect=fake_check_output
    ), contextlib.redirect_stdout(stdout):
        spec.loader.exec_module(module)

    return SimpleNamespace(
        module=module,
        root=root,
        output=output,
        cache=cache,
        source_path=source_path,
        source_url=source_url,
        plan_path=output / "plan.json",
        observation_path=output / "observation.json",
        stdout=stdout.getvalue(),
        record=record,
        thread=thread,
        httpx=httpx_mod,
        wikidot=wikidot_mod,
        original_post=original_post,
        wikidot_file=wikidot_file,
        repo=repo,
    )


def author(user):
    return {
        "type": type(user).__name__,
        "id": user.id,
        "name": user.name,
        "slug": user.unix_name,
    }


class ScriptTestCase(unittest.TestCase):
    def make_root(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        return Path(temp.name)

    def load(self, **kwargs):
        return load_script(self.make_root(), **kwargs)

    def load_ready(self, **kwargs):
        harness = self.load(**kwargs)
        for path in harness.cache.iterdir():
            if path.is_file():
                path.unlink()
        harness.module.requests.clear()
        harness.module.retry_until = 0.0
        harness.record["post_calls"].clear()
        return harness

    def endpoint(self, module, port=None):
        host = module.site_host
        authority = f"{host}:{port}" if port is not None else host
        return f"https://{authority}/ajax-module-connector.php"

    def valid_data(self, module, **overrides):
        data = {
            "moduleName": "forum/ForumViewThreadPostsModule",
            "t": str(module.thread.id),
            "pageNo": "1",
            "wikidot_token7": "token",
        }
        data.update(overrides)
        return data

    def call_cached_read(
        self, harness, *, url=None, data=None, headers=None, client=None, **kwargs
    ):
        module = harness.module
        if client is None:
            client = module.httpx.AsyncClient()
        call_kwargs = {}
        call_kwargs["data"] = (
            self.valid_data(module) if data is None else data
        )
        if headers is not None:
            call_kwargs["headers"] = headers
        call_kwargs.update(kwargs)
        if url is None:
            url = self.endpoint(module)
        return asyncio.run(module.cached_read(client, url, **call_kwargs))

    def install_post(self, module, handler):
        calls = []

        async def original(client, url, **kwargs):
            calls.append({"self": client, "url": str(url), "kwargs": kwargs})
            result = handler(client, url, kwargs)
            if isinstance(result, BaseException):
                raise result
            return result

        patcher = mock.patch.object(module, "original_post", new=original)
        patcher.start()
        self.addCleanup(patcher.stop)
        return calls


class AcquisitionBootstrapTest(ScriptTestCase):
    def test_happy_path_writes_plan_observation_and_summary(self):
        harness = self.load()
        module = harness.module

        self.assertEqual(harness.output.stat().st_mode & 0o777, 0o700)
        self.assertEqual(harness.cache.stat().st_mode & 0o777, 0o700)
        self.assertEqual(harness.plan_path.stat().st_mode & 0o777, 0o600)
        self.assertEqual(harness.observation_path.stat().st_mode & 0o777, 0o600)
        self.assertEqual(
            harness.cache, harness.output / "private-anonymous-amc-cache"
        )
        self.assertEqual(module.OUT, harness.output)
        self.assertEqual(module.CACHE, harness.cache)

        self.assertEqual(
            json.loads(harness.plan_path.read_text()), expected_plan()
        )
        observation = json.loads(harness.observation_path.read_text())
        self.assertEqual(
            observation["schema"],
            "wikijump.source_discussion_identity_observation.v1",
        )
        self.assertEqual(observation["client_commit"], "a" * 40)
        self.assertEqual(observation["source_reference"], VALID_URL)
        self.assertEqual(observation["source_site"], "scp-wiki")
        self.assertEqual(observation["source_site_id"], 42)
        self.assertEqual(
            observation["source_document_sha256"],
            hashlib.sha256(SOURCE).hexdigest(),
        )
        self.assertEqual(observation["thread"]["id"], 123)
        self.assertEqual(observation["thread"]["title"], "Thread Title")
        self.assertEqual(observation["thread"]["description"], "Description")
        self.assertEqual(
            observation["thread"]["created_at"], "2026-01-01T00:00:00+00:00"
        )
        self.assertEqual(
            observation["thread"]["created_by"],
            author(User(id=7, name="ThreadOwner", unix_name="thread-owner")),
        )
        self.assertEqual(observation["thread"]["post_count"], 1)
        self.assertEqual(
            observation["posts"],
            [
                {
                    "id": 11,
                    "parent_id": None,
                    "created_at": "2026-01-01T01:00:00+00:00",
                    "created_by": author(
                        User(id=10, name="Alice", unix_name="alice")
                    ),
                    "edited_at": "2026-01-01T02:00:00+00:00",
                    "edited_by": author(
                        User(id=11, name="Bob", unix_name="bob")
                    ),
                    "title": "First",
                    "rendered_html": "<p>alpha</p>",
                }
            ],
        )
        self.assertEqual(len(observation["requests"]), 1)
        request = observation["requests"][0]
        self.assertEqual(request["mode"], "acquired")
        self.assertEqual(request["status"], 200)
        self.assertEqual(
            request["request"],
            {
                "moduleName": "forum/ForumViewThreadPostsModule",
                "t": "123",
                "pageNo": "1",
            },
        )
        self.assertEqual(observation["observed_at"], request["captured_at"])
        self.assertEqual(
            json.loads(harness.stdout),
            {
                "output": str(harness.observation_path),
                "posts": 1,
                "expected_posts": 1,
                "actors": 1,
                "acquired": 1,
                "replayed": 0,
            },
        )

        self.assertEqual(
            harness.record["git_calls"],
            [
                {
                    "command": [
                        "git",
                        "-C",
                        str(harness.repo),
                        "rev-parse",
                        "HEAD",
                    ],
                    "text": True,
                    "kwargs": {},
                },
                {
                    "command": [
                        "git",
                        "-C",
                        str(harness.repo),
                        "status",
                        "--porcelain",
                    ],
                    "text": True,
                    "kwargs": {},
                },
            ],
        )
        self.assertEqual(harness.record["soup_selectors"], ["#header h1"])
        self.assertEqual(
            harness.record["node_get_text"], [(" ", True)]
        )
        self.assertEqual(harness.record["soup_init"]["source"], SOURCE)
        self.assertEqual(harness.record["soup_init"]["parser"], "lxml")
        self.assertEqual(len(harness.record["parse_calls"]), 1)
        self.assertEqual(
            type(harness.record["parse_calls"][0]["page"]).__name__,
            "FakeSoup",
        )
        self.assertEqual(harness.record["ajax_configs"], [{
            "attempt_limit": 1,
            "retry_max_retries": 0,
            "semaphore_limit": 1,
        }])
        self.assertEqual(len(harness.record["client_kwargs"]), 1)
        self.assertEqual(
            harness.record["client_kwargs"][0]["logging_level"], "CRITICAL"
        )
        self.assertEqual(
            harness.record["client_kwargs"][0]["amc_config"].kwargs,
            {
                "attempt_limit": 1,
                "retry_max_retries": 0,
                "semaphore_limit": 1,
            },
        )
        site = harness.record["site_kwargs"][0]
        self.assertEqual(site["id"], 42)
        self.assertEqual(site["title"], "SCP Wiki")
        self.assertEqual(site["unix_name"], "scp-wiki")
        self.assertEqual(site["domain"], "scp-wiki.wikidot.com")
        self.assertIs(site["ssl_supported"], True)
        self.assertIs(
            site["client"], harness.record["clients"][0]
        )
        client = harness.record["clients"][0]
        self.assertTrue(client.entered)
        self.assertTrue(client.exited)
        self.assertIsNone(client.exit_exception)
        self.assertIs(module.httpx.AsyncClient.post, module.cached_read)
        self.assertEqual(
            logging.getLogger("wikidot").level, logging.CRITICAL
        )
        cache_files = sorted(path.name for path in harness.cache.iterdir())
        self.assertEqual(
            len([name for name in cache_files if name.endswith(".json")]), 1
        )
        self.assertEqual(
            len([name for name in cache_files if name.endswith(".body")]), 1
        )
        self.assertIn(".acquisition.lock", cache_files)
        self.assertNotIn(".barrier", " ".join(cache_files))

    def test_private_response_cache_argument_overrides_default(self):
        root = self.make_root()
        custom = root / "custom-cache"
        harness = load_script(root, private_cache=custom)
        self.assertEqual(harness.module.CACHE, custom)
        self.assertEqual(custom.stat().st_mode & 0o777, 0o700)
        self.assertTrue(any(custom.iterdir()))
        self.assertFalse(
            (harness.output / "private-anonymous-amc-cache").exists()
        )

    def test_existing_identical_plan_is_reused(self):
        root = self.make_root()
        output = root / "out"
        output.mkdir()
        plan_path = output / "plan.json"
        plan_path.write_text(json.dumps(expected_plan()))
        harness = load_script(root, output_dir=output)
        self.assertEqual(
            json.loads(plan_path.read_text()), expected_plan()
        )
        self.assertTrue(harness.observation_path.exists())

    def test_existing_mismatched_plan_is_refused(self):
        root = self.make_root()
        output = root / "out"
        output.mkdir()
        plan_path = output / "plan.json"
        mismatched = expected_plan(source_url="https://scp-wiki.wikidot.com/forum/t-999/x")
        plan_path.write_text(json.dumps(mismatched))
        with self.assertRaisesRegex(
            RuntimeError, "Output directory belongs to a different observation"
        ):
            load_script(root, output_dir=output)
        self.assertEqual(json.loads(plan_path.read_text()), mismatched)
        self.assertFalse((output / "observation.json").exists())

    def test_missing_header_falls_back_to_site_name(self):
        harness = self.load(header_present=False)
        self.assertEqual(harness.record["site_kwargs"][0]["title"], "scp-wiki")
        self.assertEqual(harness.record["node_get_text"], [])
        self.assertEqual(harness.record["soup_selectors"], ["#header h1"])

    def test_empty_header_text_is_preserved(self):
        harness = self.load(header_text="")
        self.assertEqual(harness.record["site_kwargs"][0]["title"], "")

    def test_site_identity_accepts_compact_assignment(self):
        source = b"WIKIREQUEST.info.siteId=77"
        harness = self.load(source=source)
        self.assertEqual(harness.record["site_kwargs"][0]["id"], 77)
        observation = json.loads(harness.observation_path.read_text())
        self.assertEqual(observation["source_site_id"], 77)
        self.assertEqual(
            observation["source_document_sha256"],
            hashlib.sha256(source).hexdigest(),
        )

    def test_fetch_count_two_replays_within_single_observation(self):
        harness = self.load(fetch_count=2)
        observation = json.loads(harness.observation_path.read_text())
        self.assertEqual(
            [request["mode"] for request in observation["requests"]],
            ["acquired", "retained"],
        )
        self.assertEqual(harness.stdout.strip(), json.dumps({
            "output": str(harness.observation_path),
            "posts": 1,
            "expected_posts": 1,
            "actors": 1,
            "acquired": 1,
            "replayed": 1,
        }))


class SourceAndCheckoutValidationTest(ScriptTestCase):
    def test_source_url_validation_rejections(self):
        invalid_urls = [
            "http://scp-wiki.wikidot.com/forum/t-123/alpha",
            "https://example.com/forum/t-123/alpha",
            "https://wikidot.com/forum/t-123/alpha",
            "https://scp-wiki.wikidot.com.evil.example/forum/t-123/alpha",
            "https://user@scp-wiki.wikidot.com/forum/t-123/alpha",
            "https://user:pass@scp-wiki.wikidot.com/forum/t-123/alpha",
            "https://scp-wiki.wikidot.com/forum/t-123/alpha?x=1",
            "https://scp-wiki.wikidot.com/forum/t-123/alpha#frag",
            "https:///forum/t-123/alpha",
        ]
        for url in invalid_urls:
            with self.subTest(url=url):
                root = self.make_root()
                trace = {}
                with self.assertRaisesRegex(
                    RuntimeError,
                    "Expected one credential-free HTTPS Wikidot thread reference",
                ):
                    load_script(root, source_url=url, trace=trace)
                self.assertFalse((root / "out" / "plan.json").exists())
                self.assertEqual(trace["record"]["git_calls"], [])

    def test_source_requires_site_identity(self):
        root = self.make_root()
        trace = {}
        with self.assertRaisesRegex(
            RuntimeError, "Retained document has no source site identity"
        ):
            load_script(root, source=b"<html>none</html>", trace=trace)
        self.assertFalse((root / "out" / "plan.json").exists())
        self.assertEqual(trace["record"]["git_calls"], [])

    def test_missing_wikidot_checkout_is_rejected(self):
        root = self.make_root()
        trace = {}
        with self.assertRaisesRegex(
            RuntimeError,
            "Use the repository-pinned local Wikidot client environment",
        ):
            load_script(root, has_fork=False, trace=trace)
        self.assertFalse((root / "out" / "plan.json").exists())
        self.assertEqual(trace["record"]["git_calls"], [])

    def test_dirty_wikidot_checkout_is_rejected(self):
        root = self.make_root()
        trace = {}
        with self.assertRaisesRegex(
            RuntimeError,
            "The Wikidot client checkout is dirty; acquisition refused",
        ):
            load_script(root, git_status=" M source.py\n", trace=trace)
        self.assertFalse((root / "out" / "plan.json").exists())
        calls = trace["record"]["git_calls"]
        self.assertEqual(len(calls), 2)
        self.assertIn("rev-parse", calls[0]["command"])
        self.assertIn("status", calls[1]["command"])

    def test_clean_checkout_commit_is_trimmed(self):
        harness = self.load(git_commit="b" * 40)
        self.assertEqual(
            json.loads(harness.plan_path.read_text())["client_commit"],
            "b" * 40,
        )


class ThreadValidationTest(ScriptTestCase):
    def test_thread_reference_mismatch_and_inventory_limit(self):
        thread = Thread(posts=[Post()], posts_getter=None)
        root = self.make_root()
        with self.assertRaisesRegex(
            RuntimeError,
            "Thread reference mismatch or source inventory exceeds the bounded importer",
        ):
            load_script(
                root,
                source_url="https://scp-wiki.wikidot.com/forum/t-999/alpha",
                thread=thread,
                fetch_posts=False,
            )
        self.assertEqual(thread.posts_reads, 0)
        self.assertFalse((root / "out" / "observation.json").exists())

        thread = Thread(id=123, posts=[Post()], posts_getter=None)
        root = self.make_root()
        with self.assertRaisesRegex(
            RuntimeError,
            "Thread reference mismatch or source inventory exceeds the bounded importer",
        ):
            load_script(
                root,
                source_url="https://scp-wiki.wikidot.com/forum/t-123",
                thread=thread,
                fetch_posts=False,
            )
        self.assertEqual(thread.posts_reads, 0)

        thread = Thread(post_count=1001, posts=[Post()], posts_getter=None)
        root = self.make_root()
        with self.assertRaisesRegex(
            RuntimeError,
            "Thread reference mismatch or source inventory exceeds the bounded importer",
        ):
            load_script(root, thread=thread, fetch_posts=False)
        self.assertEqual(thread.posts_reads, 0)

    def test_post_count_boundary_1000_is_accepted(self):
        posts = [Post(id=1000 + index) for index in range(1000)]
        thread = Thread(post_count=1000, posts=posts)
        harness = self.load(thread=thread, fetch_posts=True)
        observation = json.loads(harness.observation_path.read_text())
        self.assertEqual(len(observation["posts"]), 1000)
        summary = json.loads(harness.stdout)
        self.assertEqual(summary["posts"], 1000)
        self.assertEqual(summary["expected_posts"], 1000)

    def test_existing_observation_is_refused_before_reading_posts(self):
        root = self.make_root()
        output = root / "out"
        output.mkdir()
        observation = output / "observation.json"
        observation.write_text("{}")
        thread = Thread(posts=[Post()], posts_getter=None)
        with self.assertRaisesRegex(
            RuntimeError, "Completed observation already exists; reuse it"
        ):
            load_script(root, output_dir=output, thread=thread, fetch_posts=False)
        self.assertEqual(observation.read_text(), "{}")
        self.assertEqual(thread.posts_reads, 0)

    def test_incomplete_posts_are_refused_and_client_closes(self):
        thread = Thread(post_count=2, posts=[Post()], posts_getter=None)
        root = self.make_root()
        trace = {}
        with self.assertRaisesRegex(
            RuntimeError, "Source discussion acquisition is incomplete"
        ):
            load_script(root, thread=thread, fetch_posts=False, trace=trace)
        self.assertFalse((root / "out" / "observation.json").exists())
        self.assertTrue((root / "out" / "plan.json").exists())
        self.assertEqual(thread.posts_reads, 1)
        client = trace["record"]["clients"][0]
        self.assertTrue(client.exited)
        self.assertIs(client.exit_exception, RuntimeError)

    def test_observation_created_during_fetch_is_not_overwritten(self):
        root = self.make_root()
        output = root / "out"

        def race(_thread):
            output.mkdir(parents=True, exist_ok=True)
            (output / "observation.json").write_text("preserve-me")

        with self.assertRaisesRegex(
            RuntimeError, "Observation already exists; preserve it"
        ):
            load_script(root, output_dir=output, after_fetch=race)
        self.assertEqual(
            (output / "observation.json").read_text(), "preserve-me"
        )

    def test_post_rows_format_edit_metadata_and_unique_actors(self):
        class BannedMember:
            def __init__(self):
                self.id = 10
                self.name = "Alice"
                self.unix_name = "alice"

        first = Post(
            id=1,
            parent_id=None,
            created_at=datetime(2026, 2, 1, 3, 4, 5),
            created_by=BannedMember(),
            edited_at=None,
            edited_by=None,
            title="Plain",
            text="<p>one</p>",
        )
        first_edited_at = None
        second = Post(
            id=2,
            parent_id=1,
            created_at=datetime(
                2026, 2, 1, 5, 0, 0, tzinfo=timezone(timedelta(hours=2))
            ),
            created_by=User(id=10, name="Alice", unix_name="alice"),
            edited_at=datetime(2026, 2, 2, 0, 0, 0),
            edited_by=User(id=20, name="Carol", unix_name="carol"),
            title="Reply",
            text="<p>two</p>",
        )
        thread = Thread(
            created_at=datetime(
                2026, 1, 31, 23, 0, 0, tzinfo=timezone(timedelta(hours=-5))
            ),
            post_count=2,
            posts=[first, second],
        )
        harness = self.load(thread=thread, fetch_posts=True)
        observation = json.loads(harness.observation_path.read_text())
        self.assertEqual(
            observation["thread"]["created_at"], "2026-01-31T23:00:00+00:00"
        )
        self.assertEqual(
            observation["posts"][0],
            {
                "id": 1,
                "parent_id": None,
                "created_at": "2026-02-01T03:04:05+00:00",
                "created_by": {
                    "type": "BannedMember",
                    "id": 10,
                    "name": "Alice",
                    "slug": "alice",
                },
                "edited_at": first_edited_at,
                "edited_by": None,
                "title": "Plain",
                "rendered_html": "<p>one</p>",
            },
        )
        self.assertEqual(
            observation["posts"][1],
            {
                "id": 2,
                "parent_id": 1,
                "created_at": "2026-02-01T05:00:00+00:00",
                "created_by": {
                    "type": "User",
                    "id": 10,
                    "name": "Alice",
                    "slug": "alice",
                },
                "edited_at": "2026-02-02T00:00:00+00:00",
                "edited_by": {
                    "type": "User",
                    "id": 20,
                    "name": "Carol",
                    "slug": "carol",
                },
                "title": "Reply",
                "rendered_html": "<p>two</p>",
            },
        )
        summary = json.loads(harness.stdout)
        self.assertEqual(summary["posts"], 2)
        self.assertEqual(summary["actors"], 1)


class CachedReadTransportTest(ScriptTestCase):
    def test_endpoint_outside_declared_source_is_refused(self):
        harness = self.load_ready()
        module = harness.module
        calls = self.install_post(
            module, lambda *_args: FakeResponse(200, {}, b"never")
        )
        base_host = module.site_host
        invalid_urls = [
            f"http://{base_host}/ajax-module-connector.php",
            "https://other.wikidot.com/ajax-module-connector.php",
            f"https://{base_host}/other.php",
            f"https://{base_host}/ajax-module-connector.php?x=1",
            f"https://{base_host}/ajax-module-connector.php#frag",
            f"https://user@{base_host}/ajax-module-connector.php",
            f"https://user:pass@{base_host}/ajax-module-connector.php",
            f"https://{base_host}:8443/ajax-module-connector.php",
        ]
        for url in invalid_urls:
            with self.subTest(url=url):
                with self.assertRaisesRegex(
                    RuntimeError,
                    "HTTP endpoint outside the declared source read",
                ):
                    self.call_cached_read(harness, url=url)
        self.assertEqual(calls, [])
        self.assertEqual(module.requests, [])
        self.assertFalse(any(harness.cache.iterdir()))

    def test_request_outside_declared_module_is_refused(self):
        harness = self.load_ready()
        module = harness.module
        calls = self.install_post(
            module, lambda *_args: FakeResponse(200, {}, b"never")
        )
        invalid_data = [
            {},
            {"moduleName": "forum/ForumViewThreadModule"},
            {
                "moduleName": "forum/ForumViewThreadPostsModule",
                "t": "123",
                "pageNo": "1",
                "action": "update",
            },
            {
                "moduleName": "forum/ForumViewThreadPostsModule",
                "t": "123",
                "pageNo": "1",
                "event": "edit",
            },
        ]
        for data in invalid_data:
            with self.subTest(data=data):
                with self.assertRaisesRegex(
                    RuntimeError,
                    "AMC request outside the declared read module",
                ):
                    self.call_cached_read(harness, data=data)
        self.assertEqual(calls, [])
        self.assertEqual(module.requests, [])
        self.assertFalse(any(harness.cache.iterdir()))

    def test_authenticated_requests_are_refused(self):
        harness = self.load_ready()
        module = harness.module
        calls = self.install_post(
            module, lambda *_args: FakeResponse(200, {}, b"never")
        )
        cases = [
            {
                "headers": {"Authorization": "Bearer secret"},
            },
            {
                "headers": {"Cookie": "theme=dark; WIKIDOT_SESSION_ID=secret"},
            },
            {
                "client": module.httpx.AsyncClient(
                    headers={"Authorization": "Bearer secret"}
                ),
            },
            {
                "client": module.httpx.AsyncClient(
                    cookies={"WIKIDOT_SESSION_ID": "secret"}
                ),
            },
            {
                "client": module.httpx.AsyncClient(
                    cookies={"wikidot_session_id": "secret"}
                ),
            },
            {
                "auth": ("member", "password"),
            },
        ]
        for case in cases:
            with self.subTest(case=case):
                with self.assertRaisesRegex(
                    RuntimeError, "Authenticated request refused"
                ):
                    self.call_cached_read(harness, **case)
        self.assertEqual(calls, [])
        self.assertEqual(module.requests, [])
        self.assertFalse(any(harness.cache.iterdir()))

    def test_wrong_thread_or_page_parameters_are_refused(self):
        harness = self.load_ready()
        module = harness.module
        calls = self.install_post(
            module, lambda *_args: FakeResponse(200, {}, b"never")
        )
        overrides_list = [
            {"t": str(module.thread.id + 1)},
            {"t": ""},
            {"pageNo": "0"},
            {"pageNo": "01"},
            {"pageNo": "10000"},
            {"pageNo": ""},
            {"pageNo": "page"},
            {"pageNo": "-1"},
        ]
        for overrides in overrides_list:
            with self.subTest(overrides=overrides):
                with self.assertRaisesRegex(
                    RuntimeError,
                    "Read parameters are outside the declared thread",
                ):
                    self.call_cached_read(
                        harness,
                        data=self.valid_data(module, **overrides),
                    )
        self.assertEqual(calls, [])
        self.assertEqual(module.requests, [])
        self.assertFalse(any(harness.cache.iterdir()))

    def test_acquisition_seals_response_and_excludes_sensitive_headers(self):
        harness = self.load_ready()
        module = harness.module
        body = b"<div>posts</div>"
        response = FakeResponse(
            200,
            {
                "Content-Type": "text/html",
                "Set-Cookie": "session=secret",
                "Set-Cookie2": "legacy=secret",
                "Content-Encoding": "gzip",
                "Content-Length": str(len(body)),
                "Transfer-Encoding": "chunked",
                "X-Trace": "trace-id",
            },
            body,
        )
        calls = self.install_post(module, lambda *_args: response)
        result = self.call_cached_read(
            harness,
            headers={"User-Agent": "agent", "Cookie": "theme=dark"},
        )
        self.assertIs(result, response)
        self.assertEqual(len(calls), 1)
        self.assertEqual(
            calls[0]["kwargs"]["data"]["wikidot_token7"], "token"
        )

        json_files = list(harness.cache.glob("*.json"))
        body_files = list(harness.cache.glob("*.body"))
        self.assertEqual(len(json_files), 1)
        self.assertEqual(len(body_files), 1)
        self.assertEqual(len(json_files[0].stem), 64)
        self.assertEqual(json_files[0].stat().st_mode & 0o777, 0o600)
        self.assertEqual(body_files[0].stat().st_mode & 0o777, 0o600)
        self.assertFalse(list(harness.cache.glob("*.barrier")))
        self.assertTrue((harness.cache / ".acquisition.lock").exists())
        self.assertEqual(body_files[0].read_bytes(), body)

        record = json.loads(json_files[0].read_text())
        self.assertEqual(
            record["request"],
            {
                "moduleName": "forum/ForumViewThreadPostsModule",
                "t": "123",
                "pageNo": "1",
            },
        )
        self.assertEqual(record["status"], 200)
        self.assertEqual(
            record["headers"],
            {"content-type": "text/html", "x-trace": "trace-id"},
        )
        self.assertEqual(
            record["body_sha256"], hashlib.sha256(body).hexdigest()
        )
        datetime.fromisoformat(record["finished_at"])
        self.assertEqual(
            module.requests,
            [
                {
                    "request": record["request"],
                    "mode": "acquired",
                    "status": 200,
                    "captured_at": record["finished_at"],
                }
            ],
        )

    def test_retained_response_replays_without_refetch(self):
        harness = self.load_ready()
        module = harness.module
        calls = self.install_post(
            module,
            lambda *_args: FakeResponse(
                201,
                {"Content-Type": "text/plain", "X-Test": "yes"},
                b"payload",
            ),
        )
        first = self.call_cached_read(
            harness, data=self.valid_data(module, wikidot_token7="first")
        )
        self.assertEqual(first.status_code, 201)
        second = self.call_cached_read(
            harness, data=self.valid_data(module, wikidot_token7="second")
        )
        self.assertEqual(len(calls), 1)
        self.assertEqual(second.status_code, 201)
        self.assertEqual(second.content, b"payload")
        self.assertEqual(second.headers.get("x-test"), "yes")
        self.assertEqual(second.request.method, "POST")
        self.assertEqual(str(second.request.url), calls[0]["url"])
        modes = [request["mode"] for request in module.requests]
        self.assertEqual(modes, ["acquired", "retained"])
        self.assertEqual(
            module.requests[0]["captured_at"],
            module.requests[1]["captured_at"],
        )
        self.assertEqual(module.requests[1]["status"], 201)

    def test_replay_detects_body_hash_mismatch(self):
        harness = self.load_ready()
        module = harness.module
        calls = self.install_post(
            module,
            lambda *_args: FakeResponse(200, {}, b"original"),
        )
        self.call_cached_read(harness)
        body_file = next(harness.cache.glob("*.body"))
        body_file.write_bytes(b"tampered")
        with self.assertRaisesRegex(
            RuntimeError, "Retained response hash mismatch"
        ):
            self.call_cached_read(harness)
        self.assertEqual(len(calls), 1)
        self.assertEqual(len(module.requests), 1)

    def test_vary_star_and_304_responses_cannot_replay(self):
        harness = self.load_ready()
        module = harness.module
        responses = [
            FakeResponse(200, {"Vary": "*"}, b"historical"),
            FakeResponse(304, {}, b""),
        ]
        calls = self.install_post(
            module, lambda *_args: responses[len(calls) - 1]
        )
        for page in ("1", "2"):
            data = self.valid_data(module, pageNo=page)
            with self.subTest(page=page):
                self.call_cached_read(harness, data=data)
                with self.assertRaisesRegex(
                    RuntimeError,
                    "Historical-only response cannot be replayed or reacquired",
                ):
                    self.call_cached_read(harness, data=data)
        self.assertEqual(len(calls), 2)
        self.assertEqual(len(module.requests), 2)

    def test_failed_fetch_leaves_barrier_and_forbids_refetch(self):
        harness = self.load_ready()
        module = harness.module
        calls = self.install_post(
            module, lambda *_args: RuntimeError("network down")
        )
        with self.assertRaisesRegex(RuntimeError, "network down"):
            self.call_cached_read(harness)
        self.assertEqual(len(calls), 1)
        self.assertEqual(module.requests, [])
        barrier_files = list(harness.cache.glob("*.barrier"))
        self.assertEqual(len(barrier_files), 1)
        self.assertEqual(barrier_files[0].stat().st_mode & 0o777, 0o600)
        barrier = json.loads(barrier_files[0].read_text())
        self.assertEqual(
            barrier["request"],
            {
                "moduleName": "forum/ForumViewThreadPostsModule",
                "t": "123",
                "pageNo": "1",
            },
        )
        self.assertEqual(barrier["actor"], "anonymous")
        datetime.fromisoformat(barrier["started_at"])
        self.assertFalse(list(harness.cache.glob("*.json")))
        self.assertFalse(list(harness.cache.glob("*.body")))
        with self.assertRaisesRegex(
            RuntimeError, "Unsealed acquisition barrier; no refetch permitted"
        ):
            self.call_cached_read(harness)
        self.assertEqual(len(calls), 1)
        self.assertEqual(module.requests, [])

    def test_session_material_in_response_refuses_sealing(self):
        harness = self.load_ready()
        module = harness.module
        payloads = [
            b"<script>WIKIDOT_SESSION_ID = 'secret'</script>",
            b"<input name='wikidot_token7' value='secret'>",
        ]
        calls = self.install_post(
            module,
            lambda *_args: FakeResponse(
                200, {}, payloads[(len(calls) - 1) % len(payloads)]
            ),
        )
        for page in ("1", "2"):
            with self.subTest(page=page):
                with self.assertRaisesRegex(
                    RuntimeError,
                    "Response includes session material; sealing refused",
                ):
                    self.call_cached_read(
                        harness,
                        data=self.valid_data(module, pageNo=page),
                    )
        self.assertEqual(len(calls), 2)
        self.assertEqual(module.requests, [])
        self.assertEqual(len(list(harness.cache.glob("*.barrier"))), 2)
        self.assertFalse(list(harness.cache.glob("*.json")))
        self.assertFalse(list(harness.cache.glob("*.body")))

    def test_retry_after_seconds_delays_next_request(self):
        harness = self.load_ready()
        module = harness.module
        responses = [
            FakeResponse(429, {"Retry-After": "5"}, b"slow down"),
            FakeResponse(200, {}, b"ok"),
        ]
        calls = self.install_post(
            module, lambda *_args: responses[len(calls) - 1]
        )
        times = iter([1000.0, 1000.0, 1002.0, 1002.0])
        sleep = mock.AsyncMock()
        with mock.patch.object(
            module.time, "time", side_effect=lambda: next(times)
        ), mock.patch.object(module.asyncio, "sleep", new=sleep):
            self.call_cached_read(harness)
            self.assertEqual(module.retry_until, 1005.0)
            self.call_cached_read(
                harness, data=self.valid_data(module, pageNo="2")
            )
        self.assertEqual(len(calls), 2)
        sleep.assert_awaited_once_with(3.0)
        self.assertEqual(
            [request["status"] for request in module.requests], [429, 200]
        )

    def test_http_date_invalid_and_non_retry_status_handling(self):
        harness = self.load_ready()
        module = harness.module
        date_value = "Wed, 21 Oct 2015 07:28:00 GMT"
        date_timestamp = parsedate_to_datetime(date_value).timestamp()
        responses = [
            FakeResponse(503, {"Retry-After": date_value}, b"later"),
            FakeResponse(429, {"Retry-After": "not-a-date"}, b"invalid"),
            FakeResponse(500, {"Retry-After": "5"}, b"ignored"),
        ]
        calls = self.install_post(
            module, lambda *_args: responses[len(calls) - 1]
        )
        with mock.patch.object(module.time, "time", return_value=1000.0):
            self.call_cached_read(harness)
            self.assertEqual(module.retry_until, date_timestamp)
            module.retry_until = 42.0
            self.call_cached_read(
                harness, data=self.valid_data(module, pageNo="2")
            )
            self.assertEqual(module.retry_until, 42.0)
            module.retry_until = 0.0
            self.call_cached_read(
                harness, data=self.valid_data(module, pageNo="3")
            )
            self.assertEqual(module.retry_until, 0.0)
        self.assertEqual(len(calls), 3)

    def test_passed_retry_until_does_not_sleep(self):
        harness = self.load_ready()
        module = harness.module
        self.install_post(
            module, lambda *_args: FakeResponse(200, {}, b"ok")
        )
        module.retry_until = 999.0
        sleep = mock.AsyncMock()
        with mock.patch.object(
            module.time, "time", return_value=1000.0
        ), mock.patch.object(module.asyncio, "sleep", new=sleep):
            self.call_cached_read(harness)
        sleep.assert_not_called()

    def test_cache_key_separates_cookie_and_headers(self):
        harness = self.load_ready()
        module = harness.module
        calls = self.install_post(
            module,
            lambda *_args: FakeResponse(200, {}, b"ok"),
        )
        self.call_cached_read(
            harness,
            headers={"Cookie": "a=1", "User-Agent": "one"},
        )
        self.call_cached_read(
            harness,
            headers={"Cookie": "b=2", "User-Agent": "one"},
        )
        self.call_cached_read(
            harness,
            headers={"Cookie": "a=1", "User-Agent": "two"},
        )
        self.assertEqual(len(calls), 3)
        self.assertEqual(len(list(harness.cache.glob("*.json"))), 3)
        self.assertEqual(len(list(harness.cache.glob("*.body"))), 3)
        self.assertEqual(
            [request["mode"] for request in module.requests],
            ["acquired", "acquired", "acquired"],
        )

    def test_concurrent_calls_fetch_once_and_replay_second(self):
        harness = self.load_ready()
        module = harness.module
        calls = []

        async def original(client, url, **kwargs):
            calls.append((url, kwargs))
            await asyncio.sleep(0)
            return FakeResponse(200, {}, b"shared")

        with mock.patch.object(module, "original_post", new=original):
            async def run_both():
                client = module.httpx.AsyncClient()
                return await asyncio.gather(
                    module.cached_read(
                        client,
                        self.endpoint(module),
                        data=self.valid_data(module, wikidot_token7="one"),
                    ),
                    module.cached_read(
                        module.httpx.AsyncClient(),
                        self.endpoint(module),
                        data=self.valid_data(module, wikidot_token7="two"),
                    ),
                )

            responses = asyncio.run(run_both())
        self.assertEqual(len(calls), 1)
        self.assertEqual([response.content for response in responses], [b"shared", b"shared"])
        self.assertEqual(
            [request["mode"] for request in module.requests],
            ["acquired", "retained"],
        )
        self.assertEqual(len(list(harness.cache.glob("*.body"))), 1)

    def test_explicit_443_port_and_boundary_page_number_are_accepted(self):
        harness = self.load_ready()
        module = harness.module
        calls = self.install_post(
            module,
            lambda *_args: FakeResponse(200, {}, b"ok"),
        )
        self.call_cached_read(
            harness,
            url=self.endpoint(module, port=443),
            data=self.valid_data(module, pageNo="9999"),
        )
        self.assertEqual(len(calls), 1)
        self.assertEqual(module.requests[0]["request"]["pageNo"], "9999")
        self.assertEqual(module.requests[0]["mode"], "acquired")


class DurableWriteTest(ScriptTestCase):
    def test_durable_creates_exclusive_file_and_fsyncs_file_and_directory(self):
        harness = self.load_ready()
        module = harness.module
        target = harness.root / "record.bin"
        module.durable(target, b"payload")
        self.assertEqual(target.read_bytes(), b"payload")
        self.assertEqual(target.stat().st_mode & 0o777, 0o600)

        second = harness.root / "second.bin"
        real_fsync = os.fsync
        with mock.patch.object(
            module.os, "fsync", side_effect=real_fsync
        ) as fsync:
            module.durable(second, b"data")
        self.assertEqual(fsync.call_count, 2)
        self.assertEqual(second.read_bytes(), b"data")

        with self.assertRaises(FileExistsError):
            module.durable(target, b"replacement")
        self.assertEqual(target.read_bytes(), b"payload")


if __name__ == "__main__":
    unittest.main()
