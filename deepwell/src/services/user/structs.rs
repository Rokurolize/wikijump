/*
 * services/user/structs.rs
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

use crate::constants::ADMIN_USER_ID;
use crate::error::prelude::{Error, ErrorType, Result, StdResult};
use crate::models::alias::Model as AliasModel;
use crate::models::user::Model as WikijumpUserModel;
use crate::models::wikidot_user::Model as WikidotUserModel;
use crate::services::moderation_review::ContentFlagWarning;
use crate::types::{
    Maybe, MessageRecipientType, Reference, UserColorScheme, UserFontPreference, UserType,
};
use std::fmt;
use std::str::FromStr;

#[derive(Deserialize, Serialize, Debug, Copy, Clone, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MessageEmailForwarding {
    #[default]
    Disabled,
    All,
    DirectOnly,
}

impl MessageEmailForwarding {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::All => "all",
            Self::DirectOnly => "direct_only",
        }
    }

    pub fn should_forward_message(self, recipient_type: MessageRecipientType) -> bool {
        match self {
            Self::Disabled => false,
            Self::All => true,
            Self::DirectOnly => matches!(recipient_type, MessageRecipientType::Regular),
        }
    }
}

impl fmt::Display for MessageEmailForwarding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for MessageEmailForwarding {
    type Err = &'static str;

    fn from_str(value: &str) -> StdResult<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "disabled" | "none" | "off" => Ok(Self::Disabled),
            "all" => Ok(Self::All),
            "direct_only" | "direct-only" | "direct" => Ok(Self::DirectOnly),
            _ => Err("invalid message_email_forwarding preference"),
        }
    }
}

#[test]
fn message_email_forwarding_defaults_disabled_and_filters_recipient_types() {
    assert_eq!(
        MessageEmailForwarding::default(),
        MessageEmailForwarding::Disabled
    );
    assert_eq!(
        MessageEmailForwarding::from_str("disabled"),
        Ok(MessageEmailForwarding::Disabled)
    );
    assert_eq!(
        MessageEmailForwarding::from_str("direct_only"),
        Ok(MessageEmailForwarding::DirectOnly)
    );
    assert_eq!(
        MessageEmailForwarding::from_str("all"),
        Ok(MessageEmailForwarding::All)
    );
    assert!(MessageEmailForwarding::from_str("invalid").is_err());

    assert!(
        !MessageEmailForwarding::Disabled
            .should_forward_message(MessageRecipientType::Regular)
    );
    assert!(
        !MessageEmailForwarding::Disabled
            .should_forward_message(MessageRecipientType::Cc)
    );
    assert!(
        MessageEmailForwarding::DirectOnly
            .should_forward_message(MessageRecipientType::Regular)
    );
    assert!(
        !MessageEmailForwarding::DirectOnly
            .should_forward_message(MessageRecipientType::Cc)
    );
    assert!(
        !MessageEmailForwarding::DirectOnly
            .should_forward_message(MessageRecipientType::Bcc)
    );
    assert!(
        MessageEmailForwarding::All.should_forward_message(MessageRecipientType::Regular)
    );
    assert!(MessageEmailForwarding::All.should_forward_message(MessageRecipientType::Cc));
    assert!(
        MessageEmailForwarding::All.should_forward_message(MessageRecipientType::Bcc)
    );
}
use ftml::data::{KarmaLevel, UserInfo};
use serde::ser::SerializeStruct;
use serde::{Serialize, Serializer};
use std::borrow::Cow;
use std::net::IpAddr;
use time::{Date, OffsetDateTime};

#[derive(Debug, Clone)]
pub enum User {
    Wikijump(Box<WikijumpUserModel>),
    Wikidot(Box<WikidotUserModel>),
}

impl User {
    pub fn user_id(&self) -> i64 {
        match self {
            User::Wikijump(user) => user.user_id,
            User::Wikidot(user) => i64::from(user.user_id),
        }
    }

    pub fn slug(&self) -> Option<&str> {
        match self {
            User::Wikijump(user) => Some(&user.slug),
            User::Wikidot(user) => user.slug.as_deref(),
        }
    }

    pub fn birthday(&self) -> Option<Date> {
        match self {
            User::Wikijump(user) => user.birthday,
            User::Wikidot(user) => user.birthday,
        }
    }

    pub fn into_public_identity(self) -> Option<UserInfo<'static>> {
        match self {
            User::Wikijump(user) => {
                if user.deleted_at.is_some() {
                    return None;
                }
                let profile_url = format!("/-/user/{}", user.slug);
                Some(UserInfo {
                    user_id: user.user_id,
                    user_slug: Cow::Owned(user.slug),
                    user_name: Cow::Owned(user.name),
                    user_karma: KarmaLevel::Zero,
                    user_avatar_data: Cow::Borrowed(""),
                    user_profile_url: Cow::Owned(profile_url),
                })
            }
            User::Wikidot(user) => {
                if user.is_deleted {
                    return None;
                }
                let slug = user.slug?;
                let name = user.name?;
                let user_id = i64::from(user.user_id);
                let karma = u8::try_from(user.karma)
                    .ok()
                    .and_then(KarmaLevel::new)
                    .unwrap_or(KarmaLevel::Zero);
                Some(UserInfo {
                    user_id,
                    user_slug: Cow::Owned(slug.clone()),
                    user_name: Cow::Owned(name),
                    user_karma: karma,
                    user_avatar_data: Cow::Owned(format!(
                        "https://www.wikidot.com/avatar.php?userid={user_id}&amp;size=small"
                    )),
                    user_profile_url: Cow::Owned(format!(
                        "https://www.wikidot.com/user:info/{slug}"
                    )),
                })
            }
        }
    }

    pub fn unwrap_wikijump(self) -> Result<WikijumpUserModel> {
        match self {
            User::Wikijump(user) => Ok(*user),
            User::Wikidot(user) => bail!(Error::new(
                "expected a wikijump user",
                ErrorType::ExpectedWikijumpUser { was_user: user },
            )),
        }
    }

    pub fn unwrap_wikidot(self) -> Result<WikidotUserModel> {
        match self {
            User::Wikidot(user) => Ok(*user),
            User::Wikijump(user) => bail!(Error::new(
                "expected a wikidot user",
                ErrorType::ExpectedWikidotUser { was_user: user },
            )),
        }
    }

    #[inline]
    pub fn is_wikijump(&self) -> bool {
        match self {
            User::Wikijump(_) => true,
            User::Wikidot(_) => false,
        }
    }

    #[inline]
    pub fn is_wikidot(&self) -> bool {
        match self {
            User::Wikijump(_) => false,
            User::Wikidot(_) => true,
        }
    }
}

impl From<WikijumpUserModel> for User {
    #[inline]
    fn from(user: WikijumpUserModel) -> User {
        User::Wikijump(Box::new(user))
    }
}

impl From<WikidotUserModel> for User {
    #[inline]
    fn from(user: WikidotUserModel) -> User {
        User::Wikidot(Box::new(user))
    }
}

impl Serialize for User {
    fn serialize<S>(&self, serializer: S) -> StdResult<S::Ok, S::Error>
    where
        S: Serializer,
    {
        use serde::ser::Error;
        use time::format_description::well_known::Rfc3339;

        macro_rules! serialize_field {
            ($serializer:expr, $user:expr, $field:ident) => {
                serialize_field!($serializer, $field => $user.$field)
            };
            ($serializer:expr, $field:ident => $value:expr) => {
                $serializer.serialize_field(stringify!($field), &$value)?
            };
        }

        macro_rules! serialize_datetime {
            ($serializer:expr, $user:expr, $field:ident) => {{
                let value = $user.$field
                    .format(&Rfc3339)
                    .map_err(S::Error::custom)?;

                serialize_field!($serializer, $field => value);
            }};
        }

        match self {
            User::Wikijump(user) => user.serialize(serializer),

            User::Wikidot(user) => {
                let mut object = serializer.serialize_struct("WikidotUserModel", 15)?;
                serialize_field!(object, user, user_id);
                serialize_field!(object, user_type => "wikidot");
                serialize_datetime!(object, user, created_at);
                serialize_datetime!(object, user, fetched_at);
                serialize_field!(object, user, is_deleted);
                serialize_field!(object, user, name);
                serialize_field!(object, user, slug);
                serialize_field!(object, user, avatar_s3_hash);
                serialize_field!(object, user, real_name);
                serialize_field!(object, user, gender);
                serialize_field!(object, user, birthday);
                serialize_field!(object, user, location);
                serialize_field!(object, user, biography);
                serialize_field!(object, user, website);
                serialize_field!(object, user, karma);
                serialize_field!(object, user, is_pro);
                object.end()
            }
        }
    }
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct WikijumpUserOutput {
    pub user_id: i64,
    pub user_type: UserType,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub updated_at: Option<OffsetDateTime>,
    pub revision: i64,
    #[serde(with = "time::serde::rfc3339::option")]
    pub deleted_at: Option<OffsetDateTime>,
    #[serde(default)]
    pub is_platform_banned: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "time::serde::rfc3339::option"
    )]
    pub platform_banned_at: Option<OffsetDateTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform_ban_reason: Option<String>,
    pub name: String,
    pub slug: String,
    pub name_changes_left: i16,
    #[serde(with = "time::serde::rfc3339")]
    pub last_name_change_added_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_renamed_at: Option<OffsetDateTime>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub email_verified_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub email_validation_at: Option<OffsetDateTime>,
    pub locales: Vec<String>,
    pub color_scheme: UserColorScheme,
    pub font_preference: UserFontPreference,
    pub no_redirect: bool,
    pub desktop_notifications_enabled: bool,
    pub notify_forum_replies: bool,
    pub message_email_forwarding: MessageEmailForwarding,
    pub notification_display_mode: crate::types::UserNotificationDisplayMode,
    pub avatar_s3_hash: Option<Vec<u8>>,
    pub tinyavatar_s3_hash: Option<Vec<u8>>,
    pub forum_signature: Option<String>,
    pub real_name: Option<String>,
    pub pronouns: Option<String>,
    pub birthday: Option<Date>,
    pub location: Option<String>,
    pub biography: Option<String>,
    pub website: Option<String>,
    pub user_page: Option<String>,
    pub analytics_opt_out: bool,
    #[serde(with = "time::serde::rfc3339::option")]
    pub data_processing_consent_at: Option<OffsetDateTime>,
    pub privacy_policy_version: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub content_flags: Vec<ContentFlagWarning>,
}

#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)]
pub enum UserOutput {
    Wikijump(WikijumpUserOutput),
    Wikidot(WikidotUserModel),
}

impl WikijumpUserOutput {
    pub fn new(user: WikijumpUserModel, viewer_user_id: Option<i64>) -> Self {
        let include_email = matches!(
            viewer_user_id,
            Some(id) if id == user.user_id || id == ADMIN_USER_ID,
        );

        WikijumpUserOutput {
            user_id: user.user_id,
            user_type: user.user_type,
            created_at: user.created_at,
            updated_at: user.updated_at,
            revision: user.revision,
            deleted_at: user.deleted_at,
            is_platform_banned: user.platform_banned_at.is_some(),
            platform_banned_at: user.platform_banned_at,
            platform_ban_reason: user.platform_ban_reason,
            name: user.name,
            slug: user.slug,
            name_changes_left: user.name_changes_left,
            last_name_change_added_at: user.last_name_change_added_at,
            last_renamed_at: user.last_renamed_at,
            email: include_email.then_some(user.email),
            email_verified_at: user.email_verified_at,
            email_validation_at: user.email_validation_at,
            locales: user.locales,
            color_scheme: user.color_scheme,
            font_preference: user.font_preference,
            no_redirect: user.no_redirect,
            desktop_notifications_enabled: user.desktop_notifications_enabled,
            notify_forum_replies: user.notify_forum_replies,
            message_email_forwarding: MessageEmailForwarding::from_str(
                &user.message_email_forwarding,
            )
            .unwrap_or_default(),
            notification_display_mode: user.notification_display_mode,
            avatar_s3_hash: user.avatar_s3_hash,
            tinyavatar_s3_hash: user.tinyavatar_s3_hash,
            forum_signature: user.forum_signature,
            real_name: user.real_name,
            pronouns: user.pronouns,
            birthday: user.birthday,
            location: user.location,
            biography: user.biography,
            website: user.website,
            user_page: user.user_page,
            analytics_opt_out: user.analytics_opt_out,
            data_processing_consent_at: user.data_processing_consent_at,
            privacy_policy_version: user.privacy_policy_version,
            content_flags: Vec::new(),
        }
    }

    pub fn with_content_flags(mut self, content_flags: Vec<ContentFlagWarning>) -> Self {
        self.content_flags = content_flags;
        self
    }
}

impl UserOutput {
    pub fn new(user: User, viewer_user_id: Option<i64>) -> Self {
        match user {
            User::Wikijump(user) => {
                UserOutput::Wikijump(WikijumpUserOutput::new(*user, viewer_user_id))
            }
            User::Wikidot(user) => UserOutput::Wikidot(*user),
        }
    }
}

impl UserOutput {
    pub fn user_id(&self) -> i64 {
        match self {
            UserOutput::Wikijump(user) => user.user_id,
            UserOutput::Wikidot(user) => i64::from(user.user_id),
        }
    }

    pub fn unwrap_wikijump(self) -> Result<WikijumpUserOutput> {
        match self {
            UserOutput::Wikijump(user) => Ok(user),
            UserOutput::Wikidot(user) => bail!(Error::new(
                "expected a wikijump user",
                ErrorType::ExpectedWikijumpUser {
                    was_user: Box::new(user),
                },
            )),
        }
    }

    #[inline]
    pub fn is_wikijump(&self) -> bool {
        match self {
            UserOutput::Wikijump(_) => true,
            UserOutput::Wikidot(_) => false,
        }
    }

    #[inline]
    pub fn is_wikidot(&self) -> bool {
        match self {
            UserOutput::Wikijump(_) => false,
            UserOutput::Wikidot(_) => true,
        }
    }
}

impl Serialize for UserOutput {
    fn serialize<S>(&self, serializer: S) -> StdResult<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match self {
            UserOutput::Wikijump(user) => user.serialize(serializer),
            UserOutput::Wikidot(user) => {
                User::Wikidot(Box::new(user.clone())).serialize(serializer)
            }
        }
    }
}

#[derive(Debug)]
pub struct UserStub;

#[derive(Deserialize, Debug, Clone)]
pub struct CreateUser {
    pub user_type: UserType,
    pub name: String,
    pub email: String,
    pub locales: Vec<String>,
    pub password: String,

    #[serde(default)]
    pub bypass_filter: bool,

    #[serde(default)]
    pub bypass_email_verification: bool,

    #[serde(default)]
    pub override_user_id: Option<i64>,
    #[serde(default)]
    pub passcode: Option<String>,
    pub ip_address: IpAddr,
}

#[derive(Serialize, Debug, Clone)]
pub struct CreateUserOutput {
    pub user_id: i64,
    pub slug: String,
    pub content_flags: Vec<ContentFlagWarning>,
}

#[derive(Serialize, Debug, Clone)]
pub struct UpdateUserOutput {
    #[serde(flatten)]
    pub user: WikijumpUserModel,
    pub content_flags: Vec<ContentFlagWarning>,
}

impl std::ops::Deref for UpdateUserOutput {
    type Target = WikijumpUserModel;

    fn deref(&self) -> &Self::Target {
        &self.user
    }
}

#[derive(Deserialize, Debug, Clone)]
pub struct ActivateUserFromWikidot {
    pub user_id: i64,
    pub user_type: UserType,
    pub email: String,
    pub locales: Vec<String>,
    pub password: String,

    #[serde(default)]
    pub bypass_filter: bool,

    #[serde(default)]
    pub bypass_email_verification: bool,
    pub ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetUser<'a> {
    pub user: Reference<'a>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct DeleteUser<'a> {
    pub user: Reference<'a>,
    pub ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone)]
pub struct SetPlatformBan {
    pub user_id: i64,
    pub actor_user_id: i64,
    pub banned: bool,
    #[serde(default)]
    pub reason: Option<String>,
    pub ip_address: IpAddr,
}

pub fn user_account_status_label(
    deleted_at: Option<OffsetDateTime>,
    platform_banned_at: Option<OffsetDateTime>,
) -> &'static str {
    if platform_banned_at.is_some() {
        "banned"
    } else if deleted_at.is_some() {
        "deleted"
    } else {
        "active"
    }
}

#[test]
fn delete_user_requires_request_ip() {
    let error = serde_json::from_str::<DeleteUser<'_>>(r#"{"user": 123}"#)
        .expect_err("user deletion without a request IP must be rejected");

    assert!(
        error.to_string().contains("missing field `ip_address`"),
        "unexpected deserialization error: {error}",
    );
}

#[cfg(test)]
fn output_test_user() -> WikijumpUserModel {
    let mfa_value = ["mfa", "secret", "sentinel"].join("-");
    WikijumpUserModel {
        user_id: 42,
        user_type: UserType::Regular,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        revision: 0,
        deleted_at: None,
        platform_banned_at: None,
        platform_ban_reason: None,
        platform_banned_by: None,
        name: str!("Output Test"),
        slug: str!("output-test"),
        name_changes_left: 3,
        last_name_change_added_at: OffsetDateTime::UNIX_EPOCH,
        last_renamed_at: None,
        email: str!("output-test@example.com"),
        email_verified_at: None,
        email_validation_info: Some(serde_json::json!({"token": "validation-secret"})),
        email_validation_at: None,
        password: str!("$argon2id$password-hash-sentinel"),
        multi_factor_secret: Some(mfa_value),
        multi_factor_recovery_codes: Some(vec![str!("recovery-code-sentinel")]),
        multi_factor_last_totp_step: None,
        locales: vec![str!("en")],
        color_scheme: UserColorScheme::System,
        font_preference: UserFontPreference::Default,
        no_redirect: false,
        desktop_notifications_enabled: false,
        notify_forum_replies: true,
        message_email_forwarding: MessageEmailForwarding::Disabled.as_str().to_owned(),
        notification_display_mode: crate::types::UserNotificationDisplayMode::Standard,
        avatar_s3_hash: None,
        tinyavatar_s3_hash: None,
        forum_signature: None,
        real_name: None,
        pronouns: None,
        birthday: None,
        location: None,
        biography: None,
        website: None,
        user_page: None,
        analytics_opt_out: false,
        data_processing_consent_at: None,
        privacy_policy_version: None,
    }
}

#[test]
fn user_output_never_serializes_credential_material() {
    let viewers = [None, Some(7), Some(42), Some(ADMIN_USER_ID)];

    for viewer in viewers {
        let output =
            UserOutput::new(User::Wikijump(Box::new(output_test_user())), viewer);
        let json = serde_json::to_string(&output).expect("output serializes");

        for forbidden in [
            "password",
            "password-hash-sentinel",
            "multi_factor_secret",
            "mfa-secret-sentinel",
            "multi_factor_recovery_codes",
            "recovery-code-sentinel",
            "email_validation_info",
            "validation-secret",
        ] {
            assert!(
                !json.contains(forbidden),
                "viewer {viewer:?} output leaked {forbidden}: {json}",
            );
        }
    }
}

#[test]
fn user_output_email_only_for_self_or_platform_staff() {
    let email_for = |viewer| {
        let output =
            UserOutput::new(User::Wikijump(Box::new(output_test_user())), viewer);
        let value: serde_json::Value =
            serde_json::to_value(&output).expect("output serializes");
        value.get("email").cloned()
    };

    assert_eq!(email_for(None), None);
    assert_eq!(email_for(Some(7)), None);
    assert_eq!(
        email_for(Some(42)),
        Some(serde_json::json!("output-test@example.com")),
    );
    assert_eq!(
        email_for(Some(ADMIN_USER_ID)),
        Some(serde_json::json!("output-test@example.com")),
    );
}

#[test]
fn imported_wikidot_profile_url_is_https() {
    let wikidot = User::Wikidot(Box::new(WikidotUserModel {
        user_id: 169306,
        created_at: OffsetDateTime::UNIX_EPOCH,
        fetched_at: OffsetDateTime::UNIX_EPOCH,
        is_deleted: false,
        name: Some(str!("The Administrator")),
        slug: Some(str!("the-administrator")),
        avatar_s3_hash: None,
        real_name: None,
        gender: None,
        birthday: None,
        location: None,
        biography: None,
        website: None,
        karma: 0,
        is_pro: false,
    }))
    .into_public_identity()
    .expect("a visible Wikidot user has a public identity");

    assert_eq!(
        wikidot.user_profile_url.as_ref(),
        "https://www.wikidot.com/user:info/the-administrator",
    );
    assert_eq!(
        wikidot.user_avatar_data.as_ref(),
        "https://www.wikidot.com/avatar.php?userid=169306&amp;size=small",
    );

    let local = User::Wikijump(Box::new(output_test_user()))
        .into_public_identity()
        .expect("a visible Wikijump user has a public identity");
    assert_eq!(local.user_profile_url.as_ref(), "/-/user/output-test");
}

#[derive(Serialize, Debug, Clone)]
pub struct GetUserOutput {
    #[serde(flatten)]
    pub user: UserOutput,
    pub aliases: Vec<AliasModel>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct UpdateUser<'a> {
    pub user: Reference<'a>,

    #[serde(flatten)]
    pub body: UpdateUserBody,
    pub ip_address: IpAddr,

    /// Fresh password proof. Required when the account holder changes
    /// their own email address; never persisted.
    #[serde(default)]
    pub current_password: Option<String>,
}

#[derive(Debug)]
pub struct PasswordChangeOutcome {
    pub password_changed: bool,
    pub other_sessions_revoked: u64,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct AdminResetPasswordOutcome {
    pub user_id: i64,
    pub sessions_revoked: u64,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(default)]
pub struct UpdateUserBody {
    pub expected_user_revision: Option<i64>,
    pub name: Maybe<String>,
    pub email: Maybe<String>,
    pub email_verified: Maybe<bool>,
    pub password: Maybe<String>,
    pub locales: Maybe<Vec<String>>,
    pub color_scheme: Maybe<UserColorScheme>,
    pub font_preference: Maybe<UserFontPreference>,
    pub no_redirect: Maybe<bool>,
    pub desktop_notifications_enabled: Maybe<bool>,
    pub notify_forum_replies: Maybe<bool>,
    pub message_email_forwarding: Maybe<MessageEmailForwarding>,
    pub notification_display_mode: Maybe<crate::types::UserNotificationDisplayMode>,
    pub avatar_uploaded_blob_id: Maybe<Option<String>>,
    pub forum_signature: Maybe<Option<String>>,
    pub real_name: Maybe<Option<String>>,
    #[serde(alias = "gender")]
    pub pronouns: Maybe<Option<String>>,
    pub birthday: Maybe<Option<Date>>,
    pub location: Maybe<Option<String>>,
    pub biography: Maybe<Option<String>>,
    pub website: Maybe<Option<String>>,
    pub user_page: Maybe<Option<String>>,

    #[serde(default)]
    pub bypass_filter: bool,

    #[serde(skip)]
    pub verify_email_if_unclaimed: bool,

    #[serde(skip)]
    pub require_unverified_email: bool,
}

#[test]
fn user_serialization() {
    use time::macros::{date, datetime};

    macro_rules! check {
        ($struct:expr, $json:expr $(,)?) => {{
            let object = $struct;
            let expected_json = $json.trim_start();
            let actual_json = serde_json::to_string_pretty(&object)
                .expect("Unable to serialize to JSON");

            println!("Object:\n{object:#?}\n");
            println!("Expected JSON:\n{expected_json}\n");
            println!("Actual JSON:\n{actual_json}");
            assert_eq!(
                actual_json, expected_json,
                "Actual generated JSON doesn't match expected",
            );
        }};
    }

    check!(
        User::Wikidot(Box::new(WikidotUserModel {
            user_id: 1000,
            created_at: datetime!(2006-09-13 11:22:29 UTC),
            fetched_at: datetime!(2026-01-01 20:00:00 UTC),
            is_deleted: false,
            name: Some(str!("Some_user")),
            slug: Some(str!("some-user")),
            avatar_s3_hash: None,
            real_name: Some(str!("John Doe")),
            gender: Some(str!("male")),
            birthday: None,
            location: None,
            biography: Some(str!("Not a real user")),
            website: Some(str!("https://example.com")),
            karma: 0,
            is_pro: false,
        })),
        r#"
{
  "user_id": 1000,
  "user_type": "wikidot",
  "created_at": "2006-09-13T11:22:29Z",
  "fetched_at": "2026-01-01T20:00:00Z",
  "is_deleted": false,
  "name": "Some_user",
  "slug": "some-user",
  "avatar_s3_hash": null,
  "real_name": "John Doe",
  "gender": "male",
  "birthday": null,
  "location": null,
  "biography": "Not a real user",
  "website": "https://example.com",
  "karma": 0,
  "is_pro": false
}"#,
    );

    check!(
        User::Wikidot(Box::new(WikidotUserModel {
            user_id: 4598089,
            created_at: datetime!(2018-09-11 22:47:35 UTC),
            fetched_at: datetime!(2026-01-01 20:01:00 UTC),
            is_deleted: false,
            name: Some(str!("aismallard")),
            slug: Some(str!("aismallard")),
            avatar_s3_hash: Some(vec![2]),
            real_name: None,
            gender: Some(str!("female")),
            birthday: None,
            location: None,
            biography: None,
            website: Some(str!("https://scpwiki.com/aismallard")),
            karma: 5,
            is_pro: false,
        })),
        r#"
{
  "user_id": 4598089,
  "user_type": "wikidot",
  "created_at": "2018-09-11T22:47:35Z",
  "fetched_at": "2026-01-01T20:01:00Z",
  "is_deleted": false,
  "name": "aismallard",
  "slug": "aismallard",
  "avatar_s3_hash": [
    2
  ],
  "real_name": null,
  "gender": "female",
  "birthday": null,
  "location": null,
  "biography": null,
  "website": "https://scpwiki.com/aismallard",
  "karma": 5,
  "is_pro": false
}"#,
    );

    check!(
        User::Wikidot(Box::new(WikidotUserModel {
            user_id: 21,
            created_at: datetime!(2006-08-09 20:04:19 UTC),
            fetched_at: datetime!(2026-01-01 20:02:00 UTC),
            is_deleted: true,
            name: None,
            slug: None,
            avatar_s3_hash: Some(vec![7]),
            real_name: None,
            gender: None,
            birthday: None,
            location: None,
            biography: None,
            website: None,
            karma: 2,
            is_pro: false,
        })),
        r#"
{
  "user_id": 21,
  "user_type": "wikidot",
  "created_at": "2006-08-09T20:04:19Z",
  "fetched_at": "2026-01-01T20:02:00Z",
  "is_deleted": true,
  "name": null,
  "slug": null,
  "avatar_s3_hash": [
    7
  ],
  "real_name": null,
  "gender": null,
  "birthday": null,
  "location": null,
  "biography": null,
  "website": null,
  "karma": 2,
  "is_pro": false
}"#,
    );

    check!(
        User::Wikijump(Box::new(WikijumpUserModel {
            user_id: -1,
            user_type: UserType::Regular,
            created_at: datetime!(2020-01-01 00:00:00 UTC),
            updated_at: Some(datetime!(2026-01-01 00:00:00 UTC)),
            revision: 0,
            deleted_at: None,
            platform_banned_at: None,
            platform_ban_reason: None,
            platform_banned_by: None,
            name: str!("Administrator"),
            slug: str!("administrator"),
            name_changes_left: 5,
            last_name_change_added_at: datetime!(2020-01-01 00:00:00 UTC),
            last_renamed_at: None,
            email: str!("admin@wikijump.com"),
            email_verified_at: None,
            email_validation_info: None,
            email_validation_at: None,
            password: str!("!"),
            multi_factor_secret: None,
            multi_factor_recovery_codes: None,
            multi_factor_last_totp_step: None,
            locales: vec![str!("en")],
            color_scheme: crate::types::UserColorScheme::System,
            font_preference: crate::types::UserFontPreference::Default,
            no_redirect: false,
            desktop_notifications_enabled: false,
            notify_forum_replies: true,
            message_email_forwarding: str!("disabled"),
            notification_display_mode:
                crate::types::UserNotificationDisplayMode::Standard,
            avatar_s3_hash: None,
            tinyavatar_s3_hash: None,
            forum_signature: None,
            real_name: None,
            pronouns: None,
            birthday: Some(date!(1970 - 01 - 01)),
            location: Some(str!("Earth")),
            biography: Some(str!("Root platform administrator")),
            website: None,
            user_page: Some(str!("https://wikijump.com/-/admin")),
            analytics_opt_out: false,
            data_processing_consent_at: None,
            privacy_policy_version: None,
        })),
        r#"
{
  "user_id": -1,
  "user_type": "regular",
  "created_at": "2020-01-01T00:00:00Z",
  "updated_at": "2026-01-01T00:00:00Z",
  "revision": 0,
  "deleted_at": null,
  "platform_banned_at": null,
  "platform_ban_reason": null,
  "platform_banned_by": null,
  "name": "Administrator",
  "slug": "administrator",
  "name_changes_left": 5,
  "last_name_change_added_at": "2020-01-01T00:00:00Z",
  "last_renamed_at": null,
  "email": "admin@wikijump.com",
  "email_verified_at": null,
  "email_validation_info": null,
  "email_validation_at": null,
  "password": "!",
  "multi_factor_secret": null,
  "multi_factor_recovery_codes": null,
  "multi_factor_last_totp_step": null,
  "locales": [
    "en"
  ],
  "color_scheme": "system",
  "font_preference": "default",
  "no_redirect": false,
  "desktop_notifications_enabled": false,
  "notify_forum_replies": true,
  "message_email_forwarding": "disabled",
  "notification_display_mode": "standard",
  "avatar_s3_hash": null,
  "tinyavatar_s3_hash": null,
  "forum_signature": null,
  "real_name": null,
  "pronouns": null,
  "birthday": "1970-01-01",
  "location": "Earth",
  "biography": "Root platform administrator",
  "website": null,
  "user_page": "https://wikijump.com/-/admin",
  "analytics_opt_out": false,
  "data_processing_consent_at": null,
  "privacy_policy_version": null
}"#,
    );

    check!(
        User::Wikijump(Box::new(WikijumpUserModel {
            user_id: 30000,
            user_type: UserType::Site,
            created_at: datetime!(2026-02-03 04:05:06 UTC),
            updated_at: Some(datetime!(2026-02-03 04:07:55 UTC)),
            revision: 0,
            deleted_at: None,
            platform_banned_at: None,
            platform_ban_reason: None,
            platform_banned_by: None,
            name: str!("site:scp-wiki"),
            slug: str!("site:scp-wiki"),
            name_changes_left: 0,
            last_name_change_added_at: datetime!(2026-02-03 04:05:06 UTC),
            last_renamed_at: None,
            email: str!(),
            email_verified_at: None,
            email_validation_info: None,
            email_validation_at: None,
            password: str!(),
            multi_factor_secret: None,
            multi_factor_recovery_codes: None,
            multi_factor_last_totp_step: None,
            locales: vec![str!("en")],
            color_scheme: crate::types::UserColorScheme::System,
            font_preference: crate::types::UserFontPreference::Default,
            no_redirect: false,
            desktop_notifications_enabled: false,
            notify_forum_replies: true,
            message_email_forwarding: str!("disabled"),
            notification_display_mode:
                crate::types::UserNotificationDisplayMode::Standard,
            avatar_s3_hash: None,
            tinyavatar_s3_hash: None,
            forum_signature: None,
            real_name: None,
            pronouns: None,
            birthday: None,
            location: None,
            biography: None,
            website: None,
            user_page: None,
            analytics_opt_out: false,
            data_processing_consent_at: None,
            privacy_policy_version: None,
        })),
        r#"
{
  "user_id": 30000,
  "user_type": "site",
  "created_at": "2026-02-03T04:05:06Z",
  "updated_at": "2026-02-03T04:07:55Z",
  "revision": 0,
  "deleted_at": null,
  "platform_banned_at": null,
  "platform_ban_reason": null,
  "platform_banned_by": null,
  "name": "site:scp-wiki",
  "slug": "site:scp-wiki",
  "name_changes_left": 0,
  "last_name_change_added_at": "2026-02-03T04:05:06Z",
  "last_renamed_at": null,
  "email": "",
  "email_verified_at": null,
  "email_validation_info": null,
  "email_validation_at": null,
  "password": "",
  "multi_factor_secret": null,
  "multi_factor_recovery_codes": null,
  "multi_factor_last_totp_step": null,
  "locales": [
    "en"
  ],
  "color_scheme": "system",
  "font_preference": "default",
  "no_redirect": false,
  "desktop_notifications_enabled": false,
  "notify_forum_replies": true,
  "message_email_forwarding": "disabled",
  "notification_display_mode": "standard",
  "avatar_s3_hash": null,
  "tinyavatar_s3_hash": null,
  "forum_signature": null,
  "real_name": null,
  "pronouns": null,
  "birthday": null,
  "location": null,
  "biography": null,
  "website": null,
  "user_page": null,
  "analytics_opt_out": false,
  "data_processing_consent_at": null,
  "privacy_policy_version": null
}"#,
    );

    check!(
        User::Wikijump(Box::new(WikijumpUserModel {
            user_id: 123456789,
            user_type: UserType::Bot,
            created_at: datetime!(2020-01-01 00:00:00 UTC),
            updated_at: Some(datetime!(2026-01-01 00:00:00 UTC)),
            revision: 0,
            deleted_at: Some(datetime!(2026-05-05 05:05:05 UTC)),
            platform_banned_at: None,
            platform_ban_reason: None,
            platform_banned_by: None,
            name: str!("Some bot someone made"),
            slug: str!("some-bot-someone-made"),
            name_changes_left: 2,
            last_name_change_added_at: datetime!(2026-02-01 00:00:00 UTC),
            last_renamed_at: Some(datetime!(2026-03-03 03:03:03 UTC)),
            email: str!("bot@example.net"),
            email_verified_at: Some(datetime!(2026-01-01 03:15:12 UTC)),
            email_validation_info: None,
            email_validation_at: None,
            password: str!("!notarealhash_123456789"),
            multi_factor_secret: Some(str!("!notarealsecret_111")),
            multi_factor_recovery_codes: Some(vec![
                str!("!a"),
                str!("!b"),
                str!("!c"),
                str!("d"),
            ]),
            multi_factor_last_totp_step: None,
            locales: vec![str!("fr"), str!("de")],
            color_scheme: crate::types::UserColorScheme::System,
            font_preference: crate::types::UserFontPreference::Default,
            no_redirect: false,
            desktop_notifications_enabled: false,
            notify_forum_replies: true,
            message_email_forwarding: str!("disabled"),
            notification_display_mode:
                crate::types::UserNotificationDisplayMode::Standard,
            avatar_s3_hash: Some(vec![0; 4]),
            tinyavatar_s3_hash: None,
            forum_signature: None,
            real_name: Some(str!("Bot McMuffin")),
            pronouns: Some(str!("they/them")),
            birthday: Some(date!(2005 - 05 - 05)),
            location: Some(str!("France")),
            biography: None,
            website: Some(str!("https://somebot.fakesite")),
            user_page: None,
            analytics_opt_out: false,
            data_processing_consent_at: None,
            privacy_policy_version: None,
        })),
        r#"
{
  "user_id": 123456789,
  "user_type": "bot",
  "created_at": "2020-01-01T00:00:00Z",
  "updated_at": "2026-01-01T00:00:00Z",
  "revision": 0,
  "deleted_at": "2026-05-05T05:05:05Z",
  "platform_banned_at": null,
  "platform_ban_reason": null,
  "platform_banned_by": null,
  "name": "Some bot someone made",
  "slug": "some-bot-someone-made",
  "name_changes_left": 2,
  "last_name_change_added_at": "2026-02-01T00:00:00Z",
  "last_renamed_at": "2026-03-03T03:03:03Z",
  "email": "bot@example.net",
  "email_verified_at": "2026-01-01T03:15:12Z",
  "email_validation_info": null,
  "email_validation_at": null,
  "password": "!notarealhash_123456789",
  "multi_factor_secret": "!notarealsecret_111",
  "multi_factor_recovery_codes": [
    "!a",
    "!b",
    "!c",
    "d"
  ],
  "multi_factor_last_totp_step": null,
  "locales": [
    "fr",
    "de"
  ],
  "color_scheme": "system",
  "font_preference": "default",
  "no_redirect": false,
  "desktop_notifications_enabled": false,
  "notify_forum_replies": true,
  "message_email_forwarding": "disabled",
  "notification_display_mode": "standard",
  "avatar_s3_hash": [
    0,
    0,
    0,
    0
  ],
  "tinyavatar_s3_hash": null,
  "forum_signature": null,
  "real_name": "Bot McMuffin",
  "pronouns": "they/them",
  "birthday": "2005-05-05",
  "location": "France",
  "biography": null,
  "website": "https://somebot.fakesite",
  "user_page": null,
  "analytics_opt_out": false,
  "data_processing_consent_at": null,
  "privacy_policy_version": null
}"#,
    );
}
