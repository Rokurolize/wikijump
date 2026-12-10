import { client } from "$lib/server/deepwell"

import type { RequestContext } from "$lib/server/request-context"

export type MembershipJoinOutcome = "joined" | "already_member"
export type MembershipPasswordOutcome = "joined" | "already_member" | "wrong_password"
export type MembershipApplicationOutcome =
  | "submitted"
  | "declined"
  | "underage_temp_banned"
  | "cooldown_active"
  | "already_applied"
  | "already_member"
  | "no_text"

export type MembershipEmailInvitationOutcome =
  | { status: "accepted"; site_name: string; site_slug: string }
  | { status: "already_member" }
  | { status: "unavailable" }
export type MembershipApplicationStatus =
  "pending" | "accepted" | "declined" | "withdrawn"

export interface MembershipEmailInvitationCreation {
  invitation_id: number
  hash: string
}

export interface MembershipEmailInvitationListView {
  invitation_id: number
  site_id: number
  email: string
  recipient_name: string
  sender_user_name: string
  created_at: string
}

export type SiteMemberAccepted =
  | { cause: "created_site" }
  | { cause: "self_joined" }
  | { cause: "password" }
  | { cause: "accepted"; user_id: number }
  | { cause: "invitation"; user_id: number }
  | { cause: "imported" }

export interface SiteMemberRoleView {
  role_id: number
  name: string
  assigned_at: string
  expires_at: string | null
}

export interface SiteMemberView {
  user_id: number
  user_name: string | null
  user_slug: string | null
  joined_at: string
  accepted: SiteMemberAccepted
  roles: SiteMemberRoleView[]
  is_staff?: boolean
}

export interface PromoteSiteMemberOutput {
  user_id: number
  user_name: string | null
  role_id: number
  role_name: string
  already_held: boolean
}

export interface SiteMemberListView {
  members: SiteMemberView[]
  total: number
  offset: number
  limit: number
}

export interface ApplicationPreviousAttemptView {
  relation_id: number
  status: MembershipApplicationStatus
  comment: string
  reply?: string
  submitted_at: string
}

export interface ApplicationRevocationView {
  relation_id: number
  revoked_at: string
  revoked_by_user_id: number | null
  reason?: string
}

export interface ApplicationSiteBanView {
  relation_id: number
  created_at: string
  lifted_at: string | null
  expiration: string | null
  public_reason: string
  private_reason: string
  is_active: boolean
}

export interface ApplicationPreviousUsernameView {
  previous_name: string
  changed_at: string
}

export interface MembershipApplicationUserHistory {
  previous_applications: ApplicationPreviousAttemptView[]
  previous_revocations: ApplicationRevocationView[]
  previous_site_bans: ApplicationSiteBanView[]
  previous_usernames: ApplicationPreviousUsernameView[]
}

export interface MembershipApplicationView {
  user_id: number
  user_name: string
  status: MembershipApplicationStatus
  comment: string
  reply?: string
  submitted_at?: string
  reviewed_at?: string
  reviewed_by?: number
  previously_banned?: boolean
  prior_ban_count?: number
  history?: MembershipApplicationUserHistory
}

export interface AgeRequirementBanView {
  user_id: number
  user_name: string
  banned_until: string | null
  public_reason: string
}

export interface AgeRequirementBanUpdate {
  user_id: number
  previous_banned_until: string | null
  new_banned_until: string
}

export interface AgeRequirementBanReevaluationResult {
  site_id: number
  minimum_age: number | null
  lifted_user_ids: number[]
  updated_bans: AgeRequirementBanUpdate[]
  unchanged_user_ids: number[]
  missing_birthday_user_ids: number[]
}

export interface WikidotMembersListModuleOutput {
  status: string
  body: string
}

export async function wikidotMembersListModule(
  siteId: number,
  parameters: Record<string, string>,
  context: RequestContext = {}
): Promise<WikidotMembersListModuleOutput> {
  return client.request(
    "wikidot_members_list_module",
    { site_id: siteId, parameters },
    context
  )
}

export async function membershipJoin(
  pageId: number,
  lastRevisionId: number,
  actionIndex: number,
  actionFingerprint: string,
  ipAddress: string,
  context: Exclude<RequestContext, void>
): Promise<MembershipJoinOutcome> {
  return await client.request(
    "membership_join",
    {
      page_id: pageId,
      last_revision_id: lastRevisionId,
      action_index: actionIndex,
      action_fingerprint: actionFingerprint,
      ip_address: ipAddress
    },
    context
  )
}

export async function membershipPasswordSubmit(
  pageId: number,
  lastRevisionId: number,
  actionIndex: number,
  actionFingerprint: string,
  password: string,
  ipAddress: string,
  context: Exclude<RequestContext, void>
): Promise<MembershipPasswordOutcome> {
  return client.request(
    "membership_password_submit",
    {
      page_id: pageId,
      last_revision_id: lastRevisionId,
      action_index: actionIndex,
      action_fingerprint: actionFingerprint,
      password,
      ip_address: ipAddress
    },
    context
  )
}

export async function membershipApplicationSubmit(
  pageId: number,
  lastRevisionId: number,
  actionIndex: number,
  actionFingerprint: string,
  comment: string,
  context: Exclude<RequestContext, void>
): Promise<MembershipApplicationOutcome> {
  return client.request(
    "membership_application_submit",
    {
      page_id: pageId,
      last_revision_id: lastRevisionId,
      action_index: actionIndex,
      action_fingerprint: actionFingerprint,
      comment
    },
    context
  )
}

export async function membershipEmailInvitationAccept(
  pageId: number,
  lastRevisionId: number,
  actionIndex: number,
  actionFingerprint: string,
  hash: string,
  ipAddress: string,
  context: Exclude<RequestContext, void>
): Promise<MembershipEmailInvitationOutcome> {
  return client.request(
    "membership_email_invitation_accept",
    {
      page_id: pageId,
      last_revision_id: lastRevisionId,
      action_index: actionIndex,
      action_fingerprint: actionFingerprint,
      hash,
      ip_address: ipAddress
    },
    context
  )
}

export async function memberList(
  siteId: number,
  offset: number,
  limit: number,
  context: Exclude<RequestContext, void>,
  userId: number | null = null,
  search: string | null = null
): Promise<SiteMemberListView> {
  return client.request(
    "member_list",
    { site_id: siteId, user_id: userId, search, offset, limit },
    context
  )
}

export async function memberRemove(
  input: {
    siteId: number
    userId: number
    removedBy: number
    reason: string
    ipAddress: string
  },
  context: Exclude<RequestContext, void>
): Promise<unknown> {
  return client.request(
    "member_remove",
    {
      site_id: input.siteId,
      user_id: input.userId,
      removed_by: input.removedBy,
      reason: input.reason,
      ip_address: input.ipAddress
    },
    context
  )
}

export async function memberRemoveAndBan(
  input: {
    siteId: number
    userId: number
    createdBy: number
    publicReason: string
    privateReason: string
    ipAddress: string
  },
  context: Exclude<RequestContext, void>
): Promise<unknown> {
  return client.request(
    "site_ban_create",
    {
      site_id: input.siteId,
      user_id: input.userId,
      metadata: {
        banned_until: null,
        public_reason: input.publicReason,
        private_reason: input.privateReason
      },
      created_by: input.createdBy,
      ip_address: input.ipAddress
    },
    context
  )
}

export async function membershipApplicationList(
  siteId: number,
  context: Exclude<RequestContext, void>,
  status?: MembershipApplicationStatus
): Promise<MembershipApplicationView[]> {
  return client.request(
    "membership_application_list",
    { site_id: siteId, ...(status ? { status } : {}) },
    context
  )
}

export async function membershipApplicationWithdraw(
  siteId: number,
  ipAddress: string,
  context: Exclude<RequestContext, void>
): Promise<boolean> {
  return client.request(
    "membership_application_withdraw",
    { site_id: siteId, ip_address: ipAddress },
    context
  )
}

export async function membershipApplicationGetMine(
  siteId: number,
  context: Exclude<RequestContext, void>
): Promise<MembershipApplicationView | null> {
  return client.request("membership_application_get_mine", { site_id: siteId }, context)
}

export async function membershipAgeBansList(
  siteId: number,
  context: Exclude<RequestContext, void>
): Promise<AgeRequirementBanView[]> {
  return client.request("membership_age_bans_list", { site_id: siteId }, context)
}

export async function membershipAgeBansReevaluate(
  siteId: number,
  ipAddress: string,
  context: Exclude<RequestContext, void>
): Promise<AgeRequirementBanReevaluationResult> {
  return client.request(
    "membership_age_bans_reevaluate",
    { site_id: siteId, ip_address: ipAddress },
    context
  )
}

export async function membershipEmailInvitationCreate(
  siteId: number,
  email: string,
  recipientName: string,
  message: string,
  context: Exclude<RequestContext, void>
): Promise<MembershipEmailInvitationCreation> {
  return client.request(
    "membership_email_invitation_create",
    {
      site_id: siteId,
      email,
      recipient_name: recipientName,
      message,
      to_contacts: false
    },
    context
  )
}

export async function membershipEmailInvitationCancel(
  siteId: number,
  invitationId: number,
  context: Exclude<RequestContext, void>
): Promise<boolean> {
  return client.request(
    "membership_email_invitation_cancel",
    { site_id: siteId, invitation_id: invitationId },
    context
  )
}

export async function membershipEmailInvitationList(
  siteId: number,
  context: Exclude<RequestContext, void>
): Promise<MembershipEmailInvitationListView[]> {
  return client.request("membership_email_invitation_list", { site_id: siteId }, context)
}

export async function membershipApplicationReview(
  siteId: number,
  userId: number,
  decision: "accept" | "decline",
  reply: string,
  ipAddress: string,
  context: Exclude<RequestContext, void>
): Promise<MembershipApplicationStatus> {
  return client.request(
    "membership_application_review",
    {
      site_id: siteId,
      user_id: userId,
      decision,
      reply,
      ip_address: ipAddress
    },
    context
  )
}

export async function memberSetStaff(
  input: {
    siteId: number
    userId: number
    isStaff: boolean
    ipAddress: string
  },
  context: Exclude<RequestContext, void>
): Promise<boolean> {
  return client.request(
    "member_set_staff",
    {
      site_id: input.siteId,
      user_id: input.userId,
      is_staff: input.isStaff,
      ip_address: input.ipAddress
    },
    context
  )
}

export async function memberPromote(
  input: {
    siteId: number
    userId?: number
    memberQuery?: string
    roleName: string
    ipAddress: string
  },
  context: Exclude<RequestContext, void>
): Promise<PromoteSiteMemberOutput> {
  return client.request(
    "member_promote",
    {
      site_id: input.siteId,
      user_id: input.userId ?? null,
      member_query: input.memberQuery ?? null,
      role_name: input.roleName,
      ip_address: input.ipAddress
    },
    context
  )
}
