import { resolve } from "$app/paths"
import type { ResolvedPathname } from "$app/types"

export const resolveWikidotPageRoute = (pagePath: string): ResolvedPathname => {
  const [slug, ...extra] = pagePath.split("/")
  return resolve("/(app)/[slug]/[...extra]", { slug, extra: extra.join("/") })
}
