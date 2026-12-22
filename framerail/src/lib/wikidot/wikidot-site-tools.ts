export type WikidotSiteToolsReport = "wanted-pages" | "orphaned-pages" | "draft-pages"

const SITE_TOOLS_REQUESTS = new Map([
  ["sitetools/SiteToolsModule", { callbackIndex: 1 }],
  ["sitetools/WantedPagesModule", { callbackIndex: 2 }],
  ["sitetools/OrphanedPagesModule", { callbackIndex: 3 }],
  ["list/ListDraftsModule", { callbackIndex: 4, location: "sitetools" }]
])

const REPORT_REQUESTS: Record<
  WikidotSiteToolsReport,
  { moduleName: string; callbackIndex: number }
> = {
  "wanted-pages": { moduleName: "sitetools/WantedPagesModule", callbackIndex: 2 },
  "orphaned-pages": {
    moduleName: "sitetools/OrphanedPagesModule",
    callbackIndex: 3
  },
  "draft-pages": { moduleName: "list/ListDraftsModule", callbackIndex: 4 }
}

export const requestWikidotSiteToolsModule = async (
  fetcher: typeof fetch,
  moduleName: string,
  callbackIndex: number
) => {
  const shape = SITE_TOOLS_REQUESTS.get(moduleName)
  if (shape?.callbackIndex !== callbackIndex) {
    throw new TypeError("Unsupported Site Tools module request")
  }

  const form = new URLSearchParams({
    moduleName,
    callbackIndex: String(callbackIndex)
  })
  if (shape.location) form.set("location", shape.location)
  const response = await fetcher("/ajax-module-connector.php", {
    method: "POST",
    credentials: "same-origin",
    headers: { "content-type": "application/x-www-form-urlencoded" },
    body: form.toString()
  })
  return response.json()
}

export const requestWikidotSiteToolsReport = (
  fetcher: typeof fetch,
  report: WikidotSiteToolsReport
) => {
  const shape = REPORT_REQUESTS[report]
  return requestWikidotSiteToolsModule(fetcher, shape.moduleName, shape.callbackIndex)
}
