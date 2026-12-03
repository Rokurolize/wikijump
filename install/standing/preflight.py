#!/usr/bin/env python3
"""Fast-fail preflight checks run ahead of Standing promotion build and clone."""

from __future__ import annotations

import json
from pathlib import Path
import re
import shutil
import subprocess
import tomllib

import refresh

BUILD_INPUT_PREFIXES = (
    ".cargo/",
    "assets/",
    "deepwell/",
    "framerail/",
    "install/local/silo/",
    "install/local/postgres/",
    "install/local/valkey/",
    "install/prod/",
    "locales/",
    "wws/",
)
BUILD_INPUT_FILES = ("rust-toolchain.toml",)
STANDING_CONTAINERS = (
    "wikijump-standing-database-1",
    "wikijump-standing-cache-1",
    "wikijump-standing-caddy-1",
    "wikijump-standing-files-1",
    "wikijump-standing-deepwell-1",
    "wikijump-standing-framerail-1",
    "wikijump-standing-wws-1",
)
IMAGE_ID_RE = re.compile(r"^sha256:[0-9a-f]{64}$")
MIGRATION_NAME_RE = re.compile(r"^(\d{14})_.+\.sql$")
GIB = 1024**3


def check_source_build_inputs_clean(source_root: Path) -> None:
    """Reject untracked files in build-input paths before build or clone starts."""
    untracked = subprocess.run(
        ["git", "-C", str(source_root), "ls-files", "--others", "--exclude-standard"],
        check=True,
        capture_output=True,
        text=True,
    ).stdout.splitlines()
    hits = [
        entry
        for entry in untracked
        if entry in BUILD_INPUT_FILES or entry.startswith(BUILD_INPUT_PREFIXES)
    ]
    if hits:
        raise RuntimeError(
            "promotion candidate build inputs contain untracked files: " + ", ".join(hits)
        )


def check_standing_containers_ready(
    containers: tuple[str, ...] = STANDING_CONTAINERS,
    *,
    inspect_fn=None,
    exec_fn=None,
) -> int:
    """Verify all Standing containers are running, unpaused, and caddy /tmp is writable."""
    if inspect_fn is None:
        def inspect_fn(names: tuple[str, ...]) -> list[dict[str, object]]:
            out = subprocess.run(
                [
                    "docker",
                    "inspect",
                    "--format",
                    "{{.Name}}\t{{.State.Running}}\t{{.State.Paused}}",
                    *names,
                ],
                check=True,
                capture_output=True,
                text=True,
            ).stdout
            rows = []
            for line in out.splitlines():
                name, running, paused = line.split("\t")
                rows.append(
                    {
                        "name": name.lstrip("/"),
                        "running": running == "true",
                        "paused": paused == "true",
                    }
                )
            return rows

    if exec_fn is None:
        def exec_fn(container: str, *cmd: str) -> int:
            return subprocess.run(
                ["docker", "exec", container, *cmd],
                capture_output=True,
                text=True,
            ).returncode

    states = {row["name"]: row for row in inspect_fn(containers)}
    not_ready = [
        name
        for name in containers
        if not states.get(name, {}).get("running") or states.get(name, {}).get("paused")
    ]
    if not_ready:
        raise RuntimeError(
            "Standing containers are not running and unpaused: " + ", ".join(not_ready)
        )
    if exec_fn("wikijump-standing-caddy-1", "test", "-w", "/tmp") != 0:
        raise RuntimeError("wikijump-standing-caddy-1 /tmp is not writable for gateway reload")
    return len(containers)


def physical_rehearsal_required_bytes(db_volume_bytes: int) -> int:
    return db_volume_bytes + 4 * GIB


def check_disk_space_floor(
    path: Path,
    *,
    rehearse: bool,
    db_volume_bytes: int,
    min_free_gib: float,
    database_copy: str = "online-parallel",
    disk_usage_fn=shutil.disk_usage,
) -> dict[str, int | float]:
    """Verify sufficient free space on the promotion volume before build and clone."""
    free_bytes = int(disk_usage_fn(path).free)
    if min_free_gib <= 0:
        return {"free_gib": round(free_bytes / GIB, 2), "required_gib": 0.0}
    floor_bytes = int(min_free_gib * GIB)
    physical = rehearse and database_copy in ("online-parallel", "pg-basebackup")
    required_bytes = max(floor_bytes, physical_rehearsal_required_bytes(db_volume_bytes)) if physical else floor_bytes
    if free_bytes < required_bytes:
        raise RuntimeError(
            f"insufficient disk space at {path}: {free_bytes / GIB:.2f} GiB free < "
            f"{required_bytes / GIB:.2f} GiB required"
        )
    return {
        "free_gib": round(free_bytes / GIB, 2),
        "required_gib": round(required_bytes / GIB, 2),
    }


def check_migrations_consistent(
    source_root: Path,
    migration_changes: list[str],
    failed_versions: set[int] | None = None,
) -> int:
    """Verify migration filenames, non-empty SQL bodies, uniqueness, and no failed history."""
    migrations_dir = source_root / "deepwell" / "migrations"
    files = sorted(migrations_dir.glob("*.sql"))
    seen_versions: dict[int, str] = {}
    for path in files:
        match = MIGRATION_NAME_RE.fullmatch(path.name)
        if not match:
            raise ValueError(f"invalid migration filename: {path.name}")
        version = int(match.group(1))
        if version in seen_versions:
            raise ValueError(
                f"duplicate migration version {version}: {seen_versions[version]} and {path.name}"
            )
        seen_versions[version] = path.name
        if not path.read_text(encoding="utf-8").strip():
            raise ValueError(f"empty migration file: {path.name}")
    if failed_versions:
        for rel in migration_changes:
            match = MIGRATION_NAME_RE.fullmatch(Path(rel).name)
            if match and int(match.group(1)) in failed_versions:
                raise RuntimeError(
                    f"migration {rel} has a failed _sqlx_migrations record on Standing"
                )
    return len(files)


def check_config_and_env_portability(source_root: Path, runtime_home: Path) -> None:
    """Validate Deepwell production config syntax and Standing image IDs in runtime .env."""
    config_path = source_root / "install" / "prod" / "deepwell" / "config.toml"
    tomllib.loads(config_path.read_text(encoding="utf-8"))
    env = refresh.read_environment(runtime_home / ".env")
    for role in ("database", "files", "cache", "caddy", "deepwell", "framerail", "wws"):
        key = f"STANDING_{role.upper()}_IMAGE"
        val = env.get(key, "")
        if not IMAGE_ID_RE.fullmatch(val):
            raise ValueError(f"standing runtime .env has invalid {key}: {val!r}")


def query_standing_db_preflight(database_container: str) -> tuple[int, int, set[int]]:
    """Read Standing database sizes in bytes and any failed _sqlx_migrations versions."""
    def query(sql: str) -> str:
        return subprocess.run(
            [
                "docker",
                "exec",
                database_container,
                "sh",
                "-c",
                'PGPASSWORD="$POSTGRES_PASSWORD" exec psql '
                '"postgresql://$POSTGRES_USER@127.0.0.1/$POSTGRES_DB" '
                '-At -v ON_ERROR_STOP=1 -c "$1"',
                "sh",
                sql,
            ],
            check=True,
            capture_output=True,
            text=True,
        ).stdout

    db_size_bytes = int(query("SELECT pg_database_size(current_database());").strip())
    failed_out = query("SELECT version FROM _sqlx_migrations WHERE NOT success;")
    failed_versions = {int(line.strip()) for line in failed_out.splitlines() if line.strip()}
    volume_out = subprocess.run(
        ["docker", "exec", database_container, "du", "-sk", "/var/lib/postgresql/data"],
        check=True,
        capture_output=True,
        text=True,
    ).stdout
    db_volume_bytes = int(volume_out.split()[0]) * 1024
    return db_size_bytes, db_volume_bytes, failed_versions


def run_preflight(
    source_root: Path,
    runtime_home: Path,
    evidence: Path,
    *,
    rehearse: bool,
    migration_changes: list[str],
    min_free_gib: float = 10.0,
    database_container: str = "wikijump-standing-database-1",
    database_copy: str = "online-parallel",
) -> dict[str, object]:
    """Run all cheap preflight checks before starting build or rehearsal-clone."""
    check_source_build_inputs_clean(source_root)
    check_config_and_env_portability(source_root, runtime_home)
    containers_checked = check_standing_containers_ready()
    db_size_bytes, db_volume_bytes, failed_versions = query_standing_db_preflight(database_container)
    migrations_checked = check_migrations_consistent(
        source_root, migration_changes, failed_versions
    )
    disk = check_disk_space_floor(
        evidence,
        rehearse=rehearse,
        db_volume_bytes=db_volume_bytes,
        min_free_gib=min_free_gib,
        database_copy=database_copy,
    )
    return {
        "status": "pass",
        "containers_checked": containers_checked,
        "migrations_checked": migrations_checked,
        "db_size_bytes": db_size_bytes,
        "db_volume_bytes": db_volume_bytes,
        **disk,
    }
