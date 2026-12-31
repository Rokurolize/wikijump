/*
 * services/tag/service.rs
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

use super::migration::{
    DEFAULT_MIGRATION_PREVIEW_LIMIT, MAX_MIGRATION_PREVIEW_LIMIT,
    TagMigrationExecuteInput, TagMigrationExecuteResult, TagMigrationOperation,
    TagMigrationPagePreview, TagMigrationPreview, TagMigrationPreviewInput,
    apply_migration_operations, catalog_tag_names, format_migration_comment,
    plan_catalog_migration, validate_migration_operations,
};
use super::rules::{
    CreateSiteTagRule, DeleteSiteTagRule, SiteTagRuleDefinition, TagRuleType,
    UpdateSiteTagRule, evaluate_site_tag_rules, normalize_rule_name, normalize_rule_tags,
    validate_rule_spec,
};
use super::structs::{
    AddTagRelation, CreateSiteTag, DeleteSiteTag, RemoveTagRelation,
    TagApplicationCheckInput, TagApplicationCheckResult, TagDefinition, TagRelation,
    TagRelationRule, TagRelationType, TagRuleSnapshot, TagViolation, UpdateSiteTag,
};
use super::validation::{
    check_tag_graph_satisfiability, evaluate_tag_application, filter_recommendable_tags,
    normalize_tag_name, validate_description_wikitext, validate_relation_note,
    validate_time_lock_window,
};
use crate::constants::ADMIN_USER_ID;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::{
    page, page_revision, role, site_tag, site_tag_relation, site_tag_role_lock,
    site_tag_rule, user_role,
};
use crate::services::permission::{CheckPermissionContext, PermissionService};
use crate::services::{ServiceContext, SiteService};
use crate::types::{Action, Maybe, PageRevisionType, Permission, Reference, Resource};
use crate::utils::split_category;
use sea_orm::sea_query::{Expr, ExprTrait, PgFunc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, ConnectionTrait, DatabaseBackend,
    EntityTrait, FromQueryResult, IntoActiveModel, PaginatorTrait, QueryFilter,
    QueryOrder, QuerySelect, Set, Statement, Value,
};
use std::collections::{BTreeSet, HashMap};
use std::str::FromStr;
use time::OffsetDateTime;

#[derive(Debug)]
pub struct TagService;

impl TagService {
    /// Create a first-class site tag independent of page application.
    pub async fn create(
        ctx: &ServiceContext<'_>,
        input: CreateSiteTag,
        actor_user_id: Option<i64>,
    ) -> Result<TagDefinition> {
        let name = normalize_tag_name(&input.name)?;
        let description_wikitext = input.description_wikitext.unwrap_or_default();
        validate_description_wikitext(&description_wikitext)?;
        validate_time_lock_window(input.lock_start_at, input.lock_end_at)?;

        let locked_role_ids = Self::validate_role_ids_for_site(
            ctx,
            input.site_id,
            input.locked_role_ids.unwrap_or_default(),
        )
        .await?;

        let existing = site_tag::Entity::find()
            .filter(site_tag::Column::SiteId.eq(input.site_id))
            .filter(site_tag::Column::Name.eq(name.clone()))
            .one(ctx.transaction())
            .await
            .or_raise(Self::make_error)?;
        if existing.is_some() {
            return Err(Error::new(
                format!("tag '{name}' already exists on site {}", input.site_id),
                ErrorType::Page,
            )
            .into());
        }

        let now = OffsetDateTime::now_utc();
        let inserted = site_tag::ActiveModel {
            site_id: Set(input.site_id),
            name: Set(name),
            description_wikitext: Set(description_wikitext),
            lock_start_at: Set(input.lock_start_at),
            lock_end_at: Set(input.lock_end_at),
            created_by: Set(actor_user_id),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        }
        .insert(ctx.transaction())
        .await
        .or_raise(Self::make_error)?;

        Self::replace_role_locks(ctx, inserted.site_tag_id, &locked_role_ids, now)
            .await?;

        Ok(Self::model_to_definition(
            inserted,
            locked_role_ids,
            Some(0),
        ))
    }

    /// Fetch a first-class tag definition by name, including live usage count.
    pub async fn get(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        raw_name: &str,
    ) -> Result<Option<TagDefinition>> {
        let name = normalize_tag_name(raw_name)?;
        let Some(model) = site_tag::Entity::find()
            .filter(site_tag::Column::SiteId.eq(site_id))
            .filter(site_tag::Column::Name.eq(name))
            .one(ctx.transaction())
            .await
            .or_raise(Self::make_error)?
        else {
            return Ok(None);
        };

        let role_locks = Self::load_role_locks_map(ctx, &[model.site_tag_id]).await?;
        let locked_role_ids = role_locks
            .get(&model.site_tag_id)
            .cloned()
            .unwrap_or_default();
        let usage_count = Self::count_tag_usage(ctx, site_id, &model.name).await?;

        Ok(Some(Self::model_to_definition(
            model,
            locked_role_ids,
            Some(usage_count),
        )))
    }

    /// List all defined first-class tags for a site in alphabetical order.
    pub async fn list(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<Vec<TagDefinition>> {
        let models = site_tag::Entity::find()
            .filter(site_tag::Column::SiteId.eq(site_id))
            .order_by_asc(site_tag::Column::Name)
            .all(ctx.transaction())
            .await
            .or_raise(Self::make_error)?;
        if models.is_empty() {
            return Ok(Vec::new());
        }

        let tag_ids: Vec<i64> = models.iter().map(|m| m.site_tag_id).collect();
        let role_locks = Self::load_role_locks_map(ctx, &tag_ids).await?;

        Ok(models
            .into_iter()
            .map(|model| {
                let locked_role_ids = role_locks
                    .get(&model.site_tag_id)
                    .cloned()
                    .unwrap_or_default();
                Self::model_to_definition(model, locked_role_ids, None)
            })
            .collect())
    }

    /// List defined tags that the given user is allowed to apply right now.
    pub async fn list_applicable(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_role_ids: &[i64],
        can_override_locks: bool,
        now: OffsetDateTime,
    ) -> Result<Vec<TagDefinition>> {
        let all = Self::list(ctx, site_id).await?;
        Ok(
            filter_recommendable_tags(&all, user_role_ids, can_override_locks, now)
                .into_iter()
                .cloned()
                .collect(),
        )
    }

    /// List defined tags that the specified user (or anonymous viewer) can apply
    /// right now on `site_id`, resolving active site roles and staff override status.
    pub async fn list_applicable_for_user(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: Option<i64>,
    ) -> Result<Vec<TagDefinition>> {
        let now = OffsetDateTime::now_utc();
        let user_role_ids = match user_id {
            Some(uid) => {
                Self::active_user_role_ids_for_site(ctx, site_id, uid, now).await?
            }
            None => Vec::new(),
        };
        let can_override_locks =
            Self::user_can_override_tag_locks(ctx, site_id, user_id).await?;
        Self::list_applicable(ctx, site_id, &user_role_ids, can_override_locks, now).await
    }

    /// Enforce site tag policies (ad-hoc tag creation, role locks, time locks, and
    /// hard inter-tag requirements/conflicts) when an actor creates or edits a page's tags.
    pub async fn enforce_for_page_actor(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        actor_user_id: i64,
        current_tags: &[String],
        proposed_tags: &[String],
    ) -> Result<()> {
        let site = SiteService::get(ctx, Reference::Id(site_id)).await?;
        let definitions = Self::list(ctx, site_id).await?;
        let relations = Self::list_relations(ctx, site_id).await?;
        if site.allow_ad_hoc_tags && definitions.is_empty() && relations.is_empty() {
            return Ok(());
        }

        let now = OffsetDateTime::now_utc();
        let user_role_ids =
            Self::active_user_role_ids_for_site(ctx, site_id, actor_user_id, now).await?;
        let can_override_locks =
            Self::user_can_override_tag_locks(ctx, site_id, Some(actor_user_id)).await?;

        let defined_map: HashMap<String, TagRuleSnapshot> = definitions
            .into_iter()
            .map(|def| {
                (
                    def.name.clone(),
                    TagRuleSnapshot {
                        name: def.name,
                        description_wikitext: def.description_wikitext,
                        lock_start_at: def.lock_start_at,
                        lock_end_at: def.lock_end_at,
                        locked_role_ids: def.locked_role_ids,
                    },
                )
            })
            .collect();

        let relation_rules: Vec<TagRelationRule> = relations
            .into_iter()
            .map(|rel| TagRelationRule {
                source_tag: rel.source_tag_name,
                target_tag: rel.target_tag_name,
                relation_type: rel.relation_type,
                note: rel.note,
            })
            .collect();

        let result = evaluate_tag_application(
            site.allow_ad_hoc_tags,
            &defined_map,
            &relation_rules,
            current_tags,
            proposed_tags,
            &user_role_ids,
            can_override_locks,
            now,
        );
        if result.allowed {
            Ok(())
        } else {
            Err(Self::format_tag_violation_error(&result.violations).into())
        }
    }

    /// Format tag application violations into an actionable `Error`.
    pub fn format_tag_violation_error(violations: &[TagViolation]) -> Error {
        let is_permission = violations.iter().any(|violation| {
            matches!(
                violation,
                TagViolation::RoleLocked { .. } | TagViolation::TimeLocked { .. }
            )
        });
        let details = violations
            .iter()
            .map(|violation| match violation {
                TagViolation::AdHocTagDisallowed { tag } => {
                    format!("tag '{tag}' is not defined on this site")
                }
                TagViolation::RoleLocked { tag, .. } => {
                    format!("tag '{tag}' is locked to specific roles")
                }
                TagViolation::TimeLocked { tag, .. } => {
                    format!("tag '{tag}' is outside its allowed time window")
                }
                TagViolation::MissingRequiredTag {
                    tag, required_tag, ..
                } => format!("tag '{tag}' requires tag '{required_tag}'"),
                TagViolation::ConflictingTags {
                    tag,
                    conflicting_tag,
                    ..
                } => format!("tag '{tag}' conflicts with tag '{conflicting_tag}'"),
                TagViolation::RuleViolated {
                    rule_name, message, ..
                } => format!("[{rule_name}] {message}"),
            })
            .collect::<Vec<_>>()
            .join("; ");
        let error_type = if is_permission {
            ErrorType::PermissionDenied
        } else {
            ErrorType::BadRequest
        };
        Error::new(format!("tag update rejected: {details}"), error_type)
    }

    async fn active_user_role_ids_for_site(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
        now: OffsetDateTime,
    ) -> Result<Vec<i64>> {
        let rows = user_role::Entity::find()
            .filter(
                Condition::all()
                    .add(user_role::Column::SiteId.eq(site_id))
                    .add(user_role::Column::UserId.eq(user_id))
                    .add(user_role::Column::DeletedAt.is_null())
                    .add(
                        Condition::any()
                            .add(user_role::Column::ExpiresAt.is_null())
                            .add(user_role::Column::ExpiresAt.gt(now)),
                    ),
            )
            .all(ctx.transaction())
            .await
            .or_raise(Self::make_error)?;
        Ok(rows.into_iter().map(|row| row.role_id).collect())
    }

    async fn user_can_override_tag_locks(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: Option<i64>,
    ) -> Result<bool> {
        if user_id == Some(ADMIN_USER_ID) {
            return Ok(true);
        }
        PermissionService::check_user_can(
            ctx,
            &CheckPermissionContext {
                user_id,
                site_id,
                page_reference: None,
            },
            Permission {
                resource_type: Resource::Site,
                resource_category: None,
                action: Action::Edit,
            },
        )
        .await
        .or_raise(Self::make_error)
    }

    /// Update description, time-lock bounds, or role-lock list on a site tag.
    pub async fn update(
        ctx: &ServiceContext<'_>,
        input: UpdateSiteTag,
    ) -> Result<TagDefinition> {
        let model = Self::find_tag_target(
            ctx,
            input.site_id,
            input.site_tag_id,
            input.name.as_deref(),
        )
        .await?;
        let next_start = match input.lock_start_at {
            Maybe::Set(value) => value.map(OffsetDateTime::from),
            Maybe::Unset => model.lock_start_at,
        };
        let next_end = match input.lock_end_at {
            Maybe::Set(value) => value.map(OffsetDateTime::from),
            Maybe::Unset => model.lock_end_at,
        };
        validate_time_lock_window(next_start, next_end)?;

        let now = OffsetDateTime::now_utc();
        let site_tag_id = model.site_tag_id;
        let mut active = model.into_active_model();
        if let Maybe::Set(description) = input.description_wikitext {
            validate_description_wikitext(&description)?;
            active.description_wikitext = Set(description);
        }
        active.lock_start_at = Set(next_start);
        active.lock_end_at = Set(next_end);
        active.updated_at = Set(now);
        let updated = active
            .update(ctx.transaction())
            .await
            .or_raise(Self::make_error)?;

        let locked_role_ids = match input.locked_role_ids {
            Maybe::Set(role_ids) => {
                let validated =
                    Self::validate_role_ids_for_site(ctx, input.site_id, role_ids)
                        .await?;
                Self::replace_role_locks(ctx, site_tag_id, &validated, now).await?;
                validated
            }
            Maybe::Unset => Self::load_role_locks_map(ctx, &[site_tag_id])
                .await?
                .remove(&site_tag_id)
                .unwrap_or_default(),
        };

        Ok(Self::model_to_definition(updated, locked_role_ids, None))
    }

    /// Delete a first-class site tag definition (cascades its role locks and relations).
    pub async fn delete(ctx: &ServiceContext<'_>, input: DeleteSiteTag) -> Result<()> {
        let model = Self::find_tag_target(
            ctx,
            input.site_id,
            input.site_tag_id,
            input.name.as_deref(),
        )
        .await?;
        site_tag::Entity::delete_by_id(model.site_tag_id)
            .exec(ctx.transaction())
            .await
            .or_raise(Self::make_error)?;
        Ok(())
    }

    /// Add an inter-tag relationship after statically verifying graph satisfiability.
    pub async fn add_relation(
        ctx: &ServiceContext<'_>,
        input: AddTagRelation,
    ) -> Result<TagRelation> {
        let source_name = normalize_tag_name(&input.source_tag)?;
        let target_name = normalize_tag_name(&input.target_tag)?;
        let note = input.note.unwrap_or_default();
        validate_relation_note(&note)?;

        if source_name == target_name {
            return Err(Error::new(
                format!("tag '{source_name}' cannot form a relation with itself"),
                ErrorType::Page,
            )
            .into());
        }

        let source =
            Self::find_tag_target(ctx, input.site_id, None, Some(&source_name)).await?;
        let target =
            Self::find_tag_target(ctx, input.site_id, None, Some(&target_name)).await?;

        let existing_relations = Self::list_relations(ctx, input.site_id).await?;
        let mut graph: Vec<(String, String, TagRelationType)> = existing_relations
            .iter()
            .map(|r| {
                (
                    r.source_tag_name.clone(),
                    r.target_tag_name.clone(),
                    r.relation_type,
                )
            })
            .collect();
        graph.push((
            source.name.clone(),
            target.name.clone(),
            input.relation_type,
        ));

        if let Err(consistency_errors) = check_tag_graph_satisfiability(&graph) {
            return Err(Error::new(
                format!(
                    "inter-tag relation makes tag graph unsatisfiable: {consistency_errors:?}"
                ),
                ErrorType::Page,
            )
            .into());
        }

        let now = OffsetDateTime::now_utc();
        let inserted = site_tag_relation::ActiveModel {
            site_id: Set(input.site_id),
            source_tag_id: Set(source.site_tag_id),
            target_tag_id: Set(target.site_tag_id),
            relation_type: Set(input.relation_type.as_str().to_owned()),
            note: Set(note),
            created_at: Set(now),
            ..Default::default()
        }
        .insert(ctx.transaction())
        .await
        .or_raise(Self::make_error)?;

        Ok(TagRelation {
            site_tag_relation_id: inserted.site_tag_relation_id,
            site_id: inserted.site_id,
            source_tag_id: source.site_tag_id,
            source_tag_name: source.name,
            target_tag_id: target.site_tag_id,
            target_tag_name: target.name,
            relation_type: input.relation_type,
            note: inserted.note,
            created_at: inserted.created_at,
        })
    }

    /// List all inter-tag relationships configured on a site.
    pub async fn list_relations(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<Vec<TagRelation>> {
        let relations = site_tag_relation::Entity::find()
            .filter(site_tag_relation::Column::SiteId.eq(site_id))
            .order_by_asc(site_tag_relation::Column::SiteTagRelationId)
            .all(ctx.transaction())
            .await
            .or_raise(Self::make_error)?;
        if relations.is_empty() {
            return Ok(Vec::new());
        }

        let tags = site_tag::Entity::find()
            .filter(site_tag::Column::SiteId.eq(site_id))
            .all(ctx.transaction())
            .await
            .or_raise(Self::make_error)?;
        let name_by_id: HashMap<i64, String> =
            tags.into_iter().map(|t| (t.site_tag_id, t.name)).collect();

        let mut output = Vec::with_capacity(relations.len());
        for rel in relations {
            let relation_type =
                TagRelationType::from_str(&rel.relation_type).map_err(|()| {
                    Error::new(
                        format!(
                            "invalid stored tag relation type '{}'",
                            rel.relation_type
                        ),
                        ErrorType::Page,
                    )
                })?;
            let (Some(source_name), Some(target_name)) = (
                name_by_id.get(&rel.source_tag_id),
                name_by_id.get(&rel.target_tag_id),
            ) else {
                continue;
            };
            output.push(TagRelation {
                site_tag_relation_id: rel.site_tag_relation_id,
                site_id: rel.site_id,
                source_tag_id: rel.source_tag_id,
                source_tag_name: source_name.clone(),
                target_tag_id: rel.target_tag_id,
                target_tag_name: target_name.clone(),
                relation_type,
                note: rel.note,
                created_at: rel.created_at,
            });
        }
        Ok(output)
    }

    /// Remove an inter-tag relationship by ID within a site.
    pub async fn remove_relation(
        ctx: &ServiceContext<'_>,
        input: RemoveTagRelation,
    ) -> Result<()> {
        let deleted = site_tag_relation::Entity::delete_many()
            .filter(site_tag_relation::Column::SiteId.eq(input.site_id))
            .filter(
                site_tag_relation::Column::SiteTagRelationId
                    .eq(input.site_tag_relation_id),
            )
            .exec(ctx.transaction())
            .await
            .or_raise(Self::make_error)?;
        if deleted.rows_affected == 0 {
            return Err(Error::new(
                format!(
                    "tag relation {} not found on site {}",
                    input.site_tag_relation_id, input.site_id
                ),
                ErrorType::Page,
            )
            .into());
        }
        Ok(())
    }

    /// Evaluate whether a proposed set of tags can be applied to a page under
    /// the site's ad-hoc tag policy, role locks, time locks, and inter-tag
    /// relationships.
    pub async fn check_tag_application(
        ctx: &ServiceContext<'_>,
        input: TagApplicationCheckInput,
    ) -> Result<TagApplicationCheckResult> {
        let site = SiteService::get(ctx, Reference::Id(input.site_id)).await?;
        let definitions = Self::list(ctx, input.site_id).await?;
        let relations = Self::list_relations(ctx, input.site_id).await?;

        let defined_map: HashMap<String, TagRuleSnapshot> = definitions
            .into_iter()
            .map(|def| {
                (
                    def.name.clone(),
                    TagRuleSnapshot {
                        name: def.name,
                        description_wikitext: def.description_wikitext,
                        lock_start_at: def.lock_start_at,
                        lock_end_at: def.lock_end_at,
                        locked_role_ids: def.locked_role_ids,
                    },
                )
            })
            .collect();

        let relation_rules: Vec<TagRelationRule> = relations
            .into_iter()
            .map(|rel| TagRelationRule {
                source_tag: rel.source_tag_name,
                target_tag: rel.target_tag_name,
                relation_type: rel.relation_type,
                note: rel.note,
            })
            .collect();

        let now = input.now.unwrap_or_else(OffsetDateTime::now_utc);
        let mut result = evaluate_tag_application(
            site.allow_ad_hoc_tags,
            &defined_map,
            &relation_rules,
            &input.current_tags,
            &input.proposed_tags,
            &input.user_role_ids,
            input.can_override_locks,
            now,
        );

        let rules = Self::list_rules(ctx, input.site_id).await?;
        let rule_violations = evaluate_site_tag_rules(
            &rules,
            input.category.as_deref(),
            &input.proposed_tags,
        );
        if !rule_violations.is_empty() {
            result.violations.extend(rule_violations);
            result.allowed = false;
        }

        Ok(result)
    }

    /// Enforce site tag rules, locks, ad-hoc policy, and inter-tag relations on a page tag change.
    pub async fn enforce_page_tags(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        category: Option<&str>,
        current_tags: &[String],
        proposed_tags: &[String],
        actor_user_id: Option<i64>,
    ) -> Result<()> {
        let site = SiteService::get(ctx, Reference::Id(site_id)).await?;
        let rules_count = site_tag_rule::Entity::find()
            .filter(site_tag_rule::Column::SiteId.eq(site_id))
            .filter(site_tag_rule::Column::Enabled.eq(true))
            .count(ctx.transaction())
            .await
            .or_raise(Self::make_error)?;
        let defined_count = site_tag::Entity::find()
            .filter(site_tag::Column::SiteId.eq(site_id))
            .count(ctx.transaction())
            .await
            .or_raise(Self::make_error)?;

        if site.allow_ad_hoc_tags && rules_count == 0 && defined_count == 0 {
            return Ok(());
        }

        let (user_role_ids, can_override_locks) = match actor_user_id {
            Some(ADMIN_USER_ID) => (Vec::new(), true),
            Some(uid) => {
                let role_ids = Self::active_user_role_ids_for_site(
                    ctx,
                    site_id,
                    uid,
                    OffsetDateTime::now_utc(),
                )
                .await?;
                let can_override = PermissionService::check_user_can(
                    ctx,
                    &CheckPermissionContext {
                        user_id: Some(uid),
                        site_id,
                        page_reference: None,
                    },
                    Permission {
                        resource_type: Resource::Site,
                        resource_category: None,
                        action: Action::Edit,
                    },
                )
                .await
                .unwrap_or(false);
                (role_ids, can_override)
            }
            None => (Vec::new(), false),
        };

        let check = Self::check_tag_application(
            ctx,
            TagApplicationCheckInput {
                site_id,
                category: category.map(ToOwned::to_owned),
                current_tags: current_tags.to_vec(),
                proposed_tags: proposed_tags.to_vec(),
                user_role_ids,
                can_override_locks,
                now: None,
            },
        )
        .await?;

        if !check.allowed {
            let summary = format_tag_violations(&check.violations);
            return Err(Error::new(
                format!("tag validation failed: {summary}"),
                ErrorType::BadRequest,
            )
            .into());
        }

        Ok(())
    }

    /// List all configured tag rules on a site ordered by priority and ID.
    pub async fn list_rules(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<Vec<SiteTagRuleDefinition>> {
        let models = site_tag_rule::Entity::find()
            .filter(site_tag_rule::Column::SiteId.eq(site_id))
            .order_by_asc(site_tag_rule::Column::Priority)
            .order_by_asc(site_tag_rule::Column::SiteTagRuleId)
            .all(ctx.transaction())
            .await
            .or_raise(Self::make_error)?;
        models
            .into_iter()
            .map(Self::model_to_rule_definition)
            .collect()
    }

    /// Create a new site tag rule.
    pub async fn create_rule(
        ctx: &ServiceContext<'_>,
        input: CreateSiteTagRule,
    ) -> Result<SiteTagRuleDefinition> {
        let name = normalize_rule_name(&input.name)?;
        let trigger_tags = normalize_rule_tags(&input.trigger_tags)?;
        let tags = normalize_rule_tags(&input.tags)?;
        let message = input.message.unwrap_or_default().trim().to_owned();
        let category_pattern = input
            .category_pattern
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        let pattern = input
            .pattern
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());

        validate_rule_spec(
            input.rule_type,
            &trigger_tags,
            &tags,
            input.min_count,
            input.max_count,
            pattern.as_deref(),
            &message,
        )?;

        let existing = site_tag_rule::Entity::find()
            .filter(site_tag_rule::Column::SiteId.eq(input.site_id))
            .filter(site_tag_rule::Column::Name.eq(name.clone()))
            .one(ctx.transaction())
            .await
            .or_raise(Self::make_error)?;
        if existing.is_some() {
            return Err(Error::new(
                format!("tag rule '{name}' already exists on site {}", input.site_id),
                ErrorType::BadRequest,
            )
            .into());
        }

        let now = OffsetDateTime::now_utc();
        let inserted = site_tag_rule::ActiveModel {
            site_id: Set(input.site_id),
            name: Set(name),
            rule_type: Set(input.rule_type.as_str().to_owned()),
            category_pattern: Set(category_pattern),
            trigger_tags: Set(trigger_tags),
            tags: Set(tags),
            min_count: Set(input.min_count),
            max_count: Set(input.max_count),
            pattern: Set(pattern),
            message: Set(message),
            enabled: Set(input.enabled),
            priority: Set(input.priority),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        }
        .insert(ctx.transaction())
        .await
        .or_raise(Self::make_error)?;

        Self::model_to_rule_definition(inserted)
    }

    /// Update an existing site tag rule.
    pub async fn update_rule(
        ctx: &ServiceContext<'_>,
        input: UpdateSiteTagRule,
    ) -> Result<SiteTagRuleDefinition> {
        let model = site_tag_rule::Entity::find_by_id(input.site_tag_rule_id)
            .filter(site_tag_rule::Column::SiteId.eq(input.site_id))
            .one(ctx.transaction())
            .await
            .or_raise(Self::make_error)?
            .ok_or_else(|| {
                Error::new(
                    format!(
                        "tag rule {} not found on site {}",
                        input.site_tag_rule_id, input.site_id
                    ),
                    ErrorType::Page,
                )
            })?;

        let name = match input.name {
            Maybe::Set(raw) => normalize_rule_name(&raw)?,
            Maybe::Unset => model.name.clone(),
        };
        let rule_type = match input.rule_type {
            Maybe::Set(rt) => rt,
            Maybe::Unset => TagRuleType::from_str(&model.rule_type).map_err(|()| {
                Error::new(
                    format!("unknown stored tag rule type '{}'", model.rule_type),
                    ErrorType::Page,
                )
            })?,
        };
        let category_pattern = match input.category_pattern {
            Maybe::Set(val) => val.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()),
            Maybe::Unset => model.category_pattern.clone(),
        };
        let trigger_tags = match input.trigger_tags {
            Maybe::Set(tags) => normalize_rule_tags(&tags)?,
            Maybe::Unset => model.trigger_tags.clone(),
        };
        let tags = match input.tags {
            Maybe::Set(tags) => normalize_rule_tags(&tags)?,
            Maybe::Unset => model.tags.clone(),
        };
        let min_count = match input.min_count {
            Maybe::Set(val) => val,
            Maybe::Unset => model.min_count,
        };
        let max_count = match input.max_count {
            Maybe::Set(val) => val,
            Maybe::Unset => model.max_count,
        };
        let pattern = match input.pattern {
            Maybe::Set(val) => val.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()),
            Maybe::Unset => model.pattern.clone(),
        };
        let message = match input.message {
            Maybe::Set(val) => val.trim().to_owned(),
            Maybe::Unset => model.message.clone(),
        };
        let enabled = match input.enabled {
            Maybe::Set(val) => val,
            Maybe::Unset => model.enabled,
        };
        let priority = match input.priority {
            Maybe::Set(val) => val,
            Maybe::Unset => model.priority,
        };

        validate_rule_spec(
            rule_type,
            &trigger_tags,
            &tags,
            min_count,
            max_count,
            pattern.as_deref(),
            &message,
        )?;

        let mut active = model.into_active_model();
        active.name = Set(name);
        active.rule_type = Set(rule_type.as_str().to_owned());
        active.category_pattern = Set(category_pattern);
        active.trigger_tags = Set(trigger_tags);
        active.tags = Set(tags);
        active.min_count = Set(min_count);
        active.max_count = Set(max_count);
        active.pattern = Set(pattern);
        active.message = Set(message);
        active.enabled = Set(enabled);
        active.priority = Set(priority);
        active.updated_at = Set(OffsetDateTime::now_utc());

        let updated = active
            .update(ctx.transaction())
            .await
            .or_raise(Self::make_error)?;
        Self::model_to_rule_definition(updated)
    }

    /// Delete a site tag rule.
    pub async fn delete_rule(
        ctx: &ServiceContext<'_>,
        input: DeleteSiteTagRule,
    ) -> Result<()> {
        let deleted = site_tag_rule::Entity::delete_many()
            .filter(site_tag_rule::Column::SiteId.eq(input.site_id))
            .filter(site_tag_rule::Column::SiteTagRuleId.eq(input.site_tag_rule_id))
            .exec(ctx.transaction())
            .await
            .or_raise(Self::make_error)?;
        if deleted.rows_affected == 0 {
            return Err(Error::new(
                format!(
                    "tag rule {} not found on site {}",
                    input.site_tag_rule_id, input.site_id
                ),
                ErrorType::Page,
            )
            .into());
        }
        Ok(())
    }

    /// Preview an atomic bulk tag migration across a site without mutating data.
    pub async fn preview_migration(
        ctx: &ServiceContext<'_>,
        input: TagMigrationPreviewInput,
    ) -> Result<TagMigrationPreview> {
        let ops = validate_migration_operations(&input.operations)?;
        let limit = input
            .limit
            .unwrap_or(DEFAULT_MIGRATION_PREVIEW_LIMIT)
            .clamp(1, MAX_MIGRATION_PREVIEW_LIMIT);
        let rules = Self::list_rules(ctx, input.site_id).await?;
        let pages = Self::load_migration_candidate_pages(
            ctx,
            input.site_id,
            input.category.as_deref(),
            input.page_ids.as_deref(),
        )
        .await?;

        let total_pages_scanned = pages.len();
        let mut affected_pages = Vec::new();
        let mut affected_pages_count = 0usize;
        let mut has_violations = false;

        for candidate in pages {
            let diff = apply_migration_operations(&candidate.tags, &ops);
            if !diff.changed {
                continue;
            }
            affected_pages_count += 1;
            let (category_slug, _) = split_category(&candidate.slug);
            let violations =
                evaluate_site_tag_rules(&rules, category_slug, &diff.after_tags);
            if !violations.is_empty() {
                has_violations = true;
            }
            if affected_pages.len() < limit {
                affected_pages.push(TagMigrationPagePreview {
                    page_id: candidate.page_id,
                    slug: candidate.slug,
                    title: candidate.title,
                    before_tags: diff.before_tags,
                    after_tags: diff.after_tags,
                    added: diff.added,
                    removed: diff.removed,
                    violations,
                });
            }
        }

        Ok(TagMigrationPreview {
            total_pages_scanned,
            affected_pages_count,
            affected_pages,
            has_violations,
        })
    }

    /// Execute a bulk tag migration atomically within the active database transaction.
    pub async fn execute_migration(
        ctx: &ServiceContext<'_>,
        input: TagMigrationExecuteInput,
        actor_user_id: i64,
    ) -> Result<TagMigrationExecuteResult> {
        let ops = validate_migration_operations(&input.operations)?;
        let comment = format_migration_comment(&ops, input.comments.as_deref());
        let pages = Self::load_migration_candidate_pages(
            ctx,
            input.site_id,
            input.category.as_deref(),
            input.page_ids.as_deref(),
        )
        .await?;

        let now = OffsetDateTime::now_utc();
        let mut affected_page_ids = Vec::new();
        let mut skipped_page_count = 0usize;

        for candidate in pages {
            let diff = apply_migration_operations(&candidate.tags, &ops);
            if !diff.changed {
                skipped_page_count += 1;
                continue;
            }

            let latest = page_revision::Entity::find_by_id(candidate.latest_revision_id)
                .one(ctx.transaction())
                .await
                .or_raise(Self::make_error)?
                .ok_or_else(|| {
                    Error::new(
                        format!(
                            "latest revision {} missing for page {}",
                            candidate.latest_revision_id, candidate.page_id
                        ),
                        ErrorType::PageRevision,
                    )
                })?;

            let inserted = page_revision::ActiveModel {
                revision_type: Set(PageRevisionType::Regular),
                created_at: Set(now),
                revision_number: Set(latest.revision_number + 1),
                page_id: Set(latest.page_id),
                site_id: Set(latest.site_id),
                user_id: Set(actor_user_id),
                changes: Set(vec!["tags".to_owned()]),
                wikitext_hash: Set(latest.wikitext_hash),
                compiled_body_html_hash: Set(latest.compiled_body_html_hash),
                compiled_body_styles_hash: Set(latest.compiled_body_styles_hash),
                compiled_top_bar_html_hash: Set(latest.compiled_top_bar_html_hash),
                compiled_side_bar_html_hash: Set(latest.compiled_side_bar_html_hash),
                compiled_at: Set(latest.compiled_at),
                compiled_generator: Set(latest.compiled_generator),
                preview: Set(latest.preview),
                override_title: Set(latest.override_title),
                override_description: Set(latest.override_description),
                override_header_main: Set(latest.override_header_main),
                override_header_sub: Set(latest.override_header_sub),
                override_noindex: Set(latest.override_noindex),
                comments: Set(comment.clone()),
                hidden: Set(Vec::new()),
                title: Set(latest.title),
                alt_title: Set(latest.alt_title),
                slug: Set(latest.slug),
                tags: Set(diff.after_tags),
                ..Default::default()
            }
            .insert(ctx.transaction())
            .await
            .or_raise(Self::make_error)?;

            let page_model = page::Entity::find_by_id(candidate.page_id)
                .one(ctx.transaction())
                .await
                .or_raise(Self::make_error)?
                .ok_or_else(|| {
                    Error::new(
                        format!(
                            "page {} disappeared during tag migration",
                            candidate.page_id
                        ),
                        ErrorType::Page,
                    )
                })?;
            let mut active_page = page_model.into_active_model();
            active_page.latest_revision_id = Set(Some(inserted.revision_id));
            active_page.updated_at = Set(Some(now));
            active_page
                .update(ctx.transaction())
                .await
                .or_raise(Self::make_error)?;

            affected_page_ids.push(candidate.page_id);
        }

        let mut updated_catalog_tags = 0usize;
        if input.update_tag_catalog {
            updated_catalog_tags =
                Self::apply_migration_to_catalog(ctx, input.site_id, &ops, now).await?;
        }

        if !affected_page_ids.is_empty() {
            ctx.defer_public_content_cache_invalidate_site(input.site_id)
                .or_raise(Self::make_error)?;
        }

        Ok(TagMigrationExecuteResult {
            migrated_page_count: affected_page_ids.len(),
            skipped_page_count,
            updated_catalog_tags,
            affected_page_ids,
        })
    }

    async fn load_migration_candidate_pages(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        category: Option<&str>,
        page_ids: Option<&[i64]>,
    ) -> Result<Vec<MigrationCandidatePage>> {
        let mut values: Vec<Value> = vec![site_id.into()];
        let mut clauses = vec![
            "p.site_id = $1".to_owned(),
            "p.deleted_at IS NULL".to_owned(),
            "p.latest_revision_id IS NOT NULL".to_owned(),
        ];
        if let Some(cat) = category.map(str::trim).filter(|s| !s.is_empty()) {
            values.push(cat.to_lowercase().into());
            clauses.push(format!("lower(pc.slug) = ${}", values.len()));
        }
        if let Some(ids) = page_ids
            && !ids.is_empty()
        {
            values.push(Value::from(ids.to_vec()));
            clauses.push(format!("p.page_id = ANY(${}::BIGINT[])", values.len()));
        }

        let sql = build_migration_candidates_sql(&clauses);
        let stmt = Statement::from_sql_and_values(DatabaseBackend::Postgres, sql, values);
        MigrationCandidatePage::find_by_statement(stmt)
            .all(ctx.transaction())
            .await
            .or_raise(Self::make_error)
    }

    async fn apply_migration_to_catalog(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        ops: &[TagMigrationOperation],
        now: OffsetDateTime,
    ) -> Result<usize> {
        let names = catalog_tag_names(ops);
        if names.is_empty() {
            return Ok(0);
        }

        let names: Vec<String> = names.into_iter().map(str::to_owned).collect();
        let stored_tags: Vec<(i64, String)> = site_tag::Entity::find()
            .filter(site_tag::Column::SiteId.eq(site_id))
            .filter(Expr::col(site_tag::Column::Name).eq(PgFunc::any(Expr::val(names))))
            .order_by_asc(site_tag::Column::SiteTagId)
            .lock_exclusive()
            .all(ctx.transaction())
            .await
            .or_raise(Self::make_error)?
            .into_iter()
            .map(|tag| (tag.site_tag_id, tag.name))
            .collect();
        let plan = plan_catalog_migration(&stored_tags, ops);

        if !plan.deleted_ids.is_empty() {
            site_tag::Entity::delete_many()
                .filter(site_tag::Column::SiteTagId.is_in(plan.deleted_ids))
                .exec(ctx.transaction())
                .await
                .or_raise(Self::make_error)?;
        }

        // Postgres checks UNIQUE (site_id, name) per row, so tags that trade names must
        // first move to placeholders, which contain a space and so match no valid tag.
        if !plan.displaced_ids.is_empty() {
            ctx.transaction()
                .execute_raw(Statement::from_sql_and_values(
                    DatabaseBackend::Postgres,
                    "UPDATE site_tag SET name = 'renaming ' || site_tag_id \
                     WHERE site_tag_id = ANY($1::BIGINT[])",
                    [plan.displaced_ids.into()],
                ))
                .await
                .or_raise(Self::make_error)?;
        }

        if !plan.renamed.is_empty() {
            let (ids, names): (Vec<i64>, Vec<String>) = plan.renamed.into_iter().unzip();
            ctx.transaction()
                .execute_raw(Statement::from_sql_and_values(
                    DatabaseBackend::Postgres,
                    "UPDATE site_tag SET name = renamed.name, updated_at = $3 \
                     FROM unnest($1::BIGINT[], $2::TEXT[]) AS renamed(site_tag_id, name) \
                     WHERE site_tag.site_tag_id = renamed.site_tag_id",
                    [ids.into(), names.into(), now.into()],
                ))
                .await
                .or_raise(Self::make_error)?;
        }

        if !plan.created_names.is_empty() {
            ctx.transaction()
                .execute_raw(Statement::from_sql_and_values(
                    DatabaseBackend::Postgres,
                    "INSERT INTO site_tag \
                     (site_id, name, description_wikitext, created_at, updated_at) \
                     SELECT $1::BIGINT, created.name, '', $3::TIMESTAMPTZ, $3::TIMESTAMPTZ \
                     FROM unnest($2::TEXT[]) WITH ORDINALITY AS created(name, position) \
                     ORDER BY created.position",
                    [site_id.into(), plan.created_names.into(), now.into()],
                ))
                .await
                .or_raise(Self::make_error)?;
        }

        Ok(plan.updated)
    }

    fn model_to_rule_definition(
        model: site_tag_rule::Model,
    ) -> Result<SiteTagRuleDefinition> {
        let rule_type = TagRuleType::from_str(&model.rule_type).map_err(|()| {
            Error::new(
                format!("unknown tag rule type '{}'", model.rule_type),
                ErrorType::Page,
            )
        })?;
        Ok(SiteTagRuleDefinition {
            site_tag_rule_id: model.site_tag_rule_id,
            site_id: model.site_id,
            name: model.name,
            rule_type,
            category_pattern: model.category_pattern,
            trigger_tags: model.trigger_tags,
            tags: model.tags,
            min_count: model.min_count,
            max_count: model.max_count,
            pattern: model.pattern,
            message: model.message,
            enabled: model.enabled,
            priority: model.priority,
            created_at: model.created_at,
            updated_at: model.updated_at,
        })
    }

    async fn find_tag_target(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        site_tag_id: Option<i64>,
        raw_name: Option<&str>,
    ) -> Result<site_tag::Model> {
        let found = match (site_tag_id, raw_name) {
            (Some(id), _) => site_tag::Entity::find_by_id(id)
                .filter(site_tag::Column::SiteId.eq(site_id))
                .one(ctx.transaction())
                .await
                .or_raise(Self::make_error)?,
            (None, Some(raw)) => {
                let name = normalize_tag_name(raw)?;
                site_tag::Entity::find()
                    .filter(site_tag::Column::SiteId.eq(site_id))
                    .filter(site_tag::Column::Name.eq(name))
                    .one(ctx.transaction())
                    .await
                    .or_raise(Self::make_error)?
            }
            (None, None) => {
                return Err(Error::new(
                    "either site_tag_id or name must be provided",
                    ErrorType::Page,
                )
                .into());
            }
        };

        found.ok_or_else(|| {
            Error::new(
                format!("site tag not found on site {site_id}"),
                ErrorType::Page,
            )
            .into()
        })
    }

    async fn validate_role_ids_for_site(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        role_ids: Vec<i64>,
    ) -> Result<Vec<i64>> {
        let unique: BTreeSet<i64> = role_ids.into_iter().collect();
        if unique.is_empty() {
            return Ok(Vec::new());
        }
        let id_list: Vec<i64> = unique.iter().copied().collect();
        let existing = role::Entity::find()
            .filter(role::Column::SiteId.eq(site_id))
            .filter(role::Column::RoleId.is_in(id_list.clone()))
            .all(ctx.transaction())
            .await
            .or_raise(Self::make_error)?;
        if existing.len() != unique.len() {
            return Err(Error::new(
                format!("one or more lock roles do not belong to site {site_id}"),
                ErrorType::Role,
            )
            .into());
        }
        Ok(id_list)
    }

    async fn replace_role_locks(
        ctx: &ServiceContext<'_>,
        site_tag_id: i64,
        role_ids: &[i64],
        now: OffsetDateTime,
    ) -> Result<()> {
        site_tag_role_lock::Entity::delete_many()
            .filter(site_tag_role_lock::Column::SiteTagId.eq(site_tag_id))
            .exec(ctx.transaction())
            .await
            .or_raise(Self::make_error)?;

        let unique_role_ids: BTreeSet<i64> = role_ids.iter().copied().collect();
        if !unique_role_ids.is_empty() {
            site_tag_role_lock::Entity::insert_many(unique_role_ids.into_iter().map(
                |role_id| site_tag_role_lock::ActiveModel {
                    site_tag_id: Set(site_tag_id),
                    role_id: Set(role_id),
                    created_at: Set(now),
                },
            ))
            .exec_without_returning(ctx.transaction())
            .await
            .or_raise(Self::make_error)?;
        }
        Ok(())
    }

    async fn load_role_locks_map(
        ctx: &ServiceContext<'_>,
        site_tag_ids: &[i64],
    ) -> Result<HashMap<i64, Vec<i64>>> {
        if site_tag_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows = site_tag_role_lock::Entity::find()
            .filter(site_tag_role_lock::Column::SiteTagId.is_in(site_tag_ids.to_vec()))
            .order_by_asc(site_tag_role_lock::Column::RoleId)
            .all(ctx.transaction())
            .await
            .or_raise(Self::make_error)?;
        let mut map: HashMap<i64, Vec<i64>> = HashMap::new();
        for row in rows {
            map.entry(row.site_tag_id).or_default().push(row.role_id);
        }
        Ok(map)
    }

    async fn count_tag_usage(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        tag_name: &str,
    ) -> Result<u64> {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            COUNT_TAG_USAGE_SQL,
            [site_id.into(), tag_name.into()],
        );
        let row = ctx
            .transaction()
            .query_one_raw(stmt)
            .await
            .or_raise(Self::make_error)?;
        let count: i64 = match row {
            Some(row) => row.try_get("", "count").or_raise(Self::make_error)?,
            None => 0,
        };
        Ok(u64::try_from(count).unwrap_or(0))
    }

    fn model_to_definition(
        model: site_tag::Model,
        locked_role_ids: Vec<i64>,
        usage_count: Option<u64>,
    ) -> TagDefinition {
        TagDefinition {
            site_tag_id: model.site_tag_id,
            site_id: model.site_id,
            name: model.name,
            description_wikitext: model.description_wikitext,
            lock_start_at: model.lock_start_at,
            lock_end_at: model.lock_end_at,
            locked_role_ids,
            created_by: model.created_by,
            created_at: model.created_at,
            updated_at: model.updated_at,
            usage_count,
        }
    }

    fn make_error() -> Error {
        Error::new("failed to access site tags", ErrorType::Page)
    }
}

const COUNT_TAG_USAGE_SQL: &str = "SELECT COUNT(*)::BIGINT AS count \
     FROM page p \
     JOIN page_revision pr ON pr.revision_id = p.latest_revision_id \
     WHERE p.site_id = $1 AND p.deleted_at IS NULL AND $2 = ANY(pr.tags)";

fn build_migration_candidates_sql(clauses: &[String]) -> String {
    format!(
        "SELECT p.page_id, p.latest_revision_id, p.slug, pr.title, pr.tags \
         FROM page p \
         JOIN page_revision pr ON pr.revision_id = p.latest_revision_id \
         JOIN page_category pc ON pc.category_id = p.page_category_id \
         WHERE {} \
         ORDER BY p.slug ASC, p.page_id ASC",
        clauses.join(" AND ")
    )
}

#[derive(Debug, FromQueryResult)]
struct MigrationCandidatePage {
    page_id: i64,
    latest_revision_id: i64,
    slug: String,
    title: String,
    tags: Vec<String>,
}

fn format_tag_violations(violations: &[TagViolation]) -> String {
    violations
        .iter()
        .map(|v| match v {
            TagViolation::AdHocTagDisallowed { tag } => {
                format!("ad-hoc tag '{tag}' is not allowed")
            }
            TagViolation::RoleLocked { tag, .. } => {
                format!("tag '{tag}' is locked to specific roles")
            }
            TagViolation::TimeLocked { tag, .. } => {
                format!("tag '{tag}' is currently time-locked")
            }
            TagViolation::MissingRequiredTag {
                tag,
                required_tag,
                note,
            } => {
                if note.is_empty() {
                    format!("tag '{tag}' requires '{required_tag}'")
                } else {
                    format!("tag '{tag}' requires '{required_tag}' ({note})")
                }
            }
            TagViolation::ConflictingTags {
                tag,
                conflicting_tag,
                note,
            } => {
                if note.is_empty() {
                    format!("tag '{tag}' conflicts with '{conflicting_tag}'")
                } else {
                    format!("tag '{tag}' conflicts with '{conflicting_tag}' ({note})")
                }
            }
            TagViolation::RuleViolated {
                rule_name, message, ..
            } => format!("[{rule_name}] {message}"),
        })
        .collect::<Vec<_>>()
        .join("; ")
}

#[cfg(test)]
mod policy_tests;
#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{role_permission, site};
    use crate::runtime::ServerState;
    use crate::services::context::test_state::{
        sample_page, sample_revision, state_with_database,
    };
    use crate::types::{AccessPolicy, License};
    use sea_orm::{
        DatabaseConnection, DatabaseTransaction, DbBackend, DbErr, MockDatabase,
        MockExecResult, TransactionTrait, Value,
    };
    use std::collections::BTreeMap;

    const SITE_ID: i64 = 1;
    const NOW_UNIX: i64 = 1_700_000_000;

    fn ts(unix: i64) -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(unix).expect("valid timestamp")
    }

    fn fixed_now() -> OffsetDateTime {
        ts(NOW_UNIX)
    }

    pub(super) fn tag_model(id: i64, name: &str) -> site_tag::Model {
        site_tag::Model {
            site_tag_id: id,
            site_id: SITE_ID,
            name: name.to_owned(),
            description_wikitext: String::new(),
            lock_start_at: None,
            lock_end_at: None,
            created_by: Some(9),
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: OffsetDateTime::UNIX_EPOCH,
        }
    }

    pub(super) fn lock_row(tag_id: i64, role_id: i64) -> site_tag_role_lock::Model {
        site_tag_role_lock::Model {
            site_tag_id: tag_id,
            role_id,
            created_at: OffsetDateTime::UNIX_EPOCH,
        }
    }

    fn role_row(id: i64) -> role::Model {
        role::Model {
            role_id: id,
            site_id: SITE_ID,
            name: format!("role-{id}"),
            description: String::new(),
            from_wikidot: false,
            is_virtual: false,
            require_mfa: false,
            parent_role_id: None,
            revision: 0,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            deleted_at: None,
        }
    }

    pub(super) fn user_role_row(user_id: i64, role_id: i64) -> user_role::Model {
        user_role::Model {
            user_id,
            role_id,
            site_id: SITE_ID,
            assigned_at: OffsetDateTime::UNIX_EPOCH,
            assigned_by: 1,
            expires_at: None,
            deleted_at: None,
        }
    }

    pub(super) fn relation_row(
        id: i64,
        source: i64,
        target: i64,
        relation_type: &str,
        note: &str,
    ) -> site_tag_relation::Model {
        site_tag_relation::Model {
            site_tag_relation_id: id,
            site_id: SITE_ID,
            source_tag_id: source,
            target_tag_id: target,
            relation_type: relation_type.to_owned(),
            note: note.to_owned(),
            created_at: OffsetDateTime::UNIX_EPOCH,
        }
    }

    pub(super) fn rule_row(
        id: i64,
        name: &str,
        rule_type: &str,
        tags: &[&str],
    ) -> site_tag_rule::Model {
        site_tag_rule::Model {
            site_tag_rule_id: id,
            site_id: SITE_ID,
            name: name.to_owned(),
            rule_type: rule_type.to_owned(),
            category_pattern: None,
            trigger_tags: Vec::new(),
            tags: tags.iter().map(|tag| str!(*tag)).collect(),
            min_count: None,
            max_count: None,
            pattern: None,
            message: String::new(),
            enabled: true,
            priority: 0,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: OffsetDateTime::UNIX_EPOCH,
        }
    }

    fn edit_permission_row(role_id: i64) -> role_permission::Model {
        role_permission::Model {
            permission_id: 1,
            role_id,
            site_id: SITE_ID,
            resource_type: Resource::Site,
            resource_category_id: None,
            action: Action::Edit,
        }
    }

    fn site_model(allow_ad_hoc_tags: bool) -> site::Model {
        site::Model {
            site_id: SITE_ID,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            deleted_at: None,
            from_wikidot: false,
            access_policy: AccessPolicy::Open,
            slug: str!("test-site"),
            name: str!("Test Site"),
            tagline: String::new(),
            description: String::new(),
            locale: str!("en"),
            default_page: str!("start"),
            top_bar_page: str!("nav:top"),
            side_bar_page: str!("nav:side"),
            preferred_domain: None,
            layout: None,
            license: License::CcBySa40,
            forum_max_nest_level: 3,
            favicon_source: None,
            ios_icon_source: None,
            windows_tile_source: None,
            settings_revision: 1,
            welcome_page: str!("system:welcome"),
            google_analytics_enabled: false,
            google_analytics_profile: None,
            show_top_toolbar: true,
            show_bottom_toolbar: true,
            promote_on_other_sites: false,
            membership_by_application: false,
            membership_by_password: false,
            ban_search_enabled: false,
            forum_enabled: true,
            mailto_enabled: false,
            forum_signatures_enabled: false,
            forum_allow_self_delete: false,
            forum_necropost_threshold_days: None,
            forum_necropost_block: false,
            forum_collapsible_word_limit: None,
            block_cross_site_includes: false,
            enable_legacy_includes: true,
            allow_ad_hoc_tags,
            enable_section_editing: true,
            enable_append_editing: false,
            enable_data_forms: true,
            page_tags_help_copy: None,
            initial_score: 0,
            require_deletion_message: false,
            restrict_new_category_creation: false,
            exclude_deleted_user_votes: false,
            exclude_banned_user_votes: false,
            exclude_departed_user_votes: false,
            nice_score_easter_egg: false,
            custom_js_enabled: false,
            custom_js: None,
            delete_fragments_with_parent: false,
            hide_individual_votes: false,
            karma_enabled: false,
            max_image_file_size_bytes: None,
            max_image_width: None,
            max_image_height: None,
            forum_summary_wrap_length: None,
            forum_post_wrap_length: None,
            hide_score_before_vote: false,
            self_vote_blocked_values: Vec::new(),
            editor_layout: None,
            deny_empty_pages: false,
            drafts_enabled: true,
            draft_expiry_days: None,
            draft_require_discard_confirm: false,
            membership_password_hash: None,
            membership_application_passcode: None,
            membership_application_decline_message: None,
            membership_minimum_age: None,
            membership_application_cooldown_days: None,
            membership_application_instructions: None,
            membership_required_read_page: None,
            master_admin_user_id: Some(1),
            educational: false,
            educational_organization: None,
            educational_purpose: None,
            watchers_imported_at: None,
        }
    }

    fn count_row(column: &str, value: i64) -> BTreeMap<String, Value> {
        BTreeMap::from([(str!(column), Value::BigInt(Some(value)))])
    }

    pub(super) fn candidate_row(
        page_id: i64,
        revision_id: i64,
        slug: &str,
        title: &str,
        tags: &[&str],
    ) -> BTreeMap<String, Value> {
        BTreeMap::from([
            (str!("page_id"), Value::BigInt(Some(page_id))),
            (str!("latest_revision_id"), Value::BigInt(Some(revision_id))),
            (str!("slug"), Value::String(Some(str!(slug)))),
            (str!("title"), Value::String(Some(str!(title)))),
            (
                str!("tags"),
                Value::Array(
                    sea_orm::sea_query::ArrayType::String,
                    Some(Box::new(
                        tags.iter()
                            .map(|tag| Value::String(Some(str!(*tag))))
                            .collect(),
                    )),
                ),
            ),
        ])
    }

    fn empty<M>() -> Vec<M> {
        Vec::new()
    }

    fn exec_ok(rows_affected: u64) -> MockExecResult {
        MockExecResult {
            last_insert_id: 0,
            rows_affected,
        }
    }

    async fn harness(db: MockDatabase) -> (ServerState, DatabaseTransaction) {
        let database = db.into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        (state, transaction)
    }

    #[tokio::test]
    async fn create_inserts_tag_without_locks() {
        let mut inserted = tag_model(11, "scp");
        inserted.description_wikitext = str!("Object class");
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<site_tag::Model>()])
            .append_query_results([[inserted]])
            .append_exec_results([exec_ok(0)]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let definition = TagService::create(
            &ctx,
            CreateSiteTag {
                site_id: SITE_ID,
                name: str!("  SCP "),
                description_wikitext: Some(str!("Object class")),
                lock_start_at: None,
                lock_end_at: None,
                locked_role_ids: None,
            },
            Some(9),
        )
        .await
        .unwrap();

        assert_eq!(definition.site_tag_id, 11);
        assert_eq!(definition.name, "scp");
        assert_eq!(definition.description_wikitext, "Object class");
        assert!(definition.locked_role_ids.is_empty());
        assert_eq!(definition.usage_count, Some(0));
    }

    #[tokio::test]
    async fn create_inserts_tag_with_role_locks() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[role_row(7), role_row(9)]])
            .append_query_results([empty::<site_tag::Model>()])
            .append_query_results([[tag_model(12, "admin")]])
            .append_exec_results([exec_ok(0), exec_ok(2)]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let definition = TagService::create(
            &ctx,
            CreateSiteTag {
                site_id: SITE_ID,
                name: str!("admin"),
                description_wikitext: None,
                lock_start_at: None,
                lock_end_at: None,
                locked_role_ids: Some(vec![9, 7, 7]),
            },
            None,
        )
        .await
        .unwrap();

        assert_eq!(definition.site_tag_id, 12);
        assert_eq!(definition.locked_role_ids, vec![7, 9]);
    }

    #[tokio::test]
    async fn create_rejects_duplicate_name() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[tag_model(3, "scp")]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let error = TagService::create(
            &ctx,
            CreateSiteTag {
                site_id: SITE_ID,
                name: str!("scp"),
                description_wikitext: None,
                lock_start_at: None,
                lock_end_at: None,
                locked_role_ids: None,
            },
            None,
        )
        .await
        .unwrap_err();

        assert!(error.to_string().contains("already exists"));
    }

    #[tokio::test]
    async fn create_rejects_invalid_inputs_before_querying() {
        let db = MockDatabase::new(DbBackend::Postgres);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let whitespace = TagService::create(
            &ctx,
            CreateSiteTag {
                site_id: SITE_ID,
                name: str!("two words"),
                description_wikitext: None,
                lock_start_at: None,
                lock_end_at: None,
                locked_role_ids: None,
            },
            None,
        )
        .await
        .unwrap_err();
        assert!(whitespace.to_string().contains("whitespace"));

        let inverted_window = TagService::create(
            &ctx,
            CreateSiteTag {
                site_id: SITE_ID,
                name: str!("timed"),
                description_wikitext: None,
                lock_start_at: Some(ts(NOW_UNIX + 100)),
                lock_end_at: Some(ts(NOW_UNIX)),
                locked_role_ids: None,
            },
            None,
        )
        .await
        .unwrap_err();
        assert!(
            inverted_window
                .to_string()
                .contains("start must not be after end")
        );
    }

    #[tokio::test]
    async fn create_rejects_roles_from_another_site() {
        let db =
            MockDatabase::new(DbBackend::Postgres).append_query_results([[role_row(7)]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let error = TagService::create(
            &ctx,
            CreateSiteTag {
                site_id: SITE_ID,
                name: str!("guarded"),
                description_wikitext: None,
                lock_start_at: None,
                lock_end_at: None,
                locked_role_ids: Some(vec![7, 8]),
            },
            None,
        )
        .await
        .unwrap_err();

        assert_eq!(error.error_type, ErrorType::Role);
        assert!(error.to_string().contains("do not belong to site"));
    }

    #[tokio::test]
    async fn create_maps_database_errors() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_errors([DbErr::Custom(str!("offline"))]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let error = TagService::create(
            &ctx,
            CreateSiteTag {
                site_id: SITE_ID,
                name: str!("scp"),
                description_wikitext: None,
                lock_start_at: None,
                lock_end_at: None,
                locked_role_ids: None,
            },
            None,
        )
        .await
        .unwrap_err();

        assert!(error.to_string().contains("failed to access site tags"));
    }

    #[tokio::test]
    async fn get_returns_definition_with_locks_and_usage() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[tag_model(5, "scp")]])
            .append_query_results([[lock_row(5, 7), lock_row(5, 9)]])
            .append_query_results([[count_row("count", 42)]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let definition = TagService::get(&ctx, SITE_ID, " SCP ")
            .await
            .unwrap()
            .unwrap();

        assert_eq!(definition.site_tag_id, 5);
        assert_eq!(definition.locked_role_ids, vec![7, 9]);
        assert_eq!(definition.usage_count, Some(42));
    }

    #[tokio::test]
    async fn get_returns_none_for_unknown_tag() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<site_tag::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let definition = TagService::get(&ctx, SITE_ID, "missing").await.unwrap();
        assert!(definition.is_none());
    }

    #[tokio::test]
    async fn get_treats_missing_count_row_as_zero_usage() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[tag_model(5, "scp")]])
            .append_query_results([empty::<site_tag_role_lock::Model>()])
            .append_query_results([empty::<BTreeMap<String, Value>>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let definition = TagService::get(&ctx, SITE_ID, "scp")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(definition.usage_count, Some(0));
    }

    #[tokio::test]
    async fn list_returns_empty_when_site_has_no_tags() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<site_tag::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let definitions = TagService::list(&ctx, SITE_ID).await.unwrap();
        assert!(definitions.is_empty());
    }

    #[tokio::test]
    async fn list_attaches_role_locks() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[tag_model(1, "alpha"), tag_model(2, "beta")]])
            .append_query_results([[lock_row(2, 7)]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let definitions = TagService::list(&ctx, SITE_ID).await.unwrap();
        assert_eq!(definitions.len(), 2);
        assert!(definitions[0].locked_role_ids.is_empty());
        assert_eq!(definitions[0].usage_count, None);
        assert_eq!(definitions[1].locked_role_ids, vec![7]);
    }

    #[tokio::test]
    async fn list_maps_database_errors() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_errors([DbErr::Custom(str!("offline"))]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let error = TagService::list(&ctx, SITE_ID).await.unwrap_err();
        assert!(error.to_string().contains("failed to access site tags"));
    }

    fn applicable_db() -> MockDatabase {
        let mut timed = tag_model(3, "timed");
        timed.lock_start_at = Some(ts(NOW_UNIX + 86_400));
        MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[
                tag_model(1, "open"),
                tag_model(2, "guarded"),
                timed,
            ]])
            .append_query_results([[lock_row(2, 7)]])
    }

    #[tokio::test]
    async fn list_applicable_filters_role_and_time_locks() {
        let (state, transaction) = harness(applicable_db()).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let applicable =
            TagService::list_applicable(&ctx, SITE_ID, &[], false, fixed_now())
                .await
                .unwrap();
        let names: Vec<&str> = applicable.iter().map(|def| def.name.as_str()).collect();
        assert_eq!(names, ["open"]);
        drop(ctx);

        let (state, transaction) = harness(applicable_db()).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let applicable =
            TagService::list_applicable(&ctx, SITE_ID, &[7], false, fixed_now())
                .await
                .unwrap();
        let names: Vec<&str> = applicable.iter().map(|def| def.name.as_str()).collect();
        assert_eq!(names, ["open", "guarded"]);
        drop(ctx);

        let (state, transaction) = harness(applicable_db()).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let applicable =
            TagService::list_applicable(&ctx, SITE_ID, &[], true, fixed_now())
                .await
                .unwrap();
        assert_eq!(applicable.len(), 3);
    }

    #[tokio::test]
    async fn list_applicable_for_anonymous_user() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<role::Model>()])
            .append_query_results([empty::<role_permission::Model>()])
            .append_query_results([[tag_model(1, "open")]])
            .append_query_results([empty::<site_tag_role_lock::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let applicable = TagService::list_applicable_for_user(&ctx, SITE_ID, None)
            .await
            .unwrap();
        assert_eq!(applicable.len(), 1);
        assert_eq!(applicable[0].name, "open");
    }

    #[tokio::test]
    async fn list_applicable_for_user_without_permissions() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<user_role::Model>()])
            .append_query_results([empty::<site_tag::Model>()])
            .append_query_results([empty::<role::Model>()])
            .append_query_results([empty::<role::Model>()])
            .append_query_results([empty::<site_tag::Model>()])
            .append_query_results([empty::<role_permission::Model>()])
            .append_query_results([[tag_model(1, "open")]])
            .append_query_results([empty::<site_tag_role_lock::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let applicable = TagService::list_applicable_for_user(&ctx, SITE_ID, Some(555))
            .await
            .unwrap();
        assert_eq!(applicable.len(), 1);
        assert_eq!(applicable[0].name, "open");
    }

    #[tokio::test]
    async fn list_applicable_for_admin_user() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[user_role_row(ADMIN_USER_ID, 42)]])
            .append_query_results([[tag_model(2, "guarded")]])
            .append_query_results([[lock_row(2, 42)]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let applicable =
            TagService::list_applicable_for_user(&ctx, SITE_ID, Some(ADMIN_USER_ID))
                .await
                .unwrap();
        assert_eq!(applicable.len(), 1);
        assert_eq!(applicable[0].locked_role_ids, vec![42]);
    }

    #[tokio::test]
    async fn enforce_for_page_actor_allows_open_ad_hoc_site() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_model(true)]])
            .append_query_results([empty::<site_tag::Model>()])
            .append_query_results([empty::<site_tag_relation::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        TagService::enforce_for_page_actor(&ctx, SITE_ID, 555, &[], &[str!("anything")])
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn enforce_for_page_actor_rejects_role_locked_tag() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_model(false)]])
            .append_query_results([[tag_model(2, "staff-only")]])
            .append_query_results([[lock_row(2, 7)]])
            .append_query_results([empty::<site_tag_relation::Model>()])
            .append_query_results([empty::<user_role::Model>()])
            .append_query_results([empty::<site_tag::Model>()])
            .append_query_results([empty::<role::Model>()])
            .append_query_results([empty::<role::Model>()])
            .append_query_results([empty::<site_tag::Model>()])
            .append_query_results([empty::<role_permission::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let error = TagService::enforce_for_page_actor(
            &ctx,
            SITE_ID,
            555,
            &[],
            &[str!("staff-only")],
        )
        .await
        .unwrap_err();

        assert_eq!(error.error_type, ErrorType::PermissionDenied);
        assert!(error.to_string().contains("staff-only"));
    }

    #[tokio::test]
    async fn enforce_for_page_actor_admin_overrides_locks() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_model(false)]])
            .append_query_results([[tag_model(2, "staff-only")]])
            .append_query_results([[lock_row(2, 7)]])
            .append_query_results([empty::<site_tag_relation::Model>()])
            .append_query_results([empty::<user_role::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        TagService::enforce_for_page_actor(
            &ctx,
            SITE_ID,
            ADMIN_USER_ID,
            &[],
            &[str!("staff-only")],
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn update_by_id_changes_description_locks_and_window() {
        let mut updated = tag_model(5, "scp");
        updated.description_wikitext = str!("New description");
        updated.lock_start_at = Some(fixed_now());
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[tag_model(5, "scp")]])
            .append_query_results([[updated]])
            .append_query_results([[role_row(7)]])
            .append_exec_results([exec_ok(1), exec_ok(1)]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let definition = TagService::update(
            &ctx,
            UpdateSiteTag {
                site_id: SITE_ID,
                site_tag_id: Some(5),
                name: None,
                description_wikitext: Maybe::Set(str!("New description")),
                lock_start_at: Maybe::Set(Some(
                    crate::services::tag::structs::Rfc3339Timestamp(fixed_now()),
                )),
                lock_end_at: Maybe::Set(None),
                locked_role_ids: Maybe::Set(vec![7]),
            },
        )
        .await
        .unwrap();

        assert_eq!(definition.description_wikitext, "New description");
        assert_eq!(definition.lock_start_at, Some(fixed_now()));
        assert_eq!(definition.locked_role_ids, vec![7]);
    }

    #[tokio::test]
    async fn update_by_name_keeps_existing_locks() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[tag_model(5, "scp")]])
            .append_query_results([[tag_model(5, "scp")]])
            .append_query_results([[lock_row(5, 7)]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let definition = TagService::update(
            &ctx,
            UpdateSiteTag {
                site_id: SITE_ID,
                name: Some(str!("scp")),
                ..Default::default()
            },
        )
        .await
        .unwrap();

        assert_eq!(definition.locked_role_ids, vec![7]);
    }

    #[tokio::test]
    async fn update_reports_missing_tag() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<site_tag::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let error = TagService::update(
            &ctx,
            UpdateSiteTag {
                site_id: SITE_ID,
                site_tag_id: Some(404),
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("not found"));
    }

    #[tokio::test]
    async fn update_requires_a_target() {
        let db = MockDatabase::new(DbBackend::Postgres);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let error = TagService::update(
            &ctx,
            UpdateSiteTag {
                site_id: SITE_ID,
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("either site_tag_id or name must be provided")
        );
    }

    #[tokio::test]
    async fn update_rejects_inverted_lock_window() {
        let mut existing = tag_model(5, "timed");
        existing.lock_end_at = Some(ts(NOW_UNIX));
        let db =
            MockDatabase::new(DbBackend::Postgres).append_query_results([[existing]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let error = TagService::update(
            &ctx,
            UpdateSiteTag {
                site_id: SITE_ID,
                site_tag_id: Some(5),
                lock_start_at: Maybe::Set(Some(
                    crate::services::tag::structs::Rfc3339Timestamp(ts(NOW_UNIX + 60)),
                )),
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("start must not be after end"));
    }

    #[tokio::test]
    async fn delete_removes_tag() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[tag_model(5, "scp")]])
            .append_exec_results([exec_ok(1)]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        TagService::delete(
            &ctx,
            DeleteSiteTag {
                site_id: SITE_ID,
                site_tag_id: Some(5),
                name: None,
            },
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn delete_reports_missing_tag() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<site_tag::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let error = TagService::delete(
            &ctx,
            DeleteSiteTag {
                site_id: SITE_ID,
                site_tag_id: None,
                name: Some(str!("ghost")),
            },
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("not found"));
    }

    #[tokio::test]
    async fn add_relation_links_two_tags() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[tag_model(1, "alpha")]])
            .append_query_results([[tag_model(2, "beta")]])
            .append_query_results([empty::<site_tag_relation::Model>()])
            .append_query_results([[relation_row(9, 1, 2, "requires", "needed")]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let relation = TagService::add_relation(
            &ctx,
            AddTagRelation {
                site_id: SITE_ID,
                source_tag: str!(" Alpha "),
                target_tag: str!("beta"),
                relation_type: TagRelationType::Requires,
                note: Some(str!("needed")),
            },
        )
        .await
        .unwrap();

        assert_eq!(relation.site_tag_relation_id, 9);
        assert_eq!(relation.source_tag_name, "alpha");
        assert_eq!(relation.target_tag_name, "beta");
        assert_eq!(relation.relation_type, TagRelationType::Requires);
        assert_eq!(relation.note, "needed");
    }

    #[tokio::test]
    async fn add_relation_rejects_self_relation() {
        let db = MockDatabase::new(DbBackend::Postgres);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let error = TagService::add_relation(
            &ctx,
            AddTagRelation {
                site_id: SITE_ID,
                source_tag: str!("alpha"),
                target_tag: str!("alpha"),
                relation_type: TagRelationType::Related,
                note: None,
            },
        )
        .await
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("cannot form a relation with itself")
        );
    }

    #[tokio::test]
    async fn add_relation_rejects_unsatisfiable_graph() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[tag_model(1, "alpha")]])
            .append_query_results([[tag_model(2, "beta")]])
            .append_query_results([[relation_row(3, 1, 2, "conflicts", "")]])
            .append_query_results([[tag_model(1, "alpha"), tag_model(2, "beta")]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let error = TagService::add_relation(
            &ctx,
            AddTagRelation {
                site_id: SITE_ID,
                source_tag: str!("alpha"),
                target_tag: str!("beta"),
                relation_type: TagRelationType::Requires,
                note: None,
            },
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("unsatisfiable"));
    }

    #[tokio::test]
    async fn add_relation_reports_missing_tag() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<site_tag::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let error = TagService::add_relation(
            &ctx,
            AddTagRelation {
                site_id: SITE_ID,
                source_tag: str!("ghost"),
                target_tag: str!("beta"),
                relation_type: TagRelationType::Related,
                note: None,
            },
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("not found"));
    }

    #[tokio::test]
    async fn list_relations_resolves_names_and_skips_orphans() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[
                relation_row(9, 1, 2, "requires", ""),
                relation_row(10, 1, 999, "related", ""),
            ]])
            .append_query_results([[tag_model(1, "alpha"), tag_model(2, "beta")]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let relations = TagService::list_relations(&ctx, SITE_ID).await.unwrap();
        assert_eq!(relations.len(), 1);
        assert_eq!(relations[0].source_tag_name, "alpha");
        assert_eq!(relations[0].target_tag_name, "beta");
    }

    #[tokio::test]
    async fn list_relations_rejects_invalid_stored_type() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[relation_row(9, 1, 2, "bogus", "")]])
            .append_query_results([[tag_model(1, "alpha"), tag_model(2, "beta")]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let error = TagService::list_relations(&ctx, SITE_ID).await.unwrap_err();
        assert!(
            error
                .to_string()
                .contains("invalid stored tag relation type")
        );
    }

    #[tokio::test]
    async fn remove_relation_deletes_row() {
        let db = MockDatabase::new(DbBackend::Postgres).append_exec_results([exec_ok(1)]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        TagService::remove_relation(
            &ctx,
            RemoveTagRelation {
                site_id: SITE_ID,
                site_tag_relation_id: 9,
            },
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn remove_relation_reports_missing_row() {
        let db = MockDatabase::new(DbBackend::Postgres).append_exec_results([exec_ok(0)]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let error = TagService::remove_relation(
            &ctx,
            RemoveTagRelation {
                site_id: SITE_ID,
                site_tag_relation_id: 9,
            },
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("not found"));
    }

    #[tokio::test]
    async fn remove_relation_maps_database_errors() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_exec_errors([DbErr::Custom(str!("offline"))]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let error = TagService::remove_relation(
            &ctx,
            RemoveTagRelation {
                site_id: SITE_ID,
                site_tag_relation_id: 9,
            },
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("failed to access site tags"));
    }

    fn check_input(proposed: &[&str]) -> TagApplicationCheckInput {
        TagApplicationCheckInput {
            site_id: SITE_ID,
            category: None,
            current_tags: Vec::new(),
            proposed_tags: proposed.iter().map(|tag| str!(*tag)).collect(),
            user_role_ids: Vec::new(),
            can_override_locks: false,
            now: Some(fixed_now()),
        }
    }

    #[tokio::test]
    async fn check_application_allows_defined_tag() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_model(false)]])
            .append_query_results([[tag_model(1, "scp")]])
            .append_query_results([empty::<site_tag_role_lock::Model>()])
            .append_query_results([empty::<site_tag_relation::Model>()])
            .append_query_results([empty::<site_tag_rule::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let result = TagService::check_tag_application(&ctx, check_input(&["scp"]))
            .await
            .unwrap();
        assert!(result.allowed);
        assert!(result.violations.is_empty());
    }

    #[tokio::test]
    async fn check_application_rejects_undefined_tag_on_closed_site() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_model(false)]])
            .append_query_results([empty::<site_tag::Model>()])
            .append_query_results([empty::<site_tag_relation::Model>()])
            .append_query_results([empty::<site_tag_rule::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let result = TagService::check_tag_application(&ctx, check_input(&["mystery"]))
            .await
            .unwrap();
        assert!(!result.allowed);
        assert!(matches!(
            result.violations.as_slice(),
            [TagViolation::AdHocTagDisallowed { tag }] if tag == "mystery"
        ));
    }

    #[tokio::test]
    async fn check_application_applies_site_rules() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_model(true)]])
            .append_query_results([empty::<site_tag::Model>()])
            .append_query_results([empty::<site_tag_relation::Model>()])
            .append_query_results([[rule_row(3, "needs-scp", "require_all", &["scp"])]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let result = TagService::check_tag_application(&ctx, check_input(&["tale"]))
            .await
            .unwrap();
        assert!(!result.allowed);
        assert!(matches!(
            result.violations.as_slice(),
            [TagViolation::RuleViolated { rule_name, .. }] if rule_name == "needs-scp"
        ));
    }

    #[tokio::test]
    async fn enforce_page_tags_allows_open_site_without_configuration() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_model(true)]])
            .append_query_results([[count_row("num_items", 0)]])
            .append_query_results([[count_row("num_items", 0)]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        TagService::enforce_page_tags(
            &ctx,
            SITE_ID,
            None,
            &[],
            &[str!("anything")],
            None,
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn enforce_page_tags_rejects_undefined_tag_on_closed_site() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_model(false)]])
            .append_query_results([[count_row("num_items", 0)]])
            .append_query_results([[count_row("num_items", 0)]])
            .append_query_results([empty::<site_tag::Model>()])
            .append_query_results([empty::<site_tag_relation::Model>()])
            .append_query_results([empty::<site_tag_rule::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let error = TagService::enforce_page_tags(
            &ctx,
            SITE_ID,
            None,
            &[],
            &[str!("mystery")],
            None,
        )
        .await
        .unwrap_err();

        assert_eq!(error.error_type, ErrorType::BadRequest);
        assert!(error.to_string().contains("tag validation failed"));
        assert!(
            error
                .to_string()
                .contains("ad-hoc tag 'mystery' is not allowed")
        );
    }

    #[tokio::test]
    async fn enforce_page_tags_reports_missing_requirement_with_note() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_model(false)]])
            .append_query_results([[count_row("num_items", 0)]])
            .append_query_results([[count_row("num_items", 0)]])
            .append_query_results([empty::<site_tag::Model>()])
            .append_query_results([[relation_row(
                4,
                1,
                2,
                "requires",
                "containment first",
            )]])
            .append_query_results([[tag_model(1, "euclid"), tag_model(2, "scp")]])
            .append_query_results([empty::<site_tag_rule::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let error = TagService::enforce_page_tags(
            &ctx,
            SITE_ID,
            None,
            &[],
            &[str!("euclid")],
            None,
        )
        .await
        .unwrap_err();

        assert!(
            error
                .to_string()
                .contains("tag 'euclid' requires 'scp' (containment first)")
        );
    }

    #[tokio::test]
    async fn enforce_page_tags_reports_conflicting_tags() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_model(false)]])
            .append_query_results([[count_row("num_items", 0)]])
            .append_query_results([[count_row("num_items", 0)]])
            .append_query_results([empty::<site_tag::Model>()])
            .append_query_results([[relation_row(4, 1, 2, "conflicts", "")]])
            .append_query_results([[tag_model(1, "alpha"), tag_model(2, "beta")]])
            .append_query_results([empty::<site_tag_rule::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let error = TagService::enforce_page_tags(
            &ctx,
            SITE_ID,
            None,
            &[],
            &[str!("alpha"), str!("beta")],
            None,
        )
        .await
        .unwrap_err();

        assert!(
            error
                .to_string()
                .contains("tag 'alpha' conflicts with 'beta'")
        );
    }

    #[tokio::test]
    async fn enforce_page_tags_admin_actor_passes_locked_tag() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_model(false)]])
            .append_query_results([[count_row("num_items", 0)]])
            .append_query_results([[count_row("num_items", 1)]])
            .append_query_results([[tag_model(2, "staff-only")]])
            .append_query_results([[lock_row(2, 7)]])
            .append_query_results([empty::<site_tag_relation::Model>()])
            .append_query_results([empty::<site_tag_rule::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        TagService::enforce_page_tags(
            &ctx,
            SITE_ID,
            None,
            &[],
            &[str!("staff-only")],
            Some(ADMIN_USER_ID),
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn enforce_page_tags_actor_with_site_edit_permission() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_model(false)]])
            .append_query_results([[count_row("num_items", 0)]])
            .append_query_results([[count_row("num_items", 1)]])
            .append_query_results([[user_role_row(555, 7)]])
            .append_query_results([empty::<site_tag::Model>()])
            .append_query_results([[role_row(7)]])
            .append_query_results([empty::<role::Model>()])
            .append_query_results([empty::<site_tag::Model>()])
            .append_query_results([[edit_permission_row(7)]])
            .append_query_results([[site_model(false)]])
            .append_query_results([[tag_model(2, "staff-only")]])
            .append_query_results([[lock_row(2, 7)]])
            .append_query_results([empty::<site_tag_relation::Model>()])
            .append_query_results([empty::<site_tag_rule::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        TagService::enforce_page_tags(
            &ctx,
            SITE_ID,
            None,
            &[],
            &[str!("staff-only")],
            Some(555),
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn list_rules_maps_stored_definitions() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[rule_row(3, "needs-scp", "require_all", &["scp"])]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let rules = TagService::list_rules(&ctx, SITE_ID).await.unwrap();
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].name, "needs-scp");
        assert_eq!(rules[0].rule_type, TagRuleType::RequireAll);
        assert_eq!(rules[0].tags, ["scp"]);
    }

    #[tokio::test]
    async fn list_rules_rejects_invalid_stored_type() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[rule_row(3, "broken", "bogus", &[])]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let error = TagService::list_rules(&ctx, SITE_ID).await.unwrap_err();
        assert!(error.to_string().contains("unknown tag rule type"));
    }

    fn create_rule_input() -> CreateSiteTagRule {
        CreateSiteTagRule {
            site_id: SITE_ID,
            name: str!(" needs one "),
            rule_type: TagRuleType::RequireAny,
            category_pattern: None,
            trigger_tags: Vec::new(),
            tags: vec![str!("alpha"), str!("beta")],
            min_count: None,
            max_count: None,
            pattern: None,
            message: None,
            enabled: true,
            priority: 0,
        }
    }

    #[tokio::test]
    async fn create_rule_inserts_definition() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<site_tag_rule::Model>()])
            .append_query_results([[rule_row(
                4,
                "needs one",
                "require_any",
                &["alpha", "beta"],
            )]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let rule = TagService::create_rule(&ctx, create_rule_input())
            .await
            .unwrap();
        assert_eq!(rule.site_tag_rule_id, 4);
        assert_eq!(rule.name, "needs one");
        assert_eq!(rule.rule_type, TagRuleType::RequireAny);
    }

    #[tokio::test]
    async fn create_rule_rejects_duplicate_name() {
        let db =
            MockDatabase::new(DbBackend::Postgres).append_query_results([[rule_row(
                4,
                "needs one",
                "require_any",
                &["alpha"],
            )]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let error = TagService::create_rule(&ctx, create_rule_input())
            .await
            .unwrap_err();
        assert!(error.to_string().contains("already exists"));
    }

    #[tokio::test]
    async fn create_rule_rejects_invalid_spec() {
        let db = MockDatabase::new(DbBackend::Postgres);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let mut input = create_rule_input();
        input.tags = Vec::new();
        let error = TagService::create_rule(&ctx, input).await.unwrap_err();
        assert!(
            error
                .to_string()
                .contains("requires at least one target tag")
        );

        let mut input = create_rule_input();
        input.rule_type = TagRuleType::MaxTotalTags;
        input.max_count = None;
        let error = TagService::create_rule(&ctx, input).await.unwrap_err();
        assert!(
            error
                .to_string()
                .contains("max_total_tags rule requires max_count")
        );
    }

    #[tokio::test]
    async fn update_rule_applies_set_fields() {
        let mut updated = rule_row(3, "renamed", "require_all", &["scp"]);
        updated.priority = 5;
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[rule_row(3, "needs-scp", "require_all", &["scp"])]])
            .append_query_results([[updated]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let rule = TagService::update_rule(
            &ctx,
            UpdateSiteTagRule {
                site_id: SITE_ID,
                site_tag_rule_id: 3,
                name: Maybe::Set(str!("renamed")),
                priority: Maybe::Set(5),
                ..Default::default()
            },
        )
        .await
        .unwrap();

        assert_eq!(rule.name, "renamed");
        assert_eq!(rule.priority, 5);
        assert_eq!(rule.rule_type, TagRuleType::RequireAll);
    }

    #[tokio::test]
    async fn update_rule_reports_missing_rule() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<site_tag_rule::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let error = TagService::update_rule(
            &ctx,
            UpdateSiteTagRule {
                site_id: SITE_ID,
                site_tag_rule_id: 404,
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("not found"));
    }

    #[tokio::test]
    async fn update_rule_rejects_invalid_stored_type() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[rule_row(3, "broken", "bogus", &["scp"])]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let error = TagService::update_rule(
            &ctx,
            UpdateSiteTagRule {
                site_id: SITE_ID,
                site_tag_rule_id: 3,
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("unknown stored tag rule type"));
    }

    #[tokio::test]
    async fn delete_rule_removes_row() {
        let db = MockDatabase::new(DbBackend::Postgres).append_exec_results([exec_ok(1)]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        TagService::delete_rule(
            &ctx,
            DeleteSiteTagRule {
                site_id: SITE_ID,
                site_tag_rule_id: 3,
            },
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn delete_rule_reports_missing_row() {
        let db = MockDatabase::new(DbBackend::Postgres).append_exec_results([exec_ok(0)]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let error = TagService::delete_rule(
            &ctx,
            DeleteSiteTagRule {
                site_id: SITE_ID,
                site_tag_rule_id: 3,
            },
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("not found"));
    }

    fn rename_ops() -> Vec<TagMigrationOperation> {
        vec![TagMigrationOperation::Rename {
            from: str!("old"),
            to: str!("new"),
        }]
    }

    #[tokio::test]
    async fn preview_migration_reports_affected_pages() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<site_tag_rule::Model>()])
            .append_query_results([[
                candidate_row(10, 100, "page-one", "Page One", &["old", "keep"]),
                candidate_row(11, 101, "page-two", "Page Two", &["other"]),
            ]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let preview = TagService::preview_migration(
            &ctx,
            TagMigrationPreviewInput {
                site_id: SITE_ID,
                operations: rename_ops(),
                category: None,
                page_ids: None,
                limit: None,
            },
        )
        .await
        .unwrap();

        assert_eq!(preview.total_pages_scanned, 2);
        assert_eq!(preview.affected_pages_count, 1);
        assert!(!preview.has_violations);
        let page = &preview.affected_pages[0];
        assert_eq!(page.page_id, 10);
        assert_eq!(page.added, ["new"]);
        assert_eq!(page.removed, ["old"]);
    }

    #[tokio::test]
    async fn preview_migration_requires_operations() {
        let db = MockDatabase::new(DbBackend::Postgres);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let error = TagService::preview_migration(
            &ctx,
            TagMigrationPreviewInput {
                site_id: SITE_ID,
                operations: Vec::new(),
                category: None,
                page_ids: None,
                limit: None,
            },
        )
        .await
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("requires at least one operation")
        );
    }

    #[tokio::test]
    async fn preview_migration_flags_rule_violations_and_clamps_limit() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[rule_row(3, "needs-scp", "require_all", &["scp"])]])
            .append_query_results([[
                candidate_row(10, 100, "page-one", "Page One", &["old"]),
                candidate_row(11, 101, "page-two", "Page Two", &["old"]),
            ]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let preview = TagService::preview_migration(
            &ctx,
            TagMigrationPreviewInput {
                site_id: SITE_ID,
                operations: rename_ops(),
                category: Some(str!("")),
                page_ids: Some(Vec::new()),
                limit: Some(0),
            },
        )
        .await
        .unwrap();

        assert_eq!(preview.affected_pages_count, 2);
        assert_eq!(preview.affected_pages.len(), 1);
        assert!(preview.has_violations);
        assert!(!preview.affected_pages[0].violations.is_empty());
    }

    #[tokio::test]
    async fn execute_migration_rewrites_changed_pages() {
        let mut latest = sample_revision();
        latest.revision_id = 100;
        latest.revision_number = 3;
        let mut inserted = latest.clone();
        inserted.revision_id = 200;
        inserted.revision_number = 4;
        let mut page = sample_page();
        page.latest_revision_id = Some(100);
        let mut updated_page = page.clone();
        updated_page.latest_revision_id = Some(200);
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[
                candidate_row(10, 100, "sample", "Sample", &["old"]),
                candidate_row(11, 101, "other", "Other", &["untouched"]),
            ]])
            .append_query_results([[latest]])
            .append_query_results([[inserted]])
            .append_query_results([[page]])
            .append_query_results([[updated_page]]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let result = TagService::execute_migration(
            &ctx,
            TagMigrationExecuteInput {
                site_id: SITE_ID,
                operations: rename_ops(),
                category: None,
                page_ids: None,
                comments: None,
                update_tag_catalog: false,
            },
            42,
        )
        .await
        .unwrap();

        assert_eq!(result.migrated_page_count, 1);
        assert_eq!(result.skipped_page_count, 1);
        assert_eq!(result.updated_catalog_tags, 0);
        assert_eq!(result.affected_page_ids, [10]);
    }

    #[tokio::test]
    async fn execute_migration_reports_missing_revision() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[candidate_row(
                10,
                100,
                "sample",
                "Sample",
                &["old"],
            )]])
            .append_query_results([empty::<page_revision::Model>()]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let error = TagService::execute_migration(
            &ctx,
            TagMigrationExecuteInput {
                site_id: SITE_ID,
                operations: rename_ops(),
                category: None,
                page_ids: None,
                comments: None,
                update_tag_catalog: false,
            },
            42,
        )
        .await
        .unwrap_err();

        assert_eq!(error.error_type, ErrorType::PageRevision);
        assert!(error.to_string().contains("missing for page"));
    }

    #[tokio::test]
    async fn execute_migration_counts_catalog_updates() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<BTreeMap<String, Value>>()])
            .append_query_results([[tag_model(7, "old")]])
            .append_exec_results([exec_ok(1)]);
        let (state, transaction) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let result = TagService::execute_migration(
            &ctx,
            TagMigrationExecuteInput {
                site_id: SITE_ID,
                operations: rename_ops(),
                category: None,
                page_ids: None,
                comments: Some(str!("cleanup")),
                update_tag_catalog: true,
            },
            42,
        )
        .await
        .unwrap();

        assert_eq!(result.migrated_page_count, 0);
        assert_eq!(result.updated_catalog_tags, 1);
    }

    fn rename(from: &str, to: &str) -> TagMigrationOperation {
        TagMigrationOperation::Rename {
            from: str!(from),
            to: str!(to),
        }
    }

    fn replace(from: &str, to: &[&str]) -> TagMigrationOperation {
        TagMigrationOperation::Replace {
            from: str!(from),
            to: to.iter().map(|tag| str!(*tag)).collect(),
        }
    }

    async fn sent_statements(
        database: DatabaseConnection,
        transaction: DatabaseTransaction,
    ) -> Vec<String> {
        transaction.commit().await.unwrap();
        database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .filter(|sql| sql != "BEGIN" && sql != "COMMIT")
            .collect()
    }

    async fn migrate_catalog(
        db: MockDatabase,
        ops: &[TagMigrationOperation],
    ) -> (Result<usize>, Vec<String>) {
        let database = db.into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let updated =
            TagService::apply_migration_to_catalog(&ctx, SITE_ID, ops, fixed_now()).await;
        drop(ctx);
        drop(state);
        (updated, sent_statements(database, transaction).await)
    }

    async fn write_role_locks(
        db: MockDatabase,
        role_ids: &[i64],
    ) -> (Result<()>, Vec<String>) {
        let database = db.into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let result =
            TagService::replace_role_locks(&ctx, 12, role_ids, fixed_now()).await;
        drop(ctx);
        drop(state);
        (result, sent_statements(database, transaction).await)
    }

    #[tokio::test]
    async fn catalog_migration_preloads_and_locks_every_name_once() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([empty::<site_tag::Model>()]);
        let ops = [
            rename("b", "a"),
            TagMigrationOperation::Remove { tag: str!("c") },
            rename("a", "c"),
            TagMigrationOperation::AddIfPresent {
                when_present: str!("x"),
                add: str!("y"),
            },
        ];
        let (updated, statements) = migrate_catalog(db, &ops).await;

        assert_eq!(updated.unwrap(), 0);
        assert_eq!(statements.len(), 1, "{statements:?}");
        assert!(statements[0].contains("ANY(ARRAY ['a','b','c'])"));
        assert!(statements[0].ends_with("FOR UPDATE"), "{statements:?}");
    }

    #[tokio::test]
    async fn catalog_migration_without_catalog_operations_sends_no_query() {
        let add_only = [TagMigrationOperation::AddIfPresent {
            when_present: str!("x"),
            add: str!("y"),
        }];
        for ops in [&[][..], &add_only[..]] {
            let db = MockDatabase::new(DbBackend::Postgres);
            let (updated, statements) = migrate_catalog(db, ops).await;
            assert_eq!(updated.unwrap(), 0);
            assert!(statements.is_empty(), "{statements:?}");
        }
    }

    #[tokio::test]
    async fn catalog_migration_merges_rename_into_existing_target() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[tag_model(7, "old"), tag_model(8, "new")]])
            .append_exec_results([exec_ok(1)]);
        let (updated, statements) = migrate_catalog(db, &rename_ops()).await;

        assert_eq!(updated.unwrap(), 1);
        assert_eq!(statements.len(), 2, "{statements:?}");
        assert!(statements[1].starts_with("DELETE FROM"), "{statements:?}");
        assert!(statements[1].contains("(7)"), "{statements:?}");
    }

    #[tokio::test]
    async fn catalog_migration_writes_each_kind_of_change_in_one_statement() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[
                tag_model(1, "gone"),
                tag_model(2, "stale"),
                tag_model(3, "first"),
                tag_model(4, "second"),
            ]])
            .append_exec_results([exec_ok(2), exec_ok(2), exec_ok(2)]);
        let ops = [
            TagMigrationOperation::Remove { tag: str!("gone") },
            replace("stale", &["fresh-b", "fresh-a", "first"]),
            rename("first", "third"),
            rename("second", "fourth"),
        ];
        let (updated, statements) = migrate_catalog(db, &ops).await;

        assert_eq!(updated.unwrap(), 6);
        assert_eq!(statements.len(), 4, "{statements:?}");
        assert!(statements[1].starts_with("DELETE FROM"), "{statements:?}");
        assert!(statements[1].contains("(1, 2)"), "{statements:?}");
        assert!(statements[2].starts_with("UPDATE site_tag SET name = renamed.name"));
        assert!(statements[2].contains("ARRAY [3,4]"), "{statements:?}");
        assert!(statements[2].contains("ARRAY ['third','fourth']"));
        assert!(statements[3].starts_with("INSERT INTO site_tag"));
        assert!(statements[3].contains("ARRAY ['fresh-b','fresh-a']"));
    }

    #[tokio::test]
    async fn catalog_migration_parks_tags_that_trade_names() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[tag_model(1, "a"), tag_model(2, "b")]])
            .append_exec_results([exec_ok(2), exec_ok(2)]);
        let ops = [rename("a", "spare"), rename("b", "a"), rename("spare", "b")];
        let (updated, statements) = migrate_catalog(db, &ops).await;

        assert_eq!(updated.unwrap(), 3);
        assert_eq!(statements.len(), 3, "{statements:?}");
        assert!(statements[1].contains("'renaming ' || site_tag_id"));
        assert!(statements[1].contains("ARRAY [1,2]"), "{statements:?}");
        assert!(statements[2].contains("ARRAY ['b','a']"), "{statements:?}");
    }

    #[tokio::test]
    async fn catalog_migration_maps_errors_from_every_statement() {
        let ops = [
            rename("a", "spare"),
            rename("b", "a"),
            rename("spare", "b"),
            replace("stale", &["fresh"]),
        ];
        let offline = || DbErr::Custom(str!("offline"));

        let db = MockDatabase::new(DbBackend::Postgres).append_query_errors([offline()]);
        let (updated, statements) = migrate_catalog(db, &ops).await;
        assert_eq!(updated.unwrap_err().error_type, ErrorType::Page);
        assert_eq!(statements.len(), 1, "{statements:?}");

        for successful_writes in 0..4 {
            let db = MockDatabase::new(DbBackend::Postgres)
                .append_query_results([[
                    tag_model(1, "a"),
                    tag_model(2, "b"),
                    tag_model(3, "stale"),
                ]])
                .append_exec_results(vec![exec_ok(1); successful_writes])
                .append_exec_errors([offline()]);
            let (updated, statements) = migrate_catalog(db, &ops).await;
            assert_eq!(updated.unwrap_err().error_type, ErrorType::Page);
            assert_eq!(statements.len(), successful_writes + 2, "{statements:?}");
        }
    }

    #[tokio::test]
    async fn role_locks_are_deduplicated_and_inserted_together_after_delete() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_exec_results([exec_ok(1), exec_ok(2)]);
        let (result, statements) = write_role_locks(db, &[9, 7, 9, 7]).await;

        result.unwrap();
        assert_eq!(statements.len(), 2, "{statements:?}");
        assert!(statements[0].starts_with("DELETE FROM"), "{statements:?}");
        assert!(statements[1].starts_with("INSERT INTO"), "{statements:?}");
        assert_eq!(statements[1].matches("(12, ").count(), 2, "{statements:?}");
        let role_7 = statements[1].find("(12, 7,").unwrap();
        let role_9 = statements[1].find("(12, 9,").unwrap();
        assert!(role_7 < role_9, "{statements:?}");
    }

    #[tokio::test]
    async fn clearing_role_locks_only_deletes() {
        let db = MockDatabase::new(DbBackend::Postgres).append_exec_results([exec_ok(3)]);
        let (result, statements) = write_role_locks(db, &[]).await;

        result.unwrap();
        assert_eq!(statements.len(), 1, "{statements:?}");
        assert!(statements[0].starts_with("DELETE FROM"), "{statements:?}");
    }

    #[tokio::test]
    async fn role_lock_writes_map_database_errors() {
        for successful_writes in 0..2 {
            let db = MockDatabase::new(DbBackend::Postgres)
                .append_exec_results(vec![exec_ok(1); successful_writes])
                .append_exec_errors([DbErr::Custom(str!("offline"))]);
            let (result, statements) = write_role_locks(db, &[7]).await;

            assert_eq!(result.unwrap_err().error_type, ErrorType::Page);
            assert_eq!(statements.len(), successful_writes + 1, "{statements:?}");
        }
    }

    #[tokio::test]
    async fn update_rejects_roles_from_another_site_before_touching_locks() {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[tag_model(7, "scp")]])
            .append_query_results([[tag_model(7, "scp")]])
            .append_query_results([[role_row(7)]])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);

        let error = TagService::update(
            &ctx,
            UpdateSiteTag {
                site_id: SITE_ID,
                site_tag_id: Some(7),
                name: None,
                description_wikitext: Maybe::Unset,
                lock_start_at: Maybe::Unset,
                lock_end_at: Maybe::Unset,
                locked_role_ids: Maybe::Set(vec![7, 8, 7]),
            },
        )
        .await
        .unwrap_err();
        drop(ctx);
        drop(state);

        assert_eq!(error.error_type, ErrorType::Role);
        let statements = sent_statements(database, transaction).await;
        assert!(!statements.iter().any(|sql| sql.contains("role_lock")));
    }

    #[test]
    fn format_tag_violation_error_maps_locks_to_permission_denied() {
        let role_err =
            TagService::format_tag_violation_error(&[TagViolation::RoleLocked {
                tag: str!("in-deletion"),
                required_role_ids: vec![7],
                description_wikitext: str!("Staff process tag"),
            }]);
        assert_eq!(role_err.error_type, ErrorType::PermissionDenied);
        assert!(role_err.to_string().contains("in-deletion"));

        let time_err =
            TagService::format_tag_violation_error(&[TagViolation::TimeLocked {
                tag: str!("contest-2026"),
                lock_start_at: None,
                lock_end_at: None,
            }]);
        assert_eq!(time_err.error_type, ErrorType::PermissionDenied);
        assert!(time_err.to_string().contains("contest-2026"));
    }

    #[test]
    fn format_tag_violation_error_maps_ad_hoc_and_relations_to_bad_request() {
        let err = TagService::format_tag_violation_error(&[
            TagViolation::AdHocTagDisallowed {
                tag: str!("unknown"),
            },
            TagViolation::MissingRequiredTag {
                tag: str!("euclid"),
                required_tag: str!("scp"),
                note: String::new(),
            },
            TagViolation::ConflictingTags {
                tag: str!("euclid"),
                conflicting_tag: str!("keter"),
                note: String::new(),
            },
        ]);
        assert_eq!(err.error_type, ErrorType::BadRequest);
        let msg = err.to_string();
        assert!(msg.contains("unknown"));
        assert!(msg.contains("requires tag 'scp'"));
        assert!(msg.contains("conflicts with tag 'keter'"));
    }

    #[test]
    fn tag_sql_queries_join_page_revision_on_revision_id() {
        let migration_sql =
            build_migration_candidates_sql(&["p.site_id = $1".to_owned()]);
        assert!(!migration_sql.contains("pr.page_revision_id"));
        assert!(
            migration_sql.contains(
                "JOIN page_revision pr ON pr.revision_id = p.latest_revision_id"
            )
        );
        assert!(!COUNT_TAG_USAGE_SQL.contains("pr.page_revision_id"));
        assert!(
            COUNT_TAG_USAGE_SQL.contains(
                "JOIN page_revision pr ON pr.revision_id = p.latest_revision_id"
            )
        );
    }
}
