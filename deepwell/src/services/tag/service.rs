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
    apply_migration_operations, format_migration_comment, validate_migration_operations,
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
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, ConnectionTrait, DatabaseBackend,
    EntityTrait, FromQueryResult, IntoActiveModel, PaginatorTrait, QueryFilter,
    QueryOrder, Set, Statement, Value,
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
                let roles = user_role::Entity::find()
                    .filter(user_role::Column::UserId.eq(uid))
                    .all(ctx.transaction())
                    .await
                    .or_raise(Self::make_error)?;
                let role_ids: Vec<i64> = roles.into_iter().map(|r| r.role_id).collect();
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
        let mut updated = 0usize;
        for op in ops {
            match op {
                TagMigrationOperation::Rename { from, to } => {
                    let source = site_tag::Entity::find()
                        .filter(site_tag::Column::SiteId.eq(site_id))
                        .filter(site_tag::Column::Name.eq(from.clone()))
                        .one(ctx.transaction())
                        .await
                        .or_raise(Self::make_error)?;
                    if let Some(src_model) = source {
                        let target = site_tag::Entity::find()
                            .filter(site_tag::Column::SiteId.eq(site_id))
                            .filter(site_tag::Column::Name.eq(to.clone()))
                            .one(ctx.transaction())
                            .await
                            .or_raise(Self::make_error)?;
                        if target.is_some() {
                            site_tag::Entity::delete_by_id(src_model.site_tag_id)
                                .exec(ctx.transaction())
                                .await
                                .or_raise(Self::make_error)?;
                        } else {
                            let mut active = src_model.into_active_model();
                            active.name = Set(to.clone());
                            active.updated_at = Set(now);
                            active
                                .update(ctx.transaction())
                                .await
                                .or_raise(Self::make_error)?;
                        }
                        updated += 1;
                    }
                }
                TagMigrationOperation::Remove { tag } => {
                    let res = site_tag::Entity::delete_many()
                        .filter(site_tag::Column::SiteId.eq(site_id))
                        .filter(site_tag::Column::Name.eq(tag.clone()))
                        .exec(ctx.transaction())
                        .await
                        .or_raise(Self::make_error)?;
                    if res.rows_affected > 0 {
                        updated += 1;
                    }
                }
                TagMigrationOperation::Replace { from, to } => {
                    let res = site_tag::Entity::delete_many()
                        .filter(site_tag::Column::SiteId.eq(site_id))
                        .filter(site_tag::Column::Name.eq(from.clone()))
                        .exec(ctx.transaction())
                        .await
                        .or_raise(Self::make_error)?;
                    if res.rows_affected > 0 {
                        updated += 1;
                    }
                    for target in to {
                        let exists = site_tag::Entity::find()
                            .filter(site_tag::Column::SiteId.eq(site_id))
                            .filter(site_tag::Column::Name.eq(target.clone()))
                            .one(ctx.transaction())
                            .await
                            .or_raise(Self::make_error)?;
                        if exists.is_none() {
                            site_tag::ActiveModel {
                                site_id: Set(site_id),
                                name: Set(target.clone()),
                                description_wikitext: Set(String::new()),
                                created_at: Set(now),
                                updated_at: Set(now),
                                ..Default::default()
                            }
                            .insert(ctx.transaction())
                            .await
                            .or_raise(Self::make_error)?;
                            updated += 1;
                        }
                    }
                }
                TagMigrationOperation::AddIfPresent { .. } => {}
            }
        }
        Ok(updated)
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

        for &role_id in role_ids {
            site_tag_role_lock::ActiveModel {
                site_tag_id: Set(site_tag_id),
                role_id: Set(role_id),
                created_at: Set(now),
            }
            .insert(ctx.transaction())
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
mod tests {
    use super::*;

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
