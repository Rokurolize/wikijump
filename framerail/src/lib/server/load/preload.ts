import defaults from "$lib/defaults"

import {
  limitLocalePreferences,
  parseAcceptLangHeader,
  uniqueLocales
} from "$lib/locales"

import { PAGE_ROUTES_WITH_ARTICLE_PRELOAD } from "./article-route-registry.ts"
import { deleteSessionCookie } from "$lib/server/auth/session-cookie"
import { isInvalidSessionTokenError } from "$lib/server/deepwell/public-error"
import { preloadView } from "$lib/server/deepwell/views"
import { loadSiteInfo } from "$lib/server/load/site-info"
import {
  buildPublicPreloadData,
  type BuildPublicPreloadDataOptions
} from "$lib/server/load/preload-data"
import { sanitizeUserData } from "$lib/server/load/user"

import type { PreloadData, Viewer } from "$lib/server/deepwell/views"
import type { Cookies } from "@sveltejs/kit"

const ADMIN_PRELOAD_ROUTES = new Set(["/(native)/[x+2d]/admin", "/(app)/_admin"])

export function pageRouteProvidesPreload(routeId: string | null) {
  return PAGE_ROUTES_WITH_ARTICLE_PRELOAD.has(routeId ?? "")
}

export function routeRequiresAdminPreload(routeId: string | null) {
  return ADMIN_PRELOAD_ROUTES.has(routeId ?? "")
}

export function getPreloadRequestLocales(request: Request): string[] {
  return parseAcceptLangHeader(request)
}

export function getPreloadBackendLocales(locales: string[]): string[] {
  return limitLocalePreferences(
    [...locales, defaults.fallbackLocale],
    [defaults.fallbackLocale]
  )
}

export function finalizePreloadData(
  response: Viewer,
  locales: string[],
  options?: BuildPublicPreloadDataOptions
): PreloadData {
  const acceptLocales = uniqueLocales(locales)
  const userLocales = response.user_session?.user.locales
    ? limitLocalePreferences(response.user_session.user.locales)
    : []

  const requiredLocales = [response?.site?.locale, defaults.fallbackLocale].filter(
    (locale): locale is string => Boolean(locale)
  )
  const resolvedLocales = limitLocalePreferences(
    [...userLocales, ...requiredLocales, ...acceptLocales],
    requiredLocales
  )

  const userSession = response.user_session
    ? { user: sanitizeUserData(response.user_session.user, false) }
    : null

  return buildPublicPreloadData(response, userSession, resolvedLocales, options)
}

export async function loadPreload(
  request: Request,
  cookies: Cookies,
  options?: BuildPublicPreloadDataOptions
) {
  const { siteId } = loadSiteInfo(request.headers)
  const sessionToken = cookies.get("wikijump_token")
  const locales = getPreloadRequestLocales(request)

  const backendLocales = getPreloadBackendLocales(locales)
  let response: Viewer

  try {
    response = await preloadView(siteId, backendLocales, sessionToken)
  } catch (error) {
    if (!sessionToken || !isInvalidSessionTokenError(error)) throw error

    deleteSessionCookie(cookies, request.url)
    response = await preloadView(siteId, backendLocales, undefined)
  }

  return finalizePreloadData(response, locales, options)
}
