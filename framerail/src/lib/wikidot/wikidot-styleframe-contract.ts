export const localizeWikidotThemeUrl = (
  themeUrl: string,
  origin: string | null | undefined
): string => {
  if (!origin) return themeUrl
  let parsed: URL
  let localOrigin: URL
  try {
    parsed = new URL(themeUrl.startsWith("//") ? `https:${themeUrl}` : themeUrl)
    localOrigin = new URL(origin)
  } catch {
    return themeUrl
  }

  const isBranchHost =
    /^(?:[a-z0-9]+(?:-[a-z0-9]+)*\.(?:wikidot\.com|wdfiles\.com)|scpfoundation\.net)$/u.test(
      parsed.hostname
    )
  const isHttp = (protocol: string) => protocol === "https:" || protocol === "http:"
  if (
    !isBranchHost ||
    !parsed.pathname.startsWith("/local--") ||
    parsed.username !== "" ||
    parsed.password !== "" ||
    !isHttp(parsed.protocol) ||
    localOrigin.protocol !== "https:"
  ) {
    return themeUrl
  }

  const match =
    /^([a-z0-9]+(?:-[a-z0-9]+)*)\.wikijump\.(com|dev|(?:[a-z0-9]+(?:-[a-z0-9]+)*\.)*localhost)$/u.exec(
      localOrigin.hostname
    )
  const slug = match?.[1]
  const suffix = match?.[2]
  if (slug === undefined || suffix === undefined) return themeUrl
  parsed.protocol = "https:"
  parsed.hostname = `${slug}.wjfiles.${suffix}`
  parsed.port = localOrigin.port
  return parsed.toString()
}
