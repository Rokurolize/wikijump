import assert from "node:assert/strict"
import { chmodSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import path from "node:path"
import { spawnSync } from "node:child_process"
import { fileURLToPath } from "node:url"
import test from "node:test"

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..")
const helper = path.join(root, ".github/scripts/gh-api-retry.sh")

function withFakeGh(t, responses) {
  const dir = mkdtempSync(path.join(tmpdir(), "gh-api-retry-"))
  t.after(() => rmSync(dir, { recursive: true, force: true }))
  const counterFile = path.join(dir, "attempts")
  writeFileSync(counterFile, "0\n")
  const responsesFile = path.join(dir, "responses.json")
  writeFileSync(responsesFile, JSON.stringify(responses))
  const fakeGh = path.join(dir, "gh")
  writeFileSync(
    fakeGh,
    `#!/usr/bin/env bash
set -euo pipefail
count="$(cat "${counterFile}")"
next=$((count + 1))
echo "$next" > "${counterFile}"
node -e '
const fs = require("node:fs");
const responses = JSON.parse(fs.readFileSync(process.argv[1], "utf8"));
const idx = Number(process.argv[2]) - 1;
const r = responses[Math.min(idx, responses.length - 1)];
if (r.stdout) process.stdout.write(r.stdout);
if (r.stderr) process.stderr.write(r.stderr);
process.exit(r.status ?? 0);
' "${responsesFile}" "$next"
`,
  )
  chmodSync(fakeGh, 0o755)
  return {
    env: {
      ...process.env,
      PATH: `${dir}:${process.env.PATH ?? ""}`,
      GH_API_RETRY_INITIAL_DELAY: "0",
      GH_API_RETRY_MAX_ATTEMPTS: "4",
    },
    attempts: () => Number(readFileSync(counterFile, "utf8").trim()),
  }
}

test("succeeds on first attempt and preserves stdout", (t) => {
  const fake = withFakeGh(t, [{ status: 0, stdout: "commit msg\n---\n" }])
  const result = spawnSync("bash", [helper, "repos/o/r/pulls/1/commits", "--paginate"], {
    env: fake.env,
    encoding: "utf8",
  })
  assert.equal(result.status, 0, result.stderr)
  assert.equal(result.stdout, "commit msg\n---\n")
  assert.equal(fake.attempts(), 1)
})

test("retries transient HTTP 503 and discards partial stdout from failed attempt", (t) => {
  const fake = withFakeGh(t, [
    { status: 1, stdout: "partial page 1\n", stderr: "gh: Service Unavailable (HTTP 503)\n" },
    { status: 0, stdout: "complete page 1\ncomplete page 2\n" },
  ])
  const result = spawnSync("bash", [helper, "repos/o/r/pulls/4883/commits", "--paginate"], {
    env: fake.env,
    encoding: "utf8",
  })
  assert.equal(result.status, 0, result.stderr)
  assert.equal(result.stdout, "complete page 1\ncomplete page 2\n")
  assert.equal(fake.attempts(), 2)
  assert.match(result.stderr, /HTTP 503/u)
  assert.match(result.stderr, /retrying/u)
})

for (const code of [500, 502, 504]) {
  test(`retries transient HTTP ${code}`, (t) => {
    const fake = withFakeGh(t, [
      { status: 1, stderr: `gh: Server Error (HTTP ${code})\n` },
      { status: 0, stdout: "ok\n" },
    ])
    const result = spawnSync("bash", [helper, "repos/o/r/pulls/1/files"], {
      env: fake.env,
      encoding: "utf8",
    })
    assert.equal(result.status, 0, result.stderr)
    assert.equal(result.stdout, "ok\n")
    assert.equal(fake.attempts(), 2)
  })
}

for (const message of [
  'Get "https://api.github.com/repos/o/r": read tcp 1.2.3.4:5: connection reset by peer\n',
  "unexpected EOF\n",
  "dial tcp: i/o timeout\n",
]) {
  test(`retries network error: ${message.trim()}`, (t) => {
    const fake = withFakeGh(t, [
      { status: 1, stderr: message },
      { status: 0, stdout: "recovered\n" },
    ])
    const result = spawnSync("bash", [helper, "repos/o/r/pulls/1/files"], {
      env: fake.env,
      encoding: "utf8",
    })
    assert.equal(result.status, 0, result.stderr)
    assert.equal(result.stdout, "recovered\n")
    assert.equal(fake.attempts(), 2)
  })
}

for (const code of [400, 401, 403, 404, 422]) {
  test(`does not retry deterministic HTTP ${code}`, (t) => {
    const fake = withFakeGh(t, [{ status: 1, stderr: `gh: Client Error (HTTP ${code})\n` }])
    const result = spawnSync("bash", [helper, "repos/o/r/pulls/1/files"], {
      env: fake.env,
      encoding: "utf8",
    })
    assert.equal(result.status, 1)
    assert.equal(fake.attempts(), 1)
  })
}

test("does not retry non-network CLI errors", (t) => {
  const fake = withFakeGh(t, [{ status: 2, stderr: "unknown flag: --bogus\n" }])
  const result = spawnSync("bash", [helper, "--bogus"], {
    env: fake.env,
    encoding: "utf8",
  })
  assert.equal(result.status, 2)
  assert.equal(fake.attempts(), 1)
})

test("exhausts bounded retries on persistent HTTP 503 and exits non-zero", (t) => {
  const fake = withFakeGh(t, [{ status: 1, stderr: "gh: Service Unavailable (HTTP 503)\n" }])
  const result = spawnSync("bash", [helper, "repos/o/r/pulls/1/files"], {
    env: fake.env,
    encoding: "utf8",
  })
  assert.equal(result.status, 1)
  assert.equal(fake.attempts(), 4)
})

test("workflows wire retries onto transient API and download call sites", () => {
  const prChecks = readFileSync(path.join(root, ".github/workflows/pr-checks.yml"), "utf8")
  assert.equal((prChecks.match(/bash \.github\/scripts\/gh-api-retry\.sh /gu) ?? []).length, 3)
  assert.equal((prChecks.match(/gh_api_retry "repos\//gu) ?? []).length, 2)
  assert.doesNotMatch(prChecks, /\bgh api "repos\//u)

  const classifier = readFileSync(path.join(root, ".github/workflows/coverage-classifier.yml"), "utf8")
  assert.match(classifier, /bash "\$SOURCE_DIR\/\.github\/scripts\/gh-api-retry\.sh" "repos\//u)

  for (const name of ["consolidated-validation.yml", "codecov.yml"]) {
    const content = readFileSync(path.join(root, `.github/workflows/${name}`), "utf8")
    for (const line of content.split("\n")) {
      if (line.includes("curl -fsSLO")) {
        assert.match(line, /--retry 3\b/u, `${name}: missing --retry on ${line.trim()}`)
      }
    }
  }
})
