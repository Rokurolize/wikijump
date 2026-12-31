import { createHash } from "node:crypto"

import { auditedExternalAssetOrigins } from "./audited-external-asset-origins.ts"
import { WIKIDOT_STYLE_FRAME_SCRIPT } from "../wikidot/wikidot-styleframe.ts"
import { parseDeploymentEnvironment } from "./deployment-environment.ts"
import {
  LOCAL_MIRROR_FILE_ASSET_SITES,
  platformDomains,
  platformHttpsOrigin
} from "./platform-domains.ts"

const SECURITY_HEADERS = {
  "cross-origin-opener-policy": "same-origin",
  "cross-origin-embedder-policy": "credentialless",
  "permissions-policy": [
    "accelerometer=()",
    "autoplay=()",
    "camera=()",
    "display-capture=()",
    "encrypted-media=()",
    "fullscreen=(self)",
    "geolocation=()",
    "gyroscope=()",
    "magnetometer=()",
    "microphone=()",
    "midi=()",
    "payment=()",
    "publickey-credentials-get=(self)",
    "screen-wake-lock=()",
    "usb=()",
    "web-share=(self)",
    "xr-spatial-tracking=()"
  ].join(", "),
  "referrer-policy": "strict-origin-when-cross-origin",
  "x-content-type-options": "nosniff",
  "x-frame-options": "DENY"
}

const EMAIL_TOKEN_PATH_PREFIXES = ["/-/reset/", "/-/verify-email/", "/-/delete-account/"]
const EMAIL_TOKEN_REQUEST_PATHS = new Set([
  "/-/forgot",
  "/-/verify-email",
  "/-/delete-account"
])

const isEmailTokenPath = (pathname: string) =>
  EMAIL_TOKEN_REQUEST_PATHS.has(pathname) ||
  EMAIL_TOKEN_PATH_PREFIXES.some((prefix) => pathname.startsWith(prefix))

const HSTS_HEADER = "max-age=31536000; includeSubDomains"
const CURRENT_SITE_FILE_ORIGIN = "https://wikijump-current-site.invalid"
const CURRENT_SITE_MAIN_ORIGIN = "https://wikijump-current-site-main.invalid"
const WIKIDOT_INTERWIKI_STYLE_SOURCES = auditedExternalAssetOrigins("styles").join(" ")
const WIKIDOT_INTERWIKI_FONT_SOURCES = auditedExternalAssetOrigins("fonts").join(" ")
const WIKIDOT_INTERWIKI_FRAME_PATHNAME = "/-/wikidot-interwiki/interwikiFrame.html"
const TRANSLATE_COMPARE_PATHNAME = "/translate/compare"

const wikidotInterwikiFramePolicyFor = (
  deploymentEnvironment: "local" | "dev" | "prod"
) => {
  let mirrorSuffix = ""
  if (deploymentEnvironment === "local") {
    const domains = platformDomains({ deploymentEnvironment })
    const mirrorSources = LOCAL_MIRROR_FILE_ASSET_SITES.map((site) =>
      platformHttpsOrigin(`${site}.${domains.files}`, domains)
    )
    mirrorSuffix = ` ${mirrorSources.join(" ")}`
  }
  return `default-src 'none'; script-src 'unsafe-inline'; style-src 'self' 'unsafe-inline' ${CURRENT_SITE_FILE_ORIGIN} ${CURRENT_SITE_MAIN_ORIGIN}${mirrorSuffix} ${WIKIDOT_INTERWIKI_STYLE_SOURCES}; font-src 'self' data: ${CURRENT_SITE_FILE_ORIGIN} ${CURRENT_SITE_MAIN_ORIGIN}${mirrorSuffix} ${WIKIDOT_INTERWIKI_FONT_SOURCES}; img-src 'self' data: ${CURRENT_SITE_FILE_ORIGIN} ${CURRENT_SITE_MAIN_ORIGIN}${mirrorSuffix} https://*.wdfiles.com https://cdn.scpwiki.com https://d3g0gp89917ko0.cloudfront.net https://scp-jp.github.io; frame-ancestors 'self'`
}
const WIKIDOT_STYLEFRAME_PATHNAME = "/-/wikidot-interwiki/styleFrame.html"
// The style frame runs exactly one known script and nothing else.
const WIKIDOT_STYLEFRAME_SCRIPT_SOURCE = `'sha256-${createHash("sha256")
  .update(WIKIDOT_STYLE_FRAME_SCRIPT)
  .digest("base64")}'`
// WebKit evaluates the styleFrame document's style policy while its fixed
// script applies the sibling interwiki frame's inline CSS declarations.
// Keep that compatibility allowance local to inline styles in this otherwise
// isolated frame; default-src still blocks external styles and other assets.
const WIKIDOT_STYLEFRAME_POLICY = `default-src 'none'; script-src ${WIKIDOT_STYLEFRAME_SCRIPT_SOURCE}; style-src 'unsafe-inline'; frame-ancestors 'self'`

const shouldSetHsts = (
  deploymentEnvironment: "local" | "dev" | "prod" = parseDeploymentEnvironment(),
  enableHstsOverride?: boolean
) => {
  if (deploymentEnvironment === "local") {
    return false
  }
  if (enableHstsOverride !== undefined) {
    return enableHstsOverride
  }
  const envFlag =
    process.env.WIKIJUMP_ENABLE_HSTS?.trim().toLowerCase() ??
    process.env.ENABLE_HSTS?.trim().toLowerCase()
  if (envFlag === "false" || envFlag === "0" || envFlag === "no") {
    return false
  }
  if (envFlag === "true" || envFlag === "1" || envFlag === "yes") {
    return true
  }
  return true
}

const wikidotInterwikiFramePolicy = (
  pathname: string,
  deploymentEnvironment: "local" | "dev" | "prod" = parseDeploymentEnvironment()
) => {
  if (pathname === WIKIDOT_STYLEFRAME_PATHNAME) {
    return WIKIDOT_STYLEFRAME_POLICY
  }
  if (pathname === WIKIDOT_INTERWIKI_FRAME_PATHNAME) {
    return wikidotInterwikiFramePolicyFor(deploymentEnvironment)
  }
  return undefined
}

const trustedSiteSlug = (value: unknown) => {
  return typeof value === "string" && /^[a-z0-9]+(?:-[a-z0-9]+)*$/u.test(value)
    ? value
    : null
}

const materializeExactCspSources = (
  policy: string,
  replacements: Map<string, string>
) => {
  let replaced = false
  const directives = policy
    .split(";")
    .map((directive) => directive.trim())
    .filter(Boolean)
    .map((directive) => {
      const sources: string[] = []
      const seen = new Set<string>()
      for (const token of directive.split(/\s+/u)) {
        const replacement = replacements.get(token)
        if (replacement !== undefined) replaced = true
        for (const source of (replacement ?? token).split(/\s+/u)) {
          if (seen.has(source)) continue
          seen.add(source)
          sources.push(source)
        }
      }
      return sources.join(" ")
    })
  return replaced ? directives.join("; ") : null
}

export const materializeSiteCsp = (
  response: Response,
  siteSlug: string | null | undefined,
  deploymentEnvironment: "local" | "dev" | "prod" = parseDeploymentEnvironment(),
  requestOrigin: string | undefined = undefined
) => {
  const policy = response.headers.get("content-security-policy")
  const slug = trustedSiteSlug(siteSlug)
  if (!policy || !slug) return
  let port = ""
  if (deploymentEnvironment === "local" && requestOrigin) {
    try {
      const origin = new URL(requestOrigin)
      if (origin.protocol === "https:") port = origin.port
    } catch {
      port = ""
    }
  }
  const domains = platformDomains({ deploymentEnvironment })
  const { files, main } = domains
  const portSuffix = port ? `:${port}` : ""
  const exactOriginForms = (host: string) => {
    const forms = new Set<string>()
    forms.add(platformHttpsOrigin(host, domains))
    if (portSuffix) forms.add(`https://${host}${portSuffix}`)
    return [...forms]
  }
  const originForms = (host: string) => exactOriginForms(host).join(" ")
  // CSP3 host-source port wildcards keep alternate local HTTPS ports within
  // Node's response-header budget without admitting sibling subdomains.
  const mirrorForms = (host: string) => {
    const forms = exactOriginForms(host)
    return forms.length > 1 ? `https://${host}:*` : forms[0]
  }
  const replacements = new Map([
    [CURRENT_SITE_FILE_ORIGIN, originForms(`${slug}.${files}`)],
    [CURRENT_SITE_MAIN_ORIGIN, originForms(`${slug}.${main}`)]
  ])
  if (deploymentEnvironment === "local") {
    for (const mirrorSite of LOCAL_MIRROR_FILE_ASSET_SITES) {
      for (const host of [`${mirrorSite}.${files}`, `${mirrorSite}.${main}`]) {
        const forms = mirrorForms(host)
        replacements.set(`https://${host}`, forms)
        const configured = platformHttpsOrigin(host, domains)
        if (configured !== `https://${host}`) replacements.set(configured, forms)
      }
    }
  }
  const materialized = materializeExactCspSources(policy, replacements)
  if (materialized) response.headers.set("content-security-policy", materialized)
}

export const isLoopbackOrigin = (origin: string | undefined): boolean => {
  if (!origin) return false
  try {
    const { hostname } = new URL(origin)
    return hostname === "localhost" || hostname.endsWith(".localhost")
  } catch {
    return false
  }
}

const localCompareSiblingOriginSources = (
  deploymentEnvironment: "local" | "dev" | "prod",
  requestOrigin: string
): string => {
  const parsed = new URL(requestOrigin)
  if (parsed.hostname === "localhost") {
    return parsed.origin
  }
  const domains = platformDomains({ deploymentEnvironment })
  const forms = new Set<string>()
  forms.add(platformHttpsOrigin(`*.${domains.main}`, domains))
  const portSuffix = parsed.port ? `:${parsed.port}` : ""
  forms.add(`https://*.${domains.main}${portSuffix}`)
  return [...forms].join(" ")
}

const rewriteCspDirective = (
  policy: string,
  directiveName: string,
  transform: (tokens: string[]) => string[]
): string => {
  const directives = policy
    .split(";")
    .map((directive) => directive.trim())
    .filter(Boolean)
  const updated = directives.map((directive) => {
    const tokens = directive.split(/\s+/u)
    if (tokens[0] !== directiveName) return directive
    return [directiveName, ...transform(tokens.slice(1))].join(" ")
  })
  return updated.join("; ")
}

const applyLocalCompareSecurityHeaders = (
  response: Response,
  pathname: string,
  searchParams: URLSearchParams | undefined,
  deploymentEnvironment: "local" | "dev" | "prod",
  requestOrigin: string | undefined
) => {
  if (
    deploymentEnvironment !== "local" ||
    !requestOrigin ||
    !isLoopbackOrigin(requestOrigin)
  ) {
    return
  }
  const siblingSources = localCompareSiblingOriginSources(
    deploymentEnvironment,
    requestOrigin
  )
  const policy = response.headers.get("content-security-policy")
  if (pathname === TRANSLATE_COMPARE_PATHNAME && policy) {
    const nextPolicy = rewriteCspDirective(policy, "frame-src", (tokens) => [
      ...tokens,
      ...siblingSources.split(/\s+/u)
    ])
    response.headers.set("content-security-policy", nextPolicy)
  }
  if (pathname === TRANSLATE_COMPARE_PATHNAME) {
    response.headers.delete("cross-origin-embedder-policy")
  }
  if (
    pathname === WIKIDOT_STYLEFRAME_PATHNAME ||
    pathname === WIKIDOT_INTERWIKI_FRAME_PATHNAME
  ) {
    if (policy) {
      const nextPolicy = rewriteCspDirective(policy, "frame-ancestors", () => [
        "'self'",
        ...siblingSources.split(/\s+/u)
      ])
      response.headers.set("content-security-policy", nextPolicy)
    }
    response.headers.delete("x-frame-options")
    response.headers.set("cross-origin-resource-policy", "cross-origin")
  }
  if (searchParams?.get("_wj_compare_pane") === "1") {
    if (policy) {
      const nextPolicy = rewriteCspDirective(policy, "frame-ancestors", () => [
        "'self'",
        ...siblingSources.split(/\s+/u)
      ])
      response.headers.set("content-security-policy", nextPolicy)
    }
    response.headers.delete("x-frame-options")
    response.headers.set("cross-origin-resource-policy", "cross-origin")
  }
}

export const staticSecurityHeaderEntries = (
  deploymentEnvironment: "local" | "dev" | "prod" = parseDeploymentEnvironment()
) => {
  const headers = Object.entries(SECURITY_HEADERS)

  if (shouldSetHsts(deploymentEnvironment)) {
    headers.push(["strict-transport-security", HSTS_HEADER])
  }

  return headers
}

export const applyStaticSecurityHeaders = (
  response: Response,
  pathname: string,
  siteSlug: string | undefined = undefined,
  deploymentEnvironment: "local" | "dev" | "prod" = parseDeploymentEnvironment(),
  requestOrigin: string | undefined = undefined,
  searchParams: URLSearchParams | undefined = undefined
) => {
  for (const [header, value] of staticSecurityHeaderEntries(deploymentEnvironment)) {
    response.headers.set(header, value)
  }

  if (isEmailTokenPath(pathname)) {
    response.headers.set("cache-control", "no-store")
    response.headers.set("referrer-policy", "no-referrer")
  }

  const framePolicy = wikidotInterwikiFramePolicy(pathname, deploymentEnvironment)
  if (framePolicy) {
    response.headers.set("content-security-policy", framePolicy)
    response.headers.set("x-frame-options", "SAMEORIGIN")
  }
  materializeSiteCsp(response, siteSlug, deploymentEnvironment, requestOrigin)
  applyLocalCompareSecurityHeaders(
    response,
    pathname,
    searchParams,
    deploymentEnvironment,
    requestOrigin
  )
}

export const applyStaticSecurityHeadersToNodeResponse = (
  response: {
    setHeader(name: string, value: string): void
    removeHeader(name: string): void
  },
  pathname: string,
  deploymentEnvironment: "local" | "dev" | "prod" = parseDeploymentEnvironment()
) => {
  for (const [header, value] of staticSecurityHeaderEntries(deploymentEnvironment)) {
    response.setHeader(header, value)
  }

  if (isEmailTokenPath(pathname)) {
    response.setHeader("cache-control", "no-store")
    response.setHeader("referrer-policy", "no-referrer")
  }

  const framePolicy = wikidotInterwikiFramePolicy(pathname, deploymentEnvironment)
  if (framePolicy) {
    response.setHeader("content-security-policy", framePolicy)
    response.setHeader("x-frame-options", "SAMEORIGIN")
  }
}
