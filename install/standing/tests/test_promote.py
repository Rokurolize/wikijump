from __future__ import annotations

import concurrent.futures
import inspect
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from unittest import mock


sys.path.insert(0, str(Path(__file__).parents[1]))
import promote  # noqa: E402




class BuildToolResolutionTest(unittest.TestCase):
    def test_noninteractive_promotion_tracks_nvm_default_and_preserves_path(self):
        with tempfile.TemporaryDirectory() as root, mock.patch.dict(os.environ):
            nvm = Path(root) / "fake nvm"
            nvm.mkdir()
            (nvm / "nvm.sh").write_text(
                'nvm() { test "$1 $2" = "which default" && cat "$NVM_DIR/default"; }\n'
            )
            tools = Path(root) / "tools"
            tools.mkdir()
            for name in ("bash", "cat"):
                (tools / name).symlink_to("/bin/" + name)
            cargo = Path(root) / "cargo" / "bin" / "cargo"
            cargo.parent.mkdir(parents=True)
            cargo.symlink_to("/bin/true")
            os.environ.update(NVM_DIR=str(nvm), CARGO_HOME=str(cargo.parent.parent))
            for version in ("v1", "v2"):
                node = nvm / version / "bin" / "node"
                node.parent.mkdir(parents=True)
                node.symlink_to("/bin/true")
                (nvm / "default").write_text(str(node))
                os.environ["PATH"] = str(tools)
                promote.resolve_build_tools()
                self.assertEqual(promote.shutil.which("node"), str(node))
                self.assertEqual(promote.shutil.which("cargo"), str(cargo))
                (nvm / "default").unlink()
                promote.resolve_build_tools()
                self.assertEqual(promote.shutil.which("node"), str(node))
            os.environ["PATH"] = str(tools)
            with self.assertRaisesRegex(RuntimeError, "Node.js missing"):
                promote.resolve_build_tools()


class RehearsalReasonTest(unittest.TestCase):
    def test_new_migrations_are_rehearsed_because_they_cannot_be_undone(self) -> None:
        self.assertEqual(
            promote.rehearsal_reason(
                "auto", ["deepwell/migrations/x.sql"], serving_images_change=False
            ),
            "the schema migrations change",
        )

    def test_serving_image_changes_are_rehearsed(self) -> None:
        self.assertEqual(
            promote.rehearsal_reason("auto", [], serving_images_change=True),
            "the serving images change",
        )

    def test_an_undoable_activation_is_not_rehearsed_unless_requested(self) -> None:
        self.assertIsNone(promote.rehearsal_reason("auto", [], serving_images_change=False))
        self.assertEqual(promote.rehearsal_reason("always", [], serving_images_change=False), "requested")

    def test_rehearse_never_skips_rehearsal_even_with_migrations_or_image_changes(self) -> None:
        self.assertIsNone(
            promote.rehearsal_reason("never", ["deepwell/migrations/x.sql"], serving_images_change=True)
        )


class BrowserReferenceTest(unittest.TestCase):
    def reference(self, directory: Path, ledger_bytes: bytes) -> None:
        (directory / "ledger.json").write_bytes(ledger_bytes)
        (directory / "reference.json").write_text(
            json.dumps(
                {
                    "schema": promote.BROWSER_REFERENCE_SCHEMA,
                    "live_completion_policy": "policy.json",
                    "live_reference_ledger": "ledger.json",
                    "source_response_cache_dir": "/cache",
                    "source_response_cache_identity": "cache-v1",
                    "browser_executable": "/usr/bin/google-chrome",
                    "candidate_public_port": 18560,
                }
            ),
            encoding="utf-8",
        )

    def test_the_retained_reference_resolves_relative_to_its_home(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            home = Path(directory)
            self.reference(home, b"{}")
            reference = promote.browser_reference(home)
            self.assertEqual(reference["ledger"], str(home / "ledger.json"))
            self.assertEqual(reference["policy"], str(home / "policy.json"))
            self.assertEqual(reference["candidate_port"], 18560)


class PreviousImageIdentityTest(unittest.TestCase):
    def test_a_missing_image_record_falls_back_to_the_container_image_id(self) -> None:
        image_id = "sha256:" + "a" * 64
        error = subprocess.CalledProcessError(1, ["docker", "image", "inspect", image_id])
        with mock.patch.object(promote.refresh, "image_identity", side_effect=error):
            identity = promote.previous_image_identity({"image_id": image_id}, Path("/runtime"))
        self.assertEqual(
            identity,
            {"reference": image_id, "id": image_id, "repo_digests": [], "labels": {}},
        )

    def test_a_malformed_image_record_is_not_hidden(self) -> None:
        image_id = "sha256:" + "a" * 64
        with mock.patch.object(promote.refresh, "image_identity", side_effect=ValueError("mutable")):
            with self.assertRaisesRegex(ValueError, "mutable"):
                promote.previous_image_identity({"image_id": image_id}, Path("/runtime"))


class FramerailImageCheckTest(unittest.TestCase):
    def test_the_built_framerail_image_must_load_its_server_entry(self) -> None:
        with mock.patch.object(promote, "run_logged") as run_logged:
            promote.check_framerail_image_loads("image-id", Path("import.log"), Path("root"))
        args, log, cwd = run_logged.call_args.args
        self.assertEqual(
            args,
            [
                "docker", "run", "--rm", "--network", "none",
                "--entrypoint", "node", "image-id",
                "--input-type=module", "-e", 'await import("/app/server.ts")',
            ],
        )
        self.assertEqual(log, Path("import.log"))
        self.assertEqual(cwd, Path("root"))

    def test_an_image_that_cannot_load_its_server_entry_fails_the_stage(self) -> None:
        with mock.patch.object(promote, "run_logged", side_effect=RuntimeError("run failed")):
            with self.assertRaisesRegex(RuntimeError, "cannot load /app/server.ts"):
                promote.check_framerail_image_loads("image-id", Path("import.log"), Path("root"))


class FakeStanding:
    """Containers and calls of a standing runtime for `promote.activate`."""

    IDENTITY = {"wikijump_sha": "1" * 40, "wikijump_tree": "2" * 40, "ftml_sha": "3" * 40, "dependency_lock_sha256": "4" * 64}

    def __init__(self, home: Path):
        self.home = home
        (home / ".env").write_text(
            "STANDING_PROJECT_NAME=wikijump-standing\nSTANDING_NETWORK_NAME=net\n"
            "STANDING_DEEPWELL_IMAGE=sha256:" + "a" * 64 + "\n",
            encoding="utf-8",
        )
        self.calls: list[tuple] = []
        self.switched = False
        # Convergence fixtures for test_promote_catchup.py: staleness values
        # are consumed in order (the last one repeats), and the catch-up
        # primitives record into `calls` like every other fake step.
        self.stale_sequence: list[int] = [0]
        self.stale_page_ids: list[int] = []
        self.catch_up_reader_ids: list[int] = []
        self.known_reader_ids: list[int] = []
        self.link_digest_sequence: list[dict[str, str]] = [{}]
        self.recovery_probe_generator = "ftml v1; deepwell-render/v25"
        self.fail_next_delta_ids: list[int] = []
        self.link_digest_sleep = 0.0

    def containers(self, _home=None):
        generation = "new" if self.switched else "old"
        result = {}
        for index, service in enumerate(("deepwell", "framerail", "wws", "caddy")):
            image = ("b" if self.switched and service != "caddy" else "a") + str(index)
            result[service] = {
                "container_id": (generation if service != "caddy" else "old") + service,
                "image_id": "sha256:" + image * 32,
                "name": f"wikijump-standing-{service}-1",
                "running": True,
                "published_ports": [{"host_port": "443"}] if service == "caddy" else [],
            }
        return result

    def image(self, reference, _home=None):
        return {
            "reference": reference, "id": reference, "repo_digests": [],
            "labels": {
                "com.rokurolize.wikijump.sha": self.IDENTITY["wikijump_sha"],
                "com.rokurolize.wikijump.tree": self.IDENTITY["wikijump_tree"],
                "com.rokurolize.wikijump.ftml_sha": self.IDENTITY["ftml_sha"],
            },
        }

    def command(self, *args, cwd=None):
        self.calls.append(("command",) + args)
        if "--force-recreate" in args:
            self.switched = False
        elif "up" in args:
            self.switched = True
        return "config: {}"

    def _staleness(self, *args, **kwargs):
        self.calls.append(("staleness", self.switched, args[1] if len(args) > 1 else None))
        if len(self.stale_sequence) > 1:
            return self.stale_sequence.pop(0)
        return self.stale_sequence[0]

    def _render_delta(self, image, page_ids, log_path=None, **kwargs):
        ids = tuple(page_ids) if page_ids is not None else ()
        self.calls.append(("render-delta", image, ids, kwargs.get("dry_run", False)))
        generator = self.recovery_probe_generator if kwargs.get("dry_run") else "ftml v1; deepwell-render/v26"
        failed_ids: list[int] = []
        if self.fail_next_delta_ids and not kwargs.get("dry_run"):
            failed_ids, self.fail_next_delta_ids = self.fail_next_delta_ids, []
        return {
            "candidates": len(ids),
            "rendered": len(ids) - len(failed_ids),
            "failed": len(failed_ids), "failed_page_ids": failed_ids,
            "failures": [{"page_id": p, "error": "deadline has elapsed"} for p in failed_ids],
            "link_reader_page_ids": list(self.catch_up_reader_ids),
            "compiled_generator": generator,
        }

    def _link_digests(self, *args, **kwargs):
        if self.link_digest_sleep:
            time.sleep(self.link_digest_sleep)
        if len(self.link_digest_sequence) > 1:
            return self.link_digest_sequence.pop(0)
        return self.link_digest_sequence[0]

    def run(self, evidence: Path, render_ahead: dict, proof=None, *, missing_parked=False, gateway=None):
        new_images = {service: "sha256:" + ("b" + str(index)) * 32 for index, service in enumerate(("deepwell", "framerail", "wws"))}
        (evidence / "build").mkdir(parents=True, exist_ok=True)
        (evidence / "build" / "seal.json").write_text("{}", encoding="utf-8")
        patches = [
            mock.patch.object(promote.refresh, "runtime_containers", side_effect=self.containers),
            mock.patch.object(promote.refresh, "image_identity", side_effect=self.image),
            mock.patch.object(promote.refresh, "command", side_effect=self.command),
            mock.patch.object(promote.refresh, "wait_for_health", side_effect=lambda *a: (self.calls.append(("health",)), {s: "healthy" for s in promote.SERVICES})[1]),
            mock.patch.object(promote.refresh, "park_containers", side_effect=lambda previous, home, run_id: (self.calls.append(("park",)), {s: {"parked_name": f"parked-{s}"} for s in promote.SERVICES})[1]),
            mock.patch.object(promote.refresh, "restore_parked_containers", side_effect=(
                subprocess.CalledProcessError(1, ["docker", "inspect", "parked-deepwell"])
                if missing_parked else lambda parked, home: (
                    self.calls.append(("restore-parked",)), setattr(self, "switched", False)
                )[0]
            )),
            mock.patch.object(promote.refresh, "resource_exists", return_value=not missing_parked),
            mock.patch.object(promote, "reload_gateway", side_effect=gateway or (lambda: (self.calls.append(("gateway", self.switched)), {"status": "pass", "attempts": 1, "config_sha256": "5" * 64})[1])),
            mock.patch.object(promote, "saved_page_staleness", side_effect=self._staleness),
            mock.patch.object(promote, "saved_page_stale_ids", side_effect=lambda *a, **k: (self.calls.append(("stale-ids", a[1] if len(a) > 1 else None)), list(self.stale_page_ids))[1], create=True),
            mock.patch.object(promote, "render_delta_pages", side_effect=self._render_delta, create=True),
            mock.patch.object(promote, "restart_standing_deepwell", side_effect=lambda *a, **k: (self.calls.append(("restart-deepwell", self.switched)), {"deepwell": "healthy"})[1], create=True),
            mock.patch.object(promote, "database_clock", side_effect=lambda *a, **k: (self.calls.append(("db-clock",)), "2026-11-02 00:00:00+00")[1], create=True),
            mock.patch.object(promote, "mark_link_readers_stale", side_effect=lambda ids, *a, **k: self.calls.append(("mark-readers", tuple(ids))), create=True),
            mock.patch.object(promote.render_ahead, "link_digests", side_effect=self._link_digests),
            mock.patch.object(promote, "http_canary", side_effect=lambda *a, **k: (self.calls.append(("canary", self.switched)), {"url": "u", "status": "pass", "required_markers": ["scp-9506", "page-content"]})[1]),
            mock.patch.object(promote, "snapshot_saved_page_output", side_effect=lambda path: (self.calls.append(("snapshot",)), path.write_text("rows", encoding="utf-8"), 24573)[2]),
            mock.patch.object(promote, "restore_saved_page_output", side_effect=lambda path, generator, *a, **k: (self.calls.append(("restore-pages", generator, k.get("switch_started_at"))), 24573)[1]),
            mock.patch.object(promote, "browser_parity", side_effect=proof or (lambda *a: {"status": "pass"})),
            mock.patch.object(promote.subprocess, "run", side_effect=lambda args, **k: self.calls.append(("subprocess",) + tuple(args))),
        ]
        for patch in patches:
            patch.start()
        try:
            return promote.activate(
                Path(promote.__file__).parents[2], self.home, Path("/src/refresh.compose.yaml"), self.IDENTITY, evidence,
                promote.Stages(), new_images, render_ahead, {}, 1,
            )
        finally:
            for patch in reversed(patches):
                patch.stop()


GENERATION_CHANGE = {"status": "pass", "expected_compiled_generator": "ftml v1; deepwell-render/v26", "stale_pages_before": 24573, "receipt": {"path": "/r"}}
NO_RENDER = {"status": "not-needed", "expected_compiled_generator": "ftml v1; deepwell-render/v25", "stale_pages_before": 0}


class FinishOverlapTest(unittest.TestCase):
    """The rehearsal and render-ahead overlap decision in `promote.finish`."""

    IMAGES = {"deepwell": "img-deepwell", "framerail": "img-framerail", "wws": "img-wws"}

    def setUp(self) -> None:
        self.directory = tempfile.TemporaryDirectory()
        self.root = Path(self.directory.name)

    def tearDown(self) -> None:
        self.directory.cleanup()

    def finish(self, plan, rehearse_behavior=None, fail_render_ahead=False):
        evidence = self.root / "evidence"
        evidence.mkdir()
        events = []
        ra_started = threading.Event()
        ra_finished = threading.Event()

        def fake_run_logged(cmd, log, cwd, env=None, label=None):
            if "render_ahead.py" in str(cmd[1]):
                events.append("render-ahead-start")
                ra_started.set()
                if fail_render_ahead:
                    raise RuntimeError("render_ahead.py failed; see render-ahead.log")
                output = Path(cmd[cmd.index("--output-dir") + 1])
                output.mkdir()
                (output / "render-ahead-summary.json").write_text(
                    json.dumps(
                        {
                            "status": "pass",
                            "render_image_id": self.IMAGES["deepwell"],
                            "compiled_generator": full_plan["expected_compiled_generator"],
                            "stale_without_valid_ahead": 0,
                        }
                    ),
                    encoding="utf-8",
                )
                events.append("render-ahead-end")
                ra_finished.set()
            return ""

        def fake_rehearse(*args):
            events.append("rehearsal-start")
            if rehearse_behavior is not None:
                rehearse_behavior(ra_started)
            events.append("rehearsal-end")
            return {"status": "pass"}

        args = type("Args", (), {"render_ahead_concurrency": 1, "health_timeout_seconds": 1})()
        full_plan = {
            "expected_compiled_generator": "ftml v1; deepwell-render/v26",
            "stale_pages_before": 100,
            "render_ahead": True,
            "rehearse": True,
            "migration_changes": [],
            "pending_migrations": [],
            **plan,
        }
        patches = [
            mock.patch.object(promote, "run_logged", side_effect=fake_run_logged),
            mock.patch.object(promote, "rehearse", side_effect=fake_rehearse),
            mock.patch.object(
                promote, "apply_live_migrations",
                side_effect=lambda *a, **k: (events.append("live-migration"), {"status": "no-op"})[1],
            ),
            mock.patch.object(promote, "activate", return_value={"catch_up": {}}),
        ]
        result = None
        for patch in patches:
            patch.start()
        try:
            result = promote.finish(
                args, Path(promote.__file__).parents[2], self.root / "home", Path("/override"),
                {"wikijump_sha": "a" * 40}, evidence, promote.Stages(), full_plan, {},
                {"images": dict(self.IMAGES)}, {"database": "v"}, {"preserve_resources": False},
            )
        except BaseException as error:
            result = error
        finally:
            for patch in reversed(patches):
                patch.stop()
        return result, events, ra_finished

    def test_render_ahead_overlaps_the_rehearsal_when_no_migration_is_pending(self) -> None:
        def rehearsal_must_see_render_ahead_running(ra_started):
            if not ra_started.wait(timeout=5):
                raise RuntimeError("render-ahead did not start while the rehearsal was running")
            time.sleep(0.02)

        result, events, _ = self.finish({}, rehearse_behavior=rehearsal_must_see_render_ahead_running)
        self.assertEqual(result, 0)
        self.assertLess(
            events.index("render-ahead-start"), events.index("rehearsal-end"),
            "render-ahead is already running before the rehearsal completes",
        )

    def test_a_pending_migration_serializes_render_ahead_after_the_rehearsal(self) -> None:
        result, events, _ = self.finish({"pending_migrations": ["20261202000000_x.sql"]})
        self.assertEqual(result, 0)
        self.assertLess(events.index("rehearsal-end"), events.index("render-ahead-start"))

    def test_a_changed_migration_serializes_render_ahead_after_the_rehearsal(self) -> None:
        result, events, _ = self.finish({"migration_changes": ["deepwell/migrations/20261202000000_x.sql"]})
        self.assertEqual(result, 0)
        self.assertLess(events.index("rehearsal-end"), events.index("render-ahead-start"))

    def test_a_failed_rehearsal_still_waits_for_render_ahead_before_raising(self) -> None:
        def fail_the_rehearsal(ra_started):
            ra_started.wait(timeout=5)
            time.sleep(0.02)
            raise RuntimeError("rehearsal parity differs")

        result, events, ra_finished = self.finish({}, rehearse_behavior=fail_the_rehearsal)
        self.assertIsInstance(result, RuntimeError)
        self.assertIn("rehearsal parity differs", str(result))
        self.assertTrue(ra_finished.is_set(), "the render-ahead future is joined before the error propagates")

    def test_an_overlapped_render_ahead_failure_fails_the_promotion(self) -> None:
        result, events, _ = self.finish({}, fail_render_ahead=True)
        self.assertIsInstance(result, RuntimeError)
        self.assertIn("render_ahead.py failed", str(result))
        self.assertIn("rehearsal-end", events, "the rehearsal still runs to completion alongside")

    def test_default_render_ahead_shards_and_flag_validation(self) -> None:
        with mock.patch.dict(os.environ, {}, clear=False):
            os.environ.pop("DEEPWELL_RENDER_AHEAD_SHARDS", None)
            self.assertEqual(promote.default_render_ahead_shards(), 2)
        with mock.patch.dict(os.environ, {"DEEPWELL_RENDER_AHEAD_SHARDS": "1"}, clear=False):
            self.assertEqual(promote.default_render_ahead_shards(), 1)
        with mock.patch.dict(os.environ, {"DEEPWELL_RENDER_AHEAD_SHARDS": "3"}, clear=False):
            self.assertEqual(promote.default_render_ahead_shards(), 3)
        with mock.patch.dict(os.environ, {"DEEPWELL_RENDER_AHEAD_SHARDS": "0"}, clear=False):
            with self.assertRaises(ValueError):
                promote.default_render_ahead_shards()

    def test_finish_passes_render_ahead_shards_flag(self) -> None:
        evidence = self.root / "evidence-shards"
        evidence.mkdir()
        captured = []

        def fake_run_logged(cmd, _log, _cwd, env=None, label=None):
            if "render_ahead.py" in str(cmd[1]):
                captured.append(list(cmd))
                output = Path(cmd[cmd.index("--output-dir") + 1])
                output.mkdir()
                (output / "render-ahead-summary.json").write_text(
                    json.dumps(
                        {
                            "status": "pass",
                            "render_image_id": self.IMAGES["deepwell"],
                            "compiled_generator": "ftml v1; deepwell-render/v26",
                            "stale_without_valid_ahead": 0,
                        }
                    ),
                    encoding="utf-8",
                )
            return ""

        args = type("Args", (), {"render_ahead_concurrency": 12, "render_ahead_shards": 2, "health_timeout_seconds": 1})()
        full_plan = {
            "expected_compiled_generator": "ftml v1; deepwell-render/v26",
            "stale_pages_before": 100,
            "render_ahead": True,
            "rehearse": False,
            "migration_changes": [],
            "pending_migrations": [],
        }
        with (
            mock.patch.object(promote, "run_logged", side_effect=fake_run_logged),
            mock.patch.object(promote, "apply_live_migrations", return_value={"status": "no-op"}),
            mock.patch.object(promote, "activate", return_value={"catch_up": {}}),
        ):
            rc = promote.finish(
                args, Path(promote.__file__).parents[2], self.root / "home", Path("/override"),
                {"wikijump_sha": "a" * 40}, evidence, promote.Stages(), full_plan, {},
                {"images": dict(self.IMAGES)}, {"database": "v"}, {"preserve_resources": False},
            )
        self.assertEqual(rc, 0)
        self.assertEqual(len(captured), 1)
        idx = captured[0].index("--shards")
        self.assertEqual(captured[0][idx + 1], "2")
        default_evidence = self.root / "evidence-shards-default"
        default_evidence.mkdir()
        default_args = type("Args", (), {"render_ahead_concurrency": 12, "render_ahead_shards": None, "health_timeout_seconds": 1})()
        captured.clear()
        with (
            mock.patch.dict(os.environ, {}, clear=False),
            mock.patch.object(promote, "run_logged", side_effect=fake_run_logged),
            mock.patch.object(promote, "apply_live_migrations", return_value={"status": "no-op"}),
            mock.patch.object(promote, "activate", return_value={"catch_up": {}}),
        ):
            os.environ.pop("DEEPWELL_RENDER_AHEAD_SHARDS", None)
            rc = promote.finish(
                default_args, Path(promote.__file__).parents[2], self.root / "home", Path("/override"),
                {"wikijump_sha": "a" * 40}, default_evidence, promote.Stages(), full_plan, {},
                {"images": dict(self.IMAGES)}, {"database": "v"}, {"preserve_resources": False},
            )
            self.assertEqual(rc, 0)
            self.assertEqual(len(captured), 1)
            default_idx = captured[0].index("--shards")
            self.assertEqual(captured[0][default_idx + 1], "2")
        bad_args = type("Args", (), {"render_ahead_concurrency": 12, "render_ahead_shards": 0, "health_timeout_seconds": 1})()
        with self.assertRaises(ValueError):
            promote.finish(
                bad_args, Path(promote.__file__).parents[2], self.root / "home", Path("/override"),
                {"wikijump_sha": "a" * 40}, evidence, promote.Stages(), full_plan, {},
                {"images": dict(self.IMAGES)}, {"database": "v"}, {"preserve_resources": False},
            )


class ActivationTest(unittest.TestCase):
    def setUp(self) -> None:
        self.directory = tempfile.TemporaryDirectory()
        self.root = Path(self.directory.name)
        (self.root / "home").mkdir()
        self.standing = FakeStanding(self.root / "home")

    def tearDown(self) -> None:
        self.directory.cleanup()

    def test_a_passing_activation_removes_the_parked_containers(self) -> None:
        self.standing.run(self.root / "evidence", NO_RENDER)
        activation = json.loads((self.root / "evidence" / "activation.json").read_text(encoding="utf-8"))
        self.assertIn("timings", activation)
        self.assertIn("health", activation)
        self.assertIn("gateway", activation)
        self.assertIn("catch_up", activation)
        removed = [call for call in self.standing.calls if call[:3] == ("subprocess", "docker", "rm")]
        self.assertEqual([call[-1] for call in removed], [f"parked-{s}" for s in promote.SERVICES])
        self.assertNotIn(("snapshot",), self.standing.calls, "no generator change, nothing to keep")
        env = (self.standing.home / ".env").read_text(encoding="utf-8")
        self.assertIn("STANDING_WIKIJUMP_SHA=" + "1" * 40, env)

    def test_the_gateway_reloads_from_the_new_deepwell_before_the_standing_proof(self) -> None:
        order = []
        result = self.standing.run(
            self.root / "evidence", NO_RENDER,
            lambda *a: (order.extend(call[0] for call in self.standing.calls), {"status": "pass"})[1],
        )
        self.assertEqual(result["gateway"]["status"], "pass")
        self.assertIn(("gateway", True), self.standing.calls, "the gateway reloads after the new build starts")
        self.assertLess(order.index("health"), order.index("gateway"))
        self.assertIn("gateway", order, "the reload precedes the standing proof")

    def test_a_failed_gateway_reload_restores_the_old_runtime_and_reloads_it(self) -> None:
        attempts = []

        def reload(standing=self.standing):
            standing.calls.append(("gateway", standing.switched))
            attempts.append(standing.switched)
            if len(attempts) == 1:
                raise RuntimeError("standing Caddy did not load the Caddyfile Deepwell renders")
            return {"status": "pass", "attempts": 1, "config_sha256": "6" * 64}

        proof = mock.Mock(return_value={"status": "pass"})
        with self.assertRaisesRegex(RuntimeError, "activation failed .*did not load.*'status': 'pass'"):
            self.standing.run(self.root / "evidence", NO_RENDER, proof, gateway=reload)
        proof.assert_not_called()
        self.assertEqual(
            [call for call in self.standing.calls if call[0] == "gateway"],
            [("gateway", True), ("gateway", False)],
            "rollback reloads the gateway from the restored Deepwell",
        )

    def test_a_failed_standing_proof_restores_the_old_runtime_and_its_saved_pages(self) -> None:
        def failing_proof(*args):
            raise RuntimeError("parity differs")

        with self.assertRaisesRegex(RuntimeError, "activation failed .*parity differs.*'status': 'pass'"):
            self.standing.run(self.root / "evidence", GENERATION_CHANGE, failing_proof)
        names = [call[0] for call in self.standing.calls]
        self.assertLess(names.index("snapshot"), names.index("park"), "the snapshot precedes the switch")
        self.assertLess(names.index("restore-pages"), names.index("restore-parked"), "pages are put back before the old build starts")
        self.assertIn(("restore-pages", GENERATION_CHANGE["expected_compiled_generator"], "2026-11-02 00:00:00+00"), self.standing.calls)
        new_containers_removed = [call for call in self.standing.calls if call[:4] == ("subprocess", "docker", "rm", "--force")]
        self.assertEqual(len(new_containers_removed), 3)
        env = (self.standing.home / ".env").read_text(encoding="utf-8")
        self.assertIn("STANDING_DEEPWELL_IMAGE=sha256:" + "a0" * 32, env)
        self.assertNotIn("STANDING_WIKIJUMP_SHA=" + "1" * 40, env)

    def test_missing_parked_containers_rebuild_previous_images_after_failed_browser_proof(self) -> None:
        def failing_proof(*args):
            raise RuntimeError("Page.captureScreenshot failed")

        with self.assertRaisesRegex(
            RuntimeError, "activation failed .*captureScreenshot.*'status': 'pass'"
        ) as error:
            self.standing.run(
                self.root / "evidence", GENERATION_CHANGE, failing_proof,
                missing_parked=True,
            )
        self.assertIn("recreated-from-pinned-images", str(error.exception))
        self.assertFalse(self.standing.switched)
        commands = [call for call in self.standing.calls if call[0] == "command"]
        recovered = [call for call in commands if "--force-recreate" in call]
        self.assertEqual(len(recovered), 1)
        self.assertIn("--no-build", recovered[0])
        self.assertIn("--no-deps", recovered[0])
        self.assertNotIn("--volumes", recovered[0])
        self.assertNotIn("database", recovered[0])
        self.assertNotIn("caddy", recovered[0])
        self.assertIn(("restore-pages", GENERATION_CHANGE["expected_compiled_generator"], "2026-11-02 00:00:00+00"), self.standing.calls)
        env = (self.standing.home / ".env").read_text(encoding="utf-8")
        self.assertIn("STANDING_DEEPWELL_IMAGE=sha256:" + "a0" * 32, env)
        self.assertNotIn("STANDING_WIKIJUMP_SHA=" + "1" * 40, env)

    def test_a_standing_change_before_the_switch_touches_nothing(self) -> None:
        original = self.standing.containers

        calls = [0]

        def drifting(_home=None):
            calls[0] += 1
            value = original()
            if calls[0] > 1:
                value["deepwell"]["container_id"] = "someone-else"
            return value

        self.standing.containers = drifting
        with self.assertRaisesRegex(RuntimeError, "standing changed"):
            self.standing.run(self.root / "evidence", NO_RENDER)
        self.assertNotIn(("park",), self.standing.calls)
        self.assertFalse(any(call[0] == "subprocess" for call in self.standing.calls))


class PromotionCheckoutTest(unittest.TestCase):
    def git(self, *args, cwd):
        return subprocess.run(["git", *args], cwd=cwd, check=True, text=True, capture_output=True).stdout.strip()

    def setUp(self) -> None:
        self.directory = tempfile.TemporaryDirectory()
        root = Path(self.directory.name)
        self.origin = root / "origin.git"
        self.repository = root / "repository"
        self.checkout = root / "state" / "promotion-checkout"
        self.git("init", "--quiet", "--bare", "--initial-branch=develop", str(self.origin), cwd=root)
        self.git("clone", "--quiet", str(self.origin), str(self.repository), cwd=root)
        for key, value in (("user.email", "test@example.invalid"), ("user.name", "Test")):
            self.git("config", key, value, cwd=self.repository)
        self.commit("first")

    def tearDown(self) -> None:
        self.directory.cleanup()

    def commit(self, text: str) -> str:
        (self.repository / "file.txt").write_text(text, encoding="utf-8")
        self.git("add", "file.txt", cwd=self.repository)
        self.git("commit", "--quiet", "-m", text, cwd=self.repository)
        self.git("push", "--quiet", "origin", "HEAD:develop", cwd=self.repository)
        return self.git("rev-parse", "HEAD", cwd=self.repository)

    def assert_removed(self, checkout: Path) -> None:
        self.assertFalse(checkout.parent.exists())
        entries = self.git("worktree", "list", "--porcelain", cwd=self.repository)
        self.assertNotIn(str(checkout), entries)

    def test_promotion_uses_detached_source_even_when_original_advances(self) -> None:
        target = self.git("rev-parse", "HEAD", cwd=self.repository)
        root = Path(self.directory.name)
        args = mock.Mock(source_root=self.repository, runtime_home=root, evidence_dir=root / "evidence")

        def promote_candidate(options, checkout, home, override, identity, evidence, stages):
            self.assertEqual(override, checkout / "install/standing/refresh.compose.yaml")
            self.assertEqual(identity["wikijump_sha"], target)
            self.assertEqual(self.git("rev-parse", "--abbrev-ref", "HEAD", cwd=checkout), "HEAD")
            self.assertNotEqual(self.commit("second"), target)
            self.assertEqual(self.git("rev-parse", "HEAD", cwd=checkout), target)
            self.assertEqual((checkout / "file.txt").read_text(), "first")
            (checkout / "generated").touch()
            return 0

        with (
            mock.patch.object(promote, "parse_args", return_value=args),
            mock.patch.object(promote, "run_from_source_root"),
            mock.patch.object(promote.refresh, "repository_identity", return_value={"wikijump_sha": target}) as identify,
            mock.patch.object(promote.refresh, "read_environment", return_value={"STANDING_WIKIJUMP_SHA": "0" * 40}),
            mock.patch.object(promote.refresh, "require_standing_applications_running"),
            mock.patch.object(promote, "promote", side_effect=promote_candidate) as candidate,
        ):
            self.assertEqual(promote.main(), 0)
        checkout = candidate.call_args.args[1]
        identify.assert_called_once_with(checkout)
        self.assert_removed(checkout)

    def test_failure_removes_dirty_worktree_pinned_to_earlier_commit(self) -> None:
        target = self.git("rev-parse", "HEAD", cwd=self.repository)
        self.commit("second")
        with self.assertRaisesRegex(RuntimeError, "build failed"):
            with promote.pinned_source(self.repository, target) as checkout:
                self.assertEqual(self.git("rev-parse", "HEAD", cwd=checkout), target)
                (checkout / "file.txt").write_text("dirty")
                raise RuntimeError("build failed")
        self.assert_removed(checkout)

    def test_the_checkout_is_created_once_and_follows_origin_develop(self) -> None:
        promote.prepare_promotion_checkout(self.repository, self.checkout)
        first = self.git("rev-parse", "HEAD", cwd=self.checkout)
        second = self.commit("second")
        promote.prepare_promotion_checkout(self.repository, self.checkout)
        self.assertNotEqual(first, second)
        self.assertEqual(self.git("rev-parse", "HEAD", cwd=self.checkout), second)

    def test_a_changed_checkout_is_refused_not_reset(self) -> None:
        promote.prepare_promotion_checkout(self.repository, self.checkout)
        (self.checkout / "file.txt").write_text("local edit", encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "has local changes"):
            promote.prepare_promotion_checkout(self.repository, self.checkout)
        self.assertEqual((self.checkout / "file.txt").read_text(encoding="utf-8"), "local edit")

    def test_a_foreign_directory_is_refused(self) -> None:
        self.checkout.mkdir(parents=True)
        self.git("init", "--quiet", str(self.checkout), cwd=self.checkout.parent)
        with self.assertRaisesRegex(ValueError, "is not a worktree of"):
            promote.prepare_promotion_checkout(self.repository, self.checkout)

    def test_the_command_runs_from_the_promoted_source(self) -> None:
        own_root = Path(promote.__file__).resolve().parents[2]
        with mock.patch.object(promote.os, "execv") as execv:
            promote.run_from_source_root(own_root)
            execv.assert_not_called()
            with mock.patch.object(promote.sys, "argv", ["promote.py", "--rehearse", "always"]):
                promote.run_from_source_root(self.repository)
        executable, argv = execv.call_args.args
        self.assertEqual(argv[1], str(self.repository / "install" / "standing" / "promote.py"))
        self.assertEqual(argv[2:], ["--source-root", str(self.repository), "--rehearse", "always"])

    def test_run_from_source_root_reexecs_same_path_when_forced(self) -> None:
        own_root = Path(promote.__file__).resolve().parents[2]
        with mock.patch.object(promote.os, "execv") as execv:
            with mock.patch.object(promote.sys, "argv", ["promote.py", "--rehearse", "auto"]):
                promote.run_from_source_root(own_root, force_reexec=True)
            executable, argv = execv.call_args.args
            self.assertEqual(argv[1], str(own_root / "install" / "standing" / "promote.py"))
            self.assertEqual(argv[2:], ["--source-root", str(own_root), "--rehearse", "auto"])

            execv.reset_mock()
            with mock.patch.object(promote.sys, "argv", ["promote.py", f"--source-root={own_root}"]):
                promote.run_from_source_root(own_root, force_reexec=True)
            executable, argv = execv.call_args.args
            self.assertEqual(argv[2:], [f"--source-root={own_root}"])

    def test_main_forces_reexec_after_preparing_promotion_checkout(self) -> None:
        class StopMain(Exception):
            pass

        with (
            mock.patch.object(
                promote,
                "parse_args",
                return_value=type("Args", (), {"source_root": None})(),
            ),
            mock.patch.object(
                promote, "prepare_promotion_checkout", return_value=self.checkout
            ),
            mock.patch.object(
                promote, "run_from_source_root", side_effect=StopMain()
            ) as reexec,
        ):
            with self.assertRaises(StopMain):
                promote.main()
        reexec.assert_called_once_with(self.checkout, force_reexec=True)

        with (
            mock.patch.object(
                promote,
                "parse_args",
                return_value=type("Args", (), {"source_root": self.repository})(),
            ),
            mock.patch.object(
                promote, "run_from_source_root", side_effect=StopMain()
            ) as reexec,
        ):
            with self.assertRaises(StopMain):
                promote.main()
        reexec.assert_called_once_with(self.repository.resolve())


class SavedPageStalenessTest(unittest.TestCase):
    def query(self, *args):
        with mock.patch.object(promote, "run", return_value="0") as run:
            promote.saved_page_staleness("db", "ftml v1; deepwell-render/v2", *args)
        return run.call_args.args[-1]

    def test_the_whole_site_is_counted_by_default(self) -> None:
        sql = self.query()
        self.assertIn("compiled_generator <> 'ftml v1; deepwell-render/v2'", sql)
        self.assertNotIn("p.slug IN", sql)

    def test_a_rehearsal_after_a_generator_change_counts_only_its_own_pages(self) -> None:
        sql = self.query(["scp-9506", "theme:it's"])
        self.assertIn("slug = 'scp-wiki'", sql)
        self.assertIn("p.slug IN ('scp-9506', 'theme:it''s')", sql)

    def test_saved_page_queries_use_ipv6_loopback_inside_the_database_container(self) -> None:
        with mock.patch.object(promote, "run", return_value="0") as run:
            promote.saved_page_staleness("db", "generator")
        command = " ".join(run.call_args.args)
        self.assertIn("psql -h ::1", command)
        self.assertNotIn("psql -h 127.0.0.1", command)

    def test_the_multiline_psql_helper_uses_ipv6_loopback(self) -> None:
        self.assertIn("psql -q -h ::1", inspect.getsource(promote.psql))
        self.assertNotIn("psql -q -h 127.0.0.1", inspect.getsource(promote.psql))


class RehearsalObjectStoreTest(unittest.TestCase):
    def run_overlay(self, keys, output="copied=2\nmissing=1"):
        def responses(*args, **kwargs):
            if "sh" in args and "-c" in args:
                return output
            return "/mnt/x"
        with mock.patch.object(promote, "text_block_object_keys", return_value=keys), \
                mock.patch.object(promote, "run", side_effect=responses) as run:
            result = promote.overlay_standing_files("wjrehearsal-files", "wjrehearsal-files-upper")
        return result, [call.args for call in run.call_args_list]

    def test_only_referenced_text_block_objects_are_copied_from_the_read_only_lower_layer(self) -> None:
        keys = ["text-blocks/1/html/61760789-582b-49bc-9220-60582007ece3", "3000021705_html_1"]
        result, calls = self.run_overlay(keys)
        copy = next(args for args in calls if "sh" in args and "-c" in args)
        self.assertIn("wikijump-standing-files-data:/lower:ro", copy)
        self.assertIn("wjrehearsal-files-upper:/upper", copy)
        self.assertTrue(any(value.endswith(":/keys:ro") for value in copy))
        self.assertIn(promote.TEXT_BLOCK_COPY_SCRIPT, copy)
        self.assertEqual(result["copy_mode"], "referenced")
        self.assertEqual(result["copied"], 2)
        self.assertEqual(result["missing"], 1)
        for args in calls:
            for value in args:
                if isinstance(value, str) and value.startswith("wikijump-standing-files-data:"):
                    self.assertTrue(value.endswith(":ro"), args)

    def test_a_missing_referenced_object_is_recorded_and_left_to_the_rehearsal_consistency_check(self) -> None:
        result, _ = self.run_overlay(["3000021705_html_1"], "copied=0\nmissing=1")
        self.assertEqual(result["copied"], 0)
        self.assertEqual(result["missing"], 1)

    def test_an_unexpected_object_key_shape_falls_back_to_the_whole_bucket(self) -> None:
        result, calls = self.run_overlay(["../outside"])
        copy = next(args for args in calls if "cp" in args)
        self.assertEqual(copy[-3:], ("-a", "/lower/deepwell-text-blocks", "/upper/data/"))
        self.assertEqual(result["copy_mode"], "whole-bucket-fallback")
        self.assertEqual(result["invalid_key_count"], 1)

    def missing(self, stored: list[str], named: str, current: str | None = None) -> list[str]:
        if current is None:
            current = named
        with tempfile.TemporaryDirectory() as root:
            for key in stored:
                path = Path(root, "deepwell-text-blocks", key)
                path.mkdir(parents=True)
                (path / "xl.meta").write_bytes(b"")

            real_run = subprocess.run

            def local_exec(command, **kwargs):
                script = command[-1].replace("/data/", f"{root}/")
                return real_run(["sh", "-c", script], **kwargs)

            def keys_for(container, _script):
                return named if container == "rehearsal-database-1" else current

            with mock.patch.object(promote, "psql", side_effect=keys_for) as psql, \
                    mock.patch.object(promote.subprocess, "run", side_effect=local_exec) as run:
                result = promote.missing_text_blocks("rehearsal-database-1", "rehearsal-files-1")
        self.assertEqual(psql.call_args_list[0].args[0], "rehearsal-database-1")
        self.assertEqual(psql.call_args_list[1].args[0], promote.STANDING_DATABASE)
        if run.call_args is not None:
            self.assertEqual(run.call_args.args[0][:4], ["docker", "exec", "-i", "rehearsal-files-1"])
        return result

    def test_every_named_text_block_present_is_not_missing(self) -> None:
        keys = ["3000000005_code_1", "text-blocks/3000000693/code/3693aa64"]
        self.assertEqual(self.missing(keys, "\n".join(keys) + "\n"), [])

    def test_text_blocks_superseded_on_standing_are_not_required(self) -> None:
        named = "3000000005_code_1\ntext-blocks/3000000693/code/old-uuid\n"
        current = "3000000005_code_1\ntext-blocks/3000000693/code/new-uuid\n"
        self.assertEqual(
            self.missing(["3000000005_code_1", "text-blocks/3000000693/code/new-uuid"], named, current),
            [],
        )

    def test_a_current_text_block_deleted_after_the_clone_is_reported(self) -> None:
        named = "3000000005_code_1\ntext-blocks/3000000693/code/old-uuid\n"
        self.assertEqual(
            self.missing(["3000000005_code_1"], named),
            ["text-blocks/3000000693/code/old-uuid"],
        )

    def test_the_rehearsal_checks_its_text_blocks_before_parity(self) -> None:
        source = inspect.getsource(promote.rehearse)
        self.assertLess(
            source.index('missing_text_blocks(f"{project}-database-1", f"{project}-files-1")'),
            source.index("browser_parity("),
        )
        self.assertIn("the rehearsal object store lacks", source)


class GatewayReloadTest(unittest.TestCase):
    def test_the_cron_command_runs_as_the_cron_user_in_standing_caddy(self) -> None:
        with mock.patch.object(promote, "run", return_value=f"{'7' * 64} {'7' * 64}") as run:
            result = promote.reload_gateway()
        self.assertEqual(result, {"status": "pass", "attempts": 1, "config_sha256": "7" * 64})
        args = run.call_args.args
        self.assertEqual(args[:5], ("docker", "exec", "--user", "daemon", "wikijump-standing-caddy-1"))
        self.assertIn("/usr/local/bin/wikijump-update-caddyfile", args[-1])

    def test_a_loaded_config_that_differs_from_deepwell_fails(self) -> None:
        with mock.patch.object(promote, "run", return_value=f"{'7' * 64} {'8' * 64}"):
            with self.assertRaisesRegex(RuntimeError, "did not load the Caddyfile Deepwell renders"):
                promote.reload_gateway()

    def test_a_reload_that_keeps_failing_names_the_error(self) -> None:
        failure = subprocess.CalledProcessError(1, ["docker"], stderr="curl: (7) Failed to connect to deepwell\n")
        with mock.patch.object(promote, "run", side_effect=failure) as run, mock.patch.object(promote.time, "sleep"):
            with self.assertRaisesRegex(RuntimeError, "gateway reload failed: curl: \\(7\\)"):
                promote.reload_gateway(attempts=3)
        self.assertEqual(run.call_count, 3)

    def test_a_reload_succeeds_once_deepwell_answers(self) -> None:
        failure = subprocess.CalledProcessError(1, ["docker"], stderr="curl: (7)\n")
        with mock.patch.object(promote, "run", side_effect=[failure, f"{'9' * 64} {'9' * 64}"]), mock.patch.object(promote.time, "sleep"):
            self.assertEqual(promote.reload_gateway()["attempts"], 2)


class ActivationSafetyTest(unittest.TestCase):
    def test_the_cli_has_no_volume_removal_spelling(self) -> None:
        script = Path(promote.__file__)
        for forbidden in ("-v", "--volumes", "--remove-volumes"):
            with self.subTest(forbidden=forbidden):
                result = subprocess.run(
                    (sys.executable, str(script), forbidden), text=True, capture_output=True
                )
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("unrecognized arguments", result.stderr)

    def test_activation_starts_built_images_without_building_or_touching_volumes(self) -> None:
        source = inspect.getsource(promote.activate)
        self.assertIn('"up", "--detach", "--no-deps", "--no-build", *SERVICES', source)
        self.assertNotIn("docker\", \"build", source)
        self.assertNotIn('"down"', source)
        self.assertNotIn("--volumes", source)

    def test_activation_requires_fresh_saved_pages_before_the_canary(self) -> None:
        # The freshness check moved into converge_saved_pages (bounded
        # catch-up loop); activation must still converge before the canary
        # and keep the historical stale failure.
        source = inspect.getsource(promote.activate)
        self.assertLess(
            source.index("converge_saved_pages("),
            source.index("http_canary(refresh.CANARY_URL)"),
        )
        self.assertIn(
            "standing serves {stale} stale saved pages",
            inspect.getsource(promote.converge_saved_pages),
        )

    def test_rehearsal_teardown_only_names_rehearsal_resources(self) -> None:
        source = inspect.getsource(promote.rehearse)
        self.assertIn('project = f"wjcand-rehearsal-{target[:12]}"', source)
        self.assertIn('"down", "--volumes"', source)
        self.assertNotIn("wikijump-standing", source)

    def test_rehearsal_render_and_activation_persist_timing_evidence(self) -> None:
        rehearsal = inspect.getsource(promote.rehearse)
        self.assertIn('rehearsal-render.json', rehearsal)
        render = inspect.getsource(promote.rerender_rehearsal_pages)
        for key in ("mark_stale_seconds", "render_seconds", "docker_restart_seconds", "health_wait_seconds"):
            self.assertIn(key, render)
        activation = inspect.getsource(promote.activate)
        self.assertIn('activation.json', activation)


class CloneRequirementClassificationTest(unittest.TestCase):
    def test_a_pure_framerail_change_is_smoke_eligible(self) -> None:
        result = promote.classify_clone_requirement(["framerail/src/routes/+page.svelte", "install/prod/framerail/Dockerfile"])
        self.assertEqual(result["mode"], "smoke")
        self.assertEqual(result["class"], "framerail-only-no-data-plane")

    def test_migrations_deepwell_harness_and_unknown_paths_fail_closed(self) -> None:
        cases = [
            (["deepwell/migrations/20270101000000_x.sql"], "migration-bearing"),
            (["deepwell/src/services/page/service.rs"], "deepwell-data-plane"),
            (["install/standing/promote.py"], "promotion-harness"),
            (["wws/src/main.rs"], "unclassified-fail-closed"),
            (["docs/example.md"], "unclassified-fail-closed"),
        ]
        for paths, expected in cases:
            with self.subTest(expected=expected):
                result = promote.classify_clone_requirement(paths)
                self.assertEqual(result["mode"], "full-clone")
                self.assertEqual(result["class"], expected)

    def test_a_mixed_framerail_and_unknown_change_fails_closed(self) -> None:
        result = promote.classify_clone_requirement(["framerail/src/app.css", "package.json"])
        self.assertEqual(result["mode"], "full-clone")
        self.assertEqual(result["unclassified_paths"], ["package.json"])


class LiveMigrationTest(unittest.TestCase):
    CANDIDATE = ["20260101000000_init.sql", "20261104010000_user_mfa_last_totp_step.sql"]

    def source_root(self, directory: Path) -> Path:
        migrations = directory / "deepwell" / "migrations"
        migrations.mkdir(parents=True)
        for name in self.CANDIDATE:
            (migrations / name).write_text("SELECT 1;\n", encoding="utf-8")
        (migrations / "notes.txt").write_text("not a migration\n", encoding="utf-8")
        return directory

    def test_pending_migrations_are_the_unrecorded_versions_in_apply_order(self) -> None:
        pending = promote.pending_migration_files(
            list(reversed(self.CANDIDATE)), {20260101000000}
        )
        self.assertEqual(pending, ["20261104010000_user_mfa_last_totp_step.sql"])
        self.assertEqual(promote.pending_migration_files(self.CANDIDATE, set()), self.CANDIDATE)
        self.assertEqual(
            promote.pending_migration_files(
                self.CANDIDATE, {20260101000000, 20261104010000}
            ),
            [],
        )

    def test_a_migration_filename_without_a_version_is_refused(self) -> None:
        with self.assertRaisesRegex(ValueError, "not a Deepwell migration filename"):
            promote.migration_version("user_mfa.sql")

    def test_candidate_files_are_the_sql_files_of_the_migrations_directory(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = self.source_root(Path(directory))
            self.assertEqual(promote.candidate_migration_files(root), self.CANDIDATE)

    def test_applied_versions_come_from_the_sqlx_bookkeeping_table(self) -> None:
        with mock.patch.object(
            promote, "psql", side_effect=["t\n", "20260101000000\n20261104010000\n"]
        ) as psql:
            applied = promote.applied_migration_versions("db")
        self.assertEqual(applied, {20260101000000, 20261104010000})
        self.assertIn("_sqlx_migrations", psql.call_args_list[1].args[1])

    def test_applied_versions_are_empty_until_sqlx_creates_its_table(self) -> None:
        with mock.patch.object(promote, "psql", return_value="f\n") as psql:
            self.assertEqual(promote.applied_migration_versions("db"), set())
        self.assertEqual(psql.call_count, 1)

    def run_live_migration(self, root: Path, applied_sequence, run_logged):
        patches = [
            mock.patch.object(
                promote, "applied_migration_versions", side_effect=applied_sequence
            ),
            mock.patch.object(
                promote.render_ahead, "container_inspect", return_value={}
            ),
            mock.patch.object(
                promote.render_ahead,
                "runtime_environment",
                return_value={"DATABASE_URL": "postgres://standing"},
            ),
            mock.patch.object(promote, "run_logged", side_effect=run_logged),
        ]
        for patch in patches:
            patch.start()
        try:
            return promote.apply_live_migrations(
                "candidate-image", root, root / "live-migration.log"
            )
        finally:
            for patch in reversed(patches):
                patch.stop()

    def test_no_pending_migrations_is_a_noop_that_runs_no_container(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = self.source_root(Path(directory))
            run_logged = mock.Mock(side_effect=AssertionError("no container may run"))
            with mock.patch.object(
                promote,
                "applied_migration_versions",
                return_value={20260101000000, 20261104010000},
            ):
                result = promote.apply_live_migrations(
                    "candidate-image", root, root / "live-migration.log"
                )
        self.assertEqual(result, {"status": "no-op", "pending": [], "applied": []})
        run_logged.assert_not_called()

    def test_pending_migrations_run_the_candidate_images_own_sqlx(self) -> None:
        seen = {}

        def fake_run_logged(args, log, cwd):
            seen["args"] = args
            env_path = Path(args[args.index("--env-file") + 1])
            seen["env"] = env_path.read_text(encoding="utf-8")
            seen["env_path"] = env_path
            return ""

        with tempfile.TemporaryDirectory() as directory:
            root = self.source_root(Path(directory))
            result = self.run_live_migration(
                root,
                [{20260101000000}, {20260101000000, 20261104010000}],
                fake_run_logged,
            )
        self.assertEqual(result["status"], "pass")
        self.assertEqual(result["applied"], ["20261104010000_user_mfa_last_totp_step.sql"])
        args = seen["args"]
        self.assertEqual(args[:3], ["docker", "run", "--rm"])
        self.assertIn(f"container:{promote.STANDING_DEEPWELL}", args)
        self.assertEqual(args[args.index("--entrypoint") + 1], promote.SQLX_BINARY)
        self.assertEqual(args[args.index("candidate-image") + 1:], ["migrate", "run", "--source", promote.MIGRATIONS_IN_IMAGE])
        self.assertIn("DATABASE_URL=postgres://standing", seen["env"])
        self.assertFalse(seen["env_path"].exists(), "the env file is removed after the run")

    def test_a_failed_migration_run_fails_the_stage(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = self.source_root(Path(directory))
            with self.assertRaisesRegex(RuntimeError, "applying the candidate migrations"):
                self.run_live_migration(
                    root,
                    [{20260101000000}],
                    mock.Mock(side_effect=RuntimeError("run failed")),
                )

    def test_migrations_still_pending_after_the_run_fail_the_stage(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = self.source_root(Path(directory))
            with self.assertRaisesRegex(RuntimeError, "still missing migrations"):
                self.run_live_migration(
                    root,
                    [{20260101000000}, {20260101000000}],
                    lambda *a: "",
                )

    def test_a_changed_migration_with_none_pending_still_runs_sqlx(self) -> None:
        run_logged = mock.Mock(return_value="")
        with tempfile.TemporaryDirectory() as directory:
            root = self.source_root(Path(directory))
            patches = [
                mock.patch.object(
                    promote,
                    "applied_migration_versions",
                    return_value={20260101000000, 20261104010000},
                ),
                mock.patch.object(promote.render_ahead, "container_inspect", return_value={}),
                mock.patch.object(
                    promote.render_ahead,
                    "runtime_environment",
                    return_value={"DATABASE_URL": "postgres://standing"},
                ),
                mock.patch.object(promote, "run_logged", run_logged),
            ]
            for patch in patches:
                patch.start()
            try:
                result = promote.apply_live_migrations(
                    "candidate-image", root, root / "live-migration.log",
                    [f"deepwell/migrations/{self.CANDIDATE[0]}"],
                )
            finally:
                for patch in reversed(patches):
                    patch.stop()
        self.assertEqual(result["status"], "pass")
        run_logged.assert_called_once()




class RehearsalEvidenceTest(unittest.TestCase):
    def setUp(self) -> None:
        self.directory = tempfile.TemporaryDirectory()
        self.evidence = Path(self.directory.name) / "evidence"
        self.evidence.mkdir()

    def tearDown(self) -> None:
        self.directory.cleanup()

    def test_rehearsal_start_exports_the_live_database_password(self) -> None:
        captured = {}

        def fail_start(args, log, cwd, env=None, label=None):
            captured["args"] = args
            captured["env"] = env
            raise RuntimeError("start failed")

        with mock.patch.object(promote, "standing_database_password", return_value="live-password"), \
                mock.patch.object(promote, "run_logged", side_effect=fail_start), \
                mock.patch.object(promote, "free_port", side_effect=[20001, 20002, 20003]):
            with self.assertRaisesRegex(RuntimeError, "start failed"):
                promote.rehearse(
                    Path("source"), self.evidence, promote.Stages(),
                    {"render_ahead": False}, {"candidate_port": 20443},
                    {"database": "db-volume", "files": "files-volume"},
                    "a" * 12, "image", {"preserve_resources": False},
                )
        args = captured["args"]
        self.assertEqual(args[args.index("--evidence-dir") + 1], str(self.evidence))
        self.assertEqual(captured["env"]["STANDING_DB_PASSWORD"], "live-password")

    def test_a_failed_start_puts_the_deepwell_tail_in_the_driver_log(self) -> None:
        captured = self.evidence / "rehearsal-start"
        captured.mkdir()
        (captured / "deepwell.log").write_text(
            "\n".join(f"line {index}" for index in range(250)) + "\n", encoding="utf-8"
        )
        promote.append_rehearsal_log_tail(self.evidence)
        text = (self.evidence / "rehearsal-start.log").read_text(encoding="utf-8")
        self.assertIn("=== rehearsal deepwell log tail ===", text)
        self.assertIn("line 249", text)
        self.assertNotIn("line 0\n", text)

    def test_a_start_with_no_captured_log_names_the_gap(self) -> None:
        promote.append_rehearsal_log_tail(self.evidence, limit=2)
        text = (self.evidence / "rehearsal-start.log").read_text(encoding="utf-8")
        self.assertIn("no rehearsal deepwell log was captured", text)

    def test_pg_basebackup_stderr_is_kept_in_the_evidence_file(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            log = root / "rehearsal-clone.log"

            def fail_with_stderr(args, **kwargs):
                kwargs["stderr"].write(
                    "pg_basebackup: error: connection to database failed: FATAL: password authentication failed\n"
                )
                return subprocess.CompletedProcess(args, 1, stdout="")

            with mock.patch.object(promote, "run", return_value="image"), \
                    mock.patch.object(promote, "standing_database_password", return_value="p"), \
                    mock.patch.object(promote.subprocess, "run", side_effect=fail_with_stderr) as run:
                with self.assertRaisesRegex(RuntimeError, "pg_basebackup failed; see .*rehearsal-clone.log"):
                    promote.clone_standing_database("volume", log, root, "pg-basebackup")
            self.assertIn("password authentication failed", log.read_text(encoding="utf-8"))
            args = run.call_args.args[0]
            self.assertEqual(args[args.index("--entrypoint") + 1], "pg_basebackup")
            self.assertEqual(args[args.index("--host") + 1], "::1")

    def test_the_online_parallel_copy_verifies_that_the_temporary_slot_is_dropped(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            clone_result = {
                "slot_name": "standing_clone_test",
                "data_copy_seconds": 1.0,
                "wal_copy_seconds": 0.1,
                "elapsed_seconds": 1.1,
                "stop_lsn": "0/01000000",
                "wal_segments": 1,
            }
            with mock.patch.object(promote, "run", return_value="image"), \
                    mock.patch.object(promote.online_backup, "clone_database_tree", return_value=clone_result) as clone, \
                    mock.patch.object(promote, "_psql_scalar", return_value="0") as scalar:
                result = promote.clone_standing_database("volume", root / "clone.log", root, "online-parallel")
            self.assertEqual(result["method"], "online-parallel")
            self.assertEqual(result["remaining_replication_slots"], 0)
            clone.assert_called_once_with(
                promote.STANDING_DATABASE, promote.STANDING_DATABASE_VOLUME, "image", "volume", root / "clone.log", root
            )
            self.assertIn("pg_replication_slots", scalar.call_args.args[1])

    def test_a_surviving_temporary_slot_fails_the_clone(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            clone_result = {"slot_name": "standing_clone_test"}
            with mock.patch.object(promote, "run", return_value="image"), \
                    mock.patch.object(promote.online_backup, "clone_database_tree", return_value=clone_result), \
                    mock.patch.object(promote, "_psql_scalar", return_value="1"), \
                    mock.patch.object(promote.time, "sleep"):
                with self.assertRaisesRegex(RuntimeError, "temporary replication slot"):
                    promote.clone_standing_database("volume", root / "clone.log", root, "online-parallel")

    def test_the_database_copy_selection_defaults_to_the_chain_and_keeps_physical_methods_selectable(self) -> None:
        with mock.patch.object(sys, "argv", ["promote.py"]):
            args = promote.parse_args()
            self.assertEqual(args.database_copy, "backup-chain")
            self.assertEqual(args.database_copy_fallback, "online-parallel")
        with mock.patch.object(sys, "argv", ["promote.py", "--database-copy", "pg-basebackup"]):
            self.assertEqual(promote.parse_args().database_copy, "pg-basebackup")
        with mock.patch.object(sys, "argv", ["promote.py", "--database-copy-fallback", "none"]):
            self.assertEqual(promote.parse_args().database_copy_fallback, "none")

    def test_the_rehearsal_canary_resolves_ipv6_loopback_before_ipv4(self) -> None:
        self.assertIn(
            'f"{origin}:[::1],127.0.0.1"', inspect.getsource(promote.rehearse)
        )

    def test_the_clone_stage_writes_its_log_into_the_evidence_directory(self) -> None:
        source = inspect.getsource(promote.promote)
        self.assertIn('evidence / "rehearsal-clone.log"', source)

    def test_chain_clone_failure_selects_the_visible_physical_fallback(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            error = promote.backup_chain.ChainUnavailable("summary gap", {"gap": "x"})
            with mock.patch.object(promote.backup_chain, "clone_rehearsal_database", side_effect=error), \
                    mock.patch.object(promote, "require_physical_fallback_capacity") as capacity, \
                    mock.patch.object(promote, "clone_standing_database", return_value={"method": "online-parallel"}) as physical, \
                    mock.patch.object(promote.sys, "stderr"):
                result = promote.clone_database_with_fallback(
                    "volume", root / "clone.log", root, root, "run", "backup-chain", "online-parallel", 10.0
                )
            self.assertEqual(result["selection"], "fallback")
            self.assertEqual(result["fallback_reason"], "summary gap")
            self.assertEqual(result["fallback_details"], {"gap": "x"})
            physical.assert_called_once_with("volume", root / "clone.log", root, "online-parallel")
            capacity.assert_called_once_with(root, 10.0, "online-parallel")

    def test_a_failed_fallback_capacity_check_names_the_chain_reason(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            error = promote.backup_chain.ChainUnavailable("summary gap", {"gap": "x"})
            with mock.patch.object(promote.backup_chain, "clone_rehearsal_database", side_effect=error), \
                    mock.patch.object(promote, "require_physical_fallback_capacity", side_effect=RuntimeError("insufficient disk space")) as capacity, \
                    mock.patch.object(promote, "clone_standing_database") as physical:
                with self.assertRaisesRegex(RuntimeError, "summary gap") as caught:
                    promote.clone_database_with_fallback(
                        "volume", root / "clone.log", root, root, "run", "backup-chain", "online-parallel", 10.0
                    )
            self.assertIn("insufficient disk space", str(caught.exception))
            capacity.assert_called_once_with(root, 10.0, "online-parallel")
            physical.assert_not_called()

    def test_the_fallback_capacity_check_calls_the_real_disk_floor(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            with mock.patch.object(promote, "_psql_scalar", return_value="1073741824"):
                result = promote.require_physical_fallback_capacity(root, 0.0, "online-parallel")
        self.assertEqual(result["required_gib"], 0.0)
        self.assertIn("free_gib", result)

    def test_a_valid_chain_clone_does_not_invoke_the_physical_copier(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            chain_result = {"method": "backup-chain", "work_path": "work/run", "volume": "volume", "reclaimed": False}
            with mock.patch.object(promote.backup_chain, "clone_rehearsal_database", return_value=chain_result), \
                    mock.patch.object(promote, "clone_standing_database") as physical:
                result = promote.clone_database_with_fallback(
                    "volume", root / "clone.log", root, root, "run", "backup-chain", "online-parallel", 10.0
                )
            self.assertEqual(result["selection"], "chain-validated")
            physical.assert_not_called()

    def test_fallback_none_does_not_invoke_the_physical_copier(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            error = promote.backup_chain.ChainUnavailable("store unavailable")
            with mock.patch.object(promote.backup_chain, "clone_rehearsal_database", side_effect=error), \
                    mock.patch.object(promote, "clone_standing_database") as physical:
                with self.assertRaisesRegex(promote.backup_chain.ChainUnavailable, "store unavailable"):
                    promote.clone_database_with_fallback(
                        "volume", root / "clone.log", root, root, "run", "backup-chain", "none", 10.0
                    )
            physical.assert_not_called()


    def test_successful_rehearsal_reclaim_passes_the_chain_adoption_candidate(self) -> None:
        candidate = {"source_generation": 1, "source_reference_path": "chain/ref", "synthetic_path": "work/run/synthetic"}
        rehearsal_state = {
            "database_copy": {
                "method": "backup-chain",
                "work_path": "work/run",
                "volume": "volume",
                "reclaimed": False,
                "chain_collapse": candidate,
            }
        }
        with tempfile.TemporaryDirectory() as directory,                 mock.patch.object(promote.backup_chain, "reclaim_work", return_value={"status": "pass"}) as reclaim:
            promote.reclaim_backup_chain_output(rehearsal_state, Path(directory), adopt_chain=True)
        self.assertEqual(reclaim.call_args.kwargs["adopt_chain"], candidate)

    def test_failure_reclaim_does_not_adopt_the_unproven_synthetic_output(self) -> None:
        rehearsal_state = {
            "database_copy": {
                "method": "backup-chain",
                "work_path": "work/run",
                "volume": "volume",
                "reclaimed": False,
                "chain_collapse": {"synthetic_path": "work/run/synthetic"},
            }
        }
        with tempfile.TemporaryDirectory() as directory,                 mock.patch.object(promote.backup_chain, "reclaim_work", return_value={"status": "pass"}) as reclaim:
            promote.reclaim_backup_chain_output(rehearsal_state, Path(directory))
        self.assertIsNone(reclaim.call_args.kwargs["adopt_chain"])


if __name__ == "__main__":
    unittest.main()


class DeepwellClonePauseTest(unittest.TestCase):
    def run_fake(self):
        calls = []

        def fake_run(*args):
            calls.append(args)
            if args[:2] == ("docker", "inspect"):
                return "false true"
            return ""

        return calls, fake_run

    def test_the_pause_wraps_the_body_and_resumes(self) -> None:
        calls, fake_run = self.run_fake()
        with mock.patch.object(promote, "run", side_effect=fake_run), \
                mock.patch.object(promote, "deepwell_log_lines", return_value=0), \
                mock.patch.object(promote.time, "sleep"):
            with promote.deepwell_paused_for_clone():
                calls.append(("body",))
        kinds = [call[:2] for call in calls]
        self.assertLess(kinds.index(("docker", "pause")), kinds.index(("body",)))
        self.assertLess(kinds.index(("body",)), kinds.index(("docker", "unpause")))

    def test_the_pause_resumes_even_when_the_clone_fails(self) -> None:
        calls, fake_run = self.run_fake()
        with mock.patch.object(promote, "run", side_effect=fake_run), \
                mock.patch.object(promote, "deepwell_log_lines", return_value=0), \
                mock.patch.object(promote.time, "sleep"):
            with self.assertRaisesRegex(RuntimeError, "clone failed"):
                with promote.deepwell_paused_for_clone():
                    raise RuntimeError("clone failed")
        self.assertIn(("docker", "unpause", promote.STANDING_DEEPWELL), calls)

    def test_a_deepwell_that_keeps_logging_while_paused_is_refused(self) -> None:
        calls, fake_run = self.run_fake()
        with mock.patch.object(promote, "run", side_effect=fake_run), \
                mock.patch.object(promote, "deepwell_log_lines", side_effect=[3, 4]), \
                mock.patch.object(promote.time, "sleep"):
            with self.assertRaisesRegex(RuntimeError, "kept logging"):
                with promote.deepwell_paused_for_clone():
                    pass
        self.assertIn(("docker", "unpause", promote.STANDING_DEEPWELL), calls)

    def test_the_clone_stage_clones_under_the_pause(self) -> None:
        source = inspect.getsource(promote.promote)
        clone = source.index("def clone_stage")
        body = source[clone:clone + 1000]
        self.assertIn("with deepwell_paused_for_clone():", body)
        self.assertLess(body.index("deepwell_paused_for_clone"), body.index("clone_database_with_fallback"))
        self.assertLess(body.index("deepwell_paused_for_clone"), body.index("overlay_standing_files"))


class StagesSummaryTest(unittest.TestCase):
    def test_stages_summary_records_pass_fail_and_concurrent_stages(self) -> None:
        stages = promote.Stages()
        stages.run("identity", lambda: {"ok": True})
        with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
            f1 = pool.submit(stages.run, "build", lambda: "built")
            f2 = pool.submit(stages.run, "browser-dependencies", lambda: "deps")
            f1.result()
            f2.result()
        with self.assertRaisesRegex(RuntimeError, "boom"):
            stages.run("rehearsal-start", lambda: (_ for _ in ()).throw(RuntimeError("boom")))
        summary = stages.summary(
            identity={"wikijump_sha": "a" * 40, "standing_sha": "b" * 40, "ftml_sha": "c" * 40},
            status="fail",
            exit_code=1,
            error="boom",
        )
        self.assertEqual(summary["schema"], "wikijump.standing_promotion_summary.v1")
        self.assertEqual(summary["status"], "fail")
        self.assertEqual(summary["failure_stage"], "rehearsal-start")
        self.assertEqual(summary["error"], "boom")
        self.assertEqual(len(summary["stages"]), 4)

    def test_promote_writes_summary_json_on_failure(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory) / "src"
            home = Path(directory) / "home"
            evidence = Path(directory) / "ev"
            ref_dir = Path(directory) / "ref"
            root.mkdir()
            home.mkdir()
            evidence.mkdir()
            ref_dir.mkdir()
            (ref_dir / "ledger.json").write_text("{}", encoding="utf-8")
            (ref_dir / "reference.json").write_text(
                json.dumps(
                    {
                        "schema": promote.BROWSER_REFERENCE_SCHEMA,
                        "live_completion_policy": "p.json",
                        "live_reference_ledger": "ledger.json",
                        "source_response_cache_dir": "/c",
                        "source_response_cache_identity": "c1",
                        "browser_executable": "/usr/bin/chrome",
                        "candidate_public_port": 18560,
                    }
                ),
                encoding="utf-8",
            )
            (home / ".env").write_text("", encoding="utf-8")
            args = type("Args", (), {
                "browser_reference": ref_dir,
                "rehearse": "auto",
                "health_timeout_seconds": 60,
            })()
            identity = {"wikijump_sha": "a" * 40, "standing_sha": "b" * 40, "ftml_sha": "c" * 40}
            stages = promote.Stages()
            with mock.patch.object(promote, "changed_paths", side_effect=RuntimeError("plan failed")):
                with self.assertRaisesRegex(RuntimeError, "plan failed"):
                    promote.promote(
                        args, root, home, root / "override.yaml", identity, evidence, stages
                    )
            written = json.loads((evidence / "summary.json").read_text(encoding="utf-8"))
            self.assertEqual(written["status"], "fail")
            self.assertEqual(written["exit_code"], 1)
            self.assertEqual(written["failure_stage"], "plan")
            self.assertEqual(written["error"], "plan failed")
            self.assertEqual(len(written["stages"]), 1)
            self.assertEqual(written["stages"][0]["status"], "fail")


class CandidateImageTagCleanupTest(unittest.TestCase):
    def test_untag_candidate_images_ignores_failures(self) -> None:
        calls: list[list[str]] = []

        def fake_run(cmd, **kwargs):
            calls.append(cmd)
            return subprocess.CompletedProcess(cmd, 1, "", "No such image")

        with mock.patch.object(promote.subprocess, "run", side_effect=fake_run):
            promote.untag_candidate_images(
                {
                    "deepwell": "wikijump-promotion-candidate:deepwell-r1",
                    "framerail": "wikijump-promotion-candidate:framerail-r1",
                    "empty": "",
                },
                Path("/tmp"),
            )

        self.assertEqual(
            calls,
            [
                ["docker", "rmi", "--no-prune", "wikijump-promotion-candidate:deepwell-r1"],
                ["docker", "rmi", "--no-prune", "wikijump-promotion-candidate:framerail-r1"],
            ],
        )

    def test_promote_untags_candidate_tags_on_failure(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory) / "src"
            home = Path(directory) / "home"
            evidence = Path(directory) / "ev"
            ref_dir = Path(directory) / "ref"
            for d in (root, home, evidence, ref_dir):
                d.mkdir()
            (ref_dir / "ledger.json").write_text("{}", encoding="utf-8")
            (ref_dir / "reference.json").write_text(
                json.dumps(
                    {
                        "schema": promote.BROWSER_REFERENCE_SCHEMA,
                        "live_completion_policy": "p.json",
                        "live_reference_ledger": "ledger.json",
                        "source_response_cache_dir": "/c",
                        "source_response_cache_identity": "c1",
                        "browser_executable": "/usr/bin/chrome",
                        "candidate_public_port": 18560,
                    }
                ),
                encoding="utf-8",
            )
            (home / ".env").write_text("", encoding="utf-8")
            args = type(
                "Args",
                (),
                {
                    "browser_reference": ref_dir,
                    "rehearse": "never",
                    "health_timeout_seconds": 60,
                    "min_free_gib": 0.0,
                    "database_copy": "backup-chain",
                    "database_copy_fallback": "online-parallel",
                },
            )()
            identity = {
                "wikijump_sha": "a" * 40,
                "standing_sha": "b" * 40,
                "ftml_sha": "c" * 40,
            }
            stages = promote.Stages()
            built_payload = json.dumps(
                {
                    "candidate_tags": {
                        "deepwell": "wikijump-promotion-candidate:deepwell-r1",
                        "framerail": "wikijump-promotion-candidate:framerail-r1",
                    },
                    "images": {
                        "deepwell": "sha256:" + "1" * 64,
                        "framerail": "sha256:" + "2" * 64,
                        "wws": "sha256:" + "3" * 64,
                    },
                    "reused_application_roles": ["wws"],
                }
            )
            with (
                mock.patch.object(promote, "changed_paths", return_value=[]),
                mock.patch.object(promote, "applied_migration_versions", return_value=set()),
                mock.patch.object(promote.refresh, "expected_compiled_generator", return_value="g1"),
                mock.patch.object(promote, "saved_page_staleness", return_value=0),
                mock.patch.object(promote, "applied_migration_versions", return_value=set()),
                mock.patch.object(promote, "standing_serving_images", return_value={}),
                mock.patch.object(promote, "serving_images_will_change", return_value=False),
                mock.patch.object(promote.preflight, "run_preflight", return_value={"status": "pass"}),
                mock.patch.object(promote, "run_logged", return_value=built_payload),
                mock.patch.object(promote, "check_framerail_image_loads"),
                mock.patch.object(promote, "finish", side_effect=RuntimeError("boom")),
                mock.patch.object(promote, "untag_candidate_images") as untag_mock,
            ):
                with self.assertRaisesRegex(RuntimeError, "boom"):
                    promote.promote(
                        args, root, home, root / "override.yaml", identity, evidence, stages
                    )
            untag_mock.assert_called_once_with(
                {
                    "deepwell": "wikijump-promotion-candidate:deepwell-r1",
                    "framerail": "wikijump-promotion-candidate:framerail-r1",
                },
                root,
            )
