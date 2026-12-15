import { buildMirrorPaneUrl, parseParallelCompareParams } from "$lib/translate-compare"

export async function load({ url }) {
  const params = parseParallelCompareParams(url.searchParams)
  return {
    params,
    origin: url.origin,
    sourceUrl: buildMirrorPaneUrl(url.origin, params.sourceSite, params.sourceSlug, {
      offset: params.offset,
      fragment: params.fragment
    }),
    targetUrl: buildMirrorPaneUrl(url.origin, params.targetSite, params.targetSlug, {
      offset: params.offset,
      fragment: params.fragment
    }),
    sourcePaneUrl: buildMirrorPaneUrl(url.origin, params.sourceSite, params.sourceSlug, {
      offset: params.offset,
      comparePane: true,
      focus: params.focus,
      zoom: params.zoom
    }),
    targetPaneUrl: buildMirrorPaneUrl(url.origin, params.targetSite, params.targetSlug, {
      offset: params.offset,
      comparePane: true,
      focus: params.focus,
      zoom: params.zoom
    })
  }
}
