from __future__ import annotations

import contextlib
import datetime as dt
import hashlib
import io
import json
import stat
import subprocess
import sys
import tempfile
import unittest
from argparse import Namespace
from pathlib import Path
from unittest import mock

STANDING_ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(STANDING_ROOT))

import volume_transfer as transfer


def digest(value: str = "a") -> dict[str, object]:
    return {
        "tree_sha256": value * 64,
        "entries": 12,
        "logical_file_bytes": 345,
    }


def completed(
    stdout: object = "", stderr: object = "", returncode: int = 0
) -> subprocess.CompletedProcess[object]:
    return subprocess.CompletedProcess([], returncode, stdout=stdout, stderr=stderr)


def verified_record() -> dict[str, object]:
    return {
        "schema": transfer.SCHEMA,
        "status": "verified",
        "roles": [
            {
                "role": role,
                "legacy_volume": transfer.LEGACY_VOLUMES[role],
                "durable_volume": transfer.DURABLE_VOLUMES[role],
                "source_before": digest(role[0]),
                "source_after": digest(role[0]),
                "destination_after": digest(role[0]),
            }
            for role in transfer.ROLES
        ],
    }


def write_migration_record(root: Path) -> Path:
    path = root / "migration.json"
    path.write_text(json.dumps(verified_record()), encoding="utf-8")
    return path


def write_archive_row(
    root: Path,
    role: str,
    *,
    compression: str = "none",
    content: bytes | None = None,
) -> dict[str, object]:
    archive = root / f"{role}.tar"
    archive.write_bytes(content if content is not None else role.encode())
    return {
        "role": role,
        "volume": transfer.ARCHIVE_VOLUMES[role],
        "tree": digest(role[0]),
        "archive": archive.name,
        "archive_sha256": transfer.sha256_file(archive),
        "compression": compression,
    }


def write_archive_manifest(root: Path, rows: list[dict[str, object]] | object) -> Path:
    path = root / "manifest.json"
    path.write_text(
        json.dumps(
            {
                "schema": transfer.ARCHIVE_SCHEMA,
                "status": "sealed",
                "roles": rows,
            }
        ),
        encoding="utf-8",
    )
    return path


class UtilityCoverageTest(unittest.TestCase):
    def test_utc_now_returns_timezone_aware_iso_timestamp(self) -> None:
        parsed = dt.datetime.fromisoformat(transfer.utc_now())
        self.assertIsNotNone(parsed.tzinfo)
        self.assertEqual(parsed.utcoffset(), dt.timedelta(0))

    def test_run_returns_result_and_passes_pipeline_kwargs(self) -> None:
        expected = completed(stdout="ok")
        with mock.patch.object(
            transfer.subprocess, "run", return_value=expected
        ) as run_mock:
            result = transfer.run(["echo", "ok"])
        self.assertIs(result, expected)
        self.assertEqual(run_mock.call_args.args[0], ["echo", "ok"])
        self.assertEqual(
            run_mock.call_args.kwargs,
            {
                "check": False,
                "text": True,
                "stdout": subprocess.PIPE,
                "stderr": subprocess.PIPE,
            },
        )

    def test_run_raises_with_stderr_detail_for_text_failure(self) -> None:
        with (
            mock.patch.object(
                transfer.subprocess,
                "run",
                return_value=completed(stderr=" boom \n", returncode=3),
            ),
            self.assertRaisesRegex(
                transfer.VolumeTransferError,
                r"command failed \(3\): cmd arg\nboom",
            ),
        ):
            transfer.run(["cmd", "arg"])

    def test_run_omits_binary_stderr_detail_and_can_skip_check(self) -> None:
        with mock.patch.object(
            transfer.subprocess,
            "run",
            return_value=completed(stderr=b"boom", returncode=4),
        ):
            with self.assertRaisesRegex(
                transfer.VolumeTransferError, r"^command failed \(4\): cmd$"
            ) as raised:
                transfer.run(["cmd"], text=False)
            self.assertNotIn("boom", str(raised.exception))

        failed = completed(returncode=5)
        with mock.patch.object(transfer.subprocess, "run", return_value=failed):
            self.assertIs(transfer.run(["cmd"], check=False), failed)

    def test_docker_prepends_docker_binary_and_forwards_kwargs(self) -> None:
        sentinel = completed()
        with mock.patch.object(transfer, "run", return_value=sentinel) as run_mock:
            result = transfer.docker("ps", "-q", check=False)
        self.assertIs(result, sentinel)
        run_mock.assert_called_once_with([transfer.DOCKER, "ps", "-q"], check=False)

    def test_atomic_json_writes_private_sorted_json_and_rejects_relative_paths(
        self,
    ) -> None:
        with self.assertRaisesRegex(transfer.VolumeTransferError, "must be absolute"):
            transfer.atomic_json(Path("relative.json"), {"x": 1})

        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            target = root / "nested" / "record.json"
            transfer.atomic_json(target, {"b": 2, "a": 1})
            self.assertEqual(
                json.loads(target.read_text(encoding="utf-8")),
                {"a": 1, "b": 2},
            )
            self.assertEqual(stat.S_IMODE(target.stat().st_mode), 0o600)
            self.assertEqual(
                target.read_text(encoding="utf-8"),
                '{\n  "a": 1,\n  "b": 2\n}\n',
            )

    def test_atomic_json_cleans_up_temporary_file_on_replace_failure(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            target = root / "record.json"
            with (
                mock.patch.object(
                    transfer.os, "replace", side_effect=OSError("disk full")
                ),
                self.assertRaisesRegex(OSError, "disk full"),
            ):
                transfer.atomic_json(target, {"state": "partial"})
            self.assertFalse(target.exists())
            self.assertEqual(list(root.iterdir()), [])

    def test_sha256_file_matches_hashlib(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "data.bin"
            payload = b"standing-volume-bytes" * 100
            path.write_bytes(payload)
            self.assertEqual(
                transfer.sha256_file(path),
                hashlib.sha256(payload).hexdigest(),
            )

    def test_exact_sha256_accepts_only_lowercase_64_hex_digests(self) -> None:
        valid = "0123456789abcdef" * 4
        self.assertEqual(transfer.exact_sha256(valid, "label"), valid)
        invalid_values: list[object] = [
            "",
            valid[:-1],
            valid.upper(),
            "g" * 64,
            123,
            None,
            b"a" * 64,
        ]
        for value in invalid_values:
            with (
                self.subTest(value=value),
                self.assertRaisesRegex(
                    transfer.VolumeTransferError,
                    "label is not a lowercase SHA-256",
                ),
            ):
                transfer.exact_sha256(value, "label")


class DockerInspectionCoverageTest(unittest.TestCase):
    def test_inspect_json_returns_empty_without_calling_docker(self) -> None:
        with mock.patch.object(transfer, "docker") as docker_mock:
            self.assertEqual(transfer.inspect_json("volume", []), [])
        docker_mock.assert_not_called()

    def test_inspect_json_parses_list_and_rejects_non_list(self) -> None:
        with mock.patch.object(
            transfer, "docker", return_value=completed(stdout='[{"Name": "v"}]')
        ) as docker_mock:
            self.assertEqual(transfer.inspect_json("volume", ["v"]), [{"Name": "v"}])
        docker_mock.assert_called_once_with("volume", "inspect", "v")

        with (
            mock.patch.object(
                transfer, "docker", return_value=completed(stdout='{"Name": "v"}')
            ),
            self.assertRaisesRegex(transfer.VolumeTransferError, "returned a non-list"),
        ):
            transfer.inspect_json("volume", ["v"])

    def test_volume_exists_uses_non_checking_inspect(self) -> None:
        with mock.patch.object(
            transfer, "docker", return_value=completed(returncode=0)
        ) as docker_mock:
            self.assertTrue(transfer.volume_exists("vol"))
        docker_mock.assert_called_once_with("volume", "inspect", "vol", check=False)
        with mock.patch.object(
            transfer, "docker", return_value=completed(returncode=1)
        ):
            self.assertFalse(transfer.volume_exists("vol"))

    def test_volume_consumers_filters_mounts_and_normalizes_fields(self) -> None:
        names = {"v-one", "v-two"}
        containers = [
            {
                "Id": "cid1",
                "Name": "/alpha",
                "State": {"Running": True},
                "Mounts": [
                    {"Type": "volume", "Name": "v-two"},
                    {"Type": "bind", "Name": "v-one"},
                    {"Type": "volume", "Name": "v-one"},
                    {"Type": "volume", "Name": "unrelated"},
                ],
            },
            {
                "Id": "cid2",
                "Name": "/beta",
                "State": {"Running": True},
                "Mounts": [{"Type": "bind", "Name": "v-one"}],
            },
            {
                "Id": "cid3",
                "Name": "/gamma",
                "Mounts": [{"Type": "volume", "Name": "v-two"}],
            },
            {
                "Mounts": [{"Type": "volume", "Name": "v-one"}],
            },
        ]
        calls: list[tuple[str, ...]] = []

        def fake_docker(*args: str) -> subprocess.CompletedProcess[str]:
            calls.append(args)
            if args == ("ps", "-aq"):
                return completed(stdout="cid1 cid2 cid3 cid4\n")
            self.assertEqual(args[:2], ("container", "inspect"))
            self.assertEqual(args[2:], ("cid1", "cid2", "cid3", "cid4"))
            return completed(stdout=json.dumps(containers))

        with mock.patch.object(transfer, "docker", side_effect=fake_docker):
            consumers = transfer.volume_consumers(names)

        self.assertEqual(
            consumers,
            [
                {
                    "id": "cid1",
                    "name": "alpha",
                    "running": True,
                    "volumes": ["v-one", "v-two"],
                },
                {
                    "id": "cid3",
                    "name": "gamma",
                    "running": False,
                    "volumes": ["v-two"],
                },
                {
                    "id": "",
                    "name": "",
                    "running": False,
                    "volumes": ["v-one"],
                },
            ],
        )
        self.assertEqual(
            calls,
            [("ps", "-aq"), ("container", "inspect", "cid1", "cid2", "cid3", "cid4")],
        )

    def test_running_project_containers_filters_by_compose_project(self) -> None:
        with mock.patch.object(
            transfer, "docker", return_value=completed(stdout="one\ntwo\n")
        ) as docker_mock:
            names = transfer.running_project_containers()
        self.assertEqual(names, ["one", "two"])
        docker_mock.assert_called_once_with(
            "ps",
            "--filter",
            "label=com.docker.compose.project=wikijump-standing",
            "--format",
            "{{.Names}}",
        )

        with mock.patch.object(
            transfer, "docker", return_value=completed(stdout="")
        ) as docker_mock:
            self.assertEqual(transfer.running_project_containers("custom"), [])
        docker_mock.assert_called_once_with(
            "ps",
            "--filter",
            "label=com.docker.compose.project=custom",
            "--format",
            "{{.Names}}",
        )


class HelperImageCoverageTest(unittest.TestCase):
    def _fake_docker(
        self,
        *,
        container_inspect: object = None,
        image_inspect: object = None,
        tar_version: str = "tar (GNU tar) 1.35\n",
    ):
        calls: list[tuple[str, ...]] = []

        def fake(*args: str, **kwargs: object) -> subprocess.CompletedProcess[str]:
            calls.append(args)
            if args[:2] == ("container", "inspect"):
                return completed(stdout=json.dumps(container_inspect))
            if args[:2] == ("image", "inspect"):
                return completed(stdout=json.dumps(image_inspect))
            if args[:1] == ("run",):
                return completed(stdout=tar_version)
            raise AssertionError(f"unexpected docker invocation: {args}")

        return fake, calls

    def test_explicit_helper_image_skips_container_inspection(self) -> None:
        image_id = "sha256:" + "e" * 64
        fake, calls = self._fake_docker(image_inspect=[{"Id": image_id}])
        with mock.patch.object(transfer, "docker", side_effect=fake):
            resolved = transfer.resolve_helper_image("node:26")
        self.assertEqual(resolved, image_id)
        self.assertEqual(
            calls,
            [
                ("image", "inspect", "node:26"),
                (
                    "run",
                    "--rm",
                    "--pull=never",
                    "--network=none",
                    "--entrypoint",
                    "tar",
                    image_id,
                    "--version",
                ),
            ],
        )

    def test_default_helper_image_resolves_from_default_container(self) -> None:
        image_id = "sha256:" + "d" * 64
        fake, calls = self._fake_docker(
            container_inspect=[{"Image": "node:26"}],
            image_inspect=[{"Id": image_id}],
        )
        with mock.patch.object(transfer, "docker", side_effect=fake):
            resolved = transfer.resolve_helper_image(None)
        self.assertEqual(resolved, image_id)
        self.assertEqual(
            calls[0],
            ("container", "inspect", transfer.DEFAULT_HELPER_CONTAINER),
        )
        self.assertEqual(calls[1], ("image", "inspect", "node:26"))

    def test_resolve_helper_image_rejects_unresolvable_references(self) -> None:
        cases = [
            ([], [], "cannot resolve helper image"),
            ([{"Image": ""}], [], "helper image reference is empty"),
            ([{"Image": "node:26"}], [], "helper image inspection failed"),
            ([{"Image": "node:26"}], [{"Id": 123}], "helper image inspection failed"),
            (
                [{"Image": "node:26"}],
                [{"Id": "sha256:" + "a" * 64}, {"Id": "x"}],
                "helper image inspection failed",
            ),
            (
                [{"Image": "node:26"}],
                [{"Id": "not-content-addressed"}],
                "not content-addressed",
            ),
        ]
        for container_inspect, image_inspect, pattern in cases:
            with self.subTest(pattern=pattern, image_inspect=image_inspect):
                fake, _ = self._fake_docker(
                    container_inspect=container_inspect,
                    image_inspect=image_inspect,
                )
                with (
                    mock.patch.object(transfer, "docker", side_effect=fake),
                    self.assertRaisesRegex(transfer.VolumeTransferError, pattern),
                ):
                    transfer.resolve_helper_image(None)

    def test_resolve_helper_image_requires_gnu_tar(self) -> None:
        image_id = "sha256:" + "e" * 64
        fake, _ = self._fake_docker(
            image_inspect=[{"Id": image_id}],
            tar_version="bsdtar 3.7.0\n",
        )
        with (
            mock.patch.object(transfer, "docker", side_effect=fake),
            self.assertRaisesRegex(
                transfer.VolumeTransferError, "must provide GNU tar"
            ),
        ):
            transfer.resolve_helper_image("node:26")


class HelperRunCoverageTest(unittest.TestCase):
    def test_helper_run_builds_read_only_and_writable_mounts(self) -> None:
        with mock.patch.object(
            transfer, "docker", return_value=completed(stdout="script out\n")
        ) as docker_mock:
            output = transfer.helper_run(
                "sha256:" + "f" * 64,
                "set -eu\necho hi",
                [
                    ("source-vol", "/source", True),
                    ("dest-vol", "/destination", False),
                ],
            )
        self.assertEqual(output, "script out\n")
        docker_mock.assert_called_once_with(
            "run",
            "--rm",
            "--pull=never",
            "--network=none",
            "--user",
            "0:0",
            "--entrypoint",
            "sh",
            "--volume",
            "source-vol:/source:ro",
            "--volume",
            "dest-vol:/destination",
            "sha256:" + "f" * 64,
            "-ceu",
            "set -eu\necho hi",
        )

    def test_tree_digest_parses_digest_and_counters(self) -> None:
        raw = f"{'a' * 64}\t15\t4096\n"
        with mock.patch.object(transfer, "helper_run", return_value=raw) as helper_mock:
            result = transfer.tree_digest("image", "volume")
        self.assertEqual(
            result,
            {
                "tree_sha256": "a" * 64,
                "entries": 15,
                "logical_file_bytes": 4096,
            },
        )
        helper_mock.assert_called_once_with(
            "image", transfer.TREE_DIGEST_SCRIPT, [("volume", "/volume", True)]
        )

    def test_tree_digest_rejects_malformed_output(self) -> None:
        cases = [
            ("only-one-part", "invalid tree digest output"),
            (f"{'a' * 64}\t1", "invalid tree digest output"),
            (f"{'a' * 64}\t1\t2\t3", "invalid tree digest output"),
            (f"{'A' * 64}\t1\t2", "not a lowercase SHA-256"),
            ("short\t1\t2", "not a lowercase SHA-256"),
            (f"{'a' * 64}\tnotanint\t2", "invalid tree counters"),
            (f"{'a' * 64}\t1\t2.5", "invalid tree counters"),
        ]
        for raw, pattern in cases:
            with (
                self.subTest(raw=raw),
                mock.patch.object(transfer, "helper_run", return_value=raw),
                self.assertRaisesRegex(transfer.VolumeTransferError, pattern),
            ):
                transfer.tree_digest("image", "volume")

    def test_copy_volume_mounts_source_read_only_and_destination_writable(
        self,
    ) -> None:
        with mock.patch.object(transfer, "helper_run") as helper_mock:
            transfer.copy_volume("image", "legacy", "durable")
        helper_mock.assert_called_once_with(
            "image",
            transfer.COPY_SCRIPT,
            [("legacy", "/source", True), ("durable", "/destination", False)],
        )


class VolumeCreationCoverageTest(unittest.TestCase):
    def test_create_durable_volume_creates_labelled_volume(self) -> None:
        durable = transfer.DURABLE_VOLUMES["database"]
        with (
            mock.patch.object(transfer, "volume_exists", return_value=False),
            mock.patch.object(
                transfer, "docker", return_value=completed(stdout=durable + "\n")
            ) as docker_mock,
        ):
            created = transfer.create_durable_volume("database", replace=False)
        self.assertEqual(created, durable)
        docker_mock.assert_called_once_with(
            "volume",
            "create",
            "--label",
            "com.rokurolize.wikijump.owner=standing-runtime",
            "--label",
            "com.rokurolize.wikijump.role=database",
            "--label",
            "com.rokurolize.wikijump.migrated_from="
            + transfer.LEGACY_VOLUMES["database"],
            durable,
        )

    def test_create_durable_volume_refuses_existing_without_replace(self) -> None:
        with (
            mock.patch.object(transfer, "volume_exists", return_value=True),
            mock.patch.object(transfer, "docker") as docker_mock,
            self.assertRaisesRegex(
                transfer.VolumeTransferError, "destination volume already exists"
            ),
        ):
            transfer.create_durable_volume("files", replace=False)
        docker_mock.assert_not_called()

    def test_create_durable_volume_replaces_unreferenced_volume(self) -> None:
        durable = transfer.DURABLE_VOLUMES["cache"]
        with (
            mock.patch.object(transfer, "volume_exists", return_value=True),
            mock.patch.object(
                transfer, "volume_consumers", return_value=[]
            ) as consumers_mock,
            mock.patch.object(
                transfer, "docker", return_value=completed(stdout=durable)
            ) as docker_mock,
        ):
            created = transfer.create_durable_volume("cache", replace=True)
        self.assertEqual(created, durable)
        consumers_mock.assert_called_once_with({durable})
        self.assertEqual(
            docker_mock.call_args_list[0], mock.call("volume", "rm", durable)
        )
        self.assertEqual(docker_mock.call_args_list[1].args[0:2], ("volume", "create"))

    def test_create_durable_volume_refuses_replacing_consumed_volume(self) -> None:
        with (
            mock.patch.object(transfer, "volume_exists", return_value=True),
            mock.patch.object(
                transfer,
                "volume_consumers",
                return_value=[{"name": "container", "running": True}],
            ),
            mock.patch.object(transfer, "docker") as docker_mock,
            self.assertRaisesRegex(
                transfer.VolumeTransferError, "referenced by containers"
            ),
        ):
            transfer.create_durable_volume("database", replace=True)
        docker_mock.assert_not_called()

    def test_create_durable_volume_rejects_unexpected_docker_names(self) -> None:
        with (
            mock.patch.object(transfer, "volume_exists", return_value=False),
            mock.patch.object(
                transfer, "docker", return_value=completed(stdout="other\n")
            ),
            self.assertRaisesRegex(
                transfer.VolumeTransferError, "unexpected volume name"
            ),
        ):
            transfer.create_durable_volume("database", replace=False)

    def test_create_restored_volume_labels_optional_restored_from(self) -> None:
        volume = "restore-test-wikijump-standing-files-data"
        with (
            mock.patch.object(transfer, "volume_exists", return_value=False),
            mock.patch.object(
                transfer, "docker", return_value=completed(stdout=volume + "\n")
            ) as docker_mock,
        ):
            created = transfer.create_restored_volume(
                "files", volume, restored_from="wikijump-standing-files-data"
            )
        self.assertEqual(created, volume)
        docker_mock.assert_called_once_with(
            "volume",
            "create",
            "--label",
            "com.rokurolize.wikijump.owner=standing-runtime",
            "--label",
            "com.rokurolize.wikijump.role=files",
            "--label",
            "com.rokurolize.wikijump.restored_from=wikijump-standing-files-data",
            volume,
        )

        with (
            mock.patch.object(transfer, "volume_exists", return_value=False),
            mock.patch.object(
                transfer, "docker", return_value=completed(stdout=volume)
            ) as docker_mock,
        ):
            transfer.create_restored_volume("files", volume)
        self.assertNotIn(
            "com.rokurolize.wikijump.restored_from=wikijump-standing-files-data",
            docker_mock.call_args.args,
        )

    def test_create_restored_volume_rejects_existing_and_unexpected_names(
        self,
    ) -> None:
        with (
            mock.patch.object(transfer, "volume_exists", return_value=True),
            self.assertRaisesRegex(
                transfer.VolumeTransferError, "restore destination already exists"
            ),
        ):
            transfer.create_restored_volume("files", "vol")

        with (
            mock.patch.object(transfer, "volume_exists", return_value=False),
            mock.patch.object(
                transfer, "docker", return_value=completed(stdout="wrong")
            ),
            self.assertRaisesRegex(
                transfer.VolumeTransferError, "unexpected volume name"
            ),
        ):
            transfer.create_restored_volume("files", "vol")

    def test_require_quiesced_reports_running_containers(self) -> None:
        with mock.patch.object(transfer, "running_project_containers", return_value=[]):
            transfer.require_quiesced()
        with (
            mock.patch.object(
                transfer,
                "running_project_containers",
                return_value=[
                    "wikijump-standing-deepwell-1",
                    "wikijump-standing-caddy-1",
                ],
            ),
            self.assertRaisesRegex(
                transfer.VolumeTransferError,
                "wikijump-standing-deepwell-1, wikijump-standing-caddy-1",
            ),
        ):
            transfer.require_quiesced()


class MigrationCoverageTest(unittest.TestCase):
    def test_load_migration_record_rejects_invalid_records(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            record = root / "migration.json"

            def assert_rejected(
                mutate,
                pattern: str,
            ) -> None:
                value = verified_record()
                mutate(value)
                record.write_text(json.dumps(value), encoding="utf-8")
                with self.assertRaisesRegex(transfer.VolumeTransferError, pattern):
                    transfer.load_migration_record(record)

            assert_rejected(lambda v: v.update(schema="other"), "not verified")
            assert_rejected(lambda v: v.update(status="failed"), "not verified")
            assert_rejected(lambda v: v.update(roles="oops"), "incomplete")
            assert_rejected(lambda v: v.update(roles=v["roles"][:2]), "incomplete")
            assert_rejected(
                lambda v: v["roles"].__setitem__(0, "not-a-dict"),
                "non-canonical",
            )
            assert_rejected(
                lambda v: v["roles"][0].update(role="duplicate"),
                "non-canonical",
            )
            assert_rejected(
                lambda v: v["roles"][0].update(legacy_volume="wrong"),
                "legacy name drift for database",
            )
            assert_rejected(
                lambda v: v["roles"][1].update(durable_volume="wrong"),
                "durable name drift for files",
            )
            assert_rejected(
                lambda v: v["roles"][0].update(source_before="not-a-dict"),
                "digest mismatch for database",
            )
            assert_rejected(
                lambda v: v["roles"][2]["source_after"].update(entries=13),
                "digest mismatch for cache",
            )
            assert_rejected(
                lambda v: v["roles"][2]["destination_after"].update(entries=13),
                "digest mismatch for cache",
            )
            assert_rejected(
                lambda v: [
                    v["roles"][0][key].update(tree_sha256="A" * 64)
                    for key in ("source_before", "source_after", "destination_after")
                ],
                "database source tree is not a lowercase SHA-256",
            )

    def test_migrate_refuses_existing_record(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            record = Path(temporary).resolve() / "migration.json"
            record.write_text("{}", encoding="utf-8")
            with (
                mock.patch.object(transfer, "require_quiesced") as quiesced_mock,
                mock.patch.object(transfer, "volume_exists") as exists_mock,
                self.assertRaisesRegex(
                    transfer.VolumeTransferError, "migration record already exists"
                ),
            ):
                transfer.migrate(
                    Namespace(
                        record=record,
                        helper_image=None,
                        replace_destinations=False,
                    )
                )
            quiesced_mock.assert_not_called()
            exists_mock.assert_not_called()

    def test_migrate_reports_missing_legacy_volumes_before_helper_resolution(
        self,
    ) -> None:
        missing = transfer.LEGACY_VOLUMES["files"]
        with tempfile.TemporaryDirectory() as temporary:
            record = Path(temporary).resolve() / "migration.json"
            with (
                mock.patch.object(transfer, "require_quiesced"),
                mock.patch.object(
                    transfer,
                    "volume_exists",
                    side_effect=lambda name: name != missing,
                ),
                mock.patch.object(transfer, "resolve_helper_image") as helper_mock,
                self.assertRaisesRegex(
                    transfer.VolumeTransferError,
                    "legacy standing volume\\(s\\) missing: " + missing,
                ),
            ):
                transfer.migrate(
                    Namespace(
                        record=record,
                        helper_image=None,
                        replace_destinations=False,
                    )
                )
            helper_mock.assert_not_called()
            self.assertFalse(record.exists())

    def test_migrate_fails_when_legacy_source_changes_during_copy(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            record = Path(temporary).resolve() / "migration.json"
            created: list[str] = []
            with (
                mock.patch.object(transfer, "require_quiesced"),
                mock.patch.object(transfer, "volume_exists", return_value=True),
                mock.patch.object(
                    transfer, "resolve_helper_image", return_value="sha256:" + "f" * 64
                ),
                mock.patch.object(
                    transfer,
                    "create_durable_volume",
                    side_effect=lambda role, replace: (
                        created.append(transfer.DURABLE_VOLUMES[role])
                        or transfer.DURABLE_VOLUMES[role]
                    ),
                ),
                mock.patch.object(transfer, "copy_volume"),
                mock.patch.object(
                    transfer,
                    "tree_digest",
                    side_effect=[digest("a"), digest("a"), digest("b")],
                ),
                self.assertRaisesRegex(
                    transfer.VolumeTransferError,
                    "legacy source changed while copying database",
                ),
            ):
                transfer.migrate(
                    Namespace(
                        record=record,
                        helper_image=None,
                        replace_destinations=False,
                    )
                )
            value = json.loads(record.read_text(encoding="utf-8"))
            self.assertEqual(value["status"], "failed")
            self.assertEqual(value["created_destinations"], created)
            self.assertIn("legacy source changed", value["error"])

    def test_migrate_fails_when_destination_digest_differs(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            record = Path(temporary).resolve() / "migration.json"
            with (
                mock.patch.object(transfer, "require_quiesced"),
                mock.patch.object(transfer, "volume_exists", return_value=True),
                mock.patch.object(
                    transfer, "resolve_helper_image", return_value="sha256:" + "f" * 64
                ),
                mock.patch.object(
                    transfer,
                    "create_durable_volume",
                    side_effect=lambda role, replace: transfer.DURABLE_VOLUMES[role],
                ),
                mock.patch.object(transfer, "copy_volume"),
                mock.patch.object(
                    transfer,
                    "tree_digest",
                    side_effect=[digest("a"), digest("b"), digest("a")],
                ),
                self.assertRaisesRegex(
                    transfer.VolumeTransferError,
                    "destination verification failed for database",
                ),
            ):
                transfer.migrate(
                    Namespace(
                        record=record,
                        helper_image=None,
                        replace_destinations=False,
                    )
                )
            value = json.loads(record.read_text(encoding="utf-8"))
            self.assertEqual(value["status"], "failed")


class RuntimeBindingCoverageTest(unittest.TestCase):
    def _write_runtime_home(self, root: Path, *, identity: object) -> None:
        (root / "compose.yaml").write_text(
            "\n".join(transfer.DURABLE_VOLUMES.values()), encoding="utf-8"
        )
        (root / "identity.json").write_text(json.dumps(identity), encoding="utf-8")

    def test_binding_requires_compose_and_identity_files(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            with self.assertRaisesRegex(
                transfer.VolumeTransferError, "compose.yaml and identity.json"
            ):
                transfer.bind_runtime_home_to_durable_volumes(
                    root, migration_receipt_sha256="a" * 64
                )
            (root / "compose.yaml").write_text("", encoding="utf-8")
            with self.assertRaisesRegex(
                transfer.VolumeTransferError, "compose.yaml and identity.json"
            ):
                transfer.bind_runtime_home_to_durable_volumes(
                    root, migration_receipt_sha256="a" * 64
                )

    def test_binding_rejects_missing_durable_volumes_in_compose(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            (root / "compose.yaml").write_text(
                "\n".join(list(transfer.DURABLE_VOLUMES.values())[:-1]),
                encoding="utf-8",
            )
            (root / "identity.json").write_text(
                json.dumps(
                    {
                        "project_name": transfer.PROJECT_NAME,
                        "persistent_volumes": [
                            *transfer.LEGACY_VOLUMES.values(),
                            *transfer.CADDY_VOLUMES,
                        ],
                    }
                ),
                encoding="utf-8",
            )
            with self.assertRaisesRegex(
                transfer.VolumeTransferError,
                "missing durable volume\\(s\\): wikijump-standing-cache-data",
            ):
                transfer.bind_runtime_home_to_durable_volumes(
                    root, migration_receipt_sha256="a" * 64
                )

    def test_binding_validates_identity_project_volume_set_and_receipt(
        self,
    ) -> None:
        legacy_volumes = [*transfer.LEGACY_VOLUMES.values(), *transfer.CADDY_VOLUMES]
        cases = [
            (["not-a-dict"], "does not name the standing project"),
            (
                {"project_name": "other", "persistent_volumes": legacy_volumes},
                "does not name the standing project",
            ),
            (
                {
                    "project_name": transfer.PROJECT_NAME,
                    "persistent_volumes": ["wrong"],
                },
                "neither legacy nor durable",
            ),
            (
                {
                    "project_name": transfer.PROJECT_NAME,
                    "persistent_volumes": legacy_volumes,
                },
                "not a lowercase SHA-256",
            ),
        ]
        for identity, pattern in cases:
            with (
                self.subTest(pattern=pattern, identity=identity),
                tempfile.TemporaryDirectory() as temporary,
            ):
                root = Path(temporary).resolve()
                self._write_runtime_home(root, identity=identity)
                receipt = "A" * 64 if "SHA-256" in pattern else "a" * 64
                with self.assertRaisesRegex(transfer.VolumeTransferError, pattern):
                    transfer.bind_runtime_home_to_durable_volumes(
                        root, migration_receipt_sha256=receipt
                    )

    def test_binding_preserves_other_fields_and_reports_identity_hash(
        self,
    ) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            self._write_runtime_home(
                root,
                identity={
                    "project_name": transfer.PROJECT_NAME,
                    "persistent_volumes": list(transfer.PERSISTENT_VOLUMES),
                    "extra": {"kept": True},
                },
            )
            result = transfer.bind_runtime_home_to_durable_volumes(
                root, migration_receipt_sha256="b" * 64
            )
            identity_path = root / "identity.json"
            identity = json.loads(identity_path.read_text(encoding="utf-8"))
            self.assertEqual(identity["extra"], {"kept": True})
            self.assertEqual(
                identity["volume_migration"],
                {
                    "schema": transfer.SCHEMA,
                    "receipt_sha256": "b" * 64,
                },
            )
            self.assertEqual(result["runtime_home"], str(root))
            self.assertEqual(result["identity_path"], str(identity_path))
            self.assertEqual(
                result["identity_sha256"], transfer.sha256_file(identity_path)
            )
            self.assertEqual(
                result["persistent_volumes"], list(transfer.PERSISTENT_VOLUMES)
            )


class PostCutoverCoverageTest(unittest.TestCase):
    def _runtime_names(self) -> list[str]:
        return [
            f"{transfer.PROJECT_NAME}-{role}-1"
            for role in (
                "database",
                "files",
                "cache",
                "deepwell",
                "framerail",
                "wws",
                "caddy",
            )
        ]

    def _durable_consumers(self) -> list[dict[str, object]]:
        return [
            {
                "id": f"cid-{role}",
                "name": f"{transfer.PROJECT_NAME}-{role}-1",
                "running": True,
                "volumes": [transfer.DURABLE_VOLUMES[role]],
            }
            for role in transfer.ROLES
        ]

    def test_post_cutover_requires_seven_running_containers(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            record = write_migration_record(root)
            output = root / "cutover.json"
            with (
                mock.patch.object(
                    transfer,
                    "running_project_containers",
                    return_value=self._runtime_names()[:6],
                ),
                self.assertRaisesRegex(
                    transfer.VolumeTransferError,
                    "expected seven running standing containers after cutover, found 6",
                ),
            ):
                transfer.post_cutover(Namespace(record=record, output=output))
            self.assertFalse(output.exists())

    def test_post_cutover_rejects_running_legacy_consumers(self) -> None:
        legacy_names = set(transfer.LEGACY_VOLUMES.values())
        durable_names = set(transfer.DURABLE_VOLUMES.values())

        def consumers(names: set[str]) -> list[dict[str, object]]:
            if names == legacy_names:
                return [
                    {
                        "name": "legacy-container",
                        "running": True,
                        "volumes": [transfer.LEGACY_VOLUMES["database"]],
                    }
                ]
            return self._durable_consumers()

        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            record = write_migration_record(root)
            with (
                mock.patch.object(
                    transfer,
                    "running_project_containers",
                    return_value=self._runtime_names(),
                ),
                mock.patch.object(transfer, "volume_consumers", side_effect=consumers),
                mock.patch.object(transfer, "volume_exists", return_value=True),
                self.assertRaisesRegex(
                    transfer.VolumeTransferError,
                    "still mount legacy standing volumes",
                ),
            ):
                transfer.post_cutover(
                    Namespace(record=record, output=root / "cutover.json")
                )
        self.assertNotEqual(durable_names, legacy_names)

    def test_post_cutover_requires_exclusive_durable_bindings_per_role(
        self,
    ) -> None:
        cases = [
            (
                [
                    item
                    for item in self._durable_consumers()
                    if item["name"] != f"{transfer.PROJECT_NAME}-cache-1"
                ],
                "active cache container is not bound exclusively",
            ),
            (
                [
                    (
                        {
                            **item,
                            "volumes": [
                                *item["volumes"],
                                transfer.DURABLE_VOLUMES["files"],
                            ],
                        }
                        if item["name"] == f"{transfer.PROJECT_NAME}-database-1"
                        else item
                    )
                    for item in self._durable_consumers()
                ],
                "active database container is not bound exclusively",
            ),
        ]
        for durable_consumers, pattern in cases:
            with (
                self.subTest(pattern=pattern),
                tempfile.TemporaryDirectory() as temporary,
            ):
                root = Path(temporary).resolve()
                record = write_migration_record(root)
                with (
                    mock.patch.object(
                        transfer,
                        "running_project_containers",
                        return_value=self._runtime_names(),
                    ),
                    mock.patch.object(
                        transfer,
                        "volume_consumers",
                        side_effect=lambda names, items=durable_consumers: (
                            items
                            if names == set(transfer.DURABLE_VOLUMES.values())
                            else []
                        ),
                    ),
                    mock.patch.object(transfer, "volume_exists", return_value=True),
                    self.assertRaisesRegex(transfer.VolumeTransferError, pattern),
                ):
                    transfer.post_cutover(
                        Namespace(record=record, output=root / "cutover.json")
                    )

    def test_post_cutover_requires_retained_legacy_volumes(self) -> None:
        missing = transfer.LEGACY_VOLUMES["files"]
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            record = write_migration_record(root)
            with (
                mock.patch.object(
                    transfer,
                    "running_project_containers",
                    return_value=self._runtime_names(),
                ),
                mock.patch.object(
                    transfer,
                    "volume_consumers",
                    side_effect=lambda names: (
                        self._durable_consumers()
                        if names == set(transfer.DURABLE_VOLUMES.values())
                        else []
                    ),
                ),
                mock.patch.object(
                    transfer,
                    "volume_exists",
                    side_effect=lambda name: name != missing,
                ),
                self.assertRaisesRegex(
                    transfer.VolumeTransferError,
                    "legacy rollback volume\\(s\\) disappeared before validation: "
                    + missing,
                ),
            ):
                transfer.post_cutover(
                    Namespace(record=record, output=root / "cutover.json")
                )

    def test_post_cutover_writes_record_and_binds_runtime_home(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            record = write_migration_record(root)
            output = root / "cutover.json"
            runtime_home = root / "runtime"
            runtime_home.mkdir()
            (runtime_home / "compose.yaml").write_text(
                "\n".join(transfer.DURABLE_VOLUMES.values()), encoding="utf-8"
            )
            (runtime_home / "identity.json").write_text(
                json.dumps(
                    {
                        "project_name": transfer.PROJECT_NAME,
                        "persistent_volumes": [
                            *transfer.LEGACY_VOLUMES.values(),
                            *transfer.CADDY_VOLUMES,
                        ],
                    }
                ),
                encoding="utf-8",
            )
            durable_consumers = [
                *self._durable_consumers(),
                {
                    "name": "stopped-extra",
                    "running": False,
                    "volumes": [transfer.DURABLE_VOLUMES["files"]],
                },
            ]
            running = self._runtime_names()
            with (
                mock.patch.object(
                    transfer, "running_project_containers", return_value=running
                ),
                mock.patch.object(
                    transfer,
                    "volume_consumers",
                    side_effect=lambda names: (
                        durable_consumers
                        if names == set(transfer.DURABLE_VOLUMES.values())
                        else []
                    ),
                ),
                mock.patch.object(transfer, "volume_exists", return_value=True),
            ):
                status = transfer.post_cutover(
                    Namespace(
                        record=record,
                        output=output,
                        runtime_home=runtime_home,
                    )
                )

            self.assertEqual(status, 0)
            value = json.loads(output.read_text(encoding="utf-8"))
            self.assertEqual(value["schema"], transfer.POST_CUTOVER_SCHEMA)
            self.assertEqual(value["status"], "pass")
            self.assertEqual(value["running_containers"], sorted(running))
            self.assertEqual(
                value["migration_receipt_sha256"], transfer.sha256_file(record)
            )
            self.assertEqual(value["migration"]["status"], "verified")
            self.assertEqual(value["active_durable_consumers"], durable_consumers)
            self.assertEqual(value["legacy_consumers"], [])
            self.assertTrue(value["legacy_retained"])
            self.assertEqual(
                value["runtime_binding"]["runtime_home"], str(runtime_home)
            )
            identity = json.loads(
                (runtime_home / "identity.json").read_text(encoding="utf-8")
            )
            self.assertEqual(
                identity["persistent_volumes"], list(transfer.PERSISTENT_VOLUMES)
            )


class ArchiveCoverageTest(unittest.TestCase):
    def test_require_archive_quiesced_checks_running_consumers(self) -> None:
        volumes = ["vol-a", "vol-b"]
        with mock.patch.object(
            transfer,
            "volume_consumers",
            return_value=[{"name": "stopped", "running": False}],
        ) as consumers_mock:
            transfer.require_archive_quiesced(volumes)
        consumers_mock.assert_called_once_with(set(volumes))

        with (
            mock.patch.object(
                transfer,
                "volume_consumers",
                return_value=[
                    {"name": "stopped", "running": False},
                    {"name": "running-a", "running": True},
                    {"name": "running-b", "running": True},
                ],
            ),
            self.assertRaisesRegex(
                transfer.VolumeTransferError,
                "running consumers: running-a, running-b",
            ),
        ):
            transfer.require_archive_quiesced(volumes)

    def test_stream_archive_writes_binary_output_for_tar_and_gzip(self) -> None:
        for gzip, flag in ((False, "-cf"), (True, "-czf")):
            with self.subTest(gzip=gzip), tempfile.TemporaryDirectory() as temporary:
                output = Path(temporary) / "archive.tar"
                seen: list[list[str]] = []

                def fake_run(
                    args: list[str],
                    *,
                    sink: list[list[str]] = seen,
                    **kwargs: object,
                ) -> object:
                    sink.append(args)
                    stream = kwargs["stdout"]
                    stream.write(b"archive-bytes")
                    self.assertEqual(kwargs["text"], False)
                    return completed()

                with mock.patch.object(transfer, "run", side_effect=fake_run):
                    transfer.stream_archive(
                        "sha256:" + "f" * 64,
                        "volume-name",
                        output,
                        gzip=gzip,
                    )
                self.assertEqual(output.read_bytes(), b"archive-bytes")
                self.assertEqual(
                    seen[0],
                    [
                        transfer.DOCKER,
                        "run",
                        "--rm",
                        "--pull=never",
                        "--network=none",
                        "--user",
                        "0:0",
                        "--entrypoint",
                        "tar",
                        "--volume",
                        "volume-name:/volume:ro",
                        "sha256:" + "f" * 64,
                        "--numeric-owner",
                        "--acls",
                        "--xattrs",
                        "--sparse",
                        "-C",
                        "/volume",
                        flag,
                        "-",
                        ".",
                    ],
                )

    def test_stream_archive_deletes_partial_output_on_failure(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            output = Path(temporary) / "archive.tar"

            def failing_run(args: list[str], **kwargs: object) -> object:
                kwargs["stdout"].write(b"partial")
                raise transfer.VolumeTransferError("tar failed")

            with (
                mock.patch.object(transfer, "run", side_effect=failing_run),
                self.assertRaisesRegex(transfer.VolumeTransferError, "tar failed"),
            ):
                transfer.stream_archive("image", "volume", output, gzip=False)
            self.assertFalse(output.exists())

    def test_stream_archive_refuses_overwriting_existing_output(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            output = Path(temporary) / "archive.tar"
            output.write_bytes(b"existing")
            with (
                mock.patch.object(transfer, "run") as run_mock,
                self.assertRaises(FileExistsError),
            ):
                transfer.stream_archive("image", "volume", output, gzip=False)
            run_mock.assert_not_called()
            self.assertEqual(output.read_bytes(), b"existing")

    def test_backup_refuses_non_empty_output_directory(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "archive"
            root.mkdir()
            (root / "existing.txt").write_text("x", encoding="utf-8")
            with (
                mock.patch.object(transfer, "resolve_helper_image") as helper_mock,
                self.assertRaisesRegex(
                    transfer.VolumeTransferError,
                    "archive output directory is not empty",
                ),
            ):
                transfer.backup(
                    Namespace(
                        output_dir=root,
                        helper_image=None,
                        gzip=False,
                    )
                )
            helper_mock.assert_not_called()

    def test_backup_reports_missing_volumes_before_quiesce_check(self) -> None:
        missing = transfer.ARCHIVE_VOLUMES["caddy-config"]
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "archive"
            with (
                mock.patch.object(
                    transfer, "resolve_helper_image", return_value="sha256:" + "f" * 64
                ),
                mock.patch.object(
                    transfer,
                    "volume_exists",
                    side_effect=lambda name: name != missing,
                ),
                mock.patch.object(
                    transfer, "require_archive_quiesced"
                ) as quiesced_mock,
                self.assertRaisesRegex(
                    transfer.VolumeTransferError,
                    "durable standing volume\\(s\\) missing: " + missing,
                ),
            ):
                transfer.backup(
                    Namespace(
                        output_dir=root,
                        helper_image=None,
                        gzip=False,
                    )
                )
            quiesced_mock.assert_not_called()
            self.assertTrue(root.is_dir())

    def test_backup_fails_when_any_archive_volume_has_running_consumer(
        self,
    ) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "archive"
            with (
                mock.patch.object(
                    transfer, "resolve_helper_image", return_value="sha256:" + "f" * 64
                ),
                mock.patch.object(transfer, "volume_exists", return_value=True),
                mock.patch.object(
                    transfer,
                    "volume_consumers",
                    return_value=[{"name": "active", "running": True}],
                ),
                self.assertRaisesRegex(
                    transfer.VolumeTransferError, "running consumers: active"
                ),
            ):
                transfer.backup(
                    Namespace(
                        output_dir=root,
                        helper_image=None,
                        gzip=False,
                    )
                )
            self.assertFalse((root / "manifest.json").exists())

    def test_backup_seals_manifest_for_all_archive_roles(self) -> None:
        for gzip, suffix, compression in (
            (False, ".tar", "none"),
            (True, ".tar.gz", "gzip"),
        ):
            with self.subTest(gzip=gzip), tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary) / "archive"
                archives: list[tuple[str, Path, bool]] = []

                def fake_stream(
                    image: str,
                    volume: str,
                    output: Path,
                    *,
                    gzip: bool,
                    sink: list[tuple[str, Path, bool]] = archives,
                ) -> None:
                    sink.append((volume, output, gzip))
                    output.write_bytes(b"archive:" + output.name.encode())

                def fake_tree(image: str, volume: str) -> dict[str, object]:
                    role = next(
                        role
                        for role in transfer.ARCHIVE_ROLES
                        if transfer.ARCHIVE_VOLUMES[role] == volume
                    )
                    return digest(role[0])

                with (
                    mock.patch.object(
                        transfer,
                        "resolve_helper_image",
                        return_value="sha256:" + "f" * 64,
                    ),
                    mock.patch.object(transfer, "volume_exists", return_value=True),
                    mock.patch.object(
                        transfer, "require_archive_quiesced"
                    ) as quiesced_mock,
                    mock.patch.object(transfer, "tree_digest", side_effect=fake_tree),
                    mock.patch.object(
                        transfer, "stream_archive", side_effect=fake_stream
                    ),
                ):
                    stdout = io.StringIO()
                    with contextlib.redirect_stdout(stdout):
                        status = transfer.backup(
                            Namespace(
                                output_dir=root,
                                helper_image=None,
                                gzip=gzip,
                            )
                        )
                self.assertEqual(status, 0)
                self.assertEqual(
                    json.loads(stdout.getvalue()),
                    {
                        "status": "sealed",
                        "manifest": str((root / "manifest.json").resolve()),
                    },
                )
                self.assertEqual(stat.S_IMODE(root.stat().st_mode), 0o700)
                quiesced_mock.assert_called_once_with(
                    [transfer.ARCHIVE_VOLUMES[role] for role in transfer.ARCHIVE_ROLES]
                )
                manifest = json.loads(
                    (root / "manifest.json").read_text(encoding="utf-8")
                )
                self.assertEqual(manifest["schema"], transfer.ARCHIVE_SCHEMA)
                self.assertEqual(manifest["status"], "sealed")
                self.assertEqual(manifest["project"], transfer.PROJECT_NAME)
                self.assertEqual(manifest["helper_image"], "sha256:" + "f" * 64)
                self.assertEqual(
                    [row["role"] for row in manifest["roles"]],
                    list(transfer.ARCHIVE_ROLES),
                )
                for row in manifest["roles"]:
                    role = row["role"]
                    archive = root / f"{role}{suffix}"
                    self.assertEqual(row["volume"], transfer.ARCHIVE_VOLUMES[role])
                    self.assertEqual(row["tree"], digest(role[0]))
                    self.assertEqual(row["archive"], archive.name)
                    self.assertEqual(
                        row["archive_sha256"], transfer.sha256_file(archive)
                    )
                    self.assertEqual(row["archive_bytes"], archive.stat().st_size)
                    self.assertEqual(row["compression"], compression)
                self.assertEqual(
                    archives,
                    [
                        (
                            transfer.ARCHIVE_VOLUMES[role],
                            (root / f"{role}{suffix}").resolve(),
                            gzip,
                        )
                        for role in transfer.ARCHIVE_ROLES
                    ],
                )

    def test_extract_archive_uses_plain_tar_flag_and_reports_failures(
        self,
    ) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            archive = Path(temporary).resolve() / "database.tar"
            archive.write_bytes(b"placeholder")
            with mock.patch.object(
                transfer.subprocess,
                "run",
                return_value=mock.Mock(returncode=0, stderr=b""),
            ) as run_mock:
                transfer.extract_archive("image", "volume", archive, gzip=False)
            command = run_mock.call_args.args[0]
            self.assertEqual(command[-2:], ["-xf", "/archive/database.tar"])
            self.assertIn(f"{archive.parent}:/archive:ro", command)
            self.assertIn("volume:/volume", command)
            self.assertEqual(run_mock.call_args.kwargs["check"], False)

            with (
                mock.patch.object(
                    transfer.subprocess,
                    "run",
                    return_value=mock.Mock(
                        returncode=2, stderr=b"tar: bad\xffheader\n"
                    ),
                ),
                self.assertRaisesRegex(
                    transfer.VolumeTransferError,
                    "failed to restore volume: tar: bad",
                ),
            ):
                transfer.extract_archive("image", "volume", archive, gzip=True)


class RestoreCoverageTest(unittest.TestCase):
    def _archives(
        self, root: Path, compression: str = "none"
    ) -> list[dict[str, object]]:
        return [
            write_archive_row(root, role, compression=compression)
            for role in transfer.ARCHIVE_ROLES
        ]

    def test_restore_rejects_unsealed_manifests_and_bad_role_sets(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            manifest = root / "manifest.json"

            cases = [
                (
                    {
                        "schema": "other",
                        "status": "sealed",
                        "roles": self._archives(root),
                    },
                    "archive manifest is not sealed",
                ),
                (
                    {
                        "schema": transfer.ARCHIVE_SCHEMA,
                        "status": "draft",
                        "roles": self._archives(root),
                    },
                    "archive manifest is not sealed",
                ),
                (
                    {
                        "schema": transfer.ARCHIVE_SCHEMA,
                        "status": "sealed",
                        "roles": "oops",
                    },
                    "role set is incomplete",
                ),
                (
                    {
                        "schema": transfer.ARCHIVE_SCHEMA,
                        "status": "sealed",
                        "roles": [],
                    },
                    "role set is incomplete",
                ),
            ]
            rows = self._archives(root)
            cases.append(
                (
                    {
                        "schema": transfer.ARCHIVE_SCHEMA,
                        "status": "sealed",
                        "roles": rows[:-1] + [rows[0]],
                    },
                    "role set is non-canonical",
                )
            )
            cases.append(
                (
                    {
                        "schema": transfer.ARCHIVE_SCHEMA,
                        "status": "sealed",
                        "roles": ["not-a-dict", *rows[1:]],
                    },
                    "role set is non-canonical",
                )
            )
            for payload, pattern in cases:
                with self.subTest(pattern=pattern):
                    manifest.write_text(json.dumps(payload), encoding="utf-8")
                    with self.assertRaisesRegex(transfer.VolumeTransferError, pattern):
                        transfer.restore(
                            Namespace(
                                input_dir=root,
                                helper_image="image",
                                volume_prefix=None,
                            )
                        )

    def _assert_restore_rejected(
        self,
        root: Path,
        rows: list[dict[str, object]],
        pattern: str,
        *,
        prefix: str | None = None,
        existing: object = None,
    ) -> None:
        write_archive_manifest(root, rows)
        with (
            mock.patch.object(
                transfer, "resolve_helper_image", return_value="sha256:" + "f" * 64
            ),
            mock.patch.object(
                transfer,
                "volume_exists",
                side_effect=existing or (lambda name: False),
            ),
            self.assertRaisesRegex(transfer.VolumeTransferError, pattern),
        ):
            transfer.restore(
                Namespace(
                    input_dir=root,
                    helper_image="image",
                    volume_prefix=prefix,
                )
            )

    def test_restore_rejects_existing_destination_including_prefixed(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            rows = self._archives(root)
            self._assert_restore_rejected(
                root,
                rows,
                "restore destination already exists: "
                + transfer.ARCHIVE_VOLUMES["database"],
                existing=lambda name: name == transfer.ARCHIVE_VOLUMES["database"],
            )

            prefixed = "rehearsal-" + transfer.ARCHIVE_VOLUMES["files"]
            self._assert_restore_rejected(
                root,
                rows,
                "restore destination already exists: " + prefixed,
                prefix="rehearsal-",
                existing=lambda name: name == prefixed,
            )

    def test_restore_rejects_volume_name_drift_and_invalid_archive_path(
        self,
    ) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            rows = self._archives(root)
            rows[0]["volume"] = "other-volume"
            self._assert_restore_rejected(
                root, rows, "archive volume name drift for database"
            )

            rows = self._archives(root)
            rows[1]["archive"] = "missing-files.tar"
            self._assert_restore_rejected(
                root, rows, "archive file is missing or unsafe for files"
            )

            escape = root.parent / "escape.tar"
            escape.write_bytes(b"escape")
            rows = self._archives(root)
            rows[2]["archive"] = "../escape.tar"
            rows[2]["archive_sha256"] = transfer.sha256_file(escape)
            self._assert_restore_rejected(
                root, rows, "archive file is missing or unsafe for cache"
            )

    def test_restore_rejects_invalid_or_mismatched_archive_hashes(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            rows = self._archives(root)
            rows[0]["archive_sha256"] = "A" * 64
            self._assert_restore_rejected(
                root,
                rows,
                "database archive is not a lowercase SHA-256",
            )

            rows = self._archives(root)
            rows[0]["archive_sha256"] = "0" * 64
            self._assert_restore_rejected(
                root, rows, "archive SHA-256 mismatch for database"
            )

    def test_restore_rejects_tree_verification_mismatch(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            rows = self._archives(root)
            write_archive_manifest(root, rows)
            with (
                mock.patch.object(
                    transfer, "resolve_helper_image", return_value="sha256:" + "f" * 64
                ),
                mock.patch.object(transfer, "volume_exists", return_value=False),
                mock.patch.object(
                    transfer, "create_restored_volume", return_value="vol"
                ),
                mock.patch.object(transfer, "extract_archive"),
                mock.patch.object(transfer, "tree_digest", return_value=digest("z")),
                self.assertRaisesRegex(
                    transfer.VolumeTransferError,
                    "restored tree verification failed for database",
                ),
            ):
                transfer.restore(
                    Namespace(
                        input_dir=root,
                        helper_image="image",
                        volume_prefix=None,
                    )
                )

    def test_restore_without_prefix_restores_canonical_volumes(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            rows = self._archives(root)
            write_archive_manifest(root, rows)
            created: list[tuple[str, str, str | None]] = []
            extracted: list[tuple[str, str, bool]] = []

            def fake_create(
                role: str, volume: str, *, restored_from: str | None = None
            ) -> str:
                created.append((role, volume, restored_from))
                return volume

            def fake_extract(
                image: str, volume: str, archive: Path, *, gzip: bool
            ) -> None:
                extracted.append((volume, archive.name, gzip))

            with (
                mock.patch.object(
                    transfer, "resolve_helper_image", return_value="sha256:" + "f" * 64
                ),
                mock.patch.object(transfer, "volume_exists", return_value=False),
                mock.patch.object(
                    transfer, "create_restored_volume", side_effect=fake_create
                ),
                mock.patch.object(
                    transfer, "extract_archive", side_effect=fake_extract
                ),
                mock.patch.object(
                    transfer,
                    "tree_digest",
                    side_effect=lambda image, volume: digest(
                        next(
                            role[0]
                            for role in transfer.ARCHIVE_ROLES
                            if volume == transfer.ARCHIVE_VOLUMES[role]
                        )
                    ),
                ),
            ):
                stdout = io.StringIO()
                with contextlib.redirect_stdout(stdout):
                    status = transfer.restore(
                        Namespace(
                            input_dir=root,
                            helper_image="image",
                            volume_prefix=None,
                        )
                    )

            self.assertEqual(status, 0)
            self.assertEqual(
                created,
                [
                    (role, transfer.ARCHIVE_VOLUMES[role], None)
                    for role in transfer.ARCHIVE_ROLES
                ],
            )
            self.assertEqual(
                extracted,
                [
                    (
                        transfer.ARCHIVE_VOLUMES[role],
                        f"{role}.tar",
                        False,
                    )
                    for role in transfer.ARCHIVE_ROLES
                ],
            )
            self.assertEqual(
                json.loads(stdout.getvalue()),
                {
                    "status": "restored",
                    "manifest": str(root / "manifest.json"),
                    "volume_prefix": None,
                    "volumes": {
                        role: transfer.ARCHIVE_VOLUMES[role]
                        for role in transfer.ARCHIVE_ROLES
                    },
                },
            )


class ParserAndMainCoverageTest(unittest.TestCase):
    def test_parser_builds_each_subcommand_defaults(self) -> None:
        parsed = transfer.parser()

        migrate = parsed.parse_args(["migrate", "--record", "/tmp/r.json"])
        self.assertEqual(migrate.command, "migrate")
        self.assertEqual(migrate.record, Path("/tmp/r.json"))
        self.assertIsNone(migrate.helper_image)
        self.assertFalse(migrate.replace_destinations)
        self.assertIs(migrate.handler, transfer.migrate)

        cutover = parsed.parse_args(
            [
                "post-cutover",
                "--record",
                "/tmp/r.json",
                "--output",
                "/tmp/o.json",
                "--runtime-home",
                "/tmp/home",
            ]
        )
        self.assertEqual(cutover.record, Path("/tmp/r.json"))
        self.assertEqual(cutover.output, Path("/tmp/o.json"))
        self.assertEqual(cutover.runtime_home, Path("/tmp/home"))
        self.assertIs(cutover.handler, transfer.post_cutover)

        backup = parsed.parse_args(["backup", "--output-dir", "/tmp/archive", "--gzip"])
        self.assertEqual(backup.output_dir, Path("/tmp/archive"))
        self.assertTrue(backup.gzip)
        self.assertIsNone(backup.helper_image)
        self.assertIs(backup.handler, transfer.backup)

        restore = parsed.parse_args(
            [
                "restore",
                "--input-dir",
                "/tmp/archive",
                "--helper-image",
                "image",
                "--volume-prefix",
                "restore-",
            ]
        )
        self.assertEqual(restore.input_dir, Path("/tmp/archive"))
        self.assertEqual(restore.helper_image, "image")
        self.assertEqual(restore.volume_prefix, "restore-")
        self.assertIs(restore.handler, transfer.restore)

        with (
            contextlib.redirect_stderr(io.StringIO()),
            self.assertRaises(SystemExit),
        ):
            parsed.parse_args(["restore", "--input-dir", "/tmp/archive"])

    def test_main_returns_handler_status_and_prints_errors(self) -> None:
        def failing(_args: Namespace) -> int:
            raise transfer.VolumeTransferError("boom")

        fake_parser = mock.Mock()
        fake_parser.parse_args.return_value = Namespace(handler=failing)
        stderr = io.StringIO()
        with (
            mock.patch.object(transfer, "parser", return_value=fake_parser),
            contextlib.redirect_stderr(stderr),
        ):
            self.assertEqual(transfer.main(), 2)
        self.assertEqual(stderr.getvalue(), "error: boom\n")

        fake_parser.parse_args.return_value = Namespace(handler=lambda _args: 0)
        with mock.patch.object(transfer, "parser", return_value=fake_parser):
            self.assertEqual(transfer.main(), 0)

        fake_parser.parse_args.return_value = Namespace(handler=lambda _args: 7)
        with mock.patch.object(transfer, "parser", return_value=fake_parser):
            self.assertEqual(transfer.main(), 7)


if __name__ == "__main__":
    unittest.main()
