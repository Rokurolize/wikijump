/*
 * services/page_revision/mod.rs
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

mod render_ahead;
pub(crate) use self::render_ahead::RenderAheadInputs;
mod service;
mod structs;
mod tasks;
mod undo;

pub use self::service::PageRevisionService;
pub(crate) use self::service::build_revision_diff;
pub use self::structs::{
    CountPageRevisions, CreateFirstPageRevision, CreateFirstPageRevisionOutput,
    CreatePageRevision, CreatePageRevisionBody, CreatePageRevisionOutput,
    CreateResurrectionPageRevision, CreateTombstonePageRevision, GetPageRevision,
    GetPageRevisionBlame, GetPageRevisionByIdDetails, GetPageRevisionDetails,
    GetPageRevisionDiff, GetPageRevisionRangeDetails, PageRevisionBlameLine,
    PageRevisionBlameOutput, PageRevisionCoordinate, PageRevisionCountOutput,
    PageRevisionDiffLine, PageRevisionDiffLineKind, PageRevisionDiffOutput,
    PageRevisionModelFiltered, RerenderType, UpdatePageRevisionDetails,
};
pub use self::undo::{
    RevisionUndoConflict, UndoPageRevision, UndoPageRevisionOutput, compute_revision_undo,
};
