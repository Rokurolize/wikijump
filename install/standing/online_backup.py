from __future__ import annotations

from dataclasses import dataclass
import os
from pathlib import Path
import re
import select
import subprocess
import threading
import time


WAL_SEGMENT_SIZE = 16 * 1024 * 1024
WAL_SEGMENTS_PER_LOGID = 0x100000000 // WAL_SEGMENT_SIZE
BACKUP_LABEL_START = re.compile(
    r"START WAL LOCATION: ([0-9A-F]+/[0-9A-F]+) \(file ([0-9A-F]{24})\)"
)
BACKUP_LABEL_TIMELINE = re.compile(r"START TIMELINE: ([0-9]+)")

COPY_TREE_SCRIPT = r'''set -eu
cd /source
if [ -n "$(find ./pg_tblspc -mindepth 1 -print -quit 2>/dev/null)" ]; then
  echo 'external tablespaces are not supported by the rehearsal clone copy' >&2
  exit 1
fi
find . \( -path './postmaster.pid' -o -path './postmaster.opts' -o -path './global/pg_control' \) -prune -o \
  -path './pg_wal/*' -prune -o \
  \( -path './pg_replslot/*' -prune \) -o \
  \( -type d -o -type l \) -print > /tmp/clone-directories
tar --no-recursion -cf - -T /tmp/clone-directories | tar -xf - -C /target
find . \( -path './postmaster.pid' -o -path './postmaster.opts' -o -path './global/pg_control' \) -prune -o \
  -path './pg_wal/*' -prune -o \
  \( -path './pg_replslot/*' -prune \) -o \
  -type f -print0 |
  xargs -0 -r -n1 -P8 sh -c '
    set -e
    src=$1
    rel=${src#./}
    dst=/target/$rel
    mkdir -p "$(dirname "$dst")"
    size=$(stat -c %s "$src" 2>/dev/null) || exit 0
    mode=$(stat -c %a "$src" 2>/dev/null) || exit 0
    owner=$(stat -c %u:%g "$src" 2>/dev/null) || exit 0
    if [ "$size" -gt 8388608 ]; then
      if ! dd if="$src" of="$dst" bs=4M oflag=direct status=none; then
        [ ! -e "$src" ] && exit 0
        exit 1
      fi
    else
      if ! cp "$src" "$dst"; then
        [ ! -e "$src" ] && exit 0
        exit 1
      fi
    fi
    chmod "$mode" "$dst"
    chown "$owner" "$dst"
    [ ! -e "$src" ] || touch -r "$src" "$dst"
  ' sh
'''

COPY_CONTROL_SCRIPT = r'''set -eu
attempt=1
while [ "$attempt" -le 20 ]; do
  cp /source/global/pg_control /target/global/pg_control
  if pg_controldata /target >/dev/null 2>&1; then
    break
  fi
  attempt=$((attempt + 1))
  sleep 0.1 2>/dev/null || sleep 1
done
pg_controldata /target >/dev/null
chmod 600 /target/global/pg_control
chown postgres:postgres /target/global/pg_control
touch -r /source/global/pg_control /target/global/pg_control
'''

COPY_WAL_SCRIPT = r'''set -eu
mkdir -p /target/pg_wal
for name in $WAL_NAMES; do
  if [ ! -f "/source/pg_wal/$name" ]; then
    echo "required WAL segment $name is missing" >&2
    exit 1
  fi
  cp "/source/pg_wal/$name" "/target/pg_wal/$name"
done
chmod 700 /target/pg_wal
chown postgres:postgres /target/pg_wal /target/pg_wal/* 2>/dev/null || true
'''


def parse_lsn(value: str) -> int:
    high, low = value.split("/", 1)
    return (int(high, 16) << 32) + int(low, 16)


def wal_segment_number(position: int) -> int:
    return position // WAL_SEGMENT_SIZE


def wal_segment_name(segment_number: int, timeline: int) -> str:
    logid, segment = divmod(segment_number, WAL_SEGMENTS_PER_LOGID)
    return f"{timeline:08X}{logid:08X}{segment:08X}"


def backup_label_start(label: str) -> tuple[str, str, int]:
    start = BACKUP_LABEL_START.search(label)
    timeline = BACKUP_LABEL_TIMELINE.search(label)
    if start is None or timeline is None:
        raise RuntimeError("pg_backup_stop returned an unrecognized backup_label")
    return start.group(1), start.group(2), int(timeline.group(1))


def wal_segment_names(label: str, stop_lsn: str) -> list[str]:
    start_lsn, start_file, timeline = backup_label_start(label)
    start_segment = wal_segment_number(parse_lsn(start_lsn))
    stop_segment = wal_segment_number(parse_lsn(stop_lsn) - 1)
    if stop_segment < start_segment:
        raise RuntimeError("backup stop LSN precedes its start LSN")
    if wal_segment_name(start_segment, timeline) != start_file:
        raise RuntimeError("backup_label start file does not match its start LSN")
    count = stop_segment - start_segment + 1
    if count > 512:
        raise RuntimeError(f"online backup requires an unreasonable {count} WAL segments")
    return [wal_segment_name(start_segment + index, timeline) for index in range(count)]


def copy_unescape(value: str) -> str:
    escapes = {
        "b": "\b", "f": "\f", "n": "\n", "r": "\r", "t": "\t", "v": "\v", "\\": "\\",
    }
    output = []
    index = 0
    while index < len(value):
        if value[index] != "\\":
            output.append(value[index])
            index += 1
        elif index + 1 < len(value):
            output.append(escapes.get(value[index + 1], value[index + 1]))
            index += 2
        else:
            index += 1
    return "".join(output)


class PsqlSession:
    def __init__(self, container: str):
        self.process = subprocess.Popen(
            [
                "docker", "exec", "-i", container, "sh", "-c",
                'PGPASSWORD="$POSTGRES_PASSWORD" exec psql -h 127.0.0.1 -U "$POSTGRES_USER" -d "$POSTGRES_DB" -qAt -v ON_ERROR_STOP=1',
            ],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            bufsize=0,
        )
        self.serial = 0
        self.pending = b""
        self.stderr_parts = []
        self.stderr_thread = threading.Thread(target=self._drain_stderr, daemon=True)
        self.stderr_thread.start()

    def _drain_stderr(self) -> None:
        if self.process.stderr is None:
            return
        while True:
            chunk = os.read(self.process.stderr.fileno(), 4096)
            if not chunk:
                return
            self.stderr_parts.append(chunk)

    def _readline(self, timeout: float) -> str | None:
        if self.process.stdout is None:
            return None
        deadline = time.monotonic() + timeout
        while b"\n" not in self.pending:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                return None
            ready, _, _ = select.select([self.process.stdout], [], [], remaining)
            if not ready:
                return None
            chunk = os.read(self.process.stdout.fileno(), 4096)
            if not chunk:
                return None
            self.pending += chunk
        line, self.pending = self.pending.split(b"\n", 1)
        return line.decode("utf-8", errors="replace").rstrip("\r")

    def query(self, statement: str, timeout: float = 30) -> list[str]:
        if self.process.stdin is None:
            raise RuntimeError("the backup SQL connection is closed")
        self.serial += 1
        sentinel = f"__online_backup_done_{self.serial}__"
        try:
            self.process.stdin.write((statement.rstrip() + f"\nSELECT '{sentinel}';\n").encode())
            self.process.stdin.flush()
        except (BrokenPipeError, ValueError):
            raise RuntimeError("the backup SQL connection closed before the command completed") from None
        lines = []
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            line = self._readline(max(0, deadline - time.monotonic()))
            if line is None:
                break
            if line == sentinel:
                return lines[:-1] if lines and lines[-1] == "" else lines
            lines.append(line)
        stderr = b"".join(self.stderr_parts).decode("utf-8", errors="replace")
        raise RuntimeError(
            f"the backup SQL connection did not complete {statement[:80]!r}; output={lines!r}; stderr={stderr!r}"
        )

    def close(self) -> None:
        if self.process.stdin is not None:
            try:
                self.process.stdin.close()
            except (BrokenPipeError, ValueError):
                pass
        try:
            self.process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            self.process.kill()
            self.process.wait()
        self.stderr_thread.join(timeout=1)

    def __enter__(self) -> "PsqlSession":
        return self

    def __exit__(self, exc_type, exc, traceback) -> None:
        self.close()


@dataclass
class BackupStop:
    lsn: str
    label: str
    tablespace_map: str


def logged_copy(args: list[str], log: Path, cwd: Path, label: str, env: dict[str, str] | None = None) -> None:
    with log.open("a", encoding="utf-8") as output:
        output.write(f"\n--- {label} ---\n")
        output.flush()
        result = subprocess.run(
            args, cwd=cwd, env=env, text=True, stdout=output, stderr=output
        )
    if result.returncode != 0:
        raise RuntimeError(f"{label} failed; see {log}")


def write_target_file(image: str, volume: str, name: str, contents: str, log: Path, cwd: Path) -> None:
    script = (
        "set -eu\n"
        "cat > /target/" + name + "\n"
        "chown postgres:postgres /target/" + name + "\n"
        "chmod 600 /target/" + name + "\n"
    )
    result = subprocess.run(
        [
            "docker", "run", "--rm", "-i", "--network", "none", "--entrypoint", "sh",
            "--volume", f"{volume}:/target", image, "-c", script,
        ],
        cwd=cwd,
        input=contents,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    if result.returncode != 0:
        with log.open("a", encoding="utf-8") as output:
            output.write(f"\n--- write {name} ---\n{result.stdout}{result.stderr}")
        raise RuntimeError(f"writing {name} into the rehearsal database volume failed; see {log}")


def clone_database_tree(container: str, source_volume: str, image: str, volume: str, log: Path, cwd: Path) -> dict[str, object]:
    started = time.monotonic()
    log.write_text("", encoding="utf-8")
    slot_name = "standing_clone_" + str(os.getpid())
    data_copy_seconds = 0.0
    wal_copy_seconds = 0.0
    with PsqlSession(container) as session:
        backup_active = False
        try:
            session.query(f"SELECT * FROM pg_create_physical_replication_slot('{slot_name}', true, true);")
            session.query("SELECT pg_backup_start('standing-rehearsal-clone', true);")
            backup_active = True
            copy_started = time.monotonic()
            logged_copy(
                [
                    "docker", "run", "--rm", "--network", "none", "--entrypoint", "sh",
                    "--name", volume + "-data-copy",
                    "--volume", f"{source_volume}:/source:ro",
                    "--volume", f"{volume}:/target", image, "-c", COPY_TREE_SCRIPT,
                ],
                log,
                cwd,
                "parallel data-file copy",
            )
            data_copy_seconds = time.monotonic() - copy_started
            rows = session.query("COPY (SELECT lsn, labelfile, spcmapfile FROM pg_backup_stop(false)) TO STDOUT;")
            backup_active = False
            if len(rows) != 1:
                raise RuntimeError(f"pg_backup_stop returned {len(rows)} rows")
            fields = rows[0].split("\t")
            fields += [""] * (3 - len(fields))
            stop = BackupStop(copy_unescape(fields[0]), copy_unescape(fields[1]), copy_unescape(fields[2]))
            names = wal_segment_names(stop.label, stop.lsn)
            logged_copy(
                [
                    "docker", "run", "--rm", "--network", "none", "--entrypoint", "sh",
                    "--name", volume + "-control-copy",
                    "--volume", f"{source_volume}:/source:ro",
                    "--volume", f"{volume}:/target", image, "-c", COPY_CONTROL_SCRIPT,
                ],
                log,
                cwd,
                "control-file copy",
            )
            wal_started = time.monotonic()
            logged_copy(
                [
                    "docker", "run", "--rm", "--network", "none", "--entrypoint", "sh",
                    "--name", volume + "-wal-copy",
                    "--env", "WAL_NAMES=" + " ".join(names),
                    "--volume", f"{source_volume}:/source:ro",
                    "--volume", f"{volume}:/target", image, "-c", COPY_WAL_SCRIPT,
                ],
                log,
                cwd,
                "WAL segment copy",
            )
            wal_copy_seconds = time.monotonic() - wal_started
        except BaseException:
            for suffix in ("-data-copy", "-control-copy", "-wal-copy"):
                subprocess.run(["docker", "rm", "--force", volume + suffix], capture_output=True)
            if backup_active:
                try:
                    session.query("SELECT pg_backup_stop(false);", timeout=10)
                except BaseException:
                    pass
            raise
    write_target_file(image, volume, "backup_label", stop.label, log, cwd)
    if stop.tablespace_map:
        write_target_file(image, volume, "tablespace_map", stop.tablespace_map, log, cwd)
    return {
        "data_copy_seconds": data_copy_seconds,
        "wal_copy_seconds": wal_copy_seconds,
        "elapsed_seconds": time.monotonic() - started,
        "stop_lsn": stop.lsn,
        "wal_segments": len(names),
        "slot_name": slot_name,
    }
