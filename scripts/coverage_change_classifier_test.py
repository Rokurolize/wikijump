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
    codecov_flag_names,
    codecov_patch_target,
    main,
    policy_errors,
    proposed_config_errors,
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

    def test_framerail_xmlrpc_scaling_bench_is_out_of_scope(self):
        result = classify([change("modified", "framerail/xmlrpc-scaling-bench.ts")])
        self.assertEqual(result["verdict"]["result"], "pass")
        self.assertEqual(expected_lanes(result), set())
        self.assertEqual(result["files"][0]["label"], OUT_OF_SCOPE)

    def test_toolchain_only_change_expects_every_rust_lane(self):
        result = classify([change("modified", "rust-toolchain.toml")])
        self.assertEqual(result["verdict"]["result"], "pass")
        self.assertEqual(expected_lanes(result), {"deepwell-core", "deepwell-render", "deepwell-shell", "deepwell-models", "wws"})

    def test_deepwell_lockfile_expects_both_deepwell_lanes(self):
        result = classify([change("modified", "deepwell/Cargo.lock"), change("modified", "deepwell/Cargo.toml")])
        self.assertEqual(result["verdict"]["result"], "pass")
        self.assertEqual(expected_lanes(result), {"deepwell-core", "deepwell-render", "deepwell-shell", "deepwell-models"})

    def test_locale_change_expects_deepwell_core(self):
        result = classify([change("modified", "locales/fluent/en-GB/page.ftl")])
        self.assertEqual(result["verdict"]["result"], "pass")
        self.assertEqual(expected_lanes(result), {"deepwell-core"})

    def test_locale_validator_is_expected_missing(self):
        result = classify([change("modified", "locales/validator/src/main.rs")])
        self.assertEqual(result["verdict"]["result"], "fail")
        self.assertEqual(result["files"][0]["label"], EXPECTED_MISSING)

    def test_wws_sources_expect_the_wws_lane(self):
        for path in ("wws/src/main.rs", "wws/src/route.rs", "wws/src/handler/text_block.rs"):
            with self.subTest(path=path):
                result = classify([change("modified", path)])
                self.assertEqual(result["verdict"]["result"], "pass")
                self.assertEqual(result["files"][0]["label"], MEASURED)
                self.assertEqual(expected_lanes(result), {"wws"})

    def test_wws_build_inputs_expect_the_wws_lane(self):
        for path in ("wws/Cargo.toml", "wws/Cargo.lock", "wws/build.rs"):
            with self.subTest(path=path):
                result = classify([change("modified", path)])
                self.assertEqual(result["verdict"]["result"], "pass")
                self.assertEqual(expected_lanes(result), {"wws"})

    def test_wws_test_code_is_out_of_scope(self):
        result = classify([change("modified", "wws/tests/resize-iframe.test.mjs")])
        self.assertEqual(result["verdict"]["result"], "pass")
        self.assertEqual(expected_lanes(result), set())
        self.assertEqual(result["files"][0]["label"], OUT_OF_SCOPE)

    def test_shell_sources_expect_the_shell_lane(self):
        for path in (
            "deepwell/shell/src/start.rs",
            "deepwell/shell/src/endpoints/page.rs",
            "deepwell/shell/src/bin/deepwell_ftml.rs",
            "deepwell/shell/src/watch.rs",
        ):
            with self.subTest(path=path):
                result = classify([change("modified", path)])
                self.assertEqual(result["verdict"]["result"], "pass")
                self.assertEqual(result["files"][0]["label"], MEASURED)
                self.assertEqual(expected_lanes(result), {"deepwell-shell"})

    def test_shell_build_inputs_expect_the_shell_lane(self):
        for path in ("deepwell/shell/build.rs", "deepwell/shell/Cargo.toml"):
            with self.subTest(path=path):
                result = classify([change("modified", path)])
                self.assertEqual(result["verdict"]["result"], "pass")
                self.assertIn("deepwell-shell", expected_lanes(result))

    def test_shell_test_code_is_out_of_scope(self):
        result = classify([change("modified", "deepwell/shell/tests/page_endpoints.rs")])
        self.assertEqual(result["verdict"]["result"], "pass")
        self.assertEqual(expected_lanes(result), set())
        self.assertEqual(result["files"][0]["label"], OUT_OF_SCOPE)

    def test_shell_main_entrypoint_is_out_of_scope(self):
        result = classify([change("modified", "deepwell/shell/src/main.rs")])
        self.assertEqual(result["verdict"]["result"], "pass")
        self.assertEqual(result["files"][0]["label"], OUT_OF_SCOPE)

    def test_models_sources_expect_the_models_lane(self):
        for path in (
            "deepwell/deepwell-models/src/lib.rs",
            "deepwell/deepwell-models/src/types/reference.rs",
            "deepwell/deepwell-models/src/models/session.rs",
        ):
            with self.subTest(path=path):
                result = classify([change("modified", path)])
                self.assertEqual(result["verdict"]["result"], "pass")
                self.assertEqual(result["files"][0]["label"], MEASURED)
                self.assertEqual(expected_lanes(result), {"deepwell-models"})

    def test_models_build_inputs_expect_the_models_lane(self):
        result = classify([change("modified", "deepwell/deepwell-models/Cargo.toml")])
        self.assertEqual(result["verdict"]["result"], "pass")
        self.assertIn("deepwell-models", expected_lanes(result))

    def test_models_test_code_is_out_of_scope(self):
        result = classify([change("modified", "deepwell/deepwell-models/tests/models.rs")])
        self.assertEqual(result["verdict"]["result"], "pass")
        self.assertEqual(expected_lanes(result), set())
        self.assertEqual(result["files"][0]["label"], OUT_OF_SCOPE)

    def test_remaining_deepwell_crates_are_expected_missing(self):
        for path in ("deepwell/ftml-wasm/src/lib.rs", "deepwell/relation-impl-derive/src/lib.rs"):
            with self.subTest(path=path):
                result = classify([change("modified", path)])
                self.assertEqual(result["verdict"]["result"], "fail")
                self.assertEqual(result["files"][0]["label"], EXPECTED_MISSING)

    def test_framerail_cache_runtime_entry_points_expect_framerail(self):
        for path in ("framerail/server.ts", "framerail/article-response-fast-path.ts"):
            result = classify([change("modified", path)])
            self.assertEqual(result["verdict"]["result"], "pass")
            self.assertEqual(expected_lanes(result), {"framerail"})

    def test_framerail_startup_entry_point_is_expected_missing(self):
        result = classify([change("modified", "framerail/startup-readiness.ts")])
        self.assertEqual(result["verdict"]["result"], "fail")
        self.assertEqual(result["files"][0]["label"], EXPECTED_MISSING)

    def test_sveltekit_options_expects_framerail(self):
        result = classify([change("modified", "framerail/sveltekit-options.ts")])
        self.assertEqual(result["verdict"]["result"], "pass")
        self.assertEqual(expected_lanes(result), {"framerail"})

    def test_framerail_workspace_package_is_expected_missing(self):
        result = classify([change("modified", "framerail/packages/ftml-components/src/index.ts")])
        self.assertEqual(result["verdict"]["result"], "fail")
        self.assertEqual(result["files"][0]["label"], EXPECTED_MISSING)

    def test_framerail_tool_config_is_out_of_scope(self):
        result = classify([change("modified", "framerail/playwright.config.ts")])
        self.assertEqual(result["verdict"]["result"], "pass")
        self.assertEqual(result["files"][0]["label"], OUT_OF_SCOPE)

    def test_deepwell_nextest_config_is_out_of_scope(self):
        result = classify([change("modified", "deepwell/.config/nextest.toml")])
        self.assertEqual(expected_lanes(result), set())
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
        result = classify([change("renamed", "locales/validator/src/page.rs", "deepwell/src/services/page.rs")])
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
            self.assertEqual({lane["id"] for lane in result["lanes"]}, {"deepwell-core", "deepwell-render", "deepwell-shell", "deepwell-models", "framerail", "wws"})
            self.assertEqual(result["policy"]["errors"], [])

    def test_tsv_round_trip(self):
        with tempfile.NamedTemporaryFile("w", suffix=".tsv", delete=False) as handle:
            handle.write("R100\tdeepwell/src/old.rs\tdeepwell/src/new.rs\nD\tframerail/src/gone.ts\n")
            tsv_path = handle.name
        changes = read_changes(tsv_path)
        self.assertEqual(changes[0], {"status": "renamed", "path": "deepwell/src/new.rs", "previous_path": "deepwell/src/old.rs"})
        self.assertEqual(changes[1], {"status": "deleted", "path": "framerail/src/gone.ts", "previous_path": None})


class WikijumpPolicyValidationTest(unittest.TestCase):
    def write_policy_root(self, codecov_text):
        root = Path(tempfile.mkdtemp())
        workflow_path = root / ".github" / "workflows" / "codecov.yml"
        workflow_path.parent.mkdir(parents=True)
        workflow_path.write_text("name: Codecov Coverage\n", encoding="utf-8")
        (root / "codecov.yml").write_text(codecov_text, encoding="utf-8")
        return root

    def test_the_real_policy_is_valid(self):
        self.assertEqual(policy_errors(CONFIG, REPO_ROOT), [])

    def test_patch_target_accepts_quoted_and_commented_forms(self):
        self.assertEqual(codecov_patch_target("coverage:\n  status:\n    patch:\n      default:\n        target: \"80%\"\n"), "80%")
        self.assertEqual(codecov_patch_target("coverage:\n  status:\n    patch:\n      default:\n        target: 80% # Required patch coverage\n"), "80%")

    def test_patch_target_ignores_a_patch_block_outside_coverage_status(self):
        text = "coverage:\n  status:\n    project:\n      default:\n        target: auto\n  unrelated:\n    patch:\n      default:\n        target: 80%\n"
        self.assertIsNone(codecov_patch_target(text))
        root = self.write_policy_root(text)
        self.assertTrue(any("patch status target" in error for error in policy_errors(CONFIG, root)))

    def test_flag_names_accept_quoted_keys(self):
        self.assertEqual(codecov_flag_names("flags:\n  \"deepwell\":\n    paths: []\n  'framerail':\n    paths: []\n"), ["deepwell", "framerail"])
        self.assertEqual(codecov_flag_names((REPO_ROOT / "codecov.yml").read_text(encoding="utf-8")), ["deepwell-render", "deepwell-core", "deepwell-core-unit", "deepwell-shell-unit", "deepwell-models-unit", "deepwell-integration", "deepwell-integration-diagnostic", "framerail", "wws", "patch-deepwell-core", "patch-deepwell-render", "patch-framerail", "patch-wws", "patch-deepwell-shell", "patch-deepwell-models"])

    def test_malformed_proposed_config_is_an_error(self):
        path = Path(tempfile.mkdtemp()) / "coverage_change_classifier.json"
        path.write_text("{", encoding="utf-8")
        self.assertTrue(any("not valid JSON" in error for error in proposed_config_errors(path, REPO_ROOT)))

    def test_missing_and_invalid_proposed_configs_are_errors(self):
        missing = Path(tempfile.mkdtemp()) / "absent.json"
        self.assertTrue(any("missing" in error for error in proposed_config_errors(missing, REPO_ROOT)))
        config = json.loads(json.dumps(CONFIG))
        config["version"] = 99
        path = Path(tempfile.mkdtemp()) / "coverage_change_classifier.json"
        path.write_text(json.dumps(config), encoding="utf-8")
        self.assertTrue(any("unsupported classifier config version" in error for error in proposed_config_errors(path, REPO_ROOT)))

    def test_string_valued_pattern_fields_are_errors(self):
        config = json.loads(json.dumps(CONFIG))
        config["lanes"][0]["paths"] = "deepwell/deepwell-render/src/**"
        path = Path(tempfile.mkdtemp()) / "coverage_change_classifier.json"
        path.write_text(json.dumps(config), encoding="utf-8")
        self.assertTrue(any("must be an array of strings" in error for error in proposed_config_errors(path, REPO_ROOT)))
        self.assertTrue(any("must be an array of strings" in error for error in policy_errors(config, REPO_ROOT)))

    def test_non_array_lane_populations_are_errors(self):
        config = json.loads(json.dumps(CONFIG))
        config["lanes"] = {}
        path = Path(tempfile.mkdtemp()) / "coverage_change_classifier.json"
        path.write_text(json.dumps(config), encoding="utf-8")
        self.assertTrue(any("must be an array" in error for error in proposed_config_errors(path, REPO_ROOT)))

    def test_nul_delimited_git_format_keeps_unicode_paths(self):
        with tempfile.NamedTemporaryFile("wb", suffix=".tsv", delete=False) as handle:
            handle.write("M\0deepwell/src/lib.rs\0R100\0docs/\u65e5\u672c\u8a9e.md\0docs/guide.md\0T\0framerail/src/link.ts\0".encode("utf-8"))
            tsv_path = handle.name
        changes = read_changes(tsv_path)
        self.assertEqual(changes[0], {"status": "modified", "path": "deepwell/src/lib.rs", "previous_path": None})
        self.assertEqual(changes[1], {"status": "renamed", "path": "docs/guide.md", "previous_path": "docs/\u65e5\u672c\u8a9e.md"})
        self.assertEqual(changes[2], {"status": "modified", "path": "framerail/src/link.ts", "previous_path": None})

    def test_non_utf8_path_bytes_do_not_abort_reading(self):
        with tempfile.NamedTemporaryFile("wb", suffix=".tsv", delete=False) as handle:
            handle.write(b"M\0deepwell/src/lib.rs\0M\0fixtures/\xff\xfe.bin\0")
            tsv_path = handle.name
        changes = read_changes(tsv_path)
        self.assertEqual(len(changes), 2)
        self.assertEqual(changes[0], {"status": "modified", "path": "deepwell/src/lib.rs", "previous_path": None})
        self.assertEqual(changes[1]["status"], "modified")
        self.assertTrue(changes[1]["path"].endswith(".bin"))

    def test_the_real_config_is_a_valid_proposed_config(self):
        self.assertEqual(proposed_config_errors(REPO_ROOT / "scripts" / "coverage_change_classifier.json", REPO_ROOT), [])

    def test_classify_fails_when_the_proposed_config_is_malformed(self):
        root = self.write_policy_root((REPO_ROOT / "codecov.yml").read_text(encoding="utf-8"))
        directory = Path(tempfile.mkdtemp())
        config_path = directory / "trusted.json"
        config_path.write_text(json.dumps(CONFIG), encoding="utf-8")
        changes_path = directory / "changes.tsv"
        changes_path.write_text("modified\tscripts/coverage_change_classifier.json\n", encoding="utf-8")
        proposed_path = directory / "proposed.json"
        proposed_path.write_text("{", encoding="utf-8")
        out_path = directory / "classification.json"
        code = main(["classify", "--config", str(config_path), "--event", "pull_request", "--changes-file", str(changes_path), "--policy-root", str(root), "--proposed-config", str(proposed_path), "--out", str(out_path)])
        self.assertEqual(code, 1)
        result = json.loads(out_path.read_text(encoding="utf-8"))
        self.assertEqual(result["verdict"]["result"], "fail")
        self.assertTrue(any("not valid JSON" in error for error in result["policy"]["errors"]))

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
