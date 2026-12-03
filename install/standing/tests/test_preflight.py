from __future__ import annotations

import os
from pathlib import Path
import sys
import tempfile
import unittest
from types import SimpleNamespace
from unittest import mock

sys.path.insert(0, str(Path(__file__).parents[1]))
import preflight  # noqa: E402
import promote  # noqa: E402


class PreflightChecksTest(unittest.TestCase):
    def test_source_build_inputs_clean_rejects_untracked_build_files(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            fake_out = SimpleNamespace(stdout="README-temp.md\ndeepwell/src/stray.rs\n")
            with mock.patch.object(preflight.subprocess, "run", return_value=fake_out):
                with self.assertRaisesRegex(RuntimeError, "deepwell/src/stray.rs"):
                    preflight.check_source_build_inputs_clean(root)

    def test_source_build_inputs_clean_ignores_non_build_untracked_files(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            fake_out = SimpleNamespace(stdout="notes.txt\ndocs/draft.md\n")
            with mock.patch.object(preflight.subprocess, "run", return_value=fake_out):
                preflight.check_source_build_inputs_clean(root)

    def test_standing_containers_ready_checks_running_unpaused_and_caddy_tmp(self) -> None:
        rows = [
            {"name": name, "running": True, "paused": False}
            for name in preflight.STANDING_CONTAINERS
        ]
        self.assertEqual(
            preflight.check_standing_containers_ready(
                inspect_fn=lambda _: rows,
                exec_fn=lambda *_: 0,
            ),
            len(preflight.STANDING_CONTAINERS),
        )

        rows_paused = list(rows)
        rows_paused[0] = {"name": preflight.STANDING_CONTAINERS[0], "running": True, "paused": True}
        with self.assertRaisesRegex(RuntimeError, preflight.STANDING_CONTAINERS[0]):
            preflight.check_standing_containers_ready(
                inspect_fn=lambda _: rows_paused,
                exec_fn=lambda *_: 0,
            )

        with self.assertRaisesRegex(RuntimeError, "caddy.*/tmp"):
            preflight.check_standing_containers_ready(
                inspect_fn=lambda _: rows,
                exec_fn=lambda *_: 1,
            )

    def test_disk_space_floor_accounts_for_one_rehearsal_db_clone(self) -> None:
        fake_du = lambda _: SimpleNamespace(free=20 * preflight.GIB)  # noqa: E731
        res = preflight.check_disk_space_floor(
            Path("."),
            rehearse=False,
            db_volume_bytes=15 * preflight.GIB,
            min_free_gib=10.0,
            disk_usage_fn=fake_du,
        )
        self.assertEqual(res["required_gib"], 10.0)

        res = preflight.check_disk_space_floor(
            Path("."),
            rehearse=True,
            db_volume_bytes=15 * preflight.GIB,
            min_free_gib=10.0,
            disk_usage_fn=fake_du,
        )
        self.assertEqual(res["required_gib"], 19.0)

        low_du = lambda _: SimpleNamespace(free=18 * preflight.GIB)  # noqa: E731
        with self.assertRaisesRegex(RuntimeError, "insufficient disk space"):
            preflight.check_disk_space_floor(
                Path("."),
                rehearse=True,
                db_volume_bytes=15 * preflight.GIB,
                min_free_gib=10.0,
                disk_usage_fn=low_du,
            )

        chain = preflight.check_disk_space_floor(
            Path("."),
            rehearse=True,
            db_volume_bytes=15 * preflight.GIB,
            min_free_gib=10.0,
            database_copy="backup-chain",
            disk_usage_fn=fake_du,
        )
        self.assertEqual(chain["required_gib"], 10.0)

    def test_migrations_consistent_catches_invalid_empty_duplicate_and_failed(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            mig = root / "deepwell" / "migrations"
            mig.mkdir(parents=True)
            (mig / "20261201000001_init.sql").write_text("SELECT 1;\n", encoding="utf-8")
            self.assertEqual(preflight.check_migrations_consistent(root, []), 1)

            with self.assertRaisesRegex(RuntimeError, "failed _sqlx_migrations"):
                preflight.check_migrations_consistent(
                    root,
                    ["deepwell/migrations/20261201000001_init.sql"],
                    failed_versions={20261201000001},
                )

            (mig / "20261201000002_empty.sql").write_text("   \n", encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "empty migration"):
                preflight.check_migrations_consistent(root, [])

    def test_config_and_env_portability_validates_toml_and_image_ids(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory) / "src"
            home = Path(directory) / "home"
            (root / "install" / "prod" / "deepwell").mkdir(parents=True)
            (root / "install" / "prod" / "deepwell" / "config.toml").write_text(
                "[ftml]\nrender-timeout-ms = 2000\n", encoding="utf-8"
            )
            home.mkdir()
            valid_id = "sha256:" + "a" * 64
            (home / ".env").write_text(
                "\n".join(
                    f"STANDING_{r.upper()}_IMAGE={valid_id}"
                    for r in ("database", "files", "cache", "caddy", "deepwell", "framerail", "wws")
                )
                + "\n",
                encoding="utf-8",
            )
            preflight.check_config_and_env_portability(root, home)

            (home / ".env").write_text("STANDING_DEEPWELL_IMAGE=not-a-digest\n", encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "STANDING_"):
                preflight.check_config_and_env_portability(root, home)

    def test_db_preflight_uses_container_credentials_and_tcp_url(self) -> None:
        size = SimpleNamespace(stdout="12345\n")
        failed = SimpleNamespace(stdout="20261201000001\n20261202000002\n")
        volume = SimpleNamespace(stdout="700\t/var/lib/postgresql/data\n")
        with mock.patch.object(preflight.subprocess, "run", side_effect=[size, failed, volume]) as run:
            result = preflight.query_standing_db_preflight("database-container")

        self.assertEqual(result, (12345, 700 * 1024, {20261201000001, 20261202000002}))
        self.assertEqual(run.call_count, 3)
        self.assertEqual(
            run.call_args_list[-1].args[0],
            ["docker", "exec", "database-container", "du", "-sk", "/var/lib/postgresql/data"],
        )
        expected_shell = (
            'PGPASSWORD="$POSTGRES_PASSWORD" exec psql '
            '"postgresql://$POSTGRES_USER@127.0.0.1/$POSTGRES_DB" '
            '-At -v ON_ERROR_STOP=1 -c "$1"'
        )
        queries = []
        for call in run.call_args_list[:2]:
            cmd = call.args[0]
            self.assertEqual(
                cmd[:6],
                ["docker", "exec", "database-container", "sh", "-c", expected_shell],
            )
            self.assertEqual(cmd[6], "sh")
            queries.append(cmd[7])
            self.assertEqual(
                call.kwargs,
                {"check": True, "capture_output": True, "text": True},
            )
        self.assertEqual(
            queries,
            [
                "SELECT pg_database_size(current_database());",
                "SELECT version FROM _sqlx_migrations WHERE NOT success;",
            ],
        )

    def test_promote_runs_preflight_before_build_or_clone(self) -> None:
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
                '{"schema":"' + promote.BROWSER_REFERENCE_SCHEMA + '",'
                '"live_completion_policy":"p.json","live_reference_ledger":"ledger.json",'
                '"source_response_cache_dir":"/c","source_response_cache_identity":"c1",'
                '"browser_executable":"/usr/bin/chrome","candidate_public_port":18560}',
                encoding="utf-8",
            )
            (home / ".env").write_text("", encoding="utf-8")
            args = SimpleNamespace(
                browser_reference=ref_dir,
                rehearse="auto",
                health_timeout_seconds=60,
                min_free_gib=10.0,
                database_copy="backup-chain",
                database_copy_fallback="online-parallel",
            )
            identity = {"wikijump_sha": "a" * 40, "standing_sha": "b" * 40, "ftml_sha": "c" * 40}
            stages = promote.Stages()
            with mock.patch.object(promote, "changed_paths", return_value=[]), \
                    mock.patch.object(promote, "applied_migration_versions", return_value=set()), \
                    mock.patch.object(promote.refresh, "expected_compiled_generator", return_value="g1"), \
                    mock.patch.object(promote, "saved_page_staleness", return_value=0), \
                    mock.patch.object(promote, "applied_migration_versions", return_value=set()), \
                    mock.patch.object(promote, "standing_serving_images", return_value={}), \
                    mock.patch.object(promote, "serving_images_will_change", return_value=True), \
                    mock.patch.object(promote.preflight, "run_preflight", side_effect=RuntimeError("preflight stop")), \
                    mock.patch.object(promote, "run_logged") as run_logged, \
                    mock.patch.object(promote, "clone_standing_database") as clone_db:
                with self.assertRaisesRegex(RuntimeError, "preflight stop"):
                    promote.promote(
                        args,
                        root,
                        home,
                        root / "override.yaml",
                        identity,
                        evidence,
                        stages,
                    )
            run_logged.assert_not_called()
            clone_db.assert_not_called()


if __name__ == "__main__":
    unittest.main()
