from __future__ import annotations

import contextlib
from pathlib import Path
import os
import subprocess
import sys
import tempfile
import tomllib
import unittest
from types import SimpleNamespace
from unittest import mock

sys.path.insert(0, str(Path(__file__).parents[1]))
import online_backup  # noqa: E402
import preflight  # noqa: E402


def make_backup_label(
    start: str = "0/05000028",
    start_file: str = "000000010000000000000005",
    timeline: int = 1,
) -> str:
    return (
        f"START WAL LOCATION: {start} (file {start_file})\n"
        "CHECKPOINT LOCATION: 0/05000080\n"
        "BACKUP METHOD: streamed\n"
        "BACKUP FROM: primary\n"
        "START TIME: test\n"
        "LABEL: test\n"
        f"START TIMELINE: {timeline}\n"
    )


def pipe_stream(data: bytes):
    read_fd, write_fd = os.pipe()
    if data:
        os.write(write_fd, data)
    os.close(write_fd)
    return os.fdopen(read_fd, "rb", buffering=0)


_DEFAULT_STDIN = object()


class FakeStdin:
    def __init__(self, fail_on_write: BaseException | None = None,
                 fail_on_flush: BaseException | None = None,
                 close_error: BaseException | None = None):
        self.data = bytearray()
        self.fail_on_write = fail_on_write
        self.fail_on_flush = fail_on_flush
        self.close_error = close_error
        self.closed = False

    def write(self, data: bytes) -> int:
        if self.fail_on_write is not None:
            raise self.fail_on_write
        self.data.extend(data)
        return len(data)

    def flush(self) -> None:
        if self.fail_on_flush is not None:
            raise self.fail_on_flush

    def close(self) -> None:
        self.closed = True
        if self.close_error is not None:
            raise self.close_error


class FakeProcess:
    def __init__(
        self,
        stdout_data: bytes | None = b"",
        stderr_data: bytes | None = b"",
        stdin=_DEFAULT_STDIN,
        wait_effects: list[object] | None = None,
    ):
        self.stdout = None if stdout_data is None else pipe_stream(stdout_data)
        self.stderr = None if stderr_data is None else pipe_stream(stderr_data)
        self.stdin = FakeStdin() if stdin is _DEFAULT_STDIN else stdin
        self.wait_effects = list(wait_effects) if wait_effects is not None else [0]
        self.wait_calls: list[float | None] = []
        self.killed = False

    def wait(self, timeout=None):
        self.wait_calls.append(timeout)
        if not self.wait_effects:
            return 0
        effect = self.wait_effects.pop(0)
        if isinstance(effect, BaseException):
            raise effect
        return effect

    def kill(self) -> None:
        self.killed = True

    def close_pipes(self) -> None:
        for stream in (self.stdout, self.stderr):
            if stream is not None:
                with contextlib.suppress(Exception):
                    stream.close()


class WalSegmentEdgeCasesTest(unittest.TestCase):
    def test_wal_segment_number_divides_by_the_segment_size(self) -> None:
        self.assertEqual(online_backup.wal_segment_number(0), 0)
        self.assertEqual(online_backup.wal_segment_number(online_backup.WAL_SEGMENT_SIZE - 1), 0)
        self.assertEqual(online_backup.wal_segment_number(online_backup.WAL_SEGMENT_SIZE), 1)
        self.assertEqual(online_backup.wal_segment_number(2 * online_backup.WAL_SEGMENT_SIZE + 7), 2)

    def test_wal_segment_name_formats_timeline_logid_and_segment_fields(self) -> None:
        self.assertEqual(online_backup.WAL_SEGMENTS_PER_LOGID, 256)
        self.assertEqual(online_backup.wal_segment_name(0, 0x1A), "0000001A0000000000000000")
        self.assertEqual(
            online_backup.wal_segment_name(2 * online_backup.WAL_SEGMENTS_PER_LOGID + 3, 5),
            "000000050000000200000003",
        )

    def test_parse_lsn_accepts_uppercase_and_multi_digit_high_words(self) -> None:
        self.assertEqual(online_backup.parse_lsn("1A/0000BEEF"), (0x1A << 32) + 0xBEEF)
        self.assertEqual(online_backup.parse_lsn("0/0"), 0)

    def test_backup_label_start_rejects_missing_location_or_timeline(self) -> None:
        label = make_backup_label()
        missing_location = label.replace("START WAL LOCATION:", "WAL LOCATION:")
        missing_timeline = label.replace("START TIMELINE:", "TIMELINE:")
        for broken in (missing_location, missing_timeline, "not a backup label"):
            with self.subTest(label=broken):
                with self.assertRaisesRegex(RuntimeError, "unrecognized backup_label"):
                    online_backup.backup_label_start(broken)

    def test_backup_label_start_extracts_lsn_file_and_decimal_timeline(self) -> None:
        label = make_backup_label(
            start="A/00000028",
            start_file="0000000C0000000A00000000",
            timeline=12,
        )
        self.assertEqual(
            online_backup.backup_label_start(label),
            ("A/00000028", "0000000C0000000A00000000", 12),
        )

    def test_backup_label_start_rejects_lowercase_file_hex(self) -> None:
        label = make_backup_label(start_file="00000001000000000000000a")
        with self.assertRaisesRegex(RuntimeError, "unrecognized backup_label"):
            online_backup.backup_label_start(label)

    def test_wal_segment_names_rejects_stop_before_start(self) -> None:
        label = make_backup_label()
        for stop_lsn in ("0/05000000", "0/04000000", "0/00000000"):
            with self.subTest(stop_lsn=stop_lsn):
                with self.assertRaisesRegex(RuntimeError, "precedes its start LSN"):
                    online_backup.wal_segment_names(label, stop_lsn)

    def test_wal_segment_names_allows_stop_lsn_equal_to_start_within_segment(self) -> None:
        label = make_backup_label()
        self.assertEqual(
            online_backup.wal_segment_names(label, "0/05000028"),
            ["000000010000000000000005"],
        )

    def test_wal_segment_names_crosses_logid_boundary(self) -> None:
        label = make_backup_label(
            start="0/FF000028",
            start_file="0000000100000000000000FF",
        )
        self.assertEqual(
            online_backup.wal_segment_names(label, "1/00000028"),
            ["0000000100000000000000FF", "000000010000000100000000"],
        )

    def test_wal_segment_names_uses_timeline_from_label(self) -> None:
        label = make_backup_label(
            start="0/05000028",
            start_file="000000030000000000000005",
            timeline=3,
        )
        self.assertEqual(
            online_backup.wal_segment_names(label, "0/05002B98"),
            ["000000030000000000000005"],
        )

    def test_wal_segment_names_accepts_512_segments_at_the_limit(self) -> None:
        label = make_backup_label()
        stop_lsn = f"0/{517 * online_backup.WAL_SEGMENT_SIZE:X}"
        names = online_backup.wal_segment_names(label, stop_lsn)
        self.assertEqual(len(names), 512)
        self.assertEqual(names[0], "000000010000000000000005")
        self.assertEqual(names[-1], "000000010000000200000004")

    def test_wal_segment_names_rejects_more_than_512_segments(self) -> None:
        label = make_backup_label()
        stop_lsn = f"0/{518 * online_backup.WAL_SEGMENT_SIZE:X}"
        with self.assertRaisesRegex(RuntimeError, "unreasonable 513 WAL segments"):
            online_backup.wal_segment_names(label, stop_lsn)

    def test_wal_segment_names_rejects_timeline_mismatch_in_start_file(self) -> None:
        label = make_backup_label(
            start_file="000000010000000000000005",
            timeline=2,
        )
        with self.assertRaisesRegex(RuntimeError, "start file"):
            online_backup.wal_segment_names(label, "0/05002B98")

    def test_copy_unescape_handles_every_postgres_copy_escape(self) -> None:
        self.assertEqual(
            online_backup.copy_unescape(r"\b\f\n\r\t\v\\"),
            "\b\f\n\r\t\v\\",
        )

    def test_copy_unescape_drops_unknown_trailing_and_doubled_backslashes(self) -> None:
        self.assertEqual(online_backup.copy_unescape(r"\x\0\q"), "x0q")
        self.assertEqual(online_backup.copy_unescape("abc\\"), "abc")
        self.assertEqual(online_backup.copy_unescape("\\"), "")
        self.assertEqual(online_backup.copy_unescape("a\\n\\"), "a\n")
        self.assertEqual(online_backup.copy_unescape("\\\\n"), "\\n")
        self.assertEqual(online_backup.copy_unescape(""), "")
        self.assertEqual(online_backup.copy_unescape("plain text"), "plain text")


class PsqlSessionEdgeCasesTest(unittest.TestCase):
    def start_session(self, process: FakeProcess):
        with mock.patch.object(online_backup.subprocess, "Popen", return_value=process) as popen:
            session = online_backup.PsqlSession("db-container")
        self.addCleanup(process.close_pipes)
        self.addCleanup(session.close)
        return session, popen

    def test_constructor_spawns_docker_psql_with_pipes(self) -> None:
        process = FakeProcess()
        session, popen = self.start_session(process)
        popen.assert_called_once_with(
            [
                "docker", "exec", "-i", "db-container", "sh", "-c",
                'PGPASSWORD="$POSTGRES_PASSWORD" exec psql -h 127.0.0.1 -U "$POSTGRES_USER" -d "$POSTGRES_DB" -qAt -v ON_ERROR_STOP=1',
            ],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            bufsize=0,
        )
        self.assertEqual(session.serial, 0)
        self.assertEqual(session.pending, b"")
        self.assertEqual(session.stderr_parts, [])

    def test_query_uses_incrementing_sentinels_and_pending_lines(self) -> None:
        process = FakeProcess(
            stdout_data=(
                b"alpha\nbeta\n__online_backup_done_1__\n"
                b"__online_backup_done_2__\n"
            )
        )
        session, _ = self.start_session(process)
        self.assertEqual(session.query("SELECT 1;"), ["alpha", "beta"])
        self.assertEqual(session.query("SELECT 2"), [])
        self.assertEqual(
            bytes(process.stdin.data),
            (
                b"SELECT 1;\nSELECT '__online_backup_done_1__';\n"
                b"SELECT 2\nSELECT '__online_backup_done_2__';\n"
            ),
        )
        self.assertEqual(session.serial, 2)

    def test_query_strips_one_trailing_blank_line_and_handles_empty_results(self) -> None:
        first = FakeProcess(stdout_data=b"only\n\n__online_backup_done_1__\n")
        session, _ = self.start_session(first)
        self.assertEqual(session.query("SELECT 1;"), ["only"])
        session.close()

        second = FakeProcess(stdout_data=b"__online_backup_done_1__\n")
        session, _ = self.start_session(second)
        self.assertEqual(session.query("SELECT 1;"), [])
        session.close()

    def test_query_handles_crlf_and_replacement_decoding(self) -> None:
        process = FakeProcess(stdout_data=b"row\r\n\xff\n__online_backup_done_1__\r\n")
        session, _ = self.start_session(process)
        self.assertEqual(session.query("SELECT 1;"), ["row", "\ufffd"])

    def test_query_timeout_reports_arrangement_and_truncated_statement(self) -> None:
        process = FakeProcess(stdout_data=b"partial\n", stderr_data=b"fatal detail")
        session, _ = self.start_session(process)
        session.stderr_thread.join(timeout=1)
        statement = "X" * 100
        with self.assertRaises(RuntimeError) as raised:
            session.query(statement, timeout=1)
        message = str(raised.exception)
        self.assertIn("did not complete " + repr(statement[:80]), message)
        self.assertNotIn("X" * 81, message)
        self.assertIn("partial", message)
        self.assertIn("fatal detail", message)

    def test_query_timeout_waits_for_open_stdout_pipe(self) -> None:
        read_fd, write_fd = os.pipe()
        reader = os.fdopen(read_fd, "rb", buffering=0)
        process = FakeProcess()
        process.stdout.close()
        process.stdout = reader
        self.addCleanup(reader.close)
        self.addCleanup(lambda: os.close(write_fd))
        session, _ = self.start_session(process)
        with self.assertRaisesRegex(RuntimeError, "did not complete"):
            session.query("SELECT slow;", timeout=0.05)

    def test_query_rejects_closed_connection_and_write_failures(self) -> None:
        process = FakeProcess(stdin=None, stdout_data=None, stderr_data=None)
        session, _ = self.start_session(process)
        with self.assertRaisesRegex(RuntimeError, "backup SQL connection is closed"):
            session.query("SELECT 1;")
        session.close()

        for stdin in (
            FakeStdin(fail_on_write=BrokenPipeError()),
            FakeStdin(fail_on_write=ValueError()),
            FakeStdin(fail_on_flush=BrokenPipeError()),
            FakeStdin(fail_on_flush=ValueError()),
        ):
            with self.subTest(stdin=stdin):
                broken = FakeProcess(stdin=stdin)
                session, _ = self.start_session(broken)
                with self.assertRaisesRegex(RuntimeError, "closed before the command completed"):
                    session.query("SELECT 1;")
                session.close()

    def test_readline_returns_none_on_eof_incomplete_line_and_missing_stdout(self) -> None:
        process = FakeProcess(stdout_data=b"no-newline")
        session, _ = self.start_session(process)
        self.assertIsNone(session._readline(0.5))
        session.close()

        missing = FakeProcess(stdout_data=None, stderr_data=None)
        session, _ = self.start_session(missing)
        self.assertIsNone(session._readline(0.5))
        session.close()

    def test_stderr_drain_collects_large_output_across_reads(self) -> None:
        payload = b"e" * 10000
        process = FakeProcess(stderr_data=payload)
        session, _ = self.start_session(process)
        session.stderr_thread.join(timeout=2)
        self.assertEqual(b"".join(session.stderr_parts), payload)
        self.assertFalse(session.stderr_thread.is_alive())

    def test_close_kills_a_process_that_does_not_exit(self) -> None:
        process = FakeProcess(
            wait_effects=[subprocess.TimeoutExpired("psql", 5), 0],
        )
        session, _ = self.start_session(process)
        session.close()
        self.assertTrue(process.killed)
        self.assertEqual(process.wait_calls, [5, None])
        self.assertTrue(process.stdin.closed)

    def test_close_suppresses_stdin_close_errors(self) -> None:
        for error in (BrokenPipeError(), ValueError()):
            with self.subTest(error=type(error).__name__):
                stdin = FakeStdin(close_error=error)
                process = FakeProcess(stdin=stdin)
                session, _ = self.start_session(process)
                session.close()
                self.assertTrue(stdin.closed)
                self.assertFalse(process.killed)

    def test_context_manager_closes_and_propagates_exceptions(self) -> None:
        process = FakeProcess()
        with mock.patch.object(online_backup.subprocess, "Popen", return_value=process):
            with online_backup.PsqlSession("db-container") as entered:
                self.assertEqual(entered.serial, 0)
        self.addCleanup(process.close_pipes)
        self.assertTrue(process.stdin.closed)
        self.assertEqual(process.wait_calls, [5])

        second = FakeProcess()
        with mock.patch.object(online_backup.subprocess, "Popen", return_value=second):
            with self.assertRaisesRegex(KeyError, "boom"):
                with online_backup.PsqlSession("db-container"):
                    raise KeyError("boom")
        self.addCleanup(second.close_pipes)
        self.assertTrue(second.stdin.closed)
        self.assertEqual(second.wait_calls, [5])


class CopyHelperEdgeCasesTest(unittest.TestCase):
    def test_logged_copy_appends_header_and_captures_combined_output(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            log = root / "copy.log"
            log.write_text("earlier\n", encoding="utf-8")
            calls = []

            def fake_run(args, **kwargs):
                calls.append((args, kwargs))
                kwargs["stdout"].write("command output\n")
                return subprocess.CompletedProcess(args, 0)

            env = {"PATH": "/bin"}
            with mock.patch.object(online_backup.subprocess, "run", side_effect=fake_run):
                online_backup.logged_copy(["echo", "hi"], log, root, "copy label", env=env)
            self.assertEqual(
                log.read_text(encoding="utf-8"),
                "earlier\n\n--- copy label ---\ncommand output\n",
            )
            self.assertEqual(len(calls), 1)
            args, kwargs = calls[0]
            self.assertEqual(args, ["echo", "hi"])
            self.assertIs(kwargs["stdout"], kwargs["stderr"])
            self.assertTrue(kwargs["stdout"].closed)
            self.assertEqual(kwargs["cwd"], root)
            self.assertEqual(kwargs["env"], env)
            self.assertTrue(kwargs["text"])

    def test_logged_copy_failure_names_label_and_log(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            log = root / "copy.log"
            fake = SimpleNamespace(returncode=2)
            with mock.patch.object(online_backup.subprocess, "run", return_value=fake) as run:
                with self.assertRaisesRegex(RuntimeError, f"control copy failed; see {log}"):
                    online_backup.logged_copy(["false"], log, root, "control copy")
            self.assertEqual(log.read_text(encoding="utf-8"), "\n--- control copy ---\n")
            self.assertIsNone(run.call_args.kwargs["env"])

    def test_write_target_file_runs_docker_with_expected_script_and_input(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            log = root / "copy.log"
            completed = subprocess.CompletedProcess(["docker"], 0, stdout="", stderr="")
            with mock.patch.object(online_backup.subprocess, "run", return_value=completed) as run:
                online_backup.write_target_file(
                    "image:1", "target-volume", "backup_label", "LABEL BODY", log, root
                )
            self.assertFalse(log.exists())
            run.assert_called_once_with(
                [
                    "docker", "run", "--rm", "-i", "--network", "none", "--entrypoint", "sh",
                    "--volume", "target-volume:/target", "image:1", "-c",
                    (
                        "set -eu\n"
                        "cat > /target/backup_label\n"
                        "chown postgres:postgres /target/backup_label\n"
                        "chmod 600 /target/backup_label\n"
                    ),
                ],
                cwd=root,
                input="LABEL BODY",
                text=True,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
            )

    def test_write_target_file_failure_appends_stdout_and_stderr_to_log(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            log = root / "copy.log"
            log.write_text("earlier\n", encoding="utf-8")
            failed = SimpleNamespace(returncode=1, stdout="out line\n", stderr="err line\n")
            with mock.patch.object(online_backup.subprocess, "run", return_value=failed):
                with self.assertRaisesRegex(RuntimeError, "writing tablespace_map .* failed"):
                    online_backup.write_target_file(
                        "image:1", "target-volume", "tablespace_map", "BODY", log, root
                    )
            self.assertEqual(
                log.read_text(encoding="utf-8"),
                "earlier\n\n--- write tablespace_map ---\nout line\nerr line\n",
            )


class CloneDatabaseTreeEdgeCasesTest(unittest.TestCase):
    def test_clone_records_metrics_pid_tablespace_and_writes_after_session_close(self) -> None:
        label = make_backup_label()
        queries: list[tuple[str, float]] = []
        copies: list[tuple[str, list[str]]] = []
        writes: list[tuple[str, str]] = []
        lifecycle: list[str] = []

        class Session:
            def __enter__(self):
                lifecycle.append("enter")
                return self

            def __exit__(self, exc_type, exc, traceback):
                lifecycle.append("exit")

            def query(self, statement, timeout=30):
                queries.append((statement, timeout))
                if statement.startswith("COPY"):
                    escaped = label.replace("\n", "\\n")
                    return ["0/05002B98\t" + escaped + "\ttablespace\\nline2"]
                return []

        def copy(args, log, cwd, copy_label, env=None):
            copies.append((copy_label, args))

        def write(image, volume, name, contents, log, cwd):
            lifecycle.append("write:" + name)
            writes.append((name, contents))

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            log = root / "log"
            log.write_text("stale\n", encoding="utf-8")
            with mock.patch.object(online_backup, "PsqlSession", return_value=Session()), \
                    mock.patch.object(online_backup, "logged_copy", side_effect=copy), \
                    mock.patch.object(online_backup, "write_target_file", side_effect=write), \
                    mock.patch.object(online_backup.os, "getpid", return_value=4242), \
                    mock.patch.object(
                        online_backup.time,
                        "monotonic",
                        side_effect=[100.0, 110.0, 112.5, 120.0, 124.25, 130.0],
                    ):
                result = online_backup.clone_database_tree(
                    "db-container", "source-volume", "image", "target-volume", log, root
                )
            self.assertEqual(log.read_text(encoding="utf-8"), "")

        self.assertEqual(
            queries,
            [
                (
                    "SELECT * FROM pg_create_physical_replication_slot('standing_clone_4242', true, true);",
                    30,
                ),
                ("SELECT pg_backup_start('standing-rehearsal-clone', true);", 30),
                (
                    "COPY (SELECT lsn, labelfile, spcmapfile FROM pg_backup_stop(false)) TO STDOUT;",
                    30,
                ),
            ],
        )
        self.assertEqual(
            [copy_label for copy_label, _ in copies],
            ["parallel data-file copy", "control-file copy", "WAL segment copy"],
        )
        wal_args = copies[2][1]
        self.assertIn("--env", wal_args)
        self.assertIn("WAL_NAMES=000000010000000000000005", wal_args)
        self.assertEqual(
            writes,
            [("backup_label", label), ("tablespace_map", "tablespace\nline2")],
        )
        self.assertEqual(
            lifecycle,
            ["enter", "exit", "write:backup_label", "write:tablespace_map"],
        )
        self.assertEqual(
            result,
            {
                "data_copy_seconds": 2.5,
                "wal_copy_seconds": 4.25,
                "elapsed_seconds": 30.0,
                "stop_lsn": "0/05002B98",
                "wal_segments": 1,
                "slot_name": "standing_clone_4242",
            },
        )

    def test_clone_pads_short_stop_rows_and_skips_blank_tablespace_map(self) -> None:
        label = make_backup_label()
        escaped = label.replace("\n", "\\n")
        for row in ("0/05002B98\t" + escaped, "0/05002B98\t" + escaped + "\t"):
            with self.subTest(row=row), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                writes: list[tuple[str, str]] = []

                class Session:
                    def __init__(self, stop_row):
                        self.stop_row = stop_row

                    def __enter__(self):
                        return self

                    def __exit__(self, exc_type, exc, traceback):
                        pass

                    def query(self, statement, timeout=30):
                        if statement.startswith("COPY"):
                            return [self.stop_row]
                        return []

                def write(image, volume, name, contents, log, cwd, _writes=writes):
                    _writes.append((name, contents))

                with mock.patch.object(online_backup, "PsqlSession", return_value=Session(row)), \
                        mock.patch.object(online_backup, "logged_copy"), \
                        mock.patch.object(online_backup, "write_target_file", side_effect=write):
                    result = online_backup.clone_database_tree(
                        "db", "src", "image", "tgt", root / "log", root
                    )
                self.assertEqual(writes, [("backup_label", label)])
                self.assertEqual(result["stop_lsn"], "0/05002B98")
                self.assertEqual(result["wal_segments"], 1)

    def test_clone_rejects_wrong_stop_row_counts_and_removes_containers(self) -> None:
        for rows in ([], ["one", "two"]):
            with self.subTest(count=len(rows)), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                commands: list[tuple[list[str], dict[str, object]]] = []
                queries: list[str] = []

                class Session:
                    def __init__(self, stop_rows, query_log):
                        self.stop_rows = stop_rows
                        self.query_log = query_log

                    def __enter__(self):
                        return self

                    def __exit__(self, exc_type, exc, traceback):
                        pass

                    def query(self, statement, timeout=30):
                        self.query_log.append(statement)
                        if statement.startswith("COPY"):
                            return self.stop_rows
                        return []

                def fake_run(command, _commands=commands, **kwargs):
                    _commands.append((command, kwargs))
                    return subprocess.CompletedProcess(command, 0)

                with mock.patch.object(
                    online_backup, "PsqlSession", return_value=Session(rows, queries)
                ), \
                        mock.patch.object(online_backup, "logged_copy"), \
                        mock.patch.object(online_backup, "write_target_file") as write, \
                        mock.patch.object(online_backup.subprocess, "run", side_effect=fake_run):
                    with self.assertRaisesRegex(
                        RuntimeError, f"pg_backup_stop returned {len(rows)} rows"
                    ):
                        online_backup.clone_database_tree(
                            "db", "src", "image", "tgt", root / "log", root
                        )
                self.assertNotIn("SELECT pg_backup_stop(false);", queries)
                write.assert_not_called()
                self.assertEqual(
                    [command for command, _ in commands],
                    [
                        ["docker", "rm", "--force", "tgt-data-copy"],
                        ["docker", "rm", "--force", "tgt-control-copy"],
                        ["docker", "rm", "--force", "tgt-wal-copy"],
                    ],
                )
                self.assertTrue(
                    all(kwargs == {"capture_output": True} for _, kwargs in commands)
                )

    def test_clone_rejects_malformed_stop_row_and_cleans_up_without_backup_stop(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            queries: list[str] = []
            commands: list[list[str]] = []

            class Session:
                def __enter__(self):
                    return self

                def __exit__(self, exc_type, exc, traceback):
                    pass

                def query(self, statement, timeout=30):
                    queries.append(statement)
                    if statement.startswith("COPY"):
                        return ["only-lsn-field"]
                    return []

            def fake_run(command, **kwargs):
                commands.append(command)
                return subprocess.CompletedProcess(command, 0)

            with mock.patch.object(online_backup, "PsqlSession", return_value=Session()), \
                    mock.patch.object(online_backup, "logged_copy"), \
                    mock.patch.object(online_backup, "write_target_file"), \
                    mock.patch.object(online_backup.subprocess, "run", side_effect=fake_run):
                with self.assertRaisesRegex(RuntimeError, "unrecognized backup_label"):
                    online_backup.clone_database_tree(
                        "db", "src", "image", "tgt", root / "log", root
                    )
            self.assertNotIn("SELECT pg_backup_stop(false);", queries)
            self.assertEqual(len(commands), 3)

    def test_clone_failure_before_backup_start_cleans_up_and_truncates_log(self) -> None:
        for fail_stage in ("slot", "start"):
            with self.subTest(stage=fail_stage), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                log = root / "log"
                log.write_text("stale\n", encoding="utf-8")
                queries: list[tuple[str, float]] = []
                commands: list[list[str]] = []

                class Session:
                    def __init__(self, stage, query_log):
                        self.stage = stage
                        self.query_log = query_log

                    def __enter__(self):
                        return self

                    def __exit__(self, exc_type, exc, traceback):
                        pass

                    def query(self, statement, timeout=30):
                        self.query_log.append((statement, timeout))
                        if self.stage == "slot" and statement.startswith("SELECT * FROM pg_create"):
                            raise RuntimeError("slot unavailable")
                        if self.stage == "start" and statement.startswith("SELECT pg_backup_start"):
                            raise RuntimeError("backup start unavailable")
                        return []

                def fake_run(command, _commands=commands, **kwargs):
                    _commands.append(command)
                    return subprocess.CompletedProcess(command, 0)

                with mock.patch.object(
                    online_backup, "PsqlSession", return_value=Session(fail_stage, queries)
                ), \
                        mock.patch.object(online_backup, "logged_copy") as copy, \
                        mock.patch.object(online_backup, "write_target_file") as write, \
                        mock.patch.object(online_backup.subprocess, "run", side_effect=fake_run):
                    with self.assertRaisesRegex(
                        RuntimeError,
                        "slot unavailable" if fail_stage == "slot" else "backup start unavailable",
                    ):
                        online_backup.clone_database_tree(
                            "db", "src", "image", "tgt", log, root
                        )
                self.assertEqual(log.read_text(encoding="utf-8"), "")
                copy.assert_not_called()
                write.assert_not_called()
                self.assertEqual(len(commands), 3)
                self.assertTrue(
                    all(query[0] != "SELECT pg_backup_stop(false);" for query in queries)
                )

    def test_clone_data_copy_failure_stops_backup_with_timeout_and_removes_containers(self) -> None:
        queries: list[tuple[str, float]] = []
        commands: list[list[str]] = []

        class Session:
            def __enter__(self):
                return self

            def __exit__(self, exc_type, exc, traceback):
                pass

            def query(self, statement, timeout=30):
                queries.append((statement, timeout))
                return []

        def fake_run(command, **kwargs):
            commands.append(command)
            return subprocess.CompletedProcess(command, 0)

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            with mock.patch.object(online_backup, "PsqlSession", return_value=Session()), \
                    mock.patch.object(
                        online_backup, "logged_copy", side_effect=RuntimeError("copy aborted")
                    ), \
                    mock.patch.object(online_backup, "write_target_file") as write, \
                    mock.patch.object(online_backup.subprocess, "run", side_effect=fake_run):
                with self.assertRaisesRegex(RuntimeError, "copy aborted"):
                    online_backup.clone_database_tree(
                        "db", "src", "image", "tgt", root / "log", root
                    )
        write.assert_not_called()
        self.assertEqual(
            commands,
            [
                ["docker", "rm", "--force", "tgt-data-copy"],
                ["docker", "rm", "--force", "tgt-control-copy"],
                ["docker", "rm", "--force", "tgt-wal-copy"],
            ],
        )
        self.assertEqual(
            queries[-1],
            ("SELECT pg_backup_stop(false);", 10),
        )

    def test_clone_failure_after_backup_stop_cleans_up_without_stopping_backup_again(self) -> None:
        label = make_backup_label()
        row = "0/05002B98\t" + label.replace("\n", "\\n") + "\t"
        for fail_label in ("control-file copy", "WAL segment copy"):
            with self.subTest(fail_label=fail_label), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                queries: list[str] = []
                copy_labels: list[str] = []
                commands: list[list[str]] = []

                class Session:
                    def __init__(self, query_log):
                        self.query_log = query_log

                    def __enter__(self):
                        return self

                    def __exit__(self, exc_type, exc, traceback):
                        pass

                    def query(self, statement, timeout=30):
                        self.query_log.append(statement)
                        if statement.startswith("COPY"):
                            return [row]
                        return []

                def copy(args, log, cwd, current_label, env=None,
                         _labels=copy_labels, _fail=fail_label):
                    _labels.append(current_label)
                    if current_label == _fail:
                        raise RuntimeError(current_label + " boom")

                def fake_run(command, _commands=commands, **kwargs):
                    _commands.append(command)
                    return subprocess.CompletedProcess(command, 0)

                with mock.patch.object(
                    online_backup, "PsqlSession", return_value=Session(queries)
                ), \
                        mock.patch.object(online_backup, "logged_copy", side_effect=copy), \
                        mock.patch.object(online_backup, "write_target_file") as write, \
                        mock.patch.object(online_backup.subprocess, "run", side_effect=fake_run):
                    with self.assertRaisesRegex(RuntimeError, fail_label + " boom"):
                        online_backup.clone_database_tree(
                            "db", "src", "image", "tgt", root / "log", root
                        )
                write.assert_not_called()
                self.assertEqual(copy_labels[-1], fail_label)
                self.assertNotIn("SELECT pg_backup_stop(false);", queries)
                self.assertEqual(len(commands), 3)

    def test_clone_stop_failure_suppresses_failing_cleanup_stop(self) -> None:
        queries: list[tuple[str, float]] = []
        commands: list[list[str]] = []

        class Session:
            def __enter__(self):
                return self

            def __exit__(self, exc_type, exc, traceback):
                pass

            def query(self, statement, timeout=30):
                queries.append((statement, timeout))
                if statement.startswith("COPY"):
                    raise RuntimeError("stop boom")
                if statement == "SELECT pg_backup_stop(false);":
                    raise RuntimeError("cleanup stop failed")
                return []

        def fake_run(command, **kwargs):
            commands.append(command)
            return subprocess.CompletedProcess(command, 0)

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            with mock.patch.object(online_backup, "PsqlSession", return_value=Session()), \
                    mock.patch.object(online_backup, "logged_copy"), \
                    mock.patch.object(online_backup, "write_target_file") as write, \
                    mock.patch.object(online_backup.subprocess, "run", side_effect=fake_run):
                with self.assertRaisesRegex(RuntimeError, "stop boom"):
                    online_backup.clone_database_tree(
                        "db", "src", "image", "tgt", root / "log", root
                    )
        write.assert_not_called()
        self.assertEqual(len(commands), 3)
        self.assertIn(("SELECT pg_backup_stop(false);", 10), queries)

    def test_clone_cleans_up_after_base_exception(self) -> None:
        queries: list[tuple[str, float]] = []
        commands: list[list[str]] = []

        class Session:
            def __enter__(self):
                return self

            def __exit__(self, exc_type, exc, traceback):
                pass

            def query(self, statement, timeout=30):
                queries.append((statement, timeout))
                return []

        def fake_run(command, **kwargs):
            commands.append(command)
            return subprocess.CompletedProcess(command, 0)

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            with mock.patch.object(online_backup, "PsqlSession", return_value=Session()), \
                    mock.patch.object(
                        online_backup, "logged_copy", side_effect=KeyboardInterrupt("cancelled")
                    ), \
                    mock.patch.object(online_backup, "write_target_file") as write, \
                    mock.patch.object(online_backup.subprocess, "run", side_effect=fake_run):
                with self.assertRaisesRegex(KeyboardInterrupt, "cancelled"):
                    online_backup.clone_database_tree(
                        "db", "src", "image", "tgt", root / "log", root
                    )
        write.assert_not_called()
        self.assertEqual(len(commands), 3)
        self.assertEqual(queries[-1], ("SELECT pg_backup_stop(false);", 10))


class PreflightEdgeCasesTest(unittest.TestCase):
    ROLES = ("database", "files", "cache", "caddy", "deepwell", "framerail", "wws")
    VALID_DIGEST = "sha256:" + "0123456789abcdef" * 4

    def write_portable_inputs(self, root: Path, home: Path, *, config: str | None = None,
                              env_text: str | None = None) -> None:
        (root / "install" / "prod" / "deepwell").mkdir(parents=True, exist_ok=True)
        if config is None:
            config = "[ftml]\nrender-timeout-ms = 2000\n"
        (root / "install" / "prod" / "deepwell" / "config.toml").write_text(
            config, encoding="utf-8"
        )
        home.mkdir(parents=True, exist_ok=True)
        if env_text is None:
            env_text = "".join(
                f"STANDING_{role.upper()}_IMAGE={self.VALID_DIGEST}\n" for role in self.ROLES
            )
        (home / ".env").write_text(env_text, encoding="utf-8")

    def test_source_build_inputs_clean_reports_files_and_bookkeeping_input(self) -> None:
        entries = [prefix + "untracked.txt" for prefix in preflight.BUILD_INPUT_PREFIXES]
        entries.extend(preflight.BUILD_INPUT_FILES)
        fake_out = SimpleNamespace(stdout="\n".join(entries) + "\n")
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            with mock.patch.object(preflight.subprocess, "run", return_value=fake_out) as run:
                with self.assertRaises(RuntimeError) as raised:
                    preflight.check_source_build_inputs_clean(root)
            run.assert_called_once_with(
                ["git", "-C", str(root), "ls-files", "--others", "--exclude-standard"],
                check=True,
                capture_output=True,
                text=True,
            )
        self.assertEqual(
            str(raised.exception),
            "promotion candidate build inputs contain untracked files: " + ", ".join(entries),
        )

    def test_source_build_inputs_clean_ignores_similar_and_empty_paths(self) -> None:
        entries = [
            "",
            "deepwell",
            "deepwell-notes/a.rs",
            "rust-toolchain.toml.bak",
            "docs/rust-toolchain.toml",
            "framerailx/a",
            "assetsx/a",
            "install/prod-extra/x",
            "install/local/silo-olding/x",
        ]
        fake_out = SimpleNamespace(stdout="\n".join(entries) + "\n")
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            with mock.patch.object(preflight.subprocess, "run", return_value=fake_out):
                preflight.check_source_build_inputs_clean(root)

    def test_source_build_inputs_clean_propagates_git_failure(self) -> None:
        failure = subprocess.CalledProcessError(128, ["git", "ls-files"])
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            with mock.patch.object(preflight.subprocess, "run", side_effect=failure):
                with self.assertRaises(subprocess.CalledProcessError):
                    preflight.check_source_build_inputs_clean(root)

    def test_standing_containers_ready_reports_missing_and_stopped_in_order(self) -> None:
        containers = ("alpha", "beta", "gamma", "delta")
        rows = [
            {"name": "alpha", "running": True, "paused": False},
            {"name": "beta", "running": False, "paused": False},
            {"name": "gamma", "running": True, "paused": False},
        ]
        seen: list[tuple[str, ...]] = []
        exec_fn = mock.Mock(return_value=0)

        def inspect(names):
            seen.append(tuple(names))
            return rows

        with self.assertRaises(RuntimeError) as raised:
            preflight.check_standing_containers_ready(
                containers, inspect_fn=inspect, exec_fn=exec_fn
            )
        self.assertEqual(seen, [containers])
        self.assertEqual(
            str(raised.exception),
            "Standing containers are not running and unpaused: beta, delta",
        )
        exec_fn.assert_not_called()

    def test_standing_containers_ready_ignores_extra_rows_and_checks_caddy_tmp(self) -> None:
        rows = [
            {"name": "only", "running": True, "paused": False},
            {"name": "extra", "running": False, "paused": True},
        ]
        exec_fn = mock.Mock(return_value=0)
        self.assertEqual(
            preflight.check_standing_containers_ready(
                ("only",), inspect_fn=lambda _: rows, exec_fn=exec_fn
            ),
            1,
        )
        exec_fn.assert_called_once_with("wikijump-standing-caddy-1", "test", "-w", "/tmp")

    def test_standing_containers_ready_defaults_parse_docker_inspect_and_exec(self) -> None:
        rows = "".join(
            f"/{name}\ttrue\tfalse\n" for name in preflight.STANDING_CONTAINERS
        )
        inspect_result = SimpleNamespace(stdout=rows)
        exec_result = SimpleNamespace(returncode=0)
        with mock.patch.object(
            preflight.subprocess, "run", side_effect=[inspect_result, exec_result]
        ) as run:
            result = preflight.check_standing_containers_ready()
        self.assertEqual(result, len(preflight.STANDING_CONTAINERS))
        self.assertEqual(run.call_count, 2)
        self.assertEqual(
            run.call_args_list[0].args[0],
            [
                "docker", "inspect", "--format",
                "{{.Name}}\t{{.State.Running}}\t{{.State.Paused}}",
                *preflight.STANDING_CONTAINERS,
            ],
        )
        self.assertEqual(
            run.call_args_list[0].kwargs,
            {"check": True, "capture_output": True, "text": True},
        )
        self.assertEqual(
            run.call_args_list[1].args[0],
            ["docker", "exec", "wikijump-standing-caddy-1", "test", "-w", "/tmp"],
        )
        self.assertEqual(
            run.call_args_list[1].kwargs,
            {"capture_output": True, "text": True},
        )

    def test_standing_containers_ready_default_inspect_stops_before_caddy_exec(self) -> None:
        present = preflight.STANDING_CONTAINERS[:-1]
        stdout = "".join(f"/{name}\ttrue\tfalse\n" for name in present)
        with mock.patch.object(
            preflight.subprocess, "run", return_value=SimpleNamespace(stdout=stdout)
        ) as run:
            with self.assertRaisesRegex(
                RuntimeError, preflight.STANDING_CONTAINERS[-1]
            ):
                preflight.check_standing_containers_ready()
        run.assert_called_once()
        self.assertTrue(run.call_args.kwargs["check"])

    def test_standing_containers_ready_default_exec_failure_raises(self) -> None:
        rows = "".join(
            f"/{name}\ttrue\tfalse\n" for name in preflight.STANDING_CONTAINERS
        )
        with mock.patch.object(
            preflight.subprocess,
            "run",
            side_effect=[SimpleNamespace(stdout=rows), SimpleNamespace(returncode=3)],
        ) as run:
            with self.assertRaisesRegex(RuntimeError, r"wikijump-standing-caddy-1 /tmp"):
                preflight.check_standing_containers_ready()
        self.assertEqual(run.call_count, 2)
        self.assertNotIn("check", run.call_args_list[1].kwargs)

    def test_physical_rehearsal_required_bytes_adds_four_gib(self) -> None:
        self.assertEqual(preflight.physical_rehearsal_required_bytes(0), 4 * preflight.GIB)
        self.assertEqual(
            preflight.physical_rehearsal_required_bytes(123), 4 * preflight.GIB + 123
        )
        self.assertEqual(
            preflight.physical_rehearsal_required_bytes(10 * preflight.GIB),
            14 * preflight.GIB,
        )

    def test_disk_space_floor_nonpositive_minimum_skips_requirements(self) -> None:
        for min_free_gib in (0, 0.0, -5.0):
            with self.subTest(min_free_gib=min_free_gib):
                path = Path("evidence-volume")
                seen = []

                def disk_usage(p, _seen=seen):
                    _seen.append(p)
                    return SimpleNamespace(free=int(1.25 * preflight.GIB))

                result = preflight.check_disk_space_floor(
                    path,
                    rehearse=True,
                    db_volume_bytes=100 * preflight.GIB,
                    min_free_gib=min_free_gib,
                    database_copy="online-parallel",
                    disk_usage_fn=disk_usage,
                )
                self.assertEqual(seen, [path])
                self.assertEqual(result, {"free_gib": 1.25, "required_gib": 0.0})

    def test_disk_space_floor_pg_basebackup_requires_physical_clone_space(self) -> None:
        path = Path("evidence")
        db = 15 * preflight.GIB
        def du_at(free):
            return lambda _: SimpleNamespace(free=free)
        passing = preflight.check_disk_space_floor(
            path,
            rehearse=True,
            db_volume_bytes=db,
            min_free_gib=10.0,
            database_copy="pg-basebackup",
            disk_usage_fn=du_at(19 * preflight.GIB),
        )
        self.assertEqual(passing, {"free_gib": 19.0, "required_gib": 19.0})
        with self.assertRaises(RuntimeError) as raised:
            preflight.check_disk_space_floor(
                path,
                rehearse=True,
                db_volume_bytes=db,
                min_free_gib=10.0,
                database_copy="pg-basebackup",
                disk_usage_fn=du_at(18 * preflight.GIB),
            )
        self.assertEqual(
            str(raised.exception),
            "insufficient disk space at evidence: 18.00 GiB free < 19.00 GiB required",
        )

    def test_disk_space_floor_non_rehearsal_and_unknown_copy_only_use_floor(self) -> None:
        path = Path("evidence")
        db = 100 * preflight.GIB
        passing = preflight.check_disk_space_floor(
            path,
            rehearse=False,
            db_volume_bytes=db,
            min_free_gib=5.0,
            database_copy="online-parallel",
            disk_usage_fn=lambda _: SimpleNamespace(free=5 * preflight.GIB),
        )
        self.assertEqual(passing, {"free_gib": 5.0, "required_gib": 5.0})
        with self.assertRaisesRegex(RuntimeError, "insufficient disk space"):
            preflight.check_disk_space_floor(
                path,
                rehearse=False,
                db_volume_bytes=db,
                min_free_gib=5.0,
                database_copy="online-parallel",
                disk_usage_fn=lambda _: SimpleNamespace(free=5 * preflight.GIB - 1),
            )
        unknown = preflight.check_disk_space_floor(
            path,
            rehearse=True,
            db_volume_bytes=20 * preflight.GIB,
            min_free_gib=10.0,
            database_copy="some-future-copy",
            disk_usage_fn=lambda _: SimpleNamespace(free=10 * preflight.GIB),
        )
        self.assertEqual(unknown, {"free_gib": 10.0, "required_gib": 10.0})

    def test_disk_space_floor_uses_larger_of_floor_and_clone_requirement(self) -> None:
        path = Path("volume")
        passing = preflight.check_disk_space_floor(
            path,
            rehearse=True,
            db_volume_bytes=preflight.GIB,
            min_free_gib=10.0,
            database_copy="online-parallel",
            disk_usage_fn=lambda _: SimpleNamespace(free=10 * preflight.GIB),
        )
        self.assertEqual(passing, {"free_gib": 10.0, "required_gib": 10.0})
        with self.assertRaises(RuntimeError) as raised:
            preflight.check_disk_space_floor(
                path,
                rehearse=True,
                db_volume_bytes=preflight.GIB,
                min_free_gib=10.0,
                database_copy="online-parallel",
                disk_usage_fn=lambda _: SimpleNamespace(free=9 * preflight.GIB),
            )
        self.assertEqual(
            str(raised.exception),
            "insufficient disk space at volume: 9.00 GiB free < 10.00 GiB required",
        )

    def test_disk_space_floor_handles_fractional_floor_and_boundary(self) -> None:
        path = Path("data")
        db = int(1.5 * preflight.GIB)
        passing = preflight.check_disk_space_floor(
            path,
            rehearse=True,
            db_volume_bytes=db,
            min_free_gib=1.5,
            database_copy="online-parallel",
            disk_usage_fn=lambda _: SimpleNamespace(free=int(5.5 * preflight.GIB)),
        )
        self.assertEqual(passing, {"free_gib": 5.5, "required_gib": 5.5})
        with self.assertRaises(RuntimeError) as raised:
            preflight.check_disk_space_floor(
                path,
                rehearse=True,
                db_volume_bytes=db,
                min_free_gib=1.5,
                database_copy="online-parallel",
                disk_usage_fn=lambda _: SimpleNamespace(free=5 * preflight.GIB),
            )
        self.assertEqual(
            str(raised.exception),
            "insufficient disk space at data: 5.00 GiB free < 5.50 GiB required",
        )

    def test_migrations_consistent_rejects_invalid_sql_filenames(self) -> None:
        names = (
            "init.sql",
            "2026120100000_short.sql",
            "202612010000011_long.sql",
            "20261201000001-dash.sql",
            "20261201000001_.sql",
        )
        for name in names:
            with self.subTest(name=name), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                migrations = root / "deepwell" / "migrations"
                migrations.mkdir(parents=True)
                (migrations / name).write_text("SELECT 1;\n", encoding="utf-8")
                with self.assertRaisesRegex(ValueError, "invalid migration filename"):
                    preflight.check_migrations_consistent(root, [])

    def test_migrations_consistent_ignores_non_sql_files_and_accepts_comment_body(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            migrations = root / "deepwell" / "migrations"
            migrations.mkdir(parents=True)
            (migrations / "20261201000001_init.sql").write_text(
                "-- comment only\n", encoding="utf-8"
            )
            (migrations / "README.md").write_text("notes\n", encoding="utf-8")
            (migrations / "20261201000002_upper.SQL").write_text("SELECT 1;\n", encoding="utf-8")
            (migrations / "20261201000003_backup.sql.bak").write_text(
                "SELECT 1;\n", encoding="utf-8"
            )
            self.assertEqual(preflight.check_migrations_consistent(root, []), 1)

    def test_migrations_consistent_rejects_duplicate_versions_with_both_names(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            migrations = root / "deepwell" / "migrations"
            migrations.mkdir(parents=True)
            (migrations / "20261201000001_a.sql").write_text("SELECT 1;\n", encoding="utf-8")
            (migrations / "20261201000001_b.sql").write_text("SELECT 2;\n", encoding="utf-8")
            with self.assertRaises(ValueError) as raised:
                preflight.check_migrations_consistent(root, [])
        self.assertEqual(
            str(raised.exception),
            "duplicate migration version 20261201000001: "
            "20261201000001_a.sql and 20261201000001_b.sql",
        )

    def test_migrations_consistent_matches_failed_versions_only_for_changed_files(self) -> None:
        version = 20261201000001
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            migrations = root / "deepwell" / "migrations"
            migrations.mkdir(parents=True)
            (migrations / "20261201000001_init.sql").write_text("SELECT 1;\n", encoding="utf-8")
            self.assertEqual(
                preflight.check_migrations_consistent(root, [], failed_versions={version}), 1
            )
            self.assertEqual(
                preflight.check_migrations_consistent(
                    root,
                    ["deepwell/migrations/20261201000001_init.sql"],
                    failed_versions=None,
                ),
                1,
            )
            self.assertEqual(
                preflight.check_migrations_consistent(
                    root,
                    ["deepwell/migrations/20261201000001_init.sql"],
                    failed_versions=set(),
                ),
                1,
            )
            self.assertEqual(
                preflight.check_migrations_consistent(
                    root,
                    [
                        "deepwell/migrations/20261202000002_other.sql",
                        "deepwell/migrations/README.md",
                    ],
                    failed_versions={version},
                ),
                1,
            )
            for changed in (
                "deepwell/migrations/20261201000001_init.sql",
                "20261201000001_init.sql",
            ):
                with self.subTest(changed=changed):
                    with self.assertRaisesRegex(
                        RuntimeError, "failed _sqlx_migrations record on Standing"
                    ):
                        preflight.check_migrations_consistent(
                            root, [changed], failed_versions={version}
                        )

    def test_migrations_consistent_handles_missing_and_empty_directories(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            self.assertEqual(preflight.check_migrations_consistent(root, []), 0)
            (root / "deepwell" / "migrations").mkdir(parents=True)
            self.assertEqual(preflight.check_migrations_consistent(root, []), 0)

    def test_config_and_env_portability_accepts_lowercase_hex_and_env_comments(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory) / "src"
            home = Path(directory) / "home"
            env_text = "# standing images\n\n" + "".join(
                f"STANDING_{role.upper()}_IMAGE={self.VALID_DIGEST}\n" for role in self.ROLES
            )
            self.write_portable_inputs(root, home, env_text=env_text)
            preflight.check_config_and_env_portability(root, home)

    def test_config_and_env_portability_rejects_missing_image_key_for_every_role(self) -> None:
        for missing in self.ROLES:
            with self.subTest(missing=missing), tempfile.TemporaryDirectory() as directory:
                root = Path(directory) / "src"
                home = Path(directory) / "home"
                env_text = "".join(
                    f"STANDING_{role.upper()}_IMAGE={self.VALID_DIGEST}\n"
                    for role in self.ROLES
                    if role != missing
                )
                self.write_portable_inputs(root, home, env_text=env_text)
                key = f"STANDING_{missing.upper()}_IMAGE"
                with self.assertRaises(ValueError) as raised:
                    preflight.check_config_and_env_portability(root, home)
                self.assertEqual(
                    str(raised.exception),
                    f"standing runtime .env has invalid {key}: ''",
                )

    def test_config_and_env_portability_rejects_malformed_digest_formats(self) -> None:
        invalid_values = (
            "",
            "sha256:" + "A" * 64,
            "sha256:" + "a" * 63,
            "sha256:" + "a" * 65,
            "md5:" + "a" * 32,
            " " + self.VALID_DIGEST,
            self.VALID_DIGEST + " ",
        )
        for invalid in invalid_values:
            with self.subTest(value=invalid), tempfile.TemporaryDirectory() as directory:
                root = Path(directory) / "src"
                home = Path(directory) / "home"
                env_text = (
                    f"STANDING_DATABASE_IMAGE={invalid}\n"
                    + "".join(
                        f"STANDING_{role.upper()}_IMAGE={self.VALID_DIGEST}\n"
                        for role in self.ROLES[1:]
                    )
                )
                self.write_portable_inputs(root, home, env_text=env_text)
                with self.assertRaisesRegex(ValueError, "STANDING_DATABASE_IMAGE"):
                    preflight.check_config_and_env_portability(root, home)

    def test_config_and_env_portability_checks_toml_before_reading_env(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory) / "src"
            home = Path(directory) / "home"
            self.write_portable_inputs(root, home, config="[broken\n", env_text="")
            (home / ".env").unlink()
            with self.assertRaises(tomllib.TOMLDecodeError):
                preflight.check_config_and_env_portability(root, home)
            self.write_portable_inputs(root, home, config="[ftml]\nrender-timeout-ms = 1\n")
            (home / ".env").unlink()
            with self.assertRaises(FileNotFoundError):
                preflight.check_config_and_env_portability(root, home)

    def test_config_and_env_portability_propagates_env_parse_errors(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory) / "src"
            home = Path(directory) / "home"
            self.write_portable_inputs(
                root, home, env_text="NOT_AN_ASSIGNMENT\n"
            )
            with self.assertRaisesRegex(ValueError, "invalid or duplicate environment entry"):
                preflight.check_config_and_env_portability(root, home)
            duplicate = (
                f"STANDING_DATABASE_IMAGE={self.VALID_DIGEST}\n"
                f"STANDING_DATABASE_IMAGE={self.VALID_DIGEST}\n"
            )
            (home / ".env").write_text(duplicate, encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "invalid or duplicate environment entry"):
                preflight.check_config_and_env_portability(root, home)

    def test_config_and_env_portability_requires_config_file(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory) / "src"
            home = Path(directory) / "home"
            root.mkdir()
            home.mkdir()
            with self.assertRaises(FileNotFoundError):
                preflight.check_config_and_env_portability(root, home)

    def test_db_preflight_strips_whitespace_and_ignores_blank_failed_lines(self) -> None:
        outputs = [
            SimpleNamespace(stdout=" 12345 \n"),
            SimpleNamespace(stdout="\n  \n 20261201000001 \n\t20261202000002\t\n"),
            SimpleNamespace(stdout=" 900\t/var/lib/postgresql/data\n"),
        ]
        with mock.patch.object(preflight.subprocess, "run", side_effect=outputs):
            result = preflight.query_standing_db_preflight("custom-db")
        self.assertEqual(
            result,
            (12345, 900 * 1024, {20261201000001, 20261202000002}),
        )

    def test_db_preflight_empty_failed_output_and_zero_volume(self) -> None:
        outputs = [
            SimpleNamespace(stdout="123\n"),
            SimpleNamespace(stdout=""),
            SimpleNamespace(stdout="0\t/var/lib/postgresql/data\n"),
        ]
        with mock.patch.object(preflight.subprocess, "run", side_effect=outputs) as run:
            result = preflight.query_standing_db_preflight("custom-db")
        self.assertEqual(result, (123, 0, set()))
        self.assertEqual(run.call_count, 3)
        for call in run.call_args_list:
            self.assertEqual(call.args[0][2], "custom-db")

    def test_db_preflight_rejects_non_integer_outputs(self) -> None:
        cases = (
            ("abc\n", "", "0\t/var/lib/postgresql/data\n"),
            ("123\n", "not-a-version\n", "0\t/var/lib/postgresql/data\n"),
            ("123\n", "", "not-a-size\t/var/lib/postgresql/data\n"),
        )
        for size, failed, volume in cases:
            with self.subTest(failed=failed, volume=volume):
                outputs = [
                    SimpleNamespace(stdout=size),
                    SimpleNamespace(stdout=failed),
                    SimpleNamespace(stdout=volume),
                ]
                with mock.patch.object(preflight.subprocess, "run", side_effect=outputs):
                    with self.assertRaises(ValueError):
                        preflight.query_standing_db_preflight("custom-db")

    def test_db_preflight_propagates_subprocess_failure(self) -> None:
        failure = subprocess.CalledProcessError(1, ["docker", "exec"])
        with mock.patch.object(preflight.subprocess, "run", side_effect=failure):
            with self.assertRaises(subprocess.CalledProcessError):
                preflight.query_standing_db_preflight("custom-db")

    def test_run_preflight_runs_checks_in_order_and_returns_aggregated_result(self) -> None:
        source = Path("source")
        home = Path("home")
        evidence = Path("evidence")
        events: list[tuple[str, tuple[object, ...], dict[str, object]]] = []

        def record(name, result):
            def side_effect(*args, **kwargs):
                events.append((name, args, kwargs))
                return result
            return side_effect

        with mock.patch.object(
            preflight, "check_source_build_inputs_clean",
            side_effect=record("clean", None),
        ), mock.patch.object(
            preflight, "check_config_and_env_portability",
            side_effect=record("config", None),
        ), mock.patch.object(
            preflight, "check_standing_containers_ready",
            side_effect=record("containers", 7),
        ), mock.patch.object(
            preflight, "query_standing_db_preflight",
            side_effect=record("db", (111, 222, {20261201000001})),
        ), mock.patch.object(
            preflight, "check_migrations_consistent",
            side_effect=record("migrations", 4),
        ), mock.patch.object(
            preflight, "check_disk_space_floor",
            side_effect=record("disk", {"free_gib": 50.0, "required_gib": 19.0}),
        ):
            result = preflight.run_preflight(
                source,
                home,
                evidence,
                rehearse=True,
                migration_changes=["deepwell/migrations/m1.sql"],
                min_free_gib=12.5,
                database_container="db-custom",
                database_copy="pg-basebackup",
            )
        self.assertEqual(
            events,
            [
                ("clean", (source,), {}),
                ("config", (source, home), {}),
                ("containers", (), {}),
                ("db", ("db-custom",), {}),
                (
                    "migrations",
                    (source, ["deepwell/migrations/m1.sql"], {20261201000001}),
                    {},
                ),
                (
                    "disk",
                    (evidence,),
                    {
                        "rehearse": True,
                        "db_volume_bytes": 222,
                        "min_free_gib": 12.5,
                        "database_copy": "pg-basebackup",
                    },
                ),
            ],
        )
        self.assertEqual(
            result,
            {
                "status": "pass",
                "containers_checked": 7,
                "migrations_checked": 4,
                "db_size_bytes": 111,
                "db_volume_bytes": 222,
                "free_gib": 50.0,
                "required_gib": 19.0,
            },
        )

    def test_run_preflight_forwards_default_optional_arguments(self) -> None:
        source = Path("source")
        home = Path("home")
        evidence = Path("evidence")
        disk_kwargs: dict[str, object] = {}
        db_args: list[str] = []
        migration_args: list[object] = []

        def query_db(container):
            db_args.append(container)
            return 10, 20, set()

        def migrations(root, changes, failed):
            migration_args.extend([root, changes, failed])
            return 3

        def disk(path, **kwargs):
            disk_kwargs.update(kwargs)
            disk_kwargs["path"] = path
            return {"free_gib": 30.0, "required_gib": 10.0}

        with mock.patch.object(preflight, "check_source_build_inputs_clean"), \
                mock.patch.object(preflight, "check_config_and_env_portability"), \
                mock.patch.object(preflight, "check_standing_containers_ready", return_value=7), \
                mock.patch.object(preflight, "query_standing_db_preflight", side_effect=query_db), \
                mock.patch.object(
                    preflight, "check_migrations_consistent", side_effect=migrations
                ), \
                mock.patch.object(preflight, "check_disk_space_floor", side_effect=disk):
            result = preflight.run_preflight(
                source, home, evidence, rehearse=False, migration_changes=[]
            )
        self.assertEqual(db_args, ["wikijump-standing-database-1"])
        self.assertEqual(migration_args, [source, [], set()])
        self.assertEqual(
            disk_kwargs,
            {
                "path": evidence,
                "rehearse": False,
                "db_volume_bytes": 20,
                "min_free_gib": 10.0,
                "database_copy": "online-parallel",
            },
        )
        self.assertEqual(result["status"], "pass")
        self.assertEqual(result["required_gib"], 10.0)

    def test_run_preflight_stops_after_first_failing_check(self) -> None:
        names = ("clean", "config", "containers", "db", "migrations", "disk")
        attributes = {
            "clean": "check_source_build_inputs_clean",
            "config": "check_config_and_env_portability",
            "containers": "check_standing_containers_ready",
            "db": "query_standing_db_preflight",
            "migrations": "check_migrations_consistent",
            "disk": "check_disk_space_floor",
        }
        results = {
            "clean": None,
            "config": None,
            "containers": 7,
            "db": (10, 20, set()),
            "migrations": 3,
            "disk": {"free_gib": 30.0, "required_gib": 10.0},
        }
        for fail_at in names:
            with self.subTest(fail_at=fail_at):
                calls: list[str] = []

                def record(name, result, _calls=calls, _fail=fail_at):
                    def side_effect(*args, **kwargs):
                        _calls.append(name)
                        if name == _fail:
                            raise RuntimeError(name + " failed")
                        return result
                    return side_effect

                with contextlib.ExitStack() as stack:
                    for name in names:
                        stack.enter_context(
                            mock.patch.object(
                                preflight,
                                attributes[name],
                                side_effect=record(name, results[name]),
                            )
                        )
                    with self.assertRaisesRegex(RuntimeError, fail_at + " failed"):
                        preflight.run_preflight(
                            Path("source"),
                            Path("home"),
                            Path("evidence"),
                            rehearse=True,
                            migration_changes=[],
                        )
                self.assertEqual(calls, list(names[: names.index(fail_at) + 1]))


if __name__ == "__main__":
    unittest.main()
