import json
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

import yaml

from install.standing import refresh, volume_contract

ROOT = Path(__file__).resolve().parents[3]
DEEPWELL_JEMALLOC_CONF = "narenas:2,background_thread:true"


class DeploymentPolicyTest(unittest.TestCase):
    def test_durable_volume_contract_is_canonical(self) -> None:
        self.assertEqual(
            volume_contract.DURABLE_VOLUMES,
            {
                "database": "wikijump-standing-postgres-data",
                "files": "wikijump-standing-files-data",
                "cache": "wikijump-standing-cache-data",
            },
        )
        self.assertEqual(volume_contract.PROTECTED_VOLUMES, tuple(volume_contract.DURABLE_VOLUMES.values()))

    def test_active_compose_uses_only_durable_external_data_volumes(self) -> None:
        compose = yaml.safe_load((ROOT / "install/standing/compose.yaml").read_text())
        volumes = compose["volumes"]
        for name in volume_contract.PROTECTED_VOLUMES:
            self.assertIn(name, volumes)
            self.assertTrue(volumes[name].get("external"), name)
            self.assertEqual(volumes[name].get("name"), name)
        for legacy in volume_contract.LEGACY_VOLUMES.values():
            self.assertNotIn(legacy, volumes)
            for service in compose["services"].values():
                self.assertNotIn(legacy, json.dumps(service))

    def test_temporary_standing_resources_require_expiry_labels(self) -> None:
        compose = yaml.safe_load((ROOT / "install/standing/refresh.compose.yaml").read_text())
        self.assertGreaterEqual(len(compose["services"]), 1)
        for name, service in compose["services"].items():
            labels = service.get("labels", {})
            self.assertEqual(labels.get("com.rokurolize.wikijump.owner"), "standing-runtime", name)
            self.assertEqual(
                labels.get("com.rokurolize.wikijump.expiry"),
                "${STANDING_RESOURCE_EXPIRY:?STANDING_RESOURCE_EXPIRY is required}",
                name,
            )

    def test_promotion_entrypoint_enforces_clean_origin_develop_source(self) -> None:
        source = (ROOT / "install/standing/promote.py").read_text()
        self.assertIn('run("git", "-C", str(repository), "fetch", "--quiet", "origin", "develop")', source)
        self.assertIn('run("git", "-C", str(checkout), "status", "--porcelain", "--untracked-files=all")', source)
        self.assertIn('run("git", "-C", str(checkout), "checkout", "--quiet", "--detach", "origin/develop")', source)
        self.assertIn('os.execv(sys.executable, [sys.executable, str(own), *arguments])', source)
        self.assertIn('"STANDING_RESOURCE_EXPIRY": expiry', source)

    def test_branch_protection_verifier_covers_merge_constraints(self) -> None:
        script = (ROOT / "scripts/check-branch-protection.mjs").read_text()
        for invariant in (
            "enforce_admins?.enabled",
            "required_linear_history?.enabled",
            "allow_force_pushes?.enabled",
            "allow_deletions?.enabled",
        ):
            self.assertIn(invariant, script)

    def test_refresh_override_delivers_template_runtime_caps(self) -> None:
        template = yaml.safe_load((ROOT / "install/standing/compose.yaml").read_text())
        override = yaml.safe_load((ROOT / "install/standing/refresh.compose.yaml").read_text())
        caps = ("MALLOC_ARENA_MAX", "TOKIO_WORKER_THREADS")
        for service, variables in (("deepwell", (*caps, "_RJEM_MALLOC_CONF")), ("wws", caps)):
            template_env = template["services"][service]["environment"]
            override_env = override["services"][service]["environment"]
            for variable in variables:
                self.assertEqual(override_env[variable], template_env[variable], f"{service} {variable}")

    def test_every_deepwell_service_bounds_jemalloc(self) -> None:
        for path in (
            "install/standing/compose.yaml",
            "install/standing/refresh.compose.yaml",
            "install/local/docker-compose.yaml",
            "install/dev/docker-compose.yaml",
        ):
            with self.subTest(path=path):
                compose = yaml.safe_load((ROOT / path).read_text())
                environment = compose["services"]["deepwell"]["environment"]
                if isinstance(environment, list):
                    environment = dict(entry.split("=", 1) for entry in environment)
                self.assertEqual(environment.get("_RJEM_MALLOC_CONF"), DEEPWELL_JEMALLOC_CONF)

    def test_refresh_override_merges_over_old_schema_runtime_compose(self) -> None:
        docker = shutil.which("docker")
        if docker is None:
            self.skipTest("docker is not available")
        probe = subprocess.run([docker, "compose", "version"], capture_output=True, text=True)
        if probe.returncode != 0:
            self.skipTest("docker compose is not available")
        # The deployed runtime compose predates the template's current schema: 127.0.0.1 binds and literal credentials where the template uses [::1] and ${STANDING_*} interpolation, and no allocator or thread caps anywhere.
        old_schema = {
            "services": {
                "deepwell": {
                    "image": "deepwell:test",
                    "environment": {
                        "DATABASE_URL": "postgres://wikijump:placeholder@127.0.0.1:5432/wikijump",
                        "S3_ACCESS_KEY_ID": "literal-access-key",
                        "S3_CUSTOM_ENDPOINT": "http://127.0.0.1:9000",
                    },
                },
                "framerail": {"image": "framerail:test"},
                "wws": {
                    "image": "wws:test",
                    "environment": {
                        "DEEPWELL_URL": "http://127.0.0.1:2747",
                        "S3_ACCESS_KEY_ID": "literal-access-key",
                    },
                },
            }
        }
        with tempfile.TemporaryDirectory() as directory:
            home = Path(directory)
            (home / "compose.yaml").write_text(yaml.safe_dump(old_schema))
            (home / ".env").write_text("STANDING_RESOURCE_EXPIRY=2099-01-01T00:00:00Z\n")
            command = refresh.compose_command(
                home,
                "config",
                "--format",
                "json",
                override_file=ROOT / "install/standing/refresh.compose.yaml",
            )
            rendered = subprocess.run(command, capture_output=True, text=True, cwd=home)
            self.assertEqual(rendered.returncode, 0, rendered.stderr)
            merged = json.loads(rendered.stdout)
        for service in ("deepwell", "wws"):
            environment = merged["services"][service]["environment"]
            self.assertEqual(environment["MALLOC_ARENA_MAX"], "2", service)
            self.assertEqual(environment["TOKIO_WORKER_THREADS"], "2", service)
        deepwell = merged["services"]["deepwell"]["environment"]
        self.assertEqual(deepwell["_RJEM_MALLOC_CONF"], DEEPWELL_JEMALLOC_CONF)
        self.assertEqual(deepwell["DATABASE_URL"], "postgres://wikijump:placeholder@127.0.0.1:5432/wikijump")
        self.assertEqual(deepwell["S3_ACCESS_KEY_ID"], "literal-access-key")
        self.assertEqual(deepwell["S3_CUSTOM_ENDPOINT"], "http://127.0.0.1:9000")
        wws = merged["services"]["wws"]["environment"]
        self.assertEqual(wws["DEEPWELL_URL"], "http://127.0.0.1:2747")
        self.assertEqual(wws["S3_ACCESS_KEY_ID"], "literal-access-key")


if __name__ == "__main__":
    unittest.main()
