<script lang="ts">
  import {
    requestWikidotSiteToolsModule,
    requestWikidotSiteToolsReport,
    type WikidotSiteToolsReport
  } from "$lib/wikidot/wikidot-site-tools"

  let { initialReport = null }: { initialReport?: WikidotSiteToolsReport | null } =
    $props()

  let shell = $state("")
  let shellStatus = $state<"loading" | "ready" | "unavailable">("loading")
  let report = $state("")

  const REPORT_BY_BUTTON_ID: Record<string, WikidotSiteToolsReport> = {
    "st-wanted-pages-button": "wanted-pages",
    "st-orphaned-pages-button": "orphaned-pages",
    "st-draft-pages-button": "draft-pages"
  }

  async function load(moduleName: string, callbackIndex: number) {
    const result = await requestWikidotSiteToolsModule(fetch, moduleName, callbackIndex)
    if (moduleName === "sitetools/SiteToolsModule") {
      if (result.status !== "ok") {
        shellStatus = "unavailable"
        return
      }
      shell = result.body
      shellStatus = "ready"
      return
    }
    if (result.status === "ok") report = result.body
  }

  async function loadReport(reportKey: WikidotSiteToolsReport) {
    const result = await requestWikidotSiteToolsReport(fetch, reportKey)
    if (result.status === "ok") report = result.body
  }

  function selectReport(event: Event) {
    const id = (event.target as Element | null)?.closest("a")?.id
    const reportKey = id ? REPORT_BY_BUTTON_ID[id] : undefined
    if (reportKey) void loadReport(reportKey)
  }

  function selectReportFromKeyboard(event: KeyboardEvent) {
    if (event.key !== " ") return
    event.preventDefault()
    selectReport(event)
  }

  $effect(() => {
    const reportKey = initialReport
    void (async () => {
      await load("sitetools/SiteToolsModule", 1)
      if (reportKey) await loadReport(reportKey)
    })()
  })
</script>

<div
  onclick={selectReport}
  onkeydown={selectReportFromKeyboard}
  role="toolbar"
  tabindex="0"
>
  {#if shellStatus === "loading"}
    <p aria-live="polite">Loading…</p>
  {:else if shellStatus === "ready"}
    {@html shell}
  {/if}
</div>
<div aria-live="polite">{@html report}</div>
