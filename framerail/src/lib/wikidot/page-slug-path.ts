export const encodeWikidotSlugPath = (slug: string): string =>
  encodeURIComponent(slug).replaceAll("%3A", ":")
