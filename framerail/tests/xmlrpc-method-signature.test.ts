import { strict as assert } from "node:assert"
import { after, test } from "node:test"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

const hooks = registerNodeTestModuleHooks()
const { dispatchXmlRpcCall } = await import("../src/lib/server/xmlrpc/methods.ts")
const { serializeMethodResponse } = await import("../src/lib/server/xmlrpc/protocol.ts")
after(() => hooks.deregister())

test("system.multicall signature matches Wikidot", async () => {
  const signature = await dispatchXmlRpcCall(
    { methodName: "system.methodSignature", params: ["system.multicall"] },
    { allowMulticall: true, requestIp: "127.0.0.1" }
  )
  const xml = serializeMethodResponse(signature)

  assert.match(xml, /<name>returnType<\/name><value><string>void<\/string><\/value>/)
  assert.match(
    xml,
    /<name>parameters<\/name><value><array><data><value><string>array<\/string><\/value><\/data><\/array><\/value>/
  )
  assert.doesNotMatch(xml, /<string>struct<\/string>/)
})
