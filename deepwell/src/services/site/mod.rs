/*
 * services/site/mod.rs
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

mod backup;
mod bootstrap;
mod clone;
mod cost;
mod icons;
mod service;
mod structs;

pub use self::backup::SiteBackupService;
pub use self::bootstrap::{BootstrapNewSite, STANDARD_TEMPLATE_PAGES};
pub use self::clone::{CloneSite, CloneSiteOutput, SiteCloneService};
pub use self::cost::{
    BYTES_PER_GIB, DEFAULT_BANDWIDTH_USD_PER_GIB, DEFAULT_BASE_MONTHLY_USD,
    DEFAULT_ESTIMATED_BANDWIDTH_MULTIPLIER, DEFAULT_STORAGE_USD_PER_GIB_MONTH,
    EstimateSiteCost, SiteCostEstimate, SiteCostRates, SiteStorageBreakdown,
    SiteStorageMetrics, calculate_site_cost_estimate,
};
pub use self::service::SiteService;
pub use self::structs::{
    AliasCollisionPolicy, CreateSite, CreateSiteOutput, DeleteSite,
    DomainCollisionPolicy, EducationalUpgrade, FileCollisionPolicy, GetSite,
    GetSiteBackup, GetSiteIcon, GetSiteIconOutput, GetSiteOutput, ImportSiteBackup,
    ImportSiteBackupOutput, PageCollisionPolicy, SetSiteIcon, SetSiteIconOutput,
    UpdateSite, UpdateSiteBody,
};
