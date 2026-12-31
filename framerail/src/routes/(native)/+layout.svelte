<script lang="ts">
  import uiSprite from "$assets/ui.svg?raw"

  // Inline SVG in HTML needs no xmlns declaration, and served Wikijump
  // documents must not carry one (tests/wikidot-document-context).
  const uiSpriteMarkup = uiSprite.replace(' xmlns="http://www.w3.org/2000/svg"', "")

  import ChromeLocaleSwitcher from "$lib/ChromeLocaleSwitcher.svelte"
  import SigmaEsque from "$lib/sigma-esque/sigma-esque.svelte"
  import ErrorPopup from "$lib/popup/error.svelte"
  import WikijumpLogo from "$lib/brand/WikijumpLogo.svelte"
  import { WIKIJUMP_BRAND, resolveNativeFavicon } from "$lib/brand/tokens"
  import { toasts } from "$lib/component/scripts/toasts.svelte"

  import { page } from "$app/state"
  import { onMount, setContext } from "svelte"
  import { pageLayoutState, errorPopupState } from "$lib/layout/stores.svelte"
  import { Layout } from "$lib/types"
  import { resolveNativeFooterLinks } from "$lib/platform-footer-links"
  import {
    PAGE_LAYOUT_CONTEXT_KEY,
    type PageLayoutContext
  } from "$lib/layout/page-layout-context"
  import { resolveCanonicalViewData } from "$lib/view-data-decision.js"
  import {
    IOS_ICON_DECLARATIONS,
    IOS_ICON_ROUTE_PREFIX,
    faviconDeclaration,
    hasIosIcons,
    iconSiteForHead,
    windowsTileDeclaration
  } from "$lib/site-icons"
  import { siteHeadFallbacks, unsupersededHeadFallbacks } from "$lib/head-metadata"
  import { installJavascriptAnchorGuard } from "$lib/wikidot/wikidot-javascript-anchors.js"
  import { installWikidotOdates } from "$lib/wikidot/wikidot-odates"
  import { installWikidotMathCopy } from "$lib/wikidot/wikidot-math-copy"

  let { children } = $props()

  function closeErrorPopup() {
    errorPopupState.current = {
      state: false,
      message: null,
      data: null
    }
  }

  const viewData = $derived(resolveCanonicalViewData(page.error, page.data))
  const nativeFooterLinks = $derived(
    resolveNativeFooterLinks(viewData?.native_footer_destinations)
  )
  const documentTitle = $derived(viewData?.site?.name ?? "")
  const iconSite = $derived(iconSiteForHead(viewData?.site ?? null, false))
  const siteFavicon = $derived(faviconDeclaration(iconSite))
  const nativeFavicon = $derived(resolveNativeFavicon(siteFavicon))
  const siteHasIosIcons = $derived(hasIosIcons(iconSite))
  const siteWindowsTile = $derived(windowsTileDeclaration(iconSite))
  const headMetaFallbacks = $derived(
    unsupersededHeadFallbacks(
      siteHeadFallbacks(viewData?.site ?? null),
      viewData?.meta_tags ?? []
    )
  )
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

  const pageLayoutContext = $state<PageLayoutContext>({
    current: Layout.WIKIJUMP
  })

  setContext(PAGE_LAYOUT_CONTEXT_KEY, pageLayoutContext)

  onMount(() => {
    let disposed = false
    let stop: (() => void) | undefined
    const uninstallJavascriptAnchorGuard = installJavascriptAnchorGuard(document)
    // Odate spans occur in rendered wikitext on every site, not only in
    // imported Wikidot layouts; the rewrite to the span's declared format in
    // the viewer's timezone has to run everywhere. Native application pages
    // may also render user-generated wikitext (private messages, for
    // example).
    const uninstallOdates = installWikidotOdates(document)
    const uninstallMathCopy = installWikidotMathCopy(document)
    let uninstallMath: (() => void) | undefined
    let mathMarkerObserver: MutationObserver | undefined
    const loadMath = () => {
      mathMarkerObserver?.disconnect()
      mathMarkerObserver = undefined
      void import("$lib/wikidot/wikidot-math").then((module) => {
        if (!disposed) uninstallMath = module.installWikidotMath(document)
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
    // ListPages pagination is content-driven. Load it only when rendered
    // module content on a native surface actually carries a ListPages box.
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
    void import("$lib/user-info-tooltip").then((module) => {
      if (!disposed) uninstallUserInfoTooltips = module.installUserInfoTooltips(document)
    })
    void import("$lib/link-preview").then((module) => {
      if (!disposed) uninstallLinkPreviews = module.installLinkPreviews(document)
    })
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
        if (document.querySelector(".code[data-wj-language], wj-code.wj-code")) {
          loadCodeHighlighting()
        }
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
      uninstallJavascriptAnchorGuard()
      uninstallOdates()
      uninstallMathCopy()
      mathMarkerObserver?.disconnect()
      uninstallMath?.()
      uninstallListPagesPagination?.()
    }
  })

  $effect.pre(() => {
    pageLayoutContext.current = Layout.WIKIJUMP
    pageLayoutState.current = Layout.WIKIJUMP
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
  <meta name="theme-color" content={WIKIJUMP_BRAND.colors.primary} />
  {#if siteFavicon}
    <link href={siteFavicon.href} rel="shortcut icon" />
    <link href={siteFavicon.href} rel="icon" type={siteFavicon.type} />
  {:else}
    <link href={nativeFavicon.href} rel="icon" type={nativeFavicon.type} />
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
</svelte:head>

<div hidden aria-hidden="true">{@html uiSpriteMarkup}</div>

<SigmaEsque {userColorScheme} {userFontPreference}>
  {#snippet header()}
    <h1 class="header-wordmark">
      <WikijumpLogo size={42} showWordmark={true} />
    </h1>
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

    @media (max-width: 480px) {
      .header-wordmark {
        font-size: 1.5rem;
      }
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
