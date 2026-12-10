/*
 * services/membership/mod.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

mod service;
mod structs;

pub use self::service::{
    DEFAULT_MEMBERSHIP_APPLICATION_DECLINE_MESSAGE,
    MAX_MEMBERSHIP_APPLICATION_COMMENT_CHARS, MAX_MEMBERSHIP_APPLICATION_COOLDOWN_DAYS,
    MAX_MEMBERSHIP_APPLICATION_DECLINE_MESSAGE_CHARS,
    MAX_MEMBERSHIP_APPLICATION_INSTRUCTIONS_CHARS,
    MAX_MEMBERSHIP_APPLICATION_PASSCODE_CHARS, MAX_MEMBERSHIP_APPLICATION_REPLY_CHARS,
    MAX_MEMBERSHIP_MINIMUM_AGE, MIN_MEMBERSHIP_MINIMUM_AGE, MembershipService,
    normalize_promotion_role_name,
};
pub use self::structs::{
    AcceptMembershipEmailInvitation, AgeRequirementBanReevaluationResult,
    AgeRequirementBanUpdate, AgeRequirementBanView, ApplicationPreviousAttemptView,
    ApplicationPreviousUsernameView, ApplicationRevocationView, ApplicationSiteBanView,
    CreateMembershipEmailInvitation, GetMembershipHistory, GetMyMembershipApplication,
    JoinActorState, JoinMembership, JoinModuleState, ListMembershipApplications,
    ListSiteMembers, MembershipApplicationData, MembershipApplicationOutcome,
    MembershipApplicationReviewDecision, MembershipApplicationStatus,
    MembershipApplicationUserHistory, MembershipApplicationView, MembershipBrowserAction,
    MembershipEmailInvitationCreation, MembershipEmailInvitationListView,
    MembershipEmailInvitationOutcome, MembershipEmailInvitationView,
    MembershipHistoryEntry, MembershipHistoryView, MembershipJoinOutcome,
    MembershipPasswordOutcome, MembershipPolicy, PromoteSiteMember,
    PromoteSiteMemberOutput, ReviewMembershipApplication, SiteMemberListView,
    SiteMemberRoleView, SiteMemberView, SubmitMembershipApplication,
    SubmitMembershipPassword, WithdrawMembershipApplication,
};
