/*
 * services/sandbox_export/mod.rs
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

mod service;
mod structs;
mod validation;

pub use self::service::SandboxExportService;
pub use self::structs::{
    ExecuteSandboxExport, ExportedFragmentSummary, PreviewSandboxExport,
    SandboxAttachmentSummary, SandboxExportBlocker, SandboxExportOutput,
    SandboxExportPreview, SandboxExportSafeguards, SandboxFragmentMapping,
};
pub use self::validation::{
    detect_placeholder_markers, evaluate_sandbox_export_readiness, remap_fragment_slug,
    rewrite_fragment_references_in_wikitext,
};
