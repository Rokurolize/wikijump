<script lang="ts">
  import { fromAction } from "svelte/attachments"
  import { page } from "$app/state"
  import { buildGeneratedPageStylesHead } from "$lib/generated-page-styles"
  import { observeWikidotEmailObfuscation } from "$lib/wikidot/wikidot-email-obfuscation"
  import {
    buildWikidotLicenseHtml,
    isImportedWikidotView,
    shouldUseWikidotLicenseHtml
  } from "$lib/wikidot/wikidot-footer"
  import { installWikidotOdates } from "$lib/wikidot/wikidot-odates"
  import {
    buildWikidotPrintOptionsHtml,
    buildWikidotPrintSourceInfoHtml,
    wikidotPrintView
  } from "$lib/wikidot/wikidot-print-view"

  let { data } = $props()

  const pageTitle = $derived(data.page_revision?.title ?? "")
  const sourcePath = $derived(`/${page.params.path ?? ""}`)
  const sourceUrl = $derived(`${page.url.origin}${sourcePath}`)
  const wikidotLicenseHtml = $derived(
    buildWikidotLicenseHtml({
      licenseName: data.license_name,
      licenseUrl: data.license_url,
      licenseKind: data.license_kind,
      licenseHtml: data.license_html,
      locale: data.site?.locale,
      sourceSite: data.wikidot_snapshot?.source_site
    })
  )
  const useWikidotLicenseHtml = $derived(
    shouldUseWikidotLicenseHtml(isImportedWikidotView(data), data.license_kind)
  )
</script>

<svelte:head>
  <title>{data.site.name}: {pageTitle}</title>
  {@html buildGeneratedPageStylesHead(data.compiled_body_styles ?? [])}
</svelte:head>

<div
  id="container"
  {@attach fromAction(wikidotPrintView)}
  {@attach observeWikidotEmailObfuscation}
  {@attach installWikidotOdates}
>
  {@html buildWikidotPrintOptionsHtml()}
  {@html buildWikidotPrintSourceInfoHtml({
    siteName: data.site.name,
    siteUrl: page.url.origin,
    pageTitle,
    pageUrl: sourceUrl
  })}
  <div id="content-wrap">
    <div id="main-content">
      <div id="action-area-top"></div>
      <div id="page-title">{pageTitle}</div>
      <div id="page-content">
        {@html data.compiled_body_html}
      </div>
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
      <div id="action-area" style:display="none"></div>
    </div>
  </div>
  <hr />
  <div id="license-area" class="license-area">
    {#if useWikidotLicenseHtml}
      {@html wikidotLicenseHtml}
    {:else}
      {@html data.internationalization?.["footer-license-unless"] ?? ""}
    {/if}
  </div>
</div>

<style>
  :global(body.print-body) {
    margin: 0;
    color: #000;
    background: #fff;
  }

  #container {
    padding: 0.5rem;
    font-family: monospace;
  }

  :global(#print-options table) {
    border-collapse: collapse;
  }

  :global(#print-options td) {
    padding: 0 0.5rem 0 0;
    vertical-align: top;
  }

  :global(#print-options a) {
    color: #00e;
  }

  :global(#print-head) {
    margin-bottom: 0.75rem;
  }

  :global(#print-head[hidden]) {
    display: none !important;
  }

  @media print {
    :global(body.print-body #container #print-options),
    :global(body.print-body #container > hr) {
      display: none;
    }
  }
</style>
