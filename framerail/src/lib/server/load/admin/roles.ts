import { authGetSession } from "$lib/server/auth/get-session"
import {
  roleCreate,
  roleDelete,
  roleUpdateInfo,
  roleUpdatePermissions,
  type RolePermission
} from "$lib/server/deepwell/role"
import {
  failForActionError,
  PageActionContextMismatchError,
  requireActionSession
} from "$lib/server/load/action-error"
import { fail, superValidate } from "sveltekit-superforms"
import { valibot } from "sveltekit-superforms/adapters"

import type { RequestEvent } from "@sveltejs/kit"

import { roleSchema } from "./schemas"
import {
  loadTrustedAdminSiteId,
  parseRolePermissions,
  requireSiteRole,
  submittedInteger,
  submittedRevision,
  submittedText
} from "./shared"

export async function roleCreateAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const form = await superValidate(request, valibot(roleSchema))
  if (!form.valid) return fail(400, { form })
  if (form.data.name.trim().length === 0 || form.data.parentRoleId <= 0) {
    return fail(400, { form, message: "A name and parent role are required." })
  }

  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      form,
      message: "user does not have permission to manage roles"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.data.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const context = { sessionToken, siteId }
    await requireSiteRole(siteId, form.data.parentRoleId, context)
    const res = await roleCreate(
      {
        siteId,
        name: form.data.name.trim(),
        description: form.data.description.trim(),
        parentRoleId: form.data.parentRoleId,
        creatingUserId: session.user_id,
        ipAddress: getClientAddress()
      },
      context
    )
    return { form, res }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export async function roleDeleteAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    siteId: submittedInteger(data, "siteId"),
    roleId: submittedInteger(data, "roleId"),
    reparentChildren: data.get("reparentChildren") === "true"
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to manage roles"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const context = { sessionToken, siteId }
    const role = await requireSiteRole(siteId, form.roleId, context)
    if (role.is_virtual) {
      throw new PageActionContextMismatchError("Permission denied.")
    }
    const res = await roleDelete(
      {
        siteId,
        roleId: form.roleId,
        deletingUserId: session.user_id,
        reparentChildren: form.reparentChildren,
        ipAddress: getClientAddress()
      },
      context
    )
    return { ...form, res }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function roleUpdateInfoAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    siteId: submittedInteger(data, "siteId"),
    roleId: submittedInteger(data, "roleId"),
    expectedRoleRevision: submittedRevision(data, "expectedRoleRevision"),
    name: submittedText(data, "name"),
    description: submittedText(data, "description")
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to manage roles"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const context = { sessionToken, siteId }
    const role = await requireSiteRole(siteId, form.roleId, context)
    if (role.is_virtual) {
      throw new PageActionContextMismatchError("Permission denied.")
    }
    if (
      form.expectedRoleRevision < 0 ||
      form.name.length === 0 ||
      form.name.length > 100 ||
      form.description.length > 500
    ) {
      return fail(400, { ...form, message: "Invalid role details." })
    }
    const res = await roleUpdateInfo(
      {
        siteId,
        roleId: form.roleId,
        expectedRoleRevision: form.expectedRoleRevision,
        name: form.name,
        description: form.description,
        updatingUserId: session.user_id,
        ipAddress: getClientAddress()
      },
      context
    )
    return { ...form, res }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function rolePermissionsUpdateAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const cascadeRaw = data.get("cascadeRemovals")
  const form = {
    siteId: submittedInteger(data, "siteId"),
    roleId: submittedInteger(data, "roleId"),
    expectedRoleRevision: submittedRevision(data, "expectedRoleRevision"),
    permissions: data.get("permissions"),
    cascadeRemovals:
      cascadeRaw === null ? true : cascadeRaw === "true" || cascadeRaw === "on"
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, { message: "user does not have permission to manage roles" })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const context = { sessionToken, siteId }
    await requireSiteRole(siteId, form.roleId, context)
    if (form.expectedRoleRevision < 0) {
      return fail(400, {
        siteId,
        roleId: form.roleId,
        message: "Missing role revision."
      })
    }
    let permissions: RolePermission[]
    try {
      permissions = parseRolePermissions(form.permissions)
    } catch {
      return fail(400, { siteId, roleId: form.roleId, message: "Invalid permissions." })
    }
    await roleUpdatePermissions(
      {
        siteId,
        roleId: form.roleId,
        expectedRoleRevision: form.expectedRoleRevision,
        permissions,
        cascadeRemovals: form.cascadeRemovals,
        updatingUserId: session.user_id,
        ipAddress: getClientAddress()
      },
      context
    )
    return { siteId, roleId: form.roleId, res: true }
  } catch (error) {
    return failForActionError(error, { siteId: form.siteId, roleId: form.roleId })
  }
}
