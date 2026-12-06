import assert from "node:assert/strict"
import { fileURLToPath } from "node:url"
import { after, before, test } from "node:test"

import { createTestViteServer } from "./vite-test-server.ts"

const root = fileURLToPath(new URL("..", import.meta.url))

const CANONICAL_BODY =
  "Contact: mailto:security@wikijump.org\n" +
  "Preferred-Languages: en\n" +
  "Policy: https://github.com/Rokurolize/wikijump/blob/develop/SECURITY.md\n" +
  "Expires: 2027-12-06T00:00:00Z\n"

const CONTENT_TYPE = "text/plain; charset=utf-8"
const CACHE_CONTROL = "public, max-age=3600"

type RouteModule = {
  GET: (event: Record<string, never>) => Response
  HEAD: (event: Record<string, never>) => Response
}

type Routes = {
  securityTxt: RouteModule
  wellKnown: RouteModule
}

let previousWorkingDirectory: string
let vite: Awaited<ReturnType<typeof createTestViteServer>> | undefined
let routes: Routes

before(async () => {
  previousWorkingDirectory = process.cwd()
  process.chdir(root)
  vite = await createTestViteServer()
  routes = {
    securityTxt: (await vite.ssrLoadModule(
      "/src/routes/(app)/[x+2e]well-known/security.txt/+server.ts"
    )) as RouteModule,
    wellKnown: (await vite.ssrLoadModule(
      "/src/routes/(app)/[x+2e]well-known/+server.ts"
    )) as RouteModule
  }
})

after(async () => {
  if (vite) await vite.close()
  if (previousWorkingDirectory) process.chdir(previousWorkingDirectory)
})

test("GET serves the canonical security.txt bytes", async () => {
  const response = routes.securityTxt.GET({})
  assert.equal(response.status, 200)
  assert.equal(response.headers.get("content-type"), CONTENT_TYPE)
  assert.equal(response.headers.get("cache-control"), CACHE_CONTROL)
  assert.deepEqual(Buffer.from(await response.arrayBuffer()), Buffer.from(CANONICAL_BODY))
})

test("HEAD reports the security.txt metadata without a body", async () => {
  const response = routes.securityTxt.HEAD({})
  assert.equal(response.status, 200)
  assert.equal(response.headers.get("content-type"), CONTENT_TYPE)
  assert.equal(response.headers.get("cache-control"), CACHE_CONTROL)
  assert.equal(await response.text(), "")
})

test("the generic well-known parent keeps its unconfigured 404", async () => {
  const get = routes.wellKnown.GET({})
  assert.equal(get.status, 404)
  assert.equal(get.headers.get("content-type"), CONTENT_TYPE)
  assert.equal(
    await get.text(),
    "No .well-known resource is configured for this Framerail target.\n"
  )

  const head = routes.wellKnown.HEAD({})
  assert.equal(head.status, 404)
  assert.equal(head.headers.get("content-type"), CONTENT_TYPE)
  assert.equal(await head.text(), "")
})
