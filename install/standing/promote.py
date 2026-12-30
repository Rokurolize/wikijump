#!/usr/bin/env python3
"""Promote the merged develop head to the standing runtime.

One command, in this order; each stage blocks the next and a failure leaves
standing as it was (or restores it):

1. identity           the checkout is clean and exactly the fetched
                      origin/develop.
2. preflight          operational checks (disk, containers, migration
                      consistency, config).
3. release-validation preflight.sh --final: the release boundary carries
                      Clippy and the full final barrier; per-PR checks do not.
4. build              the three application images, from BuildKit caches.
5. rehearsal          when activation cannot be undone by restarting the old
                      containers (new migrations or a new renderer generation),
                      the new images start on a copy of standing's data and must
                      pass the same freshness, HTTP and browser checks first.
6. live-migration     the candidate's pending Deepwell migrations are applied
                      to the live database with the candidate image's own sqlx,
                      while the previous release keeps serving. A migration in
                      a promoted head therefore runs against the previous
                      release, so it must be backward-compatible with it
                      (expand first: add nullable columns or new tables; drop
                      or rename only in a later promotion, once no serving
                      code reads the old shape).
7. render-ahead       when the renderer generation changes, every saved page
                      is rendered with the new image while the old one keeps
                      serving. It runs after live-migration because the new
                      renderer reads the live database.
8. activation         park the old containers, start the new ones, require
                      health, reload Caddy from the new Deepwell, zero stale
                      saved pages, the HTTP canary and the standing browser
                      parity; restore the parked containers (and reload Caddy
                      from them) on any failure.

"""

from __future__ import annotations

import argparse
import concurrent.futures
import contextlib
from datetime import UTC, datetime, timedelta
import json
import os
from pathlib import Path
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time

import backup_chain
import online_backup
import preflight
import refresh
import render_ahead


SERVICES = refresh.SERVICES
VERIFICATION = Path("install/local/wikidot-verification")
STANDING_DATABASE = "wikijump-standing-database-1"
STANDING_DEEPWELL = "wikijump-standing-deepwell-1"
STANDING_CACHE = "wikijump-standing-cache-1"
STANDING_NAMESPACE = "wikijump-standing-caddy-1"
STANDING_DATABASE_VOLUME = "wikijump-standing-postgres-data"
STANDING_FILES_VOLUME = "wikijump-standing-files-data"
TEXT_BLOCKS_BUCKET = "deepwell-text-blocks"
RESOURCE_LIFETIME = timedelta(days=30)
BROWSER_REFERENCE_SCHEMA = "wikijump.standing_browser_reference.v1"
GIT_OBJECT = re.compile(r"[0-9a-f]{40}")


def state_root() -> Path:
    return refresh.DEFAULT_RUNTIME_HOME.parent


def run(*args: str, cwd: Path | None = None, env: dict[str, str] | None = None) -> str:
    result = subprocess.run(
        args, cwd=cwd, env=env, check=True, text=True, capture_output=True
    )
    return result.stdout.strip()


def run_logged(
    args: list[str], log: Path, cwd: Path, env: dict[str, str] | None = None,
    label: str | None = None, append: bool = False,
) -> str:
    """Run a step, keep its output in the evidence directory, and return
    stdout; a failure names the log."""
    with log.open("a" if append else "w", encoding="utf-8") as output:
        result = subprocess.run(
            args, cwd=cwd, env=env, text=True, stdout=subprocess.PIPE, stderr=output
        )
        output.write(result.stdout)
    if result.returncode != 0:
        name = label or (Path(args[1]).name if len(args) > 1 else args[0])
        raise RuntimeError(f"{name} failed; see {log}")
    return result.stdout


def last_json_line(stdout: str) -> dict[str, object]:
    for line in reversed(stdout.splitlines()):
        if line.startswith("{"):
            return json.loads(line)
    raise RuntimeError("step printed no JSON result")


def check_framerail_image_loads(image: str, log: Path, cwd: Path) -> None:
    try:
        run_logged(
            [
                "docker", "run", "--rm", "--network", "none",
                "--entrypoint", "node", image,
                "--input-type=module", "-e", 'await import("/app/server.ts")',
            ],
            log,
            cwd,
        )
    except RuntimeError:
        raise RuntimeError(
            f"the built framerail image cannot load /app/server.ts; see {log}"
        ) from None


def untag_candidate_images(candidate_tags: dict[str, str], cwd: Path) -> None:
    """Best-effort removal of temporary candidate tags after promotion cleanup."""
    for tag in candidate_tags.values():
        if not tag:
            continue
        subprocess.run(
            ["docker", "rmi", "--no-prune", tag],
            cwd=cwd,
            check=False,
            text=True,
            capture_output=True,
        )


class Stages:
    """Run named stages, report durations, and record structured timing entries."""

    def __init__(self) -> None:
        self.started = time.monotonic()
        self.started_at = datetime.now(UTC).isoformat()
        self._lock = threading.Lock()
        self.records: list[dict[str, object]] = []

    def run(self, name: str, action):
        started = time.monotonic()
        started_iso = datetime.now(UTC).isoformat()
        print(f"promote: {name} ...", file=sys.stderr, flush=True)
        try:
            result = action()
        except BaseException as exc:
            elapsed = time.monotonic() - started
            with self._lock:
                self.records.append(
                    {
                        "stage": name,
                        "started_at": started_iso,
                        "completed_at": datetime.now(UTC).isoformat(),
                        "elapsed_seconds": round(elapsed, 3),
                        "status": "fail",
                        "error": str(exc),
                    }
                )
            raise
        elapsed = time.monotonic() - started
        print(
            f"promote: {name} pass in {elapsed:.0f}s",
            file=sys.stderr,
            flush=True,
        )
        with self._lock:
            self.records.append(
                {
                    "stage": name,
                    "started_at": started_iso,
                    "completed_at": datetime.now(UTC).isoformat(),
                    "elapsed_seconds": round(elapsed, 3),
                    "status": "pass",
                    "error": None,
                }
            )
        return result

    def elapsed(self) -> float:
        return time.monotonic() - self.started

    def summary(
        self,
        *,
        identity: dict[str, str],
        status: str,
        exit_code: int,
        error: str | None = None,
        reused_application_roles: list[str] | None = None,
    ) -> dict[str, object]:
        with self._lock:
            records = list(self.records)
        failed = next((r["stage"] for r in reversed(records) if r["status"] == "fail"), None)
        return {
            "schema": "wikijump.standing_promotion_summary.v1",
            "status": status,
            "exit_code": exit_code,
            "wikijump_sha": identity.get("wikijump_sha"),
            "standing_sha_before": identity.get("standing_sha"),
            "ftml_sha": identity.get("ftml_sha"),
            "started_at": self.started_at,
            "completed_at": datetime.now(UTC).isoformat(),
            "elapsed_seconds": round(self.elapsed(), 3),
            "failure_stage": failed,
            "error": error,
            "reused_application_roles": list(reused_application_roles or []),
            "stages": records,
        }


# Validation coverage



def changed_paths(source_root: Path, before: str, after: str) -> list[str]:
    return run(
        "git", "diff", "--no-renames", "--name-only", before, after, cwd=source_root
    ).splitlines()


# Rehearsal


def standing_serving_images(environment: dict[str, str], runtime_home: Path) -> dict[str, dict[str, object]]:
    records: dict[str, dict[str, object]] = {}
    for service in SERVICES:
        key = f"STANDING_{service.upper()}_IMAGE"
        reference = environment.get(key, "")
        if not reference:
            raise ValueError(f"the standing runtime does not record {key}")
        records[service] = refresh.image_identity(reference, runtime_home)
    return records


def serving_images_will_change(serving: dict[str, dict[str, object]], identity: dict[str, str]) -> bool:
    for image in serving.values():
        labels = image["labels"]
        if not isinstance(labels, dict):
            raise ValueError("a standing serving image is missing Docker labels")
        if labels.get("com.rokurolize.wikijump.sha") != identity["wikijump_sha"]:
            return True
        if labels.get("com.rokurolize.wikijump.ftml_sha") != identity["ftml_sha"]:
            return True
    return False


def rehearsal_reason(
    mode: str,
    migrations: list[str],
    *,
    serving_images_change: bool,
) -> str | None:
    """Why activation must be rehearsed first, or None when a failed
    activation can be undone. New migrations cannot be: the old build's
    migration check refuses a schema it does not know, so the parked
    containers would not start again. A renderer generation change can,
    because activation keeps the replaced saved-page output (see
    `snapshot_saved_page_output`)."""
    if mode == "never":
        return None
    if mode == "always":
        return "requested"
    if migrations:
        return "the schema migrations change"
    if serving_images_change:
        return "the serving images change"
    return None


PROMOTION_HARNESS_PREFIXES = (
    "install/standing/",
    "install/local/wikidot-verification/scripts/start-promotion-candidate.mjs",
    "install/local/wikidot-verification/src/standing-browser-",
    "install/prod/compose",
)
DEEPWELL_DATA_PREFIXES = (
    "deepwell/",
    "install/prod/deepwell/",
    ".cargo/",
)
DEEPWELL_DATA_FILES = {"rust-toolchain.toml"}
SKIP_SAFE_PREFIXES = ("framerail/", "install/prod/framerail/")


def classify_clone_requirement(paths: list[str]) -> dict[str, object]:
    """Classify whether the diff requires a production-data rehearsal clone.

    The safe set is deliberately narrow: only a pure Framerail change can use
    smoke mode in the initial rollout. Every unknown path fails closed."""
    if any(path.startswith("deepwell/migrations/") for path in paths):
        return {"mode": "full-clone", "class": "migration-bearing", "unclassified_paths": []}
    if any(path.startswith(DEEPWELL_DATA_PREFIXES) or path in DEEPWELL_DATA_FILES for path in paths):
        return {"mode": "full-clone", "class": "deepwell-data-plane", "unclassified_paths": []}
    if any(path.startswith(PROMOTION_HARNESS_PREFIXES) for path in paths):
        return {"mode": "full-clone", "class": "promotion-harness", "unclassified_paths": []}
    unclassified = [path for path in paths if not path.startswith(SKIP_SAFE_PREFIXES)]
    if unclassified:
        return {"mode": "full-clone", "class": "unclassified-fail-closed", "unclassified_paths": unclassified}
    return {"mode": "smoke", "class": "framerail-only-no-data-plane", "unclassified_paths": []}


def image_file_sha256(image: str, path: str, cwd: Path) -> str:
    output = run(
        "docker", "run", "--rm", "--entrypoint", "sha256sum", image, path,
        cwd=cwd,
    )
    return output.split()[0]


def verify_smoke_payload_identity(plan: dict[str, object], images: dict[str, str], source_root: Path, evidence: Path) -> dict[str, object]:
    serving = plan.get("serving_images")
    if not isinstance(serving, dict):
        raise RuntimeError("smoke mode lacks serving image identity")
    result = {"status": "pass", "payloads": {}}
    for service, binary in (("deepwell", "/usr/local/bin/deepwell"), ("wws", "/usr/local/bin/wws")):
        previous = image_file_sha256(str(serving[service]), binary, source_root)
        candidate = image_file_sha256(images[service], binary, source_root)
        result["payloads"][service] = {"path": binary, "serving_sha256": previous, "candidate_sha256": candidate, "identical": previous == candidate}
        if previous != candidate:
            refresh.atomic_json(evidence / "payload-identity.json", {**result, "status": "fail-closed"})
            raise RuntimeError(f"smoke-mode payload identity failed closed: {service} payload changed")
    refresh.atomic_json(evidence / "payload-identity.json", result)
    return result


# Live migration


SQLX_BINARY = "/usr/local/bin/sqlx"
MIGRATIONS_IN_IMAGE = "/opt/deepwell/migrations"
MIGRATION_FILENAME = re.compile(r"^([0-9]+)_.+\.sql$")


def migration_version(filename: str) -> int:
    match = MIGRATION_FILENAME.match(Path(filename).name)
    if match is None:
        raise ValueError(f"not a Deepwell migration filename: {filename}")
    return int(match.group(1))


def candidate_migration_files(source_root: Path) -> list[str]:
    directory = source_root / "deepwell" / "migrations"
    return sorted(path.name for path in directory.glob("*.sql"))


def pending_migration_files(candidate: list[str], applied_versions: set[int]) -> list[str]:
    """Candidate migrations the database has not recorded, in the order
    sqlx applies them."""
    return [
        name for name in sorted(candidate) if migration_version(name) not in applied_versions
    ]


def applied_migration_versions(database: str = STANDING_DATABASE) -> set[int]:
    present = psql(
        database, "SELECT to_regclass('public._sqlx_migrations') IS NOT NULL;\n"
    ).split()
    if present != ["t"]:
        return set()
    rows = psql(
        database, "SELECT version FROM _sqlx_migrations WHERE success ORDER BY version;\n"
    )
    return {int(value) for value in rows.split()}


@contextlib.contextmanager
def one_off_env_file(environment: dict[str, str]):
    with tempfile.NamedTemporaryFile(
        "w", encoding="utf-8", prefix="live-migration-env.", delete=False
    ) as env_file:
        os.chmod(env_file.name, 0o600)
        for key, value in environment.items():
            if "\n" in value:
                raise ValueError(f"{key} is not a single-line environment value")
            env_file.write(f"{key}={value}\n")
    try:
        yield Path(env_file.name)
    finally:
        os.unlink(env_file.name)


def apply_live_migrations(
    image: str,
    source_root: Path,
    log: Path,
    changed_migrations: list[str] | tuple[str, ...] = (),
    database: str = STANDING_DATABASE,
    deepwell: str = STANDING_DEEPWELL,
) -> dict[str, object]:
    """Apply the candidate's pending migrations to the live database.

    This is the mechanism activation's Deepwell uses, run early: a one-off
    container from the candidate image runs its own
    `sqlx migrate run --source /opt/deepwell/migrations`, which records
    version and checksum in `_sqlx_migrations` and is a no-op when nothing
    is pending. The container joins the serving Deepwell's network
    namespace and copies its environment, so `DATABASE_URL` is standing's
    own and no second credential path exists. It runs while the previous
    release keeps serving, so the migrations it applies must be
    backward-compatible with that release (see the module docstring).
    A changed migration file with no pending version still runs sqlx, so a
    checksum drift against an applied migration fails here instead of at
    activation."""
    candidate = candidate_migration_files(source_root)
    pending = pending_migration_files(candidate, applied_migration_versions(database))
    if not pending and not changed_migrations:
        return {"status": "no-op", "pending": [], "applied": []}
    inspected = render_ahead.container_inspect(deepwell)
    environment = render_ahead.runtime_environment(inspected)
    try:
        with one_off_env_file(environment) as env_file:
            run_logged(
                [
                    "docker", "run", "--rm",
                    "--network", f"container:{deepwell}",
                    "--env-file", str(env_file),
                    "--entrypoint", SQLX_BINARY,
                    image, "migrate", "run", "--source", MIGRATIONS_IN_IMAGE,
                ],
                log,
                source_root,
            )
    except RuntimeError:
        raise RuntimeError(
            f"applying the candidate migrations to the standing database failed; see {log}"
        ) from None
    remaining = pending_migration_files(candidate, applied_migration_versions(database))
    if remaining:
        raise RuntimeError(
            "the standing database is still missing migrations after the "
            f"live-migration stage: {', '.join(remaining)}"
        )
    return {"status": "pass", "pending": pending, "applied": pending}


def free_port() -> int:
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


def standing_database_password() -> str:
    """The live database password, read from the database container's own
    environment (the runtime home is the record of it)."""
    return run("docker", "exec", STANDING_DATABASE, "printenv", "POSTGRES_PASSWORD")


def clone_standing_database(volume: str, log: Path, cwd: Path, method: str) -> dict[str, object]:
    """Copy the standing database into a new volume while standing keeps serving."""
    image = run("docker", "inspect", "--format", "{{.Image}}", STANDING_DATABASE)
    run("docker", "volume", "create", "--label", "com.rokurolize.wikijump.owner=standing-rehearsal", volume)
    if method == "online-parallel":
        result = online_backup.clone_database_tree(
            STANDING_DATABASE, STANDING_DATABASE_VOLUME, image, volume, log, cwd
        )
        slot_name = str(result["slot_name"])
        remaining = -1
        for _ in range(20):
            remaining = int(_psql_scalar(
                STANDING_DATABASE,
                "SELECT count(*) FROM pg_replication_slots WHERE slot_name = '"
                + slot_name.replace("'", "''") + "'",
            ))
            if remaining == 0:
                break
            time.sleep(0.1)
        if remaining != 0:
            raise RuntimeError(
                f"the rehearsal clone temporary replication slot {slot_name} was not dropped"
            )
        return {"method": method, **result, "remaining_replication_slots": remaining}
    if method != "pg-basebackup":
        raise ValueError(f"unknown database copy method: {method}")
    with tempfile.NamedTemporaryFile("w", encoding="utf-8", delete=False) as env_file:
        os.chmod(env_file.name, 0o600)
        env_file.write(
            "PGPASSWORD=" + standing_database_password() + "\n"
        )
    try:
        run_logged(
            [
                "docker", "run", "--rm", "--user", "postgres",
                "--network", f"container:{STANDING_NAMESPACE}",
                "--env-file", env_file.name,
                "--volume", f"{volume}:/var/lib/postgresql/data",
                "--entrypoint", "pg_basebackup",
                image,
                "--host", "::1", "--username", "wikijump",
                "--pgdata", "/var/lib/postgresql/data",
                "--format", "plain", "--wal-method", "stream", "--checkpoint", "fast",
            ],
            log,
            cwd,
            label="pg_basebackup",
        )
    finally:
        os.unlink(env_file.name)
    return {"method": method}


def require_physical_fallback_capacity(evidence: Path, min_free_gib: float, method: str) -> dict[str, object]:
    db_size = int(_psql_scalar(STANDING_DATABASE, "SELECT pg_database_size(current_database());"))
    return preflight.check_disk_space_floor(
        evidence,
        rehearse=True,
        db_volume_bytes=db_size,
        min_free_gib=min_free_gib,
        database_copy=method,
    )


def clone_database_with_fallback(
    volume: str,
    log: Path,
    cwd: Path,
    evidence: Path,
    run_id: str,
    requested: str,
    fallback: str,
    min_free_gib: float,
) -> dict[str, object]:
    if requested != "backup-chain":
        return clone_standing_database(volume, log, cwd, requested)
    chain_error = None
    try:
        result = backup_chain.clone_rehearsal_database(
            volume,
            run_id,
            log,
            cwd,
            min_free_bytes=int(min_free_gib * preflight.GIB),
            run_logged=run_logged,
        )
        return {**result, "selection": "chain-validated"}
    except backup_chain.ChainUnavailable as error:
        chain_error = error
    selection = backup_chain.select_database_copy_method(requested, fallback, chain_error)
    try:
        require_physical_fallback_capacity(evidence, min_free_gib, str(selection["method"]))
    except BaseException as capacity_error:
        raise RuntimeError(
            f"backup-chain unavailable ({chain_error}); physical fallback unavailable: {capacity_error}"
        ) from capacity_error
    result = clone_standing_database(volume, log, cwd, str(selection["method"]))
    fallback_record = {
        "status": "rehearsal-database-copy-fallback",
        "from": selection.get("fallback_from"),
        "to": selection["method"],
        "reason": selection.get("fallback_reason"),
    }
    print(json.dumps(fallback_record, sort_keys=True), file=sys.stderr, flush=True)
    return {
        **result,
        "selection": "fallback",
        "fallback_from": selection.get("fallback_from"),
        "fallback_reason": selection.get("fallback_reason"),
        "fallback_details": selection.get("fallback_details"),
    }


def reclaim_backup_chain_output(
    rehearsal_state: dict[str, object],
    evidence: Path,
    *,
    adopt_chain: bool = False,
) -> None:
    database_copy = rehearsal_state.get("database_copy")
    if not isinstance(database_copy, dict) or database_copy.get("method") != "backup-chain" or database_copy.get("reclaimed"):
        return
    candidate = database_copy.get("chain_collapse") if adopt_chain else None
    result = backup_chain.reclaim_work(
        str(database_copy["work_path"]),
        volume=str(database_copy.get("volume") or "") or None,
        adopt_chain=candidate if isinstance(candidate, dict) else None,
    )
    database_copy["reclaimed"] = True
    database_copy["reclaim"] = result
    refresh.atomic_json(evidence / "rehearsal-chain-reclaim.json", result)


def text_block_object_keys() -> list[str]:
    payload = _psql_scalar(
        STANDING_DATABASE,
        "SELECT coalesce(json_agg(s3_filename ORDER BY s3_filename)::text, '[]') FROM text_block",
    )
    keys = json.loads(payload)
    if not isinstance(keys, list) or not all(isinstance(key, str) for key in keys):
        raise RuntimeError("the text_block object-key query did not return a JSON string array")
    return keys


def copyable_text_block_key(key: str) -> bool:
    return bool(re.fullmatch(r"[A-Za-z0-9_/-]+", key)) and not key.startswith("/") and not key.endswith("/") and "//" not in key


TEXT_BLOCK_COPY_SCRIPT = r'''
set -eu
set -o pipefail
mkdir -p /upper/data/deepwell-text-blocks
present=/tmp/present-text-block-keys
missing_list=/tmp/missing-text-block-keys
: > "$present"; : > "$missing_list"
copied=0; missing=0
while IFS= read -r key; do
  if [ -d "/lower/deepwell-text-blocks/$key" ]; then
    printf '%s\n' "$key" >> "$present"; copied=$((copied+1))
  else
    printf '%s\n' "$key" >> "$missing_list"; missing=$((missing+1))
  fi
done < /keys
if [ "$copied" -gt 0 ]; then
  (cd /lower/deepwell-text-blocks && tar cf - -T "$present") | tar xf - -C /upper/data/deepwell-text-blocks
fi
printf 'copied=%s\nmissing=%s\n' "$copied" "$missing"
'''


def overlay_standing_files(volume: str, upper_volume: str) -> dict[str, object]:
    """A copy-on-write view of the standing object store.

    The rehearsal's writes land in `upper_volume`; standing's volume is only
    the read-only lower layer. Rendering a page replaces its hosted text
    blocks and deletes the old objects, so standing's render-ahead and
    ordinary edits would remove, from the shared lower layer, objects the
    cloned database still names (#2650). Only the objects named by
    text_block rows are copied up front and pinned to the moment of the
    clone; an unexpected key shape falls back to the whole bucket. Missing
    objects are counted here but left for the rehearsal's consistency check;
    files stay shared."""
    lower = run(
        "docker", "volume", "inspect", "--format", "{{.Mountpoint}}", STANDING_FILES_VOLUME
    )
    run("docker", "volume", "create", "--label", "com.rokurolize.wikijump.owner=standing-rehearsal", upper_volume)
    upper_root = run("docker", "volume", "inspect", "--format", "{{.Mountpoint}}", upper_volume)
    helper = run("docker", "inspect", "--format", "{{.Image}}", STANDING_DATABASE)
    run(
        "docker", "run", "--rm", "--network", "none", "--entrypoint", "mkdir",
        "--volume", f"{upper_volume}:/upper", helper, "/upper/data", "/upper/work",
    )
    keys = text_block_object_keys()
    invalid = [key for key in keys if not copyable_text_block_key(key)]
    if invalid:
        run(
            "docker", "run", "--rm", "--network", "none", "--entrypoint", "cp",
            "--volume", f"{STANDING_FILES_VOLUME}:/lower:ro",
            "--volume", f"{upper_volume}:/upper", helper,
            "-a", f"/lower/{TEXT_BLOCKS_BUCKET}", "/upper/data/",
        )
        copy_result: dict[str, object] = {
            "copy_mode": "whole-bucket-fallback",
            "key_count": len(keys),
            "invalid_key_count": len(invalid),
            "missing": None,
        }
    else:
        with tempfile.NamedTemporaryFile("w", encoding="utf-8", delete=False) as key_file:
            os.chmod(key_file.name, 0o600)
            key_file.write("".join(key + "\n" for key in keys))
        try:
            output = run(
                "docker", "run", "--rm", "--network", "none", "--entrypoint", "sh",
                "--volume", f"{STANDING_FILES_VOLUME}:/lower:ro",
                "--volume", f"{upper_volume}:/upper",
                "--volume", f"{key_file.name}:/keys:ro", helper,
                "-c", TEXT_BLOCK_COPY_SCRIPT,
            )
        finally:
            os.unlink(key_file.name)
        counts = dict(line.split("=", 1) for line in output.splitlines() if "=" in line)
        copy_result = {
            "copy_mode": "referenced",
            "key_count": len(keys),
            "invalid_key_count": 0,
            "copied": int(counts["copied"]),
            "missing": int(counts["missing"]),
        }
    run(
        "docker", "volume", "create", "--driver", "local",
        "--label", "com.rokurolize.wikijump.owner=standing-rehearsal",
        "--opt", "type=overlay", "--opt", "device=overlay",
        "--opt", f"o=lowerdir={lower},upperdir={upper_root}/data,workdir={upper_root}/work",
        volume,
    )
    return copy_result

def deepwell_log_lines(since: datetime) -> int:
    """Lines standing's Deepwell has logged since a moment, both streams."""
    result = subprocess.run(
        ["docker", "logs", "--since", since.strftime("%Y-%m-%dT%H:%M:%SZ"), STANDING_DEEPWELL],
        capture_output=True, text=True, check=True,
    )
    return len(result.stdout.splitlines()) + len(result.stderr.splitlines())


@contextlib.contextmanager
def deepwell_paused_for_clone():
    """Freeze standing's Deepwell while the rehearsal clone is taken.

    Deepwell is the only writer of text_block rows and their objects, and
    its deferred re-render fan-out replaces them continuously. A
    replacement uploads the new objects, commits the new rows, and only
    then deletes the old objects (the cleanup is deferred past the
    commit), so standing is consistent at every instant -- but the
    database copy (pg_basebackup) and the text-block bucket copy are
    taken at different moments, and a re-render landing between them
    leaves the rehearsal database naming objects its file copy lacks.

    Pausing the container freezes both stores at one instant, and any
    instant is a consistent one for that write order: an uncommitted
    replacement still has its old objects, and a committed one already
    has its new objects. The pause covers exactly the clone segment; the
    finally path always resumes the container, and the resume is verified
    before the promotion continues.
    """
    started = datetime.now(UTC)
    run("docker", "pause", STANDING_DEEPWELL)
    try:
        # A paused container produces no new log lines; two equal samples
        # prove the render fan-out has actually stopped before the clone.
        time.sleep(3)
        lines = deepwell_log_lines(started)
        time.sleep(3)
        if deepwell_log_lines(started) != lines:
            raise RuntimeError(
                "standing Deepwell kept logging while paused for the rehearsal clone"
            )
        yield started
    finally:
        run("docker", "unpause", STANDING_DEEPWELL)
        state = run(
            "docker", "inspect", "--format",
            "{{.State.Paused}} {{.State.Running}}", STANDING_DEEPWELL,
        )
        resumed = datetime.now(UTC)
        print(
            "standing Deepwell paused for the rehearsal clone: "
            f"{started.isoformat()} .. {resumed.isoformat()}",
            flush=True,
        )
        if state != "false true":
            raise RuntimeError(
                f"standing Deepwell did not resume after the rehearsal clone pause: {state}"
            )


def missing_text_blocks(
    database_container: str,
    files_container: str,
    current_database_container: str = STANDING_DATABASE,
) -> list[str]:
    """Hosted text blocks current page revisions reference but the store lacks.

    The cloned database can name blocks a newer standing render has already
    superseded: a replacement uploads fresh objects, commits fresh rows, and
    only then deletes the old objects, so a superseded key is legitimately
    absent everywhere and no current render needs it. Only keys standing's
    own text_block rows still name are required of the rehearsal store; the
    rest are noted as superseded and skipped. Each required key is checked
    as a stored object directory in the bucket; the object store image has
    a shell but no find."""
    named = psql(database_container, "SELECT s3_filename FROM text_block ORDER BY 1").split()
    current = set(
        psql(current_database_container, "SELECT s3_filename FROM text_block ORDER BY 1").split()
    )
    required = [key for key in named if key in current]
    superseded = [key for key in named if key not in current]
    if superseded:
        print(
            "rehearsal text blocks superseded on standing and not required: "
            f"{len(superseded)}, e.g. {', '.join(superseded[:5])}",
            flush=True,
        )
    if not required:
        return []
    return subprocess.run(
        [
            "docker", "exec", "-i", files_container, "sh", "-c",
            f'while IFS= read -r key; do [ -f "/data/{TEXT_BLOCKS_BUCKET}/$key/xl.meta" ] || echo "$key"; done',
        ],
        input="\n".join(required) + "\n", check=True, text=True, capture_output=True,
    ).stdout.split()


def remove_volumes(*names: str) -> None:
    for name in names:
        subprocess.run(["docker", "volume", "rm", "--force", name], capture_output=True)


def _stale_saved_pages_from_where(
    expected: str, scp_wiki_slugs: list[str] | None = None
) -> str:
    """The one stale-page predicate, shared by the count and the ID query:
    a live page whose latest revision was not compiled by `expected`."""
    sql = (
        "FROM page p JOIN page_revision pr "
        "ON pr.revision_id = p.latest_revision_id WHERE p.deleted_at IS NULL "
        "AND pr.compiled_generator <> '" + expected.replace("'", "''") + "'"
    )
    if scp_wiki_slugs is not None:
        quoted = ", ".join("'" + slug.replace("'", "''") + "'" for slug in scp_wiki_slugs)
        sql += (
            " AND p.site_id = (SELECT site_id FROM site WHERE slug = 'scp-wiki')"
            f" AND p.slug IN ({quoted})"
        )
    return sql


def _psql_scalar(database_container: str, sql: str) -> str:
    return run(
        "docker", "exec", database_container, "sh", "-c",
        'PGPASSWORD="$POSTGRES_PASSWORD" exec psql -h ::1 -U "$POSTGRES_USER" '
        '-d "$POSTGRES_DB" -At -v ON_ERROR_STOP=1 -c "$1"',
        "sh", sql,
    )


def saved_page_staleness(
    database_container: str, expected: str, scp_wiki_slugs: list[str] | None = None
) -> int:
    return int(
        _psql_scalar(
            database_container,
            "SELECT count(*) " + _stale_saved_pages_from_where(expected, scp_wiki_slugs),
        )
    )


def saved_page_stale_ids(database_container: str, expected: str) -> list[int]:
    """Page IDs failing the stale predicate, ascending."""
    output = _psql_scalar(
        database_container,
        "SELECT p.page_id " + _stale_saved_pages_from_where(expected) + " ORDER BY p.page_id",
    )
    return [int(value) for value in output.split()]


def database_clock(database: str = STANDING_DATABASE) -> str:
    """The database's clock, for comparing against `compiled_at` values
    the database-adjacent writers recorded."""
    return psql(database, "SELECT clock_timestamp();\n").splitlines()[0].strip()


SAVED_PAGE_OUTPUT_COLUMNS = (
    "revision_id",
    "compiled_body_html_hash",
    "compiled_body_styles_hash",
    "compiled_top_bar_html_hash",
    "compiled_side_bar_html_hash",
    "compiled_at",
    "compiled_generator",
)


def psql(container: str, script: str) -> str:
    return subprocess.run(
        [
            "docker", "exec", "-i", container, "sh", "-c",
            'PGPASSWORD="$POSTGRES_PASSWORD" exec psql -q -h ::1 -U "$POSTGRES_USER" '
            '-d "$POSTGRES_DB" -At -v ON_ERROR_STOP=1 --single-transaction',
        ],
        input=script, check=True, text=True, capture_output=True,
    ).stdout


def snapshot_saved_page_output(path: Path, database: str = STANDING_DATABASE) -> int:
    """Keep the compiled output that activating a new renderer generation
    replaces, so a failed activation can put it back for the old build
    instead of leaving every saved page stale to it."""
    columns = ", ".join(SAVED_PAGE_OUTPUT_COLUMNS)
    data = psql(
        database,
        f"COPY (SELECT {columns} FROM page_revision WHERE revision_id IN "
        "(SELECT latest_revision_id FROM page WHERE deleted_at IS NULL) "
        "ORDER BY revision_id) TO STDOUT;\n",
    )
    path.write_text(data, encoding="utf-8")
    os.chmod(path, 0o600)
    return len(data.splitlines())


def restore_saved_page_output(
    path: Path,
    promoted_generator: str,
    database: str = STANDING_DATABASE,
    cache: str = STANDING_CACHE,
    switch_started_at: str | None = None,
) -> int:
    """Put the snapshot back on revisions the new build has not rendered
    since (their generator is still the promoted one), and move every site's
    public-content fence so no cached response from the new build is served.

    Rows compiled at or after `switch_started_at` (the database clock
    captured before parking) are not restored: a post-flip in-place
    rerender already replaced their output, and the compiled-at guard
    pairs restored HTML with its own blocks — HTML reaches its hosted
    text blocks by (page, index) — so restoring would silently regress
    them under a generator the old build accepts. Post-rollback
    convergence renders those pages with the old build instead."""
    columns = ", ".join(SAVED_PAGE_OUTPUT_COLUMNS)
    assignments = ", ".join(f"{column} = saved.{column}" for column in SAVED_PAGE_OUTPUT_COLUMNS[1:])
    generator = promoted_generator.replace("'", "''")
    guard = ""
    if switch_started_at is not None:
        guard = (
            "AND page_revision.compiled_at < '"
            + switch_started_at.replace("'", "''")
            + "' "
        )
    output = psql(
        database,
        "CREATE TEMPORARY TABLE saved ON COMMIT DROP AS "
        f"SELECT {columns} FROM page_revision WITH NO DATA;\n"
        f"COPY saved ({columns}) FROM STDIN;\n"
        + path.read_text(encoding="utf-8")
        + "\\.\n"
        + f"WITH restored AS (UPDATE page_revision SET {assignments} FROM saved "
        "WHERE page_revision.revision_id = saved.revision_id "
        f"AND page_revision.compiled_generator = '{generator}' {guard}RETURNING 1) "
        "SELECT count(*) FROM restored;\n",
    )
    sites = psql(database, "SELECT site_id FROM site ORDER BY site_id;\n").split()
    for site_id in sites:
        run(
            "docker", "exec", cache, "valkey-cli", "INCR",
            f"deepwell:public-content:site:{site_id}:version",
        )
    return int(output.split()[-1])


def http_canary(url: str, resolve: str | None = None) -> dict[str, object]:
    args = ["curl", "--silent", "--show-error", "--fail", "--location", "--insecure", "--max-time", "30"]
    if resolve:
        args += ["--resolve", resolve]
    body = run(*args, url)
    if "scp-9506" not in body.lower() or "page-content" not in body:
        raise RuntimeError(f"canary {url} returned an unexpected document")
    return {"url": url, "status": "pass", "required_markers": ["scp-9506", "page-content"]}


# Caddy keeps port 443 across activation, but its routes come from Deepwell's
# `caddyfile` RPC, which its own cron only reloads every five minutes. Run the
# cron's command as the cron's user, then compare the loaded configuration
# with the adapted Caddyfile Deepwell renders now.
GATEWAY_RELOAD_SCRIPT = r"""set -e
/usr/local/bin/wikijump-update-caddyfile > /dev/null
rendered=$(mktemp)
trap 'rm -f "$rendered"' EXIT
curl -fsS http://deepwell:2747/jsonrpc -X POST \
	-H @/run/wikijump/deepwell-authorization-header \
	--json @/etc/caddy-request.json | jq -er .result > "$rendered"
expected=$(caddy adapt --config "$rendered" --adapter caddyfile 2> /dev/null | jq -S . | sha256sum)
loaded=$(curl -fsS http://localhost:2019/config/ | jq -S . | sha256sum)
echo "${expected%% *} ${loaded%% *}"
"""


def reload_gateway(attempts: int = 3, delay: float = 5.0) -> dict[str, object]:
    """Load the Caddyfile the running Deepwell renders into standing Caddy."""
    for attempt in range(1, attempts + 1):
        try:
            output = run(
                "docker", "exec", "--user", "daemon", STANDING_NAMESPACE,
                "sh", "-c", GATEWAY_RELOAD_SCRIPT,
            )
        except subprocess.CalledProcessError as error:
            if attempt == attempts:
                raise RuntimeError(f"gateway reload failed: {error.stderr.strip()}") from error
            time.sleep(delay)
            continue
        expected, loaded = output.split()
        if expected != loaded:
            raise RuntimeError("standing Caddy did not load the Caddyfile Deepwell renders")
        return {"status": "pass", "attempts": attempt, "config_sha256": loaded}
    raise AssertionError("unreachable")


def browser_canary_slugs(source_root: Path) -> list[str]:
    """The pages the browser parity loads, from its own canary contract."""
    return json.loads(
        run(
            "node", "--input-type=module", "-e",
            "const m = await import('./install/local/wikidot-verification/src/standing-browser-canaries.mjs');"
            "console.log(JSON.stringify(m.STANDING_BROWSER_CANARIES.map((c) => c.slug)));",
            cwd=source_root,
        )
    )


def rerender_rehearsal_pages(project: str, image: str, slugs: list[str]) -> dict[str, object]:
    """Render the canary pages on the rehearsal with its own configuration.

    The copied saved pages were rendered by standing, so their embedded URLs
    name standing's origin, which the rehearsal does not serve. Marking only
    these pages stale on the copy lets render-ahead render them with the new
    image and the rehearsal's configuration; restarting its Deepwell promotes
    them, as activation would."""
    total_started = time.monotonic()
    database = f"{project}-database-1"
    deepwell = f"{project}-deepwell-1"
    quoted = ", ".join("'" + slug.replace("'", "''") + "'" for slug in slugs)
    mark_started = time.monotonic()
    page_ids = [
        int(value)
        for value in psql(
            database,
            "WITH canary AS (SELECT p.page_id, p.latest_revision_id FROM page p "
            "JOIN site s ON s.site_id = p.site_id "
            f"WHERE s.slug = 'scp-wiki' AND p.slug IN ({quoted}) AND p.deleted_at IS NULL), "
            "marked AS (UPDATE page_revision SET compiled_generator = 'rehearsal-rerender' "
            "WHERE revision_id IN (SELECT latest_revision_id FROM canary) RETURNING 1) "
            "SELECT page_id FROM canary;\n",
        ).split()
    ]
    mark_seconds = time.monotonic() - mark_started
    if len(page_ids) != len(slugs):
        raise RuntimeError(f"the rehearsal has {len(page_ids)} of the {len(slugs)} canary pages")
    render_started = time.monotonic()
    inspected = render_ahead.container_inspect(deepwell)
    migration = run("docker", "run", "--rm", "--entrypoint", "cat", image, render_ahead.MIGRATION_PATH)
    render_ahead.require_idempotent_migration(migration)
    render_ahead.psql(database, migration)
    with tempfile.TemporaryDirectory() as directory:
        summary = render_ahead.render_pass(
            image, deepwell,
            render_ahead.config_mount(inspected),
            render_ahead.runtime_environment(inspected),
            render_ahead.render_ahead_settings(len(page_ids), 200, render_ahead.utc_now(), page_ids),
            Path(directory) / "render.log",
        )
    render_seconds = time.monotonic() - render_started
    if summary["rendered"] != len(page_ids) or summary["failed"]:
        raise RuntimeError(f"the rehearsal could not render its canary pages: {summary['failures']}")
    restart_started = time.monotonic()
    run("docker", "restart", deepwell)
    restart_seconds = time.monotonic() - restart_started
    health_started = time.monotonic()
    deadline = time.monotonic() + 300
    while run("docker", "inspect", "--format", "{{.State.Health.Status}}", deepwell) != "healthy":
        if time.monotonic() > deadline:
            raise RuntimeError("the rehearsal Deepwell did not become healthy after its restart")
        time.sleep(1)
    health_seconds = time.monotonic() - health_started
    return {
        "pages": len(page_ids),
        "slugs": slugs,
        "timings": {
            "mark_stale_seconds": round(mark_seconds, 3),
            "render_seconds": round(render_seconds, 3),
            "docker_restart_seconds": round(restart_seconds, 3),
            "health_wait_seconds": round(health_seconds, 3),
            "total_seconds": round(time.monotonic() - total_started, 3),
        },
    }


# Activation catch-up and post-rollback convergence

# Total wall-clock bound for one convergence loop, on top of the round
# bound (`render_ahead.CATCH_UP_ROUNDS`) it reuses.
ACTIVATION_CATCH_UP_TIMEOUT_SECONDS = 900


def default_render_ahead_concurrency() -> int:
    raw = os.environ.get("DEEPWELL_RENDER_AHEAD_CONCURRENCY")
    if raw is None:
        return render_ahead.DEFAULT_PAGE_CONCURRENCY
    value = int(raw)
    if value < 1:
        raise ValueError("DEEPWELL_RENDER_AHEAD_CONCURRENCY must be positive")
    return value


def default_render_ahead_shards() -> int:
    raw = os.environ.get("DEEPWELL_RENDER_AHEAD_SHARDS")
    if raw is None:
        return 1
    value = int(raw)
    if value < 1:
        raise ValueError("DEEPWELL_RENDER_AHEAD_SHARDS must be positive")
    return value


def render_delta_pages(
    image: str,
    page_ids: list[int] | None,
    log_path: Path,
    *,
    dry_run: bool = False,
    concurrency: int | None = None,
    database: str = STANDING_DATABASE,
    deepwell: str = STANDING_DEEPWELL,
) -> dict[str, object]:
    """Render `page_ids` into render-ahead rows with `image`, following
    `rerender_rehearsal_pages`: the image's idempotent render-ahead
    migration runs first (so this also works when the render-ahead stage
    was not needed), and the pass joins the running Deepwell's network
    namespace. A dry run renders nothing; its summary still carries the
    image's own `compiled_generator`."""
    if page_ids is not None and not page_ids and not dry_run:
        raise ValueError("a page-limited render needs page IDs")
    inspected = render_ahead.container_inspect(deepwell)
    migration = run("docker", "run", "--rm", "--entrypoint", "cat", image, render_ahead.MIGRATION_PATH)
    render_ahead.require_idempotent_migration(migration)
    render_ahead.psql(database, migration)
    cap = default_render_ahead_concurrency() if concurrency is None else concurrency

    def invoke() -> dict[str, object]:
        return render_ahead.render_pass(
            image, deepwell,
            render_ahead.config_mount(inspected),
            render_ahead.runtime_environment(inspected),
            render_ahead.render_ahead_settings(
                min(len(page_ids), cap) if page_ids else cap,
                200, render_ahead.utc_now(), page_ids, dry_run
            ),
            log_path,
        )

    if dry_run:
        summary = invoke()
    else:
        # The certificate is the only witness that earlier rows are part of
        # a converged whole-corpus campaign. Hold the same lock across this
        # page-limited render so a continuous worker cannot reuse that
        # witness while rows it does not account for are being written.
        with render_ahead.campaign_lock(render_ahead.default_campaign_state_dir()):
            render_ahead.invalidate_campaign_certificates(render_ahead.default_campaign_state_dir())
            summary = invoke()
    # A page that failed its render (e.g. the serving deadline under load)
    # is reported, not raised: it stays stale and the caller's next bounded
    # round retries it, as render_ahead's own tail retries do. Only a
    # failed render *process* (nonzero exit, in render_pass) raises.
    return summary


def restart_standing_deepwell(
    runtime_home: Path, override_file: Path, health_timeout: int
) -> dict[str, str]:
    """Restart standing Deepwell so it promotes valid ahead rows at
    startup, then require the whole runtime healthy again."""
    run("docker", "restart", STANDING_DEEPWELL)
    return refresh.wait_for_health(runtime_home, override_file, health_timeout)


def mark_link_readers_stale(page_ids: list[int], database: str = STANDING_DATABASE) -> None:
    """Mark readers' latest revisions stale to the running generator (the
    `rerender_rehearsal_pages` marking), so a page-limited render pass
    selects them even though they already carry the target generator."""
    quoted = ", ".join(str(int(page_id)) for page_id in page_ids)
    psql(
        database,
        "UPDATE page_revision SET compiled_generator = 'activation-link-rerender' "
        "WHERE revision_id IN (SELECT latest_revision_id FROM page "
        f"WHERE page_id IN ({quoted}) AND deleted_at IS NULL "
        "AND latest_revision_id IS NOT NULL);\n",
    )


def render_ahead_link_readers(render_ahead_result: dict[str, object]) -> list[int]:
    """Link readers the render-ahead stage's own passes reported, from its
    summary; empty when that stage did not run or its summary is unreadable."""
    if render_ahead_result.get("status") != "pass":
        return []
    summary_path = render_ahead_result.get("summary_path")
    if not isinstance(summary_path, str):
        return []
    try:
        data = json.loads(Path(summary_path).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return []
    readers = data.get("link_reader_page_ids")
    if not isinstance(readers, list):
        return []
    return [int(page_id) for page_id in readers]


def _converge_stale_pages(
    expected: str,
    image: str,
    evidence: Path,
    runtime_home: Path,
    override_file: Path,
    health_timeout: int,
    *,
    log_prefix: str,
    settle_link_readers: bool,
    known_link_readers: list[int] | tuple[int, ...] = (),
) -> dict[str, object]:
    """Bounded stale-page convergence against the running Deepwell: render
    the stale delta with `image`, restart Deepwell to promote it, reload
    the gateway, re-count. Returns the final stale count (never raises on
    non-convergence; raises on render/restart failures)."""
    started = time.monotonic()
    stale = saved_page_staleness(STANDING_DATABASE, expected)
    result: dict[str, object] = {"rounds": [], "link_reader_rounds": []}
    if not stale:
        result["stale_pages_remaining"] = 0
        return result
    links_before = render_ahead.link_digests(STANDING_DATABASE) if settle_link_readers else None
    readers = set(known_link_readers)
    for round_number in range(1, render_ahead.CATCH_UP_ROUNDS + 1):
        if time.monotonic() - started > ACTIVATION_CATCH_UP_TIMEOUT_SECONDS:
            break
        page_ids = saved_page_stale_ids(STANDING_DATABASE, expected)
        if not page_ids:
            # The count and the ID query are separate reads: a view or
            # fan-out render between them can clear every stale page.
            stale = 0
            break
        summary = render_delta_pages(
            image, page_ids, evidence / f"{log_prefix}-{round_number}.log"
        )
        readers |= render_ahead.link_readers(summary)
        restart_standing_deepwell(runtime_home, override_file, health_timeout)
        reload_gateway()
        stale = saved_page_staleness(STANDING_DATABASE, expected)
        result["rounds"].append(
            {
                "round": round_number, "pages": len(page_ids), "stale_after": stale,
                "failed": int(summary.get("failed") or 0),
                "failed_page_ids": list(summary.get("failed_page_ids") or []),
            }
        )
        if not stale:
            break
    if stale or not settle_link_readers or links_before is None:
        result["stale_pages_remaining"] = stale
        return result
    # A catch-up render can move the link graph; known readers already at
    # the target generator are not re-rendered by render-ahead (#2738), so
    # settle them the way render_ahead.verify_with_catch_up does: mark,
    # re-render, restart, until a round leaves every link unchanged.
    changed = set(render_ahead.changed_pages(links_before, render_ahead.link_digests(STANDING_DATABASE)))
    result["link_pages_changed"] = sorted(changed)
    if changed and readers:
        for round_number in range(1, render_ahead.MAX_READER_ROUNDS + 1):
            if not changed or not readers:
                break
            if time.monotonic() - started > ACTIVATION_CATCH_UP_TIMEOUT_SECONDS:
                # The total bound spans both loops: readers can be many,
                # and an unbounded settle would hold the flip open.
                raise RuntimeError(
                    "activation catch-up exceeded its time bound "
                    f"({ACTIVATION_CATCH_UP_TIMEOUT_SECONDS}s) while settling link readers"
                )
            before = render_ahead.link_digests(STANDING_DATABASE)
            requested = sorted(readers)
            mark_link_readers_stale(requested)
            summary = render_delta_pages(
                image, requested, evidence / f"{log_prefix}-link-readers-{round_number}.log"
            )
            readers |= render_ahead.link_readers(summary)
            restart_standing_deepwell(runtime_home, override_file, health_timeout)
            reload_gateway()
            stale = saved_page_staleness(STANDING_DATABASE, expected)
            changed = set(
                render_ahead.changed_pages(before, render_ahead.link_digests(STANDING_DATABASE))
            )
            result["link_reader_rounds"].append(
                {
                    "round": round_number, "pages": len(requested), "stale_after": stale,
                    "failed": int(summary.get("failed") or 0),
                    "failed_page_ids": list(summary.get("failed_page_ids") or []),
                }
            )
            if stale:
                break
        if changed:
            raise RuntimeError(
                f"links of {len(changed)} pages did not settle after "
                f"{render_ahead.MAX_READER_ROUNDS} link-reader rounds during activation catch-up"
            )
    result["stale_pages_remaining"] = stale
    result["link_reader_page_ids"] = sorted(readers)
    return result


def converge_saved_pages(
    expected: str,
    image: str,
    evidence: Path,
    runtime_home: Path,
    override_file: Path,
    health_timeout: int,
    known_link_readers: list[int] | tuple[int, ...] = (),
) -> dict[str, object]:
    """Activation freshness after the flip. A zero first count is exactly
    the historical behavior (no render, no restart); otherwise converge in
    bounded rounds and keep the historical failure when it does not."""
    result = _converge_stale_pages(
        expected, image, evidence, runtime_home, override_file, health_timeout,
        log_prefix="activation-catch-up",
        settle_link_readers=True,
        known_link_readers=known_link_readers,
    )
    stale = int(result["stale_pages_remaining"])
    if stale:
        message = f"standing serves {stale} stale saved pages"
        failed = [
            page_id
            for entry in [*result["rounds"], *result["link_reader_rounds"]]
            for page_id in entry.get("failed_page_ids", [])
        ]
        if failed:
            message += f"; catch-up renders failed for pages {failed[:20]}"
        raise RuntimeError(message)
    return result


def recover_stale_saved_pages(
    old_image: str,
    evidence: Path,
    runtime_home: Path,
    override_file: Path,
    health_timeout: int,
) -> int:
    """After a rollback, render pages left stale to the old build with the
    old image (its generator comes from the image's own dry-run summary),
    bounded the same way. Returns the stale count that remains."""
    probe = render_delta_pages(
        old_image, None, evidence / "rollback-render-probe.log", dry_run=True
    )
    old_generator = probe["compiled_generator"]
    if not isinstance(old_generator, str) or not old_generator:
        raise RuntimeError("the rollback image did not report its compiled generator")
    result = _converge_stale_pages(
        old_generator, old_image, evidence, runtime_home, override_file,
        health_timeout,
        log_prefix="rollback-catch-up",
        settle_link_readers=False,
    )
    return int(result["stale_pages_remaining"])


# Browser parity


def browser_reference(path: Path) -> dict[str, str]:
    """The retained live Wikidot reference the browser parity compares to.

    It is captured once (`run-standing-browser-parity.mjs --mode
    live-reference`) and replayed by every promotion; recapture it only when
    the canary contract or the live pages change."""
    manifest = json.loads((path / "reference.json").read_text(encoding="utf-8"))
    if manifest.get("schema") != BROWSER_REFERENCE_SCHEMA:
        raise ValueError(f"{path / 'reference.json'} is not a standing browser reference")
    ledger = path / manifest["live_reference_ledger"]
    return {
        "policy": str(path / manifest["live_completion_policy"]),
        "ledger": str(ledger),
        "cache_dir": manifest["source_response_cache_dir"],
        "cache_identity": manifest["source_response_cache_identity"],
        "browser": manifest["browser_executable"],
        # Cross-origin responses vary by Origin, so the retained responses
        # replay only for the candidate origin they were captured from.
        "candidate_port": int(manifest["candidate_public_port"]),
    }


def browser_parity(
    source_root: Path, mode: str, output: Path, reference: dict[str, str], binding: list[str], log: Path
) -> dict[str, object]:
    stdout = run_logged(
        [
            "node", str(VERIFICATION / "scripts" / "run-standing-browser-parity.mjs"),
            "--mode", mode,
            "--output-dir", str(output),
            "--live-completion-policy", reference["policy"],
            "--live-reference-ledger", reference["ledger"],
            "--source-response-cache-dir", reference["cache_dir"],
            "--source-response-cache-identity", reference["cache_identity"],
            "--browser-root", "framerail",
            "--browser-executable", reference["browser"],
            *binding,
        ],
        log,
        source_root,
    )
    result = last_json_line(stdout)
    if result.get("status") != "pass":
        raise RuntimeError(f"{mode} browser parity did not pass; see {output}")
    return {"status": "pass", "output_dir": str(output)}


# Promotion


def prepare_promotion_checkout(repository: Path, checkout: Path) -> Path:
    """The persistent checkout promotions run from, moved to the fetched
    origin/develop.

    It keeps its cargo target directory, node_modules and test build between
    promotions, so a promotion that must run checks compiles incrementally
    instead of from a fresh worktree. It must be clean; it is never reset."""
    run("git", "-C", str(repository), "fetch", "--quiet", "origin", "develop")
    if not checkout.exists():
        checkout.parent.mkdir(parents=True, exist_ok=True)
        run("git", "-C", str(repository), "worktree", "add", "--detach", str(checkout), "origin/develop")
        return checkout
    common = lambda root: Path(root, run("git", "-C", str(root), "rev-parse", "--git-common-dir")).resolve()
    if common(checkout) != common(repository):
        raise ValueError(f"{checkout} is not a worktree of {repository}")
    if run("git", "-C", str(checkout), "status", "--porcelain", "--untracked-files=all"):
        raise ValueError(f"the promotion checkout {checkout} has local changes; it is never reset")
    run("git", "-C", str(checkout), "checkout", "--quiet", "--detach", "origin/develop")
    return checkout


def run_from_source_root(source_root: Path, *, force_reexec: bool = False) -> None:
    """Re-run this command from the promoted source's own promote.py, so the
    orchestrator is the one that source ships."""
    own = source_root / "install" / "standing" / "promote.py"
    if not force_reexec and Path(__file__).resolve() == own.resolve():
        return
    arguments = [argument for argument in sys.argv[1:]]
    if not any(
        argument == "--source-root" or argument.startswith("--source-root=")
        for argument in arguments
    ):
        arguments = ["--source-root", str(source_root), *arguments]
    os.execv(sys.executable, [sys.executable, str(own), *arguments])




def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--source-root",
        type=Path,
        help="a clean checkout of the fetched origin/develop; by default the persistent "
        "promotion checkout under the state directory, moved to origin/develop",
    )
    parser.add_argument("--runtime-home", type=Path, default=refresh.DEFAULT_RUNTIME_HOME)
    parser.add_argument("--evidence-dir", type=Path)
    parser.add_argument(
        "--browser-reference", type=Path, default=state_root() / "standing-browser-reference"
    )
    parser.add_argument(
        "--rehearse",
        choices=("auto", "always", "never"),
        default="auto",
        help="auto rehearses when migrations or serving images change; never skips rehearsal",
    )
    parser.add_argument("--health-timeout-seconds", type=int, default=600)
    parser.add_argument(
        "--database-copy",
        choices=("backup-chain", "online-parallel", "pg-basebackup"),
        default="backup-chain",
        help="rehearsal database copy mechanism",
    )
    parser.add_argument(
        "--database-copy-fallback",
        choices=("online-parallel", "pg-basebackup", "none"),
        default="online-parallel",
        help="physical copy used when the backup chain cannot serve; none fails instead",
    )
    parser.add_argument(
        "--min-free-gib",
        type=float,
        default=10.0,
        help="minimum free GiB required on the promotion volume before build/clone (0 disables)",
    )
    parser.add_argument(
        "--render-ahead-concurrency",
        type=int,
        default=None,
        help="concurrent render tasks for render_ahead.py and catch-up (defaults to DEEPWELL_RENDER_AHEAD_CONCURRENCY or 24)",
    )
    parser.add_argument(
        "--render-ahead-shards",
        type=int,
        default=None,
        help="parallel shards for render_ahead.py (defaults to DEEPWELL_RENDER_AHEAD_SHARDS or 1)",
    )
    return parser.parse_args()


@contextlib.contextmanager
def pinned_source(repository: Path, target: str):
    with tempfile.TemporaryDirectory(prefix="standing-promotion-") as directory:
        checkout = Path(directory).resolve() / "source"
        try:
            run("git", "worktree", "add", "--detach", str(checkout), target, cwd=repository)
            yield checkout
        finally:
            try:
                run("git", "worktree", "remove", "--force", str(checkout), cwd=repository)
            except subprocess.CalledProcessError:
                entries = run("git", "worktree", "list", "--porcelain", "-z", cwd=repository)
                if f"worktree {checkout}" in entries.split("\0"):
                    raise


def resolve_build_tools() -> None:
    """Resolve user toolchains for non-interactive promotion shells."""
    if not shutil.which("node"):
        nvm = Path(os.environ.get("NVM_DIR") or Path.home() / ".nvm")
        if (nvm / "nvm.sh").is_file():
            result = subprocess.run(
                ["bash", "--noprofile", "--norc", "-c",
                 'source "$NVM_DIR/nvm.sh" --no-use >/dev/null && nvm which default'],
                env={**os.environ, "NVM_DIR": str(nvm)},
                text=True, capture_output=True, timeout=15,
            )
            node = Path(result.stdout.strip())
            if result.returncode == 0 and node.is_absolute() and node.is_file() and os.access(node, os.X_OK):
                os.environ["PATH"] = os.pathsep.join((str(node.parent), os.environ["PATH"]))
        if not shutil.which("node"):
            raise RuntimeError("Node.js missing from PATH. Install Node.js or set an installed nvm default.")
    if not shutil.which("cargo"):
        cargo_bin = Path(os.environ.get("CARGO_HOME") or Path.home() / ".cargo") / "bin"
        if shutil.which("cargo", path=str(cargo_bin)):
            os.environ["PATH"] = os.pathsep.join((os.environ["PATH"], str(cargo_bin)))


def main() -> int:
    args = parse_args()
    if args.source_root is None:
        source_root = prepare_promotion_checkout(
            Path(__file__).resolve().parents[2], state_root() / "promotion-checkout"
        )
        run_from_source_root(source_root, force_reexec=True)
    else:
        source_root = args.source_root.resolve()
        run_from_source_root(source_root)
    resolve_build_tools()
    if run("git", "status", "--porcelain", cwd=source_root):
        raise ValueError("source checkout must be clean")
    target = run("git", "rev-parse", "HEAD^{commit}", cwd=source_root)
    with pinned_source(source_root, target) as checkout:
        return promote_checkout(args, checkout)


def promote_checkout(args: argparse.Namespace, source_root: Path) -> int:
    runtime_home = args.runtime_home.resolve()
    stages = Stages()
    started_at = datetime.now(UTC)

    # 1. identity
    def identity_stage():
        identity = refresh.repository_identity(source_root)
        environment = refresh.read_environment(runtime_home / ".env")
        # A previous failed promotion must not be mistaken for an already-current
        # runtime or allowed to fail much later inside render-ahead.
        refresh.require_standing_applications_running(runtime_home)
        standing_sha = environment.get("STANDING_WIKIJUMP_SHA", "")
        if not GIT_OBJECT.fullmatch(standing_sha):
            raise ValueError("the standing runtime does not record its source revision")
        return {**identity, "standing_sha": standing_sha}

    identity = stages.run("identity", identity_stage)
    target, standing_sha = identity["wikijump_sha"], identity["standing_sha"]
    if target == standing_sha:
        print(json.dumps({"status": "current", "wikijump_sha": target}))
        return 0
    evidence = (
        args.evidence_dir
        or state_root() / "promotions" / f"{target[:12]}-{started_at.strftime('%Y%m%dT%H%M%SZ')}"
    ).resolve()
    evidence.mkdir(mode=0o700, parents=True, exist_ok=False)
    override_file = source_root / "install" / "standing" / "refresh.compose.yaml"
    return promote(args, source_root, runtime_home, override_file, identity, evidence, stages)


def promote(args, source_root, runtime_home, override_file, identity, evidence, stages) -> int:
    """Run promotion stages and always write structured summary.json to evidence."""
    target, standing_sha = identity["wikijump_sha"], identity["standing_sha"]
    outcome: dict[str, object] = {"status": "fail", "exit_code": 1, "error": None, "reused": []}
    candidate_tags: dict[str, str] = {}
    rehearsal_state: dict[str, object] = {"preserve_resources": False}

    @contextlib.contextmanager
    def _record_summary():
        try:
            yield
        except BaseException as exc:
            outcome["error"] = str(exc)
            raise
        finally:
            if candidate_tags and not rehearsal_state["preserve_resources"]:
                untag_candidate_images(candidate_tags, source_root)
            refresh.atomic_json(
                evidence / "summary.json",
                stages.summary(
                    identity=identity,
                    status=str(outcome["status"]),
                    exit_code=int(outcome["exit_code"]),
                    error=outcome["error"],  # type: ignore[arg-type]
                    reused_application_roles=list(outcome["reused"]),  # type: ignore[arg-type]
                ),
            )

    rehearsal_volumes = {
        "database": f"wjrehearsal-{target[:12]}-postgres",
        "files": f"wjrehearsal-{target[:12]}-files",
        "files_upper": f"wjrehearsal-{target[:12]}-files-upper",
    }

    def clone_stage():
        # A previous run at this head may have preserved its rehearsal
        # volumes (forensics on a failed candidate); the database copy needs
        # an empty target, so always clone into fresh volumes.
        remove_volumes(*rehearsal_volumes.values())
        database_copy = None
        object_copy = None
        try:
            with deepwell_paused_for_clone():
                database_copy = clone_database_with_fallback(
                    rehearsal_volumes["database"], evidence / "rehearsal-clone.log", source_root,
                    evidence, evidence.name, args.database_copy, args.database_copy_fallback,
                    args.min_free_gib,
                )
                object_copy = overlay_standing_files(rehearsal_volumes["files"], rehearsal_volumes["files_upper"])
            result = {
                "status": "pass",
                "database_copy": database_copy,
                "object_copy": object_copy,
            }
            refresh.atomic_json(evidence / "rehearsal-clone.json", result)
            rehearsal_state["database_copy"] = database_copy
            return {**rehearsal_volumes, "database_copy": database_copy, "object_copy": object_copy}
        except BaseException as error:
            refresh.atomic_json(
                evidence / "rehearsal-clone.json",
                {
                    "status": "fail",
                    "error": str(error),
                    "database_copy": database_copy,
                    "object_copy": object_copy,
                },
            )
            if database_copy is not None:
                rehearsal_state["database_copy"] = database_copy
                if not rehearsal_state["preserve_resources"]:
                    reclaim_backup_chain_output(rehearsal_state, evidence)
            raise

    with _record_summary():
        reference = browser_reference(args.browser_reference)

        # 2. plan
        def plan_stage():
            changed = changed_paths(source_root, standing_sha, target)
            expected_generator = refresh.expected_compiled_generator(source_root)
            stale = saved_page_staleness(STANDING_DATABASE, expected_generator)
            migrations = sorted(path for path in changed if path.startswith("deepwell/migrations/"))
            wws_changed = any(
                path == "rust-toolchain.toml" or path.startswith(("wws/", "install/prod/wws/", ".cargo/"))
                for path in changed
            )
            environment = refresh.read_environment(runtime_home / ".env")
            serving = standing_serving_images(environment, runtime_home)
            serving_images_change = serving_images_will_change(serving, identity)
            clone_class = classify_clone_requirement(changed)
            pending = pending_migration_files(
                candidate_migration_files(source_root), applied_migration_versions()
            )
            reason = rehearsal_reason(
                args.rehearse, migrations, serving_images_change=serving_images_change
            )
            smoke_safe = not migrations and not pending and stale == 0
            if clone_class["mode"] == "smoke" and args.rehearse == "auto" and smoke_safe:
                reason = None
            elif args.rehearse == "auto":
                reason = f"clone classifier: {clone_class['class']}" if clone_class["mode"] == "full-clone" else "clone classifier: migration or render-ahead guard"
            return {
                "changed_paths": len(changed),
                "clone_classification": clone_class,
                "expected_compiled_generator": expected_generator,
                "stale_pages_before": stale,
                "render_ahead": stale > 0,
                "migration_changes": migrations,
                "pending_migrations": pending,
                "reuse_wws": not wws_changed,
                "serving_images": {service: image["id"] for service, image in serving.items()},
                "rehearse": reason is not None,
                "rehearsal_reason": reason,
                "candidate_smoke": clone_class["mode"] == "smoke" and args.rehearse == "auto" and smoke_safe,
            }

        plan = stages.run("plan", plan_stage)

        def preflight_stage():
            return preflight.run_preflight(
                source_root,
                runtime_home,
                evidence,
                rehearse=plan["rehearse"],
                migration_changes=plan["migration_changes"],
                min_free_gib=args.min_free_gib,
                database_container=STANDING_DATABASE,
                database_copy=args.database_copy,
            )

        stages.run("preflight", preflight_stage)

        def release_validation_stage():
            # Standing promotion is a release boundary. The per-PR tier carries
            # targeted tests and formatting only; Clippy and the full final
            # barrier run here so no head reaches Standing without that pass.
            run_logged(
                [
                    "bash",
                    "scripts/preflight.sh",
                    "--final",
                    "--groups",
                    "deepwell,wws,framerail,locales,workflow,formal,compat,verification",
                ],
                evidence / "release-validation.log",
                source_root,
            )
            return {"status": "pass", "mode": "preflight-final", "log": str(evidence / "release-validation.log")}

        stages.run("release-validation", release_validation_stage)

        # 3. build
        def build_stage():
            cmd = [
                "node", str(VERIFICATION / "scripts" / "build-promotion-candidate-images.mjs"),
                "--source-root", str(source_root),
                "--output-dir", str(evidence / "build"),
                "--run-id", f"promotion-{target[:12]}-{int(time.time())}",
                "--reuse-runtime-home", str(runtime_home),
            ]
            if plan.get("reuse_wws"):
                cmd.extend(["--relabel-reuse", "wws"])
            stdout = run_logged(
                cmd,
                evidence / "build.log",
                source_root,
            )
            built = last_json_line(stdout)
            raw_tags = built.get("candidate_tags")
            if isinstance(raw_tags, dict):
                candidate_tags.update({str(k): str(v) for k, v in raw_tags.items() if v})
            check_framerail_image_loads(
                built["images"]["framerail"],
                evidence / "framerail-image-import.log",
                source_root,
            )
            return built

        def browser_dependencies_stage():
            # The browser parity drives Chromium through Framerail's locked
            # Playwright; a fresh checkout has no node_modules yet.
            if (source_root / "framerail" / "node_modules" / "@playwright" / "test").is_dir():
                return {"status": "present"}
            run_logged(
                ["pnpm", "--dir", "framerail", "install", "--frozen-lockfile", "--prefer-offline"],
                evidence / "browser-dependencies.log",
                source_root,
            )
            return {"status": "installed"}

        # The rehearsal renders the pages it serves itself, so its copy needs
        # nothing from render-ahead and is taken alongside the build.
        with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
            build = pool.submit(stages.run, "build", build_stage)
            dependencies = pool.submit(stages.run, "browser-dependencies", browser_dependencies_stage)
            clone = pool.submit(stages.run, "rehearsal-clone", clone_stage) if plan["rehearse"] else None
            try:
                built = build.result()
                dependencies.result()
                if clone:
                    clone.result()
            except BaseException:
                for future in (build, dependencies, clone):
                    if future:
                        future.cancel()
                if plan["rehearse"]:
                    pool.shutdown(wait=True)
                    remove_volumes(*rehearsal_volumes.values())
                    if not rehearsal_state["preserve_resources"]:
                        reclaim_backup_chain_output(rehearsal_state, evidence)
                raise
        outcome["reused"] = list(built.get("reused_application_roles") or [])
        try:
            rc = finish(
                args, source_root, runtime_home, override_file, identity, evidence,
                stages, plan, reference, built, rehearsal_volumes, rehearsal_state,
            )
            outcome["exit_code"] = rc
            outcome["status"] = "pass" if rc == 0 else "fail"
            return rc
        finally:
            if plan["rehearse"] and not rehearsal_state["preserve_resources"]:
                remove_volumes(*rehearsal_volumes.values())
                reclaim_backup_chain_output(rehearsal_state, evidence)


def finish(
    args, source_root, runtime_home, override_file, identity, evidence,
    stages, plan, reference, built, rehearsal_volumes, rehearsal_state,
) -> int:
    """Rehearse, migrate the live database, render ahead, activate and
    prove, after the build."""
    target = identity["wikijump_sha"]
    images = {service: built["images"][service] for service in SERVICES}

    # 4. render-ahead, after rehearsal and live-migration below
    render_ahead = {
        "status": "not-needed",
        "expected_compiled_generator": plan["expected_compiled_generator"],
        "stale_pages_before": 0,
    }
    if plan["render_ahead"]:
        render_concurrency = (
            args.render_ahead_concurrency
            if getattr(args, "render_ahead_concurrency", None) is not None
            else default_render_ahead_concurrency()
        )
        render_shards = (
            args.render_ahead_shards
            if getattr(args, "render_ahead_shards", None) is not None
            else default_render_ahead_shards()
        )
        if render_shards < 1:
            raise ValueError("--render-ahead-shards must be positive")
        def render_stage():
            output = evidence / "render-ahead"
            run_logged(
                [
                    sys.executable, str(source_root / "install" / "standing" / "render_ahead.py"),
                    "--image", images["deepwell"],
                    "--concurrency", str(render_concurrency),
                    "--shards", str(render_shards),
                    "--freeze-writer-during-catch-up",
                    "--output-dir", str(output),
                ],
                evidence / "render-ahead.log",
                source_root,
            )
            path = output / "render-ahead-summary.json"
            ahead = json.loads(path.read_text(encoding="utf-8"))
            if (
                ahead.get("status") != "pass"
                or ahead.get("render_image_id") != images["deepwell"]
                or ahead.get("compiled_generator") != plan["expected_compiled_generator"]
                or ahead.get("stale_without_valid_ahead") != 0
            ):
                raise RuntimeError(f"render-ahead did not render every stale page: {path}")
            return {
                "status": "pass",
                "expected_compiled_generator": plan["expected_compiled_generator"],
                "stale_pages_before": plan["stale_pages_before"],
                "summary_path": str(path),
            }

    def rehearsal_stage():
        return rehearse(
            source_root, evidence, stages, plan, reference, rehearsal_volumes,
            target, images["deepwell"], rehearsal_state,
        )

    def live_migration_stage():
        return apply_live_migrations(
            images["deepwell"], source_root, evidence / "live-migration.log",
            plan["migration_changes"],
        )

    # 5. rehearsal, live-migration, render-ahead. Render-ahead needs the
    # live schema complete, and migrations only touch the live database once
    # the rehearsal has passed on a copy of standing's data, so a pending or
    # changed migration serializes all three. Without one the live-migration
    # stage is a no-op and render-ahead's write set (the live ahead table,
    # its text rows and link writes) is disjoint from the rehearsal's copy,
    # so the two run together.
    if plan.get("candidate_smoke"):
        verify_smoke_payload_identity(plan, images, source_root, evidence)
        refresh.atomic_json(evidence / "candidate-smoke-mode.json", {
            "status": "smoke",
            "browser_parity": "standing-proof-only",
            "clone": "skipped-by-exact-classification",
        })
        smoke_candidate(source_root, evidence, stages, target, rehearsal_state)

    overlap = (
        plan["render_ahead"]
        and plan["rehearse"]
        and not plan["migration_changes"]
        and not plan["pending_migrations"]
    )
    if overlap:
        with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
            ahead = pool.submit(stages.run, "render-ahead", render_stage)
            rehearsal_error: BaseException | None = None
            try:
                rehearsal_stage()
            except BaseException as error:
                rehearsal_error = error
            ahead_error: BaseException | None = None
            try:
                render_ahead = ahead.result()
            except BaseException as error:
                ahead_error = error
        if rehearsal_error is not None:
            raise rehearsal_error
        if ahead_error is not None:
            raise ahead_error
        stages.run("live-migration", live_migration_stage)
    else:
        if plan["rehearse"]:
            rehearsal_stage()
        stages.run("live-migration", live_migration_stage)
        if plan["render_ahead"]:
            render_ahead = stages.run("render-ahead", render_stage)

    # 6. activation and standing proof
    activation = activate(
        source_root, runtime_home, override_file, identity, evidence, stages,
        images, render_ahead, reference, args.health_timeout_seconds,
    )
    print(json.dumps({"status": "pass", "wikijump_sha": target, "duration_seconds": round(stages.elapsed()), "catch_up": activation["catch_up"]}))
    return 0


def append_rehearsal_log_tail(evidence: Path, limit: int = 200) -> None:
    driver = evidence / "rehearsal-start.log"
    captured = evidence / "rehearsal-start" / "deepwell.log"
    try:
        lines = captured.read_text(encoding="utf-8", errors="replace").splitlines()
    except OSError as error:
        lines = [f"no rehearsal deepwell log was captured at {captured}: {error}"]
    with driver.open("a", encoding="utf-8") as output:
        output.write("\n=== rehearsal deepwell log tail ===\n")
        output.write("".join(f"{line}\n" for line in lines[-limit:]))


def smoke_candidate(
    source_root, evidence, stages, target, rehearsal_state,
) -> dict[str, object]:
    project = f"wjcand-smoke-{target[:12]}"
    candidate_root = evidence / "smoke"
    ports = {"public": free_port(), "rpc": free_port(), "object_store": free_port()}
    clean_success = False
    try:
        def smoke_stage():
            stdout = run_logged(
                [
                    "node", str(VERIFICATION / "scripts" / "start-promotion-candidate.mjs"),
                    "--source-root", str(source_root),
                    "--build-evidence", str(evidence / "build"),
                    "--candidate-root", str(candidate_root),
                    "--staging-home", str(evidence / "smoke-staging"),
                    "--evidence-dir", str(evidence),
                    "--public-port", str(ports["public"]),
                    "--rpc-port", str(ports["rpc"]),
                    "--object-store-port", str(ports["object_store"]),
                    "--project", project,
                    "--expires-at", (datetime.now(UTC) + timedelta(hours=2)).isoformat(),
                ],
                evidence / "candidate-smoke.log",
                source_root,
            )
            return last_json_line(stdout)

        result = stages.run("candidate-smoke", smoke_stage)
        clean_success = True
        return {
            "status": "pass",
            "project": project,
            "browser_parity": "deferred-to-standing-proof",
            "start": result,
        }
    except BaseException:
        rehearsal_state["preserve_resources"] = True
        raise
    finally:
        compose = candidate_root / "compose.json"
        if clean_success and compose.exists():
            subprocess.run(
                ["docker", "compose", "-p", project, "-f", str(compose), "down", "--volumes", "--remove-orphans"],
                capture_output=True,
                env={**os.environ, "DEEPWELL_RPC_TOKEN": "0" * 64},
            )


def rehearse(
    source_root, evidence, stages, plan, reference, volumes, target, deepwell_image,
    rehearsal_state,
) -> dict[str, object]:
    project = f"wjcand-rehearsal-{target[:12]}"
    candidate_root = evidence / "rehearsal"
    ports = {"public": reference["candidate_port"], "rpc": free_port(), "object_store": free_port()}
    clean_success = False
    try:
        def start_stage():
            stdout = run_logged(
                [
                    "node", str(VERIFICATION / "scripts" / "start-promotion-candidate.mjs"),
                    "--source-root", str(source_root),
                    "--build-evidence", str(evidence / "build"),
                    "--candidate-root", str(candidate_root),
                    "--staging-home", str(evidence / "rehearsal-staging"),
                    "--evidence-dir", str(evidence),
                    "--public-port", str(ports["public"]),
                    "--rpc-port", str(ports["rpc"]),
                    "--object-store-port", str(ports["object_store"]),
                    "--project", project,
                    "--expires-at", (datetime.now(UTC) + timedelta(hours=2)).isoformat(),
                    "--database-volume", volumes["database"],
                    "--files-volume", volumes["files"],
                ],
                evidence / "rehearsal-start.log",
                source_root,
                env={
                    **os.environ,
                    "STANDING_DB_PASSWORD": standing_database_password(),
                },
            )
            return last_json_line(stdout)

        try:
            stages.run("rehearsal-start", start_stage)
        except BaseException:
            append_rehearsal_log_tail(evidence)
            raise
        slugs = browser_canary_slugs(source_root)
        rendered = stages.run(
            "rehearsal-render",
            lambda: rerender_rehearsal_pages(project, deepwell_image, slugs),
        )
        refresh.atomic_json(evidence / "rehearsal-render.json", rendered)

        def check_stage():
            # After a generator change only the pages the rehearsal rendered
            # itself are current on its copy; render-ahead renders the rest on
            # standing, and activation requires all of them fresh there.
            stale = saved_page_staleness(
                f"{project}-database-1",
                plan["expected_compiled_generator"],
                slugs if plan["render_ahead"] else None,
            )
            if stale:
                raise RuntimeError(f"the rehearsal serves {stale} stale saved pages")
            # Without its hosted text blocks the rehearsal answers
            # local--code with 500 and parity reports unstyled geometry
            # instead of a product difference.
            missing = missing_text_blocks(f"{project}-database-1", f"{project}-files-1")
            if missing:
                raise RuntimeError(
                    f"the rehearsal object store lacks {len(missing)} hosted text blocks "
                    f"its database names, e.g. {', '.join(missing[:5])}"
                )
            origin = f"scp-wiki.wikijump.localhost:{ports['public']}"
            canary = http_canary(
                f"https://{origin}/scp-9506", f"{origin}:[::1],127.0.0.1"
            )
            parity = browser_parity(
                source_root, "candidate", evidence / "rehearsal-browser-parity", reference,
                ["--candidate-port", str(ports["public"])],
                evidence / "rehearsal-browser-parity.log",
            )
            return {"stale_pages_remaining": 0, "canary": canary, "browser_parity": parity}

        result = stages.run("rehearsal-checks", check_stage)
        clean_success = True
        return {"status": "pass", "project": project, **result}
    except BaseException:
        rehearsal_state["preserve_resources"] = True
        print(
            json.dumps(
                {
                    "status": "rehearsal_failed",
                    "project": project,
                    "candidate_root": str(candidate_root),
                    "rehearsal_volumes": volumes,
                }
            ),
            file=sys.stderr,
            flush=True,
        )
        raise
    finally:
        if clean_success:
            compose = candidate_root / "compose.json"
            if compose.exists():
                subprocess.run(
                    ["docker", "compose", "-p", project, "-f", str(compose), "down", "--volumes", "--remove-orphans"],
                    capture_output=True,
                    env={**os.environ, "DEEPWELL_RPC_TOKEN": "0" * 64},
                )
            remove_volumes(volumes["files"], volumes["files_upper"], volumes["database"])
            reclaim_backup_chain_output(rehearsal_state, evidence, adopt_chain=True)


def previous_image_identity(container: dict[str, object], runtime_home: Path) -> dict[str, object]:
    image_id = container["image_id"]
    try:
        return refresh.image_identity(image_id, runtime_home)
    except subprocess.CalledProcessError:
        return {"reference": image_id, "id": image_id, "repo_digests": [], "labels": {}}


def activate(
    source_root, runtime_home, override_file, identity, evidence, stages,
    image_ids, render_ahead, reference, health_timeout,
) -> dict[str, object]:
    run_id = f"{identity['wikijump_sha']}-{evidence.name}"
    environment = refresh.read_environment(runtime_home / ".env")
    previous_environment = dict(environment)
    if environment.get("STANDING_PROJECT_NAME") != "wikijump-standing":
        raise ValueError("runtime home is not the wikijump-standing project")
    previous = refresh.runtime_containers(runtime_home)
    previous_owner = refresh.port_443_owner(previous)
    rollback_images = {
        service: previous_image_identity(previous[service], runtime_home)
        for service in SERVICES
    }
    images = {}
    for service in SERVICES:
        image = refresh.image_identity(image_ids[service], runtime_home)
        labels = image["labels"]
        if (
            labels.get("com.rokurolize.wikijump.sha") != identity["wikijump_sha"]
            or labels.get("com.rokurolize.wikijump.tree") != identity["wikijump_tree"]
            or labels.get("com.rokurolize.wikijump.ftml_sha") != identity["ftml_sha"]
        ):
            raise RuntimeError(f"built {service} image is not labelled for {identity['wikijump_sha']}")
        images[service] = image
    expiry = (datetime.now(UTC) + RESOURCE_LIFETIME).isoformat()
    parked: dict[str, dict[str, object]] = {}
    switched = False
    timings: dict[str, float] = {}
    switch_started_at: str | None = None
    snapshot = evidence / "saved-page-output-before.tsv"

    def timed(name, action):
        started = time.monotonic()
        try:
            return action()
        finally:
            timings[name] = round(time.monotonic() - started, 3)

    def switch_stage():
        nonlocal parked, switched, switch_started_at
        if refresh.runtime_containers(runtime_home) != previous:
            raise RuntimeError("standing changed while the promotion prepared; rerun it")
        if render_ahead["status"] == "pass":
            snapshot_rows = timed("saved-page-snapshot", lambda: snapshot_saved_page_output(snapshot))
            if snapshot_rows < render_ahead["stale_pages_before"]:
                raise RuntimeError("the saved-page snapshot is missing pages")
        switch_started_at = database_clock()
        parked = refresh.park_containers(previous, runtime_home, run_id)
        environment.update(
            {
                "STANDING_DEEPWELL_IMAGE": images["deepwell"]["id"],
                "STANDING_FRAMERAIL_IMAGE": images["framerail"]["id"],
                "STANDING_WWS_IMAGE": images["wws"]["id"],
                "STANDING_WIKIJUMP_SHA": identity["wikijump_sha"],
                "STANDING_FTML_SHA": identity["ftml_sha"],
                "STANDING_RESOURCE_EXPIRY": expiry,
            }
        )
        refresh.write_environment(runtime_home / ".env", environment)
        switched = True
        timed("compose", lambda: refresh.command(
            *refresh.compose_command(
                runtime_home, "up", "--detach", "--no-deps", "--no-build", *SERVICES,
                override_file=override_file,
            ),
            cwd=runtime_home,
        ))
        health = timed("health", lambda: refresh.wait_for_health(runtime_home, override_file, health_timeout))
        gateway = timed("gateway", reload_gateway)
        catch_up = timed("catch-up", lambda: converge_saved_pages(
            render_ahead["expected_compiled_generator"], images["deepwell"]["id"],
            evidence, runtime_home, override_file, health_timeout,
            known_link_readers=render_ahead_link_readers(render_ahead),
        ))
        canary = timed("canary", lambda: http_canary(refresh.CANARY_URL))
        current = refresh.runtime_containers(runtime_home)
        for service in SERVICES:
            if current[service]["container_id"] == previous[service]["container_id"]:
                raise RuntimeError(f"activation did not create a new {service} container")
            if current[service]["image_id"] != images[service]["id"]:
                raise RuntimeError(f"standing {service} does not run the promoted image")
        if refresh.port_443_owner(current)["container_id"] != previous_owner["container_id"]:
            raise RuntimeError("activation changed the port-443 owner")
        return {
            "timings": dict(timings), "health": health, "canary": canary,
            "gateway": gateway, "catch_up": catch_up,
        }

    try:
        switched_result = stages.run("activation", switch_stage)
        refresh.atomic_json(evidence / "activation.json", switched_result)
        proof = stages.run(
            "standing-proof",
            lambda: browser_parity(
                source_root, "standing", evidence / "standing-browser-parity", reference,
                [],
                evidence / "standing-browser-parity.log",
            ),
        )
    except BaseException as error:
        if not parked:
            raise
        rollback = {"status": "fail"}
        try:
            if switched:
                refresh.write_environment(
                    runtime_home / ".env",
                    refresh.rollback_environment(previous_environment, rollback_images),
                )
                for service in SERVICES:
                    subprocess.run(
                        ["docker", "rm", "--force", f"wikijump-standing-{service}-1"],
                        capture_output=True,
                    )
                if snapshot.exists():
                    rollback["restored_saved_pages"] = restore_saved_page_output(
                        snapshot, render_ahead["expected_compiled_generator"],
                        switch_started_at=switch_started_at,
                    )
            rollback["container_recovery"] = refresh.restore_or_recreate_previous_containers(
                parked, runtime_home, override_file, rollback_images
            )
            refresh.wait_for_health(runtime_home, override_file, health_timeout)
            rollback["gateway"] = reload_gateway()
            # Best effort, after the old build is back: render whatever the
            # flip left stale to it (post-flip revisions, guarded-out
            # rerenders) with the old image, before the final canary. A
            # failure here never masks the original activation error.
            try:
                rollback["stale_after_recovery"] = recover_stale_saved_pages(
                    rollback_images["deepwell"]["id"], evidence, runtime_home,
                    override_file, health_timeout,
                )
            except BaseException as recovery_error:
                rollback["stale_after_recovery"] = None
                rollback["recovery_error"] = str(recovery_error)
            rollback.update(status="pass", canary=http_canary(refresh.CANARY_URL))
        except BaseException as rollback_error:
            rollback["error"] = str(rollback_error)
        raise RuntimeError(f"activation failed ({error}); rollback {rollback}") from error

    for entry in parked.values():
        subprocess.run(["docker", "rm", entry["parked_name"]], capture_output=True)
    refresh.discard_parked_images(parked, runtime_home)
    return {**switched_result, "standing_proof": proof, "rollback_images": {s: rollback_images[s]["id"] for s in SERVICES}}


if __name__ == "__main__":
    raise SystemExit(main())
