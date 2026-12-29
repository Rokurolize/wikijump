import assert from "node:assert/strict"
import { existsSync, statSync } from "node:fs"
import { registerHooks } from "node:module"
import { dirname, resolve as resolvePath, sep } from "node:path"
import { after, before, test } from "node:test"
import { fileURLToPath, pathToFileURL } from "node:url"

const root = fileURLToPath(new URL("..", import.meta.url))
const srcRoot = fileURLToPath(new URL("../src", import.meta.url))
const libRoot = fileURLToPath(new URL("../src/lib", import.meta.url))

const probeFile = (base: string): string | null => {
  for (const candidate of [`${base}.ts`, `${base}.js`, `${base}/index.ts`, base]) {
    try {
      if (existsSync(candidate) && statSync(candidate).isFile()) return candidate
    } catch {
      // Keep probing the remaining candidates.
    }
  }
  return null
}

// messages.ts is loaded through Node's own TypeScript support so the V8
// coverage for it stays in source coordinates: the Babel transform jiti uses
// hoists and re-pads this file's multi-line import header, which warps its
// line mapping and reported executed lines as missed. The hook only adds the
// two resolutions Node lacks for this module graph (the $lib alias and
// extensionless relative imports) and only for importers under src/, so no
// other test file's loading is affected.
const hooks = registerHooks({
  resolve: (specifier, context, nextResolve) => {
    const parent = context.parentURL
    if (parent?.startsWith("file:") && fileURLToPath(parent).startsWith(srcRoot + sep)) {
      if (specifier.startsWith("$lib/")) {
        const found = probeFile(resolvePath(libRoot, specifier.slice("$lib/".length)))
        if (found) return { url: pathToFileURL(found).href, shortCircuit: true }
      } else if (
        (specifier.startsWith("./") || specifier.startsWith("../")) &&
        !/\.(?:ts|js|mjs|cjs|json|svelte)$/.test(specifier)
      ) {
        const found = probeFile(resolvePath(dirname(fileURLToPath(parent)), specifier))
        if (found) return { url: pathToFileURL(found).href, shortCircuit: true }
      }
    }
    return nextResolve(specifier, context)
  }
})

let previousWorkingDirectory: string
let messagesModule: typeof import("../src/lib/server/load/messages.ts")

before(async () => {
  previousWorkingDirectory = process.cwd()
  process.chdir(root)
  messagesModule = await import("../src/lib/server/load/messages.ts")
})

after(() => {
  hooks.deregister()
  process.chdir(previousWorkingDirectory)
})

const input = {
  draftId: "",
  composeKey: "valid-compose-key",
  recipientsText: "recipient",
  subject: "subject",
  wikitext: "body",
  replyTo: null,
  locale: "en"
}

test("composeDraftSession retires expired idle entries before creating a session", async () => {
  messagesModule.resetComposeDraftSessionsForTest()
  const realNow = Date.now
  let now = realNow()
  Date.now = () => now
  try {
    await messagesModule.withComposeDraftSessionForTest(
      "expired-entry",
      async () => undefined
    )
    now += 10 * 60 * 1000
    await messagesModule.withComposeDraftSessionForTest(
      "new-entry",
      async () => undefined
    )
    assert.equal(messagesModule.composeDraftSessionCountForTest(), 1)
    messagesModule.retireIdleComposeDraftSessionsForTest()
    assert.equal(messagesModule.composeDraftSessionCountForTest(), 1)
  } finally {
    Date.now = realNow
  }
  messagesModule.resetComposeDraftSessionsForTest()
})

test("composeDraftSession evicts a recent idle entry at the session limit", async () => {
  messagesModule.resetComposeDraftSessionsForTest()
  for (let index = 0; index < 1024; index += 1) {
    await messagesModule.withComposeDraftSessionForTest(
      `idle-${index}`,
      async () => undefined
    )
  }
  await messagesModule.withComposeDraftSessionForTest("new-entry", async () => undefined)
  assert.equal(messagesModule.composeDraftSessionCountForTest(), 1024)
  messagesModule.resetComposeDraftSessionsForTest()
})

test("compose draft sessions stay capped when every entry is active", async () => {
  messagesModule.resetComposeDraftSessionsForTest()
  const pending = new Promise<void>(() => undefined)
  for (let index = 0; index < 1024; index += 1) {
    void messagesModule.withComposeDraftSessionForTest(
      `active-${index}`,
      async () => pending
    )
  }
  await assert.rejects(
    messagesModule.withComposeDraftSessionForTest("overflow", async () => undefined),
    /Too many active compose sessions/
  )
  assert.equal(messagesModule.composeDraftSessionCountForTest(), 1024)
  messagesModule.resetComposeDraftSessionsForTest()
})

test("runComposeAction returns 503 when every session is active", async () => {
  messagesModule.resetComposeDraftSessionsForTest()
  const pending = new Promise<void>(() => undefined)
  for (let index = 0; index < 1024; index += 1) {
    void messagesModule.withComposeDraftSessionForTest(
      `active-${index}`,
      async () => pending
    )
  }

  const result = await messagesModule.runComposeActionForTest(
    { cookies: { get: () => "session-token" } } as never,
    input,
    async () => "unexpected"
  )
  assert.equal((result as { status?: number }).status, 503)
  messagesModule.resetComposeDraftSessionsForTest()
})

test("runComposeAction propagates non-limit errors with a valid session key", async () => {
  messagesModule.resetComposeDraftSessionsForTest()
  await assert.rejects(
    messagesModule.runComposeActionForTest(
      { cookies: { get: () => "session-token" } } as never,
      input,
      async () => {
        throw new Error("compose operation failed")
      }
    ),
    /compose operation failed/
  )
  messagesModule.resetComposeDraftSessionsForTest()
})

test("runComposeAction bypasses draft serialization without a session token", async () => {
  messagesModule.resetComposeDraftSessionsForTest()
  const result = await messagesModule.runComposeActionForTest(
    { cookies: { get: () => undefined } } as never,
    { ...input, composeKey: "" },
    async (session) => session
  )
  assert.equal(result, undefined)
})
