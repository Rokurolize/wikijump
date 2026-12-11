/*
 * services/page_revision/undo.rs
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

use super::service::PageRevisionService;
use super::structs::{
    CreatePageRevision, CreatePageRevisionBody, CreatePageRevisionOutput,
};
use crate::error::prelude::{Error, ErrorType, OptionExt, Result, ResultExt};
use crate::models::page;
use crate::models::page_revision::{self, Entity as PageRevision};
use crate::services::{PageLockService, PageService, ServiceContext};
use crate::types::{Maybe, PageId, PageRevisionType, Reference};
use crate::utils::now;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, QueryFilter, QueryOrder, Set,
};
use std::net::IpAddr;

#[derive(Deserialize, Debug, Clone)]
pub struct UndoPageRevision {
    pub site_id: i64,
    pub page_id: i64,
    pub target_revision_id: i64,
    pub user_id: i64,
    pub ip_address: IpAddr,
    #[serde(default)]
    pub comments: Option<String>,
}

#[derive(Serialize, Debug, Clone)]
pub struct UndoPageRevisionOutput {
    pub undone_revision_id: i64,
    pub undone_revision_number: i32,
    pub created_revision: Option<CreatePageRevisionOutput>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct RevisionUndoConflict {
    pub conflicting_diff: String,
}

/// Computes a `git revert`-style undo of `target` (whose predecessor was `base`)
/// onto `current` using a line-based 3-way merge (`ancestor = target`,
/// `ours = current`, `theirs = base`).
///
/// If subsequent edits in `current` overlap with the lines changed by `target`,
/// returns `Err(RevisionUndoConflict)` containing the conflict diff without
/// producing a merged output.
pub fn compute_revision_undo(
    base: &str,
    target: &str,
    current: &str,
) -> std::result::Result<String, RevisionUndoConflict> {
    if current == target {
        return Ok(base.to_owned());
    }
    if base == target {
        return Ok(current.to_owned());
    }
    if current == base {
        return Ok(base.to_owned());
    }

    let ancestor_lines = split_lines_preserving_empty(target);
    let ours_lines = split_lines_preserving_empty(current);
    let theirs_lines = split_lines_preserving_empty(base);

    let ours_hunks = diff_hunks(&ancestor_lines, &ours_lines);
    let theirs_hunks = diff_hunks(&ancestor_lines, &theirs_lines);

    let mut merged: Vec<&str> = Vec::new();
    let mut conflict_chunks: Vec<String> = Vec::new();
    let mut ancestor_pos = 0usize;
    let mut oi = 0usize;
    let mut ti = 0usize;

    while oi < ours_hunks.len() || ti < theirs_hunks.len() {
        let next_o = ours_hunks.get(oi);
        let next_t = theirs_hunks.get(ti);

        match (next_o, next_t) {
            (Some(oh), Some(th)) if hunks_overlap(oh, th) => {
                let start = oh.anc_start.min(th.anc_start);
                let mut end = oh.anc_end.max(th.anc_end);
                let mut o_end_idx = oi + 1;
                let mut t_end_idx = ti + 1;

                loop {
                    let mut extended = false;
                    while o_end_idx < ours_hunks.len()
                        && ours_hunks[o_end_idx].anc_start <= end
                    {
                        end = end.max(ours_hunks[o_end_idx].anc_end);
                        o_end_idx += 1;
                        extended = true;
                    }
                    while t_end_idx < theirs_hunks.len()
                        && theirs_hunks[t_end_idx].anc_start <= end
                    {
                        end = end.max(theirs_hunks[t_end_idx].anc_end);
                        t_end_idx += 1;
                        extended = true;
                    }
                    if !extended {
                        break;
                    }
                }

                if ancestor_pos < start {
                    merged.extend_from_slice(&ancestor_lines[ancestor_pos..start]);
                }

                let ours_region = apply_hunks_to_slice(
                    &ancestor_lines,
                    start,
                    end,
                    &ours_hunks[oi..o_end_idx],
                );
                let theirs_region = apply_hunks_to_slice(
                    &ancestor_lines,
                    start,
                    end,
                    &theirs_hunks[ti..t_end_idx],
                );

                if ours_region == theirs_region {
                    merged.extend(ours_region);
                } else {
                    let mut block = String::new();
                    block.push_str("<<<<<<< current\n");
                    for line in &ours_region {
                        block.push_str(line);
                        block.push('\n');
                    }
                    block.push_str("=======\n");
                    for line in &theirs_region {
                        block.push_str(line);
                        block.push('\n');
                    }
                    block.push_str(">>>>>>> undo-target");
                    conflict_chunks.push(block);
                }

                ancestor_pos = end;
                oi = o_end_idx;
                ti = t_end_idx;
            }
            (Some(oh), Some(th)) if oh.anc_start <= th.anc_start => {
                if ancestor_pos < oh.anc_start {
                    merged.extend_from_slice(&ancestor_lines[ancestor_pos..oh.anc_start]);
                }
                merged.extend_from_slice(&oh.replacement);
                ancestor_pos = oh.anc_end;
                oi += 1;
            }
            (Some(_), Some(th)) | (None, Some(th)) => {
                if ancestor_pos < th.anc_start {
                    merged.extend_from_slice(&ancestor_lines[ancestor_pos..th.anc_start]);
                }
                merged.extend_from_slice(&th.replacement);
                ancestor_pos = th.anc_end;
                ti += 1;
            }
            (Some(oh), None) => {
                if ancestor_pos < oh.anc_start {
                    merged.extend_from_slice(&ancestor_lines[ancestor_pos..oh.anc_start]);
                }
                merged.extend_from_slice(&oh.replacement);
                ancestor_pos = oh.anc_end;
                oi += 1;
            }
            (None, None) => break,
        }
    }

    if ancestor_pos < ancestor_lines.len() {
        merged.extend_from_slice(&ancestor_lines[ancestor_pos..]);
    }

    if !conflict_chunks.is_empty() {
        return Err(RevisionUndoConflict {
            conflicting_diff: conflict_chunks.join("\n"),
        });
    }

    let mut out = merged.join("\n");
    if current.ends_with('\n') && !out.ends_with('\n') && !out.is_empty() {
        out.push('\n');
    }
    Ok(out)
}

#[derive(Debug, Clone)]
struct DiffHunk<'a> {
    anc_start: usize,
    anc_end: usize,
    replacement: Vec<&'a str>,
}

fn hunks_overlap(a: &DiffHunk<'_>, b: &DiffHunk<'_>) -> bool {
    if a.anc_start == a.anc_end && b.anc_start == b.anc_end {
        return a.anc_start == b.anc_start;
    }
    if a.anc_start == a.anc_end {
        return a.anc_start >= b.anc_start && a.anc_start <= b.anc_end;
    }
    if b.anc_start == b.anc_end {
        return b.anc_start >= a.anc_start && b.anc_start <= a.anc_end;
    }
    a.anc_start < b.anc_end && b.anc_start < a.anc_end
}

fn apply_hunks_to_slice<'a>(
    ancestor: &[&'a str],
    start: usize,
    end: usize,
    hunks: &[DiffHunk<'a>],
) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut pos = start;
    for hunk in hunks {
        if pos < hunk.anc_start {
            out.extend_from_slice(&ancestor[pos..hunk.anc_start]);
        }
        out.extend_from_slice(&hunk.replacement);
        pos = hunk.anc_end;
    }
    if pos < end {
        out.extend_from_slice(&ancestor[pos..end]);
    }
    out
}

fn split_lines_preserving_empty(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    let stripped = text.strip_suffix('\n').unwrap_or(text);
    stripped.split('\n').collect()
}

fn diff_hunks<'a>(ancestor: &[&'a str], target: &[&'a str]) -> Vec<DiffHunk<'a>> {
    let m = ancestor.len();
    let n = target.len();
    let mut dp = vec![vec![0usize; n + 1]; m + 1];
    for i in (0..m).rev() {
        for j in (0..n).rev() {
            dp[i][j] = if ancestor[i] == target[j] {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }

    let mut matches = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < m && j < n {
        if ancestor[i] == target[j] {
            matches.push((i, j));
            i += 1;
            j += 1;
        } else if dp[i + 1][j] >= dp[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    matches.push((m, n));

    let mut hunks = Vec::new();
    let (mut prev_a, mut prev_t) = (0, 0);
    for (ma, mt) in matches {
        if prev_a != ma || prev_t != mt {
            hunks.push(DiffHunk {
                anc_start: prev_a,
                anc_end: ma,
                replacement: target[prev_t..mt].to_vec(),
            });
        }
        prev_a = ma + 1;
        prev_t = mt + 1;
    }
    hunks
}

impl PageRevisionService {
    /// Undoes a single historical revision (`git revert` semantics) while
    /// preserving subsequent edits. Aborts without modifying the page if
    /// reversing the target revision conflicts with later edits.
    pub async fn undo(
        ctx: &ServiceContext<'_>,
        UndoPageRevision {
            site_id,
            page_id,
            target_revision_id,
            user_id,
            ip_address: _,
            comments,
        }: UndoPageRevision,
    ) -> Result<UndoPageRevisionOutput> {
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!(
                    "failed to undo revision ID {target_revision_id} on page ID {page_id} in site ID {site_id}"
                ),
                ErrorType::PageRevision,
            )
        };

        let page = PageService::get(ctx, site_id, Reference::Id(page_id))
            .await
            .or_raise(make_error)?;
        PageLockService::require_write_allowed_for_page(ctx, &page, user_id).await?;

        let latest = Self::get_latest(ctx, site_id, page_id)
            .await
            .or_raise(make_error)?;
        let target = PageRevision::find()
            .filter(
                Condition::all()
                    .add(page_revision::Column::RevisionId.eq(target_revision_id))
                    .add(page_revision::Column::SiteId.eq(site_id))
                    .add(page_revision::Column::PageId.eq(page_id)),
            )
            .one(txn)
            .await
            .or_raise(make_error)?
            .ok_or_raise(|| {
                Error::new(
                    "target revision does not exist",
                    ErrorType::PageRevisionNotFound,
                )
            })
            .or_raise(make_error)?;

        let predecessor = PageRevision::find()
            .filter(
                Condition::all()
                    .add(page_revision::Column::SiteId.eq(site_id))
                    .add(page_revision::Column::PageId.eq(page_id))
                    .add(
                        page_revision::Column::RevisionNumber.lt(target.revision_number),
                    ),
            )
            .order_by_desc(page_revision::Column::RevisionNumber)
            .one(txn)
            .await
            .or_raise(make_error)?;

        let base_wikitext = match predecessor {
            Some(prev) => {
                Self::get_wikitext_optional(ctx, site_id, Reference::Id(prev.revision_id))
                    .await
                    .or_raise(make_error)?
                    .unwrap_or_default()
            }
            None => String::new(),
        };
        let target_wikitext =
            Self::get_wikitext_optional(ctx, site_id, Reference::Id(target.revision_id))
                .await
                .or_raise(make_error)?
                .unwrap_or_default();
        let current_wikitext =
            Self::get_wikitext_optional(ctx, site_id, Reference::Id(latest.revision_id))
                .await
                .or_raise(make_error)?
                .unwrap_or_default();

        let merged_wikitext = match compute_revision_undo(
            &base_wikitext,
            &target_wikitext,
            &current_wikitext,
        ) {
            Ok(wikitext) => wikitext,
            Err(conflict) => {
                return Err(Error::new(
                    format!(
                        "undo of revision {} aborted due to merge conflict:\n{}",
                        target.revision_number, conflict.conflicting_diff
                    ),
                    ErrorType::PageRevision,
                )
                .into());
            }
        };

        let undo_comments = comments
            .filter(|c| !c.trim().is_empty())
            .unwrap_or_else(|| format!("Undo revision {}", target.revision_number));

        let id = PageId::from_page_model(&page);
        let persisted = Self::create(
            ctx,
            id,
            CreatePageRevision {
                user_id,
                comments: undo_comments,
                revision_type: PageRevisionType::Undo,
                body: CreatePageRevisionBody {
                    wikitext: Maybe::Set(merged_wikitext),
                    ..Default::default()
                },
            },
            latest,
        )
        .await
        .or_raise(make_error)?;

        let created_revision = match persisted {
            Some(persisted_revision) => {
                let revision_id = persisted_revision.output.revision_id;
                let model = page::ActiveModel {
                    page_id: Set(page.page_id),
                    latest_revision_id: Set(Some(revision_id)),
                    updated_at: Set(Some(now())),
                    ..Default::default()
                };
                model.update(txn).await.or_raise(make_error)?;
                let output = Self::apply_followups(ctx, id, persisted_revision)
                    .await
                    .or_raise(make_error)?;
                Some(output)
            }
            None => None,
        };

        Ok(UndoPageRevisionOutput {
            undone_revision_id: target.revision_id,
            undone_revision_number: target.revision_number,
            created_revision,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_earlier_revision_preserves_subsequent_non_overlapping_edits() {
        let base = "line 1\nline 2\nline 3\nline 4\n";
        let target = "line 1\nline 2 (bad edit)\nline 3\nline 4\n";
        let current = "line 1\nline 2 (bad edit)\nline 3\nline 4 (good later edit)\n";

        let merged = compute_revision_undo(base, target, current)
            .expect("non-overlapping undo must succeed");
        assert_eq!(merged, "line 1\nline 2\nline 3\nline 4 (good later edit)\n");
    }

    #[test]
    fn undo_latest_revision_restores_base() {
        let base = "hello\nworld\n";
        let target = "hello\nchanged\n";
        let merged = compute_revision_undo(base, target, target)
            .expect("undoing latest revision succeeds");
        assert_eq!(merged, base);
    }

    #[test]
    fn undo_with_overlapping_subsequent_edit_aborts_with_conflict_diff() {
        let base = "alpha\nbeta\ngamma\n";
        let target = "alpha\nbeta-rev1\ngamma\n";
        let current = "alpha\nbeta-rev2\ngamma\n";

        let conflict = compute_revision_undo(base, target, current)
            .expect_err("overlapping edits must abort with conflict");
        assert!(conflict.conflicting_diff.contains("<<<<<<< current"));
        assert!(conflict.conflicting_diff.contains("beta-rev2"));
        assert!(conflict.conflicting_diff.contains("beta"));
        assert!(conflict.conflicting_diff.contains(">>>>>>> undo-target"));
    }
}
