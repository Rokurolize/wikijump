/*
 * types/page_milestone_sort.rs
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

use crate::models::page;

/// Timestamp that orders the incarnations of a page slug.
#[derive(Serialize, Deserialize, Debug, Default, Copy, Clone, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum PageMilestoneSort {
    #[default]
    Creation,

    Deletion,
}

impl PageMilestoneSort {
    #[inline]
    pub fn into_column(self) -> page::Column {
        self.into()
    }
}

impl From<PageMilestoneSort> for page::Column {
    fn from(sort: PageMilestoneSort) -> page::Column {
        match sort {
            PageMilestoneSort::Creation => page::Column::CreatedAt,
            PageMilestoneSort::Deletion => page::Column::DeletedAt,
        }
    }
}

#[test]
fn default_page_milestone_sort_uses_creation() {
    assert_eq!(PageMilestoneSort::default(), PageMilestoneSort::Creation);
}

#[test]
fn page_milestone_sort_columns_map_to_database_columns() {
    assert!(matches!(
        PageMilestoneSort::Creation.into_column(),
        page::Column::CreatedAt,
    ));
    assert!(matches!(
        PageMilestoneSort::Deletion.into_column(),
        page::Column::DeletedAt,
    ));
}
