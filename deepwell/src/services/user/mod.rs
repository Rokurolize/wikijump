/*
 * services/user/mod.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 *
 * This program is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
 * GNU Affero General Public License for more details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with this program. If not, see <http://www.gnu.org/licenses/>.
 */

pub mod default_avatar;
mod locale;
mod service;
mod structs;
#[cfg(test)]
pub(crate) mod test_support;
mod username_history;
mod wikidot_claim;

pub use self::default_avatar::{
    DEFAULT_AVATAR_PALETTES, DefaultAvatarPalette, default_avatar_data_uri,
    default_avatar_palette, render_default_avatar_svg,
};
pub use self::service::UserService;
pub(crate) use self::service::nfkc_email_eq;
pub use self::structs::{
    ActivateUserFromWikidot, AdminResetPasswordOutcome, CreateUser, CreateUserOutput,
    DeleteUser, GetUser, GetUserOutput, MessageEmailForwarding, PasswordChangeOutcome,
    SetPlatformBan, UpdateUser, UpdateUserBody, User, UserOutput, UserStub,
    WikijumpUserOutput, user_account_status_label,
};
pub use self::username_history::{
    UsernameChangeRecord, UsernameHistoryService, UsernameResolution,
    classify_user_for_slug, normalize_username_lookup,
};
pub use self::wikidot_claim::{
    IssuedWikidotClaimToken, RedeemedWikidotClaim, WikidotClaimService,
    WikidotOwnershipVerifier, WikidotProfileChallengeVerifier, WikidotProofKind,
};
