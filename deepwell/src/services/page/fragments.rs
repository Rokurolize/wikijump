/*
 * services/page/fragments.rs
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

use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page::{self, Entity as Page, Model as PageModel};
use crate::models::page_parent::{self, Entity as PageParent};
use crate::services::ServiceContext;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QuerySelect};
use std::collections::{HashSet, VecDeque};

const FRAGMENT_CATEGORY_PREFIX: &str = "fragment:";

/// Returns true when `slug` belongs to the `fragment:` category.
pub fn is_fragment_slug(slug: &str) -> bool {
    let trimmed = slug.trim();
    if trimmed.len() <= FRAGMENT_CATEGORY_PREFIX.len() {
        return false;
    }
    let (prefix, rest) = trimmed.split_at(FRAGMENT_CATEGORY_PREFIX.len());
    prefix.eq_ignore_ascii_case(FRAGMENT_CATEGORY_PREFIX) && !rest.trim().is_empty()
}

/// Resolves whether deleting a parent page should cascade soft-deletion to its
/// fragment child pages, combining the site default with an optional per-call override.
#[inline]
pub const fn resolve_fragment_cascade(
    site_delete_fragments_with_parent: bool,
    explicit_override: Option<bool>,
) -> bool {
    match explicit_override {
        Some(value) => value,
        None => site_delete_fragments_with_parent,
    }
}

/// Builds the revision comment recorded on soft-deleted fragment child pages.
pub fn fragment_cascade_delete_comment(
    parent_slug: &str,
    parent_comment: &str,
) -> String {
    let trimmed = parent_comment.trim();
    if trimmed.is_empty() {
        format!("Soft-deleted with parent page '{parent_slug}'")
    } else {
        format!("Soft-deleted with parent page '{parent_slug}': {trimmed}")
    }
}

/// Collects all active (`deleted_at IS NULL`) fragment descendants of `parent_page_id`
/// in `site_id`, walking `page_parent` links with cycle protection and returning
/// them in deterministic `(slug, page_id)` order.
pub async fn collect_active_fragment_children(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    parent_page_id: i64,
) -> Result<Vec<PageModel>> {
    let txn = ctx.transaction();
    let make_error = || {
        Error::new(
            format!(
                "failed to collect active fragment children for page ID {parent_page_id} in site ID {site_id}"
            ),
            ErrorType::Page,
        )
    };

    let mut visited = HashSet::from([parent_page_id]);
    let mut frontier = VecDeque::from([parent_page_id]);
    let mut fragments = Vec::new();

    while let Some(current_parent_id) = frontier.pop_front() {
        let child_ids = PageParent::find()
            .select_only()
            .column(page_parent::Column::ChildPageId)
            .filter(page_parent::Column::ParentPageId.eq(current_parent_id))
            .into_tuple::<i64>()
            .all(txn)
            .await
            .or_raise(make_error)?;

        let unseen_child_ids = child_ids
            .into_iter()
            .filter(|child_id| visited.insert(*child_id))
            .collect::<Vec<_>>();
        if unseen_child_ids.is_empty() {
            continue;
        }

        let active_children = Page::find()
            .filter(page::Column::SiteId.eq(site_id))
            .filter(page::Column::DeletedAt.is_null())
            .filter(page::Column::PageId.is_in(unseen_child_ids))
            .all(txn)
            .await
            .or_raise(make_error)?;

        for child in active_children {
            if is_fragment_slug(&child.slug) {
                frontier.push_back(child.page_id);
                fragments.push(child);
            }
        }
    }

    fragments.sort_by(|left, right| {
        left.slug
            .cmp(&right.slug)
            .then_with(|| left.page_id.cmp(&right.page_id))
    });
    Ok(fragments)
}

#[cfg(test)]
mod tests {
    use super::{
        fragment_cascade_delete_comment, is_fragment_slug, resolve_fragment_cascade,
    };

    #[test]
    fn detects_fragment_category_slugs() {
        assert!(is_fragment_slug("fragment:scp-173-0"));
        assert!(is_fragment_slug("FRAGMENT:Offset-1"));
        assert!(is_fragment_slug("  fragment:nested-part  "));
        assert!(!is_fragment_slug("fragment:"));
        assert!(!is_fragment_slug("fragment:   "));
        assert!(!is_fragment_slug("scp-173"));
        assert!(!is_fragment_slug("fragments:scp-173"));
        assert!(!is_fragment_slug("component:fragment-helper"));
    }

    #[test]
    fn resolves_fragment_cascade_policy_with_override_precedence() {
        assert!(!resolve_fragment_cascade(false, None));
        assert!(resolve_fragment_cascade(true, None));
        assert!(resolve_fragment_cascade(false, Some(true)));
        assert!(!resolve_fragment_cascade(true, Some(false)));
    }

    #[test]
    fn formats_fragment_cascade_delete_comment() {
        assert_eq!(
            fragment_cascade_delete_comment("scp-173", ""),
            "Soft-deleted with parent page 'scp-173'"
        );
        assert_eq!(
            fragment_cascade_delete_comment("scp-173", "  Author request  "),
            "Soft-deleted with parent page 'scp-173': Author request"
        );
    }
}
