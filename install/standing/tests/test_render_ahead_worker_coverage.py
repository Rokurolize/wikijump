from __future__ import annotations

import argparse
import contextlib
import importlib.util
import io
import json
import os
import stat
import subprocess
import sys
import tempfile
import unittest
from datetime import UTC, datetime
from pathlib import Path
from unittest import mock

SCRIPT = Path(__file__).parents[1] / "render_ahead_worker.py"
SPEC = importlib.util.spec_from_file_location(
    "standing_render_ahead_worker_coverage", SCRIPT
)
assert SPEC is not None and SPEC.loader is not None
WORKER = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(WORKER)

CONTRACT_SCRIPT = Path(__file__).parents[1] / "volume_contract.py"
CONTRACT_SPEC = importlib.util.spec_from_file_location(
    "standing_volume_contract_coverage", CONTRACT_SCRIPT
)
assert CONTRACT_SPEC is not None and CONTRACT_SPEC.loader is not None
VOLUME_CONTRACT = importlib.util.module_from_spec(CONTRACT_SPEC)
CONTRACT_SPEC.loader.exec_module(VOLUME_CONTRACT)


class FixedDatetime(datetime):
    @classmethod
    def now(cls, tz=None):
        if tz is not UTC:
            raise AssertionError("worker timestamps must use UTC")
        return cls(2026, 1, 2, 3, 4, 5, 678901, tzinfo=UTC)


FIXED_RUN_ID = "20260102T030405.678901Z"
FIXED_BUILT_AT = "2026-01-02T03:04:05.678901+00:00"


def write_generator_source(
    root: Path,
    *,
    include_ftml: bool = True,
    include_epoch: bool = True,
    ftml_version: str = "1.42.1+roku.20261123.31",
    revision: str = "0123456789012345678901234567890123456789",
    epoch: str = "55",
) -> None:
    (root / "deepwell" / "src" / "services" / "render").mkdir(parents=True)
    lock = '[[package]]\nname = "other"\nversion = "0"\n\n'
    if include_ftml:
        lock += (
            '[[package]]\nname = "ftml"\nversion = "'
            f'{ftml_version}"\nsource = "git+https://example.invalid/ftml?rev={revision}#{revision}"\n'
        )
    (root / "deepwell" / "Cargo.lock").write_text(lock, encoding="utf-8")
    generator = (
        f"pub const DEEPWELL_RENDERER_EPOCH: u32 = {epoch};\n"
        if include_epoch
        else "pub const DEEPWELL_RENDERER_MARKER: bool = true;\n"
    )
    (root / "deepwell" / "src" / "services" / "render" / "generator.rs").write_text(
        generator, encoding="utf-8"
    )


class CommandHelpersTest(unittest.TestCase):
    def test_run_invokes_subprocess_with_captured_text_output(self) -> None:
        completed = subprocess.CompletedProcess(["git", "status"], 0, "out\n", "")
        with mock.patch.object(
            WORKER.subprocess, "run", return_value=completed
        ) as subprocess_run:
            self.assertEqual(WORKER.run("git", "status"), "out\n")
        subprocess_run.assert_called_once_with(
            ("git", "status"), check=True, text=True, capture_output=True
        )

    def test_run_propagates_subprocess_failures(self) -> None:
        failure = subprocess.CalledProcessError(2, ["git", "status"])
        with (
            mock.patch.object(WORKER.subprocess, "run", side_effect=failure),
            self.assertRaises(subprocess.CalledProcessError),
        ):
            WORKER.run("git", "status")

    def test_git_targets_the_repository_and_strips_output(self) -> None:
        repository = Path("/synthetic/repository")
        with mock.patch.object(WORKER, "run", return_value="  deadbeef \n") as run:
            self.assertEqual(
                WORKER.git(repository, "rev-parse", "origin/develop^{commit}"),
                "deadbeef",
            )
        run.assert_called_once_with(
            "git",
            "-C",
            str(repository),
            "rev-parse",
            "origin/develop^{commit}",
        )

    def test_docker_image_present_checks_exit_status_quietly(self) -> None:
        image_id = "sha256:" + "a" * 64
        for returncode, expected in ((0, True), (1, False), (125, False)):
            with self.subTest(returncode=returncode):
                completed = subprocess.CompletedProcess([], returncode)
                with mock.patch.object(
                    WORKER.subprocess, "run", return_value=completed
                ) as subprocess_run:
                    self.assertIs(WORKER.docker_image_present(image_id), expected)
                subprocess_run.assert_called_once_with(
                    ["docker", "image", "inspect", image_id],
                    stdout=subprocess.DEVNULL,
                    stderr=subprocess.DEVNULL,
                    check=False,
                )

    def test_state_path_uses_the_worker_state_file_name(self) -> None:
        state_dir = Path("/synthetic/state")
        self.assertEqual(WORKER.state_path(state_dir), state_dir / "worker-state.json")


class DefaultStateDirTest(unittest.TestCase):
    def test_uses_xdg_state_home_when_set(self) -> None:
        with (
            mock.patch.dict(
                os.environ, {"XDG_STATE_HOME": "/synthetic/xdg-state"}, clear=True
            ),
            mock.patch.object(
                WORKER.Path, "home", return_value=Path("/synthetic/home/tester")
            ),
        ):
            self.assertEqual(
                WORKER.default_state_dir(),
                Path("/synthetic/xdg-state") / "wikijump" / "render-ahead-worker",
            )

    def test_falls_back_to_local_state_under_home(self) -> None:
        home = Path("/synthetic/home/tester")
        with (
            mock.patch.dict(os.environ, {}, clear=True),
            mock.patch.object(WORKER.Path, "home", return_value=home),
        ):
            self.assertEqual(
                WORKER.default_state_dir(),
                home / ".local" / "state" / "wikijump" / "render-ahead-worker",
            )


class PredictedGeneratorTest(unittest.TestCase):
    def test_missing_ftml_package_fails_closed(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            write_generator_source(root, include_ftml=False)
            with self.assertRaisesRegex(
                RuntimeError, "cannot predict the compiled renderer generator"
            ):
                WORKER.predicted_compiled_generator(root)

    def test_missing_renderer_epoch_fails_closed(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            write_generator_source(root, include_epoch=False)
            with self.assertRaisesRegex(
                RuntimeError, "cannot predict the compiled renderer generator"
            ):
                WORKER.predicted_compiled_generator(root)

    def test_short_ftml_revision_does_not_match_the_lockfile(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            write_generator_source(root, revision="0123456789abcdef")
            with self.assertRaisesRegex(
                RuntimeError, "cannot predict the compiled renderer generator"
            ):
                WORKER.predicted_compiled_generator(root)

    def test_generator_shape_combines_ftml_version_revision_and_epoch(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            write_generator_source(root, ftml_version="9.8.7", epoch="12")
            self.assertEqual(
                WORKER.predicted_compiled_generator(root),
                "ftml v9.8.7; "
                "ftml-git/0123456789012345678901234567890123456789; "
                "deepwell-render/v12",
            )


class EnsureCheckoutTest(unittest.TestCase):
    def test_new_checkout_is_created_as_a_detached_worktree(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            repository = root / "repository"
            state_dir = root / "state"
            calls = []

            def fake_git(target, *args):
                calls.append((target, args))
                if args == ("rev-parse", "origin/develop^{commit}"):
                    return "target-commit"
                return ""

            with mock.patch.object(WORKER, "git", side_effect=fake_git):
                checkout, target = WORKER.ensure_checkout(repository, state_dir)

            expected_checkout = state_dir / "source"
            self.assertEqual((checkout, target), (expected_checkout, "target-commit"))
            self.assertEqual(
                calls,
                [
                    (repository, ("fetch", "origin", "develop")),
                    (repository, ("rev-parse", "origin/develop^{commit}")),
                    (
                        repository,
                        (
                            "worktree",
                            "add",
                            "--detach",
                            str(expected_checkout),
                            "target-commit",
                        ),
                    ),
                ],
            )
            self.assertTrue(state_dir.is_dir())
            self.assertEqual(stat.S_IMODE(state_dir.stat().st_mode), 0o700)

    def test_clean_checkout_at_target_is_left_alone(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            repository = root / "repository"
            state_dir = root / "state"
            checkout = state_dir / "source"
            checkout.mkdir(parents=True)
            calls = []

            def fake_git(target, *args):
                calls.append((target, args))
                if args in (
                    ("rev-parse", "origin/develop^{commit}"),
                    ("rev-parse", "HEAD^{commit}"),
                ):
                    return "target-commit"
                return ""

            with mock.patch.object(WORKER, "git", side_effect=fake_git):
                result = WORKER.ensure_checkout(repository, state_dir)

            self.assertEqual(result, (checkout, "target-commit"))
            self.assertEqual(
                calls,
                [
                    (repository, ("fetch", "origin", "develop")),
                    (repository, ("rev-parse", "origin/develop^{commit}")),
                    (
                        checkout,
                        ("status", "--porcelain=v1", "--untracked-files=no"),
                    ),
                    (checkout, ("ls-files", "--others", "--exclude-standard")),
                    (checkout, ("rev-parse", "HEAD^{commit}")),
                ],
            )

    def test_dirty_or_untracked_checkout_is_rejected(self) -> None:
        cases = (
            (" M deepwell/src/lib.rs\n", ""),
            ("", "untracked.txt\n"),
            ("M changed\n", "untracked.txt\n"),
        )
        for status_output, untracked_output in cases:
            with (
                self.subTest(status=status_output, untracked=untracked_output),
                tempfile.TemporaryDirectory() as directory,
            ):
                root = Path(directory)
                repository = root / "repository"
                state_dir = root / "state"
                checkout = state_dir / "source"
                checkout.mkdir(parents=True)
                calls = []

                def fake_git(
                    target,
                    *args,
                    calls=calls,
                    status_output=status_output,
                    untracked_output=untracked_output,
                ):
                    calls.append((target, args))
                    if args == ("rev-parse", "origin/develop^{commit}"):
                        return "target-commit"
                    if args == ("status", "--porcelain=v1", "--untracked-files=no"):
                        return status_output
                    if args == ("ls-files", "--others", "--exclude-standard"):
                        return untracked_output
                    return "target-commit"

                with (
                    mock.patch.object(WORKER, "git", side_effect=fake_git),
                    self.assertRaises(RuntimeError) as caught,
                ):
                    WORKER.ensure_checkout(repository, state_dir)

                self.assertEqual(
                    str(caught.exception),
                    f"worker source checkout is not clean: {checkout}",
                )
                self.assertNotIn(
                    (checkout, ("checkout", "--detach", "target-commit")), calls
                )

    def test_checkout_at_a_stale_commit_moves_to_the_target(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            repository = root / "repository"
            state_dir = root / "state"
            checkout = state_dir / "source"
            checkout.mkdir(parents=True)
            calls = []

            def fake_git(target, *args):
                calls.append((target, args))
                if args == ("rev-parse", "origin/develop^{commit}"):
                    return "target-commit"
                if args == ("rev-parse", "HEAD^{commit}"):
                    return "stale-commit"
                return ""

            with mock.patch.object(WORKER, "git", side_effect=fake_git):
                result = WORKER.ensure_checkout(repository, state_dir)

            self.assertEqual(result, (checkout, "target-commit"))
            self.assertEqual(
                calls[-1], (checkout, ("checkout", "--detach", "target-commit"))
            )


class WorkerStateTest(unittest.TestCase):
    def test_missing_state_file_returns_empty_state(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            self.assertEqual(
                WORKER.load_state(Path(directory)),
                {"schema": WORKER.STATE_SCHEMA, "images": {}},
            )

    def test_wrong_schema_or_images_type_returns_empty_state(self) -> None:
        bad_states = (
            {"schema": "wrong-schema", "images": {}},
            {"schema": WORKER.STATE_SCHEMA, "images": []},
            {"schema": WORKER.STATE_SCHEMA, "images": "not-a-mapping"},
            {"schema": WORKER.STATE_SCHEMA},
            {"images": {}},
        )
        for state in bad_states:
            with self.subTest(state=state), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                WORKER.state_path(root).write_text(json.dumps(state), encoding="utf-8")
                self.assertEqual(
                    WORKER.load_state(root),
                    {"schema": WORKER.STATE_SCHEMA, "images": {}},
                )

    def test_valid_state_preserves_all_fields(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            state = {
                "schema": WORKER.STATE_SCHEMA,
                "images": {
                    "generator": {
                        "image_id": "sha256:" + "a" * 64,
                        "source_commit": "commit",
                        "built_at": FIXED_BUILT_AT,
                    }
                },
                "extra": "preserved",
            }
            WORKER.state_path(root).write_text(json.dumps(state), encoding="utf-8")
            self.assertEqual(WORKER.load_state(root), state)

    def test_write_state_is_sorted_atomic_and_private(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            state_dir = root / "nested" / "state"
            state = {
                "schema": WORKER.STATE_SCHEMA,
                "images": {
                    "z-generator": {"source_commit": "b", "image_id": "i2"},
                    "a-generator": {"source_commit": "a", "image_id": "i1"},
                },
            }
            WORKER.write_state(state_dir, state)
            path = WORKER.state_path(state_dir)
            self.assertEqual(
                path.read_text(encoding="utf-8"),
                json.dumps(state, indent=2, sort_keys=True) + "\n",
            )
            self.assertEqual(stat.S_IMODE(path.stat().st_mode), 0o600)
            self.assertEqual(stat.S_IMODE(state_dir.stat().st_mode), 0o700)
            self.assertEqual(list(state_dir.iterdir()), [path])

            updated = {"schema": WORKER.STATE_SCHEMA, "images": {}}
            WORKER.write_state(state_dir, updated)
            self.assertEqual(WORKER.load_state(state_dir), updated)
            self.assertEqual(list(state_dir.iterdir()), [path])


class BuildDeepwellImageTest(unittest.TestCase):
    def test_build_uses_the_candidate_image_script_and_reads_last_line(self) -> None:
        source_root = Path("/synthetic/source")
        image_id = "sha256:" + "b" * 64
        output = 'building image\nwarning line\n{"image_id": "' + image_id + '"}\n'
        with mock.patch.object(WORKER, "run", return_value=output) as run:
            self.assertEqual(WORKER.build_deepwell_image(source_root), image_id)
        run.assert_called_once_with(
            "node",
            str(
                source_root
                / "install"
                / "local"
                / "wikidot-verification"
                / "scripts"
                / "build-promotion-candidate-images.mjs"
            ),
            "--source-root",
            str(source_root),
            "--prepay-deepwell-artifact",
        )

    def test_build_rejects_missing_or_malformed_image_ids(self) -> None:
        payloads = (
            {},
            {"image_id": None},
            {"image_id": 7},
            {"image_id": "sha256:" + "A" * 64},
            {"image_id": "sha256:" + "a" * 63},
            {"image_id": "sha256:" + "a" * 64 + " "},
            {"image_id": "md5:" + "a" * 64},
        )
        for payload in payloads:
            with (
                self.subTest(payload=payload),
                mock.patch.object(WORKER, "run", return_value=json.dumps(payload)),
                self.assertRaisesRegex(RuntimeError, "immutable image ID"),
            ):
                WORKER.build_deepwell_image(Path("/synthetic/source"))


class ImageForGeneratorTest(unittest.TestCase):
    def test_non_mapping_record_is_rebuilt_and_replaced(self) -> None:
        source_root = Path("/synthetic/source")
        image_id = "sha256:" + "b" * 64
        state = {"schema": WORKER.STATE_SCHEMA, "images": {"generator": "legacy"}}
        with (
            mock.patch.object(
                WORKER,
                "docker_image_present",
                side_effect=AssertionError("must not inspect"),
            ) as present,
            mock.patch.object(
                WORKER, "build_deepwell_image", return_value=image_id
            ) as build,
            mock.patch.object(WORKER, "datetime", FixedDatetime),
        ):
            result = WORKER.image_for_generator(
                source_root, "commit", "generator", state
            )
        self.assertEqual(result, image_id)
        present.assert_not_called()
        build.assert_called_once_with(source_root)
        self.assertEqual(
            state["images"]["generator"],
            {
                "image_id": image_id,
                "source_commit": "commit",
                "built_at": FIXED_BUILT_AT,
            },
        )

    def test_stale_source_commit_is_rebuilt_without_inspecting_old_image(self) -> None:
        source_root = Path("/synthetic/source")
        image_id = "sha256:" + "c" * 64
        state = {
            "schema": WORKER.STATE_SCHEMA,
            "images": {
                "generator": {
                    "image_id": "sha256:" + "a" * 64,
                    "source_commit": "old-commit",
                    "built_at": "old-time",
                }
            },
        }
        with (
            mock.patch.object(
                WORKER,
                "docker_image_present",
                side_effect=AssertionError("must not inspect"),
            ),
            mock.patch.object(
                WORKER, "build_deepwell_image", return_value=image_id
            ) as build,
            mock.patch.object(WORKER, "datetime", FixedDatetime),
        ):
            result = WORKER.image_for_generator(
                source_root, "new-commit", "generator", state
            )
        self.assertEqual(result, image_id)
        build.assert_called_once_with(source_root)
        self.assertEqual(
            state["images"]["generator"],
            {
                "image_id": image_id,
                "source_commit": "new-commit",
                "built_at": FIXED_BUILT_AT,
            },
        )

    def test_matching_commit_with_invalid_image_id_is_rebuilt(self) -> None:
        invalid_records = (
            {"source_commit": "commit", "image_id": "not-an-image"},
            {"source_commit": "commit", "image_id": None},
            {"source_commit": "commit"},
        )
        for record in invalid_records:
            with (
                self.subTest(record=record),
                mock.patch.object(
                    WORKER,
                    "docker_image_present",
                    side_effect=AssertionError("must not inspect"),
                ),
                mock.patch.object(
                    WORKER, "build_deepwell_image", return_value="sha256:" + "d" * 64
                ) as build,
                mock.patch.object(WORKER, "datetime", FixedDatetime),
            ):
                state = {
                    "schema": WORKER.STATE_SCHEMA,
                    "images": {"generator": record},
                }
                result = WORKER.image_for_generator(
                    Path("/synthetic/source"), "commit", "generator", state
                )
                self.assertEqual(result, "sha256:" + "d" * 64)
                build.assert_called_once_with(Path("/synthetic/source"))
                self.assertEqual(
                    state["images"]["generator"]["built_at"], FIXED_BUILT_AT
                )

    def test_missing_generator_entry_builds_a_new_image(self) -> None:
        source_root = Path("/synthetic/source")
        image_id = "sha256:" + "e" * 64
        state = {"schema": WORKER.STATE_SCHEMA, "images": {}}
        with (
            mock.patch.object(
                WORKER,
                "docker_image_present",
                side_effect=AssertionError("must not inspect"),
            ),
            mock.patch.object(
                WORKER, "build_deepwell_image", return_value=image_id
            ) as build,
            mock.patch.object(WORKER, "datetime", FixedDatetime),
        ):
            self.assertEqual(
                WORKER.image_for_generator(source_root, "commit", "generator", state),
                image_id,
            )
        build.assert_called_once_with(source_root)
        self.assertEqual(state["images"]["generator"]["source_commit"], "commit")


class RenderOnceTest(unittest.TestCase):
    def setUp(self) -> None:
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.state_dir = Path(temporary.name) / "state"
        self.checkout = Path("/synthetic/source")
        self.commit = "c" * 40
        self.generator = "ftml v1.0.0; ftml-git/" + "a" * 40 + "; deepwell-render/v7"
        self.image_id = "sha256:" + "a" * 64
        self.state = {"schema": WORKER.STATE_SCHEMA, "images": {}}

    def invoke(
        self,
        *,
        stdout: str = "",
        stderr: str = "",
        returncode: int = 0,
        freeze: bool = False,
        concurrency: int = 8,
    ):
        args = argparse.Namespace(
            repository=Path("/synthetic/repository"),
            deepwell_container="deepwell-container",
            database_container="database-container",
            concurrency=concurrency,
            freeze_writer_during_catch_up=freeze,
        )
        completed = subprocess.CompletedProcess(
            ["render_ahead"], returncode, stdout=stdout, stderr=stderr
        )
        order = []
        observed = {}

        def ensure_checkout(repository, state_dir):
            order.append("ensure_checkout")
            self.assertEqual(repository, args.repository)
            self.assertEqual(state_dir, self.state_dir)
            return self.checkout, self.commit

        def predict(source_root):
            order.append("predicted")
            self.assertEqual(source_root, self.checkout)
            return self.generator

        def load_state(state_dir):
            order.append("load_state")
            self.assertEqual(state_dir, self.state_dir)
            return self.state

        def image_for(source_root, source_commit, generator, state):
            order.append("image_for_generator")
            self.assertEqual(
                (source_root, source_commit, generator, state),
                (self.checkout, self.commit, self.generator, self.state),
            )
            return self.image_id

        def write_state(state_dir, state):
            order.append("write_state")
            self.assertEqual((state_dir, state), (self.state_dir, self.state))

        def run(command, **kwargs):
            order.append("subprocess.run")
            observed["command"] = command
            observed["kwargs"] = kwargs
            return completed

        with contextlib.ExitStack() as stack:
            stack.enter_context(
                mock.patch.object(
                    WORKER, "ensure_checkout", side_effect=ensure_checkout
                )
            )
            stack.enter_context(
                mock.patch.object(
                    WORKER, "predicted_compiled_generator", side_effect=predict
                )
            )
            stack.enter_context(
                mock.patch.object(WORKER, "load_state", side_effect=load_state)
            )
            stack.enter_context(
                mock.patch.object(WORKER, "image_for_generator", side_effect=image_for)
            )
            stack.enter_context(
                mock.patch.object(WORKER, "write_state", side_effect=write_state)
            )
            stack.enter_context(mock.patch.object(WORKER, "datetime", FixedDatetime))
            stack.enter_context(
                mock.patch.object(WORKER.subprocess, "run", side_effect=run)
            )
            try:
                record = WORKER.render_once(args, self.state_dir)
                error = None
            except RuntimeError as caught:
                record = None
                error = caught
        return record, error, order, observed, args

    def test_successful_pass_records_stdout_trimmed_stderr_tail_and_command(
        self,
    ) -> None:
        stderr = "".join(f"line {index}\n" for index in range(25))
        record, error, order, observed, args = self.invoke(
            stdout="  progress line\nfinished  \n",
            stderr=stderr,
            concurrency=4,
        )
        output_dir = self.state_dir / "runs" / FIXED_RUN_ID
        self.assertIsNone(error)
        self.assertEqual(
            record,
            {
                "source_commit": self.commit,
                "compiled_generator": self.generator,
                "image_id": self.image_id,
                "output_dir": str(output_dir),
                "returncode": 0,
                "stdout": "progress line\nfinished",
                "stderr_tail": [f"line {index}" for index in range(5, 25)],
            },
        )
        self.assertEqual(
            order,
            [
                "ensure_checkout",
                "predicted",
                "load_state",
                "image_for_generator",
                "write_state",
                "subprocess.run",
            ],
        )
        self.assertEqual(
            observed["command"],
            [
                sys.executable,
                str(self.checkout / "install" / "standing" / "render_ahead.py"),
                self.image_id,
                "--output-dir",
                str(output_dir),
                "--deepwell-container",
                args.deepwell_container,
                "--database-container",
                args.database_container,
                "--concurrency",
                "4",
            ],
        )
        self.assertEqual(
            observed["kwargs"], {"text": True, "capture_output": True, "check": False}
        )

    def test_freeze_flag_is_forwarded_and_blank_output_is_omitted(self) -> None:
        record, error, _, observed, _ = self.invoke(
            stdout=" \n", stderr="\n", freeze=True, concurrency=1
        )
        output_dir = self.state_dir / "runs" / FIXED_RUN_ID
        self.assertIsNone(error)
        self.assertEqual(
            record,
            {
                "source_commit": self.commit,
                "compiled_generator": self.generator,
                "image_id": self.image_id,
                "output_dir": str(output_dir),
                "returncode": 0,
            },
        )
        self.assertNotIn("stdout", record)
        self.assertNotIn("stderr_tail", record)
        self.assertEqual(observed["command"][-1], "--freeze-writer-during-catch-up")
        concurrency_index = observed["command"].index("--concurrency")
        self.assertEqual(observed["command"][concurrency_index + 1], "1")

    def test_nonzero_returncode_raises_with_the_full_record(self) -> None:
        record, error, order, observed, _ = self.invoke(
            stdout="render output\n",
            stderr="failure line\n",
            returncode=3,
        )
        output_dir = self.state_dir / "runs" / FIXED_RUN_ID
        self.assertIsNone(record)
        self.assertIsNotNone(error)
        assert error is not None
        prefix = "render-ahead worker pass failed: "
        self.assertTrue(str(error).startswith(prefix))
        payload = json.loads(str(error)[len(prefix) :])
        self.assertEqual(
            payload,
            {
                "source_commit": self.commit,
                "compiled_generator": self.generator,
                "image_id": self.image_id,
                "output_dir": str(output_dir),
                "returncode": 3,
                "stdout": "render output",
                "stderr_tail": ["failure line"],
            },
        )
        self.assertEqual(order[-1], "subprocess.run")
        self.assertNotIn("--freeze-writer-during-catch-up", observed["command"])

    def test_failure_omits_blank_stdout_and_stderr(self) -> None:
        record, error, order, _, _ = self.invoke(
            stdout="", stderr="   \n", returncode=1
        )
        self.assertIsNone(record)
        self.assertIsNotNone(error)
        assert error is not None
        prefix = "render-ahead worker pass failed: "
        payload = json.loads(str(error)[len(prefix) :])
        self.assertNotIn("stdout", payload)
        self.assertNotIn("stderr_tail", payload)
        self.assertEqual(payload["returncode"], 1)
        self.assertEqual(order[-1], "subprocess.run")


class ParseArgsTest(unittest.TestCase):
    def test_defaults_match_worker_contract(self) -> None:
        with (
            mock.patch.dict(
                os.environ, {"XDG_STATE_HOME": "/synthetic/xdg-state"}, clear=True
            ),
            mock.patch.object(sys, "argv", ["render_ahead_worker.py"]),
        ):
            args = WORKER.parse_args()
        self.assertEqual(args.repository, WORKER.SCRIPT.parents[2])
        self.assertEqual(
            args.state_dir,
            Path("/synthetic/xdg-state") / "wikijump" / "render-ahead-worker",
        )
        self.assertEqual(args.deepwell_container, "wikijump-standing-deepwell-1")
        self.assertEqual(args.database_container, "wikijump-standing-database-1")
        self.assertEqual(args.concurrency, 16)
        self.assertFalse(args.freeze_writer_during_catch_up)
        self.assertEqual(args.interval_seconds, 900.0)
        self.assertFalse(args.once)

    def test_all_arguments_are_parsed(self) -> None:
        argv = [
            "render_ahead_worker.py",
            "--repository",
            "/synthetic/repository",
            "--state-dir",
            "/synthetic/state",
            "--deepwell-container",
            "deepwell",
            "--database-container",
            "database",
            "--concurrency",
            "4",
            "--freeze-writer-during-catch-up",
            "--interval-seconds",
            "2.5",
            "--once",
        ]
        with mock.patch.object(sys, "argv", argv):
            args = WORKER.parse_args()
        self.assertEqual(args.repository, Path("/synthetic/repository"))
        self.assertEqual(args.state_dir, Path("/synthetic/state"))
        self.assertEqual(args.deepwell_container, "deepwell")
        self.assertEqual(args.database_container, "database")
        self.assertEqual(args.concurrency, 4)
        self.assertTrue(args.freeze_writer_during_catch_up)
        self.assertEqual(args.interval_seconds, 2.5)
        self.assertTrue(args.once)

    def test_positive_boundaries_are_accepted(self) -> None:
        argv = [
            "render_ahead_worker.py",
            "--concurrency",
            "1",
            "--interval-seconds",
            "1",
        ]
        with mock.patch.object(sys, "argv", argv):
            args = WORKER.parse_args()
        self.assertEqual(args.concurrency, 1)
        self.assertEqual(args.interval_seconds, 1.0)

    def test_non_positive_concurrency_or_interval_is_rejected(self) -> None:
        base = ["render_ahead_worker.py", "--state-dir", "/synthetic/state"]
        cases = (
            ("--concurrency", "0"),
            ("--concurrency", "-2"),
            ("--interval-seconds", "0"),
            ("--interval-seconds", "0.5"),
            ("--interval-seconds", "-10"),
        )
        for extra in cases:
            with (
                self.subTest(extra=extra),
                mock.patch.object(sys, "argv", base + list(extra)),
                self.assertRaisesRegex(
                    ValueError, "concurrency and interval must be positive"
                ),
            ):
                WORKER.parse_args()


class MainLoopTest(unittest.TestCase):
    def make_args(self, state_dir: Path, *, once: bool) -> argparse.Namespace:
        return argparse.Namespace(state_dir=state_dir, once=once, interval_seconds=7.5)

    def test_once_success_creates_state_dir_prints_record_and_returns_zero(
        self,
    ) -> None:
        with tempfile.TemporaryDirectory() as directory:
            state_dir = Path(directory) / "nested" / "state"
            args = self.make_args(state_dir, once=True)
            record = {"source_commit": "c" * 40, "returncode": 0}
            output = io.StringIO()
            with (
                mock.patch.object(WORKER, "parse_args", return_value=args),
                mock.patch.object(
                    WORKER, "render_once", return_value=record
                ) as render_once,
                mock.patch.object(WORKER.time, "sleep") as sleep,
                contextlib.redirect_stdout(output),
            ):
                code = WORKER.main()
            self.assertEqual(code, 0)
            self.assertTrue(state_dir.is_dir())
            self.assertEqual(stat.S_IMODE(state_dir.stat().st_mode), 0o700)
            render_once.assert_called_once_with(args, state_dir)
            sleep.assert_not_called()
            self.assertEqual(
                output.getvalue(),
                json.dumps({"status": "pass", **record}, sort_keys=True) + "\n",
            )

    def test_once_failure_prints_error_and_returns_one(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            state_dir = Path(directory) / "state"
            args = self.make_args(state_dir, once=True)
            output = io.StringIO()
            with (
                mock.patch.object(WORKER, "parse_args", return_value=args),
                mock.patch.object(
                    WORKER, "render_once", side_effect=RuntimeError("boom")
                ) as render_once,
                mock.patch.object(WORKER.time, "sleep") as sleep,
                contextlib.redirect_stdout(output),
            ):
                code = WORKER.main()
            self.assertEqual(code, 1)
            render_once.assert_called_once_with(args, state_dir)
            sleep.assert_not_called()
            self.assertEqual(
                output.getvalue(),
                json.dumps({"status": "fail", "error": "boom"}, sort_keys=True) + "\n",
            )

    def test_continuous_mode_retries_after_failure_and_sleeps_between_passes(
        self,
    ) -> None:
        with tempfile.TemporaryDirectory() as directory:
            state_dir = Path(directory) / "state"
            args = self.make_args(state_dir, once=False)
            calls = []
            sleeps = []

            def render_once(observed_args, observed_state_dir):
                calls.append((observed_args, observed_state_dir))
                if len(calls) == 1:
                    raise RuntimeError("transient")
                return {"source_commit": "c" * 40, "returncode": 0}

            def sleep(seconds):
                sleeps.append(seconds)
                if len(sleeps) == 2:
                    raise KeyboardInterrupt

            output = io.StringIO()
            with (
                mock.patch.object(WORKER, "parse_args", return_value=args),
                mock.patch.object(WORKER, "render_once", side_effect=render_once),
                mock.patch.object(WORKER.time, "sleep", side_effect=sleep),
                contextlib.redirect_stdout(output),
                self.assertRaises(KeyboardInterrupt),
            ):
                WORKER.main()
            self.assertEqual(calls, [(args, state_dir), (args, state_dir)])
            self.assertEqual(sleeps, [7.5, 7.5])
            expected = (
                json.dumps({"status": "fail", "error": "transient"}, sort_keys=True)
                + "\n"
                + json.dumps(
                    {
                        "status": "pass",
                        "source_commit": "c" * 40,
                        "returncode": 0,
                    },
                    sort_keys=True,
                )
                + "\n"
            )
            self.assertEqual(output.getvalue(), expected)


class VolumeContractTest(unittest.TestCase):
    def test_project_name_and_durable_volumes_are_canonical(self) -> None:
        self.assertEqual(VOLUME_CONTRACT.PROJECT_NAME, "wikijump-standing")
        self.assertEqual(
            VOLUME_CONTRACT.DURABLE_VOLUMES,
            {
                "database": "wikijump-standing-postgres-data",
                "files": "wikijump-standing-files-data",
                "cache": "wikijump-standing-cache-data",
            },
        )
        for role, volume in VOLUME_CONTRACT.DURABLE_VOLUMES.items():
            with self.subTest(role=role):
                self.assertTrue(volume.startswith(f"{VOLUME_CONTRACT.PROJECT_NAME}-"))

    def test_legacy_volumes_are_distinct_runtime50x_identities(self) -> None:
        self.assertEqual(
            VOLUME_CONTRACT.LEGACY_VOLUMES,
            {
                "database": "runtime50x-postgres-data",
                "files": "runtime50x-files-data",
                "cache": "runtime50x-cache-data",
            },
        )
        self.assertEqual(
            set(VOLUME_CONTRACT.LEGACY_VOLUMES),
            set(VOLUME_CONTRACT.DURABLE_VOLUMES),
        )
        for role, volume in VOLUME_CONTRACT.LEGACY_VOLUMES.items():
            with self.subTest(role=role):
                self.assertTrue(volume.startswith("runtime50x-"))
                self.assertNotEqual(volume, VOLUME_CONTRACT.DURABLE_VOLUMES[role])

    def test_caddy_volumes_and_role_map_agree(self) -> None:
        self.assertEqual(
            VOLUME_CONTRACT.CADDY_VOLUMES,
            ("local-caddy-data", "local-caddy-config"),
        )
        self.assertEqual(
            VOLUME_CONTRACT.CADDY_VOLUME_MAP,
            {
                "caddy-data": "local-caddy-data",
                "caddy-config": "local-caddy-config",
            },
        )
        self.assertEqual(
            tuple(VOLUME_CONTRACT.CADDY_VOLUME_MAP.values()),
            VOLUME_CONTRACT.CADDY_VOLUMES,
        )

    def test_protected_and_persistent_volume_groups(self) -> None:
        self.assertEqual(
            VOLUME_CONTRACT.PROTECTED_VOLUMES,
            tuple(VOLUME_CONTRACT.DURABLE_VOLUMES.values()),
        )
        self.assertEqual(
            VOLUME_CONTRACT.PERSISTENT_VOLUMES,
            (
                *VOLUME_CONTRACT.PROTECTED_VOLUMES,
                *VOLUME_CONTRACT.CADDY_VOLUMES,
            ),
        )
        self.assertEqual(len(VOLUME_CONTRACT.PERSISTENT_VOLUMES), 5)
        self.assertEqual(
            len(set(VOLUME_CONTRACT.PERSISTENT_VOLUMES)),
            len(VOLUME_CONTRACT.PERSISTENT_VOLUMES),
        )
        for caddy in VOLUME_CONTRACT.CADDY_VOLUMES:
            with self.subTest(caddy=caddy):
                self.assertNotIn(caddy, VOLUME_CONTRACT.PROTECTED_VOLUMES)
        for legacy in VOLUME_CONTRACT.LEGACY_VOLUMES.values():
            with self.subTest(legacy=legacy):
                self.assertNotIn(legacy, VOLUME_CONTRACT.PERSISTENT_VOLUMES)

    def test_archive_volumes_include_every_persistent_volume_and_role(self) -> None:
        self.assertEqual(
            VOLUME_CONTRACT.ARCHIVE_VOLUMES,
            {
                "database": "wikijump-standing-postgres-data",
                "files": "wikijump-standing-files-data",
                "cache": "wikijump-standing-cache-data",
                "caddy-data": "local-caddy-data",
                "caddy-config": "local-caddy-config",
            },
        )
        self.assertEqual(
            VOLUME_CONTRACT.ARCHIVE_ROLES, tuple(VOLUME_CONTRACT.ARCHIVE_VOLUMES)
        )
        self.assertEqual(
            VOLUME_CONTRACT.ARCHIVE_ROLES,
            ("database", "files", "cache", "caddy-data", "caddy-config"),
        )
        self.assertEqual(
            set(VOLUME_CONTRACT.ARCHIVE_VOLUMES.values()),
            set(VOLUME_CONTRACT.PERSISTENT_VOLUMES),
        )
        for legacy in VOLUME_CONTRACT.LEGACY_VOLUMES.values():
            with self.subTest(legacy=legacy):
                self.assertNotIn(legacy, VOLUME_CONTRACT.ARCHIVE_VOLUMES.values())

    def test_all_known_volume_identities_are_unique(self) -> None:
        identities = (
            *VOLUME_CONTRACT.DURABLE_VOLUMES.values(),
            *VOLUME_CONTRACT.LEGACY_VOLUMES.values(),
            *VOLUME_CONTRACT.CADDY_VOLUMES,
        )
        self.assertEqual(len(identities), 8)
        self.assertEqual(len(set(identities)), len(identities))

    def test_service_destinations_cover_every_durable_role_with_absolute_paths(
        self,
    ) -> None:
        self.assertEqual(
            VOLUME_CONTRACT.SERVICE_DESTINATIONS,
            {
                "database": "/var/lib/postgresql/data",
                "files": "/data",
                "cache": "/data",
            },
        )
        self.assertEqual(
            set(VOLUME_CONTRACT.SERVICE_DESTINATIONS),
            set(VOLUME_CONTRACT.DURABLE_VOLUMES),
        )
        for role, destination in VOLUME_CONTRACT.SERVICE_DESTINATIONS.items():
            with self.subTest(role=role):
                self.assertTrue(destination.startswith("/"))


if __name__ == "__main__":
    unittest.main()
