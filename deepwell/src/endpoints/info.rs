/*
 * endpoints/info.rs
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

use super::prelude::*;
use crate::info;
use crate::services::{PlatformSettingsService, RegistrationMode};
use crate::utils::now;
use std::path::PathBuf;
use time::OffsetDateTime;

#[derive(Serialize, Debug, Clone)]
pub struct Info {
    pub package: PackageInfo,
    pub compile_info: CompileInfo,

    #[serde(with = "time::serde::rfc3339")]
    pub current_time: OffsetDateTime,
    pub hostname: &'static str,
    pub config_path: PathBuf,
    pub registration_open: bool,
    pub registration_mode: RegistrationMode,
    pub registration_challenge_required: bool,
}

#[derive(Serialize, Debug, Clone)]
pub struct PackageInfo {
    pub name: &'static str,
    pub description: &'static str,
    pub license: &'static str,
    pub repository: &'static str,
    pub version: &'static str,
}

#[derive(Serialize, Debug, Clone)]
pub struct CompileInfo {
    #[serde(with = "time::serde::rfc3339")]
    pub built_at: OffsetDateTime,
    pub rustc_version: &'static str,
    pub cargo_version: &'static str,
    pub endian: &'static str,
    pub target: &'static str,
    pub threads: u32,
    pub git_commit: Option<String>,
    pub ftml_commit: &'static str,
}

pub async fn server_info(
    ctx: &ServiceContext<'_>,
    _params: Params<'static>,
) -> Result<Info> {
    let config = ctx.config();
    let registration_mode = PlatformSettingsService::registration_mode(ctx).await?;
    let registration_challenge_required =
        PlatformSettingsService::effective_registration_challenge_required(ctx).await?;

    Ok(Info {
        package: PackageInfo {
            name: info::PKG_NAME,
            version: &info::VERSION_INFO,
            description: info::PKG_DESCRIPTION,
            license: info::PKG_LICENSE,
            repository: info::PKG_REPOSITORY,
        },
        compile_info: CompileInfo {
            built_at: *info::BUILT_TIME_UTC,
            rustc_version: info::RUSTC_VERSION,
            cargo_version: info::CARGO_VERSION,
            endian: info::CFG_ENDIAN,
            target: info::TARGET,
            threads: *info::BUILD_JOBS,
            git_commit: info::GIT_COMMIT.clone(),
            ftml_commit: info::FTML_COMMIT,
        },
        config_path: config.raw_toml_path.clone(),
        registration_open: registration_mode == RegistrationMode::Open,
        registration_mode,
        registration_challenge_required,
        hostname: &info::HOSTNAME,
        current_time: now(),
    })
}
