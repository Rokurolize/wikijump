import type { RequestHandler } from "./$types"

const BRIDGE_SOURCE = `(() => {
  if (window.parent === window) return

  const isLoopbackOrigin = (origin) => {
    try {
      const { hostname } = new URL(origin)
      return hostname === "localhost" || hostname.endsWith(".localhost")
    } catch {
      return false
    }
  }

  const FOCUS_STYLE_ID = "wj-compare-focus-style"
  const FOCUS_CSS = \`
html.wj-compare-focus #header,
html.wj-compare-focus #top-bar,
html.wj-compare-focus #side-bar,
html.wj-compare-focus #login-status,
html.wj-compare-focus #search-top-box,
html.wj-compare-focus #header-extra-div-1,
html.wj-compare-focus #header-extra-div-2,
html.wj-compare-focus #header-extra-div-3,
html.wj-compare-focus #breadcrumbs,
html.wj-compare-focus #page-info-break,
html.wj-compare-focus #page-options-container,
html.wj-compare-focus #action-area,
html.wj-compare-focus #footer,
html.wj-compare-focus #license-area,
html.wj-compare-focus #extrac-div-1,
html.wj-compare-focus #extrac-div-2,
html.wj-compare-focus #extrac-div-3,
html.wj-compare-focus .ios-cache-issue-notification {
  display: none !important;
}
html.wj-compare-focus,
html.wj-compare-focus body,
html.wj-compare-focus #skrollr-body,
html.wj-compare-focus #container-wrap-wrap,
html.wj-compare-focus #container-wrap,
html.wj-compare-focus #container {
  min-width: 0 !important;
  max-width: none !important;
  width: 100% !important;
  margin: 0 !important;
  padding: 0 !important;
}
html.wj-compare-focus #content-wrap {
  display: block !important;
  width: 100% !important;
  max-width: none !important;
  min-width: 0 !important;
  margin: 0 !important;
  padding: 0 !important;
}
html.wj-compare-focus #main-content {
  float: none !important;
  position: static !important;
  width: 100% !important;
  max-width: none !important;
  min-width: 0 !important;
  margin: 0 !important;
  padding: 12px 20px 32px !important;
  box-sizing: border-box !important;
}
html.wj-compare-focus #page-content {
  width: 100% !important;
  max-width: none !important;
  min-width: 0 !important;
  margin: 0 !important;
  box-sizing: border-box !important;
}
html.wj-compare-focus #page-title {
  margin: 0 0 12px !important;
  padding: 0 0 6px !important;
}
html.wj-compare-focus #page-content img {
  max-width: 100% !important;
  height: auto !important;
}
\`

  const ensureFocusStyle = () => {
    if (document.getElementById(FOCUS_STYLE_ID)) return
    const style = document.createElement("style")
    style.id = FOCUS_STYLE_ID
    style.textContent = FOCUS_CSS
    ;(document.head || document.documentElement).appendChild(style)
  }

  const applyDisplay = (focus, zoom) => {
    if (typeof focus === "boolean") {
      if (focus) {
        ensureFocusStyle()
        document.documentElement.classList.add("wj-compare-focus")
      } else {
        document.documentElement.classList.remove("wj-compare-focus")
      }
    }
    if (typeof zoom === "number" && Number.isFinite(zoom) && zoom >= 50 && zoom <= 150) {
      document.documentElement.style.zoom = zoom === 100 ? "" : String(zoom / 100)
    }
  }

  const initParams = new URLSearchParams(window.location.search)
  const initialFocus = initParams.get("_wj_compare_focus") === "1"
  const initialZoomRaw = Number.parseInt(initParams.get("_wj_compare_zoom") || "", 10)
  const initialZoom = Number.isFinite(initialZoomRaw) ? initialZoomRaw : 100
  applyDisplay(initialFocus, initialZoom)

  let ignoreScrollUntil = 0
  let rafId = 0

  const scrollMetrics = () => {
    const doc = document.documentElement
    const scrollHeight = Math.max(doc.scrollHeight, document.body?.scrollHeight ?? 0)
    const maxScroll = Math.max(1, scrollHeight - window.innerHeight)
    const ratio = Math.min(1, Math.max(0, window.scrollY / maxScroll))
    return {
      ratio,
      scrollY: window.scrollY,
      maxScroll,
      scrollHeight,
      pathname: window.location.pathname,
      title: document.title
    }
  }

  const postMetrics = (type) => {
    try {
      window.parent.postMessage({ type, ...scrollMetrics() }, "*")
    } catch {
      // Ignore postMessage failures when detached.
    }
  }

  window.addEventListener(
    "scroll",
    () => {
      if (performance.now() < ignoreScrollUntil) return
      if (rafId) return
      rafId = window.requestAnimationFrame(() => {
        rafId = 0
        if (performance.now() < ignoreScrollUntil) return
        postMetrics("wj-compare-scroll")
      })
    },
    { passive: true }
  )

  window.addEventListener("message", (event) => {
    if (event.source !== window.parent) return
    if (!isLoopbackOrigin(event.origin)) return
    const data = event.data
    if (!data || typeof data !== "object") return
    if (data.type === "wj-compare-scroll-to" && typeof data.ratio === "number") {
      const clamped = Math.min(1, Math.max(0, data.ratio))
      const { maxScroll } = scrollMetrics()
      ignoreScrollUntil = performance.now() + 160
      window.scrollTo({ top: clamped * maxScroll, behavior: "auto" })
    } else if (data.type === "wj-compare-display") {
      applyDisplay(
        typeof data.focus === "boolean" ? data.focus : undefined,
        typeof data.zoom === "number" ? data.zoom : undefined
      )
      postMetrics("wj-compare-ready")
    } else if (data.type === "wj-compare-query-metrics") {
      postMetrics("wj-compare-ready")
    }
  })

  if (document.readyState === "complete") {
    postMetrics("wj-compare-ready")
  } else {
    window.addEventListener("load", () => postMetrics("wj-compare-ready"), { once: true })
  }
})()
`

export const GET: RequestHandler = () => {
  return new Response(BRIDGE_SOURCE, {
    headers: {
      "content-type": "application/javascript; charset=utf-8",
      "cache-control": "public, max-age=3600"
    }
  })
}
