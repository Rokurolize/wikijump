import type { RequestHandler } from "./$types"

export const _BRIDGE_SOURCE = `(() => {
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

  const comparePane = initParams.get("_wj_compare_pane") === "1"
  let syncControls = initParams.get("_wj_compare_sync_controls") === "1"
  let applyingControl = false

  const peerFrame = () => {
    const frames = window.parent.frames
    if (frames.length !== 2) return null
    return frames[0] === window ? frames[1] : frames[0]
  }

  const tabItems = (view) => view.querySelectorAll(":scope > .yui-nav > li")
  const indexOf = (items, item) => Array.from(items).indexOf(item)

  const controlAction = (target) => {
    const link = target.closest("a.collapsible-block-link")
    const block = link?.closest("div.collapsible-block")
    if (block) {
      const open = block.querySelector(":scope > .collapsible-block-folded")?.contains(link)
      if (!open && !link.closest(".collapsible-block-unfolded-link")) return null
      const index = indexOf(document.querySelectorAll("div.collapsible-block"), block)
      return { type: "wj-compare-collapsible", index, open }
    }
    const tab = target.closest(".yui-nav > li > a")
    const view = tab?.closest(".yui-navset")
    if (!view) return null
    const index = indexOf(document.querySelectorAll(".yui-navset"), view)
    const tabIndex = indexOf(tabItems(view), tab.parentElement)
    return tabIndex < 0 ? null : { type: "wj-compare-tab", index, tabIndex }
  }

  const applyControl = (data) => {
    if (!Number.isSafeInteger(data.index) || data.index < 0) return
    let link
    if (data.type === "wj-compare-collapsible" && typeof data.open === "boolean") {
      const block = document.querySelectorAll("div.collapsible-block")[data.index]
      const unfolded = block?.querySelector(":scope > .collapsible-block-unfolded")
      const folded = block?.querySelector(":scope > .collapsible-block-folded")
      if (!folded || !unfolded || (unfolded.style.display !== "none") === data.open) return
      link = data.open
        ? folded.querySelector(":scope > a.collapsible-block-link")
        : unfolded.querySelector(":scope > .collapsible-block-unfolded-link > a.collapsible-block-link")
    } else if (data.type === "wj-compare-tab" && Number.isSafeInteger(data.tabIndex)) {
      const view = document.querySelectorAll(".yui-navset")[data.index]
      if (!view || data.tabIndex < 0) return
      const item = tabItems(view)[data.tabIndex]
      if (!item || item.classList.contains("selected")) return
      link = item.querySelector(":scope > a")
    }
    if (!link) return
    applyingControl = true
    try {
      link.click()
    } finally {
      applyingControl = false
    }
  }

  let ignoreScrollUntil = 0
  let rafId = 0

  const postMessage = (payload) => {
    try {
      window.parent.postMessage(payload, "*")
    } catch {
      // Ignore postMessage failures when detached.
    }
  }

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
    postMessage({ type, ...scrollMetrics() })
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

  const decodePathSegment = (segment) => {
    try {
      return decodeURIComponent(segment)
    } catch {
      return segment
    }
  }

  const parsePanePath = (pathname, slug) => {
    const segments = pathname
      .split("/")
      .filter(Boolean)
      .map(decodePathSegment)
    if (segments.length === 0) return null
    if (segments[0].trim().toLowerCase() !== slug) return null
    if (segments.length === 1) return { offset: null }
    if (
      segments.length === 3 &&
      segments[1].toLowerCase() === "offset" &&
      /^[0-9]{1,2}$/.test(segments[2])
    ) {
      const offset = Number.parseInt(segments[2], 10)
      if (Number.isInteger(offset) && offset >= 0 && offset <= 99) {
        return { offset }
      }
    }
    return null
  }

  const sanitizeFragment = (value) => {
    const raw = (value || "").trim()
    if (!raw) return null
    const withoutHash = raw.startsWith("#") ? raw.slice(1) : raw
    if (!withoutHash || withoutHash.length > 512) return null
    let decoded = withoutHash
    try {
      decoded = decodeURIComponent(withoutHash)
    } catch {
      decoded = withoutHash
    }
    if (!decoded || decoded.length > 512) return null
    if (/[\\u0000-\\u001f\\u007f]/u.test(decoded)) return null
    return decoded
  }

  const currentSlug = (() => {
    const segments = window.location.pathname.split("/").filter(Boolean)
    if (segments.length === 0) return ""
    return decodePathSegment(segments[0]).trim().toLowerCase()
  })()
  const currentPath = currentSlug
    ? parsePanePath(window.location.pathname, currentSlug)
    : null
  const currentOffset = currentPath ? currentPath.offset : null
  let activeFragment = sanitizeFragment(window.location.hash)

  const isCompareWikiHost = (linkHostname) => {
    const link = linkHostname.toLowerCase()
    const page = window.location.hostname.toLowerCase()
    if (link === page) return true
    if (link === "wikidot.com" || link.endsWith(".wikidot.com")) return true
    if (page === "localhost" || page === "127.0.0.1" || page === "[::1]") {
      return link === "localhost" || link === "127.0.0.1" || link.endsWith(".localhost")
    }
    if (!page.includes(".")) return false
    const base = page.split(".").slice(1).join(".")
    return Boolean(base) && (link === base || link.endsWith("." + base))
  }

  const resolveNavigation = (href) => {
    if (!currentSlug) return null
    let url
    try {
      url = new URL(href, window.location.href)
    } catch {
      return null
    }
    if (url.protocol !== "http:" && url.protocol !== "https:") return null
    if (!isCompareWikiHost(url.hostname)) return null
    const target = parsePanePath(url.pathname, currentSlug)
    if (!target) return null
    return {
      offset: target.offset,
      fragment: sanitizeFragment(url.hash)
    }
  }

  const applyFragment = (fragment) => {
    if (!fragment) return false
    const candidates = [fragment]
    try {
      const decoded = decodeURIComponent(fragment)
      if (decoded !== fragment) candidates.push(decoded)
    } catch {
    }
    for (const candidate of candidates) {
      let element = document.getElementById(candidate)
      if (!element && typeof document.getElementsByName === "function") {
        const named = document.getElementsByName(candidate)
        if (named && named.length > 0) element = named[0]
      }
      if (element && typeof element.scrollIntoView === "function") {
        ignoreScrollUntil = performance.now() + 220
        element.scrollIntoView({ block: "start", behavior: "auto" })
        return true
      }
    }
    return false
  }

  const navigateFromLocation = () => {
    if (!currentSlug) return
    const info = parsePanePath(window.location.pathname, currentSlug)
    if (!info) return
    const fragment = sanitizeFragment(window.location.hash)
    activeFragment = fragment
    postMessage({
      type: "wj-compare-navigate",
      offset: info.offset,
      fragment
    })
  }

  document.addEventListener(
    "click",
    (event) => {
      if (
        applyingControl ||
        event.defaultPrevented ||
        event.button !== 0 ||
        event.metaKey ||
        event.ctrlKey ||
        event.shiftKey ||
        event.altKey
      ) {
        return
      }
      const target = event.target
      if (!target || typeof target.closest !== "function") return
      if (comparePane && syncControls) {
        const action = controlAction(target)
        if (action) {
          peerFrame()?.postMessage(action, "*")
          return
        }
      }
      // A Wikidot warning can be dismissed by folding its list item.
      // The decorative anchor inside the control may have pointer-events: none.
      const warning = target.closest("ul.modal-wrapper > li.unfolded .foldable-list-container")
      if (warning && event.isTrusted) {
        const item = warning.closest("li")
        const index = Array.from(document.querySelectorAll("ul.modal-wrapper > li")).indexOf(item)
        window.requestAnimationFrame(() => {
          if (index >= 0 && item.classList.contains("folded")) {
            postMessage({ type: "wj-compare-dismiss", index })
          }
        })
      }
      const anchor = target.closest("a[href]")
      if (!anchor) return
      if (anchor.hasAttribute("download")) return
      const linkTarget = anchor.getAttribute("target")
      if (linkTarget && linkTarget.toLowerCase() !== "_self") return
      const href = anchor.getAttribute("href")
      if (!href) return
      const navigation = resolveNavigation(anchor.href || href)
      if (!navigation) return
      const offsetChanged = navigation.offset !== currentOffset
      const fragmentChanged = navigation.fragment !== activeFragment
      if (!offsetChanged && !fragmentChanged) return
      event.preventDefault()
      postMessage({
        type: "wj-compare-navigate",
        offset: navigation.offset,
        fragment: navigation.fragment
      })
    },
    true
  )

  window.addEventListener("hashchange", () => {
    navigateFromLocation()
  })

  window.addEventListener("message", (event) => {
    if (!isLoopbackOrigin(event.origin)) return
    const data = event.data
    if (!data || typeof data !== "object") return
    if (event.source !== window.parent) {
      if (comparePane && syncControls && event.source && event.source === peerFrame()) {
        applyControl(data)
      }
      return
    }
    if (data.type === "wj-compare-scroll-to" && typeof data.ratio === "number") {
      const clamped = Math.min(1, Math.max(0, data.ratio))
      const { maxScroll } = scrollMetrics()
      ignoreScrollUntil = performance.now() + 160
      window.scrollTo({ top: clamped * maxScroll, behavior: "auto" })
    } else if (data.type === "wj-compare-dismiss" && Number.isSafeInteger(data.index)) {
      const item = document.querySelectorAll("ul.modal-wrapper > li")[data.index]
      if (item?.classList.contains("unfolded")) item.classList.replace("unfolded", "folded")
    } else if (data.type === "wj-compare-display") {
      if (typeof data.syncControls === "boolean") syncControls = data.syncControls
      applyDisplay(
        typeof data.focus === "boolean" ? data.focus : undefined,
        typeof data.zoom === "number" ? data.zoom : undefined
      )
    } else if (data.type === "wj-compare-fragment") {
      const fragment =
        typeof data.fragment === "string" ? sanitizeFragment(data.fragment) : null
      activeFragment = fragment
      if (fragment) applyFragment(fragment)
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
  return new Response(_BRIDGE_SOURCE, {
    headers: {
      "content-type": "application/javascript; charset=utf-8",
      "cache-control": "public, max-age=3600"
    }
  })
}
