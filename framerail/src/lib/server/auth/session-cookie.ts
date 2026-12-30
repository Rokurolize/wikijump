import { parseDeploymentEnvironment } from "$lib/server/deployment-environment"
import { platformDomains } from "$lib/server/platform-domains"

import type { Cookies } from "@sveltejs/kit"

const SESSION_COOKIE = "wikijump_token"

// Bookkeeping companion to the session cookie: it stores the expiry the
// browser's session cookie was last set to, so a request can tell whether
// its cookie is already in sync with the session's current expiry and skip
// re-writing both cookies. It carries no credential material.
const SESSION_EXPIRY_COOKIE = "wikijump_token_expiry"

const baseSessionCookieOptions = () => ({
  path: "/",
  httpOnly: true,
  secure: true,
  sameSite: "lax" as const
})

export function sessionCookieDomain(
  requestUrl: string,
  deploymentEnvironment = parseDeploymentEnvironment()
): string | undefined {
  let hostname: string
  try {
    hostname = new URL(requestUrl).hostname.toLowerCase()
  } catch {
    return undefined
  }

  const domain = platformDomains({ deploymentEnvironment }).main
  return hostname === domain || hostname.endsWith(`.${domain}`) ? domain : undefined
}

export function sessionCookieOptions(requestUrl: string) {
  const domain = sessionCookieDomain(requestUrl)
  return {
    ...baseSessionCookieOptions(),
    ...(domain ? { domain } : {})
  }
}

export function setSessionCookie(
  cookies: Cookies,
  sessionToken: string,
  expiresAt: string,
  requestUrl: string
) {
  const options = {
    ...sessionCookieOptions(requestUrl),
    expires: new Date(expiresAt)
  }
  cookies.set(SESSION_COOKIE, sessionToken, options)
  cookies.set(SESSION_EXPIRY_COOKIE, expiresAt, options)
}

export function refreshedSessionCookieExpiry(
  expiresAt: string,
  now = Date.now()
): string | undefined {
  return Date.parse(expiresAt) > now ? expiresAt : undefined
}

export function refreshSessionCookie(
  cookies: Cookies,
  sessionToken: string,
  expiresAt: string,
  requestUrl: string
) {
  const refreshedExpiry = refreshedSessionCookieExpiry(expiresAt)
  if (!refreshedExpiry) return
  // The expiry companion says the browser already holds a cookie expiring
  // at the session's current expiry: writing the same Set-Cookie pair
  // again would only add header churn and let racing responses overwrite
  // each other's expiry. A missing or stale companion (a cookie written
  // before this tracking existed, a lost refresh response, an expiry the
  // sliding session has since extended) falls through and re-syncs both
  // cookies.
  if (cookies.get(SESSION_EXPIRY_COOKIE) === refreshedExpiry) return
  setSessionCookie(cookies, sessionToken, refreshedExpiry, requestUrl)
}

export function deleteSessionCookie(cookies: Cookies, requestUrl: string) {
  const sharedDomain = sessionCookieDomain(requestUrl)
  if (sharedDomain) {
    cookies.delete(SESSION_COOKIE, {
      ...baseSessionCookieOptions(),
      domain: sharedDomain
    })
    cookies.delete(SESSION_EXPIRY_COOKIE, {
      ...baseSessionCookieOptions(),
      domain: sharedDomain
    })
  }

  cookies.delete(SESSION_COOKIE, {
    path: "/",
    httpOnly: true,
    secure: true,
    sameSite: "lax"
  })
  cookies.delete(SESSION_EXPIRY_COOKIE, {
    path: "/",
    httpOnly: true,
    secure: true,
    sameSite: "lax"
  })
}
