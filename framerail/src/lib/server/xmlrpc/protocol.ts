type XmlRpcScalar = string | number | boolean | null
interface XmlRpcStruct {
  [key: string]: XmlRpcValue
}
export type XmlRpcValue = XmlRpcScalar | XmlRpcValue[] | XmlRpcStruct

export interface XmlRpcCall {
  methodName: string
  params: XmlRpcValue[]
}

interface XmlElement {
  contentEnd: number
  contentStart: number
  end: number
  selfClosing: boolean
  start: number
}

interface XmlSource {
  closings: Map<number, number>
  text: string
}

const XML_RPC_HEADERS = {
  "content-type": "text/xml; charset=utf-8"
}
const XML_RPC_INT_MIN = -2_147_483_648
const XML_RPC_INT_MAX = 2_147_483_647
const XML_RPC_MAX_VALUE_DEPTH = 64
const XML_RPC_MAX_VALUE_NODES = 10_000
const XML_RPC_MAX_INDEXED_CLOSINGS = 4 * XML_RPC_MAX_VALUE_NODES
const LESS_THAN = 0x3c
const GREATER_THAN = 0x3e
const SLASH = 0x2f

interface XmlRpcValueBudget {
  remainingNodes: number
}

export class XmlRpcFault extends Error {
  readonly faultCode: number
  readonly faultString: string
  readonly httpStatus: number
  readonly headers: Record<string, string>

  constructor(
    faultCode: number,
    faultString: string,
    httpStatus = 200,
    headers: Record<string, string> = {}
  ) {
    super(faultString)
    this.faultCode = faultCode
    this.faultString = faultString
    this.httpStatus = httpStatus
    this.headers = headers
  }
}
export function parseXmlRpcCall(xml: string): XmlRpcCall {
  const text = stripIgnorableXml(xml)
  const source: XmlSource = { closings: new Map(), text }
  const methodCall = findWholeElement(source, "methodCall", 0, text.length)
  if (!methodCall) {
    throw new XmlRpcFault(-32600, "Missing XML-RPC <methodCall> element")
  }
  const { contentEnd: callEnd, contentStart: callStart } = methodCall
  const methodNameElement = findRequiredElement(source, "methodName", callStart, callEnd)
  rejectSkippedXmlContent(text, callStart, methodNameElement.start, "methodCall")
  const methodName = trimXmlWhitespace(decodeElementText(text, methodNameElement))
  if (methodName.length === 0) {
    throw new XmlRpcFault(-32600, "XML-RPC methodName must not be empty")
  }

  const paramsElement = findElement(source, "params", methodNameElement.end, callEnd)
  if (paramsElement) {
    rejectSkippedXmlContent(
      text,
      methodNameElement.end,
      paramsElement.start,
      "methodCall"
    )
    rejectSkippedXmlContent(text, paramsElement.end, callEnd, "methodCall")
  } else {
    rejectSkippedXmlContent(text, methodNameElement.end, callEnd, "methodCall")
  }

  if (!paramsElement || paramsElement.selfClosing) {
    return { methodName, params: [] }
  }

  const params: XmlRpcValue[] = []
  const valueBudget: XmlRpcValueBudget = { remainingNodes: XML_RPC_MAX_VALUE_NODES }
  let offset = paramsElement.contentStart
  while (true) {
    const param = findElement(source, "param", offset, paramsElement.contentEnd)
    if (!param) {
      break
    }

    rejectSkippedXmlContent(text, offset, param.start, "params")
    const value = findRequiredElement(
      source,
      "value",
      param.contentStart,
      param.contentEnd
    )
    rejectSkippedXmlContent(text, param.contentStart, value.start, "param")
    rejectSkippedXmlContent(text, value.end, param.contentEnd, "param")
    params.push(parseXmlRpcValue(source, value, valueBudget, 0))
    offset = param.end
  }
  rejectSkippedXmlContent(text, offset, paramsElement.contentEnd, "params")

  return { methodName, params }
}

function parseXmlRpcValue(
  source: XmlSource,
  valueElement: XmlElement,
  budget: XmlRpcValueBudget,
  depth: number
): XmlRpcValue {
  if (depth >= XML_RPC_MAX_VALUE_DEPTH) {
    throw new XmlRpcFault(-32602, "XML-RPC value nesting exceeds the maximum depth")
  }
  if (budget.remainingNodes === 0) {
    throw new XmlRpcFault(-32602, "XML-RPC request exceeds the structural node budget")
  }
  budget.remainingNodes -= 1

  const { text } = source
  const start = skipXmlWhitespace(
    text,
    valueElement.contentStart,
    valueElement.contentEnd
  )
  if (start === valueElement.contentEnd || text.charCodeAt(start) !== LESS_THAN) {
    return decodeElementText(text, valueElement)
  }

  const tagName = valueTypeNameAt(text, start + 1)
  if (tagName === undefined) {
    throw new XmlRpcFault(-32602, "Unsupported XML-RPC value type")
  }

  const element = findWholeElement(source, tagName, start, valueElement.contentEnd)
  if (element === null) {
    throw new XmlRpcFault(-32602, "Unsupported XML-RPC value type")
  }

  if (tagName === "nil") {
    if (element.selfClosing) {
      return null
    }
    throw new XmlRpcFault(-32602, "Unsupported XML-RPC value type")
  }

  if (tagName === "string") {
    return decodeElementText(text, element)
  }

  if (tagName === "int" || tagName === "i4") {
    const token = trimXmlWhitespace(decodeElementText(text, element))
    if (!/^[+-]?\d+$/.test(token)) {
      throw new XmlRpcFault(-32602, "Invalid XML-RPC integer value")
    }
    const value = Number.parseInt(token, 10)
    if (value < XML_RPC_INT_MIN || value > XML_RPC_INT_MAX) {
      throw new XmlRpcFault(-32602, "Invalid XML-RPC integer value")
    }
    return value
  }

  if (tagName === "boolean") {
    const value = trimXmlWhitespace(decodeElementText(text, element))
    if (value === "1") return true
    if (value === "0") return false
    throw new XmlRpcFault(-32602, "Invalid XML-RPC boolean value")
  }

  if (tagName === "double") {
    const token = trimXmlWhitespace(decodeElementText(text, element))
    if (!/^[+-]?(?:\d+\.\d*|\.\d+)$/.test(token)) {
      throw new XmlRpcFault(-32602, "Invalid XML-RPC double value")
    }
    const value = Number.parseFloat(token)
    if (!Number.isFinite(value)) {
      throw new XmlRpcFault(-32602, "Invalid XML-RPC double value")
    }
    return value
  }

  if (tagName === "base64" || tagName === "dateTime.iso8601") {
    throw new XmlRpcFault(-32602, "Unsupported XML-RPC value type")
  }

  if (tagName === "array") {
    const dataElement = findRequiredElement(
      source,
      "data",
      element.contentStart,
      element.contentEnd
    )
    rejectSkippedXmlContent(text, element.contentStart, dataElement.start, "array")
    rejectSkippedXmlContent(text, dataElement.end, element.contentEnd, "array")
    const values: XmlRpcValue[] = []
    let offset = dataElement.contentStart
    while (true) {
      const item = findElement(source, "value", offset, dataElement.contentEnd)
      if (!item) {
        break
      }
      rejectSkippedXmlContent(text, offset, item.start, "data")
      values.push(parseXmlRpcValue(source, item, budget, depth + 1))
      offset = item.end
    }
    rejectSkippedXmlContent(text, offset, dataElement.contentEnd, "data")
    return values
  }

  if (tagName === "struct") {
    const values: Record<string, XmlRpcValue> = Object.create(null)
    let offset = element.contentStart
    while (true) {
      const member = findElement(source, "member", offset, element.contentEnd)
      if (!member) {
        break
      }

      rejectSkippedXmlContent(text, offset, member.start, "struct")
      const nameElement = findRequiredElement(
        source,
        "name",
        member.contentStart,
        member.contentEnd
      )
      rejectSkippedXmlContent(text, member.contentStart, nameElement.start, "member")
      const name = decodeElementText(text, nameElement)
      if (Object.prototype.hasOwnProperty.call(values, name)) {
        throw new XmlRpcFault(-32602, `Duplicate XML-RPC struct member: ${name}`)
      }
      const value = findRequiredElement(
        source,
        "value",
        nameElement.end,
        member.contentEnd
      )
      rejectSkippedXmlContent(text, nameElement.end, value.start, "member")
      rejectSkippedXmlContent(text, value.end, member.contentEnd, "member")
      values[name] = parseXmlRpcValue(source, value, budget, depth + 1)
      offset = member.end
    }
    rejectSkippedXmlContent(text, offset, element.contentEnd, "struct")
    return values
  }

  throw new XmlRpcFault(-32602, "Unsupported XML-RPC value type")
}

const XML_RPC_VALUE_TYPE_NAMES = [
  "string",
  "struct",
  "int",
  "i4",
  "boolean",
  "array",
  "double",
  "nil",
  "base64",
  "dateTime.iso8601"
]

function valueTypeNameAt(text: string, nameStart: number): string | undefined {
  return XML_RPC_VALUE_TYPE_NAMES.find(
    (name) =>
      text.startsWith(name, nameStart) &&
      !isTagNameCode(text.charCodeAt(nameStart + name.length))
  )
}

function findWholeElement(
  source: XmlSource,
  tagName: string,
  start: number,
  end: number
): XmlElement | null {
  const element = findElement(source, tagName, start, end)
  return element?.start === start &&
    skipXmlWhitespace(source.text, element.end, end) === end
    ? element
    : null
}

function findRequiredElement(
  source: XmlSource,
  tagName: string,
  start: number,
  end: number
): XmlElement {
  const element = findElement(source, tagName, start, end)
  if (!element) {
    throw new XmlRpcFault(-32600, `Missing XML-RPC <${tagName}> element`)
  }
  return element
}

function findElement(
  source: XmlSource,
  tagName: string,
  from: number,
  to: number
): XmlElement | null {
  const { text } = source
  let start = text.indexOf("<", from)
  while (start !== -1 && start < to) {
    const contentStart = text.startsWith(tagName, start + 1)
      ? openingTagEnd(text, start + 1 + tagName.length)
      : -1
    if (contentStart !== -1) {
      if (text.charCodeAt(contentStart - 2) === SLASH) {
        return {
          contentEnd: contentStart,
          contentStart,
          end: contentStart,
          selfClosing: true,
          start
        }
      }
      const contentEnd = findClosingTag(source, tagName, contentStart, to)
      if (contentEnd === -1) {
        throw new XmlRpcFault(-32600, `Unclosed XML-RPC <${tagName}> element`)
      }
      return {
        contentEnd,
        contentStart,
        end: text.indexOf(">", contentEnd) + 1,
        selfClosing: false,
        start
      }
    }
    start = text.indexOf("<", start + 1)
  }
  return null
}

function findClosingTag(
  { closings, text }: XmlSource,
  tagName: string,
  contentStart: number,
  to: number
): number {
  const indexed = closings.get(contentStart)
  if (indexed !== undefined) {
    return indexed < to ? indexed : -1
  }

  const openingPrefix = `<${tagName}`
  const closingPrefix = `</${tagName}`
  const nestedContentStarts: number[] = []
  let depth = 0
  let opening = text.indexOf(openingPrefix, contentStart)
  let closing = text.indexOf(closingPrefix, contentStart)
  while (closing !== -1 && closing < to) {
    if (opening !== -1 && opening < closing) {
      const tagEnd = openingTagEnd(text, opening + openingPrefix.length)
      if (tagEnd !== -1 && text.charCodeAt(tagEnd - 2) !== SLASH) {
        if (depth < XML_RPC_MAX_VALUE_DEPTH) {
          nestedContentStarts[depth] = tagEnd
        }
        depth += 1
      }
      opening = text.indexOf(openingPrefix, opening + 1)
      continue
    }
    if (tagEndAfterName(text, closing + closingPrefix.length) !== -1) {
      if (depth === 0) {
        return closing
      }
      depth -= 1
      if (
        depth < XML_RPC_MAX_VALUE_DEPTH &&
        closings.size < XML_RPC_MAX_INDEXED_CLOSINGS
      ) {
        closings.set(nestedContentStarts[depth], closing)
      }
    }
    closing = text.indexOf(closingPrefix, closing + 1)
  }
  return -1
}

function openingTagEnd(text: string, nameEnd: number): number {
  return text.startsWith("/>", nameEnd) ? nameEnd + 2 : tagEndAfterName(text, nameEnd)
}

function tagEndAfterName(text: string, nameEnd: number): number {
  let position = nameEnd
  let code = text.charCodeAt(position)
  if (isXmlWhitespaceCode(code)) {
    do {
      position += 1
      code = text.charCodeAt(position)
    } while (code !== GREATER_THAN && code !== LESS_THAN && position < text.length)
  }
  return code === GREATER_THAN ? position + 1 : -1
}

function isTagNameCode(code: number): boolean {
  return (
    (code >= 0x61 && code <= 0x7a) ||
    (code >= 0x41 && code <= 0x5a) ||
    (code >= 0x30 && code <= 0x3a) ||
    code === 0x5f ||
    code === 0x2d ||
    code === 0x2e
  )
}

function rejectSkippedXmlContent(
  text: string,
  start: number,
  end: number,
  containerName: string
): void {
  if (skipXmlWhitespace(text, start, end) !== end) {
    throw new XmlRpcFault(
      -32600,
      `Unexpected XML-RPC content in <${containerName}> element`
    )
  }
}

function stripIgnorableXml(xml: string): string {
  if (xml.includes("<!--")) {
    throw new XmlRpcFault(-32600, "XML-RPC comments are not supported")
  }

  return trimXmlWhitespace(xml.replace(/^\uFEFF/, "").replace(/^<\?xml[\s\S]*?\?>/i, ""))
}

export function serializeMethodResponse(value: XmlRpcValue): string {
  return xmlDocument(
    `<methodResponse><params><param>${serializeValue(value)}</param></params></methodResponse>`
  )
}

function serializeFault(fault: XmlRpcFault): string {
  return xmlDocument(
    `<methodResponse><fault>${serializeValue({
      faultCode: fault.faultCode,
      faultString: fault.faultString
    })}</fault></methodResponse>`
  )
}

function serializeValue(value: XmlRpcValue): string {
  if (value === null) {
    return "<value><nil /></value>"
  }

  if (Array.isArray(value)) {
    return `<value><array><data>${value.map(serializeValue).join("")}</data></array></value>`
  }

  switch (typeof value) {
    case "string":
      return `<value><string>${escapeXmlText(value)}</string></value>`
    case "number":
      if (
        Number.isInteger(value) &&
        value >= XML_RPC_INT_MIN &&
        value <= XML_RPC_INT_MAX
      ) {
        return `<value><int>${value}</int></value>`
      }
      return `<value><double>${formatXmlRpcDouble(value)}</double></value>`
    case "boolean":
      return `<value><boolean>${value ? "1" : "0"}</boolean></value>`
    case "object":
      return `<value><struct>${Object.entries(value)
        .map(
          ([key, memberValue]) =>
            `<member><name>${escapeXmlText(key)}</name>${serializeValue(memberValue)}</member>`
        )
        .join("")}</struct></value>`
  }

  throw new TypeError("Unsupported XML-RPC value")
}

export function faultResponse(fault: XmlRpcFault): Response {
  return xmlResponse(serializeFault(fault), fault.httpStatus, fault.headers)
}

export function xmlResponse(
  body: string,
  status = 200,
  headers: Record<string, string> = {}
): Response {
  return new Response(body, {
    status,
    headers: {
      ...XML_RPC_HEADERS,
      ...headers
    }
  })
}

function xmlDocument(body: string): string {
  return `<?xml version="1.0"?>${body}`
}

function escapeXmlText(value: string): string {
  assertValidXmlText(value, -32603, "Cannot serialize XML-RPC string value")
  return value
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
}

function formatXmlRpcDouble(value: number): string {
  if (!Number.isFinite(value) || Math.abs(value) >= 1e21) {
    throw new XmlRpcFault(-32603, "Cannot serialize XML-RPC double value")
  }

  const decimal = value.toString().includes("e")
    ? expandExponentialNumber(value)
    : value.toString()
  return decimal.includes(".") ? decimal : `${decimal}.0`
}

function expandExponentialNumber(value: number): string {
  const [mantissa, exponentText] = value.toString().toLowerCase().split("e")
  const exponent = Number.parseInt(exponentText, 10)
  const sign = mantissa.startsWith("-") ? "-" : ""
  const unsignedMantissa = sign ? mantissa.slice(1) : mantissa
  const [whole, fraction = ""] = unsignedMantissa.split(".")
  const digits = `${whole}${fraction}`
  const decimalIndex = whole.length + exponent

  if (decimalIndex <= 0) {
    return `${sign}0.${"0".repeat(Math.abs(decimalIndex))}${digits}`
  }

  if (decimalIndex >= digits.length) {
    return `${sign}${digits}${"0".repeat(decimalIndex - digits.length)}`
  }

  return `${sign}${digits.slice(0, decimalIndex)}.${digits.slice(decimalIndex)}`
}

function decodeElementText(text: string, element: XmlElement): string {
  return decodeXmlText(text.slice(element.contentStart, element.contentEnd))
}

function decodeXmlText(value: string): string {
  if (
    value.includes("<") ||
    /&(?!lt;|gt;|quot;|apos;|amp;|#x[0-9a-fA-F]+;|#\d+;)/.test(value)
  ) {
    throw new XmlRpcFault(-32600, "Invalid XML character data")
  }
  assertValidXmlText(value, -32600, "Invalid XML character data")
  if (!value.includes("&")) {
    return value
  }

  const decoded = value.replace(
    /&(lt|gt|quot|apos|amp|#x[0-9a-fA-F]+|#\d+);/g,
    (entity) => {
      switch (entity) {
        case "&lt;":
          return "<"
        case "&gt;":
          return ">"
        case "&quot;":
          return '"'
        case "&apos;":
          return "'"
        case "&amp;":
          return "&"
        default: {
          const codePoint = entity.startsWith("&#x")
            ? Number.parseInt(entity.slice(3, -1), 16)
            : Number.parseInt(entity.slice(2, -1), 10)
          if (!Number.isInteger(codePoint)) {
            throw new XmlRpcFault(-32600, "Invalid XML character reference")
          }
          if (!isValidXmlCodePoint(codePoint)) {
            throw new XmlRpcFault(-32600, "Invalid XML character reference")
          }

          try {
            return String.fromCodePoint(codePoint)
          } catch {
            throw new XmlRpcFault(-32600, "Invalid XML character reference")
          }
        }
      }
    }
  )
  assertValidXmlText(decoded, -32600, "Invalid XML character data")
  return decoded
}

function trimXmlWhitespace(value: string): string {
  const start = skipXmlWhitespace(value, 0, value.length)
  let end = value.length
  while (end > start && isXmlWhitespaceCode(value.charCodeAt(end - 1))) end -= 1
  return value.slice(start, end)
}

function skipXmlWhitespace(text: string, from: number, to: number): number {
  let position = from
  while (position < to && isXmlWhitespaceCode(text.charCodeAt(position))) position += 1
  return position
}

function isXmlWhitespaceCode(code: number): boolean {
  return code === 0x20 || code === 0x09 || code === 0x0a || code === 0x0d
}

function assertValidXmlText(value: string, faultCode: number, faultString: string): void {
  for (const character of value) {
    if (!isValidXmlCodePoint(character.codePointAt(0) ?? 0)) {
      throw new XmlRpcFault(faultCode, faultString)
    }
  }
}

function isValidXmlCodePoint(codePoint: number): boolean {
  return (
    codePoint === 0x09 ||
    codePoint === 0x0a ||
    codePoint === 0x0d ||
    (codePoint >= 0x20 && codePoint <= 0xd7ff) ||
    (codePoint >= 0xe000 && codePoint <= 0xfffd) ||
    (codePoint >= 0x10000 && codePoint <= 0x10ffff)
  )
}
