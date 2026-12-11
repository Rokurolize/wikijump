import { authGetSession } from "$lib/server/auth/get-session"
import {
  customDomainCreate,
  customDomainList,
  customDomainRemove
} from "$lib/server/deepwell/domain"
import {
  failForActionError,
  PageActionContextMismatchError,
  requireActionSession
} from "$lib/server/load/action-error"
import { fail, superValidate } from "sveltekit-superforms"
import { valibot } from "sveltekit-superforms/adapters"

import type { RequestEvent } from "@sveltejs/kit"

import { domainSchema } from "./schemas"
import { loadTrustedAdminSiteId, submittedInteger, submittedText } from "./shared"

export async function domainCreateAction({ request, cookies }: RequestEvent) {
  const form = await superValidate(request, valibot(domainSchema))
  if (!form.valid) return fail(400, { form })

  if (form.data.domain.trim().length === 0) {
    return fail(400, { form, message: "A domain name is required." })
  }

  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      form,
      message: "user does not have permission to edit custom domains"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.data.siteId)
    requireActionSession(await authGetSession(sessionToken))
    await customDomainCreate(
      siteId,
      form.data.domain.trim().toLowerCase(),
      form.data.wwwRedirect,
      { sessionToken, siteId }
    )
    return { form, res: true }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export async function domainRemoveAction({ request, cookies }: RequestEvent) {
  const data = await request.formData()
  const form = {
    siteId: submittedInteger(data, "siteId"),
    domain: submittedText(data, "domain")
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to edit custom domains"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const context = { sessionToken, siteId }
    const domains = await customDomainList(siteId, context)
    if (!domains.some((entry) => entry.domain === form.domain)) {
      throw new PageActionContextMismatchError("Permission denied.")
    }
    await customDomainRemove(form.domain, context)
    return { ...form, res: true }
  } catch (error) {
    return failForActionError(error, form)
  }
}
