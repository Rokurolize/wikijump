/*
 * services/membership/service/members.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::super::structs::{
    ListSiteMembers, MembershipHistoryEntry, MembershipHistoryView, PromoteSiteMember,
    PromoteSiteMemberOutput, SiteMemberListView, SiteMemberRoleView, SiteMemberView,
};
use super::{MembershipService, normalize_promotion_role_name};
use crate::error::prelude::{Error, ErrorType, OptionExt, Result, ResultExt};
use crate::models::relation::{self, Entity as RelationEntry};
use crate::models::role::{self, Entity as Role};
use crate::models::site as site_model;
use crate::models::site::Entity as Site;
use crate::models::user_role::{self, Entity as UserRole};
use crate::services::relation::{
    SiteMemberData, SiteMemberRemovalKind, SiteMemberStoredMetadata,
    relation_type_condition,
};
use crate::services::role::{
    GrantUserRoleInput, RoleService, is_staff_role_name, user_has_staff_designation,
};
use crate::services::{RelationService, ServiceContext, UserService};
use crate::types::{Reference, RelationType};
use crate::utils::normalize_slug_without_category_separator;
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, EntityTrait, FromQueryResult,
    PaginatorTrait, QueryFilter, QueryOrder, QuerySelect, Statement, Value,
};

#[derive(Debug, FromQueryResult)]
struct MemberSearchNormalizedRow {
    normalized: String,
}

#[derive(Debug, FromQueryResult)]
struct MemberSearchCountRow {
    total: i64,
}

#[derive(Debug, FromQueryResult)]
struct MemberSearchRelationRow {
    relation_id: i64,
}

const MEMBER_SEARCH_MATCHED_CTE: &str = r#"
WITH matched AS (
    SELECT r.relation_id, r.created_at
    FROM "user" AS wj
    JOIN relation AS r
      ON r.from_id = wj.user_id
     AND r.relation_type IN ('member', 'site-member')
     AND r.dest_type = 'site'
     AND r.dest_id = $1
     AND r.from_type = 'user'
     AND r.overwritten_at IS NULL
     AND r.deleted_at IS NULL
     AND ($6::BIGINT IS NULL OR r.from_id = $6)
    WHERE ($2::TEXT IS NOT NULL AND wj.slug = $2)
       OR ($3::TEXT IS NOT NULL AND wj.slug LIKE $3 ESCAPE '\')
       OR lower(normalize(wj.name, nfkc)) LIKE $4 ESCAPE '\'
    UNION ALL
    SELECT r.relation_id, r.created_at
    FROM wikidot_user AS wdu
    JOIN relation AS r
      ON r.from_id = wdu.user_id::BIGINT
     AND r.relation_type IN ('member', 'site-member')
     AND r.dest_type = 'site'
     AND r.dest_id = $1
     AND r.from_type = 'user'
     AND r.overwritten_at IS NULL
     AND r.deleted_at IS NULL
     AND ($6::BIGINT IS NULL OR r.from_id = $6)
    WHERE NOT EXISTS (
        SELECT 1
        FROM "user" AS wj_existing
        WHERE wj_existing.user_id = r.from_id
    )
      AND (
        ($2::TEXT IS NOT NULL AND wdu.slug = $2)
        OR ($3::TEXT IS NOT NULL AND wdu.slug LIKE $3 ESCAPE '\')
        OR lower(normalize(wdu.name, nfkc)) LIKE $4 ESCAPE '\'
      )
    UNION ALL
    SELECT r.relation_id, r.created_at
    FROM relation AS r
    WHERE $5::BIGINT IS NOT NULL
      AND r.from_id = $5
      AND r.relation_type IN ('member', 'site-member')
      AND r.dest_type = 'site'
      AND r.dest_id = $1
      AND r.from_type = 'user'
      AND r.overwritten_at IS NULL
      AND r.deleted_at IS NULL
      AND ($6::BIGINT IS NULL OR r.from_id = $6)
), unique_matches AS (
    SELECT DISTINCT relation_id, created_at
    FROM matched
)
"#;

fn escape_member_search_like_literal(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for ch in value.chars() {
        if matches!(ch, '\\' | '%' | '_') {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped
}

impl MembershipService {
    async fn search_member_relation_ids(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        explicit_user_id: Option<i64>,
        search: &str,
        offset: u64,
        limit: u64,
    ) -> Result<(u64, Vec<i64>)> {
        let make_error = || {
            Error::new(
                format!("failed to search members for site ID {}", site_id),
                ErrorType::SiteMembership,
            )
        };
        let txn = ctx.transaction();
        let normalized =
            MemberSearchNormalizedRow::find_by_statement(Statement::from_sql_and_values(
                txn.get_database_backend(),
                "SELECT lower(normalize($1, nfkc)) AS normalized",
                [Value::String(Some(search.to_owned()))],
            ))
            .one(txn)
            .await
            .or_raise(make_error)?
            .ok_or_raise(make_error)?
            .normalized;
        let slug = normalize_slug_without_category_separator(search);
        let slug = (!slug.is_empty()).then_some(slug);
        let slug_prefix = slug
            .as_ref()
            .map(|slug| format!("{}%", escape_member_search_like_literal(slug)));
        let display_pattern =
            format!("%{}%", escape_member_search_like_literal(&normalized));
        let search_user_id = search.parse::<i64>().ok();
        let base_values = vec![
            Value::BigInt(Some(site_id)),
            Value::String(slug),
            Value::String(slug_prefix),
            Value::String(Some(display_pattern)),
            Value::BigInt(search_user_id),
            Value::BigInt(explicit_user_id),
        ];
        let count_sql = format!(
            "{MEMBER_SEARCH_MATCHED_CTE}\nSELECT COUNT(*)::BIGINT AS total FROM unique_matches"
        );
        let count =
            MemberSearchCountRow::find_by_statement(Statement::from_sql_and_values(
                txn.get_database_backend(),
                count_sql,
                base_values.clone(),
            ))
            .one(txn)
            .await
            .or_raise(make_error)?
            .ok_or_raise(make_error)?;
        let mut page_values = base_values;
        page_values.push(Value::BigInt(Some(
            i64::try_from(offset).unwrap_or(i64::MAX),
        )));
        page_values.push(Value::BigInt(Some(i64::try_from(limit).unwrap_or(100))));
        let page_sql = format!(
            "{MEMBER_SEARCH_MATCHED_CTE}\nSELECT relation_id FROM unique_matches ORDER BY created_at ASC, relation_id ASC OFFSET $7 LIMIT $8"
        );
        let rows =
            MemberSearchRelationRow::find_by_statement(Statement::from_sql_and_values(
                txn.get_database_backend(),
                page_sql,
                page_values,
            ))
            .all(txn)
            .await
            .or_raise(make_error)?;
        Ok((
            count.total as u64,
            rows.into_iter().map(|row| row.relation_id).collect(),
        ))
    }

    pub async fn list_members(
        ctx: &ServiceContext<'_>,
        input: ListSiteMembers,
    ) -> Result<SiteMemberListView> {
        let make_error = || {
            Error::new(
                format!("failed to list members for site ID {}", input.site_id),
                ErrorType::SiteMembership,
            )
        };
        let limit = input.limit.unwrap_or(25).clamp(1, 100);
        let offset = input.offset.unwrap_or(0);
        let txn = ctx.transaction();
        let member_filter = || {
            let mut condition = Condition::all()
                .add(relation_type_condition(RelationType::SiteMember))
                .add(
                    relation::Column::DestType.eq(crate::types::RelationObjectType::Site),
                )
                .add(relation::Column::DestId.eq(input.site_id))
                .add(
                    relation::Column::FromType.eq(crate::types::RelationObjectType::User),
                )
                .add(relation::Column::OverwrittenAt.is_null())
                .add(relation::Column::DeletedAt.is_null());
            if let Some(user_id) = input.user_id {
                condition = condition.add(relation::Column::FromId.eq(user_id));
            }
            condition
        };
        let search = input
            .search
            .as_deref()
            .map(str::trim)
            .filter(|search| !search.is_empty());
        let (total, relations) = if let Some(search) = search {
            let (total, relation_ids) = Self::search_member_relation_ids(
                ctx,
                input.site_id,
                input.user_id,
                search,
                offset,
                limit,
            )
            .await?;
            let relation_rows = if relation_ids.is_empty() {
                Vec::new()
            } else {
                RelationEntry::find()
                    .filter(
                        relation::Column::RelationId.is_in(relation_ids.iter().copied()),
                    )
                    .all(txn)
                    .await
                    .or_raise(make_error)?
            };
            let mut relations_by_id = relation_rows
                .into_iter()
                .map(|relation| (relation.relation_id, relation))
                .collect::<std::collections::BTreeMap<_, _>>();
            let mut ordered = Vec::with_capacity(relation_ids.len());
            for relation_id in relation_ids {
                let Some(relation) = relations_by_id.remove(&relation_id) else {
                    return Err(make_error().into());
                };
                ordered.push(relation);
            }
            (total, ordered)
        } else {
            let total = RelationEntry::find()
                .filter(member_filter())
                .count(txn)
                .await
                .or_raise(make_error)?;
            let relations = RelationEntry::find()
                .filter(member_filter())
                .order_by_asc(relation::Column::CreatedAt)
                .order_by_asc(relation::Column::RelationId)
                .offset(offset)
                .limit(limit)
                .all(txn)
                .await
                .or_raise(make_error)?;
            (total, relations)
        };

        let user_ids = relations
            .iter()
            .map(|relation| relation.from_id)
            .collect::<std::collections::BTreeSet<_>>();
        let mut identities =
            UserService::get_public_identities_or_tombstones(ctx, &user_ids)
                .await
                .or_raise(make_error)?;
        let assignments = if user_ids.is_empty() {
            Vec::new()
        } else {
            UserRole::find()
                .filter(
                    Condition::all()
                        .add(user_role::Column::SiteId.eq(input.site_id))
                        .add(user_role::Column::UserId.is_in(user_ids.iter().copied()))
                        .add(user_role::Column::DeletedAt.is_null())
                        .add(
                            Condition::any()
                                .add(user_role::Column::ExpiresAt.is_null())
                                .add(
                                    user_role::Column::ExpiresAt.gt(crate::utils::now()),
                                ),
                        ),
                )
                .all(txn)
                .await
                .or_raise(make_error)?
        };
        let role_ids = assignments
            .iter()
            .map(|assignment| assignment.role_id)
            .collect::<std::collections::BTreeSet<_>>();
        let roles = if role_ids.is_empty() {
            Vec::new()
        } else {
            Role::find()
                .filter(
                    Condition::all()
                        .add(role::Column::RoleId.is_in(role_ids.iter().copied()))
                        .add(role::Column::DeletedAt.is_null()),
                )
                .all(txn)
                .await
                .or_raise(make_error)?
        };
        let role_names = roles
            .into_iter()
            .map(|role| (role.role_id, role.name))
            .collect::<std::collections::BTreeMap<_, _>>();
        let mut roles_by_user: std::collections::BTreeMap<i64, Vec<SiteMemberRoleView>> =
            std::collections::BTreeMap::new();
        for assignment in assignments {
            let Some(name) = role_names.get(&assignment.role_id) else {
                continue;
            };
            roles_by_user.entry(assignment.user_id).or_default().push(
                SiteMemberRoleView {
                    role_id: assignment.role_id,
                    name: name.clone(),
                    assigned_at: assignment.assigned_at,
                    expires_at: assignment.expires_at,
                },
            );
        }
        for roles in roles_by_user.values_mut() {
            roles.sort_by(|left, right| {
                left.name
                    .cmp(&right.name)
                    .then(left.role_id.cmp(&right.role_id))
            });
        }

        let mut members = Vec::with_capacity(relations.len());
        for relation in relations {
            let Some(identity) = identities.remove(&relation.from_id) else {
                return Err(make_error().into());
            };
            let metadata: SiteMemberData =
                serde_json::from_value(relation.metadata).or_raise(make_error)?;
            let member_roles = roles_by_user
                .get(&relation.from_id)
                .cloned()
                .unwrap_or_default();
            let role_name_refs: Vec<&str> =
                member_roles.iter().map(|role| role.name.as_str()).collect();
            let is_staff = user_has_staff_designation(&role_name_refs);
            members.push(SiteMemberView {
                user_id: relation.from_id,
                user_name: identity
                    .as_ref()
                    .map(|identity| identity.user_name.to_string()),
                user_slug: identity
                    .as_ref()
                    .map(|identity| identity.user_slug.to_string()),
                joined_at: relation.created_at,
                accepted: metadata.accepted,
                roles: member_roles,
                is_staff,
            });
        }

        Ok(SiteMemberListView {
            members,
            total,
            offset,
            limit,
        })
    }

    pub async fn promote_member_role(
        ctx: &ServiceContext<'_>,
        input: PromoteSiteMember,
        acting_user_id: i64,
    ) -> Result<PromoteSiteMemberOutput> {
        let normalized_role = normalize_promotion_role_name(&input.role_name)?;
        let target = if let Some(user_id) = input.user_id {
            let list = Self::list_members(
                ctx,
                ListSiteMembers {
                    site_id: input.site_id,
                    user_id: Some(user_id),
                    search: None,
                    offset: Some(0),
                    limit: Some(1),
                },
            )
            .await?;
            list.members.into_iter().next().ok_or_raise(|| {
                Error::new(
                    format!(
                        "user ID {user_id} is not an active member of site ID {}",
                        input.site_id
                    ),
                    ErrorType::UserNotFound,
                )
            })?
        } else if let Some(query) = input
            .member_query
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            let list = Self::list_members(
                ctx,
                ListSiteMembers {
                    site_id: input.site_id,
                    user_id: None,
                    search: Some(query.to_owned()),
                    offset: Some(0),
                    limit: Some(10),
                },
            )
            .await?;
            let query_lower = query.to_lowercase();
            let query_slug = normalize_slug_without_category_separator(query);
            let exact = list.members.iter().find(|member| {
                member
                    .user_slug
                    .as_deref()
                    .is_some_and(|slug| slug == query_slug || slug == query_lower)
                    || member
                        .user_name
                        .as_deref()
                        .is_some_and(|name| name.to_lowercase() == query_lower)
                    || member.user_id.to_string() == query
            });
            if let Some(member) = exact {
                member.clone()
            } else if list.members.len() == 1 {
                list.members[0].clone()
            } else if list.members.is_empty() {
                bail!(Error::new(
                    format!(
                        "no site member matched '{query}' in site ID {}",
                        input.site_id
                    ),
                    ErrorType::UserNotFound,
                ));
            } else {
                bail!(Error::new(
                    format!(
                        "multiple site members matched '{query}'; specify an exact username, slug, or user ID"
                    ),
                    ErrorType::BadRequest,
                ));
            }
        } else {
            bail!(Error::new(
                "promoting a member requires either user_id or member_query",
                ErrorType::BadRequest,
            ));
        };

        let role = if is_staff_role_name(&normalized_role) {
            RoleService::ensure_staff_role(
                ctx,
                input.site_id,
                acting_user_id,
                input.ip_address,
            )
            .await?
        } else {
            RoleService::get(
                ctx,
                input.site_id,
                Reference::Slug(std::borrow::Cow::Owned(normalized_role)),
            )
            .await?
        };

        if role.is_virtual {
            bail!(Error::new(
                format!("cannot directly assign virtual role '{}'", role.name),
                ErrorType::BadRequest,
            ));
        }

        let already_held = target
            .roles
            .iter()
            .any(|existing| existing.role_id == role.role_id);
        if !already_held {
            RoleService::grant_role_to_user(
                ctx,
                GrantUserRoleInput {
                    user_id: target.user_id,
                    role_id: role.role_id,
                    site_id: input.site_id,
                    assigning_user_id: acting_user_id,
                    expires_at: None,
                    ip_address: input.ip_address,
                },
            )
            .await?;
        }

        Ok(PromoteSiteMemberOutput {
            user_id: target.user_id,
            user_name: target.user_name,
            role_id: role.role_id,
            role_name: role.name,
            already_held,
        })
    }

    pub fn infer_removal_kind(
        explicit: Option<SiteMemberRemovalKind>,
        user_id: i64,
        ended_by_user_id: Option<i64>,
    ) -> SiteMemberRemovalKind {
        if let Some(kind) = explicit {
            return kind;
        }
        match ended_by_user_id {
            Some(actor) if actor == user_id => SiteMemberRemovalKind::Left,
            _ => SiteMemberRemovalKind::Revoked,
        }
    }

    pub async fn get_user_membership_history(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        site_id: Option<i64>,
    ) -> Result<MembershipHistoryView> {
        let relations =
            RelationService::list_site_member_history(ctx, user_id, site_id).await?;
        if relations.is_empty() {
            return Ok(MembershipHistoryView {
                user_id,
                site_id,
                entries: Vec::new(),
            });
        }

        let site_ids = relations
            .iter()
            .map(|rel| rel.dest_id)
            .collect::<std::collections::BTreeSet<_>>();
        let sites = Site::find()
            .filter(site_model::Column::SiteId.is_in(site_ids))
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load sites for membership history",
                    ErrorType::SiteMembership,
                )
            })?
            .into_iter()
            .map(|site| (site.site_id, site))
            .collect::<std::collections::BTreeMap<_, _>>();

        let mut entries = Vec::with_capacity(relations.len());
        for relation in relations {
            let Some(site) = sites.get(&relation.dest_id) else {
                continue;
            };
            let Ok(meta) =
                serde_json::from_value::<SiteMemberStoredMetadata>(relation.metadata)
            else {
                continue;
            };

            let ended_at = relation.deleted_at.or(relation.overwritten_at);
            let ended_by_user_id = relation.deleted_by.or(relation.overwritten_by);
            let is_active = ended_at.is_none();
            let ended_kind = if is_active {
                None
            } else {
                Some(Self::infer_removal_kind(
                    meta.removed_kind,
                    user_id,
                    ended_by_user_id,
                ))
            };

            entries.push(MembershipHistoryEntry {
                relation_id: relation.relation_id,
                site_id: site.site_id,
                site_slug: site.slug.clone(),
                site_name: site.name.clone(),
                user_id,
                accepted: meta.accepted,
                admitted_by_user_id: relation.created_by,
                joined_at: relation.created_at,
                ended_at,
                ended_by_user_id,
                ended_kind,
                ended_reason: meta.removed_reason,
                is_active,
            });
        }

        Ok(MembershipHistoryView {
            user_id,
            site_id,
            entries,
        })
    }
}

#[cfg(test)]
mod tests;
