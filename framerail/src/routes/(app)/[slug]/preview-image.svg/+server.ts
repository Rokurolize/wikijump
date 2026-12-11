import { renderRichPreviewSvg } from "$lib/rich-preview-image"
import type { RequestHandler } from "./$types"

export const GET: RequestHandler = ({ params, url }) => {
  const slug = params.slug ?? "start"
  const title = url.searchParams.get("title") ?? slug
  const siteName = url.searchParams.get("site") ?? "Wikijump"
  const author = url.searchParams.get("author")
  const ratingParam = url.searchParams.get("rating")
  const rating =
    ratingParam !== null && /^-?\d+$/.test(ratingParam) ? Number(ratingParam) : null
  const tags = (url.searchParams.get("tags") ?? "")
    .split(",")
    .map((t) => t.trim())
    .filter(Boolean)

  const svg = renderRichPreviewSvg({
    siteName,
    pageTitle: title,
    slug,
    author,
    rating,
    tags,
    themeOverride: {
      backgroundColor: url.searchParams.get("bg") ?? undefined,
      accentColor: url.searchParams.get("accent") ?? undefined,
      badgeLabel: url.searchParams.get("badge") ?? undefined
    }
  })

  return new Response(svg, {
    headers: {
      "Content-Type": "image/svg+xml; charset=utf-8",
      "Cache-Control": "public, max-age=300"
    }
  })
}
