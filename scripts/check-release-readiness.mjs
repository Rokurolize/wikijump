import { existsSync, readdirSync, readFileSync } from "node:fs"
import { join, resolve } from "node:path"
import { pathToFileURL } from "node:url"

export const STAGE_1_REQUIRED_FILES = [
  "framerail/src/routes/(app)/+page.svelte",
  "framerail/src/routes/(app)/[slug]/[...extra]/+page.svelte",
  "framerail/src/routes/(app)/[slug]/[...extra]/+page.server.ts",
  "framerail/src/routes/(native)/+layout.svelte",
  "framerail/src/routes/(native)/[x+2d]/login/+page.svelte",
  "framerail/src/routes/(native)/[x+2d]/login/+page.server.ts",
  "framerail/src/routes/(native)/[x+2d]/register/+page.svelte",
  "framerail/src/routes/(native)/[x+2d]/register/+page.server.ts",
  "framerail/src/routes/(native)/[x+2d]/user/[slug]/+page.svelte",
  "framerail/src/routes/(native)/[x+2d]/settings/+page.svelte",
  "framerail/src/routes/(native)/[x+2d]/status/+page.svelte",
  "framerail/src/routes/(native)/[x+2d]/status/+page.server.ts",
  "framerail/src/routes/(native)/[x+2d]/about/+page.svelte",
  "framerail/src/hooks.server.ts",
  "framerail/src/lib/server/security-headers.ts",
  "framerail/src/lib/brand/tokens.ts",
  "framerail/src/lib/brand/WikijumpLogo.svelte",
  "framerail/static/wikijump/brand/logo-mark.svg",
  "framerail/static/wikijump/brand/logo-wordmark.svg",
  "framerail/static/wikijump/brand/favicon.svg",
  "deepwell/Cargo.toml",
  "deepwell/shell/src/api.rs",
  "deepwell/shell/src/endpoints/health.rs",
  "deepwell/shell/src/endpoints/auth.rs",
  "deepwell/shell/src/endpoints/page.rs",
  "deepwell/shell/src/endpoints/user.rs"
]

export const STAGE_1_LOCALE_DOMAINS = [
  "base",
  "basic-error",
  "footer",
  "user-profile",
  "wiki-auth",
  "wiki-page"
]

export const STAGE_2_REQUIRED_FILES = [
  "framerail/src/routes/(native)/[x+2d]/admin/+page.svelte",
  "framerail/src/routes/(native)/[x+2d]/admin/+page.server.ts",
  "framerail/src/routes/(native)/[x+2d]/messages/+page.svelte",
  "framerail/src/routes/(app)/forum/start/[...extra]/+page.svelte",
  "framerail/src/routes/(app)/forum/c-[category=id]/[...name]/+page.svelte",
  "framerail/src/routes/(app)/forum/t-[thread=id]/[...name]/+page.svelte",
  "framerail/src/routes/(app)/feed/site-changes.xml/+server.ts",
  "framerail/src/routes/(app)/feed/pages/[argument]/[...extra]/+server.ts",
  "framerail/src/routes/(app)/feed/forum/[feed]/+server.ts",
  "framerail/src/routes/(app)/sitemap.xml/+server.ts",
  "framerail/src/routes/(app)/ajax-module-connector.php/+server.ts",
  "framerail/src/routes/(app)/xml-rpc-api.php/+server.ts",
  "framerail/src/routes/api/v1/+server.ts",
  "framerail/src/routes/printer--friendly/[...path]/+page.svelte",
  "deepwell/shell/src/endpoints/forum.rs",
  "deepwell/shell/src/endpoints/site.rs",
  "deepwell/shell/src/endpoints/file.rs",
  "deepwell/shell/src/endpoints/search.rs",
  "deepwell/shell/src/endpoints/vote.rs"
]

export const STAGE_2_LOCALE_DOMAINS = [
  "admin-panel",
  "dashboard",
  "emails",
  "license",
  "notification-bell"
]

const TEST_ASSERTION_PATTERN = /\b(?:assert|expect)\s*[.(]/u
const BARREL_IMPORT_PATTERN = /^\s*import\s+["'](\.[^"']+\.test\.[jt]s)["']\s*;?\s*$/gmu

function checkRequiredFiles(repoRoot, stage, files, failures) {
  for (const relPath of files) {
    if (!existsSync(join(repoRoot, relPath))) {
      failures.push({ stage, check: "file", path: relPath, message: `missing required file: ${relPath}` })
    }
  }
}

function checkLocaleDomains(repoRoot, stage, domains, failures) {
  for (const domain of domains) {
    const relPath = `locales/fluent/${domain}/en.ftl`
    const diskPath = join(repoRoot, relPath)
    if (!existsSync(diskPath)) {
      failures.push({ stage, check: "locale", path: relPath, message: `missing English Fluent catalog: ${relPath}` })
      continue
    }
    const content = readFileSync(diskPath, "utf8").trim()
    if (content.length === 0) {
      failures.push({ stage, check: "locale", path: relPath, message: `empty English Fluent catalog: ${relPath}` })
    }
  }
}

function checkSecurityAndStatusWiring(repoRoot, failures) {
  const hooksPath = join(repoRoot, "framerail/src/hooks.server.ts")
  if (existsSync(hooksPath)) {
    const hooks = readFileSync(hooksPath, "utf8")
    if (!hooks.includes("applyStaticSecurityHeaders")) {
      failures.push({
        stage: "stage1",
        check: "security",
        path: "framerail/src/hooks.server.ts",
        message: "hooks.server.ts must apply static security headers"
      })
    }
  }

  const secHeadersPath = join(repoRoot, "framerail/src/lib/server/security-headers.ts")
  if (existsSync(secHeadersPath)) {
    const sec = readFileSync(secHeadersPath, "utf8")
    for (const requiredHeader of [
      "cross-origin-opener-policy",
      "referrer-policy",
      "x-content-type-options",
      "x-frame-options",
      "strict-transport-security"
    ]) {
      if (!sec.includes(requiredHeader)) {
        failures.push({
          stage: "stage1",
          check: "security",
          path: "framerail/src/lib/server/security-headers.ts",
          message: `security-headers.ts missing required header: ${requiredHeader}`
        })
      }
    }
  }

  const statusPath = join(repoRoot, "framerail/src/routes/(native)/[x+2d]/status/+page.server.ts")
  if (existsSync(statusPath)) {
    const statusSrc = readFileSync(statusPath, "utf8")
    if (!statusSrc.includes("status(")) {
      failures.push({
        stage: "stage1",
        check: "health",
        path: "framerail/src/routes/(native)/[x+2d]/status/+page.server.ts",
        message: "status route must query Deepwell status RPC"
      })
    }
  }
}

export function auditFramerailUnitTestAssertions(repoRoot) {
  const testsDir = join(repoRoot, "framerail/tests")
  if (!existsSync(testsDir)) {
    return { scanned: 0, assertionFree: [] }
  }
  const visited = new Set()
  const assertionFree = []

  function inspectFile(fullPath, relLabel) {
    if (visited.has(fullPath)) return
    visited.add(fullPath)
    const source = readFileSync(fullPath, "utf8")
    const delegated = [...source.matchAll(BARREL_IMPORT_PATTERN)].map((m) => m[1])
    if (delegated.length > 0 && !TEST_ASSERTION_PATTERN.test(source)) {
      for (const relImport of delegated) {
        const target = resolve(fullPath, "..", relImport)
        const targetLabel = target.startsWith(repoRoot)
          ? target.slice(repoRoot.length + 1)
          : relImport
        if (!existsSync(target)) {
          assertionFree.push(targetLabel)
        } else {
          inspectFile(target, targetLabel)
        }
      }
      return
    }
    if (!TEST_ASSERTION_PATTERN.test(source)) {
      assertionFree.push(relLabel)
    }
  }

  const entries = readdirSync(testsDir)
    .filter((name) => name.endsWith(".test.ts") || name.endsWith(".test.js"))
    .sort()
  for (const name of entries) {
    inspectFile(join(testsDir, name), `framerail/tests/${name}`)
  }
  return { scanned: visited.size, assertionFree }
}

export function verifyReleaseReadiness(repoRoot) {
  const failures = []
  checkRequiredFiles(repoRoot, "stage1", STAGE_1_REQUIRED_FILES, failures)
  checkLocaleDomains(repoRoot, "stage1", STAGE_1_LOCALE_DOMAINS, failures)
  checkSecurityAndStatusWiring(repoRoot, failures)

  checkRequiredFiles(repoRoot, "stage2", STAGE_2_REQUIRED_FILES, failures)
  checkLocaleDomains(repoRoot, "stage2", STAGE_2_LOCALE_DOMAINS, failures)

  const testAudit = auditFramerailUnitTestAssertions(repoRoot)
  for (const file of testAudit.assertionFree) {
    failures.push({
      stage: "quality",
      check: "test-assertions",
      path: file,
      message: `unit test file has no assert/expect calls: ${file}`
    })
  }

  return {
    ok: failures.length === 0,
    stage1Ok: !failures.some((item) => item.stage === "stage1"),
    stage2Ok: !failures.some((item) => item.stage === "stage2"),
    qualityOk: !failures.some((item) => item.stage === "quality"),
    scannedUnitTests: testAudit.scanned,
    failures
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const repoRoot = resolve(import.meta.dirname, "..")
  const report = verifyReleaseReadiness(repoRoot)
  if (report.ok) {
    console.log(
      `release readiness: ok (stage1=pass, stage2=pass, quality=pass, unit_tests_audited=${report.scannedUnitTests})`
    )
    process.exitCode = 0
  } else {
    for (const failure of report.failures) {
      console.error(`[${failure.stage}:${failure.check}] ${failure.message}`)
    }
    console.error(`release readiness: ${report.failures.length} failure(s)`)
    process.exitCode = 1
  }
}
