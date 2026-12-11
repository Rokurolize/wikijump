/*
 * services/settings_transfer/service/import_forum.rs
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

use super::SettingsTransferService;
use super::validation::ImportFailure;
use crate::models::forum_category::{
    self, Entity as ForumCategory, Model as ForumCategoryModel,
};
use crate::models::forum_group::{self, Entity as ForumGroup, Model as ForumGroupModel};
use crate::services::ServiceContext;
use crate::services::settings_transfer::structs::{
    CATEGORY_FORUM_STRUCTURE, ForumCategorySettingsDocument,
    ForumStructureSettingsDocument,
};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, QueryFilter, QueryOrder, Set,
};
use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

impl SettingsTransferService {
    pub(super) async fn apply_forum_structure(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        structure: &ForumStructureSettingsDocument,
        actor_user_id: i64,
        _ip_address: IpAddr,
    ) -> std::result::Result<(), ImportFailure> {
        // Validate groups.
        let mut seen_group_names = BTreeSet::new();
        for (index, group) in structure.groups.iter().enumerate() {
            let name = group.name.trim();
            if name.is_empty() {
                return Err(ImportFailure::new(
                    CATEGORY_FORUM_STRUCTURE,
                    Some("groups.name"),
                    format!("group record {index}: name cannot be empty"),
                ));
            }
            if !seen_group_names.insert(name.to_string()) {
                return Err(ImportFailure::new(
                    CATEGORY_FORUM_STRUCTURE,
                    Some("groups.name"),
                    format!("group record {index}: duplicate group name '{name}'"),
                ));
            }
            if group.sort_index < 0 {
                return Err(ImportFailure::new(
                    CATEGORY_FORUM_STRUCTURE,
                    Some("groups.sort_index"),
                    format!(
                        "group '{name}': sort_index cannot be negative, got {}",
                        group.sort_index,
                    ),
                ));
            }
        }

        let mut seen_group_sorts = BTreeSet::new();
        for group in &structure.groups {
            let name = group.name.trim();
            if !seen_group_sorts.insert(group.sort_index) {
                return Err(ImportFailure::new(
                    CATEGORY_FORUM_STRUCTURE,
                    Some("groups.sort_index"),
                    format!(
                        "group '{name}': duplicate sort_index {} within document",
                        group.sort_index,
                    ),
                ));
            }
        }

        let txn = ctx.transaction();

        // Load existing active groups for site.
        let existing_groups = ForumGroup::find()
            .filter(
                Condition::all()
                    .add(forum_group::Column::SiteId.eq(site_id))
                    .add(forum_group::Column::DeletedAt.is_null()),
            )
            .order_by_asc(forum_group::Column::SortIndex)
            .all(txn)
            .await
            .map_err(|err| {
                ImportFailure::new(
                    CATEGORY_FORUM_STRUCTURE,
                    None,
                    format!("failed to load existing forum groups: {err}"),
                )
            })?;

        let mut existing_groups_by_name: BTreeMap<String, ForumGroupModel> =
            BTreeMap::new();
        for group in existing_groups {
            existing_groups_by_name.insert(group.name.clone(), group);
        }

        // Validate categories: key uniqueness, parent resolution, structural checks.
        let mut seen_category_keys = BTreeSet::new();
        let mut seen_category_sorts_by_group: BTreeMap<String, BTreeSet<i32>> =
            BTreeMap::new();
        for (index, category) in structure.categories.iter().enumerate() {
            let cat_name = category.name.trim();
            let group_name = category.group.trim();
            if cat_name.is_empty() {
                return Err(ImportFailure::new(
                    CATEGORY_FORUM_STRUCTURE,
                    Some("categories.name"),
                    format!("category record {index}: name cannot be empty"),
                ));
            }
            if group_name.is_empty() {
                return Err(ImportFailure::new(
                    CATEGORY_FORUM_STRUCTURE,
                    Some("categories.group"),
                    format!(
                        "category record {index} ('{cat_name}'): group cannot be empty"
                    ),
                ));
            }
            if !seen_group_names.contains(group_name)
                && !existing_groups_by_name.contains_key(group_name)
            {
                return Err(ImportFailure::new(
                    CATEGORY_FORUM_STRUCTURE,
                    Some("categories.group"),
                    format!(
                        "category record {index} ('{cat_name}'): parent group '{group_name}' does not exist on site and is not in the import",
                    ),
                ));
            }
            let key = (group_name.to_string(), cat_name.to_string());
            if !seen_category_keys.insert(key) {
                return Err(ImportFailure::new(
                    CATEGORY_FORUM_STRUCTURE,
                    Some("categories.name"),
                    format!(
                        "category record {index}: duplicate category key ('{group_name}', '{cat_name}')",
                    ),
                ));
            }
            if category.sort_index < 0 {
                return Err(ImportFailure::new(
                    CATEGORY_FORUM_STRUCTURE,
                    Some("categories.sort_index"),
                    format!(
                        "category '{cat_name}' in group '{group_name}': sort_index cannot be negative, got {}",
                        category.sort_index,
                    ),
                ));
            }
            let sorts = seen_category_sorts_by_group
                .entry(group_name.to_string())
                .or_default();
            if !sorts.insert(category.sort_index) {
                return Err(ImportFailure::new(
                    CATEGORY_FORUM_STRUCTURE,
                    Some("categories.sort_index"),
                    format!(
                        "category '{cat_name}' in group '{group_name}': duplicate sort_index {} within group",
                        category.sort_index,
                    ),
                ));
            }
            if let Some(max_nest_level) = category.max_nest_level
                && !(0..=10).contains(&max_nest_level)
            {
                return Err(ImportFailure::new(
                    CATEGORY_FORUM_STRUCTURE,
                    Some("categories.max_nest_level"),
                    format!(
                        "category '{cat_name}' in group '{group_name}': max_nest_level must be between 0 and 10, got {max_nest_level}",
                    ),
                ));
            }
        }

        // Check for sort_index conflicts with non-imported active groups.
        for group in &structure.groups {
            let name = group.name.trim();
            for (existing_name, existing) in &existing_groups_by_name {
                if seen_group_names.contains(existing_name) {
                    continue;
                }
                if existing.sort_index == group.sort_index {
                    return Err(ImportFailure::new(
                        CATEGORY_FORUM_STRUCTURE,
                        Some("groups.sort_index"),
                        format!(
                            "group '{name}': sort_index {} conflicts with existing non-imported group '{existing_name}'",
                            group.sort_index,
                        ),
                    ));
                }
            }
        }

        let group_temp_base = {
            let max_existing = existing_groups_by_name
                .values()
                .map(|g| g.sort_index)
                .max()
                .unwrap_or(0);
            let max_target = structure
                .groups
                .iter()
                .map(|g| g.sort_index)
                .max()
                .unwrap_or(0);
            max_existing
                .max(max_target)
                .saturating_add(1_000_000)
                .max(1_000_000_000)
        };

        // Phase A: assign temporary sort_indexes to imported groups that exist.
        for (i, group) in structure.groups.iter().enumerate() {
            let name = group.name.trim();
            if let Some(existing) = existing_groups_by_name.get(name) {
                let temp = group_temp_base.checked_add(i as i32).ok_or_else(|| {
                    ImportFailure::new(
                        CATEGORY_FORUM_STRUCTURE,
                        Some("groups.sort_index"),
                        format!("group '{name}': temporary sort_index overflow"),
                    )
                })?;
                let model = forum_group::ActiveModel {
                    forum_group_id: Set(existing.forum_group_id),
                    sort_index: Set(temp),
                    updated_by: Set(Some(actor_user_id)),
                    updated_at: Set(Some(crate::utils::now())),
                    ..Default::default()
                };
                let updated = model.update(txn).await.map_err(|err| {
                    ImportFailure::new(
                        CATEGORY_FORUM_STRUCTURE,
                        Some("groups.sort_index"),
                        format!(
                            "group '{name}': failed to assign temporary sort_index: {err}"
                        ),
                    )
                })?;
                existing_groups_by_name.insert(name.to_string(), updated);
            }
        }

        // Phase B: create or update groups with final values.
        for group in &structure.groups {
            let name = group.name.trim();
            if let Some(existing) = existing_groups_by_name.get(name) {
                let model = forum_group::ActiveModel {
                    forum_group_id: Set(existing.forum_group_id),
                    name: Set(name.to_string()),
                    description: Set(group.description.clone()),
                    visible: Set(group.visible),
                    sort_index: Set(group.sort_index),
                    updated_by: Set(Some(actor_user_id)),
                    updated_at: Set(Some(crate::utils::now())),
                    ..Default::default()
                };
                let updated = model.update(txn).await.map_err(|err| {
                    ImportFailure::new(
                        CATEGORY_FORUM_STRUCTURE,
                        Some("groups"),
                        format!("group '{name}': failed to update group: {err}"),
                    )
                })?;
                existing_groups_by_name.insert(name.to_string(), updated);
            } else {
                let model = forum_group::ActiveModel {
                    site_id: Set(site_id),
                    created_by: Set(actor_user_id),
                    name: Set(name.to_string()),
                    description: Set(group.description.clone()),
                    visible: Set(group.visible),
                    sort_index: Set(group.sort_index),
                    from_wikidot: Set(false),
                    ..Default::default()
                };
                let created = model.insert(txn).await.map_err(|err| {
                    ImportFailure::new(
                        CATEGORY_FORUM_STRUCTURE,
                        Some("groups"),
                        format!("group '{name}': failed to create group: {err}"),
                    )
                })?;
                existing_groups_by_name.insert(name.to_string(), created);
            }
        }

        // Group imported categories by parent group name.
        let mut categories_by_group: BTreeMap<
            String,
            Vec<&ForumCategorySettingsDocument>,
        > = BTreeMap::new();
        for category in &structure.categories {
            categories_by_group
                .entry(category.group.trim().to_string())
                .or_default()
                .push(category);
        }

        // Apply categories per group.
        for (group_name, group_categories) in &categories_by_group {
            let group_model =
                existing_groups_by_name.get(group_name).ok_or_else(|| {
                    ImportFailure::new(
                        CATEGORY_FORUM_STRUCTURE,
                        Some("categories.group"),
                        format!("category references unknown group '{group_name}'"),
                    )
                })?;
            let forum_group_id = group_model.forum_group_id;

            let existing_categories = ForumCategory::find()
                .filter(
                    Condition::all()
                        .add(forum_category::Column::ForumGroupId.eq(forum_group_id))
                        .add(forum_category::Column::DeletedAt.is_null()),
                )
                .order_by_asc(forum_category::Column::SortIndex)
                .all(txn)
                .await
                .map_err(|err| {
                    ImportFailure::new(
                        CATEGORY_FORUM_STRUCTURE,
                        Some("categories"),
                        format!(
                            "group '{group_name}': failed to load existing categories: {err}"
                        ),
                    )
                })?;

            let mut existing_cats_by_name: BTreeMap<String, ForumCategoryModel> =
                BTreeMap::new();
            for cat in existing_categories {
                existing_cats_by_name.insert(cat.name.clone(), cat);
            }

            let imported_cat_names: BTreeSet<String> = group_categories
                .iter()
                .map(|c| c.name.trim().to_string())
                .collect();

            // Check conflicts with non-imported categories in this group.
            for category in group_categories {
                let cat_name = category.name.trim();
                for (existing_name, existing) in &existing_cats_by_name {
                    if imported_cat_names.contains(existing_name) {
                        continue;
                    }
                    if existing.sort_index == category.sort_index {
                        return Err(ImportFailure::new(
                            CATEGORY_FORUM_STRUCTURE,
                            Some("categories.sort_index"),
                            format!(
                                "group '{group_name}', category '{cat_name}': sort_index {} conflicts with existing non-imported category '{existing_name}'",
                                category.sort_index,
                            ),
                        ));
                    }
                }
            }

            let cat_temp_base = {
                let max_existing = existing_cats_by_name
                    .values()
                    .map(|c| c.sort_index)
                    .max()
                    .unwrap_or(0);
                let max_target = group_categories
                    .iter()
                    .map(|c| c.sort_index)
                    .max()
                    .unwrap_or(0);
                max_existing
                    .max(max_target)
                    .saturating_add(1_000_000)
                    .max(1_000_000_000)
            };

            // Phase A: temp sort_indexes for existing imported categories.
            for (i, category) in group_categories.iter().enumerate() {
                let cat_name = category.name.trim();
                if let Some(existing) = existing_cats_by_name.get(cat_name) {
                    let temp = cat_temp_base.checked_add(i as i32).ok_or_else(|| {
                        ImportFailure::new(
                            CATEGORY_FORUM_STRUCTURE,
                            Some("categories.sort_index"),
                            format!(
                                "group '{group_name}', category '{cat_name}': temporary sort_index overflow",
                            ),
                        )
                    })?;
                    let model = forum_category::ActiveModel {
                        forum_category_id: Set(existing.forum_category_id),
                        sort_index: Set(temp),
                        updated_by: Set(Some(actor_user_id)),
                        updated_at: Set(Some(crate::utils::now())),
                        ..Default::default()
                    };
                    let updated = model.update(txn).await.map_err(|err| {
                        ImportFailure::new(
                            CATEGORY_FORUM_STRUCTURE,
                            Some("categories.sort_index"),
                            format!(
                                "group '{group_name}', category '{cat_name}': failed to assign temporary sort_index: {err}",
                            ),
                        )
                    })?;
                    existing_cats_by_name.insert(cat_name.to_string(), updated);
                }
            }

            // Phase B: create or update categories with final values.
            for category in group_categories {
                let cat_name = category.name.trim();
                if let Some(existing) = existing_cats_by_name.get(cat_name) {
                    let model = forum_category::ActiveModel {
                        forum_category_id: Set(existing.forum_category_id),
                        name: Set(cat_name.to_string()),
                        description: Set(category.description.clone()),
                        sort_index: Set(category.sort_index),
                        max_nest_level: Set(category.max_nest_level),
                        per_page_discussion: Set(category.per_page_discussion),
                        layout: Set(category.layout.clone()),
                        updated_by: Set(Some(actor_user_id)),
                        updated_at: Set(Some(crate::utils::now())),
                        ..Default::default()
                    };
                    model.update(txn).await.map_err(|err| {
                        ImportFailure::new(
                            CATEGORY_FORUM_STRUCTURE,
                            Some("categories"),
                            format!(
                                "group '{group_name}', category '{cat_name}': failed to update category: {err}",
                            ),
                        )
                    })?;
                } else {
                    let model = forum_category::ActiveModel {
                        forum_group_id: Set(forum_group_id),
                        site_id: Set(site_id),
                        created_by: Set(actor_user_id),
                        name: Set(cat_name.to_string()),
                        description: Set(category.description.clone()),
                        sort_index: Set(category.sort_index),
                        from_wikidot: Set(false),
                        max_nest_level: Set(category.max_nest_level),
                        per_page_discussion: Set(category.per_page_discussion),
                        layout: Set(category.layout.clone()),
                        ..Default::default()
                    };
                    model.insert(txn).await.map_err(|err| {
                        ImportFailure::new(
                            CATEGORY_FORUM_STRUCTURE,
                            Some("categories"),
                            format!(
                                "group '{group_name}', category '{cat_name}': failed to create category: {err}",
                            ),
                        )
                    })?;
                }
            }
        }

        Ok(())
    }
}
