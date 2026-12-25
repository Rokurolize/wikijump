<script lang="ts">
  import { fromAction } from "svelte/attachments"
  import { onMount } from "svelte"
  import { installSidebarGestures } from "$lib/sidebar-gesture"
  import { wikidotCollapsibles } from "$lib/wikidot/wikidot-collapsibles"
  import { wikidotIframeAutoresize } from "$lib/wikidot/wikidot-iframe-autoresize"

  let {
    header,
    topBar,
    sideBar = undefined,
    content,
    footer,
    userColorScheme = "system",
    userFontPreference = "default"
  } = $props()

  let sidebarOpen = $state(false)
  const hasSideBar = $derived(Boolean(sideBar))

  function toggleSidebar() {
    sidebarOpen = !sidebarOpen
  }

  function closeSidebar() {
    sidebarOpen = false
  }

  onMount(() => {
    if (!hasSideBar) return
    return installSidebarGestures(document, {
      isOpen: () => sidebarOpen,
      onOpen: () => {
        sidebarOpen = true
      },
      onClose: () => {
        sidebarOpen = false
      }
    })
  })
</script>

<div
  class={[
    "sigma-esque-container",
    {
      "has-sidebar": hasSideBar,
      "sidebar-open": hasSideBar && sidebarOpen,
      "user-color-scheme-light": userColorScheme === "light",
      "user-color-scheme-dark": userColorScheme === "dark",
      "user-font-open-dyslexic": userFontPreference === "open-dyslexic"
    }
  ]}
  {@attach fromAction(wikidotCollapsibles)}
  {@attach fromAction(wikidotIframeAutoresize)}
>
  <header class="header">
    {@render header?.()}
  </header>

  <nav class="top-bar">
    {#if hasSideBar}
      <button
        class="wj-sidebar-toggle clickable"
        type="button"
        aria-controls="wj-sidebar"
        aria-expanded={sidebarOpen}
        aria-label={sidebarOpen ? "Close navigation sidebar" : "Open navigation sidebar"}
        onclick={toggleSidebar}
      >
        <span class="wj-hamburger" aria-hidden="true"></span>
      </button>
    {/if}
    {@render topBar?.()}
  </nav>

  <div class="wj-body-shell">
    {#if hasSideBar}
      <aside
        id="wj-sidebar"
        class={["wj-sidebar", { "is-open": sidebarOpen }]}
        aria-label="Site navigation"
      >
        <div class="wj-sidebar-header">
          <button
            class="wj-sidebar-close clickable"
            type="button"
            aria-label="Close navigation sidebar"
            onclick={closeSidebar}
          >
            ×
          </button>
        </div>
        <div class="wj-sidebar-content">
          {@render sideBar?.()}
        </div>
      </aside>
      {#if sidebarOpen}
        <button
          class="wj-sidebar-backdrop"
          type="button"
          aria-label="Close navigation sidebar"
          onclick={closeSidebar}
        ></button>
      {/if}
    {/if}

    <article class="page-content-container">
      {@render content?.()}
    </article>
  </div>

  <footer class="footer">
    {@render footer?.()}
  </footer>
</div>

<!-- Ignoring the styling as being a theme it will inevitably style other elements in the entire layout -->
<!-- svelte-ignore css_unused_selector -->
<style global lang="scss">
  @use "../css/main.scss";

  $tablet-max-width: 767px;

  :root {
    --wj-text: #111;
    --wj-background: #fff;
    --wj-border: #0006;
    --wj-mild-text: #f0f0f0;
    --wj-accent: #0066cc;
    --wj-error: #b42d0a;

    --size-body-font: 16px;
    --size-action-button-font: 14px;
    --size-svg: 24px;
    --size-border-radius: 0.5em;
  }

  body:has(.sigma-esque-container) {
    margin: 0;
  }

  .sigma-esque-container {
    font-family: var(--font-sans), sans-serif;
    font-size: var(--size-body-font);
    font-weight: normal;
    line-height: 1.5;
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

  .sigma-esque-container {
    display: flex;
    flex-direction: column;
    align-items: stretch;
    justify-content: stretch;
    min-height: 100vh;
    color: var(--wj-text);
    background-color: var(--wj-background);

    textarea,
    input[type="text"],
    input[type="date"],
    input[type="password"],
    select,
    fieldset {
      padding: 0.5em 1em;
      font-family: var(--font-sans), sans-serif;
      line-height: 1.5;
      color: var(--wj-text);
      background-color: var(--wj-background);
      border: 1px solid var(--wj-border);
      border-radius: var(--size-border-radius);

      &.error {
        outline: 1px solid var(--wj-error);
      }
    }

    input[type="radio"] {
      accent-color: var(--wj-accent);
    }

    .debug {
      font-family: var(--font-mono);
      line-height: normal;
    }

    .user-attribute.avatar img {
      max-width: 200px;
      max-height: 200px;
    }
  }

  .header {
    box-sizing: border-box;
    width: 100%;
    height: 10em;
    padding: 1em 2em;
    color: #fff;
    background: linear-gradient(180deg, var(--col-accent-2) 0%, var(--col-accent-1) 100%);
  }

  .sigma-esque-container > .top-bar {
    position: sticky;
    top: 0;
    z-index: 40;
    box-sizing: border-box;
    display: flex;
    flex-direction: row;
    gap: 0.75rem;
    align-items: center;
    justify-content: flex-start;
    width: 100%;
    min-height: 3em;
    padding: 0 2em;
    color: var(--col-dark-text-subtle);
    background-color: var(--col-dark-background);

    a {
      font-family: var(--font-display);
      font-weight: 700;
      color: var(--col-dark-text-subtle);
      text-decoration: none;
    }

    ul,
    ol {
      padding-left: unset;
      list-style-type: none;
    }
  }

  .wj-sidebar-toggle {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 2.25rem;
    height: 2.25rem;
    padding: 0;
    color: inherit;
    background: transparent;
    border: 1px solid currentcolor;
    border-radius: 0.35rem;
  }

  .wj-hamburger {
    position: relative;
    display: block;
    width: 1.1rem;
    height: 2px;
    background-color: currentcolor;
    box-shadow:
      0 -5px 0 currentcolor,
      0 5px 0 currentcolor;
  }

  .wj-body-shell {
    position: relative;
    display: flex;
    flex: 1;
    align-items: stretch;
    width: 100%;
  }

  .wj-sidebar {
    box-sizing: border-box;
    flex: 0 0 16rem;
    width: 16rem;
    padding: 1rem;
    overflow-y: auto;
    background-color: var(--wj-background);
    border-right: 1px solid var(--wj-border);
    transition:
      transform 0.2s ease,
      margin-left 0.2s ease;
  }

  .sigma-esque-container.has-sidebar:not(.sidebar-open) .wj-sidebar {
    display: none;
  }

  .wj-sidebar-header {
    display: flex;
    justify-content: flex-end;
    margin-bottom: 0.5rem;
  }

  .wj-sidebar-close {
    padding: 0.1rem 0.5rem;
    font-size: 1.25rem;
    line-height: 1;
    color: var(--wj-text);
    background: transparent;
    border: 1px solid var(--wj-border);
    border-radius: 0.25rem;
  }

  .wj-sidebar-backdrop {
    display: none;
  }

  .wj-user-tooltip,
  .wj-link-preview {
    position: absolute;
    z-index: 9500;
    box-sizing: border-box;
    max-width: min(20rem, calc(100vw - 1.5rem));
    padding: 0.75rem;
    font-family: var(--font-sans), sans-serif;
    font-size: 0.9rem;
    line-height: 1.4;
    color: var(--wj-text);
    background-color: var(--wj-background);
    border: 1px solid var(--wj-border);
    border-radius: var(--size-border-radius);
    box-shadow: 0 8px 24px #0003;
  }

  .wj-user-tooltip-header {
    display: flex;
    gap: 0.6rem;
    align-items: center;
    margin-bottom: 0.5rem;
  }

  .wj-user-tooltip-avatar {
    width: 32px;
    height: 32px;
    object-fit: cover;
    border-radius: 50%;
  }

  .wj-user-tooltip-identity {
    display: flex;
    flex-direction: column;
  }

  .wj-user-tooltip-slug {
    font-size: 0.85em;
    opacity: 0.75;
  }

  .wj-user-tooltip-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
  }

  .wj-user-tooltip-link {
    padding: 0.2rem 0.5rem;
    font-size: 0.85em;
    color: var(--wj-accent);
    text-decoration: none;
    border: 1px solid var(--wj-border);
    border-radius: 0.3rem;
  }

  .wj-link-preview-media {
    margin-bottom: 0.5rem;
    overflow: hidden;
    border-radius: 0.35rem;
  }

  .wj-link-preview-media img {
    display: block;
    width: 100%;
    max-height: 10rem;
    object-fit: cover;
  }

  .wj-link-preview-title {
    display: block;
    margin-bottom: 0.25rem;
    font-size: 1rem;
  }

  .wj-link-preview-excerpt {
    margin: 0;
    font-size: 0.88rem;
  }

  .page-content-container {
    flex: 1;
    width: 80vw;
    margin: 2em auto;

    .search-box input[type="text"] {
      box-sizing: border-box;
      max-width: 100%;
    }

    hr {
      color: var(--wj-mild-text);
    }
    a {
      color: var(--wj-accent);
    }

    .page-title {
      font-size: 2em;
      font-weight: 700;
    }
  }

  .footer {
    box-sizing: border-box;
    display: flex;
    flex-direction: row;
    align-items: center;
    justify-content: flex-start;
    width: 100%;
    min-height: 3em;
    padding: 0 2em;
    color: var(--col-dark-text-subtle);
    background-color: var(--col-dark-background);

    .footer-items .footer-item a {
      font-family: var(--font-display);
      font-weight: bold;
      color: var(--col-dark-text-subtle);
    }
  }

  .action-row,
  .revision-attribute.action,
  .file-attribute.action {
    .action-button {
      padding: 0.5em 1em;
      font-family: var(--font-display);
      font-size: var(--size-action-button-font);
      font-weight: 550;
      color: var(--wj-text);
      background-color: var(--wj-background);
      border: 1px solid var(--wj-border);
      border-radius: var(--size-border-radius);

      &.cast-vote,
      &.vote-rating {
        display: flex;
        flex-direction: row;
        align-items: center;
        justify-content: center;
        padding: 0;

        .vote-desc {
          display: inline-block;
          padding: 0.5em 1em;
          font-family: inherit;
          font-size: inherit;
          font-weight: inherit;
        }
        .vote-subbutton,
        .vote-rating-number {
          display: inline-block;
          flex: 1;
          padding: 0.5em 1em;
          font-family: inherit;
          font-size: inherit;
          font-weight: inherit;
          color: var(--wj-text);
          background-color: var(--wj-background);
          border: 0;
          border-radius: 0;
          &:first-child {
            border-radius: var(--size-border-radius) 0 0 var(--size-border-radius);
          }
          &:last-child {
            border-radius: 0 var(--size-border-radius) var(--size-border-radius) 0;
          }
        }
        .vote-rating-number {
          font-family: var(--font-mono), monospace;
        }
      }
    }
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

    .sigma-esque-container > .top-bar {
      padding: 0 1rem;
    }

    .wj-sidebar {
      position: fixed;
      top: 0;
      bottom: 0;
      left: 0;
      z-index: 60;
      display: block;
      width: min(18rem, 85vw);
      box-shadow: 4px 0 16px #0004;
      transform: translateX(-100%);
    }

    .sigma-esque-container.has-sidebar:not(.sidebar-open) .wj-sidebar {
      display: block;
      visibility: hidden;
      pointer-events: none;
      transform: translateX(-100%);
    }

    .sigma-esque-container.has-sidebar.sidebar-open .wj-sidebar {
      visibility: visible;
      pointer-events: auto;
      transform: translateX(0);
    }

    .wj-sidebar-backdrop {
      position: fixed;
      inset: 0;
      z-index: 50;
      display: block;
      padding: 0;
      background: #0006;
      border: 0;
    }

    .page-content-container {
      width: auto;
      padding: 0 1rem;
      margin: 1.25rem 0;
    }

    .action-row {
      flex-wrap: wrap;
      align-items: stretch;
      .action-button {
        flex: 1;
      }
    }
  }
</style>
