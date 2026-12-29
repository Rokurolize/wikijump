const MONTHS_SHORT = [
  "Jan",
  "Feb",
  "Mar",
  "Apr",
  "May",
  "Jun",
  "Jul",
  "Aug",
  "Sep",
  "Oct",
  "Nov",
  "Dec"
]
const MONTHS_FULL = [
  "January",
  "February",
  "March",
  "April",
  "May",
  "June",
  "July",
  "August",
  "September",
  "October",
  "November",
  "December"
]
const DAYS_SHORT = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]
const DAYS_FULL = [
  "Sunday",
  "Monday",
  "Tuesday",
  "Wednesday",
  "Thursday",
  "Friday",
  "Saturday"
]

const TIME_TOKEN = /^time_(-?\d+)$/
const FORMAT_PREFIX = "format_"

export function parseOdateSpan(element: { className: string }) {
  const tokens = String(element?.className ?? "").split(/\s+/)
  let timestamp: number | null = null
  let format: string | null = null
  for (const token of tokens) {
    const timeMatch = TIME_TOKEN.exec(token)
    if (timeMatch) {
      timestamp = Number.parseInt(timeMatch[1], 10)
      continue
    }
    if (token.startsWith(FORMAT_PREFIX)) {
      try {
        format = decodeURIComponent(token.slice(FORMAT_PREFIX.length))
      } catch {
        return null
      }
    }
  }
  if (timestamp === null || !Number.isFinite(timestamp) || format === null) return null
  // Live splits the format at the first "|": the head is the format and
  // the tail is discarded, except that "agohover" anywhere in the tail
  // turns the hover tip on. Leading whitespace on the head is stripped.
  let agoHover = false
  const pipeIndex = format.indexOf("|")
  if (pipeIndex !== -1) {
    agoHover = format.slice(pipeIndex + 1).includes("agohover")
    format = format.slice(0, pipeIndex)
  }
  format = format.replace(/^\s+/, "")
  return { timestamp, format, agoHover }
}

export function dateAgoDuration(deltaSeconds: number) {
  const delta = Math.abs(Math.floor(deltaSeconds))
  const unit = (value: number, singular: string, plural: string) =>
    `${value} ${value === 1 ? singular : plural}`
  if (delta >= 60 * 60 * 24) {
    return unit(Math.floor(delta / (60 * 60 * 24)), "day", "days")
  }
  if (delta >= 60 * 60) return unit(Math.floor(delta / (60 * 60)), "hour", "hours")
  if (delta >= 60) return unit(Math.floor(delta / 60), "minute", "minutes")
  return unit(Math.max(1, delta), "second", "seconds")
}

export function agoText(deltaSeconds: number) {
  const delta = Math.max(0, Math.floor(deltaSeconds))
  const unit = (value: number, singular: string, plural: string) =>
    `${value} ${value === 1 ? singular : plural} ago`
  if (delta < 60) return unit(delta, "second", "seconds")
  const minutes = Math.floor(delta / 60)
  if (minutes < 60) return unit(minutes, "minute", "minutes")
  const hours = Math.floor(minutes / 60)
  if (hours < 24) return unit(hours, "hour", "hours")
  return unit(Math.floor(hours / 24), "day", "days")
}

const pad2 = (value: number) => String(value).padStart(2, "0")

export function formatOdateTimestamp(
  timestampSeconds: number,
  format: string,
  nowSeconds: number,
  utcOffsetMinutes: number
): string | null {
  const shifted = new Date((timestampSeconds + utcOffsetMinutes * 60) * 1000)
  if (Number.isNaN(shifted.getTime())) return null
  const hours = shifted.getUTCHours()
  // Live computes the 12-hour value as (hour - 1) % 12 + 1, which is 0 at
  // midnight, and renders it as "00"; the quirk is kept verbatim.
  const hour12 = ((hours - 1) % 12) + 1
  // Live takes the last two characters of getYear(), zero-padded only when
  // the value is below 10.
  const getYear = shifted.getUTCFullYear() - 1900
  const getYearText = getYear < 10 ? `0${getYear}` : `${getYear}`
  const parts: Record<string, string> = {
    d: pad2(shifted.getUTCDate()),
    e: String(shifted.getUTCDate()),
    m: pad2(shifted.getUTCMonth() + 1),
    Y: String(shifted.getUTCFullYear()),
    H: pad2(shifted.getUTCHours()),
    M: pad2(shifted.getUTCMinutes()),
    S: pad2(shifted.getUTCSeconds()),
    b: MONTHS_SHORT[shifted.getUTCMonth()],
    B: MONTHS_FULL[shifted.getUTCMonth()],
    a: DAYS_SHORT[shifted.getUTCDay()],
    A: DAYS_FULL[shifted.getUTCDay()],
    I: hour12 < 10 ? `0${hour12}` : `${hour12}`,
    p: hours < 12 ? "AM" : "PM",
    y: getYearText.substring(getYearText.length - 2)
  }
  // Live replaces %z and %Z with one shared value: the first run of three
  // or more capitals in the date's locale string when it has one, otherwise
  // a "GMT" string built from the viewer's offset.
  let zoneText: string | null = null
  const odateZoneText = () => {
    if (zoneText !== null) return zoneText
    const localeString = new Date(timestampSeconds * 1000).toLocaleString()
    const extracted = localeString.replace(/^.*?([A-Z]{3,}(?:\+[0-9]+)?).*$/, "$1")
    if (extracted !== localeString) {
      zoneText = extracted
      return zoneText
    }
    if (utcOffsetMinutes === 0) {
      zoneText = "GMT"
      return zoneText
    }
    const offsetHours = utcOffsetMinutes / 60
    const padded =
      Math.abs(offsetHours) < 10
        ? offsetHours.toString().replace(/([0-9])/, "0$1")
        : `${offsetHours}`
    zoneText = `GMT${(offsetHours > 0 ? "+" : "") + padded.replace(/\.5/, "30")}`
    return zoneText
  }
  const applyPad = (modifier: string, value: string, width = 2) => {
    const digits = value.replace(/^0+(?=\d)/u, "")
    if (modifier === "-") return digits
    if (modifier === "_") return digits.padStart(width, " ")
    if (modifier === "0") return digits.padStart(width, "0")
    return value
  }
  let output = ""
  let index = 0
  while (index < format.length) {
    const percent = format.indexOf("%", index)
    if (percent === -1) {
      output += format.slice(index)
      break
    }
    output += format.slice(index, percent)
    let cursor = percent + 1
    let modifier = ""
    if (format[cursor] === "_" || format[cursor] === "-" || format[cursor] === "0") {
      modifier = format[cursor]
      cursor += 1
    }
    const directive = format[cursor]
    if (directive === undefined) return null
    if (directive === "%") {
      output += "%"
    } else if (directive === "R") {
      output += `${parts.H}:${parts.M}`
    } else if (directive === "T") {
      output += `${parts.H}:${parts.M}:${parts.S}`
    } else if (directive === "D") {
      // Live pre-expands %D to "%m/%d/%y" before the single-code passes.
      output += `${parts.m}/${parts.d}/${parts.y}`
    } else if (directive === "r") {
      // Live pre-expands %r to "%I:%M:%S %p" before the single-code passes.
      output += `${parts.I}:${parts.M}:${parts.S} ${parts.p}`
    } else if (directive === "c") {
      output += new Date(timestampSeconds * 1000).toLocaleString()
    } else if (directive === "z" || directive === "Z") {
      output += odateZoneText()
    } else if (directive === "j") {
      // Live never replaces %j, so the source text survives conversion.
      output += format.slice(percent, cursor + 1)
    } else if (directive === "O") {
      output += dateAgoDuration(nowSeconds - timestampSeconds)
    } else if (directive === "u") {
      output += String(Math.trunc(timestampSeconds))
    } else if (directive in parts) {
      output += applyPad(modifier, parts[directive])
    } else {
      return null
    }
    index = cursor + 1
  }
  return output
}

export function rewriteOdateSpan(
  element: HTMLElement,
  nowSeconds: number = Math.floor(Date.now() / 1000)
) {
  const parsed = parseOdateSpan(element)
  if (!parsed) return false
  const offsetMinutes = -new Date(parsed.timestamp * 1000).getTimezoneOffset()
  const text = formatOdateTimestamp(
    parsed.timestamp,
    parsed.format,
    nowSeconds,
    offsetMinutes
  )
  if (text === null) return false
  element.textContent = text
  if (parsed.agoHover) {
    element.title = agoText(nowSeconds - parsed.timestamp)
  }
  return true
}

const ODATES_SELECTOR = 'span.odate[class*="time_"]'

function sweepOdates(root: Document | HTMLElement, nowSeconds: number) {
  for (const element of root.querySelectorAll<HTMLElement>(ODATES_SELECTOR)) {
    rewriteOdateSpan(element, nowSeconds)
  }
}

export function installWikidotOdates(root: Document | HTMLElement): () => void {
  sweepOdates(root, Math.floor(Date.now() / 1000))
  const observer = new MutationObserver((changes) => {
    const nowSeconds = Math.floor(Date.now() / 1000)
    for (const change of changes) {
      for (const node of change.addedNodes) {
        if (node.nodeType !== Node.ELEMENT_NODE) continue
        const element = node as HTMLElement
        if (element.matches?.(ODATES_SELECTOR)) {
          rewriteOdateSpan(element, nowSeconds)
        }
        for (const descendant of element.querySelectorAll<HTMLElement>(ODATES_SELECTOR)) {
          rewriteOdateSpan(descendant, nowSeconds)
        }
      }
    }
  })
  observer.observe(root === document ? document.documentElement : root, {
    childList: true,
    subtree: true
  })
  const refreshHover = (event: Event) => {
    const eventTarget = event.target as HTMLElement | null
    if (typeof eventTarget?.closest !== "function") return
    const target = eventTarget.closest<HTMLElement>(ODATES_SELECTOR)
    if (!target) return
    const parsed = parseOdateSpan(target)
    if (parsed?.agoHover) {
      target.title = agoText(Math.floor(Date.now() / 1000) - parsed.timestamp)
    }
  }
  const listenerRoot = root === document ? document : (root as HTMLElement)
  listenerRoot.addEventListener("mouseenter", refreshHover, true)
  return () => {
    observer.disconnect()
    listenerRoot.removeEventListener("mouseenter", refreshHover, true)
  }
}
