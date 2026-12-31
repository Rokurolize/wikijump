import assert from "node:assert/strict"
import test from "node:test"

import * as current from "../src/lib/server/xmlrpc/protocol.ts"
import * as baseline from "./fixtures/xmlrpc-protocol-before-cursor.ts"
import { seededRandom } from "./seeded-random.ts"

type Parser = Pick<typeof current, "parseXmlRpcCall" | "XmlRpcFault">

const outcome = ({ parseXmlRpcCall, XmlRpcFault }: Parser, xml: string) => {
  try {
    return { call: parseXmlRpcCall(xml) }
  } catch (error) {
    assert.ok(error instanceof XmlRpcFault, String(error))
    const { faultCode, faultString, headers, httpStatus } = error
    return { faultCode, faultString, headers, httpStatus }
  }
}

const assertSameOutcome = (xml: string) => {
  const expected = outcome(baseline, xml)
  assert.deepEqual(outcome(current, xml), expected, xml.slice(0, 500))
  return expected
}

const call = (value: string) =>
  `<methodCall><methodName>m</methodName><params><param><value>${value}</value></param></params></methodCall>`

const nested = (depth: number, wrap: (inner: string) => string, leaf: string) => {
  let body = leaf
  for (let level = 0; level < depth; level += 1) body = wrap(body)
  return body
}

const wrapArray = (inner: string) => `<array><data><value>${inner}</value></data></array>`
const wrapStruct = (inner: string) =>
  `<struct><member><name>a</name><value>${inner}</value></member></struct>`

test("tag forms, self-closing tags and whitespace keep their outcome", () => {
  for (const type of ["string", "int", "nil", "array", "struct", "base64", "other"]) {
    for (const opening of [
      `<${type}>`,
      `<${type} >`,
      `<${type}\r\n\t>`,
      `<${type} a='b'>`,
      `<${type} a="/">`,
      `<${type}/>`,
      `<${type} />`,
      `<${type} a/>`,
      `<${type} / >`,
      `<${type}/ >`,
      `<${type}\u00a0>`,
      `<${type}-x>`,
      `<${type}:x>`,
      `<${type}.x>`,
      `<${type}_x>`,
      `<${type}X>`,
      `<${type}x>`,
      `<${type}1>`,
      `<${type}&>`,
      `<${type} <${type}>`,
      `<${type}<${type}>`,
      `< ${type}>`,
      `<${type}`,
      `<${type} `
    ]) {
      for (const closing of [
        "",
        `</${type}>`,
        `</${type} >`,
        `</${type} />`,
        `</${type}/>`,
        `</${type} x>`,
        `</ ${type}>`,
        `</${type}x>`,
        `</${type}`
      ]) {
        assertSameOutcome(call(`${opening}1${closing}`))
        assertSameOutcome(call(` ${opening}${closing}\n`))
        assertSameOutcome(`${opening}${closing}`)
      }
    }
  }
})

test("nested and misnested elements keep their outcome", () => {
  for (const wrap of [wrapArray, wrapStruct]) {
    for (const depth of [1, 2, 8, 62, 63, 64, 65, 80, 200]) {
      const value = nested(depth, wrap, "<string>x</string>")
      const result = assertSameOutcome(call(value))
      assert.equal("call" in result, depth < 64)
      assertSameOutcome(call(value.slice(0, -1)))
      assertSameOutcome(call(value.replace("</value>", "")))
      assertSameOutcome(call(value.replace("<string>", "<string><value>")))
    }
  }
  for (const value of [
    "<array><data><value><struct></value></data></array></struct>",
    "<array><data><value><value></data></value></array></value>",
    "<struct><member><name>a</name><value><member></value></member></struct></member>",
    "<struct><member><name>a</name><value><array><data><value></data></array></value></value></member></struct>",
    "<string><string>x</string>",
    "<string>x</string></string>",
    "<int>1</int><int>2</int>",
    "<int>1</int>x"
  ]) {
    assertSameOutcome(call(value))
  }
})

test("a value whose closing tag lies outside its parent is unclosed", () => {
  const xml = call("<struct><member><name>a</name><value>x</member></value></struct>")
  assert.deepEqual(assertSameOutcome(xml), {
    faultCode: -32600,
    faultString: "Unclosed XML-RPC <value> element",
    headers: {},
    httpStatus: 200
  })
})

test("more nested elements than the closing-tag index holds keep their outcome", () => {
  for (const value of [
    "<value></value>".repeat(40_100),
    `<array><data>${"<value></value>".repeat(40_100)}</data></array>`,
    `<string>${"<value>".repeat(2_000)}${"</value>".repeat(2_000)}</string>`
  ]) {
    assert.ok("faultCode" in assertSameOutcome(call(value)))
  }
})

test("the structural node budget is unchanged", () => {
  const array = (count: number) =>
    call(`<array><data>${"<value>x</value>".repeat(count)}</data></array>`)
  assert.ok("call" in assertSameOutcome(array(9_999)))
  assert.ok("faultCode" in assertSameOutcome(array(10_000)))
})

test("closing-tag work stays linear in nesting depth", () => {
  const original = Object.getOwnPropertyDescriptor(String.prototype, "indexOf")!
  const countSearches = (xml: string) => {
    let searches = 0
    Object.defineProperty(String.prototype, "indexOf", {
      ...original,
      value(this: string, search: string, position?: number) {
        searches += 1
        return Reflect.apply(original.value, this, [search, position])
      }
    })
    try {
      current.parseXmlRpcCall(xml)
    } finally {
      Object.defineProperty(String.prototype, "indexOf", original)
    }
    return searches
  }
  const shallow = countSearches(call(nested(15, wrapStruct, "x")))
  const deep = countSearches(call(nested(60, wrapStruct, "x")))
  assert.ok(deep < shallow * 5, `${shallow} searches grew to ${deep}`)
})

test("seeded random documents keep their value or exact fault", () => {
  const random = seededRandom(9)
  const integer = (limit: number) => Math.floor(random() * limit)
  const pick = <T>(items: readonly T[]): T => items[integer(items.length)]
  const space = () => pick(["", "", "", " ", "\n", "\t \r\n"])
  let noise = 0
  const element = (name: string, content: string) => {
    const opening =
      random() >= noise
        ? `<${name}>`
        : pick([`<${name} >`, `<${name} a='b'>`, `<${name}/>`, `<${name} `, `<${name}x>`])
    const closing =
      random() >= noise
        ? `</${name}>`
        : pick([`</${name} >`, `</${name}/>`, "", "</data>"])
    return `${opening}${content}${closing}`
  }
  const list = (content: () => string) =>
    Array.from({ length: integer(4) }, () => content() + space()).join("")
  const value = (depth: number): string => {
    const content = pick([
      () => pick(["", " ", "bare &lt;", "&bad;", "&#x1F600;"]),
      () => element("string", pick(["", " a ", "&amp;&#65;", "&", "<", "\u0001", "é𝄞"])),
      () => element(pick(["int", "i4"]), pick(["1", " -2 ", "x", "99999999999"])),
      () => element("boolean", pick(["0", "1", "2"])),
      () => element("double", pick(["1.5", ".5", "1", "1e3"])),
      () => pick(["<nil/>", "<nil />", "<nil></nil>"]),
      () => element(pick(["base64", "dateTime.iso8601", "unknown", "member"]), "x"),
      ...(depth === 0
        ? []
        : [
            () =>
              element(
                "array",
                space() +
                  element(
                    "data",
                    list(() => value(depth - 1))
                  )
              ),
            () =>
              element(
                "struct",
                list(() =>
                  element(
                    "member",
                    element("name", pick(["a", "b", "c", "d"])) +
                      space() +
                      value(depth - 1)
                  )
                )
              )
          ])
    ])
    return element("value", space() + content() + space())
  }
  const mutate = (xml: string) => {
    const at = integer(xml.length)
    const insertion = pick(["<", ">", "/", " ", "x", "<value>", "</value>", "<string>"])
    return pick([
      xml,
      xml.slice(0, at) + xml.slice(at + integer(12)),
      xml.slice(0, at) + insertion + xml.slice(at)
    ])
  }

  let accepted = 0
  const faults = new Set<string>()
  for (let index = 0; index < 20_000; index += 1) {
    noise = pick([0, 0.01, 0.1])
    const params = element(
      "params",
      list(() => element("param", value(4)))
    )
    const xml = element("methodCall", element("methodName", " m ") + space() + params)
    const result = assertSameOutcome(mutate(xml))
    if ("call" in result) accepted += 1
    else faults.add(result.faultString)
  }
  assert.ok(accepted > 2_000, `${accepted} accepted documents`)
  assert.ok(faults.size > 25, `${faults.size} distinct faults`)
})
