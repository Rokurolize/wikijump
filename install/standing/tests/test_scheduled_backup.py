from __future__ import annotations

import datetime as dt
import json
import sys
import tempfile
import unittest
from dataclasses import asdict
from pathlib import Path

STANDING_DIR = Path(__file__).resolve().parent.parent
if str(STANDING_DIR) not in sys.path:
    sys.path.insert(0, str(STANDING_DIR))

import scheduled_backup as sb  # noqa: E402


class ScheduledBackupTests(unittest.TestCase):
    def test_classify_backup_tier_gfs_schedule(self) -> None:
        # 2026-12-01 is first of month -> monthly
        self.assertEqual(
            sb.classify_backup_tier(dt.datetime(2026, 12, 1, 3, 30, tzinfo=dt.UTC)),
            "monthly",
        )
        # 2026-12-06 is Sunday -> weekly
        self.assertEqual(
            sb.classify_backup_tier(dt.datetime(2026, 12, 6, 3, 30, tzinfo=dt.UTC)),
            "weekly",
        )
        # 2026-12-10 is Thursday -> daily
        self.assertEqual(
            sb.classify_backup_tier(dt.datetime(2026, 12, 10, 3, 30, tzinfo=dt.UTC)),
            "daily",
        )

    def test_glacier_upload_command_includes_storage_class_and_object_lock(self) -> None:
        cfg = sb.GlacierArchiveConfig(
            bucket="wikijump-longterm-archive",
            prefix="prod/db",
            storage_class="DEEP_ARCHIVE",
            object_lock_mode="COMPLIANCE",
            object_lock_days=365,
        )
        now = dt.datetime(2026, 12, 1, 3, 30, tzinfo=dt.UTC)
        cmd, uri = sb.build_glacier_upload_command(
            Path("/var/backups/wikijump/20261201T033000Z-monthly/deepwell.pgdump"),
            tier="monthly",
            backup_id="20261201T033000Z-monthly",
            config=cfg,
            now=now,
        )
        self.assertEqual(
            uri,
            "s3://wikijump-longterm-archive/prod/db/monthly/20261201T033000Z-monthly/deepwell.pgdump",
        )
        self.assertIn("--storage-class", cmd)
        self.assertIn("DEEP_ARCHIVE", cmd)
        self.assertIn("--object-lock-mode", cmd)
        self.assertIn("COMPLIANCE", cmd)
        self.assertIn("2027-12-01T03:30:00Z", cmd)

    def test_retention_pruning_respects_tier_limits_and_protected_flag(self) -> None:
        records = [
            sb.BackupRecord(
                schema=sb.SCHEMA,
                backup_id=f"2026120{day}T033000Z-daily",
                tier="daily",
                created_at=f"2026-12-0{day}T03:30:00+00:00",
                database_dump_file="deepwell.pgdump",
                database_dump_sha256="0" * 64,
                database_dump_bytes=100,
                protected=(day == 1),
            )
            for day in range(1, 6)
        ]
        policy = sb.RetentionPolicy(keep_daily=2, keep_weekly=1, keep_monthly=1)
        expired = sb.select_expired_backups(records, policy)
        expired_ids = [r.backup_id for r in expired]
        # Days 5 and 4 kept; day 1 protected; days 3 and 2 expired
        self.assertEqual(
            expired_ids,
            ["20261203T033000Z-daily", "20261202T033000Z-daily"],
        )

    def test_verify_backup_record_and_dry_run_plan(self) -> None:
        with tempfile.TemporaryDirectory() as tmp_str:
            root = Path(tmp_str)
            bdir = root / "20261201T033000Z-monthly"
            bdir.mkdir(parents=True)
            dump_file = bdir / "deepwell.pgdump"
            dump_file.write_bytes(b"PGDMP-TEST-PAYLOAD")
            record = sb.BackupRecord(
                schema=sb.SCHEMA,
                backup_id="20261201T033000Z-monthly",
                tier="monthly",
                created_at="2026-12-01T03:30:00+00:00",
                database_dump_file="deepwell.pgdump",
                database_dump_sha256=sb.sha256_file(dump_file),
                database_dump_bytes=dump_file.stat().st_size,
                protected=True,
            )
            sb.write_json_atomic(bdir / "manifest.json", asdict(record))

            verified = sb.verify_backup_record(bdir)
            self.assertEqual(verified.backup_id, record.backup_id)

            plan = sb.run_scheduled_backup(
                root,
                tier="monthly",
                glacier=sb.GlacierArchiveConfig(bucket="wj-glacier-bucket"),
                dry_run=True,
                now=dt.datetime(2026, 12, 1, 3, 30, tzinfo=dt.UTC),
            )
            self.assertTrue(plan["dry_run"])
            self.assertEqual(plan["tier"], "monthly")
            self.assertIn("pg_dump", plan["pg_dump_command"])
            self.assertIn("DEEP_ARCHIVE", plan["archive_upload_command"])
            self.assertTrue(str(plan["archive_uri"]).startswith("s3://wj-glacier-bucket/"))

            # Tampering with dump file triggers verification failure
            dump_file.write_bytes(b"CORRUPTED")
            with self.assertRaises(sb.ScheduledBackupError):
                sb.verify_backup_record(bdir)


if __name__ == "__main__":
    unittest.main()
