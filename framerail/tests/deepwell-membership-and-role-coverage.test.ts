import assert from "node:assert/strict"
import { after, afterEach, describe, test } from "node:test"

import type { JSONRPCParams } from "json-rpc-2.0"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

type RequestFn = (
  method: string,
  params: JSONRPCParams | undefined,
  context: unknown
) => Promise<unknown>

const hooks = registerNodeTestModuleHooks()
const { client } = (await import("../src/lib/server/deepwell/index.ts")) as unknown as {
  client: { request: RequestFn }
}
const membership = await import("../src/lib/server/deepwell/membership.ts")
const role = await import("../src/lib/server/deepwell/role.ts")

const originalClientRequest = client.request
const context = { sessionToken: "membership-role-session", siteId: 17, page: "home" }

describe("Deepwell membership and role client adapters", () => {
  afterEach(() => {
    client.request = originalClientRequest
  })

  after(() => {
    hooks.deregister()
  })

  const assertRequest = async <T>(
    invoke: () => Promise<T>,
    method: string,
    params: JSONRPCParams,
    expectedContext: unknown,
    response: T
  ) => {
    const calls: {
      method: string
      params: JSONRPCParams | undefined
      context: unknown
    }[] = []
    client.request = async (calledMethod, calledParams, calledContext) => {
      calls.push({ method: calledMethod, params: calledParams, context: calledContext })
      return response as unknown
    }

    assert.strictEqual(await invoke(), response)
    assert.deepEqual(calls, [{ method, params, context: expectedContext }])
  }

  test("wikidot members list module forwards parameters with default and explicit contexts", async () => {
    const response = { status: "ok", body: "<div>members</div>" }
    const parameters = { limit: "20", page: "1" }

    await assertRequest(
      () => membership.wikidotMembersListModule(17, parameters),
      "wikidot_members_list_module",
      { site_id: 17, parameters },
      {},
      response
    )

    await assertRequest(
      () => membership.wikidotMembersListModule(23, parameters, context),
      "wikidot_members_list_module",
      { site_id: 23, parameters },
      context,
      response
    )
  })

  test("membership join, password, and application submissions forward every field", async () => {
    await assertRequest(
      () =>
        membership.membershipJoin(10, 11, 2, "join-fingerprint", "192.0.2.1", context),
      "membership_join",
      {
        page_id: 10,
        last_revision_id: 11,
        action_index: 2,
        action_fingerprint: "join-fingerprint",
        ip_address: "192.0.2.1"
      },
      context,
      "joined"
    )

    await assertRequest(
      () =>
        membership.membershipPasswordSubmit(
          12,
          13,
          4,
          "password-fingerprint",
          "hunter2",
          "192.0.2.2",
          context
        ),
      "membership_password_submit",
      {
        page_id: 12,
        last_revision_id: 13,
        action_index: 4,
        action_fingerprint: "password-fingerprint",
        password: "hunter2",
        ip_address: "192.0.2.2"
      },
      context,
      "wrong_password"
    )

    await assertRequest(
      () =>
        membership.membershipApplicationSubmit(
          14,
          15,
          6,
          "application-fingerprint",
          "Please let me join",
          context
        ),
      "membership_application_submit",
      {
        page_id: 14,
        last_revision_id: 15,
        action_index: 6,
        action_fingerprint: "application-fingerprint",
        comment: "Please let me join"
      },
      context,
      "already_applied"
    )
  })

  test("membership email invitation accept forwards hash and address", async () => {
    const response = {
      status: "accepted" as const,
      site_name: "Sandbox",
      site_slug: "sandbox"
    }

    await assertRequest(
      () =>
        membership.membershipEmailInvitationAccept(
          16,
          17,
          8,
          "invitation-fingerprint",
          "invite-hash",
          "192.0.2.3",
          context
        ),
      "membership_email_invitation_accept",
      {
        page_id: 16,
        last_revision_id: 17,
        action_index: 8,
        action_fingerprint: "invitation-fingerprint",
        hash: "invite-hash",
        ip_address: "192.0.2.3"
      },
      context,
      response
    )
  })

  test("member list applies default and explicit user and search filters", async () => {
    const response = { members: [], total: 0, offset: 0, limit: 20 }

    await assertRequest(
      () => membership.memberList(17, 0, 20, context),
      "member_list",
      { site_id: 17, user_id: null, search: null, offset: 0, limit: 20 },
      context,
      response
    )

    await assertRequest(
      () => membership.memberList(17, 40, 10, context, 42, "alice"),
      "member_list",
      { site_id: 17, user_id: 42, search: "alice", offset: 40, limit: 10 },
      context,
      response
    )
  })

  test("member removal and ban adapters forward reasons and metadata", async () => {
    await assertRequest(
      () =>
        membership.memberRemove(
          {
            siteId: 17,
            userId: 42,
            removedBy: 7,
            reason: "Inactive",
            ipAddress: "192.0.2.4"
          },
          context
        ),
      "member_remove",
      {
        site_id: 17,
        user_id: 42,
        removed_by: 7,
        reason: "Inactive",
        ip_address: "192.0.2.4"
      },
      context,
      true
    )

    await assertRequest(
      () =>
        membership.memberRemoveAndBan(
          {
            siteId: 17,
            userId: 43,
            createdBy: 7,
            publicReason: "Disruptive",
            privateReason: "Internal note",
            ipAddress: "192.0.2.5"
          },
          context
        ),
      "site_ban_create",
      {
        site_id: 17,
        user_id: 43,
        metadata: {
          banned_until: null,
          public_reason: "Disruptive",
          private_reason: "Internal note"
        },
        created_by: 7,
        ip_address: "192.0.2.5"
      },
      context,
      true
    )
  })

  test("membership application list includes status only when provided", async () => {
    const response = [
      {
        user_id: 42,
        user_name: "alice",
        status: "pending" as const,
        comment: "Hello",
        reply: "Reviewed"
      }
    ]

    await assertRequest(
      () => membership.membershipApplicationList(17, context),
      "membership_application_list",
      { site_id: 17 },
      context,
      response
    )

    await assertRequest(
      () => membership.membershipApplicationList(17, context, "pending"),
      "membership_application_list",
      { site_id: 17, status: "pending" },
      context,
      response
    )
  })

  test("membership application withdraw, mine, and review forward payloads", async () => {
    await assertRequest(
      () => membership.membershipApplicationWithdraw(17, "192.0.2.6", context),
      "membership_application_withdraw",
      { site_id: 17, ip_address: "192.0.2.6" },
      context,
      true
    )

    await assertRequest(
      () => membership.membershipApplicationGetMine(17, context),
      "membership_application_get_mine",
      { site_id: 17 },
      context,
      null
    )

    await assertRequest(
      () =>
        membership.membershipApplicationReview(
          17,
          42,
          "accept",
          "Welcome",
          "192.0.2.7",
          context
        ),
      "membership_application_review",
      {
        site_id: 17,
        user_id: 42,
        decision: "accept",
        reply: "Welcome",
        ip_address: "192.0.2.7"
      },
      context,
      "accepted"
    )
  })

  test("membership age ban list and reevaluation forward site and address", async () => {
    const listResponse = [
      {
        user_id: 42,
        user_name: "alice",
        banned_until: null,
        public_reason: "Underage"
      }
    ]
    const reevaluateResponse = {
      site_id: 17,
      minimum_age: null,
      lifted_user_ids: [42],
      updated_bans: [],
      unchanged_user_ids: [],
      missing_birthday_user_ids: []
    }

    await assertRequest(
      () => membership.membershipAgeBansList(17, context),
      "membership_age_bans_list",
      { site_id: 17 },
      context,
      listResponse
    )

    await assertRequest(
      () => membership.membershipAgeBansReevaluate(17, "192.0.2.8", context),
      "membership_age_bans_reevaluate",
      { site_id: 17, ip_address: "192.0.2.8" },
      context,
      reevaluateResponse
    )
  })

  test("membership email invitation create, cancel, and list forward payloads", async () => {
    await assertRequest(
      () =>
        membership.membershipEmailInvitationCreate(
          17,
          "invitee@example.com",
          "Invitee",
          "Join us",
          context
        ),
      "membership_email_invitation_create",
      {
        site_id: 17,
        email: "invitee@example.com",
        recipient_name: "Invitee",
        message: "Join us",
        to_contacts: false
      },
      context,
      { invitation_id: 9, hash: "invite-hash" }
    )

    await assertRequest(
      () => membership.membershipEmailInvitationCancel(17, 9, context),
      "membership_email_invitation_cancel",
      { site_id: 17, invitation_id: 9 },
      context,
      true
    )

    const listResponse = [
      {
        invitation_id: 9,
        site_id: 17,
        email: "invitee@example.com",
        recipient_name: "Invitee",
        sender_user_name: "admin",
        created_at: "2026-01-01T00:00:00.000Z"
      }
    ]

    await assertRequest(
      () => membership.membershipEmailInvitationList(17, context),
      "membership_email_invitation_list",
      { site_id: 17 },
      context,
      listResponse
    )
  })

  test("member staff and promotion adapters normalize optional user and query fields", async () => {
    await assertRequest(
      () =>
        membership.memberSetStaff(
          { siteId: 17, userId: 42, isStaff: true, ipAddress: "192.0.2.9" },
          context
        ),
      "member_set_staff",
      { site_id: 17, user_id: 42, is_staff: true, ip_address: "192.0.2.9" },
      context,
      true
    )

    const promoteResponse = {
      user_id: 42,
      user_name: "alice",
      role_id: 5,
      role_name: "moderator",
      already_held: false
    }

    await assertRequest(
      () =>
        membership.memberPromote(
          { siteId: 17, roleName: "moderator", ipAddress: "192.0.2.10" },
          context
        ),
      "member_promote",
      {
        site_id: 17,
        user_id: null,
        member_query: null,
        role_name: "moderator",
        ip_address: "192.0.2.10"
      },
      context,
      promoteResponse
    )

    await assertRequest(
      () =>
        membership.memberPromote(
          {
            siteId: 17,
            userId: 42,
            memberQuery: "alice",
            roleName: "moderator",
            ipAddress: "192.0.2.11"
          },
          context
        ),
      "member_promote",
      {
        site_id: 17,
        user_id: 42,
        member_query: "alice",
        role_name: "moderator",
        ip_address: "192.0.2.11"
      },
      context,
      promoteResponse
    )
  })

  test("role listing and permission decoration support default and explicit contexts", async () => {
    const roleResponse = {
      role_id: 5,
      site_id: 17,
      name: "moderator",
      description: "Moderators",
      from_wikidot: false,
      is_virtual: false,
      parent_role_id: null,
      revision: 1,
      created_at: "2026-01-01T00:00:00.000Z",
      updated_at: null,
      deleted_at: null
    }
    const permissionsResponse = [
      {
        permission: { resource_type: "site", resource_category: null, action: "edit" },
        active: true,
        addable: true,
        removable: false
      }
    ]

    await assertRequest(
      () => role.listSiteRoles(17),
      "list_site_roles",
      { site_id: 17 },
      {},
      [roleResponse]
    )

    await assertRequest(
      () => role.listSiteRoles(23, context),
      "list_site_roles",
      { site_id: 23 },
      context,
      [roleResponse]
    )

    await assertRequest(
      () => role.getDecoratedRolePermissions(17, 5),
      "get_decorated_role_permissions",
      { site_id: 17, role_reference: 5, human_readable_categories: false },
      {},
      permissionsResponse
    )

    await assertRequest(
      () => role.getDecoratedRolePermissions(23, 6, context),
      "get_decorated_role_permissions",
      { site_id: 23, role_reference: 6, human_readable_categories: false },
      context,
      permissionsResponse
    )
  })

  test("role create, delete, and info update forward revision and actor payloads", async () => {
    const roleResponse = {
      role_id: 5,
      site_id: 17,
      name: "moderator",
      description: "Moderators",
      from_wikidot: false,
      is_virtual: false,
      parent_role_id: 1,
      revision: 2,
      created_at: "2026-01-01T00:00:00.000Z",
      updated_at: "2026-01-02T00:00:00.000Z",
      deleted_at: null
    }
    const createInput = {
      siteId: 17,
      name: "moderator",
      description: "Moderators",
      parentRoleId: 1,
      creatingUserId: 7,
      ipAddress: "192.0.2.12"
    }
    const createParams = {
      site_id: 17,
      name: "moderator",
      description: "Moderators",
      parent_role_id: 1,
      creating_user_id: 7,
      ip_address: "192.0.2.12"
    }

    await assertRequest(
      () => role.roleCreate(createInput),
      "role_create",
      createParams,
      {},
      roleResponse
    )

    await assertRequest(
      () => role.roleCreate(createInput, context),
      "role_create",
      createParams,
      context,
      roleResponse
    )

    const deleteInput = {
      siteId: 17,
      roleId: 5,
      deletingUserId: 7,
      reparentChildren: true,
      ipAddress: "192.0.2.13"
    }
    const deleteParams = {
      site_id: 17,
      role_id: 5,
      deleting_user_id: 7,
      reparent_children: true,
      ip_address: "192.0.2.13"
    }

    await assertRequest(
      () => role.roleDelete(deleteInput),
      "role_delete",
      deleteParams,
      {},
      roleResponse
    )

    await assertRequest(
      () => role.roleDelete(deleteInput, context),
      "role_delete",
      deleteParams,
      context,
      roleResponse
    )

    const updateInput = {
      siteId: 17,
      roleId: 5,
      expectedRoleRevision: 2,
      name: "moderator",
      description: "Senior moderators",
      updatingUserId: 7,
      ipAddress: "192.0.2.14"
    }
    const updateParams = {
      site_id: 17,
      role_id: 5,
      expected_role_revision: 2,
      name: "moderator",
      description: "Senior moderators",
      updating_user_id: 7,
      ip_address: "192.0.2.14"
    }

    await assertRequest(
      () => role.roleUpdateInfo(updateInput),
      "role_update_info",
      updateParams,
      {},
      roleResponse
    )

    await assertRequest(
      () => role.roleUpdateInfo(updateInput, context),
      "role_update_info",
      updateParams,
      context,
      roleResponse
    )
  })

  test("role permissions update and user role grant/revoke forward every field", async () => {
    const permissions = [
      { resource_type: "page", resource_category: "*", action: "edit" }
    ]
    const updatePermissionsInput = {
      siteId: 17,
      roleId: 5,
      expectedRoleRevision: 3,
      permissions,
      cascadeRemovals: true,
      updatingUserId: 7,
      ipAddress: "192.0.2.15"
    }
    const updatePermissionsParams = {
      site_id: 17,
      role_reference: 5,
      expected_role_revision: 3,
      new_permissions: permissions,
      cascade_removals: true,
      updating_user_id: 7,
      ip_address: "192.0.2.15"
    }

    await assertRequest(
      () => role.roleUpdatePermissions(updatePermissionsInput),
      "role_update_permissions",
      updatePermissionsParams,
      {},
      undefined
    )

    await assertRequest(
      () => role.roleUpdatePermissions(updatePermissionsInput, context),
      "role_update_permissions",
      updatePermissionsParams,
      context,
      undefined
    )

    const grantInput = {
      siteId: 17,
      userId: 42,
      roleId: 5,
      assigningUserId: 7,
      ipAddress: "192.0.2.16"
    }
    const grantParams = {
      site_id: 17,
      user_id: 42,
      role_id: 5,
      assigning_user_id: 7,
      expires_at: null,
      ip_address: "192.0.2.16"
    }

    await assertRequest(
      () => role.userRoleGrant(grantInput),
      "user_role_grant",
      grantParams,
      {},
      true
    )

    await assertRequest(
      () => role.userRoleGrant(grantInput, context),
      "user_role_grant",
      grantParams,
      context,
      true
    )

    const revokeInput = {
      siteId: 17,
      userId: 42,
      roleId: 5,
      revokingUserId: 7,
      ipAddress: "192.0.2.17"
    }
    const revokeParams = {
      site_id: 17,
      user_id: 42,
      role_id: 5,
      revoking_user_id: 7,
      ip_address: "192.0.2.17"
    }

    await assertRequest(
      () => role.userRoleRevoke(revokeInput),
      "user_role_revoke",
      revokeParams,
      {},
      true
    )

    await assertRequest(
      () => role.userRoleRevoke(revokeInput, context),
      "user_role_revoke",
      revokeParams,
      context,
      true
    )
  })
})
