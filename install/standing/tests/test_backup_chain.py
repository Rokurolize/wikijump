from __future__ import annotations

from datetime import UTC, datetime, timedelta
import contextlib
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).parents[1]))
import backup_chain  # noqa: E402


def label(start: str, tli: int = 1, parent: tuple[str, int] | None = None) -> str:
    logid, offset = start.split("/")
    text = (
        f"START WAL LOCATION: {start} (file 0000000{tli}{int(logid, 16):08X}{int(offset, 16) // 16777216:08X})\n"
        "CHECKPOINT LOCATION: 0/0\nBACKUP METHOD: streamed\nBACKUP FROM: primary\n"
        "START TIME: x\nLABEL: x\n"
        f"START TIMELINE: {tli}\n"
    )
    if parent:
        text += f"INCREMENTAL FROM LSN: {parent[0]}\nINCREMENTAL FROM TLI: {parent[1]}\n"
    return text


def manifest(system: int, start: str, end: str, tli: int = 1) -> str:
    return json.dumps(
        {
            "PostgreSQL-Backup-Manifest-Version": 2,
            "System-Identifier": system,
            "Files": [{"Path": "backup_label", "Size": 1}],
            "WAL-Ranges": [{"Timeline": tli, "Start-LSN": start, "End-LSN": end}],
        }
    )


def state(generation: int = 1, increments: int = 1) -> dict[str, object]:
    full = {
        "path": backup_chain.expected_full_path(generation),
        "completed_at": "2026-12-03T01:00:00Z",
        "system_identifier": 123,
        "backup_start_lsn": "10/10000028",
        "backup_end_lsn": "10/20000120",
        "timeline": 1,
    }
    rows = []
    for index in range(1, increments + 1):
        rows.append(
            {
                "sequence": index,
                "path": backup_chain.expected_incremental_path(generation, index),
                "completed_at": "2026-12-03T02:00:00Z",
                "system_identifier": 123,
                "backup_start_lsn": f"10/{index + 2}0000028",
                "backup_end_lsn": f"10/{index + 2}1000120",
                "timeline": 1,
            }
        )
    return {
        "schema": backup_chain.SCHEMA,
        "status": "active",
        "generation": generation,
        "full": full,
        "incrementals": rows,
    }


def records(chain_state: dict[str, object], system: int = 123) -> dict[str, dict[str, str]]:
    result = {}
    full = chain_state["full"]
    result[full["path"]] = {
        "backup_label": label(full["backup_start_lsn"], full["timeline"]),
        "backup_manifest": manifest(system, full["backup_start_lsn"], full["backup_end_lsn"], full["timeline"]),
    }
    parent_start = full["backup_start_lsn"]
    for item in chain_state["incrementals"]:
        result[item["path"]] = {
            "backup_label": label(item["backup_start_lsn"], item["timeline"], (parent_start, item["timeline"])),
            "backup_manifest": manifest(system, item["backup_start_lsn"], item["backup_end_lsn"], item["timeline"]),
        }
        parent_start = item["backup_start_lsn"]
    return result


def live(**overrides) -> dict[str, object]:
    values = {
        "database_size_bytes": 1000,
        "wal_lsn": "10/90000000",
        "system_identifier": 123,
        "timeline": 1,
        "summarize_wal": "on",
        "wal_compression": "off",
        "wal_summary_keep_time": "10d",
        "external_tablespaces": 0,
    }
    values.update(overrides)
    return values


class ChainMetadataValidationTest(unittest.TestCase):
    def validate(self, chain_state=None, backup_records=None, live_state=None):
        chain_state = chain_state or state()
        return backup_chain.validate_chain_metadata(
            chain_state,
            backup_records if backup_records is not None else records(chain_state),
            live_state or live(),
        )

    def test_a_valid_chain_resolves_the_latest_incremental_as_reference(self) -> None:
        result = self.validate()
        self.assertEqual(result["reference"]["path"], backup_chain.expected_incremental_path(1, 1))
        self.assertEqual(result["reference"]["incremental_from_lsn"], "10/10000028")

    def test_the_physical_refresh_timestamp_survives_chain_metadata_validation(self) -> None:
        chain_state = state()
        chain_state["full"]["physical_refresh_completed_at"] = "2026-11-20T01:00:00Z"
        result = self.validate(chain_state)
        self.assertEqual(result["full"]["physical_refresh_completed_at"], "2026-11-20T01:00:00Z")

    def test_an_incremental_parent_mismatch_is_chain_damage(self) -> None:
        chain_state = state()
        bad = records(chain_state)
        path = chain_state["incrementals"][0]["path"]
        bad[path]["backup_label"] = label("10/30000028", 1, ("10/99999999", 1))
        with self.assertRaisesRegex(backup_chain.ChainUnavailable, "predecessor"):
            self.validate(chain_state, bad)

    def test_a_system_identifier_mismatch_is_chain_damage(self) -> None:
        with self.assertRaisesRegex(backup_chain.ChainUnavailable, "system identifier"):
            self.validate(live_state=live(system_identifier=999))

    def test_a_missing_backup_input_is_chain_damage(self) -> None:
        chain_state = state()
        broken = records(chain_state)
        broken.pop(chain_state["incrementals"][0]["path"])
        with self.assertRaisesRegex(backup_chain.ChainUnavailable, "exactly match"):
            self.validate(chain_state, broken)

    def test_start_lsn_must_advance_along_the_chain(self) -> None:
        chain_state = state(increments=2)
        chain_state["incrementals"][1]["backup_start_lsn"] = "10/2000028"
        broken = records(chain_state)
        with self.assertRaisesRegex(backup_chain.ChainUnavailable, "strictly increase"):
            self.validate(chain_state, broken)


class WalCoverageTest(unittest.TestCase):
    def row(self, tli: int, start: str, end: str) -> dict[str, object]:
        return {
            "tli": tli,
            "start_lsn": start,
            "end_lsn": end,
            "start_int": backup_chain.lsn_to_int(start),
            "end_int": backup_chain.lsn_to_int(end),
        }

    def test_contiguous_coverage_accepts_an_unsummarized_tail(self) -> None:
        rows = [self.row(1, "10/10000000", "10/20000000"), self.row(1, "10/20000000", "10/30000000")]
        result = backup_chain.wal_summary_coverage(rows, "10/10000028", 1)
        self.assertTrue(result["coverage_contiguous"])
        self.assertEqual(result["summarized_end_lsn"], "10/30000000")

    def test_an_interior_summary_gap_is_detected(self) -> None:
        rows = [self.row(1, "10/10000000", "10/20000000"), self.row(1, "10/30000000", "10/40000000")]
        result = backup_chain.wal_summary_coverage(rows, "10/10000028", 1)
        self.assertFalse(result["coverage_contiguous"])
        self.assertEqual(result["gaps"][0]["from_lsn"], "10/20000000")


class PostIncrementalRevalidationTest(unittest.TestCase):
    def validate(self, project: bool, summaries: list[dict[str, object]]) -> dict[str, object]:
        chain_state = state()
        with mock.patch.object(backup_chain, "store_readiness", return_value={"status": "ready"}), \
                mock.patch.object(backup_chain, "live_database_state", return_value=live()), \
                mock.patch.object(backup_chain, "store_read_text", return_value=json.dumps(chain_state)), \
                mock.patch.object(backup_chain, "read_backup_record", side_effect=lambda path: records(chain_state)[path]), \
                mock.patch.object(backup_chain, "backup_has_external_tablespaces", return_value=False), \
                mock.patch.object(backup_chain, "available_summaries", return_value=summaries), \
                mock.patch.object(backup_chain, "measurement", return_value={}):
            return backup_chain.validate_chain(project=project)

    def gap_summaries(self) -> list[dict[str, object]]:
        # Every summary ends before the latest incremental's start: the
        # summarizer has not yet covered a reference that is seconds old.
        return [{
            "tli": 1,
            "start_lsn": "10/10000000",
            "end_lsn": "10/20000000",
            "start_int": backup_chain.lsn_to_int("10/10000000"),
            "end_int": backup_chain.lsn_to_int("10/20000000"),
        }]

    def test_post_incremental_revalidation_does_not_require_summary_coverage(self) -> None:
        result = self.validate(project=False, summaries=self.gap_summaries())
        self.assertEqual(result["status"], "pass")
        self.assertFalse(result["wal_summary_projection"]["coverage_contiguous"])

    def test_pre_incremental_validation_still_requires_summary_coverage(self) -> None:
        with self.assertRaisesRegex(backup_chain.ChainUnavailable, "WAL summary coverage"):
            self.validate(project=True, summaries=self.gap_summaries())


class SelectionAndPolicyTest(unittest.TestCase):
    def test_the_valid_chain_is_selected_and_invalid_chain_reports_fallback(self) -> None:
        self.assertEqual(
            backup_chain.select_database_copy_method("backup-chain", "online-parallel", None)["method"],
            "backup-chain",
        )
        error = backup_chain.ChainUnavailable("summary gap", {"gap": 1})
        result = backup_chain.select_database_copy_method("backup-chain", "online-parallel", error)
        self.assertEqual(result["method"], "online-parallel")
        self.assertEqual(result["selection"], "fallback")
        self.assertEqual(result["fallback_reason"], "summary gap")
        self.assertEqual(result["fallback_details"], {"gap": 1})

    def test_fallback_none_reraises_the_chain_error(self) -> None:
        error = backup_chain.ChainUnavailable("store unavailable")
        with self.assertRaisesRegex(backup_chain.ChainUnavailable, "store unavailable"):
            backup_chain.select_database_copy_method("backup-chain", "none", error)

    def test_an_explicit_physical_method_is_not_rewritten(self) -> None:
        self.assertEqual(
            backup_chain.select_database_copy_method("pg-basebackup", "online-parallel", None),
            {"method": "pg-basebackup", "selection": "requested"},
        )

    def test_rebase_policy_triggers_on_delta_cost_and_age(self) -> None:
        base = state(increments=0)
        base["full"]["completed_at"] = datetime.now(UTC).isoformat().replace("+00:00", "Z")
        self.assertFalse(backup_chain.rebase_recommendation(base)["due"])

        aged = dict(base)
        aged["full"] = dict(base["full"], completed_at=(datetime.now(UTC) - timedelta(days=8)).isoformat().replace("+00:00", "Z"))
        self.assertIn("age", " ".join(backup_chain.rebase_recommendation(aged)["reasons"]))

        collapsed = dict(base)
        collapsed["full"] = dict(
            base["full"],
            completed_at=datetime.now(UTC).isoformat().replace("+00:00", "Z"),
            physical_refresh_completed_at=(datetime.now(UTC) - timedelta(days=8)).isoformat().replace("+00:00", "Z"),
        )
        self.assertIn("age", " ".join(backup_chain.rebase_recommendation(collapsed)["reasons"]))

        costly = dict(base)
        costly["last_reconstruction"] = {
            "backing_allocated_bytes_delta": backup_chain.REBASE_RECONSTRUCTION_BYTES,
            "elapsed_seconds": 1.0,
        }
        self.assertIn("allocation", " ".join(backup_chain.rebase_recommendation(costly)["reasons"]))

        delta = state(increments=1)
        delta["incrementals"][0]["tree_stats"] = {"apparent_bytes": backup_chain.REBASE_INCREMENTAL_BYTES}
        self.assertIn("incremental bytes", " ".join(backup_chain.rebase_recommendation(delta)["reasons"]))


class PathAndCleanupTest(unittest.TestCase):
    def test_cleanup_refuses_chain_input_paths(self) -> None:
        for path in ("chain/generations/000001/full", "/tmp/x", "work/../chain", "work"):
            with self.assertRaisesRegex(backup_chain.ChainUnavailable, "work root|unsafe|normalized"):
                backup_chain.validate_work_path(path)

    def test_reclaim_removes_only_the_work_tree_then_trims(self) -> None:
        calls = []
        with mock.patch.object(backup_chain, "measurement", side_effect=[{"host_free_bytes": 1}, {"host_free_bytes": 2}]), \
                mock.patch.object(backup_chain, "xfs_host_path", return_value="/xfs-host"), \
                mock.patch.object(backup_chain, "container_consumers", return_value=[]), \
                mock.patch.object(backup_chain, "remove_volume_reference") as remove_volume, \
                mock.patch.object(backup_chain, "store_exists", return_value=True), \
                mock.patch.object(backup_chain, "store_remove_work_path", side_effect=lambda path: calls.append(("remove", path))), \
                mock.patch.object(backup_chain, "store_trim", side_effect=lambda: calls.append(("trim",))):
            result = backup_chain.reclaim_work("work/run", volume="volume")
        self.assertEqual(calls, [("remove", "work/run"), ("trim",)])
        remove_volume.assert_called_once_with("volume")
        self.assertEqual(result["measurement_delta"]["host_free_bytes_delta"], 1)

    def test_reclaim_refuses_a_path_still_mounted_by_a_container(self) -> None:
        with mock.patch.object(backup_chain, "measurement", return_value={"host_free_bytes": 1}), \
                mock.patch.object(backup_chain, "xfs_host_path", return_value="/xfs-host"), \
                mock.patch.object(backup_chain, "container_consumers", return_value=[{"name": "rehearsal"}]), \
                mock.patch.object(backup_chain, "store_remove_work_path") as remove:
            with self.assertRaisesRegex(backup_chain.ChainOperationError, "still mounted"):
                backup_chain.reclaim_work("work/run")
        remove.assert_not_called()

    def test_sweep_reclaims_stale_outputs_and_skips_the_rest(self) -> None:
        current = "1643126d9304-20261204T002828Z"
        stale = "8fa2c6ef8c84-20261203T083529Z"
        consumed = "bca8060bb642-20261204T000459Z"
        calls = []

        def fake_reclaim(path):
            calls.append(path)
            if path == f"work/{consumed}":
                raise backup_chain.ChainOperationError("refusing to reclaim a rehearsal output still mounted by containers")
            return {"measurement_delta": {"xfs_allocated_bytes_delta": -7}}

        with mock.patch.object(backup_chain, "list_work_run_ids", return_value=[stale, current, "rebase-20261203T074534Z", consumed]), \
                mock.patch.object(backup_chain, "reclaim_work", side_effect=fake_reclaim):
            result = backup_chain.sweep_stale_work(current)
        self.assertEqual(calls, [f"work/{stale}", f"work/{consumed}"])
        self.assertEqual([entry["run_id"] for entry in result["reclaimed"]], [stale])
        skipped = {entry["run_id"]: entry["reason"] for entry in result["skipped"]}
        self.assertEqual(set(skipped), {current, "rebase-20261203T074534Z", consumed})
        self.assertIn("still mounted", skipped[consumed])
        self.assertEqual(result["failed"], [])

    def test_sweep_records_failures_without_raising(self) -> None:
        stale = "8fa2c6ef8c84-20261203T083529Z"
        with mock.patch.object(backup_chain, "list_work_run_ids", return_value=[stale]), \
                mock.patch.object(backup_chain, "reclaim_work", side_effect=RuntimeError("store gone")):
            result = backup_chain.sweep_stale_work("1643126d9304-20261204T002828Z")
        self.assertEqual(result["reclaimed"], [])
        self.assertEqual(len(result["failed"]), 1)
        self.assertIn("store gone", result["failed"][0]["error"])

    def test_unreferenced_generation_removal_never_touches_state_inputs(self) -> None:
        with mock.patch.object(backup_chain, "chain_state_references", return_value=True), \
                mock.patch.object(backup_chain, "store_exec") as store_exec:
            with self.assertRaisesRegex(backup_chain.ChainOperationError, "referenced"):
                backup_chain.remove_unreferenced_generation_path("chain/generations/000001/incr-000001")
        store_exec.assert_not_called()

    def test_chain_lock_excludes_a_second_holder(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "chain.lock"
            with backup_chain.chain_lock(path):
                with self.assertRaisesRegex(backup_chain.ChainUnavailable, "chain lock"):
                    with backup_chain.chain_lock(path):
                        pass

    def test_combine_inputs_are_oldest_to_newest(self) -> None:
        validated = {
            "full": {"path": "chain/generations/000001/full"},
            "incrementals": [
                {"path": "chain/generations/000001/incr-000001"},
                {"path": "chain/generations/000001/incr-000002"},
            ],
        }
        self.assertEqual(
            backup_chain.combine_inputs(validated),
            [
                "chain/generations/000001/full",
                "chain/generations/000001/incr-000001",
                "chain/generations/000001/incr-000002",
            ],
        )

    def test_reconstruction_uses_copy_file_range_on_the_reflink_store(self) -> None:
        validated = {
            "full": {"path": "chain/generations/000001/full"},
            "incrementals": [{"path": "chain/generations/000001/incr-000001"}],
            "state": {"full": {}, "incrementals": []},
        }
        commands = []

        def run_logged(args, log, cwd, label=None, append=False):
            commands.append((args, label))

        with tempfile.TemporaryDirectory() as directory,                 mock.patch.object(backup_chain, "measurement", return_value={}),                 mock.patch.object(backup_chain, "store_exists", return_value=False),                 mock.patch.object(backup_chain, "store_abspath", side_effect=lambda path: "/store/xfsmnt/" + path),                 mock.patch.object(backup_chain, "xfs_host_path", return_value="/xfs-host"),                 mock.patch.object(backup_chain, "database_image", return_value="image"),                 mock.patch.object(backup_chain, "store_rename"),                 mock.patch.object(backup_chain, "store_exec"),                 mock.patch.object(backup_chain, "tree_stats", return_value={"apparent_bytes": 1}),                 mock.patch.object(backup_chain, "write_chain_state"):
            backup_chain.reconstruct_synthetic(validated, "run", Path(directory) / "log", Path(directory), run_logged)
        args, label = commands[0]
        self.assertIn("--copy-file-range", args)
        self.assertNotIn("--clone", args)
        self.assertEqual(label, "pg_combinebackup --copy-file-range")

    def test_clone_boots_a_mutable_reflink_copy_and_keeps_the_synthetic_pristine(self) -> None:
        validation = {"generation": 1, "reference": {"path": "chain/generations/000001/incr-000001"}}
        validated = {"generation": 1, "reference": {"path": "chain/generations/000001/incr-000001"}}
        combine = {"path": "work/run/synthetic", "host_path": "/xfs-host/work/run/synthetic"}
        reflink = {"path": "work/run/rehearsal", "host_path": "/xfs-host/work/run/rehearsal"}
        volume_hosts = []
        with tempfile.TemporaryDirectory() as directory,                 mock.patch.object(backup_chain, "chain_lock", return_value=contextlib.nullcontext({})),                 mock.patch.object(backup_chain, "sweep_stale_work", return_value={}),                 mock.patch.object(backup_chain, "validate_chain", side_effect=[validation, validated]),                 mock.patch.object(backup_chain, "capacity_projection", return_value={}),                 mock.patch.object(backup_chain, "take_incremental", return_value={}),                 mock.patch.object(backup_chain, "reconstruct_synthetic", return_value=combine),                 mock.patch.object(backup_chain, "reflink_copy_tree", return_value=reflink) as copy_tree,                 mock.patch.object(backup_chain, "create_bind_volume", side_effect=lambda volume, host: volume_hosts.append(host)):
            result = backup_chain.clone_rehearsal_database(
                "volume", "run", Path(directory) / "log", Path(directory), min_free_bytes=0, run_logged=lambda *args, **kwargs: None,
            )
        copy_tree.assert_called_once_with("work/run/synthetic", "work/run/rehearsal")
        self.assertEqual(volume_hosts, ["/xfs-host/work/run/rehearsal"])
        self.assertEqual(result["rehearsal_path"], "work/run/rehearsal")
        self.assertEqual(
            result["chain_collapse"],
            {
                "source_generation": 1,
                "source_reference_path": "chain/generations/000001/incr-000001",
                "synthetic_path": "work/run/synthetic",
            },
        )


class SyntheticAdoptionTest(unittest.TestCase):
    def validation(self) -> dict[str, object]:
        chain_state = state(generation=1, increments=1)
        reference = dict(chain_state["incrementals"][0])
        reference.update({"system_identifier": 123, "incremental_from_lsn": "10/10000028", "incremental_from_tli": 1})
        chain_state["full"]["physical_refresh_completed_at"] = "2026-11-20T01:00:00Z"
        full = dict(chain_state["full"])
        return {
            "generation": 1,
            "state": chain_state,
            "full": full,
            "reference": reference,
        }

    def inspect(self, path: str) -> dict[str, object]:
        reference = self.validation()["reference"]
        return {
            "path": path,
            "system_identifier": 123,
            "backup_start_lsn": reference["backup_start_lsn"],
            "backup_end_lsn": reference["backup_end_lsn"],
            "timeline": 1,
            "incremental_from_lsn": None,
            "incremental_from_tli": None,
            "manifest_file_count": 1,
            "tree_stats": {"apparent_bytes": 1},
        }

    def test_a_proven_synthetic_full_replaces_the_chain_after_validation(self) -> None:
        writes = []
        renames = []
        store_commands = []
        with mock.patch.object(backup_chain, "measurement", return_value={}),                 mock.patch.object(backup_chain, "chain_lock", return_value=contextlib.nullcontext({})),                 mock.patch.object(backup_chain, "validate_chain", return_value=self.validation()),                 mock.patch.object(backup_chain, "store_exists", side_effect=lambda path: path == "work/run/synthetic"),                 mock.patch.object(backup_chain, "inspect_backup", side_effect=self.inspect),                 mock.patch.object(backup_chain, "store_mkdir"),                 mock.patch.object(backup_chain, "store_rename", side_effect=lambda source, destination: renames.append((source, destination))),                 mock.patch.object(backup_chain, "write_chain_state", side_effect=lambda new_state: writes.append(new_state)),                 mock.patch.object(backup_chain, "chain_state_references", return_value=False),                 mock.patch.object(backup_chain, "store_exec", side_effect=lambda script, **kwargs: store_commands.append(script)),                 mock.patch.object(backup_chain, "store_trim"):
            result = backup_chain.adopt_synthetic_full(
                {
                    "source_generation": 1,
                    "source_reference_path": "chain/generations/000001/incr-000001",
                    "synthetic_path": "work/run/synthetic",
                }
            )
        self.assertEqual(renames, [("work/run/synthetic", "chain/generations/000002/full")])
        self.assertEqual(writes[0]["generation"], 2)
        self.assertEqual(writes[0]["incrementals"], [])
        self.assertEqual(writes[0]["full"]["path"], "chain/generations/000002/full")
        self.assertEqual(writes[0]["full"]["physical_refresh_completed_at"], "2026-11-20T01:00:00Z")
        self.assertTrue(any("chain/generations/000001" in command for command in store_commands))
        self.assertEqual(result["new_generation"], 2)

    def test_adoption_refuses_a_chain_that_changed_after_the_clone(self) -> None:
        with mock.patch.object(backup_chain, "measurement", return_value={}),                 mock.patch.object(backup_chain, "chain_lock", return_value=contextlib.nullcontext({})),                 mock.patch.object(backup_chain, "validate_chain", return_value=self.validation()),                 mock.patch.object(backup_chain, "store_rename") as rename,                 mock.patch.object(backup_chain, "write_chain_state") as write:
            with self.assertRaisesRegex(backup_chain.ChainOperationError, "changed after"):
                backup_chain.adopt_synthetic_full(
                    {
                        "source_generation": 1,
                        "source_reference_path": "chain/generations/000001/incr-000002",
                        "synthetic_path": "work/run/synthetic",
                    }
                )
        rename.assert_not_called()
        write.assert_not_called()

    def test_reclaim_reports_an_adoption_error_but_still_removes_the_work_output(self) -> None:
        calls = []
        with mock.patch.object(backup_chain, "measurement", side_effect=[{"host_free_bytes": 1}, {"host_free_bytes": 2}]),                 mock.patch.object(backup_chain, "xfs_host_path", return_value="/xfs-host"),                 mock.patch.object(backup_chain, "container_consumers", return_value=[]),                 mock.patch.object(backup_chain, "adopt_synthetic_full", side_effect=backup_chain.ChainOperationError("chain changed")),                 mock.patch.object(backup_chain, "store_exists", return_value=True),                 mock.patch.object(backup_chain, "store_remove_work_path", side_effect=lambda path: calls.append(("remove", path))),                 mock.patch.object(backup_chain, "store_trim", side_effect=lambda: calls.append(("trim",))):
            result = backup_chain.reclaim_work("work/run", adopt_chain={"synthetic_path": "work/run/synthetic"})
        self.assertEqual(calls, [("remove", "work/run"), ("trim",)])
        self.assertEqual(result["chain_adoption"]["status"], "error")
        self.assertIn("chain changed", result["chain_adoption"]["error"])


class BootstrapChainTest(unittest.TestCase):
    def record(self) -> dict[str, object]:
        return {
            "path": backup_chain.expected_full_path(1),
            "system_identifier": 123,
            "backup_start_lsn": "10/10000028",
            "backup_end_lsn": "10/20000120",
            "timeline": 1,
            "incremental_from_lsn": None,
            "incremental_from_tli": None,
            "manifest_file_count": 1,
            "tree_stats": {"apparent_bytes": 1},
        }

    def test_bootstrap_seeds_generation_one_in_an_empty_store(self) -> None:
        writes = []
        mkdirs = []
        renames = []
        labels = []

        def run_logged(args, log, cwd, label=None, append=False):
            labels.append(label)

        with mock.patch.object(backup_chain, "promotion_processes", return_value=[]), \
                mock.patch.object(backup_chain, "chain_lock", return_value=contextlib.nullcontext({})), \
                mock.patch.object(backup_chain, "store_readiness", return_value={"status": "ready"}), \
                mock.patch.object(backup_chain, "store_exists", return_value=False), \
                mock.patch.object(backup_chain, "chain_generations_present", return_value=False), \
                mock.patch.object(backup_chain, "live_database_state", return_value=live()), \
                mock.patch.object(backup_chain, "measurement", return_value={}), \
                mock.patch.object(backup_chain, "full_backup_projection", return_value={"projected": 1}), \
                mock.patch.object(backup_chain, "store_mkdir", side_effect=lambda path: mkdirs.append(path)), \
                mock.patch.object(backup_chain, "standing_postgres_auth", return_value={"POSTGRES_USER": "u", "POSTGRES_PASSWORD": "p", "POSTGRES_DB": "d"}), \
                mock.patch.object(backup_chain, "postgres_password_file", return_value=contextlib.nullcontext(Path("/env"))), \
                mock.patch.object(backup_chain, "database_image", return_value="image"), \
                mock.patch.object(backup_chain, "backup_writer_command", return_value=["writer"]) as writer, \
                mock.patch.object(backup_chain, "store_rename", side_effect=lambda source, destination: renames.append((source, destination))), \
                mock.patch.object(backup_chain, "inspect_backup", return_value=self.record()), \
                mock.patch.object(backup_chain, "write_chain_state", side_effect=lambda new_state: writes.append(new_state)), \
                mock.patch.object(backup_chain, "validate_chain", return_value={"status": "pass"}), \
                mock.patch.object(backup_chain, "store_trim") as trim:
            result = backup_chain.bootstrap_chain(
                Path("bootstrap.log"), Path("."), min_free_bytes=0,
                run_logged=run_logged,
            )
        self.assertEqual(result["status"], "pass")
        self.assertEqual(result["generation"], 1)
        self.assertEqual(result["full"], self.record())
        self.assertEqual(writes[0]["generation"], 1)
        self.assertEqual(writes[0]["incrementals"], [])
        self.assertEqual(writes[0]["full"]["path"], backup_chain.expected_full_path(1))
        self.assertEqual(
            writes[0]["full"]["physical_refresh_completed_at"],
            writes[0]["full"]["completed_at"],
        )
        self.assertEqual(mkdirs[1], backup_chain.generation_root(1))
        self.assertRegex(mkdirs[0], r"^work/bootstrap-[0-9]{8}T[0-9]{6}Z/staging$")
        self.assertRegex(renames[0][0], r"^work/bootstrap-[0-9]{8}T[0-9]{6}Z/staging/full$")
        self.assertEqual(renames[0][1], backup_chain.expected_full_path(1))
        self.assertIsNone(writer.call_args.kwargs["incremental_reference"])
        self.assertEqual(labels, ["bootstrap full pg_basebackup"])
        trim.assert_called_once_with()

    def test_bootstrap_refuses_a_store_with_existing_chain_state_or_generations(self) -> None:
        for state_present, generations_present in ((True, False), (False, True)):
            with self.subTest(state_present=state_present, generations_present=generations_present), \
                    mock.patch.object(backup_chain, "promotion_processes", return_value=[]), \
                    mock.patch.object(backup_chain, "chain_lock", return_value=contextlib.nullcontext({})), \
                    mock.patch.object(backup_chain, "store_readiness", return_value={"status": "ready"}), \
                    mock.patch.object(backup_chain, "store_exists", side_effect=lambda path: path == backup_chain.CHAIN_STATE_PATH and state_present), \
                    mock.patch.object(backup_chain, "chain_generations_present", return_value=generations_present), \
                    mock.patch.object(backup_chain, "store_mkdir") as mkdir:
                with self.assertRaisesRegex(backup_chain.ChainOperationError, "already has backup-chain state or generations"):
                    backup_chain.bootstrap_chain(
                        Path("bootstrap.log"), Path("."), min_free_bytes=0,
                        run_logged=lambda *args, **kwargs: None,
                    )
            mkdir.assert_not_called()

    def test_bootstrap_rejects_live_postgresql_that_cannot_serve_the_chain(self) -> None:
        for invalid in (live(summarize_wal="off"), live(external_tablespaces=1)):
            with self.subTest(invalid=invalid), \
                    mock.patch.object(backup_chain, "promotion_processes", return_value=[]), \
                    mock.patch.object(backup_chain, "chain_lock", return_value=contextlib.nullcontext({})), \
                    mock.patch.object(backup_chain, "store_readiness", return_value={"status": "ready"}), \
                    mock.patch.object(backup_chain, "store_exists", return_value=False), \
                    mock.patch.object(backup_chain, "chain_generations_present", return_value=False), \
                    mock.patch.object(backup_chain, "live_database_state", return_value=invalid):
                with self.assertRaisesRegex(backup_chain.ChainUnavailable, "live PostgreSQL cannot serve"):
                    backup_chain.bootstrap_chain(
                        Path("bootstrap.log"), Path("."), min_free_bytes=0,
                        run_logged=lambda *args, **kwargs: None,
                    )

    def test_bootstrap_refuses_an_active_promotion(self) -> None:
        with mock.patch.object(backup_chain, "promotion_processes", return_value=["python promote.py"]), \
                mock.patch.object(backup_chain, "chain_lock") as lock:
            with self.assertRaisesRegex(backup_chain.ChainOperationError, "promotion process is active"):
                backup_chain.bootstrap_chain(
                    Path("bootstrap.log"), Path("."), min_free_bytes=0,
                    run_logged=lambda *args, **kwargs: None,
                )
        lock.assert_not_called()

    def test_bootstrap_rollback_keeps_an_empty_generations_parent_retryable(self) -> None:
        state_file = {"exists": False}
        final = {"exists": False}
        generation = {"exists": False, "parent_left": False}
        writes = []
        removed = []
        commands = []
        removes = []

        def exists(path):
            if path == backup_chain.CHAIN_STATE_PATH:
                return state_file["exists"]
            if path == backup_chain.expected_full_path(1):
                return final["exists"]
            return False

        def mkdir(path):
            if path == backup_chain.generation_root(1):
                generation["exists"] = True
                generation["parent_left"] = True

        def rename(source, destination):
            final["exists"] = True

        def write_state(new_state):
            writes.append(new_state)
            state_file["exists"] = True

        def remove_state():
            removed.append(True)
            state_file["exists"] = False

        def references(path):
            return state_file["exists"] and path == backup_chain.expected_full_path(1)

        def store_exec(script, **kwargs):
            commands.append(script)
            if "chain/generations/000001" in script:
                generation["exists"] = False
                final["exists"] = False

        validations = [
            backup_chain.ChainUnavailable("invalid", {}),
            {"status": "pass"},
        ]

        def validate(project):
            outcome = validations.pop(0)
            if isinstance(outcome, BaseException):
                raise outcome
            return outcome

        with contextlib.ExitStack() as stack:
            patch = lambda name, **kwargs: stack.enter_context(mock.patch.object(backup_chain, name, **kwargs))  # noqa: E731
            patch("promotion_processes", return_value=[])
            patch("chain_lock", return_value=contextlib.nullcontext({}))
            patch("store_readiness", return_value={"status": "ready"})
            patch("store_exists", side_effect=exists)
            patch("chain_generations_present", side_effect=lambda: generation["exists"])
            patch("live_database_state", return_value=live())
            patch("measurement", return_value={})
            patch("full_backup_projection", return_value={})
            patch("store_mkdir", side_effect=mkdir)
            patch("standing_postgres_auth", return_value={"POSTGRES_USER": "u", "POSTGRES_PASSWORD": "p", "POSTGRES_DB": "d"})
            patch("postgres_password_file", return_value=contextlib.nullcontext(Path("/env")))
            patch("database_image", return_value="image")
            patch("backup_writer_command", return_value=["writer"])
            patch("store_rename", side_effect=rename)
            patch("inspect_backup", return_value=self.record())
            patch("write_chain_state", side_effect=write_state)
            patch("validate_chain", side_effect=validate)
            patch("remove_chain_state", side_effect=remove_state)
            patch("chain_state_references", side_effect=references)
            patch("store_remove_work_path", side_effect=lambda path: removes.append(path))
            patch("store_exec", side_effect=store_exec)
            patch("store_trim")
            with self.assertRaisesRegex(backup_chain.ChainOperationError, "did not validate; its state was removed"):
                backup_chain.bootstrap_chain(
                    Path("bootstrap.log"), Path("."), min_free_bytes=0,
                    run_logged=lambda *args, **kwargs: None,
                )
            self.assertEqual(removed, [True])
            self.assertFalse(state_file["exists"])
            self.assertFalse(final["exists"])
            self.assertFalse(generation["exists"])
            self.assertTrue(generation["parent_left"])
            self.assertEqual(len(writes), 1)
            self.assertEqual(len(commands), 1)
            self.assertIn("chain/generations/000001", commands[0])
            result = backup_chain.bootstrap_chain(
                Path("bootstrap.log"), Path("."), min_free_bytes=0,
                run_logged=lambda *args, **kwargs: None,
            )
        self.assertEqual(result["status"], "pass")
        self.assertEqual(result["generation"], 1)
        self.assertTrue(state_file["exists"])
        self.assertTrue(generation["exists"])
        self.assertEqual(len(writes), 2)
        self.assertEqual(len(removes), 1)
        self.assertRegex(removes[0], r"^work/bootstrap-[0-9]{8}T[0-9]{6}Z$")

    def test_bootstrap_projection_refusal_does_not_touch_the_store(self) -> None:
        with mock.patch.object(backup_chain, "promotion_processes", return_value=[]), \
                mock.patch.object(backup_chain, "chain_lock", return_value=contextlib.nullcontext({})), \
                mock.patch.object(backup_chain, "store_readiness", return_value={"status": "ready"}), \
                mock.patch.object(backup_chain, "store_exists", return_value=False), \
                mock.patch.object(backup_chain, "chain_generations_present", return_value=False), \
                mock.patch.object(backup_chain, "live_database_state", return_value=live()), \
                mock.patch.object(backup_chain, "measurement", return_value={}), \
                mock.patch.object(backup_chain, "full_backup_projection", side_effect=backup_chain.ChainOperationError("no space")), \
                mock.patch.object(backup_chain, "store_mkdir") as mkdir:
            with self.assertRaisesRegex(backup_chain.ChainOperationError, "no space"):
                backup_chain.bootstrap_chain(
                    Path("bootstrap.log"), Path("."), min_free_bytes=0,
                    run_logged=lambda *args, **kwargs: None,
                )
        mkdir.assert_not_called()


if __name__ == "__main__":
    unittest.main()
