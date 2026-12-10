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

use super::structs::{
    AddTagRelation, CreateSiteTag, DeleteSiteTag, RemoveTagRelation,
    TagApplicationCheckInput, TagApplicationCheckResult, TagDefinition, TagRelation,
    TagRelationRule, TagRelationType, TagRuleSnapshot, UpdateSiteTag,
};
use super::validation::{
    check_tag_graph_satisfiability, evaluate_tag_application, filter_recommendable_tags,
    normalize_tag_name, validate_description_wikitext, validate_relation_note,
    validate_time_lock_window,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::{role, site_tag, site_tag_relation, site_tag_role_lock};
use crate::services::{ServiceContext, SiteService};
use crate::types::{Maybe, Reference};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseBackend, EntityTrait,
    IntoActiveModel, QueryFilter, QueryOrder, Set, Statement,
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
        Ok(evaluate_tag_application(
            site.allow_ad_hoc_tags,
            &defined_map,
            &relation_rules,
            &input.current_tags,
            &input.proposed_tags,
            &input.user_role_ids,
            input.can_override_locks,
            now,
        ))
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
            "SELECT COUNT(*)::BIGINT AS count \
             FROM page p \
             JOIN page_revision pr ON pr.page_revision_id = p.latest_revision_id \
             WHERE p.site_id = $1 AND p.deleted_at IS NULL AND $2 = ANY(pr.tags)",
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
