import type {
  ShowcaseEventDoc,
  ShowcaseMetadata,
  ShowcasePropDoc,
  ShowcaseSlotDoc
} from "./types"

const EXPORT_LET_RE =
  /export\s+let\s+([A-Za-z_$][\w$]*)(?:\s*:\s*([^=;\n]+))?(?:\s*=\s*([^;\n]+))?/gu
const RUNE_PROPS_BLOCK_RE =
  /let\s*\{([\s\S]*?)\}\s*(?::\s*\{([\s\S]*?)\})?\s*=\s*\$props\(\)/u
const RENDER_SNIPPET_RE = /\{@render\s+([A-Za-z_$][\w$]*)(?:\?\.)?\(/gu
const LEGACY_SLOT_RE = /<slot(?:\s+name=["']([^"']+)["'])?/gu
const DISPATCH_EVENT_RE = /dispatch\(\s*["']([^"']+)["']/gu

function parsePropTypeMap(
  typeBlock: string | undefined
): Map<string, { type: string; required: boolean }> {
  const map = new Map<string, { type: string; required: boolean }>()
  if (!typeBlock) return map
  for (const rawLine of typeBlock.split(/[;\n]/u)) {
    const line = rawLine.trim()
    if (!line || line.startsWith("//")) continue
    const match = /^([A-Za-z_$][\w$]*)(\?)?\s*:\s*(.+?)\s*,?$/u.exec(line)
    if (!match) continue
    map.set(match[1], {
      type: match[3].trim(),
      required: match[2] !== "?"
    })
  }
  return map
}

export function extractSvelteComponentDocs(
  source: string,
  componentName: string
): ShowcaseMetadata {
  const props: ShowcasePropDoc[] = []
  const seenProps = new Set<string>()

  const runeMatch = RUNE_PROPS_BLOCK_RE.exec(source)
  if (runeMatch) {
    const destructured = runeMatch[1]
    const typeMap = parsePropTypeMap(runeMatch[2])
    for (const entry of destructured.split(",")) {
      const trimmed = entry.trim()
      if (!trimmed || trimmed.startsWith("...")) continue
      const [lhs, defaultRaw] = trimmed.split("=").map((part) => part.trim())
      const propName = lhs.split(":")[0].trim()
      if (!propName || seenProps.has(propName)) continue
      seenProps.add(propName)
      const typeInfo = typeMap.get(propName)
      const hasDefault = defaultRaw !== undefined && defaultRaw.length > 0
      props.push({
        name: propName,
        type: typeInfo?.type ?? "unknown",
        ...(hasDefault ? { defaultValue: defaultRaw } : {}),
        required: hasDefault ? false : (typeInfo?.required ?? true)
      })
    }
  }

  for (const match of source.matchAll(EXPORT_LET_RE)) {
    const propName = match[1]
    if (seenProps.has(propName)) continue
    seenProps.add(propName)
    const type = match[2]?.trim() || "unknown"
    const defaultValue = match[3]?.trim()
    props.push({
      name: propName,
      type,
      ...(defaultValue ? { defaultValue } : {}),
      required: !defaultValue
    })
  }

  const events: ShowcaseEventDoc[] = []
  const seenEvents = new Set<string>()
  for (const match of source.matchAll(DISPATCH_EVENT_RE)) {
    const eventName = match[1]
    if (seenEvents.has(eventName)) continue
    seenEvents.add(eventName)
    events.push({ name: eventName })
  }
  for (const prop of props) {
    if (/^on[A-Za-z]/u.test(prop.name)) {
      const eventName = prop.name.slice(2).toLowerCase()
      if (!seenEvents.has(eventName)) {
        seenEvents.add(eventName)
        events.push({ name: eventName, detail: prop.type })
      }
    }
  }

  const slots: ShowcaseSlotDoc[] = []
  const seenSlots = new Set<string>()
  for (const match of source.matchAll(RENDER_SNIPPET_RE)) {
    const slotName = match[1]
    if (seenSlots.has(slotName)) continue
    seenSlots.add(slotName)
    slots.push({ name: slotName })
  }
  for (const match of source.matchAll(LEGACY_SLOT_RE)) {
    const slotName = match[1] ?? "default"
    if (seenSlots.has(slotName)) continue
    seenSlots.add(slotName)
    slots.push({ name: slotName })
  }

  return {
    name: componentName,
    props,
    events,
    slots
  }
}
