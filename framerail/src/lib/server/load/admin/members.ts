import { validateMemberRemoveAndBanInput } from "$lib/admin/member-management"
import { authGetSession } from "$lib/server/auth/get-session"
import { siteMembershipUpdate } from "$lib/server/deepwell/admin"
import {
  memberList,
  memberPromote,
  memberRemove,
  memberRemoveAndBan,
  membershipApplicationReview
} from "$lib/server/deepwell/membership"
import { listSiteRoles, userRoleGrant, userRoleRevoke } from "$lib/server/deepwell/role"
import {
  failForActionError,
  PageActionContextMismatchError,
  requireActionSession
} from "$lib/server/load/action-error"
import { fail, superValidate } from "sveltekit-superforms"
import { valibot } from "sveltekit-superforms/adapters"

import type { RequestEvent } from "@sveltejs/kit"

import { membershipReviewSchema, membershipSchema } from "./schemas"
import {
  loadTrustedAdminSiteId,
  submittedInteger,
  submittedIntegerList,
  submittedText,
  submittedUserId
} from "./shared"

export async function memberRolesAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    memberManagement: true,
    siteId: submittedInteger(data, "siteId"),
    userId: submittedUserId(data),
    roleIds: submittedIntegerList(data, "roleIds")
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to manage members"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const context = { sessionToken, siteId }
    if (form.userId === 0) {
      return fail(400, { ...form, message: "Invalid member." })
    }
    const [roles, roster] = await Promise.all([
      listSiteRoles(siteId, context),
      memberList(siteId, 0, 1, context, form.userId)
    ])
    const member = roster.members.find((entry) => entry.user_id === form.userId)
    if (!member) {
      return fail(400, { ...form, message: "Membership not found." })
    }
    const assignableRoles = roles.filter((role) => !role.is_virtual)
    const assignableRoleIds = new Set(assignableRoles.map((role) => role.role_id))
    if (form.roleIds.some((roleId) => !assignableRoleIds.has(roleId))) {
      throw new PageActionContextMismatchError("Permission denied.")
    }

    const desiredRoleIds = new Set(form.roleIds)
    const currentRoleIds = new Set(member.roles.map((role) => role.role_id))
    for (const role of assignableRoles) {
      const desired = desiredRoleIds.has(role.role_id)
      const current = currentRoleIds.has(role.role_id)
      if (desired && !current) {
        await userRoleGrant(
          {
            siteId,
            userId: form.userId,
            roleId: role.role_id,
            assigningUserId: session.user_id,
            ipAddress: getClientAddress()
          },
          context
        )
      } else if (!desired && current) {
        await userRoleRevoke(
          {
            siteId,
            userId: form.userId,
            roleId: role.role_id,
            revokingUserId: session.user_id,
            ipAddress: getClientAddress()
          },
          context
        )
      }
    }
    return { ...form, res: true }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function memberRemoveAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    memberManagement: true,
    siteId: submittedInteger(data, "siteId"),
    userId: submittedUserId(data),
    reason: submittedText(data, "reason")
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to manage members"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    if (form.userId === 0 || form.reason.length === 0 || form.reason.length > 200) {
      return fail(400, { ...form, message: "Invalid member removal details." })
    }
    const res = await memberRemove(
      {
        siteId,
        userId: form.userId,
        removedBy: session.user_id,
        reason: form.reason,
        ipAddress: getClientAddress()
      },
      { sessionToken, siteId }
    )
    return { ...form, res }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function memberRemoveAndBanAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const form = {
    memberManagement: true,
    siteId: submittedInteger(data, "siteId"),
    userId: submittedUserId(data),
    publicReason: submittedText(data, "publicReason"),
    privateReason: submittedText(data, "privateReason")
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to ban members"
    })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const validationError = validateMemberRemoveAndBanInput({
      userId: form.userId,
      publicReason: form.publicReason,
      privateReason: form.privateReason
    })
    if (validationError !== null) {
      return fail(400, { ...form, message: validationError })
    }
    const res = await memberRemoveAndBan(
      {
        siteId,
        userId: form.userId,
        createdBy: session.user_id,
        publicReason: form.publicReason.trim(),
        privateReason: form.privateReason.trim(),
        ipAddress: getClientAddress()
      },
      { sessionToken, siteId }
    )
    return { ...form, res }
  } catch (error) {
    return failForActionError(error, form)
  }
}

export async function membershipAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const form = await superValidate(request, valibot(membershipSchema))
  if (!form.valid) return fail(400, { form })
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      form,
      message: "user does not have permission to edit membership"
    })
  }
  try {
    const siteId = loadTrustedAdminSiteId(request, form.data.siteId)
    const session = requireActionSession(await authGetSession(sessionToken))
    const res = await siteMembershipUpdate(
      siteId,
      form.data.expectedSettingsRevision,
      session.user_id,
      getClientAddress(),
      form.data.applicationEnabled,
      form.data.passwordEnabled,
      form.data.password.trim() === "" ? null : form.data.password,
      { sessionToken, siteId }
    )
    return { form, res }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export async function memberPromoteAction({
  request,
  getClientAddress,
  cookies
}: RequestEvent) {
  const data = await request.formData()
  const userIdRaw = submittedUserId(data)
  const memberQuery = String(data.get("memberQuery") ?? "").trim()
  const roleName = String(data.get("roleName") ?? "").trim()
  const form = {
    memberManagement: true,
    siteId: submittedInteger(data, "siteId"),
    userId: userIdRaw,
    memberQuery,
    roleName
  }
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      ...form,
      message: "user does not have permission to manage members"
    })
  }
  if (userIdRaw === 0 && memberQuery.length === 0) {
    return fail(400, {
      ...form,
      message: "Enter a member username, slug, or user ID to promote."
    })
  }
  if (roleName.length === 0) {
    return fail(400, { ...form, message: "Select a role to grant." })
  }

  try {
    const siteId = loadTrustedAdminSiteId(request, form.siteId)
    requireActionSession(await authGetSession(sessionToken))
    const result = await memberPromote(
      {
        siteId,
        userId: userIdRaw > 0 ? userIdRaw : undefined,
        memberQuery: memberQuery.length > 0 ? memberQuery : undefined,
        roleName,
        ipAddress: getClientAddress()
      },
      { sessionToken, siteId }
    )
    const targetLabel = result.user_name ?? `user #${result.user_id}`
    return {
      memberManagement: true,
      message: result.already_held
        ? `${targetLabel} already has the ${result.role_name} role.`
        : `Granted ${result.role_name} to ${targetLabel}.`
    }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export async function membershipReviewAction({
  request,
  cookies,
  getClientAddress
}: RequestEvent) {
  const form = await superValidate(request, valibot(membershipReviewSchema))
  if (!form.valid) return fail(400, { form })
  const sessionToken = cookies.get("wikijump_token")
  if (!sessionToken) {
    return fail(401, {
      form,
      message: "user does not have permission to review membership applications"
    })
  }
  try {
    const siteId = loadTrustedAdminSiteId(request, form.data.siteId)
    requireActionSession(await authGetSession(sessionToken))
    const res = await membershipApplicationReview(
      siteId,
      form.data.userId,
      form.data.decision,
      form.data.reply,
      getClientAddress(),
      { sessionToken, siteId }
    )
    return { form, res }
  } catch (error) {
    return failForActionError(error, { form })
  }
}
