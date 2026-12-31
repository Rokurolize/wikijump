<script lang="ts">
  import { fromAction } from "svelte/attachments"
  import { onMount } from "svelte"
  import { SwipeObserver } from "$lib/sidebar-gesture"
  import { wikidotCollapsibles } from "$lib/wikidot/wikidot-collapsibles"
  import { observeWikidotEmailObfuscation } from "$lib/wikidot/wikidot-email-obfuscation"
  import { wikidotFoldableLists } from "$lib/wikidot/wikidot-foldable-lists"
  import { wikidotFooterControls } from "$lib/wikidot/wikidot-footer"
  import { wikidotIframeAutoresize } from "$lib/wikidot/wikidot-iframe-autoresize"
  import { wikidotMenu } from "$lib/wikidot/wikidot-menus"

  import type { HTMLAnchorAttributes } from "svelte/elements"

  const pageTopAnchorAttributes: HTMLAnchorAttributes & { name: string } = {
    name: "page-top"
  }

  let {
    header,
    topBar,
    loginStatus,
    sideBar,
    content,
    footer,
    footerStyle = undefined,
    footerLocale = "en",
    footerAnonymous = false,
    license,
    bottomToolbar,
    showCloseMenu = true,
    userColorScheme = "system",
    userFontPreference = "default"
  } = $props()

  let sideBarEl = $state<HTMLDivElement | null>(null)

  onMount(() => {
    if (!sideBar) return
    const observer = new SwipeObserver({
      isOpen: () =>
        window.location.hash === "#side-bar" ||
        Boolean(sideBarEl?.classList.contains("wj-swipe-open")),
      onOpen: () => {
        sideBarEl?.classList.add("wj-swipe-open")
        if (window.location.hash !== "#side-bar") {
          window.location.hash = "#side-bar"
        }
      },
      onClose: () => {
        sideBarEl?.classList.remove("wj-swipe-open")
        if (window.location.hash === "#side-bar") {
          window.location.hash = "#"
        }
      }
    })
    return observer.observe(document)
  })
</script>

<div
  id="skrollr-body"
  class={{
    "user-color-scheme-light": userColorScheme === "light",
    "user-color-scheme-dark": userColorScheme === "dark",
    "user-font-open-dyslexic": userFontPreference === "open-dyslexic"
  }}
  data-sveltekit-reload
  {@attach fromAction(wikidotCollapsibles)}
  {@attach fromAction(wikidotIframeAutoresize)}
  {@attach observeWikidotEmailObfuscation}
>
  <a {...pageTopAnchorAttributes}></a>
  <div id="container-wrap-wrap">
    <div id="container-wrap">
      <div id="container">
        <div id="header">
          {@render header?.()}
          <div id="top-bar" {@attach fromAction(wikidotMenu, () => ({ list: true }))}>
            {@render topBar?.()}
          </div>
          {@render loginStatus?.()}
          <div id="header-extra-div-1"><span></span></div>
          <div id="header-extra-div-2"><span></span></div>
          <div id="header-extra-div-3"><span></span></div>
        </div>
        <div id="content-wrap">
          <div
            id="side-bar"
            bind:this={sideBarEl}
            {@attach fromAction(wikidotMenu, () => undefined)}
            {@attach fromAction(wikidotFoldableLists)}
          >
            {@render sideBar?.()}
            {#if showCloseMenu}
              <a class="close-menu" href="##">
                <br />
                <img
                  alt="black.png"
                  class="image"
                  src="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAAAXNSR0IArs4c6QAAAARnQU1BAACxjwv8YQUAAAAJcEhZcwAADsMAAA7DAcdvqGQAAAAMSURBVBhXY2BgYAAAAAQAAVzN/2kAAAAASUVORK5CYII="
                  style:z-index="-1"
                  style:opacity="0.3"
                />
                <br />
              </a>
            {/if}
          </div>
          <div id="main-content">
            <div id="action-area-top"></div>
            {@render content?.()}
          </div>
        </div>
        <div
          id="footer"
          style={footerStyle}
          {@attach fromAction(wikidotFooterControls, () => ({
            locale: footerLocale,
            anonymous: footerAnonymous
          }))}
        >
          {@render footer?.()}
        </div>
        <div id="license-area" class="license-area">
          {@render license?.()}
        </div>
        <div id="extrac-div-1"><span></span></div>
        <div id="extrac-div-2"><span></span></div>
        <div id="extrac-div-3"><span></span></div>
        {@render bottomToolbar?.()}
      </div>
      <div id="extra-div-1"><span></span></div>
      <div id="extra-div-2"><span></span></div>
      <div id="extra-div-3"><span></span></div>
      <div id="extra-div-4"><span></span></div>
      <div id="extra-div-5"><span></span></div>
      <div id="extra-div-6"><span></span></div>
    </div>
  </div>
</div>
<div id="dummy-ondomready-block" style:display="none"></div>

<!-- Ignoring the styling as being a theme it will inevitably style other elements in the entire layout -->
<!-- svelte-ignore css_unused_selector -->
<style global lang="scss">
  $tablet-max-width: 767px;

  :root {
    --wj-text: #111;
    --wj-background: #fff;
    --wj-border: #0006;
    --wj-mild-text: #f0f0f0;
    --wj-accent: #0066cc;
    --wj-error: #b42d0a;
    --col-accent-1: #19a9ff;
    --col-accent-2: #0068b5;
  }

  .clickable {
    cursor: pointer;
    user-select: none;

    &:disabled {
      cursor: auto;
    }
  }

  .hidden {
    display: none;
  }

  #page-content .math-equation {
    display: block;
  }

  #page-content .math-inline {
    display: inline;
  }

  #login-status:hover > #account-options,
  #login-status:focus-within > #account-options {
    display: block;
  }

  details.collapsible-block:not([open]) .collapsible-block-unfolded-link {
    display: none;
  }

  details.collapsible-block[open]
    > summary
    .collapsible-block-link:not(.collapsible-block-unfolded-link) {
    display: none;
  }

  @media (prefers-color-scheme: light) {
    :root {
      --wj-text: #111;
      --wj-background: #fff;
      --wj-border: #0006;
      --wj-mild-text: #f0f0f0;
      --wj-accent: #0066cc;
    }
  }

  @media (prefers-color-scheme: dark) {
    :root {
      --wj-text: #b6c2cf;
      --wj-background: #222;
      --wj-border: #b6c2cf;
      --wj-mild-text: #bbb;
      --wj-accent: #44aaff;
    }
  }

  @media (max-width: $tablet-max-width) {
    .header {
      height: initial;
    }
  }
</style>
