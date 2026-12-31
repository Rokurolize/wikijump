from __future__ import annotations

import contextlib
import datetime as dt
import hashlib
import io
import json
import stat
import sys
import tempfile
import unittest
from dataclasses import asdict
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

STANDING_DIR = Path(__file__).resolve().parent.parent
if str(STANDING_DIR) not in sys.path:
    sys.path.insert(0, str(STANDING_DIR))

import scheduled_backup as sb


def make_record(
    backup_id: str,
    *,
    tier: str = "daily",
    created_at: str = "2026-12-10T03:30:00+00:00",
    **overrides: object,
) -> sb.BackupRecord:
    values: dict[str, object] = {
        "schema": sb.SCHEMA,
        "backup_id": backup_id,
        "tier": tier,
        "created_at": created_at,
        "database_dump_file": "deepwell.pgdump",
        "database_dump_sha256": "0" * 64,
        "database_dump_bytes": 4,
    }
    values.update(overrides)
    return sb.BackupRecord(**values)


def write_backup_directory(
    root: Path,
    directory_name: str,
    record: sb.BackupRecord,
    dump_bytes: bytes = b"PGDMP",
) -> Path:
    backup_dir = root / directory_name
    backup_dir.mkdir(parents=True, exist_ok=True)
    dump_path = backup_dir / record.database_dump_file
    dump_path.write_bytes(dump_bytes)
    payload = asdict(record)
    payload["database_dump_sha256"] = sb.sha256_file(dump_path)
    payload["database_dump_bytes"] = len(dump_bytes)
    sb.write_json_atomic(backup_dir / "manifest.json", payload)
    return backup_dir


def fake_subprocess_run(
    calls: list[tuple[list[str], dict[str, object]]],
    *,
    dump_bytes: bytes = b"PGDMP-DATA",
    dump_returncode: int = 0,
    dump_stderr: bytes = b"",
    upload_returncode: int = 0,
    upload_stderr: str = "",
):
    def run(cmd: list[str], **kwargs: object) -> SimpleNamespace:
        calls.append((cmd, kwargs))
        if cmd[0] == "docker":
            if dump_returncode == 0:
                kwargs["stdout"].write(dump_bytes)
            return SimpleNamespace(returncode=dump_returncode, stderr=dump_stderr)
        return SimpleNamespace(
            returncode=upload_returncode,
            stderr=upload_stderr,
            stdout="",
        )

    return run


class RetentionPolicyAndTierTests(unittest.TestCase):
    def test_retention_policy_limits_and_floor(self) -> None:
        policy = sb.RetentionPolicy(keep_daily=7, keep_weekly=4, keep_monthly=12)
        self.assertEqual(policy.limit_for("daily"), 7)
        self.assertEqual(policy.limit_for("weekly"), 4)
        self.assertEqual(policy.limit_for("monthly"), 12)

        floored = sb.RetentionPolicy(keep_daily=0, keep_weekly=-3, keep_monthly=1)
        self.assertEqual(floored.limit_for("daily"), 1)
        self.assertEqual(floored.limit_for("weekly"), 1)
        self.assertEqual(floored.limit_for("monthly"), 1)

        with self.assertRaisesRegex(ValueError, "hourly"):
            policy.limit_for("hourly")

    def test_default_retention_policy_matches_documented_counts(self) -> None:
        policy = sb.RetentionPolicy()
        self.assertEqual(policy.keep_daily, 7)
        self.assertEqual(policy.keep_weekly, 4)
        self.assertEqual(policy.keep_monthly, 12)

    def test_classify_backup_tier_converts_to_utc_before_classifying(self) -> None:
        local_monday = dt.datetime(
            2026,
            12,
            7,
            1,
            0,
            tzinfo=dt.timezone(dt.timedelta(hours=2)),
        )
        self.assertEqual(sb.classify_backup_tier(local_monday), "weekly")

        local_dec_first = dt.datetime(
            2026,
            11,
            30,
            23,
            30,
            tzinfo=dt.timezone(dt.timedelta(hours=-5)),
        )
        self.assertEqual(sb.classify_backup_tier(local_dec_first), "monthly")

    def test_classify_backup_tier_prioritizes_first_of_month_over_sunday(self) -> None:
        first_on_sunday = dt.datetime(2026, 11, 1, 12, 0, tzinfo=dt.UTC)
        self.assertEqual(first_on_sunday.weekday(), 6)
        self.assertEqual(sb.classify_backup_tier(first_on_sunday), "monthly")

    def test_classify_backup_tier_saturday_and_sunday_and_plain_daily(self) -> None:
        saturday = dt.datetime(2026, 12, 5, 23, 59, tzinfo=dt.UTC)
        sunday = dt.datetime(2026, 12, 6, 0, 0, tzinfo=dt.UTC)
        self.assertEqual(sb.classify_backup_tier(saturday), "daily")
        self.assertEqual(sb.classify_backup_tier(sunday), "weekly")

    def test_utc_now_returns_timezone_aware_utc_timestamp(self) -> None:
        before = dt.datetime.now(dt.UTC)
        value = sb.utc_now()
        after = dt.datetime.now(dt.UTC)
        self.assertEqual(value.tzinfo, dt.UTC)
        self.assertLessEqual(before, value)
        self.assertLessEqual(value, after)


class HashAndAtomicJsonTests(unittest.TestCase):
    def test_sha256_file_matches_known_digests(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "payload"
            path.write_bytes(b"")
            self.assertEqual(
                sb.sha256_file(path),
                hashlib.sha256(b"").hexdigest(),
            )
            path.write_bytes(b"abc")
            self.assertEqual(
                sb.sha256_file(path),
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            )

    def test_sha256_file_reads_multiple_chunks(self) -> None:
        data = b"a" * (8 * 1024 * 1024) + b"tail"
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "large"
            path.write_bytes(data)
            self.assertEqual(sb.sha256_file(path), hashlib.sha256(data).hexdigest())

    def test_write_json_atomic_creates_sorted_private_file_and_cleans_temp(
        self,
    ) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            path = root / "nested" / "deep" / "manifest.json"
            sb.write_json_atomic(path, {"b": [2], "a": 1})

            self.assertEqual(
                path.read_text(encoding="utf-8"),
                '{\n  "a": 1,\n  "b": [\n    2\n  ]\n}\n',
            )
            self.assertEqual(stat.S_IMODE(path.stat().st_mode), 0o600)
            self.assertEqual(
                [entry.name for entry in path.parent.iterdir()],
                ["manifest.json"],
            )

    def test_write_json_atomic_overwrites_existing_file_secretly(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            path = root / "manifest.json"
            path.write_text("old", encoding="utf-8")
            path.chmod(0o644)

            sb.write_json_atomic(path, {"value": "new"})

            self.assertEqual(
                path.read_text(encoding="utf-8"),
                '{\n  "value": "new"\n}\n',
            )
            self.assertEqual(stat.S_IMODE(path.stat().st_mode), 0o600)
            self.assertEqual(
                [entry.name for entry in root.iterdir()], ["manifest.json"]
            )

    def test_write_json_atomic_cleans_temp_file_on_failure_and_keeps_existing(
        self,
    ) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            path = root / "manifest.json"
            path.write_text("original", encoding="utf-8")

            with (
                mock.patch.object(sb.json, "dump", side_effect=OSError("disk full")),
                self.assertRaisesRegex(OSError, "disk full"),
            ):
                sb.write_json_atomic(path, {"value": "new"})

            self.assertEqual(path.read_text(encoding="utf-8"), "original")
            self.assertEqual(
                [entry.name for entry in root.iterdir()], ["manifest.json"]
            )


class CommandBuilderTests(unittest.TestCase):
    def test_build_pg_dump_command_defaults_and_overrides(self) -> None:
        self.assertEqual(
            sb.build_pg_dump_command(),
            [
                "docker",
                "exec",
                "wikijump-standing-database-1",
                "pg_dump",
                "--username",
                "postgres",
                "--format=custom",
                "--no-owner",
                "--no-acl",
                "deepwell",
            ],
        )
        self.assertEqual(
            sb.build_pg_dump_command(
                container="db-container",
                db_user="backup_user",
                db_name="wiki_db",
            ),
            [
                "docker",
                "exec",
                "db-container",
                "pg_dump",
                "--username",
                "backup_user",
                "--format=custom",
                "--no-owner",
                "--no-acl",
                "wiki_db",
            ],
        )

    def test_glacier_config_defaults(self) -> None:
        config = sb.GlacierArchiveConfig(bucket="archive-bucket")
        self.assertEqual(config.prefix, "wikijump/backups")
        self.assertEqual(config.storage_class, "DEEP_ARCHIVE")
        self.assertEqual(config.object_lock_mode, "GOVERNANCE")
        self.assertEqual(config.object_lock_days, 365)

    def test_glacier_upload_command_rejects_unknown_storage_class(self) -> None:
        config = sb.GlacierArchiveConfig(
            bucket="archive-bucket",
            storage_class="DEEP_FREEZE",
        )
        with self.assertRaisesRegex(ValueError, "DEEP_FREEZE"):
            sb.build_glacier_upload_command(
                Path("/tmp/deepwell.pgdump"),
                tier="monthly",
                backup_id="20261201T033000Z-monthly",
                config=config,
                now=dt.datetime(2026, 12, 1, 3, 30, tzinfo=dt.UTC),
            )

    def test_glacier_upload_command_without_object_lock_and_trimmed_prefix(
        self,
    ) -> None:
        config = sb.GlacierArchiveConfig(
            bucket="archive-bucket",
            prefix="/nested/prod/",
            storage_class="STANDARD_IA",
            object_lock_mode=None,
        )
        cmd, uri = sb.build_glacier_upload_command(
            Path("/tmp/backups/deepwell.pgdump"),
            tier="weekly",
            backup_id="20261206T033000Z-weekly",
            config=config,
            now=dt.datetime(2026, 12, 6, 3, 30, tzinfo=dt.UTC),
        )
        self.assertEqual(
            uri,
            "s3://archive-bucket/nested/prod/weekly/"
            "20261206T033000Z-weekly/deepwell.pgdump",
        )
        self.assertEqual(
            cmd,
            [
                "aws",
                "s3api",
                "put-object",
                "--bucket",
                "archive-bucket",
                "--key",
                "nested/prod/weekly/20261206T033000Z-weekly/deepwell.pgdump",
                "--body",
                "/tmp/backups/deepwell.pgdump",
                "--storage-class",
                "STANDARD_IA",
            ],
        )

    def test_glacier_upload_command_converts_lock_date_to_utc_and_accepts_all_classes(
        self,
    ) -> None:
        now = dt.datetime(
            2026,
            12,
            31,
            23,
            30,
            tzinfo=dt.timezone(dt.timedelta(hours=-5)),
        )
        for storage_class in sb.VALID_STORAGE_CLASSES:
            with self.subTest(storage_class=storage_class):
                config = sb.GlacierArchiveConfig(
                    bucket="archive-bucket",
                    storage_class=storage_class,
                    object_lock_mode="COMPLIANCE",
                    object_lock_days=30,
                )
                cmd, _ = sb.build_glacier_upload_command(
                    Path("/tmp/deepwell.pgdump"),
                    tier="monthly",
                    backup_id="backup-1",
                    config=config,
                    now=now,
                )
                self.assertIn(storage_class, cmd)
                retain_index = cmd.index("--object-lock-retain-until-date") + 1
                self.assertEqual(cmd[retain_index], "2027-01-31T04:30:00Z")

    def test_glacier_upload_command_clamps_lock_days_to_one(self) -> None:
        for days in (0, -10):
            with self.subTest(days=days):
                config = sb.GlacierArchiveConfig(
                    bucket="archive-bucket",
                    object_lock_mode="GOVERNANCE",
                    object_lock_days=days,
                )
                cmd, _ = sb.build_glacier_upload_command(
                    Path("/tmp/deepwell.pgdump"),
                    tier="monthly",
                    backup_id="backup-1",
                    config=config,
                    now=dt.datetime(2026, 12, 1, 3, 30, tzinfo=dt.UTC),
                )
                retain_index = cmd.index("--object-lock-retain-until-date") + 1
                self.assertEqual(cmd[retain_index], "2026-12-02T03:30:00Z")

    def test_glacier_upload_command_omits_lock_for_empty_mode(self) -> None:
        config = sb.GlacierArchiveConfig(
            bucket="archive-bucket",
            object_lock_mode="",
        )
        cmd, _ = sb.build_glacier_upload_command(
            Path("/tmp/deepwell.pgdump"),
            tier="monthly",
            backup_id="backup-1",
            config=config,
            now=dt.datetime(2026, 12, 1, 3, 30, tzinfo=dt.UTC),
        )
        self.assertNotIn("--object-lock-mode", cmd)
        self.assertNotIn("--object-lock-retain-until-date", cmd)


class RecordManifestTests(unittest.TestCase):
    def test_backup_record_optional_field_defaults(self) -> None:
        record = sb.BackupRecord(
            schema=sb.SCHEMA,
            backup_id="backup-1",
            tier="daily",
            created_at="2026-12-10T03:30:00+00:00",
            database_dump_file="deepwell.pgdump",
            database_dump_sha256="0" * 64,
            database_dump_bytes=4,
        )
        self.assertIsNone(record.archive_uri)
        self.assertIsNone(record.archive_storage_class)
        self.assertFalse(record.protected)

    def test_load_backup_records_handles_missing_and_non_directory_root(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            self.assertEqual(sb.load_backup_records(root / "missing"), [])
            file_root = root / "not-a-directory"
            file_root.write_text("x", encoding="utf-8")
            self.assertEqual(sb.load_backup_records(file_root), [])
            self.assertEqual(sb.load_backup_records(root), [])

    def test_load_backup_records_sorts_skips_other_schemas_and_defaults(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            payload_b = asdict(
                make_record(
                    "backup-b",
                    tier="weekly",
                    created_at="2026-12-06T03:30:00+00:00",
                )
            )
            payload_a = asdict(
                make_record(
                    "backup-a",
                    tier="monthly",
                    created_at="2026-12-01T03:30:00+00:00",
                    archive_uri="s3://archive/monthly/backup-a/deepwell.pgdump",
                    archive_storage_class="DEEP_ARCHIVE",
                    protected=True,
                )
            )
            for name, payload in (("b-dir", payload_b), ("a-dir", payload_a)):
                directory = root / name
                directory.mkdir()
                (directory / "manifest.json").write_text(
                    json.dumps(payload),
                    encoding="utf-8",
                )
            ignored_dir = root / "ignored-schema"
            ignored_dir.mkdir()
            ignored_dir.joinpath("manifest.json").write_text(
                json.dumps({**payload_a, "schema": "other.schema"}),
                encoding="utf-8",
            )
            (root / "no-manifest").mkdir()

            records = sb.load_backup_records(root)

            self.assertEqual(
                [record.backup_id for record in records], ["backup-a", "backup-b"]
            )
            self.assertEqual(
                records[0].archive_uri, "s3://archive/monthly/backup-a/deepwell.pgdump"
            )
            self.assertEqual(records[0].archive_storage_class, "DEEP_ARCHIVE")
            self.assertTrue(records[0].protected)
            self.assertIsNone(records[1].archive_uri)
            self.assertIsNone(records[1].archive_storage_class)
            self.assertFalse(records[1].protected)
            self.assertEqual(records[1].database_dump_bytes, 4)

    def test_verify_backup_record_returns_complete_record(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            record = make_record(
                "backup-a",
                tier="monthly",
                created_at="2026-12-01T03:30:00+00:00",
                archive_uri="s3://archive/backup-a/deepwell.pgdump",
                archive_storage_class="GLACIER_IR",
                protected=True,
            )
            backup_dir = write_backup_directory(root, "backup-a", record, b"PAYLOAD")
            verified = sb.verify_backup_record(backup_dir)
            self.assertEqual(verified.backup_id, "backup-a")
            self.assertEqual(
                verified.archive_uri, "s3://archive/backup-a/deepwell.pgdump"
            )
            self.assertEqual(verified.archive_storage_class, "GLACIER_IR")
            self.assertTrue(verified.protected)
            self.assertEqual(verified.database_dump_bytes, len(b"PAYLOAD"))

    def test_verify_backup_record_reports_missing_manifest(self) -> None:
        with (
            tempfile.TemporaryDirectory() as temporary,
            self.assertRaisesRegex(sb.ScheduledBackupError, "Missing manifest.json"),
        ):
            sb.verify_backup_record(Path(temporary))

    def test_verify_backup_record_reports_missing_dump(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            record = make_record("backup-a")
            backup_dir = root / "backup-a"
            backup_dir.mkdir()
            sb.write_json_atomic(backup_dir / "manifest.json", asdict(record))
            with self.assertRaisesRegex(
                sb.ScheduledBackupError,
                "Missing database dump file",
            ):
                sb.verify_backup_record(backup_dir)

    def test_verify_backup_record_reports_size_mismatch(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            record = make_record("backup-a")
            backup_dir = write_backup_directory(root, "backup-a", record, b"PAYLOAD")
            payload = json.loads(
                (backup_dir / "manifest.json").read_text(encoding="utf-8")
            )
            payload["database_dump_bytes"] = 100
            sb.write_json_atomic(backup_dir / "manifest.json", payload)
            with self.assertRaisesRegex(
                sb.ScheduledBackupError,
                "Size mismatch.*expected 100, got 7",
            ):
                sb.verify_backup_record(backup_dir)

    def test_verify_backup_record_reports_checksum_mismatch_at_same_size(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            record = make_record("backup-a")
            backup_dir = write_backup_directory(root, "backup-a", record, b"PAYLOAD")
            payload = json.loads(
                (backup_dir / "manifest.json").read_text(encoding="utf-8")
            )
            payload["database_dump_sha256"] = "f" * 64
            sb.write_json_atomic(backup_dir / "manifest.json", payload)
            with self.assertRaisesRegex(
                sb.ScheduledBackupError,
                "Checksum mismatch.*expected " + "f" * 64,
            ):
                sb.verify_backup_record(backup_dir)


class RetentionSelectionAndPruningTests(unittest.TestCase):
    def test_select_expired_backups_keeps_small_histories(self) -> None:
        policy = sb.RetentionPolicy(keep_daily=1, keep_weekly=1, keep_monthly=1)
        self.assertEqual(sb.select_expired_backups([], policy), [])
        single = make_record("backup-1")
        self.assertEqual(sb.select_expired_backups([single], policy), [])

    def test_select_expired_backups_ignores_unknown_tiers(self) -> None:
        policy = sb.RetentionPolicy(keep_daily=1, keep_weekly=1, keep_monthly=1)
        records = [
            make_record(
                "backup-1", tier="hourly", created_at="2026-12-01T00:00:00+00:00"
            ),
            make_record(
                "backup-2", tier="hourly", created_at="2026-12-02T00:00:00+00:00"
            ),
        ]
        self.assertEqual(sb.select_expired_backups(records, policy), [])

    def test_select_expired_backups_applies_each_tier_limit_and_skips_protected(
        self,
    ) -> None:
        records = [
            make_record("daily-1", created_at="2026-12-01T00:00:00+00:00"),
            make_record("daily-2", created_at="2026-12-02T00:00:00+00:00"),
            make_record("daily-3", created_at="2026-12-03T00:00:00+00:00"),
            make_record(
                "weekly-1",
                tier="weekly",
                created_at="2026-11-29T00:00:00+00:00",
            ),
            make_record(
                "weekly-2",
                tier="weekly",
                created_at="2026-12-06T00:00:00+00:00",
            ),
            make_record(
                "monthly-1",
                tier="monthly",
                created_at="2026-11-01T00:00:00+00:00",
                protected=True,
            ),
            make_record(
                "monthly-2",
                tier="monthly",
                created_at="2026-12-01T00:00:00+00:00",
            ),
            make_record(
                "other-1",
                tier="hourly",
                created_at="2026-01-01T00:00:00+00:00",
            ),
        ]
        policy = sb.RetentionPolicy(keep_daily=2, keep_weekly=1, keep_monthly=1)
        expired = sb.select_expired_backups(records, policy)
        self.assertEqual(
            [record.backup_id for record in expired], ["daily-1", "weekly-1"]
        )

    def test_select_expired_backups_always_retains_at_least_one_record(self) -> None:
        records = [
            make_record("daily-1", created_at="2026-12-01T00:00:00+00:00"),
            make_record("daily-2", created_at="2026-12-02T00:00:00+00:00"),
            make_record("daily-3", created_at="2026-12-03T00:00:00+00:00"),
        ]
        policy = mock.Mock()
        policy.limit_for.return_value = 0
        expired = sb.select_expired_backups(records, policy)
        self.assertEqual(
            [record.backup_id for record in expired], ["daily-1", "daily-2"]
        )

    def test_prune_expired_backups_dry_run_preserves_directories(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            old = write_backup_directory(
                root,
                "20261201T033000Z-daily",
                make_record(
                    "20261201T033000Z-daily", created_at="2026-12-01T03:30:00+00:00"
                ),
            )
            new = write_backup_directory(
                root,
                "20261202T033000Z-daily",
                make_record(
                    "20261202T033000Z-daily", created_at="2026-12-02T03:30:00+00:00"
                ),
            )
            policy = sb.RetentionPolicy(keep_daily=1, keep_weekly=1, keep_monthly=1)

            pruned = sb.prune_expired_backups(root, policy, dry_run=True)

            self.assertEqual(pruned, ["20261201T033000Z-daily"])
            self.assertTrue(old.is_dir())
            self.assertTrue((old / "manifest.json").is_file())
            self.assertTrue((old / "deepwell.pgdump").is_file())
            self.assertTrue(new.is_dir())

    def test_prune_expired_backups_removes_expired_directories_and_files(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            old = write_backup_directory(
                root,
                "20261201T033000Z-daily",
                make_record(
                    "20261201T033000Z-daily", created_at="2026-12-01T03:30:00+00:00"
                ),
            )
            (old / "extra.log").write_text("stale", encoding="utf-8")
            new = write_backup_directory(
                root,
                "20261202T033000Z-daily",
                make_record(
                    "20261202T033000Z-daily", created_at="2026-12-02T03:30:00+00:00"
                ),
            )
            policy = sb.RetentionPolicy(keep_daily=1, keep_weekly=1, keep_monthly=1)

            pruned = sb.prune_expired_backups(root, policy)

            self.assertEqual(pruned, ["20261201T033000Z-daily"])
            self.assertFalse(old.exists())
            self.assertTrue((new / "manifest.json").is_file())

    def test_prune_expired_backups_handles_missing_root_and_mismatched_backup_id(
        self,
    ) -> None:
        policy = sb.RetentionPolicy(keep_daily=1, keep_weekly=1, keep_monthly=1)
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            self.assertEqual(sb.prune_expired_backups(root / "missing", policy), [])

            write_backup_directory(
                root,
                "newer-dir",
                make_record(
                    "newer-id",
                    created_at="2026-12-02T03:30:00+00:00",
                ),
            )
            stored = write_backup_directory(
                root,
                "stored-dir",
                make_record(
                    "logical-id",
                    created_at="2026-12-01T03:30:00+00:00",
                ),
            )

            pruned = sb.prune_expired_backups(root, policy)

            self.assertEqual(pruned, ["logical-id"])
            self.assertTrue(stored.is_dir())


class ScheduledBackupRunTests(unittest.TestCase):
    def test_run_scheduled_backup_rejects_unknown_tier(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "backups"
            with self.assertRaisesRegex(ValueError, "hourly"):
                sb.run_scheduled_backup(root, tier="hourly", dry_run=True)
            self.assertFalse(root.exists())

    def test_dry_run_auto_classifies_in_utc_without_running_processes(self) -> None:
        now = dt.datetime(
            2026,
            12,
            7,
            1,
            0,
            tzinfo=dt.timezone(dt.timedelta(hours=2)),
        )
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "backups"
            with mock.patch.object(sb.subprocess, "run") as run:
                result = sb.run_scheduled_backup(
                    root, tier="auto", dry_run=True, now=now
                )

            run.assert_not_called()
            self.assertFalse(root.exists())
            self.assertTrue(result["dry_run"])
            self.assertEqual(result["backup_id"], "20261206T230000Z-weekly")
            self.assertEqual(result["tier"], "weekly")
            self.assertEqual(result["pg_dump_command"], sb.build_pg_dump_command())
            self.assertIsNone(result["archive_upload_command"])
            self.assertIsNone(result["archive_uri"])
            self.assertEqual(result["would_prune"], [])

    def test_dry_run_uses_utc_now_and_monthly_archival_plan(self) -> None:
        fixed = dt.datetime(2026, 12, 1, 3, 30, tzinfo=dt.UTC)
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "backups"
            with mock.patch.object(sb, "utc_now", return_value=fixed):
                result = sb.run_scheduled_backup(
                    root,
                    tier="auto",
                    glacier=sb.GlacierArchiveConfig(bucket="archive-bucket"),
                    dry_run=True,
                )

            self.assertEqual(result["backup_id"], "20261201T033000Z-monthly")
            self.assertEqual(result["tier"], "monthly")
            self.assertEqual(
                result["archive_uri"],
                "s3://archive-bucket/wikijump/backups/monthly/"
                "20261201T033000Z-monthly/deepwell.pgdump",
            )
            self.assertEqual(result["archive_upload_command"][0], "aws")
            self.assertIn("DEEP_ARCHIVE", result["archive_upload_command"])
            self.assertFalse(root.exists())

    def test_dry_run_only_plans_uploads_for_archive_tiers(self) -> None:
        fixed = dt.datetime(2026, 12, 10, 3, 30, tzinfo=dt.UTC)
        glacier = sb.GlacierArchiveConfig(bucket="archive-bucket")
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "backups"
            daily = sb.run_scheduled_backup(
                root,
                tier="auto",
                glacier=glacier,
                dry_run=True,
                now=fixed,
            )
            archived_daily = sb.run_scheduled_backup(
                root,
                tier="auto",
                glacier=glacier,
                archive_tiers=("daily",),
                dry_run=True,
                now=fixed,
            )

            self.assertEqual(daily["tier"], "daily")
            self.assertIsNone(daily["archive_upload_command"])
            self.assertIsNone(daily["archive_uri"])
            self.assertEqual(archived_daily["archive_upload_command"][0], "aws")
            self.assertIn("/daily/", archived_daily["archive_uri"])

    def test_dry_run_reports_expired_backups_only_when_pruning_enabled(self) -> None:
        fixed = dt.datetime(2026, 12, 10, 3, 30, tzinfo=dt.UTC)
        policy = sb.RetentionPolicy(keep_daily=1, keep_weekly=1, keep_monthly=1)
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            write_backup_directory(
                root,
                "20261208T033000Z-daily",
                make_record(
                    "20261208T033000Z-daily", created_at="2026-12-08T03:30:00+00:00"
                ),
            )
            write_backup_directory(
                root,
                "20261209T033000Z-daily",
                make_record(
                    "20261209T033000Z-daily", created_at="2026-12-09T03:30:00+00:00"
                ),
            )

            with_prune = sb.run_scheduled_backup(
                root,
                tier="daily",
                policy=policy,
                prune=True,
                dry_run=True,
                now=fixed,
            )
            without_prune = sb.run_scheduled_backup(
                root,
                tier="daily",
                policy=policy,
                prune=False,
                dry_run=True,
                now=fixed,
            )

            self.assertEqual(with_prune["would_prune"], ["20261208T033000Z-daily"])
            self.assertEqual(without_prune["would_prune"], [])
            self.assertTrue((root / "20261208T033000Z-daily").is_dir())

    def test_dry_run_rejects_invalid_glacier_storage_class(self) -> None:
        config = sb.GlacierArchiveConfig(
            bucket="archive-bucket",
            storage_class="NOT_A_CLASS",
        )
        with (
            tempfile.TemporaryDirectory() as temporary,
            self.assertRaisesRegex(ValueError, "NOT_A_CLASS"),
        ):
            sb.run_scheduled_backup(
                Path(temporary),
                tier="monthly",
                glacier=config,
                dry_run=True,
                now=dt.datetime(2026, 12, 1, 3, 30, tzinfo=dt.UTC),
            )

    def test_real_run_writes_manifest_and_runs_pg_dump_with_custom_connection(
        self,
    ) -> None:
        fixed = dt.datetime(2026, 12, 10, 3, 30, tzinfo=dt.UTC)
        calls: list[tuple[list[str], dict[str, object]]] = []
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "backups"
            with mock.patch.object(
                sb.subprocess,
                "run",
                side_effect=fake_subprocess_run(calls, dump_bytes=b"DUMP-BYTES"),
            ):
                result = sb.run_scheduled_backup(
                    root,
                    container="db-container",
                    db_user="backup_user",
                    db_name="custom_db",
                    now=fixed,
                )

            backup_dir = root / "20261210T033000Z-daily"
            self.assertFalse(result["dry_run"])
            self.assertEqual(result["pruned"], [])
            record = result["record"]
            self.assertEqual(record["schema"], sb.SCHEMA)
            self.assertEqual(record["backup_id"], "20261210T033000Z-daily")
            self.assertEqual(record["tier"], "daily")
            self.assertEqual(record["created_at"], fixed.isoformat())
            self.assertEqual(record["database_dump_file"], "custom_db.pgdump")
            self.assertEqual(record["database_dump_bytes"], len(b"DUMP-BYTES"))
            self.assertEqual(
                record["database_dump_sha256"],
                hashlib.sha256(b"DUMP-BYTES").hexdigest(),
            )
            self.assertIsNone(record["archive_uri"])
            self.assertIsNone(record["archive_storage_class"])
            self.assertFalse(record["protected"])
            self.assertEqual(
                (backup_dir / "custom_db.pgdump").read_bytes(),
                b"DUMP-BYTES",
            )
            manifest = json.loads(
                (backup_dir / "manifest.json").read_text(encoding="utf-8")
            )
            self.assertEqual(manifest, record)
            self.assertEqual(
                sorted(entry.name for entry in backup_dir.iterdir()),
                ["custom_db.pgdump", "manifest.json"],
            )
            self.assertEqual(
                sb.verify_backup_record(backup_dir).backup_id,
                "20261210T033000Z-daily",
            )
            self.assertEqual(len(calls), 1)
            cmd, kwargs = calls[0]
            self.assertEqual(
                cmd,
                sb.build_pg_dump_command(
                    container="db-container",
                    db_user="backup_user",
                    db_name="custom_db",
                ),
            )
            self.assertIs(kwargs["stderr"], sb.subprocess.PIPE)
            self.assertIs(kwargs["check"], False)
            self.assertNotIn("text", kwargs)

    def test_real_monthly_backup_uploads_glacier_archive_with_lock(self) -> None:
        fixed = dt.datetime(2026, 12, 1, 3, 30, tzinfo=dt.UTC)
        calls: list[tuple[list[str], dict[str, object]]] = []
        glacier = sb.GlacierArchiveConfig(
            bucket="archive-bucket",
            prefix="prod/db",
            storage_class="GLACIER_IR",
            object_lock_mode="COMPLIANCE",
            object_lock_days=30,
        )
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "backups"
            with mock.patch.object(
                sb.subprocess,
                "run",
                side_effect=fake_subprocess_run(calls, dump_bytes=b"MONTHLY"),
            ):
                result = sb.run_scheduled_backup(
                    root,
                    tier="auto",
                    glacier=glacier,
                    now=fixed,
                )

            backup_dir = root / "20261201T033000Z-monthly"
            record = result["record"]
            expected_uri = (
                "s3://archive-bucket/prod/db/monthly/"
                "20261201T033000Z-monthly/deepwell.pgdump"
            )
            self.assertTrue(record["protected"])
            self.assertEqual(record["archive_uri"], expected_uri)
            self.assertEqual(record["archive_storage_class"], "GLACIER_IR")
            self.assertEqual(len(calls), 2)
            upload_cmd, upload_kwargs = calls[1]
            self.assertEqual(
                upload_cmd,
                [
                    "aws",
                    "s3api",
                    "put-object",
                    "--bucket",
                    "archive-bucket",
                    "--key",
                    "prod/db/monthly/20261201T033000Z-monthly/deepwell.pgdump",
                    "--body",
                    str(backup_dir / "deepwell.pgdump"),
                    "--storage-class",
                    "GLACIER_IR",
                    "--object-lock-mode",
                    "COMPLIANCE",
                    "--object-lock-retain-until-date",
                    "2026-12-31T03:30:00Z",
                ],
            )
            self.assertIs(upload_kwargs["stdout"], sb.subprocess.PIPE)
            self.assertIs(upload_kwargs["stderr"], sb.subprocess.PIPE)
            self.assertIs(upload_kwargs["check"], False)
            self.assertIs(upload_kwargs["text"], True)
            loaded = sb.load_backup_records(root)
            self.assertEqual(loaded, [sb.BackupRecord(**record)])

    def test_real_run_prunes_old_backup_directories(self) -> None:
        fixed = dt.datetime(2026, 12, 10, 3, 30, tzinfo=dt.UTC)
        calls: list[tuple[list[str], dict[str, object]]] = []
        policy = sb.RetentionPolicy(keep_daily=1, keep_weekly=1, keep_monthly=1)
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            old_dir = write_backup_directory(
                root,
                "20261209T033000Z-daily",
                make_record(
                    "20261209T033000Z-daily", created_at="2026-12-09T03:30:00+00:00"
                ),
            )
            with mock.patch.object(
                sb.subprocess,
                "run",
                side_effect=fake_subprocess_run(calls),
            ):
                result = sb.run_scheduled_backup(root, policy=policy, now=fixed)

            self.assertEqual(result["pruned"], ["20261209T033000Z-daily"])
            self.assertFalse(old_dir.exists())
            new_dir = root / "20261210T033000Z-daily"
            self.assertTrue((new_dir / "manifest.json").is_file())
            self.assertEqual(
                sorted(entry.name for entry in root.iterdir()),
                ["20261210T033000Z-daily"],
            )

    def test_real_run_can_skip_pruning(self) -> None:
        fixed = dt.datetime(2026, 12, 10, 3, 30, tzinfo=dt.UTC)
        calls: list[tuple[list[str], dict[str, object]]] = []
        policy = sb.RetentionPolicy(keep_daily=1, keep_weekly=1, keep_monthly=1)
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            old_dir = write_backup_directory(
                root,
                "20261209T033000Z-daily",
                make_record(
                    "20261209T033000Z-daily", created_at="2026-12-09T03:30:00+00:00"
                ),
            )
            with mock.patch.object(
                sb.subprocess,
                "run",
                side_effect=fake_subprocess_run(calls),
            ):
                result = sb.run_scheduled_backup(
                    root,
                    policy=policy,
                    prune=False,
                    now=fixed,
                )

            self.assertEqual(result["pruned"], [])
            self.assertTrue(old_dir.is_dir())
            self.assertTrue((root / "20261210T033000Z-daily").is_dir())

    def test_pg_dump_failure_removes_partial_dump_and_skips_upload(self) -> None:
        fixed = dt.datetime(2026, 12, 1, 3, 30, tzinfo=dt.UTC)
        calls: list[tuple[list[str], dict[str, object]]] = []
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            with (
                mock.patch.object(
                    sb.subprocess,
                    "run",
                    side_effect=fake_subprocess_run(
                        calls,
                        dump_returncode=2,
                        dump_stderr=b"  fatal: nope \n",
                    ),
                ),
                self.assertRaisesRegex(
                    sb.ScheduledBackupError,
                    r"pg_dump failed \(2\): fatal: nope",
                ),
            ):
                sb.run_scheduled_backup(
                    root,
                    glacier=sb.GlacierArchiveConfig(bucket="archive-bucket"),
                    now=fixed,
                )

            backup_dir = root / "20261201T033000Z-monthly"
            self.assertTrue(backup_dir.is_dir())
            self.assertEqual(list(backup_dir.iterdir()), [])
            self.assertEqual(len(calls), 1)

    def test_glacier_upload_failure_preserves_dump_without_manifest(self) -> None:
        fixed = dt.datetime(2026, 12, 1, 3, 30, tzinfo=dt.UTC)
        calls: list[tuple[list[str], dict[str, object]]] = []
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            with (
                mock.patch.object(
                    sb.subprocess,
                    "run",
                    side_effect=fake_subprocess_run(
                        calls,
                        dump_bytes=b"DUMP",
                        upload_returncode=7,
                        upload_stderr="  AccessDenied  ",
                    ),
                ),
                self.assertRaisesRegex(
                    sb.ScheduledBackupError,
                    r"Glacier archive upload failed \(7\): AccessDenied",
                ),
            ):
                sb.run_scheduled_backup(
                    root,
                    glacier=sb.GlacierArchiveConfig(bucket="archive-bucket"),
                    now=fixed,
                )

            backup_dir = root / "20261201T033000Z-monthly"
            self.assertEqual((backup_dir / "deepwell.pgdump").read_bytes(), b"DUMP")
            self.assertFalse((backup_dir / "manifest.json").exists())
            self.assertEqual(len(calls), 2)


class CliTests(unittest.TestCase):
    def test_argparser_defaults_and_custom_values(self) -> None:
        parser = sb.build_argparser()
        defaults = parser.parse_args(["--backup-root", "/var/backups/wikijump"])
        self.assertEqual(defaults.backup_root, Path("/var/backups/wikijump"))
        self.assertEqual(defaults.tier, "auto")
        self.assertEqual(defaults.container, sb.DEFAULT_DB_CONTAINER)
        self.assertEqual(defaults.db_user, sb.DEFAULT_DB_USER)
        self.assertEqual(defaults.db_name, sb.DEFAULT_DB_NAME)
        self.assertEqual(defaults.keep_daily, 7)
        self.assertEqual(defaults.keep_weekly, 4)
        self.assertEqual(defaults.keep_monthly, 12)
        self.assertIsNone(defaults.s3_bucket)
        self.assertEqual(defaults.s3_prefix, "wikijump/backups")
        self.assertEqual(defaults.archive_storage_class, "DEEP_ARCHIVE")
        self.assertEqual(defaults.object_lock_mode, "GOVERNANCE")
        self.assertEqual(defaults.object_lock_days, 365)
        self.assertFalse(defaults.no_prune)
        self.assertFalse(defaults.dry_run)

        custom = parser.parse_args(
            [
                "--backup-root",
                "/srv/backups",
                "--tier",
                "weekly",
                "--container",
                "db",
                "--db-user",
                "user",
                "--db-name",
                "name",
                "--keep-daily",
                "3",
                "--keep-weekly",
                "2",
                "--keep-monthly",
                "5",
                "--s3-bucket",
                "bucket",
                "--s3-prefix",
                "/prefix/",
                "--archive-storage-class",
                "GLACIER",
                "--object-lock-mode",
                "",
                "--object-lock-days",
                "10",
                "--no-prune",
                "--dry-run",
            ]
        )
        self.assertEqual(custom.tier, "weekly")
        self.assertEqual(custom.keep_daily, 3)
        self.assertEqual(custom.keep_weekly, 2)
        self.assertEqual(custom.keep_monthly, 5)
        self.assertEqual(custom.s3_bucket, "bucket")
        self.assertEqual(custom.s3_prefix, "/prefix/")
        self.assertEqual(custom.archive_storage_class, "GLACIER")
        self.assertEqual(custom.object_lock_mode, "")
        self.assertEqual(custom.object_lock_days, 10)
        self.assertTrue(custom.no_prune)
        self.assertTrue(custom.dry_run)

    def test_argparser_rejects_missing_root_and_invalid_choices(self) -> None:
        parser = sb.build_argparser()
        with contextlib.redirect_stderr(io.StringIO()):
            with self.assertRaises(SystemExit):
                parser.parse_args([])
            with self.assertRaises(SystemExit):
                parser.parse_args(["--backup-root", "/tmp/x", "--tier", "hourly"])
            with self.assertRaises(SystemExit):
                parser.parse_args(
                    [
                        "--backup-root",
                        "/tmp/x",
                        "--archive-storage-class",
                        "DEEP_FREEZE",
                    ]
                )

    def test_main_dry_run_prints_json_plan_without_subprocesses(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "backups"
            stdout = io.StringIO()
            with (
                mock.patch.object(sb.subprocess, "run") as run,
                contextlib.redirect_stdout(stdout),
            ):
                exit_code = sb.main(
                    [
                        "--backup-root",
                        str(root),
                        "--dry-run",
                        "--tier",
                        "monthly",
                        "--s3-bucket",
                        "bucket",
                        "--s3-prefix",
                        "/custom/",
                        "--object-lock-mode",
                        "",
                        "--object-lock-days",
                        "5",
                        "--db-name",
                        "customdb",
                    ]
                )

            run.assert_not_called()
            self.assertEqual(exit_code, 0)
            self.assertFalse(root.exists())
            payload = json.loads(stdout.getvalue())
            self.assertTrue(payload["dry_run"])
            self.assertEqual(payload["tier"], "monthly")
            self.assertIn("customdb", payload["pg_dump_command"])
            self.assertEqual(
                stdout.getvalue(),
                json.dumps(payload, sort_keys=True) + "\n",
            )
            self.assertIn("aws", payload["archive_upload_command"])
            self.assertIn("put-object", payload["archive_upload_command"])
            self.assertNotIn("--object-lock-mode", payload["archive_upload_command"])
            self.assertTrue(
                payload["archive_uri"].startswith("s3://bucket/custom/monthly/")
            )
            self.assertTrue(payload["archive_uri"].endswith("/customdb.pgdump"))

    def test_main_forwards_all_options_and_glacier_configuration(self) -> None:
        stdout = io.StringIO()
        with (
            mock.patch.object(
                sb,
                "run_scheduled_backup",
                return_value={"saved": True},
            ) as run,
            contextlib.redirect_stdout(stdout),
        ):
            exit_code = sb.main(
                [
                    "--backup-root",
                    "/srv/backups",
                    "--tier",
                    "weekly",
                    "--container",
                    "db-container",
                    "--db-user",
                    "backup_user",
                    "--db-name",
                    "wiki_db",
                    "--keep-daily",
                    "3",
                    "--keep-weekly",
                    "2",
                    "--keep-monthly",
                    "5",
                    "--s3-bucket",
                    "archive-bucket",
                    "--s3-prefix",
                    "/prefix/",
                    "--archive-storage-class",
                    "GLACIER",
                    "--object-lock-mode",
                    "COMPLIANCE",
                    "--object-lock-days",
                    "45",
                    "--no-prune",
                    "--dry-run",
                ]
            )

        self.assertEqual(exit_code, 0)
        self.assertEqual(stdout.getvalue(), '{"saved": true}\n')
        run.assert_called_once()
        args, kwargs = run.call_args
        self.assertEqual(args, (Path("/srv/backups"),))
        self.assertEqual(kwargs["tier"], "weekly")
        self.assertEqual(kwargs["container"], "db-container")
        self.assertEqual(kwargs["db_user"], "backup_user")
        self.assertEqual(kwargs["db_name"], "wiki_db")
        self.assertEqual(
            kwargs["glacier"],
            sb.GlacierArchiveConfig(
                bucket="archive-bucket",
                prefix="/prefix/",
                storage_class="GLACIER",
                object_lock_mode="COMPLIANCE",
                object_lock_days=45,
            ),
        )
        self.assertEqual(
            kwargs["policy"],
            sb.RetentionPolicy(keep_daily=3, keep_weekly=2, keep_monthly=5),
        )
        self.assertIs(kwargs["prune"], False)
        self.assertIs(kwargs["dry_run"], True)

    def test_main_disables_glacier_without_bucket_and_normalizes_empty_lock_mode(
        self,
    ) -> None:
        with (
            mock.patch.object(sb, "run_scheduled_backup", return_value={}) as run,
            contextlib.redirect_stdout(io.StringIO()),
        ):
            sb.main(["--backup-root", "/tmp/backups"])
            sb.main(
                [
                    "--backup-root",
                    "/tmp/backups",
                    "--s3-bucket",
                    "bucket",
                    "--object-lock-mode",
                    "",
                ]
            )

        self.assertIsNone(run.call_args_list[0].kwargs["glacier"])
        self.assertIs(run.call_args_list[0].kwargs["prune"], True)
        self.assertIs(run.call_args_list[0].kwargs["dry_run"], False)
        config = run.call_args_list[1].kwargs["glacier"]
        self.assertEqual(config.bucket, "bucket")
        self.assertIsNone(config.object_lock_mode)


if __name__ == "__main__":
    unittest.main()
