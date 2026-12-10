#!/usr/bin/env python3
"""Scheduled recurring backups of Wikijump wiki content with GFS retention and Glacier archival."""

from __future__ import annotations

import argparse
import datetime as dt
import hashlib
import json
import os
import subprocess
import sys
import tempfile
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import Any

SCHEMA = "wikijump.scheduled_backup.v1"
DEFAULT_DB_CONTAINER = "wikijump-standing-database-1"
DEFAULT_DB_USER = "postgres"
DEFAULT_DB_NAME = "deepwell"
DEFAULT_ARCHIVE_STORAGE_CLASS = "DEEP_ARCHIVE"
VALID_TIERS = ("daily", "weekly", "monthly")
VALID_STORAGE_CLASSES = ("STANDARD_IA", "GLACIER_IR", "GLACIER", "DEEP_ARCHIVE")


class ScheduledBackupError(RuntimeError):
    pass


@dataclass(frozen=True)
class RetentionPolicy:
    keep_daily: int = 7
    keep_weekly: int = 4
    keep_monthly: int = 12

    def limit_for(self, tier: str) -> int:
        if tier == "daily":
            return max(1, self.keep_daily)
        if tier == "weekly":
            return max(1, self.keep_weekly)
        if tier == "monthly":
            return max(1, self.keep_monthly)
        raise ValueError(f"Unsupported backup tier: {tier}")


@dataclass(frozen=True)
class GlacierArchiveConfig:
    bucket: str
    prefix: str = "wikijump/backups"
    storage_class: str = DEFAULT_ARCHIVE_STORAGE_CLASS
    object_lock_mode: str | None = "GOVERNANCE"
    object_lock_days: int = 365


@dataclass(frozen=True)
class BackupRecord:
    schema: str
    backup_id: str
    tier: str
    created_at: str
    database_dump_file: str
    database_dump_sha256: str
    database_dump_bytes: int
    archive_uri: str | None = None
    archive_storage_class: str | None = None
    protected: bool = False


def utc_now() -> dt.datetime:
    return dt.datetime.now(dt.UTC)


def classify_backup_tier(timestamp: dt.datetime) -> str:
    utc_ts = timestamp.astimezone(dt.UTC)
    if utc_ts.day == 1:
        return "monthly"
    if utc_ts.weekday() == 6:
        return "weekly"
    return "daily"


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        while chunk := stream.read(8 * 1024 * 1024):
            digest.update(chunk)
    return digest.hexdigest()


def write_json_atomic(path: Path, payload: Any) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp_name = tempfile.mkstemp(prefix=f".{path.name}.", dir=path.parent)
    try:
        os.fchmod(fd, 0o600)
        with os.fdopen(fd, "w", encoding="utf-8") as stream:
            json.dump(payload, stream, indent=2, sort_keys=True)
            stream.write("\n")
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(tmp_name, path)
    except Exception:
        Path(tmp_name).unlink(missing_ok=True)
        raise


def build_pg_dump_command(
    *,
    container: str = DEFAULT_DB_CONTAINER,
    db_user: str = DEFAULT_DB_USER,
    db_name: str = DEFAULT_DB_NAME,
) -> list[str]:
    return [
        "docker",
        "exec",
        container,
        "pg_dump",
        "--username",
        db_user,
        "--format=custom",
        "--no-owner",
        "--no-acl",
        db_name,
    ]


def build_glacier_upload_command(
    local_file: Path,
    *,
    tier: str,
    backup_id: str,
    config: GlacierArchiveConfig,
    now: dt.datetime,
) -> tuple[list[str], str]:
    if config.storage_class not in VALID_STORAGE_CLASSES:
        raise ValueError(f"Unsupported storage class: {config.storage_class}")

    clean_prefix = config.prefix.strip("/")
    key = f"{clean_prefix}/{tier}/{backup_id}/{local_file.name}"
    s3_uri = f"s3://{config.bucket}/{key}"
    cmd = [
        "aws",
        "s3api",
        "put-object",
        "--bucket",
        config.bucket,
        "--key",
        key,
        "--body",
        str(local_file),
        "--storage-class",
        config.storage_class,
    ]
    if config.object_lock_mode:
        retain_until = (
            now.astimezone(dt.UTC) + dt.timedelta(days=max(1, config.object_lock_days))
        ).strftime("%Y-%m-%dT%H:%M:%SZ")
        cmd.extend(
            [
                "--object-lock-mode",
                config.object_lock_mode,
                "--object-lock-retain-until-date",
                retain_until,
            ]
        )
    return cmd, s3_uri


def select_expired_backups(
    records: list[BackupRecord],
    policy: RetentionPolicy,
) -> list[BackupRecord]:
    if len(records) <= 1:
        return []

    by_tier: dict[str, list[BackupRecord]] = {tier: [] for tier in VALID_TIERS}
    for record in records:
        if record.tier in by_tier:
            by_tier[record.tier].append(record)

    expired: list[BackupRecord] = []
    for tier, tier_records in by_tier.items():
        ordered = sorted(tier_records, key=lambda r: r.created_at, reverse=True)
        keep_count = policy.limit_for(tier)
        for candidate in ordered[keep_count:]:
            if not candidate.protected:
                expired.append(candidate)

    remaining = len(records) - len(expired)
    if remaining < 1 and expired:
        expired.sort(key=lambda r: r.created_at)
        expired.pop()
    return expired


def load_backup_records(backup_root: Path) -> list[BackupRecord]:
    records: list[BackupRecord] = []
    if not backup_root.is_dir():
        return records
    for manifest_path in sorted(backup_root.glob("*/manifest.json")):
        with manifest_path.open("r", encoding="utf-8") as stream:
            data = json.load(stream)
        if data.get("schema") != SCHEMA:
            continue
        records.append(
            BackupRecord(
                schema=str(data["schema"]),
                backup_id=str(data["backup_id"]),
                tier=str(data["tier"]),
                created_at=str(data["created_at"]),
                database_dump_file=str(data["database_dump_file"]),
                database_dump_sha256=str(data["database_dump_sha256"]),
                database_dump_bytes=int(data["database_dump_bytes"]),
                archive_uri=data.get("archive_uri"),
                archive_storage_class=data.get("archive_storage_class"),
                protected=bool(data.get("protected", False)),
            )
        )
    return records


def verify_backup_record(backup_dir: Path) -> BackupRecord:
    manifest_path = backup_dir / "manifest.json"
    if not manifest_path.is_file():
        raise ScheduledBackupError(f"Missing manifest.json in {backup_dir}")
    with manifest_path.open("r", encoding="utf-8") as stream:
        data = json.load(stream)
    record = BackupRecord(
        schema=str(data["schema"]),
        backup_id=str(data["backup_id"]),
        tier=str(data["tier"]),
        created_at=str(data["created_at"]),
        database_dump_file=str(data["database_dump_file"]),
        database_dump_sha256=str(data["database_dump_sha256"]),
        database_dump_bytes=int(data["database_dump_bytes"]),
        archive_uri=data.get("archive_uri"),
        archive_storage_class=data.get("archive_storage_class"),
        protected=bool(data.get("protected", False)),
    )
    dump_path = backup_dir / record.database_dump_file
    if not dump_path.is_file():
        raise ScheduledBackupError(f"Missing database dump file: {dump_path}")
    actual_size = dump_path.stat().st_size
    if actual_size != record.database_dump_bytes:
        raise ScheduledBackupError(
            f"Size mismatch for {dump_path}: expected {record.database_dump_bytes}, got {actual_size}"
        )
    actual_sha = sha256_file(dump_path)
    if actual_sha != record.database_dump_sha256:
        raise ScheduledBackupError(
            f"Checksum mismatch for {dump_path}: expected {record.database_dump_sha256}, got {actual_sha}"
        )
    return record


def prune_expired_backups(
    backup_root: Path,
    policy: RetentionPolicy,
    *,
    dry_run: bool = False,
) -> list[str]:
    records = load_backup_records(backup_root)
    expired = select_expired_backups(records, policy)
    pruned_ids: list[str] = []
    for record in expired:
        pruned_ids.append(record.backup_id)
        if dry_run:
            continue
        target_dir = backup_root / record.backup_id
        if target_dir.is_dir():
            for child in target_dir.iterdir():
                child.unlink()
            target_dir.rmdir()
    return pruned_ids


def run_scheduled_backup(
    backup_root: Path,
    *,
    tier: str = "auto",
    container: str = DEFAULT_DB_CONTAINER,
    db_user: str = DEFAULT_DB_USER,
    db_name: str = DEFAULT_DB_NAME,
    glacier: GlacierArchiveConfig | None = None,
    archive_tiers: tuple[str, ...] = ("monthly",),
    policy: RetentionPolicy = RetentionPolicy(),
    prune: bool = True,
    dry_run: bool = False,
    now: dt.datetime | None = None,
) -> dict[str, Any]:
    timestamp = (now or utc_now()).astimezone(dt.UTC)
    resolved_tier = classify_backup_tier(timestamp) if tier == "auto" else tier
    if resolved_tier not in VALID_TIERS:
        raise ValueError(f"Unsupported backup tier: {resolved_tier}")

    backup_id = f"{timestamp.strftime('%Y%m%dT%H%M%SZ')}-{resolved_tier}"
    backup_dir = backup_root / backup_id
    dump_filename = f"{db_name}.pgdump"
    dump_path = backup_dir / dump_filename
    pg_dump_cmd = build_pg_dump_command(
        container=container,
        db_user=db_user,
        db_name=db_name,
    )

    archive_uri: str | None = None
    archive_storage_class: str | None = None
    upload_cmd: list[str] | None = None
    if glacier is not None and resolved_tier in archive_tiers:
        upload_cmd, archive_uri = build_glacier_upload_command(
            dump_path,
            tier=resolved_tier,
            backup_id=backup_id,
            config=glacier,
            now=timestamp,
        )
        archive_storage_class = glacier.storage_class

    if dry_run:
        pruned = (
            prune_expired_backups(backup_root, policy, dry_run=True) if prune else []
        )
        return {
            "dry_run": True,
            "backup_id": backup_id,
            "tier": resolved_tier,
            "pg_dump_command": pg_dump_cmd,
            "archive_upload_command": upload_cmd,
            "archive_uri": archive_uri,
            "would_prune": pruned,
        }

    backup_dir.mkdir(parents=True, exist_ok=True)
    with dump_path.open("wb") as stream:
        proc = subprocess.run(
            pg_dump_cmd,
            stdout=stream,
            stderr=subprocess.PIPE,
            check=False,
        )
    if proc.returncode != 0:
        dump_path.unlink(missing_ok=True)
        detail = proc.stderr.decode("utf-8", errors="replace").strip()
        raise ScheduledBackupError(f"pg_dump failed ({proc.returncode}): {detail}")

    dump_size = dump_path.stat().st_size
    dump_sha = sha256_file(dump_path)

    if upload_cmd is not None:
        upload_proc = subprocess.run(
            upload_cmd,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            check=False,
            text=True,
        )
        if upload_proc.returncode != 0:
            raise ScheduledBackupError(
                f"Glacier archive upload failed ({upload_proc.returncode}): {upload_proc.stderr.strip()}"
            )

    record = BackupRecord(
        schema=SCHEMA,
        backup_id=backup_id,
        tier=resolved_tier,
        created_at=timestamp.isoformat(),
        database_dump_file=dump_filename,
        database_dump_sha256=dump_sha,
        database_dump_bytes=dump_size,
        archive_uri=archive_uri,
        archive_storage_class=archive_storage_class,
        protected=(resolved_tier == "monthly"),
    )
    write_json_atomic(backup_dir / "manifest.json", asdict(record))
    verify_backup_record(backup_dir)

    pruned = prune_expired_backups(backup_root, policy, dry_run=False) if prune else []
    return {
        "dry_run": False,
        "record": asdict(record),
        "pruned": pruned,
    }


def build_argparser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="scheduled_backup",
        description="Run scheduled Wikijump database backups with GFS retention and optional Glacier archival.",
    )
    parser.add_argument(
        "--backup-root",
        type=Path,
        required=True,
        help="Directory where dated backup folders and manifests are stored",
    )
    parser.add_argument(
        "--tier",
        choices=("auto", *VALID_TIERS),
        default="auto",
        help="Backup retention tier (auto classifies monthly/weekly/daily from UTC date)",
    )
    parser.add_argument("--container", default=DEFAULT_DB_CONTAINER)
    parser.add_argument("--db-user", default=DEFAULT_DB_USER)
    parser.add_argument("--db-name", default=DEFAULT_DB_NAME)
    parser.add_argument("--keep-daily", type=int, default=7)
    parser.add_argument("--keep-weekly", type=int, default=4)
    parser.add_argument("--keep-monthly", type=int, default=12)
    parser.add_argument("--s3-bucket", default=None, help="Optional S3 bucket for Glacier archival")
    parser.add_argument("--s3-prefix", default="wikijump/backups")
    parser.add_argument(
        "--archive-storage-class",
        choices=VALID_STORAGE_CLASSES,
        default=DEFAULT_ARCHIVE_STORAGE_CLASS,
    )
    parser.add_argument("--object-lock-mode", default="GOVERNANCE")
    parser.add_argument("--object-lock-days", type=int, default=365)
    parser.add_argument("--no-prune", action="store_true")
    parser.add_argument("--dry-run", action="store_true")
    return parser


def main(argv: list[str] | None = None) -> int:
    args = build_argparser().parse_args(argv)
    glacier = (
        GlacierArchiveConfig(
            bucket=args.s3_bucket,
            prefix=args.s3_prefix,
            storage_class=args.archive_storage_class,
            object_lock_mode=args.object_lock_mode or None,
            object_lock_days=args.object_lock_days,
        )
        if args.s3_bucket
        else None
    )
    result = run_scheduled_backup(
        args.backup_root,
        tier=args.tier,
        container=args.container,
        db_user=args.db_user,
        db_name=args.db_name,
        glacier=glacier,
        policy=RetentionPolicy(
            keep_daily=args.keep_daily,
            keep_weekly=args.keep_weekly,
            keep_monthly=args.keep_monthly,
        ),
        prune=not args.no_prune,
        dry_run=args.dry_run,
    )
    print(json.dumps(result, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
