import { strict as assert } from "node:assert"
import test from "node:test"

import { createServer } from "vite"

test("building the server configuration refuses a disabled origin check in production", async () => {
  // A production deployment that disables the CSRF origin check must
  // refuse to start, because the guard it controls is the only origin
  // check for cookie-authenticated state-changing requests. The refusal
  // has to surface while the server configuration is being built, which
  // is what constructing a server here exercises.
  const previousEnv = process.env.FRAMERAIL_ENV
  const previousSwitch = process.env.FRAMERAIL_CSRF_CHECK_ORIGIN
  process.env.FRAMERAIL_ENV = "prod"
  process.env.FRAMERAIL_CSRF_CHECK_ORIGIN = "false"
  let server: Awaited<ReturnType<typeof createServer>> | undefined
  try {
    await assert.rejects(async () => {
      server = await createServer({
        appType: "custom",
        logLevel: "silent",
        server: { middlewareMode: true, watch: null, ws: false }
      })
      await server.ssrLoadModule("/src/lib/server/cross-site-post.ts")
    }, /FRAMERAIL_CSRF_CHECK_ORIGIN=false is not allowed/u)
  } finally {
    if (server) await server.close()
    if (previousEnv === undefined) delete process.env.FRAMERAIL_ENV
    else process.env.FRAMERAIL_ENV = previousEnv
    if (previousSwitch === undefined) delete process.env.FRAMERAIL_CSRF_CHECK_ORIGIN
    else process.env.FRAMERAIL_CSRF_CHECK_ORIGIN = previousSwitch
  }
})
