const SPACE = 0x20
const TAB = 0x09
const LINE_FEED = 0x0a
const CARRIAGE_RETURN = 0x0d

const INVALID_XML_C0 = /[\x00-\x08\x0B\x0C\x0E-\x1F]/
const INVALID_XML_C0_GLOBAL = /[\x00-\x08\x0B\x0C\x0E-\x1F]/g

function isXmlInvalidC0CodeUnit(codeUnit: number): boolean {
  return (
    codeUnit < SPACE &&
    codeUnit !== TAB &&
    codeUnit !== LINE_FEED &&
    codeUnit !== CARRIAGE_RETURN
  )
}

export function hasInvalidXmlC0(value: string): boolean {
  return INVALID_XML_C0.test(value)
}

function stripInvalidXmlC0(value: string): string {
  return value.replace(INVALID_XML_C0_GLOBAL, "")
}

export function escapeFeedXmlCdata(value: string): string {
  return stripInvalidXmlC0(value).replaceAll("]]>", "]]]]><![CDATA[>")
}

export function escapeFeedXmlText(value: string): string {
  let escaped = ""
  let start = 0
  for (let index = 0; index < value.length; index += 1) {
    const codeUnit = value.charCodeAt(index)
    let replacement: string | undefined
    switch (codeUnit) {
      case 0x26:
        replacement = "&amp;"
        break
      case 0x3c:
        replacement = "&lt;"
        break
      case 0x3e:
        replacement = "&gt;"
        break
      case 0x22:
        replacement = "&quot;"
        break
      case 0x27:
        replacement = "&#039;"
        break
      default:
        if (isXmlInvalidC0CodeUnit(codeUnit)) replacement = ""
    }
    if (replacement !== undefined) {
      if (start < index) escaped += value.slice(start, index)
      escaped += replacement
      start = index + 1
    }
  }
  if (start === 0) return value
  if (start < value.length) escaped += value.slice(start)
  return escaped
}
