import { discussionUpdateValue } from "$lib/admin-forum.js"
import { licenseUpdateValue } from "$lib/admin/admin-license"
import { navigationUpdateValues } from "$lib/admin/admin-navigation"
import { authGetSession } from "$lib/server/auth/get-session"
import {
  categoryAutonumberUpdate,
  categoryDiscussionUpdate,
  categoryLicenseUpdate,
  categoryNavigationUpdate,
  categoryRatingUpdate,
  categoryTemplateUpdate,
  categoryThemeUpdate
} from "$lib/server/deepwell/admin"
import { failForActionError, requireActionSession } from "$lib/server/load/action-error"
import { fail, superValidate } from "sveltekit-superforms"
import { valibot } from "sveltekit-superforms/adapters"

import type { ThemeSetting } from "$lib/types"
import type { RequestEvent } from "@sveltejs/kit"

import {
  autonumberSchema,
  discussionSchema,
  licenseSchema,
  navigationSchema,
  ratingSchema,
  templateSchema,
  themeSchema
} from "./schemas"
import { loadTrustedAdminSiteId } from "./shared"

export async function discussionAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const form = await superValidate(request, valibot(discussionSchema))
  if (!form.valid) return fail(400, { form })

  let siteId: number
  try {
    siteId = loadTrustedAdminSiteId(request, form.data.siteId)
  } catch (error) {
    return failForActionError(error, { form })
  }

  const sessionToken = cookies.get("wikijump_token")
  const session = await authGetSession(sessionToken)
  if (!sessionToken || !session) {
    return fail(401, {
      form,
      message: "user does not have permission to edit this site's discussion settings"
    })
  }

  try {
    const res = await categoryDiscussionUpdate(
      siteId,
      form.data.categoryId,
      form.data.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      discussionUpdateValue(form.data),
      { sessionToken, siteId }
    )
    return { form, res }
  } catch (error) {
    const details = error as {
      message?: string
      code?: string
      data?: Record<string, unknown>
    }
    return fail(500, {
      form,
      message: details.message,
      code: details.code,
      data: details.data
    })
  }
}

export async function templateAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const form = await superValidate(request, valibot(templateSchema))
  if (!form.valid) return fail(400, { form })

  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      form,
      message: "user does not have permission to edit this site's page templates"
    })
  }

  const { siteId, categoryId, templatePageId } = form.data
  try {
    const trustedSiteId = loadTrustedAdminSiteId(request, siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const res = await categoryTemplateUpdate(
      {
        siteId: trustedSiteId,
        categoryId,
        expectedSettingsRevision: form.data.expectedSettingsRevision,
        userId: session.user_id,
        userIpAddr: getClientAddress(),
        templatePageId
      },
      { sessionToken, siteId: trustedSiteId }
    )
    return { form, res }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export async function licenseAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const form = await superValidate(request, valibot(licenseSchema))
  if (!form.valid) return fail(400, { form })

  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      form,
      message: "user does not have permission to edit this site's license"
    })
  }

  const { siteId, categoryId } = form.data
  const { license, licenseOther } = licenseUpdateValue(form.data)
  try {
    const trustedSiteId = loadTrustedAdminSiteId(request, siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const res = await categoryLicenseUpdate(
      {
        siteId: trustedSiteId,
        categoryId,
        expectedSettingsRevision: form.data.expectedSettingsRevision,
        userId: session.user_id,
        userIpAddr: getClientAddress(),
        license,
        licenseOther
      },
      { sessionToken, siteId: trustedSiteId }
    )
    return { form, res }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export async function ratingAction({ request, getClientAddress, cookies }: RequestEvent) {
  const form = await superValidate(request, valibot(ratingSchema))
  if (!form.valid) return fail(400, { form })

  let siteId: number
  try {
    siteId = loadTrustedAdminSiteId(request, form.data.siteId)
  } catch (error) {
    return failForActionError(error, { form })
  }

  const sessionToken = cookies.get("wikijump_token")
  const session = await authGetSession(sessionToken)
  if (!sessionToken || !session) {
    return fail(401, {
      form,
      message: "user does not have permission to edit this site's rating settings"
    })
  }

  const { categoryId, inherit, enabled, permission, visibility, ratingType } = form.data
  try {
    const res = await categoryRatingUpdate(
      siteId,
      categoryId,
      form.data.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      inherit ? null : enabled,
      inherit ? null : permission,
      inherit ? null : visibility,
      inherit ? null : ratingType,
      { sessionToken, siteId }
    )
    return { form, res }
  } catch (error) {
    const details = error as {
      message?: string
      code?: string
      data?: Record<string, unknown>
    }
    return fail(500, {
      form,
      message: details.message,
      code: details.code,
      data: details.data
    })
  }
}

export async function navigationAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const form = await superValidate(request, valibot(navigationSchema))
  if (!form.valid) return fail(400, { form })

  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      form,
      message: "user does not have permission to edit this site's navigation"
    })
  }

  const { siteId, categoryId } = form.data
  const { topBarPage, sideBarPage } = navigationUpdateValues(form.data)
  try {
    const trustedSiteId = loadTrustedAdminSiteId(request, siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const res = await categoryNavigationUpdate(
      {
        siteId: trustedSiteId,
        categoryId,
        expectedSettingsRevision: form.data.expectedSettingsRevision,
        userId: session.user_id,
        userIpAddr: getClientAddress(),
        topBarPage,
        sideBarPage
      },
      { sessionToken, siteId: trustedSiteId }
    )
    return { form, res }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export async function themeAction({ request, getClientAddress, cookies }: RequestEvent) {
  const form = await superValidate(request, valibot(themeSchema))
  if (!form.valid) return fail(400, { form })
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, { form, message: "user does not have permission to edit themes" })
  }
  const theme: ThemeSetting =
    form.data.themeType === "built_in"
      ? { type: "built_in", id: form.data.builtinId }
      : form.data.themeType === "external"
        ? { type: "external", url: form.data.externalUrl }
        : form.data.themeType === "custom"
          ? { type: "custom", css: form.data.customCss }
          : { type: "inherit" }
  try {
    const siteId = loadTrustedAdminSiteId(request, form.data.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const res = await categoryThemeUpdate(
      siteId,
      form.data.categoryId,
      form.data.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      theme,
      { sessionToken, siteId }
    )
    return { form, res }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export async function autonumberAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const form = await superValidate(request, valibot(autonumberSchema))
  if (!form.valid) return fail(400, { form })
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      form,
      message: "user does not have permission to edit autonumbering"
    })
  }
  try {
    const siteId = loadTrustedAdminSiteId(request, form.data.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const res = await categoryAutonumberUpdate(
      siteId,
      form.data.categoryId,
      form.data.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      form.data.enabled,
      { sessionToken, siteId }
    )
    return { form, res }
  } catch (error) {
    return failForActionError(error, { form })
  }
}
