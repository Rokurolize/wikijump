/*
 * services/permission/cache.rs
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

use std::borrow::Cow;

use crate::error::prelude::{OptionExt, Result, ResultExt};
use crate::error::{Error, ErrorType};
use crate::runtime::ServerState;
use crate::services::ServiceContext;
use crate::types::{Action, Resource};
use redis::{AsyncCommands, AsyncIter, Script};

pub const DEFAULT_CATEGORY_KEY: &str = "_default";
pub const SITE_NOT_SET_KEY: &str = "platform";
pub const USER_NOT_SET_KEY: &str = "anonymous";
pub const PERMISSION_CACHE_TTL_SECONDS: i64 = 300;
pub const PERMISSION_CACHE_FENCE_TTL_SECONDS: i64 = PERMISSION_CACHE_TTL_SECONDS * 2;
pub const PERMISSION_CACHE_INVALIDATION_CHANNEL: &str =
    crate::services::public_cache::PUBLIC_CONTENT_CACHE_INVALIDATION_CHANNEL;

#[derive(Debug, Clone, Copy)]
pub struct PermissionCache;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionCacheFence {
    site_version: String,
    user_version: String,
}

impl PermissionCacheFence {
    pub fn cache_key_fragment(&self) -> String {
        format!("site={},user={}", self.site_version, self.user_version)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SetUserPermissionInput {
    pub site_id: Option<i64>,
    pub user_id: Option<i64>,
    pub resource_type: Resource,
    pub resource_category_id: Option<i64>,
    pub action: Action,
    pub has_permission: bool,
}

impl PermissionCache {
    fn site_user_key(site_id: Option<i64>, user_id: Option<i64>) -> String {
        format!(
            "permission:site:{}:user:{}",
            site_id
                .map(|id| id.to_string())
                .unwrap_or(SITE_NOT_SET_KEY.to_owned()),
            user_id
                .map(|id| id.to_string())
                .unwrap_or(USER_NOT_SET_KEY.to_owned())
        )
    }

    fn site_user_permission_key(
        site_id: Option<i64>,
        user_id: Option<i64>,
        resource: Resource,
        resource_category_id: Option<i64>,
        action: Action,
        fence: &PermissionCacheFence,
    ) -> String {
        format!(
            "{}:v:{}:{}:{}",
            Self::site_user_key(site_id, user_id),
            fence.site_version,
            fence.user_version,
            Self::permission_key(resource, resource_category_id, action),
        )
    }

    fn site_version_key(site_id: i64) -> String {
        format!("permission:site:{}:version", site_id)
    }

    fn site_user_version_key(site_id: i64, user_id: Option<i64>) -> String {
        format!("{}:version", Self::site_user_key(Some(site_id), user_id))
    }

    fn permission_key(
        resource: Resource,
        resource_category_id: Option<i64>,
        action: Action,
    ) -> Cow<'static, str> {
        let category_id_str = resource_category_id
            .map(|id| id.to_string())
            .unwrap_or(DEFAULT_CATEGORY_KEY.to_owned());
        Cow::Owned(format!(
            "permission:{}:{}:{}",
            resource, category_id_str, action
        ))
    }

    pub fn is_cacheable(resource_type: Resource, action: Action) -> bool {
        matches!((resource_type, action), (_, Action::View))
    }

    pub async fn check_user_permission(
        ctx: &ServiceContext<'_>,
        site_id: Option<i64>,
        user_id: Option<i64>,
        resource_type: Resource,
        resource_category_id: Option<i64>,
        action: Action,
        fence: &PermissionCacheFence,
    ) -> Result<Option<bool>> {
        let key = Self::site_user_permission_key(
            site_id,
            user_id,
            resource_type,
            resource_category_id,
            action,
            fence,
        );

        let mut redis = ctx.redis();
        let cached_permission: Option<String> = redis.get(&key).await.or_raise(|| {
            warn!("Failed to read permission cache key '{}'", key);
            Error::new("permission cache read error", ErrorType::Permission)
        })?;

        Ok(cached_permission.map(|val| val == "1"))
    }

    pub async fn cache_fence(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: Option<i64>,
    ) -> Result<PermissionCacheFence> {
        let site_key = Self::site_version_key(site_id);
        let user_key = Self::site_user_version_key(site_id, user_id);
        let mut redis = ctx.redis();
        let (site_version, user_version): (Option<String>, Option<String>) =
            redis::pipe()
                .get(&site_key)
                .get(&user_key)
                .query_async(&mut redis)
                .await
                .or_raise(|| {
                    Error::new("permission cache fence read error", ErrorType::Permission)
                })?;

        Ok(PermissionCacheFence {
            site_version: site_version.unwrap_or_else(|| "0".to_owned()),
            user_version: user_version.unwrap_or_else(|| "0".to_owned()),
        })
    }

    pub async fn set_user_permission(
        ctx: &ServiceContext<'_>,
        site_id: Option<i64>,
        user_id: Option<i64>,
        resource_type: Resource,
        resource_category_id: Option<i64>,
        action: Action,
        has_permission: bool,
    ) -> Result<()> {
        let input = SetUserPermissionInput {
            site_id,
            user_id,
            resource_type,
            resource_category_id,
            action,
            has_permission,
        };
        let site_id_value = site_id.ok_or_raise(|| {
            Error::new(
                "permission cache write requires a site ID",
                ErrorType::Permission,
            )
        })?;
        let fence = Self::cache_fence(ctx, site_id_value, user_id).await?;
        Self::set_user_permission_if_fence_current(ctx, input, &fence).await?;

        Ok(())
    }

    pub async fn set_user_permission_if_fence_current(
        ctx: &ServiceContext<'_>,
        input: SetUserPermissionInput,
        fence: &PermissionCacheFence,
    ) -> Result<bool> {
        let SetUserPermissionInput {
            site_id,
            user_id,
            resource_type,
            resource_category_id,
            action,
            has_permission,
        } = input;
        let site_id_value = site_id.ok_or_raise(|| {
            Error::new(
                "permission cache write requires a site ID",
                ErrorType::Permission,
            )
        })?;
        let key = Self::site_user_permission_key(
            site_id,
            user_id,
            resource_type,
            resource_category_id,
            action,
            fence,
        );
        let site_version_key = Self::site_version_key(site_id_value);
        let user_version_key = Self::site_user_version_key(site_id_value, user_id);

        let mut redis = ctx.redis();
        let set: i64 = Script::new(
            r#"
            local site_version = redis.call('GET', KEYS[1]) or '0'
            local user_version = redis.call('GET', KEYS[2]) or '0'
            if site_version == ARGV[1] and user_version == ARGV[2] then
                redis.call('SETEX', KEYS[3], ARGV[3], ARGV[4])
                return 1
            end
            return 0
            "#,
        )
        .key(&site_version_key)
        .key(&user_version_key)
        .key(&key)
        .arg(&fence.site_version)
        .arg(&fence.user_version)
        .arg(PERMISSION_CACHE_TTL_SECONDS)
        .arg(if has_permission { "1" } else { "0" })
        .invoke_async(&mut redis)
        .await
        .or_raise(|| {
            warn!("Failed to write permission cache key '{}'", key);
            Error::new("permission cache write error", ErrorType::Permission)
        })?;

        Ok(set == 1)
    }

    pub fn defer_invalidate_user(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
    ) -> Result<()> {
        ctx.defer_permission_cache_invalidate_user(site_id, user_id)
    }

    pub fn defer_invalidate_site(ctx: &ServiceContext<'_>, site_id: i64) -> Result<()> {
        ctx.defer_permission_cache_invalidate_site(site_id)
    }

    pub async fn invalidate_user(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
    ) -> Result<()> {
        Self::invalidate_user_for_state(&ctx.state(), site_id, user_id).await
    }

    pub(crate) async fn invalidate_user_for_state(
        state: &ServerState,
        site_id: i64,
        user_id: i64,
    ) -> Result<()> {
        let mut redis = state.redis.clone();
        let pattern = format!("{}:*", Self::site_user_key(Some(site_id), Some(user_id)));
        let version_key = Self::site_user_version_key(site_id, Some(user_id));
        let make_error = || {
            Error::new(
                format!(
                    "Failed to invalidate permission cache for user {} on site {}",
                    user_id, site_id,
                ),
                ErrorType::Permission,
            )
        };

        let _: i64 = Script::new(
            r#"
            local version = redis.call('INCR', KEYS[1])
            redis.call('EXPIRE', KEYS[1], ARGV[1])
            local payload = '{"type":"user-permission","site_id":' .. ARGV[3] .. ',"user_id":' .. ARGV[4] .. ',"version":"' .. version .. '"}'
            redis.call('PUBLISH', ARGV[2], payload)
            return version
            "#,
        )
        .key(&version_key)
        .arg(PERMISSION_CACHE_FENCE_TTL_SECONDS)
        .arg(PERMISSION_CACHE_INVALIDATION_CHANNEL)
        .arg(site_id)
        .arg(user_id)
        .invoke_async(&mut redis)
        .await
        .or_raise(make_error)?;

        let mut iter: AsyncIter<String> =
            redis.scan_match(&pattern).await.or_raise(make_error)?;
        let mut keys = Vec::new();
        while let Some(key) = iter.next_item().await {
            keys.push(key.or_raise(make_error)?);
        }
        drop(iter);
        keys.retain(|key| !key.ends_with(":version"));

        if keys.is_empty() {
            debug!(
                "No permission cache entries to invalidate for user {} on site {}",
                user_id, site_id
            );
            return Ok(());
        }

        let _: usize = redis.del(keys).await.or_raise(make_error)?;
        Ok(())
    }

    pub async fn invalidate_site(ctx: &ServiceContext<'_>, site_id: i64) -> Result<()> {
        Self::invalidate_site_for_state(&ctx.state(), site_id).await
    }

    pub(crate) async fn invalidate_site_for_state(
        state: &ServerState,
        site_id: i64,
    ) -> Result<()> {
        let mut redis = state.redis.clone();
        let pattern = format!("permission:site:{}:*", site_id);
        let version_key = Self::site_version_key(site_id);
        let anonymous_user_version_key = Self::site_user_version_key(site_id, None);
        let make_error = || {
            Error::new(
                format!("Failed to invalidate permission cache for site {}", site_id),
                ErrorType::Permission,
            )
        };

        let _: i64 = Script::new(
            r#"
            local site_version = redis.call('INCR', KEYS[1])
            redis.call('EXPIRE', KEYS[1], ARGV[1])
            local user_version = redis.call('GET', KEYS[2]) or '0'
            local payload = '{"type":"anonymous-permission","site_id":' .. ARGV[3] .. ',"site_version":"' .. site_version .. '","user_version":"' .. user_version .. '"}'
            redis.call('PUBLISH', ARGV[2], payload)
            return site_version
            "#,
        )
        .key(&version_key)
        .key(&anonymous_user_version_key)
        .arg(PERMISSION_CACHE_FENCE_TTL_SECONDS)
        .arg(PERMISSION_CACHE_INVALIDATION_CHANNEL)
        .arg(site_id)
        .invoke_async(&mut redis)
        .await
        .or_raise(make_error)?;

        let mut iter: AsyncIter<String> =
            redis.scan_match(&pattern).await.or_raise(make_error)?;
        let mut keys = Vec::new();
        while let Some(key) = iter.next_item().await {
            keys.push(key.or_raise(make_error)?);
        }
        drop(iter);
        keys.retain(|key| !key.ends_with(":version"));

        if keys.is_empty() {
            debug!(
                "No permission cache entries to invalidate for site {}",
                site_id
            );
            return Ok(());
        }

        let _: usize = redis.del(keys).await.or_raise(make_error)?;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::user::test_support::Script;

    const OFFLINE: &[u8] = b"-ERR offline\r\n";
    const NIL: &[u8] = b"$-1\r\n";
    const ALLOWED: &[u8] = b"+1\r\n";
    const DENIED: &[u8] = b"+0\r\n";
    const LAST_PAGE_WITH_ENTRY: &[u8] =
        b"*2\r\n$1\r\n0\r\n*2\r\n+entry\r\n+a:version\r\n";
    const LAST_PAGE_WITH_VERSION: &[u8] = b"*2\r\n$1\r\n0\r\n*1\r\n+a:version\r\n";
    const EMPTY_FIRST_PAGE: &[u8] = b"*2\r\n$1\r\n7\r\n*0\r\n";

    fn fence() -> PermissionCacheFence {
        PermissionCacheFence {
            site_version: str!("3"),
            user_version: str!("4"),
        }
    }

    fn granted_view(site_id: Option<i64>) -> SetUserPermissionInput {
        SetUserPermissionInput {
            site_id,
            user_id: Some(42),
            resource_type: Resource::Page,
            resource_category_id: Some(5),
            action: Action::View,
            has_permission: true,
        }
    }

    #[tokio::test]
    async fn cached_decisions_are_read_under_the_key_of_their_exact_scope() {
        for (site_id, user_id, category_id, reply, expected, key) in [
            (
                Some(1),
                Some(42),
                Some(5),
                ALLOWED,
                Some(true),
                "permission:site:1:user:42:v:3:4:permission:page:5:view",
            ),
            (
                Some(1),
                None,
                None,
                DENIED,
                Some(false),
                "permission:site:1:user:anonymous:v:3:4:permission:page:_default:view",
            ),
            (
                None,
                Some(42),
                None,
                NIL,
                None,
                "permission:site:platform:user:42:v:3:4:permission:page:_default:view",
            ),
        ] {
            let script = Script::default().redis(&[reply]);
            let (cached, _) = script
                .run(async |ctx| {
                    PermissionCache::check_user_permission(
                        ctx,
                        site_id,
                        user_id,
                        Resource::Page,
                        category_id,
                        Action::View,
                        &fence(),
                    )
                    .await
                })
                .await;
            assert_eq!(cached.unwrap(), expected, "{key}");
            assert_eq!(script.redis_commands(), [format!("GET {key}")]);
        }
    }

    #[tokio::test]
    async fn fence_versions_start_at_zero_and_are_read_per_site_and_user() {
        let script = Script::default().redis(&[b"+3\r\n", b"+4\r\n", NIL]);
        let (fences, _) = script
            .run(async |ctx| {
                let bumped = PermissionCache::cache_fence(ctx, 1, Some(42)).await;
                let unset = PermissionCache::cache_fence(ctx, 1, None).await;
                (bumped.unwrap(), unset.unwrap())
            })
            .await;
        assert_eq!(fences.0, fence());
        assert_eq!(fences.1.cache_key_fragment(), "site=0,user=0");
        assert_eq!(
            script.redis_commands(),
            [
                "GET permission:site:1:version",
                "GET permission:site:1:user:42:version",
                "GET permission:site:1:version",
                "GET permission:site:1:user:anonymous:version",
            ],
        );
    }

    #[tokio::test]
    async fn a_write_reports_whether_its_fence_was_still_current() {
        for (reply, expected) in [(b":1\r\n", true), (b":0\r\n", false)] {
            let script = Script::default().redis(&[reply]);
            let (stored, _) = script
                .run(async |ctx| {
                    PermissionCache::set_user_permission_if_fence_current(
                        ctx,
                        granted_view(Some(1)),
                        &fence(),
                    )
                    .await
                })
                .await;
            assert_eq!(stored.unwrap(), expected);
            let commands = script.redis_commands();
            assert_eq!(commands.len(), 1);
            assert!(commands[0].starts_with("EVALSHA "));
            assert!(commands[0].ends_with(
                " 3 permission:site:1:version permission:site:1:user:42:version \
                 permission:site:1:user:42:v:3:4:permission:page:5:view 3 4 300 1"
            ));
        }
    }

    #[tokio::test]
    async fn an_unfenced_write_reads_the_current_fence_first() {
        let script = Script::default().redis(&[b"+8\r\n", b"+9\r\n", b":1\r\n"]);
        let (stored, _) = script
            .run(async |ctx| {
                PermissionCache::set_user_permission(
                    ctx,
                    Some(1),
                    None,
                    Resource::Site,
                    None,
                    Action::View,
                    false,
                )
                .await
            })
            .await;
        stored.unwrap();
        let commands = script.redis_commands();
        assert_eq!(
            commands[..2],
            [
                "GET permission:site:1:version",
                "GET permission:site:1:user:anonymous:version",
            ],
        );
        assert!(commands[2].ends_with(
            " permission:site:1:user:anonymous:v:8:9:permission:site:_default:view \
             8 9 300 0"
        ));
    }

    #[tokio::test]
    async fn writes_without_a_site_are_refused_before_reaching_redis() {
        let script = Script::default();
        let (outputs, _) = script
            .run(async |ctx| {
                let unfenced = PermissionCache::set_user_permission(
                    ctx,
                    None,
                    Some(42),
                    Resource::Page,
                    None,
                    Action::View,
                    true,
                )
                .await;
                let fenced = PermissionCache::set_user_permission_if_fence_current(
                    ctx,
                    granted_view(None),
                    &fence(),
                )
                .await;
                (unfenced, fenced)
            })
            .await;
        for error in [outputs.0.unwrap_err(), outputs.1.unwrap_err()] {
            assert_eq!(error.error_type, ErrorType::Permission);
            assert_eq!(error.message, "permission cache write requires a site ID");
        }
        assert!(script.redis_commands().is_empty());
    }

    #[tokio::test]
    async fn redis_failures_are_errors_instead_of_decisions() {
        let (errors, _) = Script::default()
            .redis(&[OFFLINE])
            .run(async |ctx| {
                let read = PermissionCache::check_user_permission(
                    ctx,
                    Some(1),
                    Some(42),
                    Resource::Page,
                    None,
                    Action::View,
                    &fence(),
                )
                .await;
                let fence_read = PermissionCache::cache_fence(ctx, 1, Some(42)).await;
                let write = PermissionCache::set_user_permission_if_fence_current(
                    ctx,
                    granted_view(Some(1)),
                    &fence(),
                )
                .await;
                [
                    read.unwrap_err(),
                    fence_read.unwrap_err(),
                    write.unwrap_err(),
                ]
            })
            .await;
        let messages = errors.each_ref().map(|error| error.message.as_str());
        assert_eq!(
            messages,
            [
                "permission cache read error",
                "permission cache fence read error",
                "permission cache write error",
            ],
        );
        for error in errors {
            assert_eq!(error.error_type, ErrorType::Permission);
        }
    }

    #[tokio::test]
    async fn invalidation_bumps_the_version_and_deletes_only_cached_decisions() {
        let script =
            Script::default().redis(&[b":5\r\n", LAST_PAGE_WITH_ENTRY, b":1\r\n"]);
        let (output, _) = script
            .run(async |ctx| PermissionCache::invalidate_user(ctx, 1, 42).await)
            .await;
        output.unwrap();
        let commands = script.redis_commands();
        assert!(commands[0].starts_with("EVALSHA "));
        assert!(commands[0].ends_with(&format!(
            " 1 permission:site:1:user:42:version {PERMISSION_CACHE_FENCE_TTL_SECONDS} \
             {PERMISSION_CACHE_INVALIDATION_CHANNEL} 1 42"
        )));
        assert_eq!(
            commands[1..],
            ["SCAN 0 MATCH permission:site:1:user:42:*", "DEL entry"],
        );

        let script =
            Script::default().redis(&[b":5\r\n", LAST_PAGE_WITH_ENTRY, b":1\r\n"]);
        let (output, _) = script
            .run(async |ctx| PermissionCache::invalidate_site(ctx, 1).await)
            .await;
        output.unwrap();
        let commands = script.redis_commands();
        assert!(commands[0].ends_with(&format!(
            " 2 permission:site:1:version permission:site:1:user:anonymous:version \
             {PERMISSION_CACHE_FENCE_TTL_SECONDS} \
             {PERMISSION_CACHE_INVALIDATION_CHANNEL} 1"
        )));
        assert_eq!(
            commands[1..],
            ["SCAN 0 MATCH permission:site:1:*", "DEL entry"],
        );
    }

    #[tokio::test]
    async fn invalidation_never_deletes_the_version_keys() {
        let script = Script::default().redis(&[
            b":5\r\n",
            LAST_PAGE_WITH_VERSION,
            b":6\r\n",
            LAST_PAGE_WITH_VERSION,
        ]);
        let (outputs, _) = script
            .run(async |ctx| {
                let user = PermissionCache::invalidate_user(ctx, 1, 42).await;
                (user, PermissionCache::invalidate_site(ctx, 1).await)
            })
            .await;
        outputs.0.unwrap();
        outputs.1.unwrap();
        let commands = script.redis_commands();
        assert_eq!(commands.len(), 4);
        assert!(!commands.iter().any(|command| command.starts_with("DEL")));
    }

    #[tokio::test]
    async fn invalidation_reports_a_failure_of_any_redis_command() {
        let steps: [(&str, &[&'static [u8]]); 4] = [
            ("version bump", &[OFFLINE]),
            ("scan", &[b":5\r\n", OFFLINE]),
            ("next scan page", &[b":5\r\n", EMPTY_FIRST_PAGE, OFFLINE]),
            ("delete", &[b":5\r\n", LAST_PAGE_WITH_ENTRY, OFFLINE]),
        ];
        for (step, replies) in steps {
            let script = Script::default().redis(replies);
            let (user, _) = script
                .run(async |ctx| PermissionCache::invalidate_user(ctx, 1, 42).await)
                .await;
            let (site, _) = script
                .run(async |ctx| PermissionCache::invalidate_site(ctx, 1).await)
                .await;
            for error in [user.unwrap_err(), site.unwrap_err()] {
                assert_eq!(error.error_type, ErrorType::Permission, "{step}");
            }
            assert_eq!(script.redis_commands().len(), 2 * replies.len(), "{step}");
        }
    }

    #[test]
    fn permission_cache_fence_fragment_distinguishes_versions() {
        let baseline = PermissionCacheFence {
            site_version: "1".to_owned(),
            user_version: "2".to_owned(),
        };
        let other_user = PermissionCacheFence {
            site_version: "1".to_owned(),
            user_version: "3".to_owned(),
        };
        let other_site = PermissionCacheFence {
            site_version: "9".to_owned(),
            user_version: "2".to_owned(),
        };

        assert_ne!(
            baseline.cache_key_fragment(),
            other_user.cache_key_fragment(),
            "a changed user fence version must change the key fragment"
        );
        assert_ne!(
            baseline.cache_key_fragment(),
            other_site.cache_key_fragment(),
            "a changed site fence version must change the key fragment"
        );
    }
}
