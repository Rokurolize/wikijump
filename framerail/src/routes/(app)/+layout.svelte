<script lang="ts">
  import uiSprite from "$assets/ui.svg?raw"

  // Inline SVG in HTML needs no xmlns declaration, and served Wikijump
  // documents must not carry one (tests/wikidot-document-context).
  const uiSpriteMarkup = uiSprite.replace(' xmlns="http://www.w3.org/2000/svg"', "")

  import ChromeLocaleSwitcher from "$lib/ChromeLocaleSwitcher.svelte"
  import SigmaEsque from "$lib/sigma-esque/sigma-esque.svelte"
  import Wikidot from "$lib/sigma-esque/wikidot.svelte"
  import ErrorPopup from "$lib/popup/error.svelte"
  import { toast, toasts } from "$lib/component/scripts/toasts.svelte"

  import { page } from "$app/state"
  import { onMount, setContext } from "svelte"
  import { pageLayoutState, errorPopupState } from "$lib/layout/stores.svelte"
  import { Layout } from "$lib/types"
  import {
    WIKIDOT_FOOTER_STYLE,
    buildWikidotAccountLabels,
    buildWikidotFooterHtml,
    buildWikidotLicenseHtml,
    buildWikidotLoginLabels,
    isImportedWikidotView,
    shouldUseWikidotLicenseHtml
  } from "$lib/wikidot/wikidot-footer"
  import {
    resolveNativeFooterLinks,
    type NativeFooterDestinationKey
  } from "$lib/platform-footer-links"
  import {
    PAGE_LAYOUT_CONTEXT_KEY,
    type PageLayoutContext
  } from "$lib/layout/page-layout-context"
  import {
    resolveShellLayoutValue as resolveShellLayout,
    sideBarHasCloseMenuValue as sideBarHasCloseMenu
  } from "$lib/layout/wikidot-shell-decision"
  import {
    assembledPageDocumentTitle,
    userInfoDisplayNameFromPageData
  } from "$lib/wikidot/assembled-page-document-title"
  import { shouldRenderManageSiteTakeover } from "$lib/wikidot/manage-site-takeover"
  import {
    resolveCanonicalViewData,
    resolveCanonicalViewMetadata
  } from "$lib/view-data-decision.js"
  import { resolve } from "$app/paths"
  import {
    resolveWikidotSessionUserName,
    resolveWikidotSiteTagline,
    resolveWikidotSiteTitle,
    shouldUseSandboxWikidotChrome
  } from "$lib/wikidot/wikidot-chrome"
  import {
    buildGeneratedPageStylesHead,
    buildGeneratedStylesheetLinksHead,
    buildGeneratedStylesheetPreloadHead
  } from "$lib/generated-page-styles"
  import {
    IOS_ICON_DECLARATIONS,
    IOS_ICON_ROUTE_PREFIX,
    faviconDeclaration,
    hasIosIcons,
    iconSiteForHead,
    windowsTileDeclaration
  } from "$lib/site-icons"
  import { siteHeadFallbacks, unsupersededHeadFallbacks } from "$lib/head-metadata"
  import { SIGMA_STYLESHEET_IMPORT_HREFS } from "$lib/wikidot/wikidot-sigma-stylesheet-imports"
  import { installWikidotCategories } from "$lib/wikidot/wikidot-categories.js"
  import { installJavascriptAnchorGuard } from "$lib/wikidot/wikidot-javascript-anchors.js"
  import { installWikidotNewPageHelper } from "$lib/wikidot/wikidot-new-page-helper"
  import {
    buildWikidotHovertipContainersHtml,
    installWikidotHovertips
  } from "$lib/wikidot/wikidot-hovertips"
  import { installWikidotOdates } from "$lib/wikidot/wikidot-odates"
  import { installWikidotTimers } from "$lib/wikidot/wikidot-timers"
  import { installWikidotEquationPreviews } from "$lib/wikidot/wikidot-equation-references"
  import { installWikidotReferencePreviews } from "$lib/wikidot/wikidot-reference-previews"
  import { installWikidotMathCopy } from "$lib/wikidot/wikidot-math-copy"
  import { applyLocalStyleToDocument, loadLocalStyleState } from "$lib/local-style-picker"
  import ManageSitePanel from "$lib/wikidot/ManageSitePanel.svelte"
  import WikidotBottomToolbar from "$lib/wikidot/WikidotBottomToolbar.svelte"
  import WikidotLoginDialog from "$lib/wikidot/WikidotLoginDialog.svelte"
  import {
    installWikidotLoginActionHandler,
    isPlainPrimaryActivation
  } from "$lib/wikidot/wikidot-login-dialog"
  import {
    installWikidotSearchAll,
    submitWikidotTopSearch
  } from "$lib/wikidot/wikidot-search.js"
  import {
    builtInThemeHeadHtml,
    customThemeHeadHtml,
    normalizeGoogleAnalyticsSettings,
    normalizeThemeSetting,
    resolveExternalThemeHref,
    normalizeModuleThemePreviewUrl,
    resolveThemePreviewUrl,
    siteFilePresenceKey
  } from "$lib/site-settings.js"

  const WIKIDOT_SEARCH_CHROME_HTML =
    '<div id="search-top-box" class="form-search"><form id="search-top-box-form" class="input-append" action="dummy"><input id="search-top-box-input" name="query" class="text empty search-query" size="15" type="text" value="Search this site"/><input name="search" class="button btn" type="submit" value="Search" /></form></div>'

  let { children } = $props()

  let wikidotSignInOpen = $state(false)
  function openWikidotSignIn(event: MouseEvent) {
    if (!isPlainPrimaryActivation(event)) return
    event.preventDefault()
    wikidotSignInOpen = true
  }

  function closeErrorPopup() {
    errorPopupState.current = {
      state: false,
      message: null,
      data: null
    }
  }

  function clearWikidotSearchPrompt(event: FocusEvent) {
    const input = event.currentTarget as HTMLInputElement
    if (input.classList.contains("empty")) {
      input.classList.remove("empty")
      input.value = ""
    }
  }

  function submitWikidotSearch(event: SubmitEvent) {
    submitWikidotTopSearch(event, window)
  }

  function resolveCurrentLayout() {
    return resolveShellLayout(resolveCanonicalViewData(page.error, page.data)) as Layout
  }

  const currentLayout = $derived.by(resolveCurrentLayout)
  const isPrinterFriendlyView = $derived(page.route.id === "/printer--friendly/[...path]")
  const canonicalView = $derived(resolveCanonicalViewMetadata(page.error, page.data))
  const viewData = $derived(canonicalView.viewData)
  const wikidotLocale = $derived(canonicalView.locale)
  const wikidotFooterHtml = $derived(buildWikidotFooterHtml(wikidotLocale))
  const nativeFooterLinks = $derived(
    resolveNativeFooterLinks(viewData?.native_footer_destinations)
  )
  const SIGMA_FOOTER_ORDER: readonly NativeFooterDestinationKey[] = [
    "docs",
    "terms-conditions",
    "privacy",
    "security"
  ]
  const nativeFooterHref = (key: NativeFooterDestinationKey) =>
    nativeFooterLinks.find((link) => link.key === key)?.href
  const wikidotLoginLabels = $derived(buildWikidotLoginLabels(wikidotLocale))
  const wikidotAccountLabels = $derived(buildWikidotAccountLabels(wikidotLocale))
  const wikidotLicenseHtml = $derived(
    buildWikidotLicenseHtml({
      licenseName: canonicalView.licenseName,
      licenseUrl: canonicalView.licenseUrl,
      licenseKind: canonicalView.licenseKind,
      licenseHtml: canonicalView.licenseHtml,
      locale: wikidotLocale,
      sourceSite: canonicalView.sourceSite
    })
  )
  const isImportedWikidotLayout = $derived(isImportedWikidotView(viewData))
  const manageSiteTakeover = $derived(
    shouldRenderManageSiteTakeover(currentLayout, viewData)
  )
  const documentTitle = $derived(
    assembledPageDocumentTitle({
      routeId: page.route.id,
      pageTitle: viewData?.page_revision?.title,
      siteName: viewData?.site?.name ?? "",
      importedWikidot: isImportedWikidotLayout,
      manageSiteTakeover,
      forumCategoryTitle: viewData?.forumCategoryTitle,
      forumThreadTitle: viewData?.forumThreadTitle,
      userInfoDisplayName: userInfoDisplayNameFromPageData(page.route.id, page.data),
      pageError: Boolean(page.error)
    })
  )
  const noscriptNotice = $derived(viewData?.internationalization?.["noscript-notice"])
  const useWikidotLicenseHtml = $derived(
    shouldUseWikidotLicenseHtml(isImportedWikidotLayout, canonicalView.licenseKind)
  )
  const useSandboxWikidotChrome = $derived(shouldUseSandboxWikidotChrome(viewData))
  const showTopToolbar = $derived(
    currentLayout === Layout.WIKIDOT && viewData?.site_settings?.toolbars?.top === true
  )
  const showBottomToolbar = $derived(
    currentLayout === Layout.WIKIDOT && viewData?.site_settings?.toolbars?.bottom === true
  )
  const promotedSites = $derived(viewData?.promoted_sites ?? [])
  const analyticsSettings = $derived(
    currentLayout === Layout.WIKIDOT
      ? normalizeGoogleAnalyticsSettings(viewData?.site_settings?.google_analytics)
      : normalizeGoogleAnalyticsSettings(undefined)
  )
  const analyticsProfile = $derived(
    analyticsSettings.enabled ? analyticsSettings.profile : null
  )
  const siteFileEvidence = $derived(viewData?.site ?? null)
  const siteFileAuthority = $derived(viewData?.site_file_domain ?? null)
  const effectiveTheme = $derived(
    normalizeThemeSetting(viewData?.theme, siteFileAuthority)
  )
  const themePreviewUrl = $derived(
    resolveThemePreviewUrl(
      viewData?.theme_previewer_no_ui,
      page.url.searchParams.get("theme_url")
    )
  )
  const moduleThemePreviewUrl = $derived(
    normalizeModuleThemePreviewUrl(viewData?.theme_previewer_url)
  )
  const siteFilePresence = $derived(
    new Set(
      Array.isArray(viewData?.site_file_presence)
        ? viewData.site_file_presence.filter(
            (key: unknown): key is string => typeof key === "string"
          )
        : []
    )
  )
  const isSiteFilePresent = (page: string, name: string) => {
    const key = siteFilePresenceKey(page, name)
    return key !== null && siteFilePresence.has(key)
  }
  const customThemeHtml = $derived(
    customThemeHeadHtml(
      effectiveTheme,
      siteFileEvidence,
      siteFileAuthority,
      isSiteFilePresent
    )
  )
  const externalThemeHref = $derived(
    resolveExternalThemeHref(
      effectiveTheme,
      siteFileEvidence,
      siteFileAuthority,
      isSiteFilePresent
    )
  )
  const builtInThemeHtml = $derived(builtInThemeHeadHtml(effectiveTheme))
  const themeStylesheetPreloadHead = $derived.by(() => {
    const links: { href: string }[] = []
    const styles: string[] = []
    if (moduleThemePreviewUrl) {
      links.push({ href: moduleThemePreviewUrl })
    } else if (!viewData?.theme_previewer_blank) {
      if (effectiveTheme.type === "built_in") {
        links.push(...SIGMA_STYLESHEET_IMPORT_HREFS.map((href) => ({ href })))
        styles.push(builtInThemeHtml)
      } else if (effectiveTheme.type === "external") {
        const href = externalThemeHref ?? effectiveTheme.url
        if (href) links.push({ href })
      } else if (effectiveTheme.type === "custom") {
        styles.push(customThemeHtml)
      }
    }
    if (themePreviewUrl) links.push({ href: themePreviewUrl })
    return buildGeneratedStylesheetPreloadHead(styles, links)
  })
  const generatedStylesheetPreloadHead = $derived(
    currentLayout === Layout.WIKIDOT
      ? buildGeneratedStylesheetPreloadHead(
          viewData?.compiled_body_styles ?? [],
          viewData?.compiled_stylesheet_links ?? []
        )
      : ""
  )
  const wikidotSiteTitle = $derived(resolveWikidotSiteTitle(viewData))
  const iconSite = $derived(
    iconSiteForHead(viewData?.site ?? null, isImportedWikidotLayout)
  )
  const siteFavicon = $derived(faviconDeclaration(iconSite))
  const siteHasIosIcons = $derived(hasIosIcons(iconSite))
  const siteWindowsTile = $derived(windowsTileDeclaration(iconSite))
  const headMetaFallbacks = $derived(
    unsupersededHeadFallbacks(
      siteHeadFallbacks(viewData?.site ?? null),
      viewData?.meta_tags ?? []
    )
  )
  const wikidotSiteTagline = $derived(resolveWikidotSiteTagline(viewData))
  const wikidotSessionUserName = $derived(resolveWikidotSessionUserName(viewData))
  const sessionUser = $derived(viewData?.user_session?.user)
  const userColorScheme = $derived.by(() => {
    const value = sessionUser?.color_scheme
    return value === "light" || value === "dark" ? value : "system"
  })
  const userFontPreference = $derived(
    sessionUser?.font_preference === "open-dyslexic" ? "open-dyslexic" : "default"
  )
  const chromeLocaleUserLocales = $derived(
    Array.isArray(sessionUser?.locales) ? sessionUser.locales : []
  )
  const chromeLocaleResolvedLocales = $derived(
    Array.isArray(viewData?.locales) ? viewData.locales : []
  )
  const chromeLocaleCatalogue = $derived(viewData?.internationalization ?? {})
  const chromeLocaleReturnTo = $derived(`${page.url.pathname}${page.url.search}`)
  const sideBarHasOwnCloseMenu = $derived(sideBarHasCloseMenu(viewData))
  const pageLayoutContext = $state<PageLayoutContext>({
    current: resolveCurrentLayout()
  })

  setContext(PAGE_LAYOUT_CONTEXT_KEY, pageLayoutContext)

  $effect(() => {
    if (currentLayout !== Layout.WIKIDOT) return
    let disposed = false
    let uninstallMath: (() => void) | undefined
    let mathMarkerObserver: MutationObserver | undefined
    const loadMath = () => {
      mathMarkerObserver?.disconnect()
      mathMarkerObserver = undefined
      void import("$lib/wikidot/wikidot-math").then((module) => {
        if (!disposed && !uninstallMath)
          uninstallMath = module.installWikidotMath(document)
      })
    }
    if (document.querySelector(".math-equation, .math-inline, .eref")) loadMath()
    else {
      mathMarkerObserver = new MutationObserver(() => {
        if (document.querySelector(".math-equation, .math-inline, .eref")) loadMath()
      })
      mathMarkerObserver.observe(document.documentElement, {
        childList: true,
        subtree: true
      })
    }
    const uninstallEquationPreviews = installWikidotEquationPreviews(document)
    const uninstallReferencePreviews = installWikidotReferencePreviews(document)
    return () => {
      disposed = true
      mathMarkerObserver?.disconnect()
      uninstallMath?.()
      uninstallEquationPreviews()
      uninstallReferencePreviews()
    }
  })

  onMount(() => {
    let disposed = false
    let stop: (() => void) | undefined
    applyLocalStyleToDocument(
      document,
      loadLocalStyleState(globalThis.localStorage),
      viewData?.site?.slug ?? null
    )
    const uninstallSearchAll = installWikidotSearchAll(window)
    const uninstallJavascriptAnchorGuard = installJavascriptAnchorGuard(document)
    const uninstallLoginActionHandler = installWikidotLoginActionHandler(document, {
      isSurfaceAvailable: () => isImportedWikidotLayout && !viewData?.user_session,
      openSurface: () => {
        wikidotSignInOpen = true
      }
    })
    const uninstallCategories = installWikidotCategories(window)
    const uninstallNewPageHelper = installWikidotNewPageHelper(window, (message) =>
      toast("error", message)
    )
    const uninstallHovertips = isImportedWikidotLayout
      ? installWikidotHovertips(document)
      : () => {}
    // Odate spans occur in rendered wikitext on every site, not only in
    // imported Wikidot layouts; as with OZONE, the rewrite to the span's
    // declared format in the viewer's timezone has to run everywhere,
    // otherwise the server-rendered UTC fallback text stays visible.
    const uninstallOdates = installWikidotOdates(document)
    const uninstallTimers = installWikidotTimers(document)
    // Math source lives in rendered article content on every layout, including
    // native surfaces that render user-generated wikitext.
    const uninstallMathCopy = installWikidotMathCopy(document)
    // ListPages boxes are content, not import provenance. Load their runtime
    // only when the current document actually carries a box; most pages never
    // use the module and should not pay for its pagination implementation.
    let uninstallListPagesPagination: (() => void) | undefined
    if (document.querySelector(".list-pages-box[data-lp-id]")) {
      void import("$lib/wikidot/wikidot-list-pages").then((module) => {
        if (!disposed) {
          uninstallListPagesPagination = module.installListPagesPagination(window)
        }
      })
    }
    let uninstallArticlePreload: (() => void) | undefined
    void import("$lib/wikidot/wikidot-article-preload").then((module) => {
      if (!disposed) uninstallArticlePreload = module.installArticleDataPreload(document)
    })
    let uninstallUserInfoTooltips: (() => void) | undefined
    let uninstallLinkPreviews: (() => void) | undefined
    if (currentLayout !== Layout.WIKIDOT) {
      void import("$lib/user-info-tooltip").then((module) => {
        if (!disposed) {
          uninstallUserInfoTooltips = module.installUserInfoTooltips(document)
        }
      })
      void import("$lib/link-preview").then((module) => {
        if (!disposed) uninstallLinkPreviews = module.installLinkPreviews(document)
      })
    }
    const wikidotSearchForm =
      document.querySelector<HTMLFormElement>("#search-top-box-form")
    const wikidotSearchInput = document.querySelector<HTMLInputElement>(
      "#search-top-box-input"
    )
    wikidotSearchForm?.addEventListener("submit", submitWikidotSearch)
    wikidotSearchInput?.addEventListener("focus", clearWikidotSearchPrompt)
    let codeMarkerObserver: MutationObserver | undefined
    const loadCodeHighlighting = () => {
      codeMarkerObserver?.disconnect()
      codeMarkerObserver = undefined
      void import("$lib/wikidot/wikidot-code-highlighting").then((module) => {
        if (!disposed) stop = module.observeWikidotCodeBlocks(document)
      })
    }
    if (document.querySelector(".code[data-wj-language], wj-code.wj-code")) {
      loadCodeHighlighting()
    } else {
      codeMarkerObserver = new MutationObserver(() => {
        if (document.querySelector(".code[data-wj-language], wj-code.wj-code"))
          loadCodeHighlighting()
      })
      codeMarkerObserver.observe(document.documentElement, {
        childList: true,
        subtree: true
      })
    }
    void import("$lib/dom/wj-tabs").then((module) => {
      if (!disposed) module.installWjTabs()
    })
    void import("$lib/dom/wj-latex").then((module) => {
      if (!disposed) module.installWjLatex()
    })
    return () => {
      disposed = true
      stop?.()
      codeMarkerObserver?.disconnect()
      uninstallArticlePreload?.()
      uninstallUserInfoTooltips?.()
      uninstallLinkPreviews?.()
      uninstallSearchAll()
      uninstallCategories()
      uninstallNewPageHelper()
      uninstallJavascriptAnchorGuard()
      uninstallLoginActionHandler()
      uninstallHovertips()
      uninstallOdates()
      uninstallTimers()
      uninstallMathCopy()
      uninstallListPagesPagination?.()
      wikidotSearchForm?.removeEventListener("submit", submitWikidotSearch)
      wikidotSearchInput?.removeEventListener("focus", clearWikidotSearchPrompt)
    }
  })

  $effect.pre(() => {
    pageLayoutContext.current = currentLayout
    pageLayoutState.current = currentLayout
  })
</script>

{#if errorPopupState.current.state}
  <ErrorPopup exitPrompt={closeErrorPopup} />
{/if}

<div id="toasts" aria-live="polite">
  {#each [...toasts.items] as item (item)}
    <div class="toast toast-{item.type}" role="status">
      <span class="toast-message">{item.message}</span>
      <button class="toast-close" type="button" onclick={item.remove} aria-label="Close">
        ×
      </button>
    </div>
  {/each}
</div>

<svelte:head>
  <title>{documentTitle}</title>
  {#each headMetaFallbacks as tag (tag.name)}
    <meta name={tag.name} content={tag.content} />
  {/each}
  {#if analyticsProfile}
    <meta
      name="wikidot-site-analytics-profile"
      content={analyticsProfile}
      data-wikidot-site-analytics-valid="true"
    />
  {/if}
  {#if siteFavicon}
    <link href={siteFavicon.href} rel="shortcut icon" />
    <link href={siteFavicon.href} rel="icon" type={siteFavicon.type} />
  {:else}
    <link href="data:," rel="icon" />
  {/if}
  {#if siteHasIosIcons}
    {#each IOS_ICON_DECLARATIONS as iosIcon (iosIcon.filename)}
      <link
        href={`${IOS_ICON_ROUTE_PREFIX}${iosIcon.filename}`}
        rel="apple-touch-icon"
        sizes={iosIcon.sizes ?? undefined}
      />
    {/each}
  {/if}
  {#if siteWindowsTile}
    <meta name="msapplication-TileImage" content={siteWindowsTile.href} />
  {/if}
  {#if !isPrinterFriendlyView && currentLayout === Layout.WIKIDOT}
    {@html themeStylesheetPreloadHead}
    {@html generatedStylesheetPreloadHead}
    <link href="/wikidot/styles/wikidot-base-165bc434fd1d.css" rel="stylesheet" />
    <link href="/wikidot/styles/pagerate-db0bffe086ed.css" rel="stylesheet" />
    {#if moduleThemePreviewUrl}
      <link data-wikidot-site-theme href={moduleThemePreviewUrl} rel="stylesheet" />
    {:else if !viewData?.theme_previewer_blank}
      {#if effectiveTheme.type === "built_in"}
        <link href="/wikidot/styles/sigma-076b14dcd8d4.css" rel="stylesheet" />
      {/if}
      {#if effectiveTheme.type === "external"}
        <link
          data-wikidot-site-theme
          href={externalThemeHref ?? effectiveTheme.url}
          rel="stylesheet"
        />
      {:else if effectiveTheme.type === "custom"}
        {@html customThemeHtml}
      {:else}
        {@html builtInThemeHtml}
      {/if}
    {/if}
    {#if themePreviewUrl}
      <link data-wikidot-theme-preview href={themePreviewUrl} rel="stylesheet" />
    {/if}
    {@html buildGeneratedStylesheetLinksHead(viewData?.compiled_stylesheet_links ?? [])}
    {@html buildGeneratedPageStylesHead(viewData?.compiled_body_styles ?? [])}
  {/if}
</svelte:head>

<div hidden aria-hidden="true">{@html uiSpriteMarkup}</div>

{#if !isPrinterFriendlyView && noscriptNotice}
  <noscript class="wj-noscript-notice">{noscriptNotice}</noscript>
{/if}

{#if isPrinterFriendlyView}
  {@render children?.()}
{:else if manageSiteTakeover}
  <ManageSitePanel
    siteName={viewData?.site?.name ?? ""}
    body={viewData?.compiled_body_html ?? ""}
    loginLabels={wikidotLoginLabels}
    accountLabels={wikidotAccountLabels}
    sessionUserName={wikidotSessionUserName}
  />
{:else if currentLayout === Layout.WIKIDOT}
  {#if showTopToolbar}
    <div id="navi-bar">
      <a href="https://www.wikidot.com"><span>Wikidot.com</span></a>
      <div class="new-site">
        <form action="https://www.wikidot.com/new-site" method="get">
          <input
            name="address"
            class="text empty"
            type="text"
            value="site-name"
          />.wikidot.com
        </form>
      </div>
      <div class="action-buttons">
        <span>Edit</span>
        <span>History</span>
        <span>Tags</span>
        <span>Source</span>
      </div>
      <a class="random-site" href={resolve("random-site.php")}>Explore »</a>
    </div>
    <div id="navi-bar-shadow">&nbsp;</div>
  {/if}
  <Wikidot
    {userColorScheme}
    {userFontPreference}
    showCloseMenu={!sideBarHasOwnCloseMenu}
    footerStyle={isImportedWikidotLayout ? WIKIDOT_FOOTER_STYLE : undefined}
    footerLocale={wikidotLocale}
    footerAnonymous={!viewData?.user_session}
  >
    {#snippet header()}
      <h1>
        <a class="active" href={resolve("/(app)")}><span>{wikidotSiteTitle}</span></a>
      </h1>
      {#if wikidotSiteTagline}
        <h2>
          <span>{wikidotSiteTagline}</span>
        </h2>
      {/if}
      {@html WIKIDOT_SEARCH_CHROME_HTML}
      {#if useSandboxWikidotChrome && wikidotSessionUserName}
        <div class="login-status">
          <div class="btn-group logged-in">
            <button
              style:opacity={1}
              class="btn disabled user-karma-level-5"
              type="button"
            >
              <span class="printuser">{wikidotSessionUserName}</span>
            </button>
            {#if viewData?.user_session}
              <ChromeLocaleSwitcher
                userLocales={chromeLocaleUserLocales}
                resolvedLocales={chromeLocaleResolvedLocales}
                returnTo={chromeLocaleReturnTo}
                catalogue={chromeLocaleCatalogue}
              />
            {/if}
          </div>
        </div>
      {/if}
    {/snippet}

    {#snippet topBar()}
      {#if useSandboxWikidotChrome}
        <a class="navbar-brand" href={resolve("/(app)")}>Home</a>
      {/if}
      {@html viewData?.compiled_top_bar_html ?? ""}
    {/snippet}

    {#snippet loginStatus()}
      {#if !useSandboxWikidotChrome && wikidotSessionUserName}
        <div id="login-status">
          <ChromeLocaleSwitcher
            userLocales={chromeLocaleUserLocales}
            resolvedLocales={chromeLocaleResolvedLocales}
            returnTo={chromeLocaleReturnTo}
            catalogue={chromeLocaleCatalogue}
          />
          <a id="my-account" href={resolve("-/user")}>{wikidotSessionUserName}</a>
          <span class="printuser">{wikidotSessionUserName}</span>
          <!-- Wikidot-compatible legacy account toggle -->
          <!-- svelte-ignore a11y_invalid_attribute -->
          <a id="account-topbutton" href="javascript:;">&#9660;</a>
          <div id="account-options">
            <ul>
              <li>
                <a href={resolve("-/user")}>{wikidotAccountLabels.myAccount}</a>
              </li>
              <li>
                <a href={resolve("-/settings")}>{wikidotAccountLabels.settings}</a>
              </li>
              <li>
                <a href={resolve("-/logout")}>{wikidotAccountLabels.signOut}</a>
              </li>
            </ul>
          </div>
        </div>
      {:else if !useSandboxWikidotChrome && !viewData?.user_session}
        <div id="login-status">
          <a class="login-status-create-account btn" href={resolve("-/register")}>
            {wikidotLoginLabels.createAccount}
          </a>
          <span>{wikidotLoginLabels.or}</span>
          <a
            class="login-status-sign-in btn btn-primary"
            href={resolve("-/login")}
            onclick={isImportedWikidotLayout ? openWikidotSignIn : undefined}
          >
            {wikidotLoginLabels.signIn}
          </a>
          {#if isImportedWikidotLayout}
            <WikidotLoginDialog
              open={wikidotSignInOpen}
              onclose={() => (wikidotSignInOpen = false)}
            />
          {/if}
        </div>
      {/if}
    {/snippet}

    {#snippet sideBar()}
      {@html viewData?.compiled_side_bar_html ?? ""}
    {/snippet}

    {#snippet content()}
      {@render children?.()}
    {/snippet}

    {#snippet footer()}
      {#if isImportedWikidotLayout}
        <!--
        Wikidot destinations are absolute platform URLs or inert
        `javascript:;` controls, emitted verbatim in the standard
        template's markup rather than through `resolve`, which only
        accepts internal pathnames.
      -->
        {@html wikidotFooterHtml}
      {:else}
        <!--
        The same instance-level destinations as the native footer, in this
        layout's Docs | Terms | Privacy | Security order. They never resolve
        against the viewed wiki.
      -->
        <div class="options">
          {#each SIGMA_FOOTER_ORDER as key, index (key)}
            {#if index > 0}|{/if}
            <a href={nativeFooterHref(key)} rel="external">
              {viewData?.internationalization?.[key]}
            </a>
          {/each}
        </div>
        <div class="footer-powered-by">
          {viewData?.internationalization?.["footer-powered-by"]}
        </div>
      {/if}
    {/snippet}
    {#snippet license()}
      {#if useWikidotLicenseHtml}
        {@html wikidotLicenseHtml}
      {:else}
        {@html viewData?.internationalization?.["footer-license-unless"] ?? ""}
      {/if}
    {/snippet}
    {#snippet bottomToolbar()}
      {#if showBottomToolbar}
        <WikidotBottomToolbar sites={promotedSites} />
      {/if}
    {/snippet}
  </Wikidot>
  {#if isImportedWikidotLayout}
    {@html buildWikidotHovertipContainersHtml(wikidotLocale)}
  {/if}
{:else}
  {#snippet nativeSideBar()}
    {@html viewData?.compiled_side_bar_html ?? ""}
  {/snippet}
  <SigmaEsque
    {userColorScheme}
    {userFontPreference}
    sideBar={viewData?.compiled_side_bar_html?.trim() ? nativeSideBar : undefined}
  >
    {#snippet header()}
      <h1 class="header-wordmark">Wikijump</h1>
    {/snippet}

    {#snippet topBar()}
      {#if viewData?.user_session}
        <ChromeLocaleSwitcher
          userLocales={chromeLocaleUserLocales}
          resolvedLocales={chromeLocaleResolvedLocales}
          returnTo={chromeLocaleReturnTo}
          catalogue={chromeLocaleCatalogue}
        />
      {/if}
      {@html viewData?.compiled_top_bar_html ?? ""}
    {/snippet}

    {#snippet content()}
      {@render children?.()}
    {/snippet}

    {#snippet footer()}
      <div class="footer-inner">
        <ul class="footer-items">
          {#each nativeFooterLinks as link (link.key)}
            <li class="footer-item">
              <!--
              Platform/legal destinations are absolute instance-level URLs.
              They never resolve against the viewed wiki and never inherit a
              site origin.
            -->
              <a href={link.href} rel="external">
                {viewData?.internationalization?.[link.key]}
              </a>
            </li>
          {/each}
        </ul>
        <div class="footer-powered-by">
          {viewData?.internationalization?.["footer-powered-by"]}
        </div>
      </div>
    {/snippet}
  </SigmaEsque>
{/if}

<style global lang="scss">
  @use "../../lib/css/abstracts/variables" as *;

  #toasts {
    position: fixed;
    right: 1rem;
    bottom: 1rem;
    z-index: 10000;
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    max-width: min(28rem, calc(100vw - 2rem));
    pointer-events: none;
  }

  .wj-noscript-notice {
    display: block;
    padding: 0.75em 1em;
    color: #111;
    text-align: center;
    background: #fff7d6;
    border-bottom: 1px solid #b79b32;
  }

  .toast {
    display: flex;
    gap: 0.75rem;
    align-items: flex-start;
    padding: 0.75rem 1rem;
    color: #111;
    pointer-events: auto;
    background: #fff7d6;
    border: 1px solid #b79b32;
    border-radius: 4px;
    box-shadow: 0 2px 10px #0004;
  }

  .toast-message {
    flex: 1;
  }

  .toast-close {
    padding: 0;
    font: inherit;
    color: inherit;
    cursor: pointer;
    background: transparent;
    border: 0;
  }

  .odate[class*="time_"]:not(:empty) {
    display: inline !important;
  }

  $tablet-max-width: 767px;

  .user-color-scheme-light {
    color: var(--wj-text);
    color-scheme: light;
    background-color: var(--wj-background);
    --wj-text: #111;
    --wj-background: #fff;
    --wj-border: #0006;
    --wj-mild-text: #f0f0f0;
    --wj-accent: #0066cc;
  }

  .user-color-scheme-dark {
    color: var(--wj-text);
    color-scheme: dark;
    background-color: var(--wj-background);
    --wj-text: #b6c2cf;
    --wj-background: #222;
    --wj-border: #b6c2cf;
    --wj-mild-text: #bbb;
    --wj-accent: #44aaff;
  }

  body:has(.user-color-scheme-light) {
    color: #111 !important;
    color-scheme: light;
    background-color: #fff !important;
  }

  body:has(.user-color-scheme-dark) {
    color: #b6c2cf !important;
    color-scheme: dark;
    background-color: #222 !important;
  }

  body:has(.user-color-scheme-light) #container-wrap,
  body:has(.user-color-scheme-dark) #container-wrap {
    background-image: none !important;
  }

  body:has(.user-color-scheme-light) #main-content,
  body:has(.user-color-scheme-light) #page-content {
    color: inherit !important;
    background-color: transparent !important;
  }

  body:has(.user-color-scheme-dark) #main-content,
  body:has(.user-color-scheme-dark) #page-content {
    color: inherit !important;
    background-color: transparent !important;
  }

  .user-font-open-dyslexic,
  .user-font-open-dyslexic
    *:not(svg):not(symbol):not(path):not(script):not(style):not(.fa):not(
      [class*="fa-"]
    ):not(iconify-icon) {
    font-family:
      "OpenDyslexic", "OpenDyslexic3", Verdana, ui-sans-serif, system-ui, sans-serif !important;
  }

  .header-wordmark {
    margin: 0;
    font-family: var(--font-display);
    font-size: 3rem;
    font-weight: 700;
    line-height: 1;
    color: #fff;
    letter-spacing: 0;
  }

  .footer-inner {
    display: flex;
    flex-direction: row;
    flex-wrap: wrap;
    gap: 10px;
    align-items: center;
    justify-content: stretch;
    width: 100%;
    max-width: 100%;
  }

  .footer-items {
    display: flex;
    flex: 1 1 auto;
    flex-direction: row;
    flex-wrap: wrap;
    gap: 10px;
    align-items: center;
    justify-content: flex-start;
    min-width: 0;
    padding: 0;
    list-style: none;

    .footer-item a {
      color: #fff;
      text-decoration: none;
    }
  }

  @media (max-width: $tablet-max-width) {
    .header-wordmark {
      font-size: 2rem;
      text-align: center;
    }

    .footer-inner {
      flex-direction: column;
      justify-content: center;
      padding-bottom: 1em;
    }
    .footer-items {
      flex-wrap: wrap;
      justify-content: center;
    }

    .footer-powered-by {
      text-align: center;
    }
  }
</style>
