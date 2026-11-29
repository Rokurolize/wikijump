export const savedPageRoute = (slug: string, redirectEffective: boolean): string =>
  `${slug}${redirectEffective ? "/noredirect/true" : ""}`

export const canceledPageRoute = (
  slug: string,
  options: { noRedirect?: boolean; noRender?: boolean }
): string =>
  `${slug}${options.noRender ? "/norender" : ""}${options.noRedirect ? "/noredirect/true" : ""}`
