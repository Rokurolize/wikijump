#!/usr/bin/env python3
"""Incremental-backup-chain lifecycle for Standing promotion rehearsals."""

from __future__ import annotations

import argparse
import base64
import contextlib
import copy
from dataclasses import dataclass
from datetime import UTC, datetime, timedelta
import fcntl
import json
import os
from pathlib import Path
import posixpath
import re
import shlex
import subprocess
import sys
import tempfile
import time

import refresh


SCHEMA = "wikijump.standing_backup_chain.v1"
STORE_CONTAINER = "wikijump-standing-backup-store"
STORE_VOLUME = "wikijump-standing-backup-store-data"
STORE_ROOT = "/store/xfsmnt"
CHAIN_STATE_PATH = "chain/state.json"
CHAIN_GENERATIONS = "chain/generations"
WORK_ROOT = "work"
STANDING_DATABASE = "wikijump-standing-database-1"
STANDING_NAMESPACE = "wikijump-standing-caddy-1"
BACKUP_OWNER = "standing-backup-chain"
GIB = 1024**3
FULL_BACKUP_MARGIN_BYTES = 2 * GIB
BOOT_RESERVE_BYTES = 1 * GIB
INCREMENTAL_RUNTIME_MARGIN_BYTES = 256 * 1024**2
COMBINE_RESERVE_MULTIPLIER = 8
COMBINE_MINIMUM_RESERVE_BYTES = 4 * GIB
REBASE_INCREMENTAL_BYTES = 8 * GIB
REBASE_RECONSTRUCTION_BYTES = 12 * GIB
REBASE_RECONSTRUCTION_SECONDS = 90.0
REBASE_FULL_AGE = timedelta(days=7)
LSN_RE = re.compile(r"^[0-9A-F]+/[0-9A-F]+$")
RUN_ID_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9_.-]{0,120}$")
PROMOTION_PROCESS_RE = re.compile(
    r"(?:^|/)python(?:\d(?:\.\d+)?)?\s+(?:\S*/)?install/standing/promote\.py(?:\s|$)"
)

REFLINK_COPY_SCRIPT = r"""
import fcntl
import os
import stat
import sys

FICLONE = 0x40049409
source_root, destination_root = sys.argv[1:3]
if os.path.lexists(destination_root):
    raise SystemExit("destination already exists: " + destination_root)


def metadata(st, destination, symlink=False):
    os.chown(destination, st.st_uid, st.st_gid, follow_symlinks=False)
    if not symlink:
        os.chmod(destination, stat.S_IMODE(st.st_mode), follow_symlinks=False)
    os.utime(destination, ns=(st.st_atime_ns, st.st_mtime_ns), follow_symlinks=False)


def clone_tree(source, destination):
    st = os.lstat(source)
    if stat.S_ISDIR(st.st_mode):
        os.mkdir(destination, stat.S_IMODE(st.st_mode))
        with os.scandir(source) as entries:
            children = sorted(entry.name for entry in entries)
        for name in children:
            clone_tree(os.path.join(source, name), os.path.join(destination, name))
        metadata(st, destination)
        return
    if stat.S_ISREG(st.st_mode):
        fd = os.open(destination, os.O_WRONLY | os.O_CREAT | os.O_EXCL, stat.S_IMODE(st.st_mode))
        try:
            if st.st_size:
                with open(source, "rb", buffering=0) as source_file:
                    fcntl.ioctl(fd, FICLONE, source_file.fileno())
        finally:
            os.close(fd)
        metadata(st, destination)
        return
    if stat.S_ISLNK(st.st_mode):
        os.symlink(os.readlink(source), destination)
        metadata(st, destination, symlink=True)
        return
    raise SystemExit("unsupported file type: " + source)


clone_tree(source_root, destination_root)
"""


class ChainUnavailable(RuntimeError):
    def __init__(self, reason: str, details: object | None = None):
        super().__init__(reason)
        self.reason = reason
        self.details = details


class ChainOperationError(RuntimeError):
    pass


@dataclass
class CommandResult:
    args: list[str]
    returncode: int
    stdout: str
    stderr: str


def command(*args: str, input_text: str | None = None, check: bool = True) -> CommandResult:
    result = subprocess.run(
        args, input=input_text, text=True, capture_output=True,
    )
    outcome = CommandResult(list(args), result.returncode, result.stdout, result.stderr)
    if check and result.returncode != 0:
        raise RuntimeError(
            {
                "cmd": list(args),
                "rc": result.returncode,
                "stdout_tail": result.stdout[-1000:],
                "stderr_tail": result.stderr[-2000:],
            }
        )
    return outcome


def docker(*args: str, input_text: str | None = None, check: bool = True) -> CommandResult:
    return command("docker", *args, input_text=input_text, check=check)


def store_exec(script: str, input_text: str | None = None, check: bool = True) -> CommandResult:
    args = ["exec"]
    if input_text is not None:
        args.append("-i")
    args.extend([STORE_CONTAINER, "bash", "-ec", script])
    return docker(*args, input_text=input_text, check=check)


def utc_now() -> str:
    return datetime.now(UTC).isoformat().replace("+00:00", "Z")


def parse_time(value: str) -> datetime:
    return datetime.fromisoformat(value.replace("Z", "+00:00"))


def lsn_to_int(value: str) -> int:
    if not LSN_RE.fullmatch(value):
        raise ValueError(f"invalid LSN: {value!r}")
    high, low = value.split("/", 1)
    return int(high, 16) * 0x100000000 + int(low, 16)


def int_to_lsn(value: int) -> str:
    return f"{value >> 32:X}/{value & 0xFFFFFFFF:X}"


def host_free_bytes() -> int:
    stat = os.statvfs("/")
    return stat.f_bavail * stat.f_frsize


def volume_mountpoint() -> str:
    return docker(
        "volume", "inspect", "--format", "{{.Mountpoint}}", STORE_VOLUME
    ).stdout.strip()


def xfs_host_path() -> str:
    return str(Path(volume_mountpoint()) / "xfsmnt")


def host_mount_entries(target: str, mounts_text: str | None = None) -> list[dict[str, str]]:
    text = mounts_text if mounts_text is not None else Path("/proc/mounts").read_text(encoding="utf-8")
    entries = []
    for line in text.splitlines():
        fields = line.split()
        if len(fields) >= 4 and fields[1] == target:
            entries.append(
                {"source": fields[0], "target": fields[1], "fstype": fields[2], "options": fields[3]}
            )
    return entries


def host_loops(sys_block: Path = Path("/sys/block")) -> list[dict[str, str]]:
    loops = []
    expected = {
        "/store/backing/xfs.img",
        "/backing/xfs.img",
    }
    try:
        expected.add(str(Path(volume_mountpoint()) / "backing/xfs.img"))
    except BaseException:
        pass
    for path in sys_block.glob("loop*/loop/backing_file"):
        try:
            backing = path.read_text(encoding="utf-8").strip()
        except (OSError, UnicodeDecodeError):
            continue
        if backing in expected:
            name = path.parts[3]
            loops.append({"device": f"/dev/{name}", "backing": backing})
    return loops


def loop_stats(loop_device: str | None) -> dict[str, object] | None:
    if not loop_device:
        return None
    name = loop_device.removeprefix("/dev/")
    try:
        fields = Path("/sys/block", name, "stat").read_text(encoding="utf-8").split()
        return {
            "device": loop_device,
            "read_bytes": int(fields[2]) * 512,
            "write_bytes": int(fields[6]) * 512,
        }
    except (OSError, IndexError, ValueError) as error:
        return {"device": loop_device, "error": repr(error)}


def backing_stat() -> dict[str, int]:
    output = store_exec("stat -c '%s %b %B' /store/backing/xfs.img").stdout.split()
    size, blocks, block_size = map(int, output[:3])
    return {
        "size_bytes": size,
        "allocated_bytes": blocks * block_size,
        "stat_blocks": blocks,
        "stat_block_size": block_size,
    }


def xfs_usage() -> dict[str, int]:
    output = store_exec("df -B1 /store/xfsmnt | tail -1").stdout.split()
    if len(output) < 6:
        raise RuntimeError(f"unexpected df output for the backup store: {output!r}")
    return {
        "total_bytes": int(output[1]),
        "used_bytes": int(output[2]),
        "available_bytes": int(output[3]),
    }


def measurement() -> dict[str, object]:
    loops = host_loops()
    return {
        "utc": utc_now(),
        "host_free_bytes": host_free_bytes(),
        "backing": backing_stat(),
        "loop": loop_stats(loops[0]["device"] if loops else None),
        "xfs": xfs_usage(),
    }


def measurement_delta(after: dict[str, object], before: dict[str, object]) -> dict[str, int]:
    result: dict[str, int] = {}
    for key in ("host_free_bytes",):
        if isinstance(after.get(key), int) and isinstance(before.get(key), int):
            result[key + "_delta"] = int(after[key]) - int(before[key])
    for section in ("backing", "xfs"):
        before_section = before.get(section)
        after_section = after.get(section)
        if isinstance(before_section, dict) and isinstance(after_section, dict):
            for key, after_value in after_section.items():
                before_value = before_section.get(key)
                if isinstance(after_value, int) and isinstance(before_value, int):
                    result[f"{section}_{key}_delta"] = after_value - before_value
    before_loop = before.get("loop")
    after_loop = after.get("loop")
    if isinstance(before_loop, dict) and isinstance(after_loop, dict):
        for key in ("read_bytes", "write_bytes"):
            if isinstance(after_loop.get(key), int) and isinstance(before_loop.get(key), int):
                result[f"loop_{key}_delta"] = int(after_loop[key]) - int(before_loop[key])
    return result


def store_readiness() -> dict[str, object]:
    target = xfs_host_path()
    mounts = host_mount_entries(target)
    loops = host_loops()
    status = store_exec("cat /store/state/status 2>/dev/null || true").stdout.strip()
    xfs_info = store_exec("xfs_info /store/xfsmnt").stdout
    details = {
        "status": status,
        "host_mounts": mounts,
        "host_loops": loops,
        "xfs_info_tail": xfs_info[-1000:],
    }
    if status != "ready":
        raise ChainUnavailable("the backup store is not ready", details)
    if len(mounts) != 1 or len(loops) != 1:
        raise ChainUnavailable("the backup store is not in its one-mount one-loop state", details)
    if mounts[0]["fstype"] != "xfs" or "reflink=1" not in xfs_info:
        raise ChainUnavailable("the backup store is not a reflink-capable XFS filesystem", details)
    return details


def store_abspath(relative_path: str) -> str:
    return STORE_ROOT + "/" + relative_path


def validate_relative_path(path: str) -> str:
    if not isinstance(path, str) or not path:
        raise ChainUnavailable("a backup-chain path is empty or not text", {"path": path})
    normalized = posixpath.normpath(path)
    if normalized != path or path.startswith("/") or path in (".", ".."):
        raise ChainUnavailable("a backup-chain path is not normalized relative text", {"path": path})
    if any(part in ("", ".", "..") for part in path.split("/")):
        raise ChainUnavailable("a backup-chain path contains an unsafe component", {"path": path})
    return path


def validate_work_path(path: str) -> str:
    validate_relative_path(path)
    parts = path.split("/")
    if len(parts) < 2 or parts[0] != WORK_ROOT:
        raise ChainUnavailable("refusing to touch a path outside the backup-chain work root", {"path": path})
    return path


def validate_generation_path(path: str) -> str:
    validate_relative_path(path)
    parts = path.split("/")
    if len(parts) < 3 or parts[:2] != CHAIN_GENERATIONS.split("/"):
        raise ChainUnavailable("refusing to touch a path outside backup-chain generations", {"path": path})
    return path


def store_exists(relative_path: str) -> bool:
    return store_exec("test -e " + shlex.quote(store_abspath(relative_path)), check=False).returncode == 0


def chain_generations_present() -> bool:
    path = shlex.quote(store_abspath(CHAIN_GENERATIONS))
    output = store_exec(
        "if [ -d " + path + " ]; then find " + path + " -mindepth 1 -maxdepth 1 -print -quit; fi"
    ).stdout.strip()
    return bool(output)


def store_mkdir(relative_path: str) -> None:
    store_exec("install -d -o postgres -g postgres -m 755 " + shlex.quote(store_abspath(relative_path)))


def store_rename(source: str, destination: str) -> None:
    store_exec(
        "mv " + shlex.quote(store_abspath(source)) + " " + shlex.quote(store_abspath(destination))
    )


def store_remove_work_path(relative_path: str) -> None:
    validate_work_path(relative_path)
    store_exec("rm -rf -- " + shlex.quote(store_abspath(relative_path)), check=False)


def store_trim() -> None:
    store_exec("sync -f /store/xfsmnt 2>/dev/null || sync; fstrim /store/xfsmnt")


def tree_stats(relative_path: str) -> dict[str, object]:
    quoted = shlex.quote(store_abspath(relative_path))
    script = (
        "p=" + quoted + "; "
        "apparent=$(du -sb \"$p\" | awk '{print $1}'); "
        "allocated_kib=$(du -s \"$p\" | awk '{print $1}'); "
        "files=$(find \"$p\" -type f | wc -l); "
        "printf '%s|%s|%s\\n' \"$apparent\" \"$allocated_kib\" \"$files\""
    )
    output = store_exec(script).stdout.strip()
    apparent, allocated_kib, files = output.split("|")
    return {
        "path": relative_path,
        "apparent_bytes": int(apparent),
        "du_allocated_bytes": int(allocated_kib) * 1024,
        "file_count": int(files),
    }


def store_read_text(relative_path: str) -> str:
    return store_exec("cat " + shlex.quote(store_abspath(relative_path))).stdout


def write_chain_state(state: dict[str, object]) -> None:
    payload = json.dumps(state, indent=2, sort_keys=True).encode() + b"\n"
    encoded = base64.b64encode(payload).decode("ascii")
    target = store_abspath(CHAIN_STATE_PATH)
    temporary = target + ".tmp"
    script = (
        "install -d -o postgres -g postgres -m 755 " + shlex.quote(posixpath.dirname(target)) + "; "
        "printf %s " + shlex.quote(encoded) + " | base64 -d > " + shlex.quote(temporary) + "; "
        "chmod 600 " + shlex.quote(temporary) + "; "
        "mv " + shlex.quote(temporary) + " " + shlex.quote(target) + "; "
        "sync -f /store/xfsmnt 2>/dev/null || sync"
    )
    store_exec(script)


def remove_chain_state() -> None:
    store_exec(
        "rm -f -- " + shlex.quote(store_abspath(CHAIN_STATE_PATH)) + "; sync -f /store/xfsmnt 2>/dev/null || sync"
    )


def chain_state_references(relative_path: str) -> bool:
    try:
        state = json.loads(store_read_text(CHAIN_STATE_PATH))
    except BaseException:
        return False
    full = state.get("full") if isinstance(state, dict) else None
    if isinstance(full, dict) and full.get("path") == relative_path:
        return True
    incrementals = state.get("incrementals") if isinstance(state, dict) else []
    return any(isinstance(item, dict) and item.get("path") == relative_path for item in incrementals or [])


def remove_unreferenced_generation_path(relative_path: str) -> None:
    validate_generation_path(relative_path)
    if chain_state_references(relative_path):
        raise ChainOperationError("refusing to remove a generation path referenced by the active chain state")
    store_exec("rm -rf -- " + shlex.quote(store_abspath(relative_path)), check=False)


def psql_scalar(sql: str, database_container: str = STANDING_DATABASE) -> str:
    return command(
        "docker", "exec", database_container, "sh", "-c",
        'PGPASSWORD="$POSTGRES_PASSWORD" exec psql -h ::1 -U "$POSTGRES_USER" '
        '-d "$POSTGRES_DB" -At -v ON_ERROR_STOP=1 -c "$1"',
        "sh", sql,
    ).stdout.strip()


def live_database_state() -> dict[str, object]:
    output = psql_scalar(
        "SELECT pg_database_size(current_database()), pg_current_wal_lsn(), "
        "(pg_control_system()).system_identifier, (pg_control_checkpoint()).timeline_id, "
        "current_setting('summarize_wal'), current_setting('wal_compression'), "
        "current_setting('wal_summary_keep_time'), "
        "(SELECT count(*) FROM pg_tablespace WHERE spcname NOT IN ('pg_default', 'pg_global'));"
    )
    fields = output.split("|")
    if len(fields) != 8:
        raise RuntimeError(f"unexpected live database state output shape: {output!r}")
    return {
        "database_size_bytes": int(fields[0]),
        "wal_lsn": fields[1],
        "system_identifier": int(fields[2]),
        "timeline": int(fields[3]),
        "summarize_wal": fields[4],
        "wal_compression": fields[5],
        "wal_summary_keep_time": fields[6],
        "external_tablespaces": int(fields[7]),
    }


def live_chain_problems(live: dict[str, object]) -> dict[str, object]:
    problems = {}
    if live["summarize_wal"] != "on":
        problems["summarize_wal"] = live["summarize_wal"]
    if int(live["external_tablespaces"]) != 0:
        problems["external_tablespaces"] = live["external_tablespaces"]
    return problems


def available_summaries() -> list[dict[str, object]]:
    output = psql_scalar(
        "SELECT tli, start_lsn, end_lsn FROM pg_available_wal_summaries() ORDER BY start_lsn;"
    )
    rows = []
    if not output:
        return rows
    for line in output.splitlines():
        tli, start, end = line.split("|")
        rows.append(
            {
                "tli": int(tli),
                "start_lsn": start,
                "end_lsn": end,
                "start_int": lsn_to_int(start),
                "end_int": lsn_to_int(end),
            }
        )
    return rows


def wal_summary_coverage(
    rows: list[dict[str, object]], start_lsn: str, timeline: int
) -> dict[str, object]:
    start_int = lsn_to_int(start_lsn)
    cover_end = start_int
    gaps: list[dict[str, object]] = []
    considered = 0
    for row in sorted(rows, key=lambda item: (int(item["start_int"]), int(item["end_int"]))):
        if int(row["tli"]) != timeline or int(row["end_int"]) <= start_int:
            continue
        considered += 1
        row_start = int(row["start_int"])
        row_end = int(row["end_int"])
        if row_start > cover_end:
            gaps.append(
                {
                    "from_lsn": int_to_lsn(cover_end),
                    "to_lsn": row["start_lsn"],
                    "reason": "non-contiguous WAL summary range",
                }
            )
        cover_end = max(cover_end, row_end)
    if considered == 0:
        gaps.append({"reason": "no WAL summary on the chain timeline overlaps the reference start LSN"})
    return {
        "coverage_contiguous": not gaps,
        "gaps": gaps,
        "summaries_considered": considered,
        "summarized_end_lsn": int_to_lsn(cover_end),
        "summarized_end_int": cover_end,
    }


def wal_summary_projection(
    start_lsn: str, current_lsn: str, wal_compression: str, timeline: int
) -> dict[str, object]:
    rows = available_summaries()
    coverage = wal_summary_coverage(rows, start_lsn, timeline)
    current_int = lsn_to_int(current_lsn)
    summarized_end = min(int(coverage["summarized_end_int"]), current_int)
    aggregate = {
        "summary_rows": 0,
        "distinct_changed_blocks": 0,
        "limit_blocks": 0,
        "distinct_relation_forks": 0,
    }
    selected = [
        row for row in rows
        if int(row["tli"]) == timeline and int(row["end_int"]) > lsn_to_int(start_lsn)
    ]
    if selected and coverage["coverage_contiguous"]:
        end_lsn = max(selected, key=lambda row: int(row["end_int"]))["end_lsn"]
        sql = (
            "WITH selected AS (SELECT tli, start_lsn, end_lsn FROM pg_available_wal_summaries() "
            "WHERE tli = " + str(timeline) + " AND end_lsn > '" + start_lsn + "'::pg_lsn "
            "AND start_lsn <= '" + str(end_lsn) + "'::pg_lsn) "
            "SELECT count(*), count(DISTINCT ROW(c.relfilenode, c.reltablespace, c.reldatabase, c.relforknumber, c.relblocknumber)), "
            "count(*) FILTER (WHERE c.is_limit_block), "
            "count(DISTINCT ROW(c.relfilenode, c.reltablespace, c.reldatabase, c.relforknumber)) "
            "FROM selected s CROSS JOIN LATERAL pg_wal_summary_contents(s.tli, s.start_lsn, s.end_lsn) c;"
        )
        output = psql_scalar(sql)
        fields = output.split("|")
        if len(fields) != 4:
            raise RuntimeError(f"unexpected WAL summary projection output: {output!r}")
        aggregate = {
            "summary_rows": int(fields[0]),
            "distinct_changed_blocks": int(fields[1]),
            "limit_blocks": int(fields[2]),
            "distinct_relation_forks": int(fields[3]),
        }
    changed_bytes = aggregate["distinct_changed_blocks"] * 8192
    unsummarized_bytes = max(0, current_int - summarized_end)
    wal_multiplier = 1 if wal_compression == "off" else 4
    estimated_incremental = (
        int(changed_bytes * 1.25)
        + aggregate["distinct_relation_forks"] * 65536
        + unsummarized_bytes * wal_multiplier
        + INCREMENTAL_RUNTIME_MARGIN_BYTES
    )
    combine_reserve = max(
        COMBINE_MINIMUM_RESERVE_BYTES,
        estimated_incremental * COMBINE_RESERVE_MULTIPLIER,
    )
    return {
        "start_lsn": start_lsn,
        "current_lsn": current_lsn,
        **coverage,
        "summarized_end_int": summarized_end,
        "unsummarized_wal_bytes_included": unsummarized_bytes,
        **aggregate,
        "distinct_changed_data_bytes": changed_bytes,
        "estimated_incremental_bytes": estimated_incremental,
        "combine_reserve_bytes": combine_reserve,
        "boot_reserve_bytes": BOOT_RESERVE_BYTES,
        "projected_total_step_bytes": estimated_incremental + combine_reserve + BOOT_RESERVE_BYTES,
    }


def parse_backup_label(text: str) -> dict[str, object]:
    start = re.search(r"^START WAL LOCATION: ([0-9A-F]+/[0-9A-F]+) \(file [0-9A-F]{24}\)$", text, re.MULTILINE)
    timeline = re.search(r"^START TIMELINE: ([0-9]+)$", text, re.MULTILINE)
    incremental_lsn = re.search(r"^INCREMENTAL FROM LSN: ([0-9A-F]+/[0-9A-F]+)$", text, re.MULTILINE)
    incremental_tli = re.search(r"^INCREMENTAL FROM TLI: ([0-9]+)$", text, re.MULTILINE)
    if start is None or timeline is None:
        raise ChainUnavailable("a backup_label lacks its start LSN or timeline")
    if (incremental_lsn is None) != (incremental_tli is None):
        raise ChainUnavailable("a backup_label has only half of its incremental parent identity")
    return {
        "backup_start_lsn": start.group(1),
        "timeline": int(timeline.group(1)),
        "incremental_from_lsn": incremental_lsn.group(1) if incremental_lsn else None,
        "incremental_from_tli": int(incremental_tli.group(1)) if incremental_tli else None,
    }


def parse_manifest(text: str) -> dict[str, object]:
    try:
        manifest = json.loads(text)
    except json.JSONDecodeError as error:
        raise ChainUnavailable("a backup manifest is not valid JSON", {"error": str(error)}) from None
    if manifest.get("PostgreSQL-Backup-Manifest-Version") != 2:
        raise ChainUnavailable("a backup manifest has an unsupported version")
    ranges = manifest.get("WAL-Ranges")
    if not isinstance(ranges, list) or len(ranges) != 1 or not isinstance(ranges[0], dict):
        raise ChainUnavailable("a backup manifest does not have exactly one WAL range")
    item = ranges[0]
    try:
        start_lsn = str(item["Start-LSN"])
        end_lsn = str(item["End-LSN"])
        timeline = int(item["Timeline"])
        system_identifier = int(manifest["System-Identifier"])
    except (KeyError, TypeError, ValueError) as error:
        raise ChainUnavailable("a backup manifest lacks a required identity or WAL field", {"error": repr(error)}) from None
    if lsn_to_int(end_lsn) <= lsn_to_int(start_lsn):
        raise ChainUnavailable("a backup manifest WAL end does not advance past its start")
    files = manifest.get("Files")
    return {
        "system_identifier": system_identifier,
        "manifest_start_lsn": start_lsn,
        "backup_end_lsn": end_lsn,
        "manifest_timeline": timeline,
        "manifest_file_count": len(files) if isinstance(files, list) else None,
    }


def generation_root(generation: int) -> str:
    return f"{CHAIN_GENERATIONS}/{generation:06d}"


def expected_full_path(generation: int) -> str:
    return generation_root(generation) + "/full"


def expected_incremental_path(generation: int, sequence: int) -> str:
    return f"{generation_root(generation)}/incr-{sequence:06d}"


def validate_chain_metadata(
    state: dict[str, object],
    backup_records: dict[str, dict[str, str]],
    live: dict[str, object],
) -> dict[str, object]:
    if state.get("schema") != SCHEMA:
        raise ChainUnavailable("the backup-chain state has an unexpected schema", {"schema": state.get("schema")})
    if state.get("status") != "active":
        raise ChainUnavailable("the backup-chain state is not active", {"status": state.get("status")})
    generation = state.get("generation")
    if not isinstance(generation, int) or generation < 1:
        raise ChainUnavailable("the backup-chain state has an invalid generation", {"generation": generation})
    full_state = state.get("full")
    increments_state = state.get("incrementals")
    if not isinstance(full_state, dict) or not isinstance(increments_state, list):
        raise ChainUnavailable("the backup-chain state lacks its full backup or incremental list")
    if str(full_state.get("path")) != expected_full_path(generation):
        raise ChainUnavailable("the full backup is not at its canonical generation path", {"path": full_state.get("path")})
    entries = []
    expected_paths = [str(full_state["path"])]
    for index, item in enumerate(increments_state, 1):
        if not isinstance(item, dict) or item.get("sequence") != index:
            raise ChainUnavailable("the backup-chain incremental sequence is not contiguous", {"index": index})
        if str(item.get("path")) != expected_incremental_path(generation, index):
            raise ChainUnavailable("an incremental backup is not at its canonical generation path", {"path": item.get("path"), "index": index})
        expected_paths.append(str(item["path"]))
    if sorted(backup_records) != sorted(expected_paths):
        raise ChainUnavailable(
            "the backup records read from the store do not exactly match the chain state",
            {"expected": expected_paths, "actual": sorted(backup_records)},
        )

    def validate_one(kind: str, state_record: dict[str, object], predecessor: dict[str, object] | None) -> dict[str, object]:
        path = validate_relative_path(str(state_record["path"]))
        record = backup_records[path]
        label = parse_backup_label(record["backup_label"])
        manifest = parse_manifest(record["backup_manifest"])
        if label["backup_start_lsn"] != manifest["manifest_start_lsn"] or label["timeline"] != manifest["manifest_timeline"]:
            raise ChainUnavailable("a backup label and manifest disagree about the backup start", {"path": path})
        expected_values = {
            "system_identifier": manifest["system_identifier"],
            "backup_start_lsn": label["backup_start_lsn"],
            "backup_end_lsn": manifest["backup_end_lsn"],
            "timeline": label["timeline"],
        }
        for key, expected in expected_values.items():
            if state_record.get(key) != expected:
                raise ChainUnavailable(
                    "the chain state disagrees with a backup input",
                    {"path": path, "field": key, "state": state_record.get(key), "backup": expected},
                )
        if int(manifest["system_identifier"]) != int(live["system_identifier"]):
            raise ChainUnavailable("the backup chain belongs to a different PostgreSQL system identifier", {"path": path})
        if int(label["timeline"]) != int(live["timeline"]):
            raise ChainUnavailable("the backup chain is not on the live PostgreSQL timeline", {"path": path})
        if kind == "full":
            if label["incremental_from_lsn"] is not None:
                raise ChainUnavailable("the chain full backup unexpectedly names an incremental parent", {"path": path})
        else:
            if predecessor is None or label["incremental_from_lsn"] != predecessor["backup_start_lsn"] or label["incremental_from_tli"] != predecessor["timeline"]:
                raise ChainUnavailable(
                    "an incremental backup does not reference its predecessor's start LSN and timeline",
                    {"path": path, "incremental_from_lsn": label["incremental_from_lsn"], "incremental_from_tli": label["incremental_from_tli"]},
                )
            if lsn_to_int(str(label["backup_start_lsn"])) <= lsn_to_int(str(predecessor["backup_start_lsn"])):
                raise ChainUnavailable("backup start LSNs do not strictly increase along the chain", {"path": path})
        return {
            "kind": kind,
            "path": path,
            **{key: state_record.get(key) for key in ("completed_at", "tree_stats", "physical_refresh_completed_at") if key in state_record},
            "system_identifier": int(manifest["system_identifier"]),
            "backup_start_lsn": str(label["backup_start_lsn"]),
            "backup_end_lsn": str(manifest["backup_end_lsn"]),
            "timeline": int(label["timeline"]),
            "incremental_from_lsn": label["incremental_from_lsn"],
            "incremental_from_tli": label["incremental_from_tli"],
            "manifest_file_count": manifest["manifest_file_count"],
        }

    full = validate_one("full", full_state, None)
    incrementals = []
    predecessor = full
    for item in increments_state:
        current = validate_one("incremental", item, predecessor)
        incrementals.append(current)
        predecessor = current
    reference = incrementals[-1] if incrementals else full
    return {
        "generation": generation,
        "full": full,
        "incrementals": incrementals,
        "reference": reference,
    }


def backup_input_paths(relative_path: str) -> tuple[str, str]:
    base = store_abspath(relative_path)
    return base + "/backup_label", base + "/backup_manifest"


def backup_has_external_tablespaces(relative_path: str) -> bool:
    base = shlex.quote(store_abspath(relative_path) + "/pg_tblspc")
    output = store_exec(
        "if [ -d " + base + " ]; then find " + base + " -mindepth 1 -print -quit; fi"
    ).stdout.strip()
    return bool(output)


def read_backup_record(relative_path: str) -> dict[str, str]:
    label_path, manifest_path = backup_input_paths(relative_path)
    return {
        "backup_label": store_read_text(relative_path + "/backup_label"),
        "backup_manifest": store_read_text(relative_path + "/backup_manifest"),
    }


def inspect_backup(relative_path: str) -> dict[str, object]:
    record = read_backup_record(relative_path)
    label = parse_backup_label(record["backup_label"])
    manifest = parse_manifest(record["backup_manifest"])
    if label["backup_start_lsn"] != manifest["manifest_start_lsn"] or label["timeline"] != manifest["manifest_timeline"]:
        raise ChainUnavailable("a backup label and manifest disagree about the backup start", {"path": relative_path})
    return {
        "path": relative_path,
        "system_identifier": manifest["system_identifier"],
        "backup_start_lsn": label["backup_start_lsn"],
        "backup_end_lsn": manifest["backup_end_lsn"],
        "timeline": label["timeline"],
        "incremental_from_lsn": label["incremental_from_lsn"],
        "incremental_from_tli": label["incremental_from_tli"],
        "manifest_file_count": manifest["manifest_file_count"],
        "tree_stats": tree_stats(relative_path),
    }


def validate_chain(*, project: bool = True) -> dict[str, object]:
    try:
        readiness = store_readiness()
        live = live_database_state()
        live_problems = live_chain_problems(live)
        if live_problems:
            raise ChainUnavailable("live PostgreSQL cannot serve the backup chain", live_problems)
        try:
            state = json.loads(store_read_text(CHAIN_STATE_PATH))
        except json.JSONDecodeError as error:
            raise ChainUnavailable("the backup-chain state is not valid JSON", {"error": str(error)}) from None
        if not isinstance(state, dict):
            raise ChainUnavailable("the backup-chain state is not a JSON object")
        expected = [expected_full_path(int(state.get("generation", -1)))]
        increments = state.get("incrementals")
        if isinstance(increments, list):
            expected.extend(str(item.get("path")) for item in increments if isinstance(item, dict))
        records = {path: read_backup_record(path) for path in expected if path.startswith(CHAIN_GENERATIONS + "/")}
        metadata = validate_chain_metadata(state, records, live)
        tablespace_paths = [
            item["path"] for item in [metadata["full"], *metadata["incrementals"]]
            if backup_has_external_tablespaces(str(item["path"]))
        ]
        if tablespace_paths:
            raise ChainUnavailable("the backup chain contains external tablespaces", {"paths": tablespace_paths})
        reference = metadata["reference"]
        if project:
            projection = wal_summary_projection(
                str(reference["backup_start_lsn"]), str(live["wal_lsn"]), str(live["wal_compression"]), int(live["timeline"])
            )
            if not projection["coverage_contiguous"]:
                raise ChainUnavailable("WAL summary coverage has a gap for the next incremental backup", projection["gaps"])
        else:
            # Post-incremental revalidation: structure, manifests, and LSN
            # chaining were already checked above. WAL-summary coverage of
            # the just-taken reference is not required here: the summarizer
            # has not yet produced a summary past a start LSN that is
            # seconds old, and the combine consumes no summaries. The
            # coverage leg runs at the next incremental's pre-validation
            # (project=True), by which time the reference is old enough
            # to be covered. The coverage state is still recorded below
            # so the revalidation evidence shows it.
            rows = available_summaries()
            projection = wal_summary_coverage(rows, str(reference["backup_start_lsn"]), int(live["timeline"]))
        return {
            "status": "pass",
            "store": readiness,
            "state": copy.deepcopy(state),
            "live": live,
            "wal_summary_projection": projection,
            "measurement": measurement(),
            "rebase": rebase_recommendation(state),
            **metadata,
        }
    except ChainUnavailable:
        raise
    except BaseException as error:
        raise ChainUnavailable("backup-chain validation could not complete", {"error": repr(error)}) from None


def rebase_recommendation(state: dict[str, object], now: datetime | None = None) -> dict[str, object]:
    now = now or datetime.now(UTC)
    reasons: list[str] = []
    incrementals = state.get("incrementals") if isinstance(state.get("incrementals"), list) else []
    incremental_bytes = 0
    for item in incrementals:
        if isinstance(item, dict):
            stats = item.get("tree_stats")
            if isinstance(stats, dict) and isinstance(stats.get("apparent_bytes"), int):
                incremental_bytes += int(stats["apparent_bytes"])
    if incremental_bytes >= REBASE_INCREMENTAL_BYTES:
        reasons.append("accumulated incremental bytes reached the rebase threshold")
    reconstruction = state.get("last_reconstruction")
    reconstruction_bytes = None
    reconstruction_seconds = None
    if isinstance(reconstruction, dict):
        if isinstance(reconstruction.get("backing_allocated_bytes_delta"), int):
            reconstruction_bytes = int(reconstruction["backing_allocated_bytes_delta"])
        if isinstance(reconstruction.get("elapsed_seconds"), (int, float)):
            reconstruction_seconds = float(reconstruction["elapsed_seconds"])
    if reconstruction_bytes is not None and reconstruction_bytes >= REBASE_RECONSTRUCTION_BYTES:
        reasons.append("measured reconstruction allocation reached the rebase threshold")
    if reconstruction_seconds is not None and reconstruction_seconds >= REBASE_RECONSTRUCTION_SECONDS:
        reasons.append("measured reconstruction time reached the rebase threshold")
    age_seconds = None
    full = state.get("full")
    refresh_completed_at = None
    if isinstance(full, dict):
        refresh_completed_at = full.get("physical_refresh_completed_at") or full.get("completed_at")
    if isinstance(refresh_completed_at, str):
        try:
            age_seconds = (now - parse_time(refresh_completed_at)).total_seconds()
            if age_seconds >= REBASE_FULL_AGE.total_seconds():
                reasons.append("the physically refreshed full backup reached the rebase age")
        except (TypeError, ValueError):
            reasons.append("the physically refreshed full backup completion time is invalid")
    else:
        reasons.append("the physically refreshed full backup completion time is absent")
    return {
        "due": bool(reasons),
        "reasons": reasons,
        "incremental_apparent_bytes": incremental_bytes,
        "incremental_threshold_bytes": REBASE_INCREMENTAL_BYTES,
        "last_reconstruction_allocated_bytes": reconstruction_bytes,
        "reconstruction_threshold_bytes": REBASE_RECONSTRUCTION_BYTES,
        "last_reconstruction_seconds": reconstruction_seconds,
        "reconstruction_threshold_seconds": REBASE_RECONSTRUCTION_SECONDS,
        "full_age_seconds": age_seconds,
        "full_age_threshold_seconds": REBASE_FULL_AGE.total_seconds(),
    }


@contextlib.contextmanager
def chain_lock(lock_path: Path | None = None):
    path = lock_path or (refresh.DEFAULT_RUNTIME_HOME.parent / "standing-backup-chain.lock")
    path.parent.mkdir(parents=True, exist_ok=True)
    handle = path.open("a", encoding="utf-8")
    try:
        try:
            fcntl.flock(handle.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise ChainUnavailable("another backup-chain operation holds the chain lock", {"lock_path": str(path)}) from None
        yield {"lock_path": str(path)}
    finally:
        try:
            fcntl.flock(handle.fileno(), fcntl.LOCK_UN)
        finally:
            handle.close()


def promotion_processes(ps_output: str | None = None) -> list[str]:
    if ps_output is None:
        ps_output = command("ps", "-eo", "pid=,ppid=,args=").stdout
    processes = []
    for line in ps_output.splitlines():
        fields = line.strip().split(None, 2)
        if len(fields) == 3 and PROMOTION_PROCESS_RE.search(fields[2]):
            processes.append(line.strip())
    return processes


def capacity_projection(validation: dict[str, object], min_free_bytes: int) -> dict[str, object]:
    projection = validation["wal_summary_projection"]
    measured = validation["measurement"]
    projected_total = int(projection["projected_total_step_bytes"])
    host_free = int(measured["host_free_bytes"])
    xfs = measured["xfs"]
    xfs_available = int(xfs["available_bytes"]) if isinstance(xfs, dict) else 0
    result = {
        "projected_total_step_bytes": projected_total,
        "host_free_bytes": host_free,
        "projected_host_free_after_step_bytes": host_free - projected_total,
        "minimum_host_free_bytes": min_free_bytes,
        "xfs_available_bytes": xfs_available,
        "projected_xfs_free_after_step_bytes": xfs_available - projected_total,
    }
    if xfs_available < projected_total:
        raise ChainUnavailable("the backup store cannot hold the projected rehearsal allocation", result)
    if host_free - projected_total < min_free_bytes:
        raise ChainUnavailable("the projected rehearsal allocation breaches the promotion free-space floor", result)
    return result


def standing_postgres_auth() -> dict[str, str]:
    inspected = json.loads(docker("inspect", STANDING_DATABASE).stdout)[0]
    environment = {}
    for item in inspected.get("Config", {}).get("Env") or []:
        key, separator, value = item.partition("=")
        if separator:
            environment[key] = value
    missing = [key for key in ("POSTGRES_USER", "POSTGRES_PASSWORD", "POSTGRES_DB") if not environment.get(key)]
    if missing:
        raise ChainOperationError("live database metadata lacks required PostgreSQL environment keys: " + ",".join(missing))
    return environment


@contextlib.contextmanager
def postgres_password_file(password: str):
    with tempfile.NamedTemporaryFile("w", encoding="utf-8", delete=False) as env_file:
        os.chmod(env_file.name, 0o600)
        env_file.write("PGPASSWORD=" + password + "\n")
    try:
        yield Path(env_file.name)
    finally:
        os.unlink(env_file.name)


def database_image() -> str:
    return docker("inspect", "--format", "{{.Image}}", STANDING_DATABASE).stdout.strip()


def backup_writer_command(
    target: str,
    auth: dict[str, str],
    env_file: Path,
    image: str,
    *,
    incremental_reference: str | None,
) -> list[str]:
    args = [
        "docker", "run", "--rm", "--user", "postgres",
        "--network", f"container:{STANDING_NAMESPACE}",
        "--env-file", str(env_file),
        "--label", f"com.rokurolize.wikijump.owner={BACKUP_OWNER}",
        "--label", "com.rokurolize.wikijump.role=standing-backup-writer",
        "--mount", f"type=bind,source={xfs_host_path()},target=/xfs",
        "--entrypoint", "pg_basebackup",
        image,
        "--host", "::1",
        "--username", auth["POSTGRES_USER"],
        "--pgdata", target,
        "--format", "plain",
        "--wal-method", "stream",
        "--checkpoint", "fast",
    ]
    if incremental_reference is not None:
        args.extend(["--incremental", incremental_reference + "/backup_manifest"])
    return args


def logged_run(run_logged, args: list[str], log: Path, cwd: Path, label: str) -> None:
    run_logged(args, log, cwd, label=label, append=True)


def take_incremental(
    validation: dict[str, object],
    run_id: str,
    log: Path,
    cwd: Path,
    run_logged,
) -> dict[str, object]:
    state = copy.deepcopy(validation["state"])
    generation = int(validation["generation"])
    sequence = len(validation["incrementals"]) + 1
    final_path = expected_incremental_path(generation, sequence)
    staging_path = f"{WORK_ROOT}/{run_id}/staging/incr-{sequence:06d}"
    reference = validation["reference"]
    before = measurement()
    started = time.monotonic()
    try:
        store_mkdir(f"{WORK_ROOT}/{run_id}/staging")
        if store_exists(final_path) or store_exists(staging_path):
            raise ChainUnavailable("the incremental backup target already exists", {"final_path": final_path, "staging_path": staging_path})
        auth = standing_postgres_auth()
        with postgres_password_file(auth["POSTGRES_PASSWORD"]) as env_file:
            args = backup_writer_command(
                store_abspath(staging_path).replace(STORE_ROOT, "/xfs", 1),
                auth,
                env_file,
                database_image(),
                incremental_reference=store_abspath(str(reference["path"])).replace(STORE_ROOT, "/xfs", 1),
            )
            logged_run(run_logged, args, log, cwd, "incremental pg_basebackup")
        store_rename(staging_path, final_path)
        record = inspect_backup(final_path)
        if record["incremental_from_lsn"] != reference["backup_start_lsn"] or record["incremental_from_tli"] != reference["timeline"]:
            raise ChainOperationError(
                "the completed incremental does not reference the validated predecessor: " + json.dumps(record, sort_keys=True)
            )
        item = {
            "sequence": sequence,
            "path": final_path,
            "completed_at": utc_now(),
            **record,
        }
        state["incrementals"] = [*list(state.get("incrementals") or []), item]
        state["last_incremental"] = {
            "completed_at": item["completed_at"],
            "sequence": sequence,
            "tree_stats": record["tree_stats"],
        }
        write_chain_state(state)
        after = measurement()
        return {
            "status": "pass",
            "sequence": sequence,
            "path": final_path,
            "elapsed_seconds": round(time.monotonic() - started, 3),
            "measurement_before": before,
            "measurement_after": after,
            "measurement_delta": measurement_delta(after, before),
            "record": item,
        }
    except BaseException as error:
        store_remove_work_path(staging_path)
        cleanup_error = None
        try:
            if store_exists(final_path) and not chain_state_references(final_path):
                remove_unreferenced_generation_path(final_path)
            store_trim()
        except BaseException as trim_error:
            cleanup_error = repr(trim_error)
        if cleanup_error is not None and not isinstance(error, ChainUnavailable):
            raise ChainUnavailable(
                "the incremental backup failed and its cleanup also failed",
                {"error": repr(error), "cleanup_error": cleanup_error},
            ) from None
        if isinstance(error, ChainUnavailable):
            raise
        raise ChainUnavailable("the incremental backup failed", {"error": repr(error), "cleanup_error": cleanup_error}) from None


def combine_inputs(validation: dict[str, object]) -> list[str]:
    return [str(validation["full"]["path"]), *[str(item["path"]) for item in validation["incrementals"]]]


def reconstruct_synthetic(
    validation: dict[str, object],
    run_id: str,
    log: Path,
    cwd: Path,
    run_logged,
) -> dict[str, object]:
    staging_path = f"{WORK_ROOT}/{run_id}/staging/synthetic"
    final_path = f"{WORK_ROOT}/{run_id}/synthetic"
    before = measurement()
    started = time.monotonic()
    try:
        if store_exists(final_path) or store_exists(staging_path):
            raise ChainUnavailable("the reconstruction output path already exists", {"final_path": final_path, "staging_path": staging_path})
        output = store_abspath(staging_path).replace(STORE_ROOT, "/xfs", 1)
        inputs = [store_abspath(path).replace(STORE_ROOT, "/xfs", 1) for path in combine_inputs(validation)]
        args = [
            "docker", "run", "--rm", "--network", "none", "--user", "postgres",
            "--label", f"com.rokurolize.wikijump.owner={BACKUP_OWNER}",
            "--label", "com.rokurolize.wikijump.role=standing-backup-combine",
            "--mount", f"type=bind,source={xfs_host_path()},target=/xfs",
            "--entrypoint", "pg_combinebackup",
            database_image(),
            "--copy-file-range",
            "--output", output,
            *inputs,
        ]
        logged_run(run_logged, args, log, cwd, "pg_combinebackup --copy-file-range")
        store_rename(staging_path, final_path)
        store_exec("sync -f /store/xfsmnt 2>/dev/null || sync")
        after = measurement()
        result = {
            "status": "pass",
            "path": final_path,
            "host_path": str(Path(xfs_host_path()) / final_path),
            "elapsed_seconds": round(time.monotonic() - started, 3),
            "measurement_before": before,
            "measurement_after": after,
            "measurement_delta": measurement_delta(after, before),
            "tree_stats": tree_stats(final_path),
        }
        state = copy.deepcopy(validation["state"])
        state["last_reconstruction"] = {
            "completed_at": utc_now(),
            "elapsed_seconds": result["elapsed_seconds"],
            "backing_allocated_bytes_delta": result["measurement_delta"].get("backing_allocated_bytes_delta"),
            "tree_stats": result["tree_stats"],
        }
        write_chain_state(state)
        return result
    except BaseException as error:
        store_remove_work_path(staging_path)
        try:
            store_trim()
        except BaseException as trim_error:
            raise ChainUnavailable(
                "the reconstruction failed and its trim cleanup also failed",
                {"error": repr(error), "trim_error": repr(trim_error)},
            ) from None
        if isinstance(error, ChainUnavailable):
            raise
        raise ChainUnavailable("the backup-chain reconstruction failed", {"error": repr(error)}) from None


def reflink_copy_tree(source: str, destination: str) -> dict[str, object]:
    validate_work_path(source)
    validate_work_path(destination)
    if store_exists(destination):
        raise ChainOperationError("the reflink rehearsal copy target already exists: " + destination)
    before = measurement()
    started = time.monotonic()
    store_exec(
        "python3 - "
        + shlex.quote(store_abspath(source))
        + " "
        + shlex.quote(store_abspath(destination))
        + "; sync -f /store/xfsmnt 2>/dev/null || sync",
        input_text=REFLINK_COPY_SCRIPT,
    )
    after = measurement()
    return {
        "status": "pass",
        "source_path": source,
        "path": destination,
        "host_path": str(Path(xfs_host_path()) / destination),
        "elapsed_seconds": round(time.monotonic() - started, 3),
        "measurement_before": before,
        "measurement_after": after,
        "measurement_delta": measurement_delta(after, before),
    }


def create_bind_volume(volume: str, host_path: str) -> None:
    result = docker(
        "volume", "create", "--driver", "local",
        "--label", "com.rokurolize.wikijump.owner=standing-rehearsal",
        "--opt", "type=none", "--opt", "o=bind", "--opt", f"device={host_path}",
        volume,
        check=False,
    )
    if result.returncode != 0 or result.stdout.strip() != volume:
        raise ChainUnavailable(
            "the synthetic rehearsal bind volume could not be created",
            {"returncode": result.returncode, "stdout": result.stdout[-1000:], "stderr": result.stderr[-2000:]},
        )


def clone_rehearsal_database(
    volume: str,
    run_id: str,
    log: Path,
    cwd: Path,
    *,
    min_free_bytes: int,
    run_logged,
) -> dict[str, object]:
    if not RUN_ID_RE.fullmatch(run_id):
        raise ValueError(f"unsafe backup-chain run id: {run_id!r}")
    log.write_text("", encoding="utf-8")
    try:
        with chain_lock() as lock:
            sweep = sweep_stale_work(run_id)
            validation = validate_chain()
            allocation = capacity_projection(validation, min_free_bytes)
            incremental = take_incremental(validation, run_id, log, cwd, run_logged)
            validated = validate_chain(project=False)
            combine = reconstruct_synthetic(validated, run_id, log, cwd, run_logged)
            rehearsal_path = f"{WORK_ROOT}/{run_id}/rehearsal"
            reflink_copy = reflink_copy_tree(str(combine["path"]), rehearsal_path)
            collapse = {
                "source_generation": int(validated["generation"]),
                "source_reference_path": str(validated["reference"]["path"]),
                "synthetic_path": str(combine["path"]),
            }
            create_bind_volume(volume, str(reflink_copy["host_path"]))
            return {
                "method": "backup-chain",
                "status": "pass",
                "run_id": run_id,
                "volume": volume,
                "work_path": f"{WORK_ROOT}/{run_id}",
                "synthetic_path": combine["path"],
                "synthetic_host_path": combine["host_path"],
                "rehearsal_path": reflink_copy["path"],
                "rehearsal_host_path": reflink_copy["host_path"],
                "chain_collapse": collapse,
                "lock": lock,
                "validation": validation,
                "stale_work_sweep": sweep,
                "allocation_projection": allocation,
                "incremental": incremental,
                "combine": combine,
                "reflink_copy": reflink_copy,
                "reclaimed": False,
            }
    except ChainUnavailable as error:
        store_remove_work_path(f"{WORK_ROOT}/{run_id}")
        try:
            store_trim()
        except BaseException:
            pass
        raise error
    except BaseException as error:
        store_remove_work_path(f"{WORK_ROOT}/{run_id}")
        try:
            store_trim()
        except BaseException as trim_error:
            raise ChainUnavailable(
                "the backup-chain rehearsal clone failed and its trim cleanup also failed",
                {"error": repr(error), "trim_error": repr(trim_error)},
            ) from None
        raise ChainUnavailable("the backup-chain rehearsal clone failed", {"error": repr(error)}) from None


def container_consumers(*, host_path: str | None = None, volume: str | None = None) -> list[dict[str, object]]:
    ids = docker("ps", "--all", "--quiet").stdout.split()
    if not ids:
        return []
    inspected = json.loads(docker("inspect", *ids).stdout)
    consumers = []
    for item in inspected:
        mounts = item.get("Mounts") or []
        matched = False
        for mount in mounts:
            if not isinstance(mount, dict):
                continue
            source = str(mount.get("Source", ""))
            if host_path and (source == host_path or source.startswith(host_path + "/")):
                matched = True
            if volume and mount.get("Name") == volume:
                matched = True
        if matched:
            consumers.append(
                {
                    "id": str(item.get("Id", ""))[:12],
                    "name": str(item.get("Name", "")).lstrip("/"),
                    "running": bool(item.get("State", {}).get("Running")),
                }
            )
    return consumers


def remove_volume_reference(volume: str) -> None:
    result = docker("volume", "rm", "--force", volume, check=False)
    if result.returncode != 0 and "No such volume" not in result.stderr and "no such volume" not in result.stderr.lower():
        raise ChainOperationError(
            "the rehearsal bind volume reference could not be removed: " + result.stderr[-1000:]
        )


def adopt_synthetic_full(candidate: dict[str, object]) -> dict[str, object]:
    """Replace the retained chain with a synthetic full that already proved
    bootable as a rehearsal. The mutable rehearsal copy remains in work; only
    the pristine combine output moves. The old generation is retired after
    the replacement state validates, so a mismatch or validation failure
    leaves the prior chain active."""
    required = ("source_generation", "source_reference_path", "synthetic_path")
    missing = [key for key in required if key not in candidate]
    if missing:
        raise ChainOperationError("the synthetic-chain adoption record lacks " + ",".join(missing))
    before = measurement()
    started = time.monotonic()
    with chain_lock():
        validation = validate_chain(project=False)
        state = copy.deepcopy(validation["state"])
        old_generation = int(validation["generation"])
        reference = validation["reference"]
        mismatches = {}
        if int(candidate["source_generation"]) != old_generation:
            mismatches["generation"] = {"candidate": candidate["source_generation"], "active": old_generation}
        if str(candidate["source_reference_path"]) != str(reference["path"]):
            mismatches["reference_path"] = {"candidate": candidate["source_reference_path"], "active": reference["path"]}
        if mismatches:
            raise ChainOperationError("the backup chain changed after the synthetic full was built: " + json.dumps(mismatches, sort_keys=True))
        synthetic_path = validate_work_path(str(candidate["synthetic_path"]))
        if not store_exists(synthetic_path):
            raise ChainOperationError("the proven synthetic full no longer exists: " + synthetic_path)
        synthetic = inspect_backup(synthetic_path)
        comparisons = {
            "backup_start_lsn": (synthetic["backup_start_lsn"], reference["backup_start_lsn"]),
            "backup_end_lsn": (synthetic["backup_end_lsn"], reference["backup_end_lsn"]),
            "timeline": (synthetic["timeline"], reference["timeline"]),
            "system_identifier": (synthetic["system_identifier"], reference["system_identifier"]),
        }
        wrong = {key: {"synthetic": pair[0], "reference": pair[1]} for key, pair in comparisons.items() if pair[0] != pair[1]}
        if synthetic["incremental_from_lsn"] is not None or synthetic["incremental_from_tli"] is not None:
            wrong["incremental_parent"] = {
                "lsn": synthetic["incremental_from_lsn"],
                "timeline": synthetic["incremental_from_tli"],
            }
        if wrong:
            raise ChainOperationError("the synthetic full does not exactly represent the active chain tip: " + json.dumps(wrong, sort_keys=True))

        new_generation = old_generation + 1
        final_path = expected_full_path(new_generation)
        new_root = generation_root(new_generation)
        if store_exists(final_path):
            raise ChainOperationError("the synthetic full activation target already exists: " + final_path)
        moved = False
        state_written = False
        try:
            store_mkdir(new_root)
            store_rename(synthetic_path, final_path)
            moved = True
            record = inspect_backup(final_path)
            completed_at = str(reference.get("completed_at") or utc_now())
            full = validation["full"]
            physical_refresh = str(full.get("physical_refresh_completed_at") or full.get("completed_at") or completed_at)
            new_state = {
                "schema": SCHEMA,
                "status": "active",
                "generation": new_generation,
                "created_at": utc_now(),
                "full": {
                    "path": final_path,
                    "completed_at": completed_at,
                    **record,
                    "physical_refresh_completed_at": physical_refresh,
                },
                "incrementals": [],
            }
            write_chain_state(new_state)
            state_written = True
            try:
                validate_chain(project=False)
            except BaseException as validation_error:
                write_chain_state(state)
                state_written = False
                raise ChainOperationError("the adopted synthetic full did not validate; the previous chain state was restored: " + repr(validation_error)) from None
        except BaseException:
            if moved and not state_written and not chain_state_references(final_path):
                store_exec("rm -rf -- " + shlex.quote(store_abspath(new_root)), check=False)
            raise

        old_root = generation_root(old_generation)
        validate_generation_path(old_root)
        store_exec("rm -rf -- " + shlex.quote(store_abspath(old_root)))
        store_trim()
        after = measurement()
        return {
            "status": "pass",
            "old_generation": old_generation,
            "new_generation": new_generation,
            "path": final_path,
            "elapsed_seconds": round(time.monotonic() - started, 3),
            "measurement_before": before,
            "measurement_after": after,
            "measurement_delta": measurement_delta(after, before),
        }


def reclaim_work(work_path: str, *, volume: str | None = None, check_consumers: bool = True, adopt_chain: dict[str, object] | None = None) -> dict[str, object]:
    validate_work_path(work_path)
    before = measurement()
    host_path = str(Path(xfs_host_path()) / work_path)
    consumers = container_consumers(host_path=host_path, volume=volume) if check_consumers else []
    if consumers:
        raise ChainOperationError("refusing to reclaim a rehearsal output still mounted by containers: " + json.dumps(consumers, sort_keys=True))
    if volume:
        remove_volume_reference(volume)
    adoption = None
    if adopt_chain is not None:
        try:
            adoption = adopt_synthetic_full(adopt_chain)
        except BaseException as error:
            adoption = {"status": "error", "error": str(error)}
    existed = store_exists(work_path)
    if existed:
        store_remove_work_path(work_path)
    store_trim()
    after = measurement()
    result = {
        "status": "pass",
        "work_path": work_path,
        "volume": volume,
        "existed": existed,
        "consumers_checked": check_consumers,
        "measurement_before": before,
        "measurement_after": after,
        "measurement_delta": measurement_delta(after, before),
    }
    if adoption is not None:
        result["chain_adoption"] = adoption
    return result


PROMOTION_WORK_ID_RE = re.compile(r"^[0-9a-f]{12}-[0-9]{8}T[0-9]{6}Z$")


def list_work_run_ids() -> list[str]:
    result = store_exec("ls -1 " + shlex.quote(store_abspath(WORK_ROOT)), check=False)
    if result.returncode != 0:
        return []
    return [line.strip() for line in result.stdout.splitlines() if line.strip()]


def sweep_stale_work(current_run_id: str) -> dict[str, object]:
    """Reclaim other promotions' leftover rehearsal outputs before this
    run's combine writes its own. A rehearsal preserved for forensics keeps
    its database volume bound into its work directory, so reclaim_work's
    consumer check decides what is safe to remove; anything still consumed
    is skipped, and a sweep failure never fails the clone that hosts it."""
    reclaimed: list[object] = []
    skipped: list[object] = []
    failed: list[object] = []
    for run_id in list_work_run_ids():
        if run_id == current_run_id or not PROMOTION_WORK_ID_RE.fullmatch(run_id):
            skipped.append({"run_id": run_id, "reason": "not a stale promotion output"})
            continue
        try:
            result = reclaim_work(f"{WORK_ROOT}/{run_id}")
        except ChainOperationError as error:
            skipped.append({"run_id": run_id, "reason": str(error)})
            continue
        except BaseException as error:
            failed.append({"run_id": run_id, "error": repr(error)})
            continue
        reclaimed.append({"run_id": run_id, "measurement_delta": result["measurement_delta"]})
    return {"status": "pass", "reclaimed": reclaimed, "skipped": skipped, "failed": failed}


def select_database_copy_method(
    requested: str,
    fallback: str,
    chain_error: ChainUnavailable | None,
) -> dict[str, object]:
    if requested != "backup-chain":
        return {"method": requested, "selection": "requested"}
    if chain_error is None:
        return {"method": "backup-chain", "selection": "chain-validated"}
    if fallback == "none":
        raise chain_error
    return {
        "method": fallback,
        "selection": "fallback",
        "fallback_from": "backup-chain",
        "fallback_reason": chain_error.reason,
        "fallback_details": chain_error.details,
    }


def full_backup_projection(live: dict[str, object], measured: dict[str, object], min_free_bytes: int) -> dict[str, object]:
    projected = int(live["database_size_bytes"]) + FULL_BACKUP_MARGIN_BYTES
    host_free = int(measured["host_free_bytes"])
    xfs = measured["xfs"]
    xfs_available = int(xfs["available_bytes"]) if isinstance(xfs, dict) else 0
    result = {
        "database_size_bytes": live["database_size_bytes"],
        "full_backup_margin_bytes": FULL_BACKUP_MARGIN_BYTES,
        "projected_full_backup_bytes": projected,
        "host_free_bytes": host_free,
        "projected_host_free_after_full_bytes": host_free - projected,
        "minimum_host_free_bytes": min_free_bytes,
        "xfs_available_bytes": xfs_available,
        "projected_xfs_free_after_full_bytes": xfs_available - projected,
    }
    if xfs_available < projected:
        raise ChainOperationError("the backup store cannot hold a fresh full backup while retaining the old chain: " + json.dumps(result, sort_keys=True))
    if host_free - projected < min_free_bytes:
        raise ChainOperationError("the projected fresh full backup breaches the free-space floor: " + json.dumps(result, sort_keys=True))
    return result


def rebase_chain(log: Path, cwd: Path, *, min_free_bytes: int, run_logged) -> dict[str, object]:
    processes = promotion_processes()
    if processes:
        raise ChainOperationError("refusing to rebase while a promotion process is active: " + repr(processes))
    started = time.monotonic()
    with chain_lock():
        validation = validate_chain(project=False)
        state = validation["state"]
        old_generation = int(validation["generation"])
        new_generation = old_generation + 1
        live = live_database_state()
        measured = measurement()
        projection = full_backup_projection(live, measured, min_free_bytes)
        run_id = "rebase-" + datetime.now(UTC).strftime("%Y%m%dT%H%M%SZ")
        staging_path = f"{WORK_ROOT}/{run_id}/staging/full"
        final_path = expected_full_path(new_generation)
        before = measurement()
        try:
            store_mkdir(f"{WORK_ROOT}/{run_id}/staging")
            if store_exists(final_path) or store_exists(staging_path):
                raise ChainOperationError("the rebase full-backup target already exists")
            auth = standing_postgres_auth()
            with postgres_password_file(auth["POSTGRES_PASSWORD"]) as env_file:
                args = backup_writer_command(
                    store_abspath(staging_path).replace(STORE_ROOT, "/xfs", 1),
                    auth,
                    env_file,
                    database_image(),
                    incremental_reference=None,
                )
                logged_run(run_logged, args, log, cwd, "rebase full pg_basebackup")
            store_mkdir(generation_root(new_generation))
            store_rename(staging_path, final_path)
            record = inspect_backup(final_path)
            if record["incremental_from_lsn"] is not None:
                raise ChainOperationError("the rebase full backup unexpectedly has an incremental parent")
            new_state = {
                "schema": SCHEMA,
                "status": "active",
                "generation": new_generation,
                "created_at": utc_now(),
                "full": {
                    "path": final_path,
                    "completed_at": utc_now(),
                    **record,
                    "physical_refresh_completed_at": utc_now(),
                },
                "incrementals": [],
            }
            write_chain_state(new_state)
            try:
                validate_chain(project=False)
            except BaseException as validation_error:
                write_chain_state(state)
                raise ChainOperationError("the rebased chain did not validate; the previous chain state was restored: " + repr(validation_error)) from None
            old_root = generation_root(old_generation)
            validate_generation_path(old_root)
            store_exec("rm -rf -- " + shlex.quote(store_abspath(old_root)))
            store_trim()
            after = measurement()
            return {
                "status": "pass",
                "old_generation": old_generation,
                "new_generation": new_generation,
                "projection": projection,
                "elapsed_seconds": round(time.monotonic() - started, 3),
                "measurement_before": before,
                "measurement_after": after,
                "measurement_delta": measurement_delta(after, before),
                "full": record,
            }
        except BaseException as error:
            store_remove_work_path(f"{WORK_ROOT}/{run_id}")
            try:
                store_trim()
            except BaseException as trim_error:
                raise ChainOperationError(
                    "the rebase failed and its trim cleanup also failed: "
                    + repr(error) + "; trim: " + repr(trim_error)
                ) from None
            if isinstance(error, ChainOperationError):
                raise
            raise ChainOperationError("the backup-chain rebase failed: " + repr(error)) from None


def bootstrap_chain(
    log: Path,
    cwd: Path,
    *,
    min_free_bytes: int,
    run_logged,
) -> dict[str, object]:
    processes = promotion_processes()
    if processes:
        raise ChainOperationError("refusing to bootstrap while a promotion process is active: " + repr(processes))
    started = time.monotonic()
    with chain_lock():
        store_readiness()
        if store_exists(CHAIN_STATE_PATH) or chain_generations_present():
            raise ChainOperationError(
                "refusing to bootstrap a store that already has backup-chain state or generations"
            )
        live = live_database_state()
        live_problems = live_chain_problems(live)
        if live_problems:
            raise ChainUnavailable("live PostgreSQL cannot serve the backup chain", live_problems)
        measured = measurement()
        projection = full_backup_projection(live, measured, min_free_bytes)
        generation = 1
        final_path = expected_full_path(generation)
        run_id = "bootstrap-" + datetime.now(UTC).strftime("%Y%m%dT%H%M%SZ")
        staging_path = f"{WORK_ROOT}/{run_id}/staging/full"
        before = measurement()
        generation_created = False
        try:
            store_mkdir(f"{WORK_ROOT}/{run_id}/staging")
            if store_exists(final_path) or store_exists(staging_path):
                raise ChainOperationError("the bootstrap full-backup target already exists")
            auth = standing_postgres_auth()
            with postgres_password_file(auth["POSTGRES_PASSWORD"]) as env_file:
                args = backup_writer_command(
                    store_abspath(staging_path).replace(STORE_ROOT, "/xfs", 1),
                    auth,
                    env_file,
                    database_image(),
                    incremental_reference=None,
                )
                logged_run(run_logged, args, log, cwd, "bootstrap full pg_basebackup")
            store_mkdir(generation_root(generation))
            generation_created = True
            store_rename(staging_path, final_path)
            record = inspect_backup(final_path)
            if record["incremental_from_lsn"] is not None:
                raise ChainOperationError("the bootstrap full backup unexpectedly has an incremental parent")
            completed_at = utc_now()
            new_state = {
                "schema": SCHEMA,
                "status": "active",
                "generation": generation,
                "created_at": completed_at,
                "full": {
                    "path": final_path,
                    "completed_at": completed_at,
                    **record,
                    "physical_refresh_completed_at": completed_at,
                },
                "incrementals": [],
            }
            write_chain_state(new_state)
            try:
                validate_chain(project=False)
            except BaseException as validation_error:
                remove_chain_state()
                raise ChainOperationError(
                    "the bootstrapped chain did not validate; its state was removed: " + repr(validation_error)
                ) from None
            store_trim()
            after = measurement()
            return {
                "status": "pass",
                "generation": generation,
                "projection": projection,
                "elapsed_seconds": round(time.monotonic() - started, 3),
                "measurement_before": before,
                "measurement_after": after,
                "measurement_delta": measurement_delta(after, before),
                "full": record,
            }
        except BaseException as error:
            store_remove_work_path(f"{WORK_ROOT}/{run_id}")
            cleanup_error = None
            try:
                if generation_created and not chain_state_references(final_path):
                    store_exec("rm -rf -- " + shlex.quote(store_abspath(generation_root(generation))))
                store_trim()
            except BaseException as trim_error:
                cleanup_error = repr(trim_error)
            if isinstance(error, ChainOperationError):
                if cleanup_error is not None:
                    raise ChainOperationError(str(error) + "; cleanup also failed: " + cleanup_error) from None
                raise
            raised = "the backup-chain bootstrap failed: " + repr(error)
            if cleanup_error is not None:
                raised += "; cleanup also failed: " + cleanup_error
            raise ChainOperationError(raised) from None


def status_json() -> dict[str, object]:
    try:
        return {"status": "pass", "validation": validate_chain()}
    except ChainUnavailable as error:
        return {"status": "unavailable", "reason": error.reason, "details": error.details}


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = parser.add_subparsers(dest="command", required=True)
    sub.add_parser("status")
    bootstrap = sub.add_parser("bootstrap")
    bootstrap.add_argument("--log", type=Path, required=True)
    bootstrap.add_argument("--cwd", type=Path, default=Path.cwd())
    bootstrap.add_argument("--min-free-gib", type=float, default=10.0)
    reclaim = sub.add_parser("reclaim-work")
    reclaim.add_argument("work_path")
    reclaim.add_argument("--volume")
    reclaim.add_argument("--no-consumer-check", action="store_true")
    rebase = sub.add_parser("rebase")
    rebase.add_argument("--log", type=Path, required=True)
    rebase.add_argument("--cwd", type=Path, default=Path.cwd())
    rebase.add_argument("--min-free-gib", type=float, default=10.0)
    return parser.parse_args()


def main() -> int:
    args = parse_args()
    if args.command == "status":
        print(json.dumps(status_json(), indent=2, sort_keys=True))
        return 0
    if args.command == "bootstrap" or args.command == "rebase":
        def run_logged(command_args, log, cwd, label=None, append=False):
            with log.open("a" if append else "w", encoding="utf-8") as output:
                result = subprocess.run(command_args, cwd=cwd, text=True, stdout=subprocess.PIPE, stderr=output)
                output.write(result.stdout)
            if result.returncode != 0:
                raise RuntimeError(f"{label or command_args[0]} failed; see {log}")
            return result.stdout
        args.log.write_text("", encoding="utf-8")
        if args.command == "bootstrap":
            output = bootstrap_chain(
                args.log,
                args.cwd,
                min_free_bytes=int(args.min_free_gib * GIB),
                run_logged=run_logged,
            )
        else:
            output = rebase_chain(
                args.log,
                args.cwd,
                min_free_bytes=int(args.min_free_gib * GIB),
                run_logged=run_logged,
            )
        print(json.dumps(output, indent=2, sort_keys=True))
        return 0
    if args.command == "reclaim-work":
        output = reclaim_work(args.work_path, volume=args.volume, check_consumers=not args.no_consumer_check)
        print(json.dumps(output, indent=2, sort_keys=True))
        return 0
    raise AssertionError(args.command)


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (ChainUnavailable, ChainOperationError, RuntimeError, ValueError) as error:
        print(json.dumps({"status": "error", "error": str(error)}, indent=2, sort_keys=True), file=sys.stderr)
        raise SystemExit(1)
