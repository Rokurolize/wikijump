import assert from "node:assert/strict"
import test from "node:test"
import * as sass from "sass"
import {
  blockedFilesystemImporter,
  compileWorkerRequest,
  sassCompileError
} from "../src/lib/server/sass-compile-worker.ts"
import { MAX_SASS_SOURCE_BYTES } from "../src/lib/server/sass-compile-protocol.ts"

const request = { source: ".valid { color: red; }", syntax: "scss", style: "compressed" }

test("the worker sends one response and closes the IPC channel", () => {
  const results: unknown[] = []
  let disconnected = false
  Object.assign(process, {
    send(value: unknown, done: () => void) {
      results.push(value)
      done()
    },
    disconnect() {
      disconnected = true
    }
  })
  try {
    process.emit("message", request, undefined)
    process.emit("message", request, undefined)
    assert.deepEqual(results, [
      { ok: true, css: ".valid{color:red}", syntax: "scss", style: "compressed" }
    ])
    assert.equal(disconnected, true)
  } finally {
    delete process.send
    delete process.disconnect
  }
})

test("the worker validates the input and handles both Sass syntaxes", () => {
  for (const input of [
    null,
    [],
    {},
    { ...request, source: "x".repeat(MAX_SASS_SOURCE_BYTES + 1) },
    { ...request, syntax: "bad" },
    { ...request, style: "bad" }
  ]) {
    assert.deepEqual(compileWorkerRequest(input), {
      ok: false,
      status: 400,
      error: "Invalid Sass compiler request."
    })
  }
  const result = compileWorkerRequest({
    source: ".item\n  color: red",
    syntax: "indented",
    style: "expanded"
  })
  assert.equal(result.ok, true)
  assert.match(result.css, /color: red/u)
})

test("the worker blocks imports and limits diagnostic bytes", () => {
  assert.equal(blockedFilesystemImporter.load(new URL("file:///not-loaded.scss")), null)
  const blocked = compileWorkerRequest({ ...request, source: '@use "disallowed";' })
  assert.equal(blocked.ok, false)
  assert.match(blocked.error, /imports are not permitted/u)
  const large = compileWorkerRequest({
    ...request,
    source: `@error "${"界".repeat(3000)}";`
  })
  assert.equal(large.ok, false)
  assert.equal(large.error, "Sass diagnostic exceeds maximum size.")
  const withoutSpan = Object.create(sass.Exception.prototype, {
    sassMessage: { value: "" },
    message: { value: "Missing location" },
    span: { value: undefined }
  })
  assert.deepEqual(sassCompileError(withoutSpan), {
    ok: false,
    status: 400,
    error: "Missing location",
    line: undefined,
    column: undefined
  })
  assert.deepEqual(sassCompileError(new Error("internal details")), {
    ok: false,
    status: 400,
    error: "Sass compilation failed."
  })
})

test("the worker rejects oversized CSS before IPC", () => {
  const result = compileWorkerRequest({
    ...request,
    source: `@for $i from 1 through 250 { .item-#{$i} { font-family: "${"x".repeat(9000)}"; } }`
  })
  assert.equal(result.ok, false)
  assert.equal(result.status, 413)
})
