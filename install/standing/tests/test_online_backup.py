from __future__ import annotations

from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).parents[1]))
import online_backup  # noqa: E402


class WalSegmentsTest(unittest.TestCase):
    def label(self) -> str:
        return (
            "START WAL LOCATION: 0/05000028 (file 000000010000000000000005)\n"
            "CHECKPOINT LOCATION: 0/05000080\n"
            "BACKUP METHOD: streamed\n"
            "BACKUP FROM: primary\n"
            "START TIME: test\n"
            "LABEL: test\n"
            "START TIMELINE: 1\n"
        )

    def test_lsn_parsing_and_segment_names(self) -> None:
        self.assertEqual(online_backup.parse_lsn("0/05002B98"), 0x5002B98)
        self.assertEqual(online_backup.wal_segment_name(0, 1), "000000010000000000000000")
        self.assertEqual(online_backup.wal_segment_name(255, 1), "0000000100000000000000FF")
        self.assertEqual(online_backup.wal_segment_name(256, 1), "000000010000000100000000")

    def test_the_backup_label_maps_to_exactly_its_own_segment(self) -> None:
        self.assertEqual(
            online_backup.wal_segment_names(self.label(), "0/05002B98"),
            ["000000010000000000000005"],
        )

    def test_the_stop_lsn_is_exclusive_at_a_segment_boundary(self) -> None:
        self.assertEqual(
            online_backup.wal_segment_names(self.label(), "0/06000000"),
            ["000000010000000000000005"],
        )

    def test_the_wal_range_is_inclusive_before_the_exclusive_stop(self) -> None:
        self.assertEqual(
            online_backup.wal_segment_names(self.label(), "0/06000001"),
            ["000000010000000000000005", "000000010000000000000006"],
        )

    def test_a_start_file_that_does_not_match_the_lsn_is_rejected(self) -> None:
        label = self.label().replace("000000010000000000000005", "000000010000000000000006")
        with self.assertRaisesRegex(RuntimeError, "start file"):
            online_backup.wal_segment_names(label, "0/05002B98")

    def test_copy_escapes_restore_the_label_byte_layout(self) -> None:
        self.assertEqual(online_backup.copy_unescape(r"one\ntwo\\three\tfour"), "one\ntwo\\three\tfour")


class CopyScriptTest(unittest.TestCase):
    def test_the_data_copy_excludes_volatile_and_wal_contents(self) -> None:
        script = online_backup.COPY_TREE_SCRIPT
        self.assertIn("postmaster.pid", script)
        self.assertIn("postmaster.opts", script)
        self.assertIn("./pg_wal/*", script)
        self.assertIn("./pg_replslot/*", script)
        self.assertIn("./global/pg_control", script)
        self.assertIn("pg_tblspc", script)

    def test_the_data_copy_is_parallel_and_writes_large_files_directly(self) -> None:
        script = online_backup.COPY_TREE_SCRIPT
        self.assertIn("-P8", script)
        self.assertNotIn("iflag=direct", script)
        self.assertIn("oflag=direct", script)

    def test_the_wal_copy_requires_every_boundary_segment(self) -> None:
        self.assertIn("required WAL segment", online_backup.COPY_WAL_SCRIPT)
        self.assertIn("WAL_NAMES", online_backup.COPY_WAL_SCRIPT)


class CloneOrderingTest(unittest.TestCase):
    def test_the_replication_slot_stays_open_until_the_boundary_wal_is_copied(self) -> None:
        events = []
        label = (
            "START WAL LOCATION: 0/05000028 (file 000000010000000000000005)\\n"
            "CHECKPOINT LOCATION: 0/05000080\\n"
            "BACKUP METHOD: streamed\\n"
            "BACKUP FROM: primary\\n"
            "START TIME: test\\n"
            "LABEL: test\\n"
            "START TIMELINE: 1\\n"
        )

        class Session:
            def __enter__(self):
                events.append("session-open")
                return self

            def __exit__(self, exc_type, exc, traceback):
                events.append("session-close")

            def query(self, statement, timeout=30):
                events.append(statement.split()[0])
                if statement.startswith("COPY"):
                    return ["0/05002B98\t" + label + "\t"]
                return []

        def copy(args, log, cwd, label, env=None):
            events.append(label)

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            with mock.patch.object(online_backup, "PsqlSession", return_value=Session()), \
                    mock.patch.object(online_backup, "logged_copy", side_effect=copy), \
                    mock.patch.object(online_backup, "write_target_file", side_effect=lambda *args: events.append("write-label")):
                result = online_backup.clone_database_tree(
                    "database-container", "source-volume", "image", "target-volume", root / "log", root
                )
        self.assertLess(events.index("control-file copy"), events.index("WAL segment copy"))
        self.assertLess(events.index("WAL segment copy"), events.index("session-close"))
        self.assertLess(events.index("parallel data-file copy"), events.index("control-file copy"))
        self.assertEqual(result["wal_segments"], 1)

    def test_the_copy_uses_the_given_source_and_target_volumes(self) -> None:
        events = []
        label = (
            "START WAL LOCATION: 0/05000028 (file 000000010000000000000005)\\n"
            "CHECKPOINT LOCATION: 0/05000080\\n"
            "BACKUP METHOD: streamed\\n"
            "BACKUP FROM: primary\\n"
            "START TIME: test\\n"
            "LABEL: test\\n"
            "START TIMELINE: 1\\n"
        )

        class Session:
            def __enter__(self): return self
            def __exit__(self, exc_type, exc, traceback): pass
            def query(self, statement, timeout=30):
                if statement.startswith("COPY"):
                    return ["0/05002B98\t" + label + "\t"]
                return []

        def copy(args, log, cwd, label, env=None):
            events.append(args)

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            with mock.patch.object(online_backup, "PsqlSession", return_value=Session()), \
                    mock.patch.object(online_backup, "logged_copy", side_effect=copy), \
                    mock.patch.object(online_backup, "write_target_file"):
                online_backup.clone_database_tree(
                    "database-container", "source-volume", "image", "target-volume", root / "log", root
                )
        self.assertIn("source-volume:/source:ro", events[0])
        self.assertIn("target-volume:/target", events[0])
        self.assertIn("source-volume:/source:ro", events[1])
        self.assertIn("target-volume:/target", events[1])

    def test_an_aborted_copy_stops_backup_before_closing_the_slot_session(self) -> None:
        events = []

        class Session:
            def __enter__(self):
                events.append("session-open")
                return self

            def __exit__(self, exc_type, exc, traceback):
                events.append("session-close")

            def query(self, statement, timeout=30):
                if statement.startswith("SELECT pg_backup_stop"):
                    events.append("backup-stop")
                elif statement.startswith("SELECT pg_backup_start"):
                    events.append("backup-start")
                elif statement.startswith("SELECT * FROM pg_create"):
                    events.append("slot-create")
                return []

        def fail_copy(args, log, cwd, label, env=None):
            events.append(label)
            raise RuntimeError("copy aborted")

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            def cleanup(command, **kwargs):
                events.append("cleanup-" + command[-1])
                return subprocess.CompletedProcess(command, 0)

            with mock.patch.object(online_backup, "PsqlSession", return_value=Session()), \
                    mock.patch.object(online_backup, "logged_copy", side_effect=fail_copy), \
                    mock.patch.object(online_backup.subprocess, "run", side_effect=cleanup):
                with self.assertRaisesRegex(RuntimeError, "copy aborted"):
                    online_backup.clone_database_tree(
                        "database-container", "source-volume", "image", "target-volume", root / "log", root
                    )
        self.assertLess(events.index("backup-start"), events.index("parallel data-file copy"))
        self.assertLess(events.index("parallel data-file copy"), events.index("cleanup-target-volume-data-copy"))
        self.assertLess(events.index("cleanup-target-volume-data-copy"), events.index("backup-stop"))
        self.assertLess(events.index("backup-stop"), events.index("session-close"))

    def test_large_file_reads_can_use_page_cache_while_writes_remain_direct(self) -> None:
        self.assertNotIn("iflag=direct", online_backup.COPY_TREE_SCRIPT)
        self.assertIn("oflag=direct", online_backup.COPY_TREE_SCRIPT)


if __name__ == "__main__":
    unittest.main()
