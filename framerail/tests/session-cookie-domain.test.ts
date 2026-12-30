import assert from "node:assert/strict"
import { after, before, test } from "node:test"

import { createTestViteServer } from "./vite-test-server.ts"

let vite: Awaited<ReturnType<typeof createTestViteServer>>
let sessionCookieDomain: typeof import("../src/lib/server/auth/session-cookie.ts").sessionCookieDomain

before(async () => {
  vite = await createTestViteServer()
  ;({ sessionCookieDomain } = await vite.ssrLoadModule(
    "/src/lib/server/auth/session-cookie.ts"
  ))
})

after(async () => {
  if (vite) await vite.close()
})

const withEnvironment = (values: Record<string, string>, body: () => void) => {
  const previous = Object.fromEntries(
    Object.keys(values).map((name) => [name, process.env[name]])
  )
  Object.assign(process.env, values)
  try {
    body()
  } finally {
    for (const [name, value] of Object.entries(previous)) {
      if (value === undefined) delete process.env[name]
      else process.env[name] = value
    }
  }
}

test("standing shares its session cookie across wikijump.localhost", () => {
  assert.equal(
    sessionCookieDomain("https://scp-wiki.wikijump.localhost/scp-173", "local"),
    "wikijump.localhost"
  )
  assert.equal(sessionCookieDomain("https://scp-jp.localhost/", "local"), undefined)
})

test("the local development stack never shares a cookie with standing", () => {
  withEnvironment({ WIKIJUMP_MAIN_DOMAIN: "wikijump.dev.localhost" }, () => {
    assert.equal(
      sessionCookieDomain(
        "https://scpaiueouiuiuiui.wikijump.dev.localhost:18443/start",
        "local"
      ),
      "wikijump.dev.localhost"
    )
    assert.equal(
      sessionCookieDomain("https://scp-wiki.wikijump.localhost/scp-173", "local"),
      undefined
    )
  })
})

test("the session cookie is never scoped to a files host", () => {
  for (const [environment, files] of [
    ["local", "wjfiles.localhost"],
    ["dev", "wjfiles.dev"],
    ["prod", "wjfiles.com"]
  ] as const) {
    assert.equal(
      sessionCookieDomain(
        `https://scp-wiki.${files}/local--files/page/a.html`,
        environment
      ),
      undefined,
      `${environment} files host`
    )
  }
})

test("only the main domain and its subdomains share the cookie", () => {
  assert.equal(sessionCookieDomain("https://wikijump.com/", "prod"), "wikijump.com")
  assert.equal(
    sessionCookieDomain("https://deep.site.wikijump.com/page", "prod"),
    "wikijump.com"
  )
  // A suffix that merely ends with the main domain's characters, without
  // the label boundary, is a different registrable domain.
  assert.equal(sessionCookieDomain("https://evilwikijump.com/", "prod"), undefined)
  assert.equal(sessionCookieDomain("https://evil-wikijump.com/", "prod"), undefined)
  assert.equal(
    sessionCookieDomain("https://wikijump.com.evil.example/", "prod"),
    undefined
  )
})

test("host boundary forms fail safe", () => {
  // Mixed-case hosts are normalized before the comparison.
  assert.equal(
    sessionCookieDomain("https://SCP-Wiki.WikiJump.Localhost/SCP-173", "local"),
    "wikijump.localhost"
  )
  // A trailing-dot host does not match, so the cookie stays host-only
  // instead of being shared more widely than intended.
  assert.equal(sessionCookieDomain("https://scp-wiki.wikijump.com./", "prod"), undefined)
  // An internationalized subdomain is compared in its punycode form.
  assert.equal(
    sessionCookieDomain("https://bücher.wikijump.com/", "prod"),
    "wikijump.com"
  )
  // A malformed URL yields no shared domain.
  assert.equal(sessionCookieDomain("not a url", "prod"), undefined)
})

test("no deployment puts its files domain under the cookie's main domain", async () => {
  const { platformDomains } = await vite.ssrLoadModule(
    "/src/lib/server/platform-domains.ts"
  )
  for (const deploymentEnvironment of ["local", "dev", "prod"]) {
    const { main, files } = platformDomains({ deploymentEnvironment })
    assert.notEqual(files, main, deploymentEnvironment)
    assert.ok(
      !files.endsWith(`.${main}`),
      `${deploymentEnvironment}: ${files} is under ${main}`
    )
  }
})
