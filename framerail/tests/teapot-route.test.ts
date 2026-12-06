import assert from "node:assert/strict"
import {
  createServer as createHttpServer,
  request as httpRequest,
  type IncomingHttpHeaders,
  type Server
} from "node:http"
import { fileURLToPath } from "node:url"
import { after, before, test } from "node:test"

import { createTestViteServer } from "./vite-test-server.ts"

const root = fileURLToPath(new URL("..", import.meta.url))
const siteHeaders = {
  "X-Wikijump-Site-Id": "17",
  "X-Wikijump-Site-Slug": "test"
}
const endpointMethods = [
  "GET",
  "HEAD",
  "POST",
  "PUT",
  "PATCH",
  "DELETE",
  "OPTIONS",
  "QUERY"
]

let previousWorkingDirectory: string | undefined
let vite: Awaited<ReturnType<typeof createTestViteServer>>
let server: Server | undefined
let port: number

before(async () => {
  previousWorkingDirectory = process.cwd()
  process.chdir(root)
  vite = await createTestViteServer()
  const boundServer = createHttpServer((request, response) =>
    vite.middlewares(request, response)
  )
  server = boundServer
  await new Promise<void>((resolve) => boundServer.listen(0, "127.0.0.1", resolve))
  const address = boundServer.address()
  if (address === null || typeof address === "string") {
    throw new Error("teapot route test server did not bind a TCP port")
  }
  port = address.port
})

after(async () => {
  if (server) {
    const closing = server
    await new Promise((resolve) => closing.close(resolve))
  }
  await vite.close()
  if (previousWorkingDirectory) process.chdir(previousWorkingDirectory)
})

function requestTeapot(method: string) {
  return new Promise<{ status: number; headers: IncomingHttpHeaders; body: string }>(
    (resolve, reject) => {
      const request = httpRequest(
        {
          host: "127.0.0.1",
          port,
          path: "/teapot",
          method,
          headers: { ...siteHeaders, accept: "text/html" }
        },
        (response) => {
          let body = ""
          response.setEncoding("utf8")
          response.on("data", (chunk: string) => (body += chunk))
          response.on("end", () =>
            resolve({ status: response.statusCode ?? 0, headers: response.headers, body })
          )
        }
      )
      request.on("error", reject)
      request.end()
    }
  )
}

test("GET /teapot returns HTTP 418 with the plain-text teapot body", async () => {
  const response = await requestTeapot("GET")

  assert.equal(response.status, 418)
  assert.equal(response.headers["content-type"], "text/plain")
  assert.equal(response.body, "I'm a Teapot")
})

test("every endpoint method returns HTTP 418 with the plain-text teapot body", async () => {
  for (const method of endpointMethods) {
    const response = await requestTeapot(method)

    assert.equal(response.status, 418, `${method} status`)
    assert.equal(response.headers["content-type"], "text/plain", `${method} content type`)
    if (method !== "HEAD") {
      assert.equal(response.body, "I'm a Teapot", `${method} body`)
    }
  }
})
