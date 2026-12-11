export type AnalyticsProviderKind = "google_analytics" | "umami" | "rybbit"

export interface GoogleAnalyticsConfig {
  provider: "google_analytics"
  enabled: boolean
  measurementId: string
}

export interface UmamiAnalyticsConfig {
  provider: "umami"
  enabled: boolean
  scriptUrl: string
  websiteId: string
  domains?: string[]
  publicShareUrl?: string | null
  respectDoNotTrack?: boolean
}

export interface RybbitAnalyticsConfig {
  provider: "rybbit"
  enabled: boolean
  scriptUrl: string
  siteId: string
  publicShareUrl?: string | null
}

export type SiteAnalyticsConfig =
  | GoogleAnalyticsConfig
  | UmamiAnalyticsConfig
  | RybbitAnalyticsConfig

export interface AnalyticsScriptDescriptor {
  provider: AnalyticsProviderKind
  src: string
  async: boolean
  defer: boolean
  attributes: Record<string, string>
  publicDashboardUrl: string | null
  cookieless: boolean
}

const GA_MEASUREMENT_ID_RE = /^(?:G-[A-Z0-9]{4,20}|UA-\d{4,12}-\d{1,4})$/u
const UMAMI_WEBSITE_ID_RE =
  /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/iu
const RYBBIT_SITE_ID_RE = /^[A-Za-z0-9_-]{1,64}$/u

function parseSafeHttpsUrl(raw: string): string | null {
  const trimmed = raw.trim()
  if (!trimmed) return null
  try {
    const parsed = new URL(trimmed)
    if (parsed.protocol !== "https:") return null
    if (parsed.username || parsed.password) return null
    return parsed.toString()
  } catch {
    return null
  }
}

export function buildAnalyticsScriptDescriptor(
  config: SiteAnalyticsConfig
): AnalyticsScriptDescriptor | null {
  if (!config.enabled) return null

  if (config.provider === "google_analytics") {
    const id = config.measurementId.trim()
    if (!GA_MEASUREMENT_ID_RE.test(id)) return null
    return {
      provider: "google_analytics",
      src: `https://www.googletagmanager.com/gtag/js?id=${encodeURIComponent(id)}`,
      async: true,
      defer: false,
      attributes: {
        "data-analytics-provider": "google_analytics",
        "data-measurement-id": id
      },
      publicDashboardUrl: null,
      cookieless: false
    }
  }

  if (config.provider === "umami") {
    const src = parseSafeHttpsUrl(config.scriptUrl)
    const websiteId = config.websiteId.trim()
    if (!src || !UMAMI_WEBSITE_ID_RE.test(websiteId)) return null
    const attributes: Record<string, string> = {
      "data-analytics-provider": "umami",
      "data-website-id": websiteId
    }
    const domains = (config.domains ?? [])
      .map((domain) => domain.trim())
      .filter((domain) => domain.length > 0 && /^[A-Za-z0-9.-]+$/u.test(domain))
    if (domains.length > 0) {
      attributes["data-domains"] = domains.join(",")
    }
    if (config.respectDoNotTrack ?? true) {
      attributes["data-do-not-track"] = "true"
    }
    const publicDashboardUrl = config.publicShareUrl
      ? parseSafeHttpsUrl(config.publicShareUrl)
      : null
    return {
      provider: "umami",
      src,
      async: false,
      defer: true,
      attributes,
      publicDashboardUrl,
      cookieless: true
    }
  }

  const src = parseSafeHttpsUrl(config.scriptUrl)
  const siteId = config.siteId.trim()
  if (!src || !RYBBIT_SITE_ID_RE.test(siteId)) return null
  const publicDashboardUrl = config.publicShareUrl
    ? parseSafeHttpsUrl(config.publicShareUrl)
    : null
  return {
    provider: "rybbit",
    src,
    async: false,
    defer: true,
    attributes: {
      "data-analytics-provider": "rybbit",
      "data-site-id": siteId
    },
    publicDashboardUrl,
    cookieless: true
  }
}
