import assert from "node:assert/strict"
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs"
import os from "node:os"
import path from "node:path"
import test from "node:test"
import { runTasks } from "../../install/local/formal/run-selected.mjs"
import { loadManifest, selectFormalChecks } from "../../install/local/formal/select-checks.mjs"

const manifest = loadManifest()
const byId = new Map(manifest.checks.map((check) => [check.id, check]))

test("covered product paths select their owning checks without mutations", () => {
  const selection = selectFormalChecks(["deepwell/src/services/page/service.rs"], manifest)
  assert.deepEqual(selection, {
    checks: ["content-graph", "edit-lock", "page-lifecycle"],
    mutations: [],
  })
})

test("formal implementation changes select the owning normal and mutation proof", () => {
  const selection = selectFormalChecks(["install/local/formal/page-lifecycle/extract.py"], manifest)
  assert.deepEqual(selection.checks, ["page-lifecycle"])
  assert.deepEqual(selection.mutations, ["page-lifecycle"])
})

test("nested rerender formal implementation belongs to the jobs check", () => {
  const selection = selectFormalChecks(["install/local/formal/rerender-lifecycle/TextBlockReplace.tla"], manifest)
  assert.deepEqual(selection.checks, ["jobs-import-rerender"])
  assert.deepEqual(selection.mutations, ["jobs-import-rerender"])
})

test("skill maintenance selects the owning normal and mutation proof", () => {
  const selection = selectFormalChecks([".claude/skills/verify-content-graph/SKILL.md"], manifest)
  assert.deepEqual(selection.checks, ["content-graph"])
  assert.deepEqual(selection.mutations, ["content-graph"])
})

test("selection infrastructure selects every normal check and no mutation proof", () => {
  const selection = selectFormalChecks(["install/local/formal/checks.json"], manifest)
  assert.equal(selection.checks.length, manifest.checks.length)
  assert.deepEqual(selection.mutations, [])
})

test("unrelated paths select no formal check", () => {
  assert.deepEqual(selectFormalChecks(["framerail/package.json"], manifest), { checks: [], mutations: [] })
})

test("manifest names executable checks, existing inputs, and unique ids", () => {
  assert.equal(manifest.schema, "wikijump.formal-checks.v1")
  assert.equal(new Set(manifest.checks.map((check) => check.id)).size, manifest.checks.length)
  for (const check of manifest.checks) {
    assert.ok(existsSync(check.script), check.script)
    assert.ok(statSync(check.script).mode & 0o111, check.script)
    assert.equal(new Set(check.paths).size, check.paths.length, check.id)
    for (const path of check.paths) assert.ok(existsSync(path), path)
    for (const directory of check.formalDirs) assert.ok(existsSync(directory), directory)
    if (check.skill) assert.ok(existsSync(check.skill), check.skill)
  }
})

test("extractor source-path references are owned by the manifest", () => {
  const pattern = /["']((?:deepwell|framerail|wws|install|locales|scripts)\/[^"']+\.(?:rs|ts|py|mjs|sh|yaml|yml|toml|json|sql))["']/gu
  for (const check of manifest.checks) {
    for (const directory of check.formalDirs) {
      const extractor = `${directory}extract.py`
      if (!existsSync(extractor)) continue
      const source = readFileSync(extractor, "utf8")
      for (const match of source.matchAll(pattern)) {
        assert.ok(check.paths.includes(match[1]), `${extractor} references unowned ${match[1]}`)
      }
    }
  }
})

test("verification skills bind to exactly the checks that declare them", () => {
  const skills = readdirSync(".claude/skills").filter((name) => name.startsWith("verify-"))
  for (const skill of skills) {
    const path = `.claude/skills/${skill}/SKILL.md`
    const owners = manifest.checks.filter((check) => check.skill === path)
    assert.equal(owners.length, 1, path)
  }
  assert.ok(byId.has("jobs-import-rerender"))
})

test("runTasks executes formal checks in parallel with deterministic output and failure order", async () => {
  const dir = mkdtempSync(path.join(os.tmpdir(), "formal-runner-test-"))
  try {
    const first = path.join(dir, "first.sh")
    const second = path.join(dir, "second.sh")
    const third = path.join(dir, "third.sh")
    writeFileSync(first, "#!/usr/bin/env bash\nsleep 0.15\necho first-ok\n", { mode: 0o755 })
    writeFileSync(second, "#!/usr/bin/env bash\necho second-fail >&2\nexit 1\n", { mode: 0o755 })
    writeFileSync(third, "#!/usr/bin/env bash\nsleep 0.05\necho third-fail >&2\nexit 2\n", { mode: 0o755 })

    let out = ""
    let err = ""
    const { failures } = await runTasks(
      [
        { label: "formal check: first", failureName: "first", script: first, args: [] },
        { label: "formal check: second", failureName: "second", script: second, args: [] },
        { label: "formal mutations: third", failureName: "third mutations", script: third, args: ["mutations"] },
      ],
      {
        cwd: dir,
        concurrency: 3,
        stdout: { write(chunk) { out += String(chunk) } },
        stderr: { write(chunk) { err += String(chunk) } },
      },
    )

    assert.equal(out, "=== formal check: first\nfirst-ok\n=== formal check: second\n=== formal mutations: third\n")
    assert.equal(err, "second-fail\nthird-fail\n")
    assert.deepEqual(failures, ["second (1)", "third mutations (2)"])
  } finally {
    rmSync(dir, { recursive: true, force: true })
  }
})

test("runTasks isolates TMPDIR and java.io.tmpdir per parallel task and cleans up", async () => {
  const dir = mkdtempSync(path.join(os.tmpdir(), "formal-runner-tmpdir-test-"))
  try {
    const script = path.join(dir, "inspect-env.sh")
    writeFileSync(
      script,
      '#!/usr/bin/env bash\nprintf "TMPDIR=%s\nJAVA_TOOL_OPTIONS=%s\n" "$TMPDIR" "$JAVA_TOOL_OPTIONS"\n',
      { mode: 0o755 },
    )

    let out = ""
    let err = ""
    const { failures } = await runTasks(
      [
        { label: "formal check: one", failureName: "one", script, args: [] },
        { label: "formal check: two", failureName: "two", script, args: [] },
      ],
      {
        cwd: dir,
        concurrency: 2,
        env: { ...process.env, TMPDIR: dir, JAVA_TOOL_OPTIONS: "-Xmx1g" },
        stdout: { write(chunk) { out += String(chunk) } },
        stderr: { write(chunk) { err += String(chunk) } },
      },
    )

    assert.deepEqual(failures, [])
    assert.equal(err, "")
    const tmpdirs = [...out.matchAll(/^TMPDIR=(.+)$/gm)].map((match) => match[1])
    const javaOpts = [...out.matchAll(/^JAVA_TOOL_OPTIONS=(.+)$/gm)].map((match) => match[1])
    assert.equal(tmpdirs.length, 2)
    assert.notEqual(tmpdirs[0], tmpdirs[1])
    for (let i = 0; i < 2; i += 1) {
      assert.equal(path.dirname(tmpdirs[i]), dir)
      assert.equal(javaOpts[i], `-Xmx1g -Djava.io.tmpdir=${tmpdirs[i]}`)
      assert.equal(existsSync(tmpdirs[i]), false)
    }
  } finally {
    rmSync(dir, { recursive: true, force: true })
  }
})
