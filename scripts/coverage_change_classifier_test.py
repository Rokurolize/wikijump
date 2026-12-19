import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from scripts.coverage_change_classifier import (
    EXPECTED_MISSING,
    MEASURED,
    OUT_OF_SCOPE,
    Classifier,
    policy_errors,
    read_changes,
)

REPO_ROOT = Path(__file__).resolve().parents[1]
CONFIG = json.loads((REPO_ROOT / "scripts" / "coverage_change_classifier.json").read_text(encoding="utf-8"))


def change(status, path, previous_path=None):
    return {"status": status, "path": path, "previous_path": previous_path}


def classify(changes, event="pull_request", policy=None):
    if policy is None:
        policy = {"errors": policy_errors(CONFIG, REPO_ROOT)}
    return Classifier(CONFIG).classify(event, changes, base_sha="base", head_sha="head", policy=policy)


def expected_lanes(result):
    return {lane["id"] for lane in result["lanes"] if lane["expected"]}


class WikijumpConfigTest(unittest.TestCase):
    def test_backend_only_change_expects_deepwell_core(self):
        result = classify([change("modified", "deepwell/src/services/page/service.rs")])
        self.assertEqual(result["verdict"]["result"], "pass")
        self.assertEqual(expected_lanes(result), {"deepwell-core"})
        self.assertEqual(result["files"][0]["label"], MEASURED)

    def test_render_only_change_expects_deepwell_render(self):
        result = classify([change("modified", "deepwell/deepwell-render/src/lib.rs")])
        self.assertEqual(result["verdict"]["result"], "pass")
        self.assertEqual(expected_lanes(result), {"deepwell-render"})

    def test_mixed_backend_change_expects_both_deepwell_lanes(self):
        result = classify([
            change("modified", "deepwell/src/services/render/service.rs"),
            change("modified", "deepwell/deepwell-render/src/render.rs"),
        ])
        self.assertEqual(result["verdict"]["result"], "pass")
        self.assertEqual(expected_lanes(result), {"deepwell-core", "deepwell-render"})

    def test_frontend_change_expects_framerail_only(self):
        result = classify([change("modified", "framerail/src/lib/page.ts")])
        self.assertEqual(result["verdict"]["result"], "pass")
        self.assertEqual(expected_lanes(result), {"framerail"})

    def test_framerail_test_change_is_out_of_scope(self):
        result = classify([change("modified", "framerail/tests/translate-hub.test.ts")])
        self.assertEqual(result["verdict"]["result"], "pass")
        self.assertEqual(expected_lanes(result), set())
        self.assertEqual(result["files"][0]["label"], OUT_OF_SCOPE)

    def test_toolchain_only_change_expects_both_deepwell_lanes(self):
        result = classify([change("modified", "rust-toolchain.toml")])
        self.assertEqual(result["verdict"]["result"], "pass")
        self.assertEqual(expected_lanes(result), {"deepwell-core", "deepwell-render"})

    def test_deepwell_lockfile_expects_both_deepwell_lanes(self):
        result = classify([change("modified", "deepwell/Cargo.lock"), change("modified", "deepwell/Cargo.toml")])
        self.assertEqual(result["verdict"]["result"], "pass")
        self.assertEqual(expected_lanes(result), {"deepwell-core", "deepwell-render"})

    def test_locale_change_expects_deepwell_core(self):
        result = classify([change("modified", "locales/fluent/en-GB/page.ftl")])
        self.assertEqual(result["verdict"]["result"], "pass")
        self.assertEqual(expected_lanes(result), {"deepwell-core"})

    def test_locale_validator_is_expected_missing(self):
        result = classify([change("modified", "locales/validator/src/main.rs")])
        self.assertEqual(result["verdict"]["result"], "fail")
        self.assertEqual(result["files"][0]["label"], EXPECTED_MISSING)

    def test_wws_source_is_expected_missing(self):
        result = classify([change("modified", "wws/src/main.rs")])
        self.assertEqual(result["verdict"]["result"], "fail")
        self.assertEqual(result["files"][0]["label"], EXPECTED_MISSING)

    def test_wws_manifest_is_expected_missing(self):
        result = classify([change("modified", "wws/Cargo.toml")])
        self.assertEqual(result["verdict"]["result"], "fail")
        self.assertEqual(result["files"][0]["label"], EXPECTED_MISSING)

    def test_shell_crate_is_expected_missing(self):
        result = classify([change("modified", "deepwell/shell/src/main.rs")])
        self.assertEqual(result["verdict"]["result"], "fail")
        self.assertEqual(result["files"][0]["label"], EXPECTED_MISSING)

    def test_models_crate_is_expected_missing(self):
        result = classify([change("modified", "deepwell/deepwell-models/src/lib.rs")])
        self.assertEqual(result["verdict"]["result"], "fail")
        self.assertEqual(result["files"][0]["label"], EXPECTED_MISSING)

    def test_framerail_root_entry_point_is_expected_missing(self):
        result = classify([change("modified", "framerail/server.ts")])
        self.assertEqual(result["verdict"]["result"], "fail")
        self.assertEqual(result["files"][0]["label"], EXPECTED_MISSING)

    def test_framerail_workspace_package_is_expected_missing(self):
        result = classify([change("modified", "framerail/packages/ftml-components/src/index.ts")])
        self.assertEqual(result["verdict"]["result"], "fail")
        self.assertEqual(result["files"][0]["label"], EXPECTED_MISSING)

    def test_framerail_tool_config_is_out_of_scope(self):
        result = classify([change("modified", "framerail/playwright.config.ts")])
        self.assertEqual(result["verdict"]["result"], "pass")
        self.assertEqual(result["files"][0]["label"], OUT_OF_SCOPE)

    def test_migration_change_is_out_of_scope(self):
        result = classify([change("added", "deepwell/migrations/20261219000000_example.sql")])
        self.assertEqual(result["verdict"]["result"], "pass")
        self.assertEqual(result["files"][0]["label"], OUT_OF_SCOPE)

    def test_policy_only_change_validates_the_real_policy(self):
        result = classify([
            change("modified", "codecov.yml"),
            change("modified", ".github/workflows/codecov.yml"),
            change("modified", ".github/tests/ci-gate-workflow.test.mjs"),
        ])
        self.assertEqual(result["verdict"]["result"], "pass")
        self.assertTrue(result["policy"]["changed"])
        self.assertTrue(result["policy"]["validated"])
        self.assertEqual(result["policy"]["errors"], [])
        self.assertEqual(result["files"][2]["label"], OUT_OF_SCOPE)

    def test_rename_out_of_a_measured_lane_stays_measured(self):
        result = classify([change("renamed", "docs/render-notes.md", "deepwell/deepwell-render/src/notes.rs")])
        self.assertEqual(result["verdict"]["result"], "pass")
        self.assertEqual(result["files"][0]["label"], MEASURED)

    def test_rename_into_an_unmeasured_population_fails(self):
        result = classify([change("renamed", "wws/src/page.rs", "deepwell/src/services/page.rs")])
        self.assertEqual(result["verdict"]["result"], "fail")
        self.assertEqual(result["files"][0]["label"], EXPECTED_MISSING)

    def test_delete_of_measured_code_stays_measured(self):
        result = classify([change("deleted", "framerail/src/lib/old.ts")])
        self.assertEqual(result["verdict"]["result"], "pass")
        self.assertEqual(result["files"][0]["label"], MEASURED)

    def test_manual_and_scheduled_events_audit_without_a_change_set(self):
        for event in ("workflow_dispatch", "schedule"):
            result = classify([], event=event)
            self.assertEqual(result["mode"], "audit")
            self.assertEqual(result["verdict"]["result"], "pass")
            self.assertEqual(result["files"], [])
            self.assertEqual({lane["id"] for lane in result["lanes"]}, {"deepwell-core", "deepwell-render", "framerail"})
            self.assertEqual(result["policy"]["errors"], [])

    def test_tsv_round_trip(self):
        with tempfile.NamedTemporaryFile("w", suffix=".tsv", delete=False) as handle:
            handle.write("R100\tdeepwell/src/old.rs\tdeepwell/src/new.rs\nD\tframerail/src/gone.ts\n")
            tsv_path = handle.name
        changes = read_changes(tsv_path)
        self.assertEqual(changes[0], {"status": "renamed", "path": "deepwell/src/new.rs", "previous_path": "deepwell/src/old.rs"})
        self.assertEqual(changes[1], {"status": "deleted", "path": "framerail/src/gone.ts", "previous_path": None})


class WikijumpPolicyValidationTest(unittest.TestCase):
    def test_the_real_policy_is_valid(self):
        self.assertEqual(policy_errors(CONFIG, REPO_ROOT), [])

    def test_a_removed_flag_is_a_policy_error(self):
        root = Path(tempfile.mkdtemp())
        workflow_path = root / ".github" / "workflows" / "codecov.yml"
        workflow_path.parent.mkdir(parents=True)
        workflow_path.write_text("name: Codecov Coverage\n", encoding="utf-8")
        codecov_text = (
            "flags:\n"
            "  deepwell:\n"
            "    paths:\n"
            "      - deepwell/src/\n"
            "coverage:\n"
            "  status:\n"
            "    patch:\n"
            "      default:\n"
            "        target: 80%\n"
        )
        (root / "codecov.yml").write_text(codecov_text, encoding="utf-8")
        errors = policy_errors(CONFIG, root)
        self.assertTrue(any("framerail" in error for error in errors))
        result = Classifier(CONFIG).classify("pull_request", [change("modified", "codecov.yml")], policy={"errors": errors})
        self.assertEqual(result["verdict"]["result"], "fail")


if __name__ == "__main__":
    unittest.main()
