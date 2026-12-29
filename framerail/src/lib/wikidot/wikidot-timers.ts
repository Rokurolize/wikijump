export type TimerMode = "countdown" | "countup"

export function formatTimerDelta(deltaSeconds: number, format: string): string {
  const total = Math.abs(Math.trunc(deltaSeconds))
  const days = Math.floor(total / 86_400)
  const hours = Math.floor((total % 86_400) / 3_600)
  const minutes = Math.floor((total % 3_600) / 60)
  const seconds = total % 60
  const pad2 = (n: number) => String(n).padStart(2, "0")

  if (format === "compact") {
    if (days > 0) return `${days}d ${pad2(hours)}h ${pad2(minutes)}m ${pad2(seconds)}s`
    return `${pad2(hours)}:${pad2(minutes)}:${pad2(seconds)}`
  }
  if (format === "days") {
    return days === 1 ? "1 day" : `${days} days`
  }
  const parts: string[] = []
  if (days > 0) parts.push(`${days} ${days === 1 ? "day" : "days"}`)
  if (hours > 0 || parts.length > 0) {
    parts.push(`${hours} ${hours === 1 ? "hour" : "hours"}`)
  }
  if (minutes > 0 || parts.length > 0) {
    parts.push(`${minutes} ${minutes === 1 ? "minute" : "minutes"}`)
  }
  parts.push(`${seconds} ${seconds === 1 ? "second" : "seconds"}`)
  return parts.join(", ")
}

export function computeTimerDisplay(
  targetUnix: number,
  nowUnix: number,
  mode: TimerMode,
  format: string,
  expiredText: string
): { text: string; expired: boolean } {
  const delta = mode === "countup" ? nowUnix - targetUnix : targetUnix - nowUnix
  if (mode === "countdown" && delta <= 0) {
    return { text: expiredText, expired: true }
  }
  if (mode === "countup" && delta < 0) {
    return { text: `in ${formatTimerDelta(delta, format)}`, expired: false }
  }
  return { text: formatTimerDelta(delta, format), expired: false }
}

const TEXT_NODE = 3
const TIMER_SELECTOR = '[data-wj-timer="1"]'

export function installWikidotTimers(
  root: Document | HTMLElement,
  nowProvider: () => number = () => Math.floor(Date.now() / 1000)
): () => void {
  const timers = new Set<HTMLElement>()
  const trackIn = (element: Element) => {
    if (element.matches(TIMER_SELECTOR)) timers.add(element as HTMLElement)
    if (element.childElementCount === 0) return
    for (const timer of element.querySelectorAll<HTMLElement>(TIMER_SELECTOR)) {
      timers.add(timer)
    }
  }
  for (const timer of root.querySelectorAll<HTMLElement>(TIMER_SELECTOR)) {
    timers.add(timer)
  }

  const updateAll = () => {
    if (timers.size === 0) return
    const nowUnix = nowProvider()
    for (const el of timers) {
      if (!root.contains(el) || !el.matches(TIMER_SELECTOR)) {
        timers.delete(el)
        continue
      }
      const targetUnix = Number.parseInt(el.dataset.targetUnix ?? "", 10)
      if (!Number.isFinite(targetUnix)) continue
      const mode: TimerMode = el.dataset.timerMode === "countup" ? "countup" : "countdown"
      const format = el.dataset.timerFormat ?? "full"
      const expiredText = el.dataset.expiredText ?? "Time expired"
      const result = computeTimerDisplay(targetUnix, nowUnix, mode, format, expiredText)
      const valueEl = el.querySelector<HTMLElement>(".wj-timer-value") ?? el
      if (valueEl.textContent !== result.text) {
        const first = valueEl.firstChild
        if (valueEl.childNodes.length === 1 && first?.nodeType === TEXT_NODE) {
          first.nodeValue = result.text
        } else {
          valueEl.textContent = result.text
        }
      }
      el.classList.toggle("wj-timer-expired", result.expired)
    }
  }

  updateAll()
  const observer = new MutationObserver((records) => {
    for (const record of records) {
      if (record.type === "attributes") {
        const target = record.target as Element
        if (target.matches(TIMER_SELECTOR)) timers.add(target as HTMLElement)
        else timers.delete(target as HTMLElement)
        continue
      }
      for (const removed of record.removedNodes) {
        if (removed instanceof Element) timers.delete(removed as HTMLElement)
      }
      for (const added of record.addedNodes) {
        if (added instanceof Element) trackIn(added)
      }
    }
  })
  const observedRoot =
    root.nodeType === 9 ? (root as Document).documentElement : (root as Element)
  observer.observe(observedRoot, {
    childList: true,
    subtree: true,
    attributes: true,
    attributeFilter: ["data-wj-timer"]
  })
  const interval = setInterval(updateAll, 1_000)
  return () => {
    observer.disconnect()
    clearInterval(interval)
    timers.clear()
  }
}
