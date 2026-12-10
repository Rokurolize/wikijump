/**
 * Handles `postMessage` resize notifications from sandboxed `srcdoc`
 * `[[html]]` iframes (`iframe.w-iframe-autoresize`) (#3294 / WJ-1057).
 */

const MAX_IFRAME_HEIGHT_PX = 20_000

export interface IframeResizePayload {
  type?: unknown
  id?: unknown
  height?: unknown
}

export function applyIframeResizeMessage(
  root: ParentNode,
  data: unknown,
  source: MessageEventSource | null
): boolean {
  if (!data || typeof data !== "object") return false
  const payload = data as IframeResizePayload
  if (payload.type !== "wj-iframe-resize") return false
  if (typeof payload.id !== "string" || !payload.id) return false
  if (
    typeof payload.height !== "number" ||
    !Number.isFinite(payload.height) ||
    payload.height < 0
  ) {
    return false
  }

  const iframes = root.querySelectorAll<HTMLIFrameElement>(
    "iframe.w-iframe-autoresize[id]"
  )
  for (const iframe of iframes) {
    if (iframe.id !== payload.id) continue
    if (source !== null && iframe.contentWindow !== source) continue
    const clamped = Math.min(Math.ceil(payload.height), MAX_IFRAME_HEIGHT_PX)
    iframe.style.height = `${clamped}px`
    return true
  }
  return false
}

export function wikidotIframeAutoresize(node: HTMLElement) {
  const controller = new AbortController()

  window.addEventListener(
    "message",
    (event) => {
      applyIframeResizeMessage(node, event.data, event.source)
    },
    { signal: controller.signal }
  )

  return {
    destroy() {
      controller.abort()
    }
  }
}
