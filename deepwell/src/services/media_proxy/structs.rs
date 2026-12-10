/*
 * services/media_proxy/structs.rs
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

#[derive(Deserialize, Debug, Clone)]
pub struct MediaProxySignInput {
    pub url: String,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct MediaProxySignedUrl {
    pub proxy_url: String,
    pub target_url: String,
    pub signature: String,
}

#[derive(Deserialize, Debug, Clone)]
pub struct MediaProxyVerifyInput {
    pub url: String,
    pub signature: String,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct MediaProxyVerifyOutput {
    pub valid: bool,
    pub target_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxiedMediaOutput {
    pub bytes: Vec<u8>,
    pub mime: String,
}
