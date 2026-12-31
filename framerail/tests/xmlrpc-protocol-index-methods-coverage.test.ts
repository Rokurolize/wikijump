import { strict as assert } from "node:assert"
import { after, afterEach, beforeEach, describe, test } from "node:test"

import type { XmlRpcCall, XmlRpcValue } from "../src/lib/server/xmlrpc/protocol.ts"
import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

const hooks = registerNodeTestModuleHooks()
const {
  XmlRpcFault,
  faultResponse,
  parseXmlRpcCall,
  serializeMethodResponse,
  xmlResponse
} = await import("../src/lib/server/xmlrpc/protocol.ts")
const { MAX_XML_RPC_BODY_BYTES, handleXmlRpcRequest } =
  await import("../src/lib/server/xmlrpc/index.ts")
const { dispatchXmlRpcCall } = await import("../src/lib/server/xmlrpc/methods.ts")
const { client } = await import("../src/lib/server/deepwell/index.ts")
after(() => hooks.deregister())

const errorPredicate =
  (faultCode: number, faultString: string | RegExp, httpStatus?: number) =>
  (error: unknown) => {
    assert.ok(error instanceof XmlRpcFault, `Expected XmlRpcFault, got ${String(error)}`)
    assert.equal(error.faultCode, faultCode)
    if (typeof faultString === "string") assert.equal(error.faultString, faultString)
    else assert.match(error.faultString, faultString)
    if (httpStatus !== undefined) assert.equal(error.httpStatus, httpStatus)
    return true
  }

const expectFault = (
  callback: () => unknown,
  faultCode: number,
  faultString: string | RegExp,
  httpStatus?: number
) => {
  assert.throws(callback, errorPredicate(faultCode, faultString, httpStatus))
}

const expectRejectsFault = async (
  promise: Promise<unknown>,
  faultCode: number,
  faultString: string | RegExp,
  httpStatus?: number
) => {
  await assert.rejects(promise, errorPredicate(faultCode, faultString, httpStatus))
}

const methodCallXml = (methodName: string, paramsXml = "") =>
  `<methodCall><methodName>${methodName}</methodName>${paramsXml}</methodCall>`

const singleParamXml = (valueContent: string) =>
  `<params><param><value>${valueContent}</value></param></params>`

const parseSingleParam = (valueContent: string, methodName = "m") =>
  parseXmlRpcCall(methodCallXml(methodName, singleParamXml(valueContent)))

describe("XML-RPC protocol coverage", () => {
  test("parses method calls with BOM, declarations, whitespace, and every value form", () => {
    const scoped = parseXmlRpcCall(
      `\uFEFF<?XML version="1.0" encoding="UTF-8"?>\n  <methodCall>\n` +
        `    <methodName> &lt;system.listMethods&gt; </methodName>\n` +
        `    <params />\n  </methodCall>\n`
    )
    assert.deepEqual(scoped, { methodName: "<system.listMethods>", params: [] })

    assert.deepEqual(
      parseXmlRpcCall("<methodCall><methodName>plain</methodName></methodCall>"),
      { methodName: "plain", params: [] }
    )
    assert.deepEqual(
      parseXmlRpcCall(
        "<methodCall><methodName>empty</methodName><params></params></methodCall>"
      ),
      { methodName: "empty", params: [] }
    )

    const xml = methodCallXml(
      "sample",
      `<params>
        <param><value> plain </value></param>
        <param><value /></param>
        <param><value>   </value></param>
        <param><value><string>  text &amp; &lt;x&gt; &quot;q&quot; &apos;a&apos; &#65; &#x42; &#x1F600;</string></value></param>
        <param><value><string /></value></param>
        <param><value><int> -42 </int></value></param>
        <param><value><i4>+2147483647</i4></value></param>
        <param><value><int>-2147483648</int></value></param>
        <param><value><boolean>1</boolean></value></param>
        <param><value><boolean> 0 </boolean></value></param>
        <param><value><double> .5 </double></value></param>
        <param><value><double>5.</double></value></param>
        <param><value><double>+1.25</double></value></param>
        <param><value><double>-0.5</double></value></param>
        <param><value><nil /></value></param>
        <param><value><array><data /></array></value></param>
        <param><value><array><data><value><int>1</int></value><value /></data></array></value></param>
        <param><value><struct /></value></param>
        <param><value><struct><member><name>a</name><value><int>1</int></value></member><member><name>nil</name><value><nil/></value></member><member><name>__proto__</name><value><string>safe</string></value></member></struct></value></param>
        <param><value><string > spaced tag </string ></value></param>
        <param><value>  <int>7</int>  </value></param>
      </params>`
    )
    const call = parseXmlRpcCall(xml)
    assert.equal(call.methodName, "sample")
    assert.deepEqual(JSON.parse(JSON.stringify(call.params)), [
      " plain ",
      "",
      "   ",
      `  text & <x> "q" 'a' A B ${String.fromCodePoint(0x1f600)}`,
      "",
      -42,
      2147483647,
      -2147483648,
      true,
      false,
      0.5,
      5,
      1.25,
      -0.5,
      null,
      [],
      [1, ""],
      {},
      { a: 1, nil: null, ["__proto__"]: "safe" },
      " spaced tag ",
      7
    ])
  })

  test("parses tightly packed params and whitespace around nested elements", () => {
    const call = parseXmlRpcCall(
      `<methodCall><methodName>tight</methodName><params><param><value><array>` +
        `<data><value><string>a</string></value><value><struct><member><name>x</name>` +
        `<value><boolean>1</boolean></value></member></struct></value></data></array>` +
        `</value></param><param><value><i4>9</i4></value></param></params></methodCall>`
    )
    assert.equal(call.methodName, "tight")
    assert.deepEqual(JSON.parse(JSON.stringify(call.params)), [["a", { x: true }], 9])
  })

  test("rejects malformed methodCall and param structure with precise faults", () => {
    const cases: [string, string][] = [
      [
        "<!-- comment --><methodCall><methodName>m</methodName></methodCall>",
        "XML-RPC comments are not supported"
      ],
      ["", "Missing XML-RPC <methodCall> element"],
      [
        "<other><methodCall><methodName>m</methodName></methodCall></other>",
        "Missing XML-RPC <methodCall> element"
      ],
      ["<methodCall x", "Missing XML-RPC <methodCall> element"],
      ["<methodCall><methodName>m</methodName>", "Unclosed XML-RPC <methodCall> element"],
      [
        "<methodCall><methodName>m</methodName></methodCall",
        "Unclosed XML-RPC <methodCall> element"
      ],
      [
        "<methodCall>junk<methodName>m</methodName></methodCall>",
        "Unexpected XML-RPC content in <methodCall> element"
      ],
      [
        "<methodCall><methodName>m</methodName>junk<params /></methodCall>",
        "Unexpected XML-RPC content in <methodCall> element"
      ],
      [
        "<methodCall><methodName>m</methodName><params />junk</methodCall>",
        "Unexpected XML-RPC content in <methodCall> element"
      ],
      [
        "<methodCall><methodName>m</methodName>junk</methodCall>",
        "Unexpected XML-RPC content in <methodCall> element"
      ],
      [
        "<methodCall><methodName>m</methodName><methodName>n</methodName></methodCall>",
        "Unexpected XML-RPC content in <methodCall> element"
      ],
      ["<methodCall><params /></methodCall>", "Missing XML-RPC <methodName> element"],
      [
        "<methodCall><methodName>   </methodName></methodCall>",
        "XML-RPC methodName must not be empty"
      ],
      [
        "<methodCall><methodName>m</methodName><params>junk<param><value>1</value></param></params></methodCall>",
        "Unexpected XML-RPC content in <params> element"
      ],
      [
        "<methodCall><methodName>m</methodName><params><param><value>1</value>junk</param></params></methodCall>",
        "Unexpected XML-RPC content in <param> element"
      ],
      [
        "<methodCall><methodName>m</methodName><params><param>junk<value>1</value></param></params></methodCall>",
        "Unexpected XML-RPC content in <param> element"
      ],
      [
        "<methodCall><methodName>m</methodName><params><param><value>1</value><value>2</value></param></params></methodCall>",
        "Unexpected XML-RPC content in <param> element"
      ],
      [
        "<methodCall><methodName>m</methodName><params><param></param></params></methodCall>",
        "Missing XML-RPC <value> element"
      ],
      [
        "<methodCall><methodName>m</methodName><params><param><value>1</value></param>junk</params></methodCall>",
        "Unexpected XML-RPC content in <params> element"
      ],
      [
        "<methodCall><methodName>m</methodName><params><param><value>1</param></value></params></methodCall>",
        "Unclosed XML-RPC <value> element"
      ]
    ]

    for (const [xml, message] of cases) {
      expectFault(() => parseXmlRpcCall(xml), -32600, message)
    }
  })

  test("rejects unsupported, invalid, and malformed XML-RPC values", () => {
    const unsupportedCases = [
      "<foo>bar</foo>",
      "<string>x</string>junk",
      "<string>x</string><string>y</string>",
      "<nil></nil>",
      "<base64>AA==</base64>",
      "<dateTime.iso8601>2026-01-01T00:00:00Z</dateTime.iso8601>",
      "<intx>1</intx>",
      "<intA>1</intA>",
      "<int1>1</int1>",
      "<int:>1</int:>",
      "<int_>1</int_>",
      "<int->1</int->",
      "<int.>1</int.>",
      "<int;>1</int;>",
      "<valuex>x</valuex>"
    ]
    for (const valueContent of unsupportedCases) {
      expectFault(
        () => parseSingleParam(valueContent),
        -32602,
        "Unsupported XML-RPC value type"
      )
    }

    for (const valueContent of [
      "<int>abc</int>",
      "<int></int>",
      "<int>1.5</int>",
      "<int>++1</int>",
      "<int>2147483648</int>",
      "<int>-2147483649</int>",
      "<i4>x</i4>"
    ]) {
      expectFault(
        () => parseSingleParam(valueContent),
        -32602,
        "Invalid XML-RPC integer value"
      )
    }

    for (const valueContent of [
      "<boolean>true</boolean>",
      "<boolean>2</boolean>",
      "<boolean></boolean>"
    ]) {
      expectFault(
        () => parseSingleParam(valueContent),
        -32602,
        "Invalid XML-RPC boolean value"
      )
    }

    for (const valueContent of [
      "<double></double>",
      "<double>1</double>",
      "<double>.</double>",
      "<double>1e3</double>",
      "<double>Infinity</double>",
      "<double>NaN</double>",
      "<double>+</double>",
      "<double>1.2.3</double>",
      `<double>${"9".repeat(400)}.0</double>`
    ]) {
      expectFault(
        () => parseSingleParam(valueContent),
        -32602,
        "Invalid XML-RPC double value"
      )
    }

    for (const valueContent of [
      "<string>a<b</string>",
      "<string>a & b</string>",
      "<string>&bad;</string>",
      "<string>&#x;</string>",
      "<string>a\u0000b</string>"
    ]) {
      expectFault(
        () => parseSingleParam(valueContent),
        -32600,
        "Invalid XML character data"
      )
    }

    for (const valueContent of [
      "<string>&#0;</string>",
      "<string>&#xD800;</string>",
      "<string>&#xFFFE;</string>",
      "<string>&#x110000;</string>",
      `<string>&#${"9".repeat(400)};</string>`
    ]) {
      expectFault(
        () => parseSingleParam(valueContent),
        -32600,
        "Invalid XML character reference"
      )
    }

    for (const [valueContent, message] of [
      ["<array></array>", "Missing XML-RPC <data> element"],
      ["<array>junk<data /></array>", "Unexpected XML-RPC content in <array> element"],
      ["<array><data />junk</array>", "Unexpected XML-RPC content in <array> element"],
      [
        "<array><data>junk</data></array>",
        "Unexpected XML-RPC content in <data> element"
      ],
      [
        "<array><data><value>1</value>junk</data></array>",
        "Unexpected XML-RPC content in <data> element"
      ]
    ] as const) {
      expectFault(() => parseSingleParam(valueContent), -32600, message)
    }

    for (const [valueContent, faultCode, message] of [
      ["<struct><member></member></struct>", -32600, "Missing XML-RPC <name> element"],
      [
        "<struct>junk<member><name>a</name><value>1</value></member></struct>",
        -32600,
        "Unexpected XML-RPC content in <struct> element"
      ],
      [
        "<struct><member>junk<name>a</name><value>1</value></member></struct>",
        -32600,
        "Unexpected XML-RPC content in <member> element"
      ],
      [
        "<struct><member><name>a</name>junk<value>1</value></member></struct>",
        -32600,
        "Unexpected XML-RPC content in <member> element"
      ],
      [
        "<struct><member><name>a</name><value>1</value>junk</member></struct>",
        -32600,
        "Unexpected XML-RPC content in <member> element"
      ],
      [
        "<struct><member><name>a</name></member></struct>",
        -32600,
        "Missing XML-RPC <value> element"
      ],
      [
        "<struct><member><name>a</name><value>1</value></member>junk</struct>",
        -32600,
        "Unexpected XML-RPC content in <struct> element"
      ],
      [
        "<struct><member><name>a</name><value>1</value></member><member><name>a</name><value><int>2</int></value></member></struct>",
        -32602,
        "Duplicate XML-RPC struct member: a"
      ],
      [
        "<struct><member><name>__proto__</name><value>1</value></member><member><name>__proto__</name><value>2</value></member></struct>",
        -32602,
        "Duplicate XML-RPC struct member: __proto__"
      ],
      [
        "<struct><member><name>a</name><value><string>x</string>junk</value></member></struct>",
        -32602,
        "Unsupported XML-RPC value type"
      ]
    ] as const) {
      expectFault(() => parseSingleParam(valueContent), faultCode, message)
    }
  })

  test("covers malformed nesting and closing-tag scanning branches", () => {
    expectFault(
      () =>
        parseXmlRpcCall(
          "<methodCall><methodName>m</methodName><params><param>" +
            "<value>x</valueX></value></param></params></methodCall>"
        ),
      -32600,
      "Invalid XML character data"
    )

    expectFault(
      () => parseSingleParam("<string </string>"),
      -32602,
      "Unsupported XML-RPC value type"
    )

    expectFault(
      () =>
        parseXmlRpcCall(
          "<methodCall><methodName>m</methodName><params><param>" +
            "<value><struct><member><name>a</name><value>x</member>" +
            "</value></struct></value></param></params></methodCall>"
        ),
      -32600,
      "Unclosed XML-RPC <value> element"
    )
  })

  test("enforces value nesting depth and the structural node budget", () => {
    let nested = "<value><int>1</int></value>"
    for (let index = 0; index < 65; index += 1) {
      nested = `<value><array><data>${nested}</data></array></value>`
    }
    expectFault(
      () =>
        parseXmlRpcCall(
          methodCallXml("deep", `<params><param>${nested}</param></params>`)
        ),
      -32602,
      "XML-RPC value nesting exceeds the maximum depth"
    )

    const child = "<value><int>1</int></value>"
    const wide = `<value><array><data>${child.repeat(40_001)}</data></array></value>`
    expectFault(
      () =>
        parseXmlRpcCall(methodCallXml("wide", `<params><param>${wide}</param></params>`)),
      -32602,
      "XML-RPC request exceeds the structural node budget"
    )
  })

  test("accepts valid XML characters and numeric references", () => {
    const validText = "\t\n\r \uD7FF\uE000\uFFFD\u{10000}\u{10FFFF}"
    const parsed = parseSingleParam(`<string>${validText}</string>`)
    assert.deepEqual(parsed.params, [validText])

    for (const [reference, expected] of [
      ["&#9;", "\t"],
      ["&#10;", "\n"],
      ["&#13;", "\r"],
      ["&#32;", " "],
      ["&#xD7FF;", "\uD7FF"],
      ["&#xE000;", "\uE000"],
      ["&#xFFFD;", "\uFFFD"],
      ["&#x10000;", "\u{10000}"],
      ["&#x10FFFF;", "\u{10FFFF}"],
      ["&#65;", "A"]
    ] as const) {
      const result = parseSingleParam(`<string>${reference}</string>`)
      assert.deepEqual(result.params, [expected])
    }

    for (const invalid of [
      "\u0000",
      "\u0008",
      "\u000B",
      "\u000C",
      "\u001F",
      "\uD800",
      "\uDFFF",
      "\uFFFE",
      "\uFFFF"
    ]) {
      expectFault(
        () => parseSingleParam(`<string>${invalid}</string>`),
        -32600,
        "Invalid XML character data"
      )
      expectFault(
        () => serializeMethodResponse(invalid),
        -32603,
        "Cannot serialize XML-RPC string value"
      )
    }
  })

  test("serializes every XML-RPC value type, faults, and responses", async () => {
    const value = {
      nil: null,
      yes: true,
      no: false,
      int: 42,
      intMin: -2147483648,
      intMax: 2147483647,
      big: 2147483648,
      negativeBig: -2147483649,
      double: 1.5,
      small: 1e-7,
      negativeSmall: -1e-7,
      fractionalSmall: 1.23e-7,
      string: `a&b<c>d"e`,
      emptyArray: [],
      array: [null, 1, true, "x"],
      struct: { nested: { value: 0 } }
    } as unknown as XmlRpcValue
    const xml = serializeMethodResponse(value)
    assert.ok(xml.startsWith(`<?xml version="1.0"?><methodResponse><params><param>`))
    assert.match(xml, /<name>nil<\/name><value><nil \/><\/value>/u)
    assert.match(xml, /<name>yes<\/name><value><boolean>1<\/boolean><\/value>/u)
    assert.match(xml, /<name>no<\/name><value><boolean>0<\/boolean><\/value>/u)
    assert.match(xml, /<name>int<\/name><value><int>42<\/int><\/value>/u)
    assert.match(xml, /<name>intMin<\/name><value><int>-2147483648<\/int><\/value>/u)
    assert.match(xml, /<name>intMax<\/name><value><int>2147483647<\/int><\/value>/u)
    assert.match(xml, /<name>big<\/name><value><double>2147483648\.0<\/double><\/value>/u)
    assert.match(
      xml,
      /<name>negativeBig<\/name><value><double>-2147483649\.0<\/double><\/value>/u
    )
    assert.match(xml, /<name>double<\/name><value><double>1\.5<\/double><\/value>/u)
    assert.match(xml, /<name>small<\/name><value><double>0\.0000001<\/double><\/value>/u)
    assert.match(
      xml,
      /<name>negativeSmall<\/name><value><double>-0\.0000001<\/double><\/value>/u
    )
    assert.match(
      xml,
      /<name>fractionalSmall<\/name><value><double>0\.000000123<\/double><\/value>/u
    )
    assert.match(xml, /<string>a&amp;b&lt;c&gt;d&quot;e<\/string>/u)
    assert.match(
      xml,
      /<name>emptyArray<\/name><value><array><data><\/data><\/array><\/value>/u
    )
    assert.match(xml, /<name>struct<\/name><value><struct><member><name>nested<\/name>/u)
    assert.match(xml, /<\/methodResponse>$/u)

    for (const invalidNumber of [NaN, Infinity, -Infinity, 1e21, -1e21]) {
      expectFault(
        () => serializeMethodResponse(invalidNumber),
        -32603,
        "Cannot serialize XML-RPC double value"
      )
    }

    for (const invalidValue of [undefined, 1n, () => {}, Symbol("x")]) {
      assert.throws(() => serializeMethodResponse(invalidValue as never), TypeError)
    }

    const defaultFault = new XmlRpcFault(-32601, "missing")
    assert.equal(defaultFault.message, "missing")
    assert.equal(defaultFault.faultString, "missing")
    assert.equal(defaultFault.httpStatus, 200)
    assert.deepEqual(defaultFault.headers, {})
    const defaultResponse = faultResponse(defaultFault)
    assert.equal(defaultResponse.status, 200)
    assert.equal(defaultResponse.headers.get("content-type"), "text/xml; charset=utf-8")
    assert.match(await defaultResponse.text(), /<int>-32601<\/int>/u)

    const customFault = new XmlRpcFault(-32601, `No <method> & "quoted"`, 404, {
      "x-test": "yes"
    })
    const customResponse = faultResponse(customFault)
    assert.equal(customResponse.status, 404)
    assert.equal(customResponse.headers.get("x-test"), "yes")
    const customBody = await customResponse.text()
    assert.match(customBody, /<name>faultCode<\/name><value><int>-32601<\/int><\/value>/u)
    assert.match(
      customBody,
      /<string>No &lt;method&gt; &amp; &quot;quoted&quot;<\/string>/u
    )

    const plain = xmlResponse("<ok />")
    assert.equal(plain.status, 200)
    assert.equal(plain.headers.get("content-type"), "text/xml; charset=utf-8")
    assert.equal(await plain.text(), "<ok />")

    const overridden = xmlResponse("<ok />", 201, {
      "content-type": "text/plain",
      "x-extra": "value"
    })
    assert.equal(overridden.status, 201)
    assert.equal(overridden.headers.get("content-type"), "text/plain")
    assert.equal(overridden.headers.get("x-extra"), "value")
  })

  test("covers defensive fallback branches with restored built-in hooks", () => {
    const originalNumberToString = Reflect.get(
      Number.prototype,
      "toString"
    ) as typeof Number.prototype.toString
    Number.prototype.toString = function (this: number, radix?: number) {
      const value = Number(this)
      if (value === 1.5) return "1.23e+2"
      if (value === 2.5) return "1.2345e+1"
      return originalNumberToString.call(this, radix)
    } as typeof Number.prototype.toString
    const serialized: string[] = []
    try {
      serialized.push(serializeMethodResponse(1.5))
      serialized.push(serializeMethodResponse(2.5))
    } finally {
      Number.prototype.toString = originalNumberToString
    }
    assert.equal(serialized.length, 2)
    assert.match(serialized[0], /<double>123\.0<\/double>/u)
    assert.match(serialized[1], /<double>12\.345<\/double>/u)

    const originalFromCodePoint = Reflect.get(
      String,
      "fromCodePoint"
    ) as typeof String.fromCodePoint
    let referenceError: unknown
    try {
      String.fromCodePoint = (() => {
        throw new RangeError("forced code point failure")
      }) as typeof String.fromCodePoint
      try {
        parseSingleParam("<string>&#65;</string>")
      } catch (error) {
        referenceError = error
      }
    } finally {
      String.fromCodePoint = originalFromCodePoint
    }
    assert.ok(referenceError instanceof XmlRpcFault)
    assert.equal(referenceError.faultCode, -32600)
    assert.equal(referenceError.faultString, "Invalid XML character reference")

    const originalCodePointAt = Reflect.get(
      String.prototype,
      "codePointAt"
    ) as typeof String.prototype.codePointAt
    let invalidTextError: unknown
    try {
      String.prototype.codePointAt = function (this: string, position = 0) {
        if (this === "Q" && position === 0) return undefined
        return originalCodePointAt.call(this, position)
      } as typeof String.prototype.codePointAt
      try {
        parseSingleParam("<string>Q</string>")
      } catch (error) {
        invalidTextError = error
      }
    } finally {
      String.prototype.codePointAt = originalCodePointAt
    }
    assert.ok(invalidTextError instanceof XmlRpcFault)
    assert.equal(invalidTextError.faultCode, -32600)
    assert.equal(invalidTextError.faultString, "Invalid XML character data")

    const originalFind = Reflect.get(
      Array.prototype,
      "find"
    ) as typeof Array.prototype.find
    let unsupportedError: unknown
    try {
      Array.prototype.find = function (
        this: unknown[],
        predicate: (value: unknown, index: number, array: unknown[]) => unknown,
        thisArg?: unknown
      ) {
        if (
          this.length === 10 &&
          this[0] === "string" &&
          this[9] === "dateTime.iso8601"
        ) {
          return "unknown"
        }
        return originalFind.call(this, predicate as never, thisArg)
      } as unknown as typeof Array.prototype.find
      try {
        parseSingleParam("<unknown>x</unknown>")
      } catch (error) {
        unsupportedError = error
      }
    } finally {
      Array.prototype.find = originalFind
    }
    assert.ok(unsupportedError instanceof XmlRpcFault)
    assert.equal(unsupportedError.faultCode, -32602)
    assert.equal(unsupportedError.faultString, "Unsupported XML-RPC value type")
  })
})

describe("XML-RPC index request coverage", () => {
  const envKeys = [
    "XML_RPC_USERNAME",
    "XML_RPC_PASSWORD",
    "WIKIDOT_APP_NAME",
    "WIKIDOT_API_KEY",
    "WIKIDOT_XMLRPC_OWNER_USERNAME"
  ] as const
  let envSnapshot: Record<string, string | undefined>
  let originalRequest: typeof client.request
  let originalConsoleError: typeof console.error

  beforeEach(() => {
    envSnapshot = Object.fromEntries(envKeys.map((name) => [name, process.env[name]]))
    for (const name of envKeys) delete process.env[name]
    process.env.XML_RPC_USERNAME = "index-user"
    process.env.XML_RPC_PASSWORD = "index-pass"
    originalRequest = client.request.bind(client)
    originalConsoleError = console.error
  })

  afterEach(() => {
    client.request = originalRequest
    console.error = originalConsoleError
    for (const [name, value] of Object.entries(envSnapshot)) {
      if (value === undefined) delete process.env[name]
      else process.env[name] = value
    }
  })

  const authHeader = (username = "index-user", password = "index-pass") =>
    `Basic ${Buffer.from(`${username}:${password}`).toString("base64")}`

  const xmlRpcRequest = (
    body: string | null,
    options: {
      method?: string
      headers?: Record<string, string>
    } = {}
  ) =>
    new Request("http://127.0.0.1/xml-rpc-api.php", {
      body,
      headers: {
        authorization: authHeader(),
        "content-type": "text/xml",
        ...options.headers
      },
      method: options.method ?? "POST"
    })

  const streamRequest = (
    body: BodyInit | null,
    options: {
      method?: string
      headers?: Record<string, string>
    } = {}
  ) =>
    ({
      body,
      headers: new Headers({
        authorization: authHeader(),
        "content-type": "text/xml",
        ...options.headers
      }),
      method: options.method ?? "POST"
    }) as unknown as Request

  const listMethodsBody = `<methodCall><methodName>system.listMethods</methodName><params /></methodCall>`

  test("rejects non-POST requests before authentication", async () => {
    const response = await handleXmlRpcRequest(
      xmlRpcRequest(null, { headers: { authorization: "" }, method: "GET" })
    )
    assert.equal(response.status, 405)
    assert.equal(response.headers.get("allow"), "POST")
    const body = await response.text()
    assert.match(body, /<int>405<\/int>/u)
    assert.match(body, /XML-RPC endpoint requires POST/u)
  })

  test("rejects missing and malformed Basic authentication", async () => {
    const missing = await handleXmlRpcRequest(
      xmlRpcRequest(listMethodsBody, { headers: { authorization: "" } })
    )
    assert.equal(missing.status, 401)
    assert.equal(
      missing.headers.get("www-authenticate"),
      `Basic realm="Wikijump XML-RPC"`
    )
    assert.match(await missing.text(), /Missing or invalid HTTP Basic authentication/u)

    for (const authorization of [
      "Bearer token",
      "Basic",
      "Basic ",
      `Basic ${Buffer.from("nocolon").toString("base64")}`,
      `Basic ${Buffer.from(":password").toString("base64")}`,
      `Basic ${Buffer.from("user:").toString("base64")}`,
      authHeader("index-user", "wrong"),
      authHeader("wrong", "index-pass")
    ]) {
      const response = await handleXmlRpcRequest(
        xmlRpcRequest(listMethodsBody, { headers: { authorization } })
      )
      assert.equal(response.status, 401, authorization)
    }

    const lowerCase = await handleXmlRpcRequest(
      xmlRpcRequest(listMethodsBody, {
        headers: {
          authorization: `basic ${Buffer.from("index-user:index-pass").toString("base64")}`
        }
      })
    )
    assert.equal(lowerCase.status, 200)
    assert.equal(MAX_XML_RPC_BODY_BYTES, 67_108_864)
  })

  test("rejects credentials when Basic decoding throws", async () => {
    const request = xmlRpcRequest(listMethodsBody)
    const originalBufferFrom = Reflect.get(Buffer, "from") as typeof Buffer.from
    Buffer.from = (() => {
      throw new Error("decode failed")
    }) as typeof Buffer.from
    try {
      const response = await handleXmlRpcRequest(request)
      assert.equal(response.status, 401)
      assert.match(await response.text(), /Missing or invalid HTTP Basic authentication/u)
    } finally {
      Buffer.from = originalBufferFrom
    }
  })

  test("authorizes XML_RPC credentials or the WIKIDOT app fallback only when complete", async () => {
    delete process.env.XML_RPC_PASSWORD
    let response = await handleXmlRpcRequest(xmlRpcRequest(listMethodsBody))
    assert.equal(response.status, 401)

    delete process.env.XML_RPC_USERNAME
    process.env.XML_RPC_PASSWORD = "index-pass"
    response = await handleXmlRpcRequest(xmlRpcRequest(listMethodsBody))
    assert.equal(response.status, 401)

    delete process.env.XML_RPC_PASSWORD
    response = await handleXmlRpcRequest(xmlRpcRequest(listMethodsBody))
    assert.equal(response.status, 401)

    process.env.WIKIDOT_APP_NAME = "fallback-app"
    response = await handleXmlRpcRequest(xmlRpcRequest(listMethodsBody))
    assert.equal(response.status, 401)

    process.env.WIKIDOT_API_KEY = "fallback-key"
    response = await handleXmlRpcRequest(
      xmlRpcRequest(listMethodsBody, {
        headers: { authorization: authHeader("fallback-app", "fallback-key") }
      })
    )
    assert.equal(response.status, 200)

    process.env.XML_RPC_USERNAME = "index-user"
    process.env.XML_RPC_PASSWORD = "index-pass"
    response = await handleXmlRpcRequest(
      xmlRpcRequest(listMethodsBody, {
        headers: { authorization: authHeader("fallback-app", "fallback-key") }
      })
    )
    assert.equal(response.status, 401)
    response = await handleXmlRpcRequest(xmlRpcRequest(listMethodsBody))
    assert.equal(response.status, 200)
  })

  test("validates content-length headers and empty bodies", async () => {
    for (const contentLength of ["abc", "-1", "1.5", "12x"]) {
      const response = await handleXmlRpcRequest(
        xmlRpcRequest(listMethodsBody, { headers: { "content-length": contentLength } })
      )
      assert.equal(response.status, 413, contentLength)
      assert.match(await response.text(), /XML-RPC request body is too large/u)
    }

    const oversized = await handleXmlRpcRequest(
      xmlRpcRequest(listMethodsBody, { headers: { "content-length": "101" } }),
      "127.0.0.1",
      100
    )
    assert.equal(oversized.status, 413)

    const trimmedValid = await handleXmlRpcRequest(
      streamRequest(
        new ReadableStream({
          start(controller) {
            controller.enqueue(new TextEncoder().encode(listMethodsBody))
            controller.close()
          }
        }),
        { headers: { "content-length": " 900 " } }
      ),
      "127.0.0.1",
      1_000
    )
    assert.equal(trimmedValid.status, 200)

    const emptyHeader = await handleXmlRpcRequest(
      streamRequest(
        new ReadableStream({
          start(controller) {
            controller.enqueue(new TextEncoder().encode(listMethodsBody))
            controller.close()
          }
        }),
        { headers: { "content-length": "" } }
      )
    )
    assert.equal(emptyHeader.status, 200)

    const noBody = await handleXmlRpcRequest(
      streamRequest(null, { headers: { authorization: authHeader() } })
    )
    assert.equal(noBody.status, 200)
    assert.match(await noBody.text(), /Missing XML-RPC &lt;methodCall&gt; element/u)
  })

  test("streams valid bodies, rejects malformed UTF-8, and cancels oversized streams", async () => {
    const bytes = new TextEncoder().encode(listMethodsBody)
    const split = new ReadableStream<Uint8Array>({
      start(controller) {
        controller.enqueue(bytes.slice(0, 17))
        controller.enqueue(bytes.slice(17))
        controller.close()
      }
    })
    const valid = await handleXmlRpcRequest(streamRequest(split))
    assert.equal(valid.status, 200)
    assert.match(await valid.text(), /<string>system\.listMethods<\/string>/u)

    const invalidByte = new ReadableStream<Uint8Array>({
      start(controller) {
        controller.enqueue(new Uint8Array([0xff]))
        controller.close()
      }
    })
    const malformed = await handleXmlRpcRequest(streamRequest(invalidByte))
    assert.equal(malformed.status, 200)
    assert.match(await malformed.text(), /Malformed XML-RPC request/u)

    const incompleteTail = new ReadableStream<Uint8Array>({
      start(controller) {
        controller.enqueue(new Uint8Array([0xe2, 0x82]))
        controller.close()
      }
    })
    const trailing = await handleXmlRpcRequest(streamRequest(incompleteTail))
    assert.equal(trailing.status, 200)
    assert.match(await trailing.text(), /Malformed XML-RPC request/u)

    let cancelled = false
    const oversizedStream = new ReadableStream<Uint8Array>({
      cancel() {
        cancelled = true
      },
      start(controller) {
        controller.enqueue(new TextEncoder().encode(listMethodsBody))
        controller.enqueue(new TextEncoder().encode(listMethodsBody))
        controller.close()
      }
    })
    const oversized = await handleXmlRpcRequest(
      streamRequest(oversizedStream),
      "127.0.0.1",
      64
    )
    assert.equal(oversized.status, 413)
    assert.equal(cancelled, true)
    assert.match(await oversized.text(), /XML-RPC request body is too large/u)
  })

  test("maps parse faults, dispatch faults, and unexpected errors to fault responses", async () => {
    const parseFault = await handleXmlRpcRequest(xmlRpcRequest("<bad>"))
    assert.equal(parseFault.status, 200)
    assert.match(await parseFault.text(), /<int>-32600<\/int>/u)

    const dispatchFault = await handleXmlRpcRequest(
      xmlRpcRequest(
        `<methodCall><methodName>missing.method</methodName><params /></methodCall>`
      )
    )
    assert.equal(dispatchFault.status, 200)
    assert.match(await dispatchFault.text(), /<int>-32601<\/int>/u)

    const logged: unknown[][] = []
    console.error = (...args: unknown[]) => {
      logged.push(args)
    }
    const failingStream = new ReadableStream<Uint8Array>({
      start(controller) {
        controller.error(new Error("body stream failed"))
      }
    })
    const unexpected = await handleXmlRpcRequest(streamRequest(failingStream))
    assert.equal(unexpected.status, 200)
    assert.match(await unexpected.text(), /<int>-32700<\/int>/u)
    assert.equal(logged.length, 1)
    assert.equal(logged[0][0], "Unexpected XML-RPC handler error")
    assert.ok(logged[0][1] instanceof Error)
  })
})

describe("XML-RPC methods coverage", () => {
  const options = { allowMulticall: true, requestIp: "192.0.2.44" }
  let originalRequest: typeof client.request
  let originalConsoleError: typeof console.error
  let originalOwner: string | undefined

  beforeEach(() => {
    originalRequest = client.request.bind(client)
    originalConsoleError = console.error
    originalOwner = process.env.WIKIDOT_XMLRPC_OWNER_USERNAME
  })

  afterEach(() => {
    client.request = originalRequest
    console.error = originalConsoleError
    if (originalOwner === undefined) delete process.env.WIKIDOT_XMLRPC_OWNER_USERNAME
    else process.env.WIKIDOT_XMLRPC_OWNER_USERNAME = originalOwner
  })

  const dispatch = (methodName: string, params: unknown[] = []) =>
    dispatchXmlRpcCall({ methodName, params } as XmlRpcCall, options)

  test("serves system introspection and rejects prototype or unknown names", async () => {
    const names = (await dispatch("system.listMethods")) as string[]
    assert.ok(Array.isArray(names))
    for (const expected of [
      "system.listMethods",
      "system.methodHelp",
      "system.methodSignature",
      "system.multicall",
      "categories.select",
      "tags.select",
      "pages.select",
      "pages.get_meta",
      "pages.get_one",
      "pages.save_one",
      "files.select",
      "files.get_meta",
      "files.get_one",
      "files.save_one",
      "users.get_me",
      "posts.select",
      "posts.get"
    ]) {
      assert.ok(names.includes(expected), expected)
    }

    await expectRejectsFault(
      dispatch("system.listMethods", [1]),
      -32602,
      "system.listMethods expects 0 parameters"
    )
    await expectRejectsFault(
      dispatch("system.methodHelp"),
      -32602,
      "system.methodHelp expects 1 parameter"
    )
    await expectRejectsFault(
      dispatch("system.methodHelp", [1]),
      -32602,
      "Expected string parameter: methodName"
    )
    await expectRejectsFault(
      dispatch("system.methodSignature"),
      -32602,
      "system.methodSignature expects 1 parameter"
    )

    for (const name of names) {
      const help = await dispatch("system.methodHelp", [name])
      assert.equal(typeof help, "string")
      assert.ok((help as string).length > 0)
      const signature = await dispatch("system.methodSignature", [name])
      assert.ok(signature !== undefined)
    }

    const multicallSignature = await dispatch("system.methodSignature", [
      "system.multicall"
    ])
    assert.match(
      serializeMethodResponse(multicallSignature as XmlRpcValue),
      /<name>returnType<\/name><value><string>void<\/string><\/value>/u
    )

    for (const methodName of ["unknown.method", "toString", "__proto__"]) {
      await expectRejectsFault(
        dispatch("system.methodHelp", [methodName]),
        -32601,
        `Unsupported XML-RPC method: ${methodName}`
      )
      await expectRejectsFault(
        dispatch("system.methodSignature", [methodName]),
        -32601,
        `Unsupported XML-RPC method: ${methodName}`
      )
    }

    await expectRejectsFault(
      dispatch("missing.method"),
      -32601,
      "Unsupported XML-RPC method: missing.method"
    )
  })

  test("dispatches every resource method case to its implementation", async () => {
    for (const methodName of [
      "categories.select",
      "tags.select",
      "pages.select",
      "pages.get_meta",
      "pages.get_one",
      "pages.save_one",
      "files.select",
      "files.get_meta",
      "files.get_one",
      "files.save_one",
      "posts.select",
      "posts.get"
    ]) {
      await expectRejectsFault(
        dispatch(methodName, [{}]),
        -32602,
        "Expected string field: site"
      )
    }

    process.env.WIKIDOT_XMLRPC_OWNER_USERNAME = "owner"
    const calls: unknown[][] = []
    client.request = (async (...args: unknown[]) => {
      calls.push(args)
      return { user_id: 5, name: "Owner", slug: "owner" }
    }) as typeof client.request
    assert.deepEqual(await dispatch("users.get_me"), {
      name: "owner",
      title: "Owner",
      id: 5
    })
    assert.deepEqual(calls, [["user_get", { user: "owner" }, undefined]])

    await expectRejectsFault(
      dispatch("users.get_me", ["bad"]),
      -32602,
      "users.get_me expects no parameters or one empty struct/array parameter"
    )
  })

  test("handles system.multicall validation, results, faults, and nested limits", async () => {
    await expectRejectsFault(
      dispatchXmlRpcCall(
        { methodName: "system.multicall", params: [[]] },
        { allowMulticall: false, requestIp: "192.0.2.44" }
      ),
      -32600,
      "Nested system.multicall calls are not supported"
    )
    await expectRejectsFault(
      dispatch("system.multicall"),
      -32602,
      "system.multicall expects 1 parameter"
    )
    await expectRejectsFault(
      dispatch("system.multicall", [1]),
      -32602,
      "Expected array parameter: calls"
    )
    await expectRejectsFault(
      dispatch("system.multicall", [
        Array.from({ length: 101 }, () => ({ methodName: "system.listMethods" }))
      ]),
      -32602,
      "system.multicall accepts at most 100 calls"
    )

    const logged: unknown[][] = []
    console.error = (...args: unknown[]) => {
      logged.push(args)
    }
    const failingParams = new Proxy([], {
      get(_target, property) {
        if (property === "length") throw new Error("multicall child exploded")
        return undefined
      }
    })
    const calls = [
      { methodName: "system.listMethods" },
      { methodName: "system.listMethods", params: null },
      { methodName: "system.methodHelp", params: ["pages.get_one"] },
      "not-a-struct",
      { methodName: 1 },
      {},
      { methodName: "system.listMethods", params: "bad" },
      { methodName: "missing.method" },
      { methodName: "system.listMethods", params: [1] },
      { methodName: "system.multicall", params: [[]] },
      { methodName: "system.listMethods", params: failingParams }
    ]
    const results = (await dispatch("system.multicall", [calls])) as XmlRpcValue[][]
    assert.ok(Array.isArray(results[0][0]))
    assert.ok(Array.isArray(results[1][0]))
    assert.equal(typeof results[2][0], "string")
    assert.deepEqual(results[3], {
      faultCode: -32602,
      faultString: "Each system.multicall entry must be a struct"
    })
    assert.deepEqual(results[4], {
      faultCode: -32602,
      faultString: "Each system.multicall entry needs a methodName"
    })
    assert.deepEqual(results[5], {
      faultCode: -32602,
      faultString: "Each system.multicall entry needs a methodName"
    })
    assert.deepEqual(results[6], {
      faultCode: -32602,
      faultString: "system.multicall params must be an array"
    })
    assert.deepEqual(results[7], {
      faultCode: -32601,
      faultString: "Unsupported XML-RPC method: missing.method"
    })
    assert.deepEqual(results[8], {
      faultCode: -32602,
      faultString: "system.listMethods expects 0 parameters"
    })
    assert.deepEqual(results[9], {
      faultCode: -32600,
      faultString: "Nested system.multicall calls are not supported"
    })
    assert.deepEqual(results[10], {
      faultCode: -32603,
      faultString: "system.multicall child call failed"
    })
    assert.equal(logged.length, 1)
    assert.equal(logged[0][0], "Unexpected system.multicall child error")
    assert.ok(logged[0][1] instanceof Error)
  })
})
