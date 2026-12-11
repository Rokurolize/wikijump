import { authGetSession } from "$lib/server/auth/get-session"
import {
  siteAccessPolicyUpdate,
  siteAnalyticsUpdate,
  siteBlockCrossSiteIncludesUpdate,
  siteIconsUpdate,
  siteMailtoEnabledUpdate,
  sitePageTagsSettingsUpdate,
  siteToolbarsUpdate,
  siteUpdate
} from "$lib/server/deepwell/admin"
import { siteMetaTagDelete, siteMetaTagSet } from "$lib/server/deepwell/page"
import { failForActionError, requireActionSession } from "$lib/server/load/action-error"
import { fail, superValidate } from "sveltekit-superforms"
import { valibot } from "sveltekit-superforms/adapters"

import type { RequestEvent } from "@sveltejs/kit"

import {
  accessPolicySchema,
  adminSchema,
  analyticsSchema,
  layoutSchema,
  siteIconsSchema,
  toolbarSchema
} from "./schemas"
import {
  emptyToNull,
  filterActionContext,
  loadTrustedAdminSiteId,
  submittedInteger
} from "./shared"

export async function accessPolicyAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const form = await superValidate(request, valibot(accessPolicySchema))
  if (!form.valid) return fail(400, { form })

  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      form,
      message: "user does not have permission to edit access policy"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.data.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const res = await siteAccessPolicyUpdate(
      siteId,
      form.data.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      form.data.accessPolicy,
      { sessionToken, siteId }
    )
    return { form, res }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export async function pageTagsSettingsAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const rawHelpCopy = data.get("pageTagsHelpCopy")
  const trimmedHelpCopy =
    typeof rawHelpCopy === "string" && rawHelpCopy.trim().length > 0
      ? rawHelpCopy.trim()
      : null
  const form = {
    siteId: submittedInteger(data, "siteId"),
    expectedSettingsRevision: submittedInteger(data, "expectedSettingsRevision"),
    allowAdHocTags: data.get("allowAdHocTags") === "on",
    pageTagsHelpCopy: trimmedHelpCopy
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to edit this site's tag settings"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    if (form.expectedSettingsRevision < 0) {
      return fail(400, { ...form, message: "Invalid page tag settings." })
    }
    const res = await sitePageTagsSettingsUpdate(
      siteId,
      form.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      form.allowAdHocTags,
      form.pageTagsHelpCopy,
      { sessionToken, siteId }
    )
    return { ...form, res }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function crossSiteIncludesSettingsAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    siteId: submittedInteger(data, "siteId"),
    expectedSettingsRevision: submittedInteger(data, "expectedSettingsRevision"),
    blockCrossSiteIncludes: data.get("blockCrossSiteIncludes") === "on"
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to manage site settings"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    if (form.expectedSettingsRevision < 0) {
      return fail(400, { ...form, message: "Invalid cross-site include settings." })
    }
    const res = await siteBlockCrossSiteIncludesUpdate(
      siteId,
      form.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      form.blockCrossSiteIncludes,
      { sessionToken, siteId }
    )
    return { ...form, res }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function mailtoEnabledAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    siteId: submittedInteger(data, "siteId"),
    expectedSettingsRevision: submittedInteger(data, "expectedSettingsRevision"),
    mailtoEnabled: data.get("mailtoEnabled") === "on"
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to edit this site's settings"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    if (form.expectedSettingsRevision < 0) {
      return fail(400, { ...form, message: "Invalid email link settings." })
    }
    const res = await siteMailtoEnabledUpdate(
      siteId,
      form.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      form.mailtoEnabled,
      { sessionToken, siteId }
    )
    return { ...form, res }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function siteIconsAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const form = await superValidate(request, valibot(siteIconsSchema))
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
      message: "user does not have permission to edit this site's icons"
    })
  }

  try {
    const res = await siteIconsUpdate(
      siteId,
      form.data.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      {
        faviconSource: emptyToNull(form.data.faviconSource),
        iosIconSource: emptyToNull(form.data.iosIconSource),
        windowsTileSource: emptyToNull(form.data.windowsTileSource)
      },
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

export async function analyticsAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const form = await superValidate(request, valibot(analyticsSchema))
  if (!form.valid) return fail(400, { form })
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, { form, message: "user does not have permission to edit analytics" })
  }
  try {
    const siteId = loadTrustedAdminSiteId(request, form.data.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const res = await siteAnalyticsUpdate(
      siteId,
      form.data.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      form.data.enabled,
      form.data.profile,
      { sessionToken, siteId }
    )
    return { form, res }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export async function toolbarAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const form = await superValidate(request, valibot(toolbarSchema))
  if (!form.valid) return fail(400, { form })
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, { form, message: "user does not have permission to edit toolbars" })
  }
  try {
    const siteId = loadTrustedAdminSiteId(request, form.data.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const res = await siteToolbarsUpdate(
      siteId,
      form.data.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      form.data.top,
      form.data.bottom,
      form.data.promote,
      { sessionToken, siteId }
    )
    return { form, res }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export async function layoutAction({ request, getClientAddress, cookies }: RequestEvent) {
  const form = await superValidate(request, valibot(layoutSchema))
  if (!form.valid) return fail(400, { form })
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, { form, message: "user does not have permission to edit layout" })
  }
  try {
    const siteId = loadTrustedAdminSiteId(request, form.data.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const res = await siteUpdate(
      {
        siteId,
        expectedSettingsRevision: form.data.expectedSettingsRevision,
        userId: session.user_id,
        userIpAddr: getClientAddress(),
        name: undefined,
        slug: undefined,
        tagline: undefined,
        description: undefined,
        defaultPage: undefined,
        welcomePage: undefined,
        locale: undefined,
        layout: form.data.layout
      },
      { sessionToken, siteId }
    )
    return { form, res }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export async function adminAction({ request, getClientAddress, cookies }: RequestEvent) {
  const form = await superValidate(request, valibot(adminSchema))

  if (!form.valid) {
    return fail(400, { form })
  }

  const sessionToken = cookies.get("wikijump_token")
  const ipAddress = getClientAddress()

  try {
    if (form.data.action === "edit") {
      if (!sessionToken) {
        return fail(401, {
          form,
          message: "user does not have permission to edit this site"
        })
      }
      const session = requireActionSession(await authGetSession(sessionToken))

      const {
        name,
        slug,
        tagline,
        description,
        defaultPage,
        welcomePage,
        locale,
        siteId,
        expectedSettingsRevision
      } = form.data
      const trustedSiteId = loadTrustedAdminSiteId(request, siteId)

      const res = await siteUpdate(
        {
          siteId: trustedSiteId,
          expectedSettingsRevision,
          userId: session.user_id,
          userIpAddr: ipAddress,
          name,
          slug,
          tagline,
          description,
          defaultPage,
          welcomePage,
          locale,
          layout: undefined
        },
        { sessionToken, siteId: trustedSiteId }
      )

      return { form, res }
    }

    return { form, res: null }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export async function siteMetaTagSetAction({ request, cookies }: RequestEvent) {
  const context = filterActionContext(request, cookies)
  if (!context?.siteId) {
    return fail(401, { message: "admin session required" })
  }
  const formData = await request.formData()
  const name = String(formData.get("name") ?? "").trim()
  const content = String(formData.get("content") ?? "").trim()
  if (!name || !content) {
    return fail(400, { message: "meta tag name and content are required" })
  }
  try {
    await siteMetaTagSet(context.siteId, name, content, context)
    return { metaTagUpdated: true }
  } catch (err) {
    return failForActionError(err, { metaTagUpdated: false })
  }
}

export async function siteMetaTagDeleteAction({ request, cookies }: RequestEvent) {
  const context = filterActionContext(request, cookies)
  if (!context?.siteId) {
    return fail(401, { message: "admin session required" })
  }
  const formData = await request.formData()
  const name = String(formData.get("name") ?? "").trim()
  if (!name) {
    return fail(400, { message: "meta tag name is required" })
  }
  try {
    await siteMetaTagDelete(context.siteId, name, context)
    return { metaTagDeleted: true }
  } catch (err) {
    return failForActionError(err, { metaTagDeleted: false })
  }
}
