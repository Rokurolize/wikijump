import { strict as assert } from "node:assert"
import test from "node:test"
import { createJiti } from "jiti"

const { parseXmlRpcCall, xmlRpcPatternCacheProbe, xmlRpcPatternCacheSizes } =
  await createJiti(import.meta.url).import<{
    parseXmlRpcCall: typeof import("../src/lib/server/xmlrpc/protocol.ts").parseXmlRpcCall
    xmlRpcPatternCacheProbe: typeof import("../src/lib/server/xmlrpc/protocol.ts").xmlRpcPatternCacheProbe
    xmlRpcPatternCacheSizes: typeof import("../src/lib/server/xmlrpc/protocol.ts").xmlRpcPatternCacheSizes
  }>("../src/lib/server/xmlrpc/protocol.ts")

test("XML-RPC caches patterns for valid protocol tags", () => {
  const call =
    "<methodCall><methodName>accounts.getInfo</methodName><params>" +
    "<param><value><array><data><value><string>ok</string></value></data></array>" +
    "</value></param></params></methodCall>"

  assert.deepEqual(parseXmlRpcCall(call), {
    methodName: "accounts.getInfo",
    params: [["ok"]]
  })
  const sizes = xmlRpcPatternCacheSizes()
  assert.ok(sizes.open > 0)
  assert.equal(sizes.open, sizes.closing)
  assert.ok(sizes.open <= 17)
})

test("XML-RPC unique unknown tags do not grow pattern caches", () => {
  const before = xmlRpcPatternCacheSizes()
  for (let index = 0; index < 10_000; index += 1) {
    const tag = `attacker-${index}`
    xmlRpcPatternCacheProbe(tag)
    assert.throws(() =>
      parseXmlRpcCall(
        `<methodCall><methodName>m</methodName><${tag}>x</${tag}></methodCall>`
      )
    )
  }
  assert.deepEqual(xmlRpcPatternCacheSizes(), before)
})
