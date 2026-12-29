const THREAD_POSTS_MODULE = "forum/ForumViewThreadPostsModule"
const THREAD_LISTENERS = "WIKIDOT.modules.ForumViewThreadModule.listeners"

const POST_FOLD = /^togglePostFold\(event,([1-9][0-9]*)\)$/u
const POST_OPTIONS = /^togglePostOptions\(event,([1-9][0-9]*)\)$/u
const POST_PERMALINK = /showPermalink\(event,'([1-9][0-9]*)'\)$/u
const POST_SOURCE = /showPostSource\(event,'([1-9][0-9]*)'\)$/u
const UPDATE_LIST =
  /^WIKIDOT\.modules\.ForumViewThreadPostsModule\.listeners\.updateList\(([1-9][0-9]*)\)$/u

export const resolveForumPermalinkUrl = (href: string, origin: string): string | null => {
  try {
    return new URL(href, origin).href
  } catch {
    return null
  }
}

function* otherPages(posts: Element) {
  const pager = posts.querySelector(":scope > .pager > .pager-no")
  const range = /^page ([1-9][0-9]*) of ([1-9][0-9]*)$/u.exec(pager?.textContent ?? "")
  if (!range) return
  const current = Number(range[1])
  const last = Number(range[2])
  if (!Number.isSafeInteger(last) || current > last) return
  for (let page = 1; page <= last; page++) {
    if (page !== current) yield String(page)
  }
}

export type ForumThreadParameters = {
  threadId: number | null | undefined
  copiedMessage?: string
}

export const wikidotForumThread = (
  root: HTMLElement,
  parameters: ForumThreadParameters
) => {
  let threadId = parameters.threadId
  let copiedMessage = parameters.copiedMessage ?? ""

  const showPosts = () => {
    const posts = root.querySelector<HTMLElement>("#thread-container-posts")
    if (posts) posts.style.display = "block"
  }

  const revealPermalinkFallback = (options: HTMLElement, url: string) => {
    let input = options.querySelector<HTMLInputElement>("input.wj-forum-permalink-copy")
    if (!input) {
      input = options.ownerDocument.createElement("input")
      input.type = "text"
      input.readOnly = true
      input.className = "wj-forum-permalink-copy"
      options.append(input)
    }
    input.value = url
    input.focus()
    input.select()
  }

  const copyPermalink = async (link: Element, postId: string) => {
    const options = root.querySelector(`#post-options-${postId}`)
    const window = root.ownerDocument.defaultView
    const href = link.getAttribute("href")
    if (!(options instanceof HTMLElement) || !window || !href) return
    const url = resolveForumPermalinkUrl(href, window.location.origin)
    if (!url) return
    try {
      if (!window.navigator.clipboard?.writeText) throw new Error("clipboard unavailable")
      await window.navigator.clipboard.writeText(url)
      await import("../component/scripts/toasts.svelte.ts").then(({ toast }) =>
        toast("success", copiedMessage)
      )
    } catch {
      revealPermalinkFallback(options, url)
    }
  }

  const togglePostSource = async (postId: string) => {
    const options = root.querySelector(`#post-options-${postId}`)
    const window = root.ownerDocument.defaultView
    if (!(options instanceof HTMLElement) || !window) return

    const existing = options.querySelector<HTMLElement>(".wj-forum-post-source-container")
    if (existing) {
      existing.style.display = existing.style.display === "none" ? "block" : "none"
      return
    }
    if (options.querySelector(".wj-forum-post-source-loading")) return

    const loading = options.ownerDocument.createElement("span")
    loading.className = "wj-forum-post-source-loading"
    loading.textContent = "Loading source..."
    options.append(loading)

    const finish = (body?: string) => {
      loading.remove()
      const container = options.ownerDocument.createElement("div")
      container.className = "wj-forum-post-source-container"
      container.innerHTML =
        body ?? '<div class="wj-forum-post-source-unavailable">Source unavailable.</div>'
      options.append(container)
    }

    try {
      const form = new URLSearchParams({
        moduleName: "forum/ForumPostSourceModule",
        postId
      })
      const response = await window.fetch("/ajax-module-connector.php", {
        method: "POST",
        credentials: "same-origin",
        headers: { "content-type": "application/x-www-form-urlencoded" },
        body: form.toString()
      })
      const payload = response.ok ? await response.json() : null
      finish(
        payload?.status === "ok" && typeof payload.body === "string"
          ? payload.body
          : undefined
      )
    } catch {
      finish()
    }
  }

  const togglePostOptions = (postId: string) => {
    const options = root.querySelector(`#post-options-${postId}`)
    const template = root.querySelector("#post-options-template")
    if (!(options instanceof HTMLElement) || !template) return
    if (options.style.display !== "block") {
      options.innerHTML = template.innerHTML.replaceAll("%POST_ID%", postId)
      const permalink = root.querySelector("#post-options-permalink-template")
      const permalinkHref = permalink?.textContent ?? ""
      for (const link of options.querySelectorAll("a")) {
        if (permalinkHref && POST_PERMALINK.test(link.getAttribute("onclick") ?? "")) {
          link.setAttribute("href", `${permalinkHref}${postId}`)
        }
      }
      options.style.display = "block"
    } else {
      options.style.display = "none"
    }
  }

  const toggleThreadOptions = (control: Element) => {
    const options = root.querySelector("#thread-options-2")
    if (!(options instanceof HTMLElement)) return
    if (options.style.display === "none") {
      options.style.display = "block"
      control.innerHTML = "- Less Options"
    } else {
      options.style.display = "none"
      control.innerHTML = "+ More Options"
    }
  }

  const view = root.ownerDocument.defaultView
  let pending: AbortController | undefined

  const navigate = async (pageNo?: string) => {
    pending?.abort()
    const posts = root.querySelector("#thread-container-posts")
    if (!view || !posts || !threadId || !Number.isSafeInteger(threadId) || threadId < 1) {
      return
    }

    const hash = view.location.hash
    if (!pageNo) {
      if (!/^#post-[1-9][0-9]*$/u.test(hash)) return
      const post = posts.querySelector(hash)
      if (post) {
        post.scrollIntoView()
        return
      }
    }

    pending = new AbortController()
    const { signal } = pending
    for (const page of pageNo ? [pageNo] : otherPages(posts)) {
      const form = new URLSearchParams({
        moduleName: THREAD_POSTS_MODULE,
        t: String(threadId),
        pageNo: page
      })
      const response = await view.fetch("/ajax-module-connector.php", {
        method: "POST",
        credentials: "same-origin",
        headers: { "content-type": "application/x-www-form-urlencoded" },
        body: form.toString(),
        signal
      })
      const payload = response.ok ? await response.json() : null
      if (signal.aborted || (!pageNo && view.location.hash !== hash)) return
      if (payload?.status !== "ok" || typeof payload.body !== "string") return

      const template = root.ownerDocument.createElement("template")
      template.innerHTML = payload.body
      const target = pageNo
        ? root.querySelector("#thread-container")
        : template.content.querySelector(hash)
      if (!pageNo && !target) continue
      posts.replaceChildren(template.content)
      target?.scrollIntoView()
      return
    }
  }

  const resolveHash = () => {
    void navigate().catch(() => {})
  }

  const handleClick = (event: Event) => {
    const target = event.target
    if (!(target instanceof Element)) return
    const control = target.closest("a[onclick]")
    if (!control || !root.contains(control)) return
    const onclick = control.getAttribute("onclick") ?? ""

    let action: (() => void) | null = null
    let match: RegExpExecArray | null
    if ((match = POST_FOLD.exec(onclick))) {
      const post = root.querySelector(`#post-${match[1]}`)
      action = () => post?.classList.toggle("folded")
    } else if (onclick === `${THREAD_LISTENERS}.foldAll(event)`) {
      action = () => {
        for (const post of root.querySelectorAll("div.post")) post.classList.add("folded")
      }
    } else if (onclick === `${THREAD_LISTENERS}.unfoldAll(event)`) {
      action = () => {
        for (const post of root.querySelectorAll("div.post")) {
          post.classList.remove("folded")
        }
      }
    } else if (onclick === `${THREAD_LISTENERS}.toggleThreadOptions(event)`) {
      action = () => toggleThreadOptions(control)
    } else if ((match = POST_OPTIONS.exec(onclick))) {
      const postId = match[1]
      action = () => togglePostOptions(postId)
    } else if ((match = POST_PERMALINK.exec(onclick))) {
      const postId = match[1]
      event.preventDefault()
      event.stopPropagation()
      event.stopImmediatePropagation?.()
      void copyPermalink(control, postId)
      return
    } else if ((match = POST_SOURCE.exec(onclick))) {
      const postId = match[1]
      event.preventDefault()
      event.stopPropagation()
      event.stopImmediatePropagation?.()
      void togglePostSource(postId)
      return
    } else if ((match = UPDATE_LIST.exec(onclick))) {
      const pageNo = match[1]
      action = () => void navigate(pageNo).catch(() => {})
    }
    if (!action) return

    event.preventDefault()
    event.stopPropagation()
    event.stopImmediatePropagation?.()
    action()
  }

  showPosts()
  resolveHash()
  view?.addEventListener("hashchange", resolveHash)
  root.addEventListener("click", handleClick, true)
  return {
    update(nextParameters: ForumThreadParameters) {
      const changed = threadId !== nextParameters.threadId
      threadId = nextParameters.threadId
      copiedMessage = nextParameters.copiedMessage ?? ""
      showPosts()
      if (changed) resolveHash()
    },
    destroy() {
      pending?.abort()
      view?.removeEventListener("hashchange", resolveHash)
      root.removeEventListener("click", handleClick, true)
    }
  }
}
