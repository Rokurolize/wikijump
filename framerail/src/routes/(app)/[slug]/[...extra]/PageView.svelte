<script lang="ts">
  import { fromAction } from "svelte/attachments"
  import "./responsive-tables.css"

  import { deletionControls, type PageDeletePermission } from "$lib/page-deletion"
  import { page } from "$app/state"
  import { goto } from "$app/navigation"
  import { getPageLayoutContext } from "$lib/layout/page-layout-context"
  import { errorPopupState } from "$lib/layout/stores.svelte"
  import {
    createPageWikitextLoader,
    pageWikitextKey,
    type PageWikitextKey
  } from "$lib/page-wikitext-loader"
  import { Layout, PagePane } from "$lib/types"
  import {
    deletePermissionDeniedMessage,
    editDeniedPopup,
    editPermissionDeniedMessage,
    movePermissionDeniedMessage
  } from "$lib/wikidot/wikidot-locale"
  import { resolveWikidotPageRoute } from "$lib/wikidot/page-route"
  import {
    buildGeneratedPageStylesHead,
    buildGeneratedStylesheetLinksHead,
    buildGeneratedStylesheetPreloadHead,
    getPageFontPreloadHrefs
  } from "$lib/generated-page-styles"
  import {
    isWikidotFragmentPage,
    openWikidotPrinterFriendly,
    requestWikidotPageDiscussion,
    wikidotOpenPanePermissionKind,
    wikidotPageDiscussionPath
  } from "$lib/wikidot/wikidot-page-actions"
  import { materializeWikidotRateActionHtml } from "$lib/wikidot/wikidot-rate-action-html"
  import { updateWikidotRateWidget } from "$lib/wikidot/wikidot-rate-widget"
  import { wikidotPageContentBehaviors } from "$lib/wikidot/page-content-behaviors"
  import {
    resolveWikidotHashMagicPagePane,
    resolveWikidotHashMagicSiteToolsReport
  } from "$lib/wikidot/wikidot-hash-magic"
  import type { WikidotSiteToolsReport } from "$lib/wikidot/wikidot-site-tools"
  import {
    displayPageTitle,
    resolveUntitledPageTitleFallback
  } from "$lib/wikidot/wikidot-page-title"
  import { onMount } from "svelte"

  import PageLockStatus from "$lib/component/PageLockStatus.svelte"
  import CurrentPageActions from "./CurrentPageActions.svelte"
  import CurrentPageMetadata from "./CurrentPageMetadata.svelte"
  import PageHead from "./PageHead.svelte"
  import RevisionBanner from "./RevisionBanner.svelte"
  import PageSourceView from "./PageSourceView.svelte"
  import PageTreePanel from "./PageTreePanel.svelte"
  import WikidotFoundPageTags from "./WikidotFoundPageTags.svelte"
  import WikidotPageInfoBreak from "./WikidotPageInfoBreak.svelte"

  import type { PageFile } from "$lib/server/deepwell/page-file"
  import type { PageProps } from "./$types"
  import type { Optional } from "$lib/types"
  import type { PageRevisionModelFiltered } from "$lib/server/deepwell/page"
  import type { EditPermissionResult } from "$lib/wikidot/page-lock-status"
  import { deserialize } from "$app/forms"

  class PageViewPageMissingError extends Error {
    constructor() {
      super("PageView route data did not include a page.")
      this.name = "PageViewPageMissingError"
    }
  }

  let props: PageProps = $props()
  let { data } = $derived(props)
  const embeddedWikitext = $derived(data.wikitext)
  let currentWikitext = $state<string | undefined>(undefined)
  let loadedWikitextKey = $state<string | undefined>(undefined)
  const currentWikitextKey = $derived.by(() => {
    const pageId = data.page?.page_id
    const revisionNumber = data.page_revision?.revision_number
    return typeof pageId === "number" && typeof revisionNumber === "number"
      ? pageWikitextKey({ siteId: data.site.site_id, pageId, revisionNumber })
      : undefined
  })
  const pageData = $derived({
    ...data,
    ...((currentWikitext ?? embeddedWikitext) !== undefined
      ? { wikitext: currentWikitext ?? embeddedWikitext }
      : {})
  })
  const pageProps = $derived({ ...props, data: pageData })
  const wikitextLoader = createPageWikitextLoader({
    currentKey: () => currentWikitextKey,
    fetchRevision: async (key: PageWikitextKey) => {
      const response = await fetch("?/revision", {
        method: "POST",
        headers: {
          accept: "application/json",
          "content-type": "text/plain;charset=UTF-8",
          "x-sveltekit-action": "true"
        },
        body: JSON.stringify({
          siteId: key.siteId,
          pageId: key.pageId,
          revisionNumber: key.revisionNumber,
          compiledHtml: false,
          wikitext: true
        })
      }).then((res) => res.text())
      const result = deserialize<
        { res: { wikitext?: string | null } },
        { message: string; code: string; data: Record<string, unknown> }
      >(response)
      if (result.type === "failure") {
        throw Object.assign(
          new Error(result.data?.message ?? "Unable to load page source."),
          {
            data: result.data
          }
        )
      }
      if (result.type !== "success") throw new Error("Unable to load page source.")
      const source = result.data?.res?.wikitext
      if (typeof source !== "string") throw new Error("Unable to load page source.")
      return source
    }
  })

  $effect(() => {
    if (loadedWikitextKey === currentWikitextKey) return
    loadedWikitextKey = currentWikitextKey
    currentWikitext = embeddedWikitext
  })

  $effect(() => {
    if (showSource && embeddedWikitext === undefined && currentWikitext === undefined) {
      showSource = false
      void openSource()
    }
  })

  async function ensureCurrentWikitext(): Promise<boolean> {
    const pageId = data.page?.page_id
    const revisionNumber = data.page_revision?.revision_number
    if (
      typeof pageId !== "number" ||
      typeof revisionNumber !== "number" ||
      currentWikitextKey === undefined
    ) {
      return false
    }
    try {
      const source = await wikitextLoader.ensure({
        siteId: data.site.site_id,
        pageId,
        revisionNumber
      })
      if (
        currentWikitextKey ===
        pageWikitextKey({
          siteId: data.site.site_id,
          pageId,
          revisionNumber
        })
      ) {
        currentWikitext = source
      }
      return true
    } catch (error) {
      const { currentEditFailureMessage } =
        await import("$lib/wikidot/editor-labels-client")
      errorPopupState.current = {
        state: true,
        message: currentEditFailureMessage(error, "Unable to load page source."),
        data: error instanceof Error && "data" in error ? error.data : null
      }
      return false
    }
  }
  const routedPage = $derived.by(() => {
    const currentPage = data.page
    if (!currentPage) throw new PageViewPageMissingError()
    return currentPage
  })
  const pageLayoutContext = getPageLayoutContext()

  let showSource = $state<boolean>(false)
  let showPageOptions = $state<boolean>(false)
  let showRevision = $state<boolean>(false)
  let revision = $state<Optional<PageRevisionModelFiltered>>(undefined)
  let revisionContext = $state<string | null>(null)
  let deletePermission = $state<PageDeletePermission>()
  let pagePaneState = $state<PagePane>(PagePane.None)
  let siteToolsInitialReport = $state<WikidotSiteToolsReport | null>(null)
  let siteToolsOpenId = $state(0)
  let wikidotFilesListReady = $state(false)
  let wikidotFilesPrefetched = $state<PageFile[] | null>(null)
  let wikidotFilesRequestId = 0
  let wikidotBacklinksReady = $state(false)
  let wikidotWatchersReady = $state(false)
  let auxPaneRequestId = $state(0)
  let contentWarningDismissed = $state(false)

  function onAuxPaneReadStateChange(
    pane: "backlinks" | "watchers",
    readState: "loading" | "success" | "failure"
  ) {
    if (pane === "backlinks") wikidotBacklinksReady = readState === "success"
    else wikidotWatchersReady = readState === "success"
  }

  async function preloadWikidotFiles() {
    const requestId = ++wikidotFilesRequestId
    wikidotFilesListReady = false
    wikidotFilesPrefetched = null
    try {
      const response = await fetch("?/fileList", {
        method: "POST",
        body: JSON.stringify({
          siteId: data.site.site_id,
          pageId: data.page?.page_id,
          deleted: false
        })
      }).then((res) => res.text())
      if (requestId !== wikidotFilesRequestId || pagePaneState !== PagePane.File) return
      const result = deserialize<
        { res: PageFile[] },
        { message: string; code: string; data: Record<string, unknown> }
      >(response)
      if (result.type === "success" && Array.isArray(result.data?.res)) {
        wikidotFilesPrefetched = result.data.res
        wikidotFilesListReady = true
      } else {
        console.error("Wikidot Files list did not return an authoritative result")
      }
    } catch (error) {
      if (requestId === wikidotFilesRequestId) {
        console.error("Wikidot Files list request failed", error)
      }
    }
  }
  let EditorPane = $state<typeof import("./EditorPane.svelte").default>()
  let EditSectionPane = $state<typeof import("./EditSectionPane.svelte").default>()
  let PagePaneContentComponent =
    $state<typeof import("./PagePaneContent.svelte").default>()
  let editSection = $state<{
    index: number
    level: number
    start: number
    end: number
  }>()
  let wikidotPageActions = $derived(data.wikidot_page_actions)
  let wikidotPageWatch = $derived(data.wikidot_page_watch)
  let canViewSource = $derived(
    !("can_view_source" in data) || data.can_view_source !== false
  )
  let canViewHistory = $derived(
    !("can_view_history" in data) || data.can_view_history !== false
  )
  let dataFormEditing = $derived(!!data.options?.edit && !!data.data_form)
  let actionAreaHidden = $derived(
    (!showSource && pagePaneState === PagePane.None && !editSection) ||
      (pagePaneState === PagePane.File && !wikidotFilesListReady) ||
      (pagePaneState === PagePane.Backlinks && !wikidotBacklinksReady) ||
      (pagePaneState === PagePane.Watchers && !wikidotWatchersReady)
  )
  let isDirectWikidotFragmentPage = $derived(
    pageLayoutContext.current === Layout.WIKIDOT &&
      !data.options?.debug &&
      !data.options?.no_render &&
      !showRevision &&
      isWikidotFragmentPage(data.page_revision?.tags)
  )
  let compiledBodyStyles = $derived(
    data.options?.debug || data.options?.no_render
      ? []
      : showRevision
        ? (revision?.compiled_body_styles ?? [])
        : (data.compiled_body_styles ?? [])
  )
  let compiledBodyStylesHead = $derived(
    pageLayoutContext.current === Layout.WIKIDOT
      ? ""
      : buildGeneratedStylesheetPreloadHead(
          compiledBodyStyles,
          data.compiled_stylesheet_links ?? []
        ) +
          buildGeneratedStylesheetLinksHead(data.compiled_stylesheet_links ?? []) +
          buildGeneratedPageStylesHead(compiledBodyStyles)
  )
  let renderedBodyHtml = $derived(
    showRevision
      ? revision?.compiled_body_html
      : materializeWikidotRateActionHtml(
          data.compiled_body_html,
          currentRateRegistry()?.actions ?? []
        )
  )
  let pageFontPreloadHrefs = $derived(
    pageLayoutContext.current === Layout.WIKIDOT
      ? []
      : getPageFontPreloadHrefs(data.site.locale, renderedBodyHtml, [
          data.page_revision?.title,
          ...compiledBodyStyles
        ])
  )

  function removeWikidotHtmlHydrationMarkers() {
    const pageContent = document.querySelector<HTMLElement>("#page-content")
    if (!pageContent) return

    // Svelte wraps a server-rendered {@html} value in empty boundary comments
    // for hydration. Keep those anchors through hydration, then remove only
    // the two boundary nodes so imported Wikidot content has no framework DOM.
    const firstChild = pageContent.firstChild
    if (firstChild?.nodeType === Node.COMMENT_NODE) {
      firstChild.remove()
    }

    const lastChild = pageContent.lastChild
    if (lastChild?.nodeType === Node.COMMENT_NODE) {
      lastChild.remove()
    }
  }

  async function checkPagePermission(kind: "edit" | "move" | "delete"): Promise<boolean> {
    const routes = {
      edit: "?/editPermission",
      move: "?/movePermission",
      delete: "?/deletePermission"
    } as const
    const grantKeys = {
      edit: "can_edit",
      move: "can_move",
      delete: "can_delete"
    } as const
    const denialMessages = {
      edit: editPermissionDeniedMessage(data.site.locale),
      move: movePermissionDeniedMessage(),
      delete: deletePermissionDeniedMessage()
    } as const
    const res = await fetch(routes[kind], {
      method: "POST",
      body: ""
    }).then((res) => res.text())

    const result = deserialize<
      { res: Record<string, unknown> },
      { message: string; code: string; data: Record<string, unknown> }
    >(res)

    if (result.type === "failure" && result.data?.message) {
      errorPopupState.current = {
        state: true,
        message: result.data.message,
        data: result.data
      }
      return false
    }
    if (kind === "delete" && result.type === "success" && result.data?.res) {
      deletePermission = result.data.res as unknown as PageDeletePermission
      if (deletionControls(deletePermission).canOpen) return true
    }
    const grantKey = grantKeys[kind]
    if (result.type === "success" && result.data?.res && !result.data.res[grantKey]) {
      errorPopupState.current =
        kind === "edit"
          ? editDeniedPopup(
              result.data.res as unknown as EditPermissionResult,
              data.internationalization,
              data.site.locale
            )
          : {
              state: true,
              message: denialMessages[kind],
              data: null
            }
      return false
    }
    return result.type === "success" && result.data?.res?.[grantKey] === true
  }

  async function checkEditPermission(): Promise<boolean> {
    return checkPagePermission("edit")
  }

  async function navigateEdit() {
    if (!(await checkEditPermission())) return

    const options: string[] = Object.entries({
      norender: data.options.no_render,
      noredirect: data.options.no_redirect,
      debug: data.options.debug
    })
      .filter(([, enabled]) => enabled)
      .map(([key]) => `/${key}`)

    goto(resolveWikidotPageRoute(`${routedPage.slug}${options.join("")}/edit`), {
      reset: false
    })
  }

  async function openEditTagsPane() {
    if (!(await checkEditPermission())) return
    if (!(await ensureCurrentWikitext())) return
    activatePagePane(PagePane.Tags)
  }

  function setShowRevision(state: boolean) {
    showRevision = state
  }

  function toggleShowPageOptions(state?: boolean) {
    if (state !== undefined) showPageOptions = state
    else showPageOptions = !showPageOptions
  }

  function setRevision(rev: Optional<PageRevisionModelFiltered>) {
    revision = rev
  }

  function setRevisionContext(context: string | null) {
    revisionContext = context
  }

  function closeRevision() {
    showRevision = false
    setRevisionContext(null)
  }

  async function ensureEditorPane() {
    EditorPane ??= (await import("./EditorPane.svelte")).default
  }

  async function ensureEditSectionPane() {
    EditSectionPane ??= (await import("./EditSectionPane.svelte")).default
  }

  async function ensurePagePaneContent() {
    PagePaneContentComponent ??= (await import("./PagePaneContent.svelte")).default
  }

  function activatePagePane(pane: PagePane) {
    if (pane === PagePane.History && !canViewHistory) return
    showSource = false
    editSection = undefined
    if (pane === PagePane.File) {
      if (pageLayoutContext.current === Layout.WIKIDOT) {
        void preloadWikidotFiles()
      }
    }
    if (pane === PagePane.Backlinks) wikidotBacklinksReady = false
    if (pane === PagePane.Watchers) wikidotWatchersReady = false
    if (pane === PagePane.Backlinks || pane === PagePane.Watchers) {
      auxPaneRequestId += 1
    }
    pagePaneState = pane
  }

  async function openPagePane(pane: PagePane) {
    const kind = wikidotOpenPanePermissionKind(pane)
    if (kind && !(await checkPagePermission(kind))) return
    if (pane === PagePane.Append || pane === PagePane.Tags) {
      if (!(await ensureCurrentWikitext())) return
    }
    activatePagePane(pane)
  }

  function openSiteTools() {
    // Wikidot re-runs checkUrl after every Site Tools load, so a remaining report hash applies again.
    siteToolsInitialReport = resolveWikidotHashMagicSiteToolsReport(window.location.href)
    siteToolsOpenId += 1
    activatePagePane(PagePane.SiteTools)
  }

  function closeEditSection() {
    editSection = undefined
  }

  async function toggleEditSections() {
    const pageContent = document.querySelector<HTMLElement>("#page-content")
    if (!pageContent || showRevision) return
    if (!(await ensureCurrentWikitext())) return

    const { toggleWikidotEditSections } =
      await import("$lib/wikidot/wikidot-edit-sections")
    const hadControls = pageContent.querySelector(".edit-section-button") !== null
    const visible = toggleWikidotEditSections(
      pageContent,
      currentWikitext ?? "",
      (section) => {
        showSource = false
        pagePaneState = PagePane.None
        editSection = section
        void ensureEditSectionPane()
      }
    )
    if (!visible) closeEditSection()
    if (!visible && !hadControls) {
      errorPopupState.current = {
        state: true,
        title: data.internationalization?.error ?? "Error",
        message: "There are no isolated sections to edit.",
        data: null
      }
    }
  }

  const legacyRequestRuntime = { fetch, deserialize }

  async function navigateWikidotDiscuss(event: MouseEvent) {
    event.preventDefault()
    const pageId = data.page?.page_id
    if (typeof pageId !== "number" || !Number.isSafeInteger(pageId) || pageId <= 0) {
      return
    }

    try {
      const response = await requestWikidotPageDiscussion(fetch, pageId)
      const discussionPath = wikidotPageDiscussionPath(response)
      if (discussionPath) {
        window.location.href = discussionPath
        return
      }
      errorPopupState.current = {
        state: true,
        title: data.internationalization?.error ?? "Error",
        leadIn: "Please note:",
        message: response.message ?? "Unable to create page discussion",
        data: null
      }
    } catch {
      errorPopupState.current = {
        state: true,
        title: data.internationalization?.error ?? "Error",
        leadIn: "Please note:",
        message: "Unable to create page discussion",
        data: null
      }
    }
  }

  function currentRateRegistry() {
    const registry = data.rate_actions
    return registry &&
      data.page &&
      data.page_revision &&
      registry.site_id === data.site.site_id &&
      registry.page_id === data.page.page_id &&
      registry.revision_id === data.page_revision.revision_id
      ? registry
      : null
  }

  async function setLegacyTags(actionIndex: number, actionFingerprint: string) {
    if (!data.page || !data.page_revision || showRevision) {
      throw new Error("This set-tags action is not available for the displayed revision.")
    }
    const { requestLegacySetTags } =
      await import("$lib/wikidot/wikidot-legacy-action-request")
    await requestLegacySetTags(legacyRequestRuntime, {
      pageId: data.page.page_id,
      lastRevisionId: data.page_revision.revision_id,
      actionIndex,
      actionFingerprint
    })
    window.location.reload()
  }

  async function rateFromLegacyWidget(
    actionIndex: number,
    actionFingerprint: string,
    _value: number,
    element: HTMLElement
  ) {
    const registry = currentRateRegistry()
    if (!registry) throw new Error("This page cannot be rated.")
    const { requestLegacyRate } =
      await import("$lib/wikidot/wikidot-legacy-action-request")
    const score = await requestLegacyRate(legacyRequestRuntime, {
      pageId: registry.page_id,
      lastRevisionId: registry.revision_id,
      actionIndex,
      actionFingerprint
    })
    updateWikidotRateWidget(element, score?.score)
  }

  async function cancelLegacyRating(
    actionIndex: number,
    actionFingerprint: string,
    element: HTMLElement
  ) {
    const registry = currentRateRegistry()
    if (!registry) throw new Error("This page cannot be rated.")
    const { requestLegacyRateCancel } =
      await import("$lib/wikidot/wikidot-legacy-action-request")
    const score = await requestLegacyRateCancel(legacyRequestRuntime, {
      pageId: registry.page_id,
      lastRevisionId: registry.revision_id,
      actionIndex,
      actionFingerprint
    })
    updateWikidotRateWidget(element, score?.score)
  }

  const legacyActionRuntime = {
    edit: navigateEdit,
    history: () => {
      if (canViewHistory) activatePagePane(PagePane.History)
    },
    source: () => {
      void openSource()
    },
    print: () => openWikidotPrinterFriendly(page.url.pathname),
    setTags: setLegacyTags,
    rate: rateFromLegacyWidget,
    cancelRate: cancelLegacyRating,
    error: (error: unknown) => {
      errorPopupState.current = {
        state: true,
        message: error instanceof Error ? error.message : "Legacy page action failed.",
        data: null
      }
    }
  }

  async function openSource(): Promise<boolean> {
    if (!canViewSource || !(await ensureCurrentWikitext())) return false
    showSource = true
    pagePaneState = PagePane.None
    return true
  }

  function requireCurrentMembershipAction(
    pageId: number,
    revisionId: number,
    label: string
  ) {
    if (
      !data.page ||
      !data.page_revision ||
      showRevision ||
      data.page.page_id !== pageId ||
      data.page_revision.revision_id !== revisionId
    ) {
      throw new Error(`${label} is not available for the displayed revision.`)
    }
  }

  async function joinFromLegacyControl(
    pageId: number,
    revisionId: number,
    actionIndex: number,
    actionFingerprint: string
  ) {
    requireCurrentMembershipAction(pageId, revisionId, "This Join action")
    const { requestMembershipJoin } =
      await import("$lib/wikidot/wikidot-membership-action-request")
    return requestMembershipJoin(legacyRequestRuntime, {
      pageId,
      lastRevisionId: revisionId,
      actionIndex,
      actionFingerprint
    })
  }

  async function applicationFromLegacyControl(
    pageId: number,
    revisionId: number,
    actionIndex: number,
    actionFingerprint: string,
    comment: string
  ) {
    requireCurrentMembershipAction(pageId, revisionId, "This membership application")
    const { requestMembershipApplication } =
      await import("$lib/wikidot/wikidot-membership-action-request")
    return requestMembershipApplication(legacyRequestRuntime, {
      pageId,
      lastRevisionId: revisionId,
      actionIndex,
      actionFingerprint,
      comment
    })
  }

  async function passwordFromLegacyControl(
    pageId: number,
    revisionId: number,
    actionIndex: number,
    actionFingerprint: string,
    password: string
  ) {
    requireCurrentMembershipAction(pageId, revisionId, "This membership password action")
    const { requestMembershipPassword } =
      await import("$lib/wikidot/wikidot-membership-action-request")
    return requestMembershipPassword(legacyRequestRuntime, {
      pageId,
      lastRevisionId: revisionId,
      actionIndex,
      actionFingerprint,
      password
    })
  }

  async function invitationFromLegacyControl(
    pageId: number,
    revisionId: number,
    actionIndex: number,
    actionFingerprint: string
  ) {
    requireCurrentMembershipAction(pageId, revisionId, "This membership invitation")
    const { requestMembershipEmailInvitation } =
      await import("$lib/wikidot/wikidot-membership-action-request")
    return requestMembershipEmailInvitation(legacyRequestRuntime, {
      pageId,
      lastRevisionId: revisionId,
      actionIndex,
      actionFingerprint
    })
  }

  const membershipActionRuntime = {
    application: applicationFromLegacyControl,
    invitation: invitationFromLegacyControl,
    join: joinFromLegacyControl,
    password: passwordFromLegacyControl,
    reload: () => window.location.reload(),
    error: legacyActionRuntime.error
  }

  let legacyActionParameters = $derived({
    actions: showRevision ? [] : (data.legacy_actions ?? []),
    rateActions: showRevision ? [] : (currentRateRegistry()?.actions ?? []),
    runtime: legacyActionRuntime
  })
  let membershipActionParameters = $derived({
    actions: showRevision ? [] : (data.membership_actions ?? []),
    runtime: membershipActionRuntime
  })
  let siteChangesActionParameters = $derived({ pageId: data.page.page_id })
  let pageContentBehaviorParameters = $derived({
    legacy: legacyActionParameters,
    membership: membershipActionParameters,
    siteChanges: siteChangesActionParameters
  })
  function currentPageContentBehaviorParameters() {
    return pageContentBehaviorParameters
  }

  onMount(() => {
    let disposed = false
    let uninstallBanSearch: (() => void) | undefined
    void import("$lib/wikidot/wikidot-ban-search").then((module) => {
      if (!disposed) {
        uninstallBanSearch = module.listenForBanSearch(
          document.body,
          data.internationalization ?? {}
        )
      }
    })
    return () => {
      disposed = true
      uninstallBanSearch?.()
    }
  })

  onMount(() => {
    if (data.options?.edit || data.options?.debug || data.options?.no_render) {
      return
    }
    const pageContent = document.getElementById("page-content")
    if (!pageContent) return

    const controller = new AbortController()
    let disposed = false
    let uninstallNavigation: (() => void) | undefined
    void import("$lib/wikidot/offline-page-offsets").then((module) => {
      if (disposed) return
      const slug = routedPage.slug
      const baseOrigin = window.location.origin
      const currentOffset =
        module.parseOffsetFromPath(window.location.pathname, slug, baseOrigin) ?? 0
      const store = module.createBrowserOfflineOffsetStore()

      void module.preloadPageOffsetsForOfflineReading({
        slug,
        currentOffset,
        currentTitle: document.title,
        currentHtml: pageContent.innerHTML,
        baseOrigin,
        store,
        signal: controller.signal
      })

      uninstallNavigation = module.installOfflineOffsetNavigation({
        root: pageContent,
        slug,
        baseOrigin,
        store
      })
    })

    return () => {
      disposed = true
      controller.abort()
      uninstallNavigation?.()
    }
  })

  onMount(() => {
    if (pageLayoutContext.current !== Layout.WIKIDOT || data.options?.edit) {
      return
    }

    switch (resolveWikidotHashMagicPagePane(window.location.href)) {
      case "history":
        activatePagePane(PagePane.History)
        break
      case "files":
        activatePagePane(PagePane.File)
        break
      case "edit-page":
        void navigateEdit()
        break
      case "edit-tags":
        void openEditTagsPane()
        break
      case "site-tools":
      case "wanted-pages":
      case "orphaned-pages":
      case "draft-pages":
        openSiteTools()
        break
    }
  })

  $effect(() => {
    if (showSource || pagePaneState !== PagePane.None) {
      void ensurePagePaneContent()
    }
  })

  $effect(() => {
    if (data.options?.edit) {
      void ensureEditorPane()
    }

    if (data.options?.history && canViewHistory) {
      pagePaneState = PagePane.History
    }
  })

  $effect(() => {
    if (
      pageLayoutContext.current !== Layout.WIKIDOT ||
      data.options?.debug ||
      data.options?.no_render ||
      renderedBodyHtml === undefined
    ) {
      return
    }

    queueMicrotask(removeWikidotHtmlHydrationMarkers)
  })

  const untitledPageTitle = $derived(
    resolveUntitledPageTitleFallback(data.internationalization)
  )

  const wikidotBreadcrumbHtml = $derived.by(() =>
    buildImportedWikidotBreadcrumbHtml(data, untitledPageTitle)
  )

  function buildImportedWikidotBreadcrumbHtml(
    source: unknown,
    fallbackTitle: string
  ): string | null {
    if (!source || typeof source !== "object") return null
    const record = source as {
      page?: { from_wikidot?: boolean | null } | null
      wikidot_breadcrumbs?: unknown
    }
    if (record.page?.from_wikidot !== true) return null
    if (
      !Array.isArray(record.wikidot_breadcrumbs) ||
      record.wikidot_breadcrumbs.length < 2
    ) {
      return null
    }
    const crumbs: { slug: string; title: string }[] = []
    for (const crumb of record.wikidot_breadcrumbs) {
      if (!crumb || typeof crumb !== "object") return null
      const slug = (crumb as { slug?: unknown }).slug
      const title = (crumb as { title?: unknown }).title
      if (typeof slug !== "string" || slug.length === 0 || typeof title !== "string") {
        return null
      }
      crumbs.push({ slug, title })
    }
    const current = crumbs[crumbs.length - 1]
    if (!current) return null
    const links = crumbs
      .slice(0, -1)
      .map(
        (crumb) =>
          `<a href="/${escapeWikidotBreadcrumbHtml(encodeWikidotBreadcrumbSlug(crumb.slug))}">${escapeWikidotBreadcrumbHtml(displayPageTitle(crumb.title, fallbackTitle))}</a>`
      )
      .join(" » ")
    return `<div id="breadcrumbs"> ${links} » ${escapeWikidotBreadcrumbHtml(displayPageTitle(current.title, fallbackTitle))} </div>`
  }

  function encodeWikidotBreadcrumbSlug(slug: string): string {
    return encodeURIComponent(slug).replaceAll("%3A", ":")
  }

  function escapeWikidotBreadcrumbHtml(value: string): string {
    return value.replace(/[&<>"]/g, (character) => {
      switch (character) {
        case "&":
          return "&amp;"
        case "<":
          return "&lt;"
        case ">":
          return "&gt;"
        case '"':
          return "&quot;"
        default:
          return character
      }
    })
  }
</script>

<PageHead
  {compiledBodyStylesHead}
  fontPreloadHrefs={pageFontPreloadHrefs}
  metaTags={showRevision ? [] : (data.meta_tags ?? [])}
/>

<RevisionBanner
  {data}
  {revision}
  {showRevision}
  {revisionContext}
  onClose={closeRevision}
/>

{#if pageLayoutContext.current === Layout.WIKIDOT}
  {#if data.options?.debug}
    <h2 class={{ hidden: dataFormEditing }}>Debug response</h2>
  {:else if showRevision}
    <div id="page-title" class={{ hidden: dataFormEditing }}>
      {displayPageTitle(revision?.title, untitledPageTitle)}
    </div>
  {:else if !data.has_inline_title_block}
    <div id="page-title" class={{ hidden: dataFormEditing }}>
      {displayPageTitle(data.page_revision?.title, untitledPageTitle)}
    </div>
  {/if}

  {#if wikidotBreadcrumbHtml && !data.options?.debug}
    {@html wikidotBreadcrumbHtml}
  {/if}

  {#if !showRevision && !contentWarningDismissed && data.content_warning_matches?.warned_tags?.length}
    <div
      class="content-warning-notice content-warning-splash"
      role="alertdialog"
      aria-label="Content warning"
    >
      <p>{data.internationalization?.["wiki-page-content-warning"]}</p>
      <button
        type="button"
        class="content-warning-dismiss"
        aria-label={data.internationalization?.["wiki-page-content-warning-dismiss"]}
        onclick={() => (contentWarningDismissed = true)}
      >
        ×
      </button>
    </div>
  {/if}

  {#if data.options?.debug}
    <div
      id="page-content"
      class={{ hidden: dataFormEditing }}
      {@attach fromAction(
        wikidotPageContentBehaviors,
        currentPageContentBehaviorParameters
      )}
    >
      <textarea class="debug">{JSON.stringify(page, null, 2)}</textarea>
    </div>
  {:else if data.options?.no_render}
    <!-- prettier-ignore -->
    <div id="page-content" class={{ hidden: dataFormEditing }} {@attach fromAction(wikidotPageContentBehaviors, currentPageContentBehaviorParameters)}>[[content]]</div>
  {:else}
    <div
      id="page-content"
      class={{
        hidden:
          dataFormEditing ||
          (!showRevision &&
            !contentWarningDismissed &&
            Boolean(data.content_warning_matches?.warned_tags?.length))
      }}
      {@attach fromAction(
        wikidotPageContentBehaviors,
        currentPageContentBehaviorParameters
      )}
    >
      {@html renderedBodyHtml}
    </div>
  {/if}

  {#if showRevision}
    {#if revision?.tags?.length}
      <WikidotFoundPageTags hidden={dataFormEditing} tags={revision.tags} />
    {/if}
  {:else if data.page_revision?.tags?.length}
    <WikidotFoundPageTags hidden={dataFormEditing} tags={data.page_revision.tags} />
  {/if}

  <WikidotPageInfoBreak />

  {#if !data.options?.edit}
    <PageLockStatus status={data.page_lock_status} />
    {#if Array.isArray(data.component_deprecations) && data.component_deprecations.length > 0}
      <div class="wj-component-deprecation-notices" role="alert">
        {#each data.component_deprecations as notice (notice.component_page_id)}
          <div class="wj-component-deprecation-banner">
            <a href={resolveWikidotPageRoute(notice.component_slug)}>
              {notice.component_slug}
            </a>:
            {notice.banner_text}
          </div>
        {/each}
      </div>
    {/if}
  {/if}

  {#if data.options?.edit}
    <div id="page-options-container" class={{ hidden: dataFormEditing }}>
      <div id="page-info">
        {#if data.wikidot_page_info_date}
          {data.wikidot_page_info_date.prefix}<span
            class={data.wikidot_page_info_date.className}
            style:display="inline"
          >
            {data.wikidot_page_info_date.text}
          </span>
        {:else if data.wikidot_page_info}
          {data.wikidot_page_info}
        {:else}
          {data.internationalization?.["wiki-page-revision"]}, {data
            .internationalization?.["wiki-page-last-edit"]}
        {/if}
      </div>
    </div>
    <div id="action-area">
      {#if EditorPane}
        <EditorPane {...pageProps} />
      {:else}
        <p class="pane-loading" aria-live="polite">Loading…</p>
      {/if}
    </div>
  {:else}
    <div id="page-options-container">
      <div id="page-info">
        {#if data.wikidot_page_info_date}
          {data.wikidot_page_info_date.prefix}<span
            class={data.wikidot_page_info_date.className}
            style:display="inline"
          >
            {data.wikidot_page_info_date.text}
          </span>
        {:else if data.wikidot_page_info}
          {data.wikidot_page_info}
        {:else}
          {data.internationalization?.["wiki-page-revision"]}, {data
            .internationalization?.["wiki-page-last-edit"]}
        {/if}
      </div>
      {#if wikidotPageWatch}
        <div class="page-watch-options">
          <!-- svelte-ignore a11y_invalid_attribute -->
          <a href="javascript:;">{wikidotPageWatch.label}</a>
          <!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- Wikidot help link, external -->
          [<a href={wikidotPageWatch.helpHref} rel="noopener noreferrer" target="_blank">
            {wikidotPageWatch.helpLabel}
          </a>]
        </div>
      {/if}
      <div
        id="page-options-bottom"
        class={["page-options-bottom", { hidden: !!data.options?.edit }]}
      >
        <!-- svelte-ignore a11y_invalid_attribute -->
        <a
          id="edit-button"
          class="btn btn-default"
          href="javascript:;"
          onclick={navigateEdit}
          type={wikidotPageActions ? undefined : "button"}
        >
          {wikidotPageActions?.edit ?? data.internationalization?.edit}
        </a>
        {#if !isDirectWikidotFragmentPage && wikidotPageActions?.showRate !== false}
          <!-- svelte-ignore a11y_invalid_attribute -->
          <a
            id="pagerate-button"
            class="btn btn-default"
            href="javascript:;"
            onclick={() => activatePagePane(PagePane.Vote)}
            type={wikidotPageActions ? undefined : "button"}
          >
            {#if wikidotPageActions?.ratingText}
              {wikidotPageActions.ratePrefix} (<span>
                {wikidotPageActions.ratingText}
              </span>)
            {:else}
              {wikidotPageActions?.rate ?? data.internationalization?.vote}
            {/if}
          </a>
        {/if}
        {#if wikidotPageActions}
          <!-- svelte-ignore a11y_invalid_attribute -->
          <a
            id="tags-button"
            class="btn btn-default"
            href="javascript:;"
            onclick={() => void openEditTagsPane()}
            type={wikidotPageActions ? undefined : "button"}
          >
            {wikidotPageActions.tags}
          </a>
          {#if wikidotPageActions.showDiscuss && wikidotPageActions.discussHref}
            <!-- eslint-disable svelte/no-navigation-without-resolve -- discuss URL from site data, not a route -->
            <a
              href={wikidotPageActions.discussHref}
              class="btn btn-default"
              id="discuss-button"
            >
              {wikidotPageActions.discuss}
            </a>
            <!-- eslint-enable svelte/no-navigation-without-resolve -->
          {:else if wikidotPageActions.showDiscuss}
            <!-- svelte-ignore a11y_invalid_attribute -->
            <a
              id="discuss-button"
              class="btn btn-default"
              href="javascript:;"
              onclick={navigateWikidotDiscuss}
              type={wikidotPageActions ? undefined : "button"}
            >
              {wikidotPageActions.discuss}
            </a>
          {/if}
        {/if}
        {#if canViewHistory}
          <!-- svelte-ignore a11y_invalid_attribute -->
          <a
            id="history-button"
            class="btn btn-default"
            href="javascript:;"
            onclick={() => activatePagePane(PagePane.History)}
            type={wikidotPageActions ? undefined : "button"}
          >
            {wikidotPageActions?.history ?? data.internationalization?.history}
          </a>
        {/if}
        <!-- svelte-ignore a11y_invalid_attribute -->
        <a
          id="files-button"
          class="btn btn-default"
          href="javascript:;"
          onclick={(event) => {
            event.preventDefault()
            activatePagePane(PagePane.File)
          }}
          type={wikidotPageActions ? undefined : "button"}
        >
          {wikidotPageActions?.files ?? data.internationalization?.files}
        </a>
        {#if wikidotPageActions}
          <!-- svelte-ignore a11y_invalid_attribute -->
          <a
            id="print-button"
            class="btn btn-default"
            href="javascript:;"
            onclick={() => openWikidotPrinterFriendly(page.url.pathname)}
            type={wikidotPageActions ? undefined : "button"}
          >
            {wikidotPageActions.print}
          </a>
          <!-- svelte-ignore a11y_invalid_attribute -->
          <a
            id="site-tools-button"
            class="btn btn-default"
            href="javascript:;"
            onclick={() => openSiteTools()}
            type={wikidotPageActions ? undefined : "button"}
          >
            {wikidotPageActions.siteTools}
          </a>
        {/if}

        <!-- svelte-ignore a11y_invalid_attribute -->
        <a
          id="more-options-button"
          class="btn btn-default"
          href="javascript:;"
          onclick={() => toggleShowPageOptions()}
          type={wikidotPageActions ? undefined : "button"}
        >
          {(wikidotPageActions
            ? showPageOptions
              ? "-\u00a0"
              : "+\u00a0"
            : showPageOptions
              ? "- "
              : "+ ") +
            (wikidotPageActions?.options ?? data.internationalization?.options)}
        </a>
      </div>
    </div>

    <div
      id="page-options-bottom-2"
      class="page-options-bottom form-actions"
      style:display={showPageOptions ? null : "none"}
    >
      {#snippet appendControl()}
        <!-- svelte-ignore a11y_invalid_attribute -->
        <a
          id="edit-append-button"
          class="btn btn-default"
          href="javascript:;"
          onclick={() => openPagePane(PagePane.Append)}
          type={wikidotPageActions ? undefined : "button"}
        >
          {wikidotPageActions?.append ??
            data.internationalization?.["wiki-page-action-append"]}
        </a>
      {/snippet}
      {#snippet sectionsControl()}
        <!-- svelte-ignore a11y_invalid_attribute -->
        <a
          id="edit-sections-button"
          class="btn btn-default"
          href="javascript:;"
          onclick={toggleEditSections}
          type={wikidotPageActions ? undefined : "button"}
        >
          {wikidotPageActions?.editSections ??
            data.internationalization?.["wiki-page-action-edit-sections"]}
        </a>
      {/snippet}
      {#if wikidotPageActions}
        {@render sectionsControl()}
        {@render appendControl()}
      {:else}
        {@render appendControl()}
        {@render sectionsControl()}
      {/if}
      <!-- svelte-ignore a11y_invalid_attribute -->
      <a
        id="edit-meta-button"
        class="btn btn-default"
        href="javascript:;"
        onclick={() => activatePagePane(PagePane.EditMeta)}
        type={wikidotPageActions ? undefined : "button"}
      >
        {wikidotPageActions?.editMeta ??
          data.internationalization?.["wiki-page-action-edit-meta"]}
      </a>
      <!-- svelte-ignore a11y_invalid_attribute -->
      <a
        id="watchers-button"
        class="btn btn-default"
        href="javascript:;"
        onclick={() => activatePagePane(PagePane.Watchers)}
        type={wikidotPageActions ? undefined : "button"}
      >
        {wikidotPageActions?.watchers ??
          data.internationalization?.["wiki-page-action-watchers"]}
      </a>
      <!-- svelte-ignore a11y_invalid_attribute -->
      <a
        id="backlinks-button"
        class="btn btn-default"
        href="javascript:;"
        onclick={() => activatePagePane(PagePane.Backlinks)}
        type={wikidotPageActions ? undefined : "button"}
      >
        {wikidotPageActions?.backlinks ??
          data.internationalization?.["wiki-page-action-backlinks"]}
      </a>
      {#if !wikidotPageActions}
        <!-- svelte-ignore a11y_invalid_attribute -->
        <a
          id="children-button"
          class="btn btn-default"
          href="javascript:;"
          onclick={() => activatePagePane(PagePane.Children)}
          type="button"
        >
          {data.internationalization?.["wiki-page-children"] ?? "Children"}
        </a>
      {/if}
      {#if canViewSource}
        <!-- svelte-ignore a11y_invalid_attribute -->
        <a
          id="view-source-button"
          class="btn btn-default"
          href="javascript:;"
          onclick={() => (showSource = true)}
          type={wikidotPageActions ? undefined : "button"}
        >
          {wikidotPageActions?.viewSource ??
            data.internationalization?.["wiki-page-view-source"]}
        </a>
      {/if}
      {#if !wikidotPageActions}
        <!-- svelte-ignore a11y_invalid_attribute -->
        <a
          id="layout-button"
          class="btn btn-default"
          href="javascript:;"
          onclick={() => activatePagePane(PagePane.Layout)}
          type="button"
        >
          {data.internationalization?.layout}
        </a>
      {/if}
      <!-- svelte-ignore a11y_invalid_attribute -->
      <a
        id="parent-page-button"
        class="btn btn-default"
        href="javascript:;"
        onclick={() => openPagePane(PagePane.Parent)}
        type={wikidotPageActions ? undefined : "button"}
      >
        {wikidotPageActions?.parent ?? data.internationalization?.parents}
      </a>
      <!-- svelte-ignore a11y_invalid_attribute -->
      <a
        id={wikidotPageActions ? "page-block-button" : "lock-page-button"}
        class="btn btn-default"
        href="javascript:;"
        onclick={() => openPagePane(PagePane.Lock)}
        type={wikidotPageActions ? undefined : "button"}
      >
        {wikidotPageActions?.lock ?? data.internationalization?.["wiki-page-action-lock"]}
      </a>
      <!-- svelte-ignore a11y_invalid_attribute -->
      <a
        id="rename-move-button"
        class="btn btn-default"
        href="javascript:;"
        onclick={() => openPagePane(PagePane.Move)}
        type={wikidotPageActions ? undefined : "button"}
      >
        {wikidotPageActions?.rename ??
          data.internationalization?.["wiki-page-action-rename-move"]}
      </a>
      <!-- svelte-ignore a11y_invalid_attribute -->
      <a
        id="delete-button"
        class="btn btn-default"
        href="javascript:;"
        onclick={() => openPagePane(PagePane.Delete)}
        type={wikidotPageActions ? undefined : "button"}
      >
        {wikidotPageActions?.delete ?? data.internationalization?.delete}
      </a>
    </div>

    <!-- Wikidot hides this inline so theme #action-area rules cannot expose an empty pane. -->
    <div
      id="action-area"
      class={{ hidden: actionAreaHidden }}
      style:display={actionAreaHidden ? "none" : undefined}
    >
      {#if (showSource || pagePaneState !== PagePane.None || editSection) && (pagePaneState !== PagePane.File || wikidotFilesListReady) && (pagePaneState !== PagePane.Backlinks || wikidotBacklinksReady) && (pagePaneState !== PagePane.Watchers || wikidotWatchersReady)}
        <!-- svelte-ignore a11y_invalid_attribute -->
        <a
          class="action-area-close btn btn-danger"
          href="javascript:;"
          onclick={() => {
            showSource = false
            pagePaneState = PagePane.None
            siteToolsInitialReport = null
            closeEditSection()
          }}
          type="button"
        >
          {data.internationalization?.close}
        </a>
      {/if}

      {#if editSection}
        {#if EditSectionPane}
          {#key editSection.index}
            <EditSectionPane
              {...pageProps}
              close={closeEditSection}
              section={editSection}
            />
          {/key}
        {:else}
          <p class="pane-loading" aria-live="polite">Loading…</p>
        {/if}
      {/if}

      {#if pagePaneState !== PagePane.File || wikidotFilesListReady}
        {#if PagePaneContentComponent}
          <PagePaneContentComponent
            {deletePermission}
            props={pageProps}
            {setRevision}
            {setShowRevision}
            {setRevisionContext}
            {showSource}
            wikidot
            initialFileList={wikidotFilesPrefetched}
            initialSiteToolsReport={siteToolsInitialReport}
            {siteToolsOpenId}
            onFileListVisibilityChange={(ready) => (wikidotFilesListReady = ready)}
            onPaneReadStateChange={onAuxPaneReadStateChange}
            {auxPaneRequestId}
            bind:pagePaneState
          />
        {:else if showSource || pagePaneState !== PagePane.None}
          <p class="pane-loading" aria-live="polite">Loading…</p>
        {/if}
      {/if}
    </div>
  {/if}
{:else}
  {#if data.options?.debug}
    <h2>Debug response</h2>
  {:else if showRevision}
    <h2 class="page-title">
      {displayPageTitle(revision?.title, untitledPageTitle)}
    </h2>
  {:else if !data.has_inline_title_block}
    <h2 class="page-title">
      {displayPageTitle(data.page_revision?.title, untitledPageTitle)}
    </h2>
  {/if}

  <hr />

  {#if !showRevision && !contentWarningDismissed && data.content_warning_matches?.warned_tags?.length}
    <div class="content-warning-notice" role="note">
      <p>{data.internationalization?.["wiki-page-content-warning"]}</p>
      <button
        type="button"
        class="content-warning-dismiss"
        aria-label={data.internationalization?.["wiki-page-content-warning-dismiss"]}
        onclick={() => (contentWarningDismissed = true)}
      >
        ×
      </button>
    </div>
  {/if}

  <div class="page-content">
    {#if data.options?.debug}
      <textarea class="debug">{JSON.stringify(page, null, 2)}</textarea>
    {:else if data.options?.no_render}
      {data.internationalization?.["wiki-page-no-render"]}
      <PageSourceView source={pageData.wikitext ?? ""} />
    {:else if showRevision}
      {@html revision?.compiled_body_html}
    {:else}
      {@html data.compiled_body_html}
    {/if}
  </div>

  <CurrentPageMetadata {data} {revision} {showRevision} />
  {#if data.reading_time && data.reading_time.estimated_reading_minutes > 0}
    <p
      class="wj-reading-time-meta"
      data-reading-minutes={data.reading_time.estimated_reading_minutes}
    >
      Estimated reading time: ~{data.reading_time.estimated_reading_minutes} min ({data
        .reading_time.word_count + data.reading_time.cjk_char_count} words/chars)
    </p>
  {/if}

  {#if !data.options?.edit}
    <PageLockStatus status={data.page_lock_status} />
    {#if Array.isArray(data.component_deprecations) && data.component_deprecations.length > 0}
      <div class="wj-component-deprecation-notices" role="alert">
        {#each data.component_deprecations as notice (notice.component_page_id)}
          <div class="wj-component-deprecation-banner">
            <a href={resolveWikidotPageRoute(notice.component_slug)}>
              {notice.component_slug}
            </a>:
            {notice.banner_text}
          </div>
        {/each}
      </div>
    {/if}
  {/if}

  {#if data.page && !showRevision && !data.options?.edit && !data.options?.debug && !data.options?.no_render}
    <PageTreePanel {...props} />
  {/if}

  {#if data.options?.edit}
    {#if EditorPane}
      <EditorPane {...pageProps} />
    {:else}
      <p class="pane-loading" aria-live="polite">Loading…</p>
    {/if}
  {:else}
    <CurrentPageActions
      activatePagePane={openPagePane}
      {data}
      {navigateEdit}
      bind:showSource
    />
  {/if}

  {#if PagePaneContentComponent}
    <PagePaneContentComponent
      {deletePermission}
      props={pageProps}
      {setRevision}
      {setShowRevision}
      {setRevisionContext}
      {showSource}
      wikidot={false}
      bind:pagePaneState
    />
  {:else if showSource || pagePaneState !== PagePane.None}
    <p class="pane-loading" aria-live="polite">Loading…</p>
  {/if}
{/if}

<style global lang="scss">
  @use "./page";

  .content-warning-notice {
    display: flex;
    gap: 1rem;
    align-items: center;
    padding: 0.5rem 0.75rem;
    margin: 0.75rem 0;
    background: #fff7d6;
    border: 1px solid #b89b38;
    border-radius: 0.25rem;
  }

  .content-warning-notice p {
    flex: 1;
    margin: 0;
  }

  .content-warning-dismiss {
    flex: none;
  }
</style>
