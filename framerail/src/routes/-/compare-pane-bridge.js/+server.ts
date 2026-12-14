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
