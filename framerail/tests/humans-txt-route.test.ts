import assert from "node:assert/strict"
import { fileURLToPath } from "node:url"
import { after, before, test } from "node:test"

import { createTestViteServer } from "./vite-test-server.ts"

const root = fileURLToPath(new URL("..", import.meta.url))

const CONTENT_TYPE = "text/plain; charset=utf-8"
const CACHE_CONTROL = "public, max-age=3600"

type RouteModule = {
  GET: (event: Record<string, never>) => Response
  HEAD: (event: Record<string, never>) => Response
}

let previousWorkingDirectory: string
let vite: Awaited<ReturnType<typeof createTestViteServer>> | undefined
let humansTxt: RouteModule

before(async () => {
  previousWorkingDirectory = process.cwd()
  process.chdir(root)
  vite = await createTestViteServer()
  humansTxt = (await vite.ssrLoadModule(
    "/src/routes/(app)/humans.txt/+server.ts"
  )) as RouteModule
})

after(async () => {
  if (vite) await vite.close()
  if (previousWorkingDirectory) process.chdir(previousWorkingDirectory)
})

test("GET serves humans.txt describing Wikijump", async () => {
  const response = humansTxt.GET({})
  assert.equal(response.status, 200)
  assert.equal(response.headers.get("content-type"), CONTENT_TYPE)
  assert.equal(response.headers.get("cache-control"), CACHE_CONTROL)
  const body = await response.text()
  assert.match(body, /Name: Wikijump/)
  assert.match(body, /About: \/-\/about/)
  assert.match(body, /Deepwell/)
  assert.match(body, /Framerail/)
  assert.ok(body.endsWith("\n"))
})

test("HEAD reports humans.txt headers without a body", async () => {
  const response = humansTxt.HEAD({})
  assert.equal(response.status, 200)
  assert.equal(response.headers.get("content-type"), CONTENT_TYPE)
  assert.equal(response.headers.get("cache-control"), CACHE_CONTROL)
  assert.equal(await response.text(), "")
})
