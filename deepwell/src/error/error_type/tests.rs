/*
 * error/error_type/tests.rs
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

use super::*;
use fluent_syntax::parser::ErrorKind as FluentParserErrorKind;
use serde_json::json;

fn error_type_code_cases() -> Vec<(ErrorType, i32)> {
    vec![
        (ErrorType::ApplicationStart, 1000),
        (ErrorType::Request, 1001),
        (ErrorType::DatabaseSeeder, 1002),
        (ErrorType::HealthCheck, 1003),
        (ErrorType::Login, 1004),
        (ErrorType::Logout, 1005),
        (ErrorType::Site, 1006),
        (ErrorType::SiteSettings, 1007),
        (ErrorType::User, 1008),
        (ErrorType::Page, 1009),
        (ErrorType::PageRevision, 1010),
        (ErrorType::PageLink, 1011),
        (ErrorType::PageOutdater, 1012),
        (ErrorType::PageVote, 1013),
        (ErrorType::File, 1014),
        (ErrorType::FileRevision, 1015),
        (ErrorType::GetView(ViewType::Page), 1016),
        (ErrorType::Job, 1017),
        (ErrorType::Render, 1018),
        (ErrorType::PageLock, 1019),
        (ErrorType::ServerSetup, 1100),
        (ErrorType::DatabaseSetup, 1101),
        (ErrorType::RedisSetup, 1102),
        (ErrorType::ConfigSetup, 1103),
        (ErrorType::DatabaseQuery, 1200),
        (ErrorType::RedisQuery, 1201),
        (ErrorType::RenderTimeout, 1202),
        (ErrorType::RenderLockBlocked, 1211),
        (ErrorType::RenderBusy, 1210),
        (ErrorType::RateLimited, 1203),
        (ErrorType::EmailVerification, 1204),
        (ErrorType::DatabaseImport, 1205),
        (ErrorType::Localization, 1206),
        (ErrorType::Fluent(vec![]), 1207),
        (ErrorType::FluentParser(vec![]), 1208),
        (ErrorType::Cryptography("cipher failure".to_string()), 1209),
        (ErrorType::Text, 1300),
        (ErrorType::Blob, 1301),
        (ErrorType::Message, 1302),
        (ErrorType::MessageDraft, 1303),
        (ErrorType::MessageRecord, 1304),
        (ErrorType::SiteMembership, 1305),
        (ErrorType::PageAttribution, 1306),
        (ErrorType::PageCategory, 1307),
        (ErrorType::PageParent, 1308),
        (ErrorType::PageQuery, 1309),
        (ErrorType::UserBotOwner, 1310),
        (ErrorType::UserMfa, 1311),
        (ErrorType::Caddyfile, 1312),
        (ErrorType::BasicError, 1313),
        (ErrorType::License, 1314),
        (ErrorType::TextBlock, 1315),
        (ErrorType::AuditLog, 1316),
        (ErrorType::BlueprintPage, 1317),
        (ErrorType::Filter, 1318),
        (ErrorType::CustomDomain, 1319),
        (ErrorType::Alias, 1320),
        (ErrorType::AuthorizationToken, 1321),
        (ErrorType::Forum, 1322),
        (ErrorType::ForumDisabled, 1328),
        (ErrorType::ForumGroup, 1323),
        (ErrorType::ForumCategory, 1324),
        (ErrorType::ForumThread, 1325),
        (ErrorType::ForumPost, 1326),
        (ErrorType::ForumPostRevision, 1327),
        (ErrorType::Permission, 1328),
        (ErrorType::Role, 1329),
        (ErrorType::AliasNotFound, 2001),
        (ErrorType::RelationNotFound, 2002),
        (ErrorType::UserNotFound, 2003),
        (ErrorType::SiteNotFound, 2004),
        (ErrorType::PageNotFound, 2005),
        (ErrorType::PageCategoryNotFound, 2006),
        (ErrorType::PageParentNotFound, 2007),
        (ErrorType::PageRevisionNotFound, 2008),
        (ErrorType::FileNotFound, 2009),
        (ErrorType::FileRevisionNotFound, 2010),
        (ErrorType::VoteNotFound, 2011),
        (ErrorType::FilterNotFound, 2012),
        (ErrorType::CustomDomainNotFound, 2013),
        (ErrorType::MessageNotFound, 2014),
        (ErrorType::MessageDeleted, 2033),
        (ErrorType::MessageDraftNotFound, 2015),
        (
            ErrorType::MessageDraftAlreadySent {
                record_id: String::from("record-id"),
            },
            2030,
        ),
        (ErrorType::BlobNotFound, 2016),
        (ErrorType::TextNotFound, 2017),
        (ErrorType::ForumGroupNotFound, 2018),
        (ErrorType::ForumCategoryNotFound, 2019),
        (ErrorType::ForumThreadNotFound, 2020),
        (ErrorType::ForumPostNotFound, 2021),
        (ErrorType::ForumPostRevisionNotFound, 2022),
        (ErrorType::TextBlockNotFound, 2023),
        (ErrorType::ModerationReviewNotFound, 2024),
        (ErrorType::SlugRuleNotFound, 2025),
        (ErrorType::UserExists, 2100),
        (ErrorType::UserMfaExists, 2101),
        (ErrorType::SiteExists, 2102),
        (ErrorType::PageExists, 2103),
        (ErrorType::PageSlugExists, 2104),
        (ErrorType::FileExists, 2105),
        (ErrorType::FilterExists, 2106),
        (ErrorType::CustomDomainExists, 2107),
        (ErrorType::PageLockExists, 2108),
        (
            ErrorType::PageHoldActive {
                page_hold_id: 1,
                user_id: 2,
                created_at: String::from("2026-01-01T00:00:00Z"),
                reason: String::from("reason"),
            },
            2109,
        ),
        (ErrorType::SlugRuleExists, 2110),
        (ErrorType::InvalidAuthentication, 3000),
        (ErrorType::InvalidSessionToken, 3001),
        (ErrorType::CreateSession, 3002),
        (ErrorType::Session, 3003),
        (
            ErrorType::SessionUserId {
                active_user_id: 11,
                session_user_id: 22,
            },
            3004,
        ),
        (ErrorType::EmptyPassword, 3005),
        (ErrorType::InvalidAuthorizationToken, 3006),
        (ErrorType::NotAuthenticated, 3007),
        (ErrorType::AddRolePermission, 3100),
        (ErrorType::GrantUserRole, 3102),
        (ErrorType::RevokeUserRole, 3103),
        (ErrorType::RoleNotFound, 3105),
        (ErrorType::PermissionDenied, 3106),
        (
            ErrorType::CyclicRoleViolation {
                role_id: 1,
                parent_role_id: 2,
            },
            3107,
        ),
        (
            ErrorType::RoleHierarchyViolation {
                role_id: 1,
                parent_role_id: 2,
            },
            3108,
        ),
        (ErrorType::DeleteRoleWithChildren, 3109),
        (
            ErrorType::RoleRevisionConflict {
                expected_revision: 2,
                current_revision: 3,
            },
            3110,
        ),
        (ErrorType::RoleNameReserved, 3111),
        (ErrorType::BadRequest, 4000),
        (ErrorType::UserNameTooShort, 4100),
        (ErrorType::UserNameInvalidCharacters, 4113),
        (ErrorType::UserContactTargetUnavailable, 4115),
        (ErrorType::UserSlugEmpty, 4101),
        (ErrorType::UserEmailEmpty, 4102),
        (ErrorType::UserWrongType, 4103),
        (ErrorType::InsufficientNameChanges, 4104),
        (ErrorType::InvalidEmail, 4105),
        (ErrorType::DisallowedEmail, 4106),
        (
            ErrorType::UserPasswordTooShort {
                length: 1,
                minimum: 15,
            },
            4109,
        ),
        (ErrorType::UserPasswordTooCommon, 4116),
        (ErrorType::UserPasswordBreached { breach_count: 42 }, 4117),
        (ErrorType::CaptchaVerificationFailed, 4118),
        (
            ErrorType::UserRevisionConflict {
                expected_revision: 2,
                current_revision: 3,
            },
            4112,
        ),
        (ErrorType::SiteSlugEmpty, 4200),
        (ErrorType::PageSlugEmpty, 4300),
        (ErrorType::PageSlugIsUrl, 4306),
        (ErrorType::PageNotDeleted, 4301),
        (ErrorType::CannotHideLatestRevision, 4302),
        (ErrorType::NotLatestRevisionId, 4303),
        (ErrorType::PageEditLockConflict, 4304),
        (ErrorType::PageEditLockMissing, 4305),
        (ErrorType::PageUndoConflict, 4306),
        (ErrorType::FileNameEmpty, 4400),
        (
            ErrorType::FileNameTooLong {
                length: 101,
                maximum: 100,
            },
            4401,
        ),
        (ErrorType::FileNameInvalidCharacters, 4402),
        (ErrorType::FileMimeEmpty, 4403),
        (ErrorType::FileNotDeleted, 4404),
        (ErrorType::ForumPostNotDeleted, 4500),
        (
            ErrorType::LocaleInvalid {
                locale: "xx".to_string(),
            },
            5000,
        ),
        (
            ErrorType::LocaleMissing {
                locale: "xx".to_string(),
            },
            5001,
        ),
        (
            ErrorType::LocaleMessageMissing {
                message_key: "missing".to_string(),
            },
            5002,
        ),
        (
            ErrorType::LocaleMessageValueMissing {
                message_key: "empty".to_string(),
            },
            5003,
        ),
        (
            ErrorType::LocaleMessageAttributeMissing {
                message_key: "key".to_string(),
                attribute: "attr".to_string(),
            },
            5004,
        ),
        (ErrorType::NoLocalesSpecified, 5005),
        (
            ErrorType::FilterViolation {
                field: "title".to_string(),
                value: "blocked".to_string(),
                failed: vec![FilterSummary {
                    filter_id: 7,
                    site_id: None,
                    match_kind: crate::types::FilterMatchKind::Regex,
                    severity: crate::types::FilterSeverity::Block,
                    public_reason: None,
                    regex: "blocked".to_string(),
                    description: "blocked words".to_string(),
                }],
            },
            5100,
        ),
        (
            ErrorType::FilterRegexInvalid {
                regex: "(".to_string(),
            },
            5101,
        ),
        (ErrorType::FilterNotDeleted, 5102),
        (
            ErrorType::SlugRuleRegexInvalid {
                regex: "(".to_string(),
            },
            5103,
        ),
        (ErrorType::PageSlugRuleBlocked, 5104),
        (ErrorType::ForumSelfReplyNotAllowed, 5113),
        (
            ErrorType::ForumStaffPostRestricted {
                staff_reply_status: "closed".to_string(),
            },
            5114,
        ),
        (ErrorType::BlobNotUploaded, 5200),
        (ErrorType::BlobTooBig, 5202),
        (
            ErrorType::BlobSizeMismatch {
                expected: 10,
                actual: 9,
            },
            5204,
        ),
        (ErrorType::BlobBlacklisted([1; 64]), 5205),
        (ErrorType::BlobCannotBlacklistExisting, 5206),
        (ErrorType::BlobBackend, 5207),
        (ErrorType::MessageSubjectEmpty, 5300),
        (ErrorType::MessageSubjectTooLong, 5301),
        (ErrorType::MessageBodyEmpty, 5302),
        (ErrorType::MessageBodyTooLong, 5303),
        (ErrorType::MessageNoRecipients, 5304),
        (ErrorType::MessageTooManyRecipients, 5305),
        (ErrorType::CustomDomainWrongSite, 5400),
        (ErrorType::CustomDomainSubdomain, 5401),
        (
            ErrorType::CustomDomainUsePunycode {
                domain: "éxample.com".to_string(),
            },
            5402,
        ),
        (
            ErrorType::InvalidDomainValue {
                domain: "bad domain".to_string(),
            },
            5403,
        ),
        (ErrorType::Relation, 6000),
        (ErrorType::UserBlockRelation, 6010),
        (ErrorType::UserBotOwnerRelation, 6011),
        (ErrorType::UserFollowRelation, 6012),
        (ErrorType::UserCustodianRelation, 6013),
        (ErrorType::SiteBanRelation, 6020),
        (ErrorType::SiteMemberRelation, 6021),
        (ErrorType::SiteUserRelation, 6022),
        (ErrorType::SiteBlockRelation, 6023),
        (ErrorType::SiteWatchRelation, 6024),
        (ErrorType::PageAttributionRelation, 6030),
        (ErrorType::PageStarRelation, 6031),
        (ErrorType::PageWatchRelation, 6032),
        (ErrorType::PageTranslationRelation, 6033),
        (ErrorType::UserBlockedUser, 6100),
        (ErrorType::SiteBannedUser, 6101),
        (ErrorType::SiteBlockMember, 6102),
    ]
}

#[test]
fn error_type_codes_summaries_and_high_level_classification_are_stable() {
    for (error_type, expected_code) in error_type_code_cases() {
        assert_eq!(error_type.code(), expected_code, "{error_type:?}");
        assert!(
            !error_type.summary().is_empty(),
            "summary for {error_type:?} must not be empty",
        );
        assert_eq!(
            error_type.is_high_level(),
            (1000..2000).contains(&expected_code),
            "{error_type:?}",
        );
    }
}

#[test]
fn error_type_data_serializes_payload_variants() {
    assert_eq!(ErrorType::GetView(ViewType::Admin).data(), json!("admin"),);
    let parser_error = FluentParserError {
        pos: 0..1,
        slice: None,
        kind: FluentParserErrorKind::MissingValue,
    };
    assert_eq!(
        ErrorType::Fluent(vec![FluentError::ParserError(parser_error.clone())]).data(),
        json!(["Parser error: Expected a value"]),
    );
    assert_eq!(
        ErrorType::FluentParser(vec![parser_error]).data(),
        json!(["Expected a value"]),
    );
    assert_eq!(
        ErrorType::Cryptography("cipher failure".to_string()).data(),
        json!("cipher failure"),
    );
    assert_eq!(
        ErrorType::SessionUserId {
            active_user_id: 11,
            session_user_id: 22,
        }
        .data(),
        json!({
            "active_user_id": 11,
            "session_user_id": 22,
        }),
    );
    assert_eq!(
        ErrorType::FileNameTooLong {
            length: 101,
            maximum: 100,
        }
        .data(),
        json!({
            "length": 101,
            "maximum": 100,
        }),
    );
    assert_eq!(
        ErrorType::UserPasswordTooShort {
            length: 1,
            minimum: 15,
        }
        .data(),
        json!({
            "length": 1,
            "minimum": 15,
        }),
    );
    assert_eq!(
        ErrorType::UserRevisionConflict {
            expected_revision: 2,
            current_revision: 3,
        }
        .data(),
        json!({
            "expected_revision": 2,
            "current_revision": 3,
        }),
    );
    assert_eq!(
        ErrorType::RoleRevisionConflict {
            expected_revision: 4,
            current_revision: 5,
        }
        .data(),
        json!({
            "expected_revision": 4,
            "current_revision": 5,
        }),
    );
    assert_eq!(
        ErrorType::LocaleInvalid {
            locale: "xx".to_string(),
        }
        .data(),
        json!({ "locale": "xx" }),
    );
    assert_eq!(
        ErrorType::LocaleMissing {
            locale: "yy".to_string(),
        }
        .data(),
        json!({ "locale": "yy" }),
    );
    assert_eq!(
        ErrorType::LocaleMessageMissing {
            message_key: "missing".to_string(),
        }
        .data(),
        json!({ "message_key": "missing" }),
    );
    assert_eq!(
        ErrorType::LocaleMessageValueMissing {
            message_key: "empty".to_string(),
        }
        .data(),
        json!({ "message_key": "empty" }),
    );
    assert_eq!(
        ErrorType::LocaleMessageAttributeMissing {
            message_key: "key".to_string(),
            attribute: "attr".to_string(),
        }
        .data(),
        json!({
            "message_key": "key",
            "attribute": "attr",
        }),
    );
    assert_eq!(
        ErrorType::FilterViolation {
            field: "title".to_string(),
            value: "blocked".to_string(),
            failed: vec![FilterSummary {
                filter_id: 7,
                site_id: None,
                match_kind: crate::types::FilterMatchKind::Regex,
                severity: crate::types::FilterSeverity::Block,
                public_reason: None,
                regex: "blocked".to_string(),
                description: "blocked words".to_string(),
            }],
        }
        .data(),
        json!({
            "field": "title",
            "value": "blocked",
            "failed_count": 1,
        }),
    );
    assert_eq!(
        ErrorType::FilterRegexInvalid {
            regex: "(".to_string(),
        }
        .data(),
        json!({ "regex": "(" }),
    );
    assert_eq!(
        ErrorType::SlugRuleRegexInvalid {
            regex: "(".to_string(),
        }
        .data(),
        json!({ "regex": "(" }),
    );
    assert_eq!(ErrorType::PageSlugRuleBlocked.data(), json!(null));
    assert_eq!(
        ErrorType::BlobSizeMismatch {
            expected: 10,
            actual: 9,
        }
        .data(),
        json!({
            "expected": 10,
            "actual": 9,
        }),
    );
    assert_eq!(
        ErrorType::BlobBlacklisted([1; 64]).data(),
        json!("01".repeat(64)),
    );
    assert_eq!(
        ErrorType::CyclicRoleViolation {
            role_id: 1,
            parent_role_id: 2,
        }
        .data(),
        json!({
            "role_id": 1,
            "parent_role_id": 2,
        }),
    );
    assert_eq!(
        ErrorType::RoleHierarchyViolation {
            role_id: 3,
            parent_role_id: 4,
        }
        .data(),
        json!({
            "role_id": 3,
            "parent_role_id": 4,
        }),
    );
    assert_eq!(ErrorType::BadRequest.data(), json!(null));
}
