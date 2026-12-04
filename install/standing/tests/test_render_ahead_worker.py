from __future__ import annotations

import importlib.util
import json
from pathlib import Path
import tempfile
import unittest
from unittest import mock


SCRIPT = Path(__file__).parents[1] / "render_ahead_worker.py"
SPEC = importlib.util.spec_from_file_location("standing_render_ahead_worker", SCRIPT)
assert SPEC is not None and SPEC.loader is not None
WORKER = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(WORKER)


class RenderAheadWorkerTest(unittest.TestCase):
    def test_predicts_the_exact_compiled_generator_shape(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "deepwell" / "src" / "services" / "render").mkdir(parents=True)
            (root / "deepwell" / "Cargo.lock").write_text(
                '[[package]]\nname = "other"\nversion = "0"\n\n'
                '[[package]]\nname = "ftml"\nversion = "1.42.1+roku.20261123.31"\n'
                'source = "git+https://example.invalid/ftml?rev=0123456789012345678901234567890123456789#0123456789012345678901234567890123456789"\n',
                encoding="utf-8",
            )
            (root / "deepwell" / "src" / "services" / "render" / "generator.rs").write_text(
                "pub const DEEPWELL_RENDERER_EPOCH: u32 = 55;\n", encoding="utf-8"
            )
            self.assertEqual(
                WORKER.predicted_compiled_generator(root),
                "ftml v1.42.1+roku.20261123.31; "
                "ftml-git/0123456789012345678901234567890123456789; deepwell-render/v55",
            )

    def test_worker_state_round_trip_and_bad_state_fallback(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            state_dir = Path(directory)
            state = {"schema": WORKER.STATE_SCHEMA, "images": {"g": {"image_id": "sha256:" + "0" * 64}}}
            WORKER.write_state(state_dir, state)
            self.assertEqual(WORKER.load_state(state_dir), state)
            WORKER.state_path(state_dir).write_text("not json", encoding="utf-8")
            self.assertEqual(WORKER.load_state(state_dir), {"schema": WORKER.STATE_SCHEMA, "images": {}})

    def test_cached_generator_image_is_reused_only_when_present(self) -> None:
        image = "sha256:" + "1" * 64
        state = {"schema": WORKER.STATE_SCHEMA, "images": {"g": {"image_id": image, "source_commit": "commit"}}}
        with mock.patch.object(WORKER, "docker_image_present", return_value=True), mock.patch.object(
            WORKER, "build_deepwell_image", side_effect=AssertionError("must not rebuild")
        ):
            self.assertEqual(WORKER.image_for_generator(Path("/unused"), "commit", "g", state), image)
        with mock.patch.object(WORKER, "docker_image_present", return_value=False), mock.patch.object(
            WORKER, "build_deepwell_image", return_value="sha256:" + "2" * 64
        ):
            self.assertEqual(
                WORKER.image_for_generator(Path("/unused"), "commit", "g", state),
                "sha256:" + "2" * 64,
            )
            self.assertEqual(state["images"]["g"]["source_commit"], "commit")

    def test_build_requires_one_immutable_image_id(self) -> None:
        with mock.patch.object(WORKER, "run", return_value='{"image_id":"not-an-image"}\n'):
            with self.assertRaisesRegex(RuntimeError, "immutable image ID"):
                WORKER.build_deepwell_image(Path("/unused"))


if __name__ == "__main__":
    unittest.main()
