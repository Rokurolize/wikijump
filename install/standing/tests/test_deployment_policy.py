import json
import unittest
from pathlib import Path

import yaml

from install.standing import volume_contract

ROOT = Path(__file__).resolve().parents[3]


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


if __name__ == "__main__":
    unittest.main()
