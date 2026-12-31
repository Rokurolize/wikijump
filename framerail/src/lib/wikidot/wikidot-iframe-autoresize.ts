/**
 * Handles `postMessage` resize notifications from sandboxed `srcdoc`
 * `[[html]]` iframes (`iframe.w-iframe-autoresize`) (#3294 / WJ-1057).
 */

const MAX_IFRAME_HEIGHT_PX = 20_000

/**
 * Hash of `AUTORESIZE_SCRIPT` in
 * `deepwell/src/services/render/embedded_html_iframe.rs`. A `srcdoc`
 * document inherits the page's CSP, so `script-src` must admit it.
 */
export const EMBEDDED_HTML_AUTORESIZE_SCRIPT_HASH =
  "sha256-R2QJ64p7ocEqZrPELG+E2T17uSBj9lip6V1jg514s1I="

const AUTORESIZE_IFRAMES = "iframe.w-iframe-autoresize[id]"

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

  for (const iframe of root.querySelectorAll<HTMLIFrameElement>(AUTORESIZE_IFRAMES)) {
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

  // Frames in server-rendered HTML report their height before hydration attaches
  // the listener above, so they are asked to report again.
  for (const iframe of node.querySelectorAll<HTMLIFrameElement>(AUTORESIZE_IFRAMES)) {
    iframe.contentWindow?.postMessage({ type: "wj-iframe-resize-request" }, "*")
  }

  return {
    destroy() {
      controller.abort()
    }
  }
}
