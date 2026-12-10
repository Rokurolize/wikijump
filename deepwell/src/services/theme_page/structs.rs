/*
 * services/theme_page/structs.rs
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

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ThemePageRecord {
    pub page_id: i64,
    pub site_id: i64,
    pub theme_css: String,
    pub demo_wikitext: String,
    pub replaces_base_css: bool,
}

#[derive(Deserialize, Debug, Clone)]
pub struct UpsertThemePage {
    pub site_id: i64,
    pub page_id: i64,
    pub theme_css: String,
    #[serde(default)]
    pub demo_wikitext: String,
    #[serde(default = "default_true")]
    pub replaces_base_css: bool,
}

#[derive(Deserialize, Debug, Clone)]
pub struct SetPageBaseTheme {
    pub site_id: i64,
    pub page_id: i64,
    pub base_theme_page_id: Option<i64>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ExportThemePageIftags {
    pub theme_css: String,
    #[serde(default)]
    pub demo_wikitext: String,
}

fn default_true() -> bool {
    true
}
