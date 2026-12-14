import {
  buildMirrorPaneUrl,
  parseParallelCompareParams
} from "$lib/translate-compare"

export async function load({ url }) {
  const params = parseParallelCompareParams(url.searchParams)
  return {
    params,
    sourceUrl: buildMirrorPaneUrl(url.origin, params.sourceSite, params.sourceSlug),
    targetUrl: buildMirrorPaneUrl(url.origin, params.targetSite, params.targetSlug)
  }
}
