import assert from "node:assert/strict"
import {spawnSync} from "node:child_process"
import test from "node:test"
import {filesDefiningVariables, NONSTANDARD_THEME_VARIABLES} from "../../scripts/check-environment-truth.mjs"

test("nonstandard theme variables have no tracked implementation owner", () => {
  const found = filesDefiningVariables()
  for (const variable of NONSTANDARD_THEME_VARIABLES) assert.deepEqual(found.get(variable), [])
})

test("a tracked definition is a finding", () => {
  const found = filesDefiningVariables(["WIKIJUMP_THEME_RPC_URL"], process.cwd(), () => "install/example.mjs\n")
  assert.deepEqual(found.get("WIKIJUMP_THEME_RPC_URL"), ["install/example.mjs"])
})

test("the command-line checker passes this repository", () => {
  const result = spawnSync(process.execPath, ["scripts/check-environment-truth.mjs"], {encoding: "utf8"})
  assert.equal(result.status, 0, result.stderr)
  assert.match(result.stdout, /environment truth: ok/u)
})

test("the shell hook is installed for Bash tool use", async () => {
  const fs = await import("node:fs")
  const settings = JSON.parse(fs.readFileSync(".claude/settings.json", "utf8"))
  assert.ok(settings.hooks.SessionStart.length > 0)
  assert.ok(settings.hooks.PreToolUse.some((entry) => entry.matcher === "Bash" && entry.hooks.some((hook) => hook.command.startsWith("node ") && hook.command.includes("scripts/check-agent-shell-command.mjs"))))
})
