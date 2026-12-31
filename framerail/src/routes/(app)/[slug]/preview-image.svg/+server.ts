import { renderRichPreviewSvg } from "$lib/rich-preview-image"
import { previewImageCache, previewImageCacheKey } from "$lib/server/preview-image-cache"
import type { RequestHandler } from "./$types"

export const GET: RequestHandler = ({ params, url }) => {
  const slug = params.slug ?? "start"
  const title = url.searchParams.get("title") ?? slug
  const siteName = url.searchParams.get("site") ?? "Wikijump"
  const author = url.searchParams.get("author")
  const ratingParam = url.searchParams.get("rating")
  const rating =
    ratingParam !== null && /^-?\d+$/.test(ratingParam) ? Number(ratingParam) : null
  const tags: string[] = []
  const tagsParam = url.searchParams.get("tags")
  if (tagsParam !== null) {
    for (const value of tagsParam.split(",")) {
      const tag = value.trim()
      if (tag.length > 0) tags.push(tag)
    }
  }

  const backgroundColor = url.searchParams.get("bg")
  const accentColor = url.searchParams.get("accent")
  const badgeLabel = url.searchParams.get("badge")
  const cacheKey = previewImageCacheKey({
    slug,
    title,
    siteName,
    author,
    rating,
    tags,
    backgroundColor,
    accentColor,
    badgeLabel
  })
  let svg = previewImageCache.get(cacheKey)
  if (svg === null) {
    svg = renderRichPreviewSvg({
      siteName,
      pageTitle: title,
      slug,
      author,
      rating,
      tags,
      themeOverride: {
        backgroundColor: backgroundColor ?? undefined,
        accentColor: accentColor ?? undefined,
        badgeLabel: badgeLabel ?? undefined
      }
    })
    previewImageCache.set(cacheKey, svg)
  }

  return new Response(svg, {
    headers: {
      "Content-Type": "image/svg+xml; charset=utf-8",
      "Cache-Control": "public, max-age=300"
    }
  })
}
