# ListRevisions Module

- Feature ID: `module-listrevisions`
- Category: `module`
- Documentation status: `native-no-live-contract`
- Specification source: Wikijump-native product contract for issue #3271
- Behavioral authority: this native specification; no live Wikidot behavior is claimed or implied

## Purpose

Implement `[[module ListRevisions]]` as a bounded site-utility query over stored page-revision rows. It follows ListPages' selector, template-variable, wrapper, and pagination discipline, but its row subject is a revision rather than the latest state of an extant page.

## Invocation and selection contract

- `[[module ListRevisions ...]]` is recognized case-insensitively outside literal regions. A body enclosed by `[[/module]]` is the row template. A bare invocation uses the default template `%%title_linked%% — revision %%revision_number%% by %%created_by%% at %%created_at%%`. Nested ListRevisions invocations are unsupported and remain literal.
- Arguments use the ListPages module-head parser: keys are case-insensitive, values may be bare or quoted, and later occurrences of the same key win. Unknown or malformed arguments make the invocation unsupported; it remains literal rather than guessing a query.
- `current` defaults to `no`. `current="yes"` selects only each page's latest revision (`page.latest_revision_id`); `no` selects every otherwise visible stored revision. Accepted Boolean forms are `yes/true/1` and `no/false/0`.
- `type` filters `page_revision.revision_type` by exact stored type: `create`, `regular`, `rollback`, `undo`, `delete`, `undelete`, or `move`. Multiple values are OR.
- `change` filters the stored `page_revision.changes` array. Accepted logical values are `wikitext` (alias `source`), `title`, `alt_title`, `slug` (alias `move`), `tags`, and `parent`. Multiple values are OR. `type` and `change` combine with AND.
- `user` filters the revision actor, not the page creator. Names are normalized with the same Unicode/lowercase/separator rule as ListPages author names and may match either a live local user name or an imported Wikidot user name/slug attached to the revision actor. Multiple values are OR. `user="."` means the current authenticated viewer and selects nothing for an anonymous viewer.
- `date` or `created_at` uses the ListPages date-selector grammar against the revision creation time.
- `page` or `fullname` selects one exact revision snapshot full slug. `name` accepts an exact local/full slug or one trailing `*` prefix pattern. `page="."` or `name="."` selects revisions of the page rendering the module. Exact and pattern selection use the revision-owned `slug`, not the page's current slug.
- `category` accepts the ListPages category-list shape. A positive token selects when the category portion of the revision-owned slug matches it; a `-` token excludes it; `*` selects all categories; `.` means the rendering page's current category. Category is derived from the revision slug because revisions do not have their own category-row identity.
- `tags` uses the ListPages tag grammar: bare tokens are any-of, `+` tokens are all-required, `-` tokens are forbidden, and a sole `_` token selects untagged revisions. Tags are read from the revision-owned `tags` array.
- Every distinct filter dimension combines with AND. Repeated values within one multi-value dimension combine with OR unless the tag grammar states otherwise.
- Ordering is deterministic: newest first by revision creation time and revision ID. `reverse="yes"` reverses both keys to oldest first. No other ordering is supported in this contract.
- `perPage`/`per_page` defaults to 20 and is clamped to the ListPages maximum of 250 rows. `limit` caps total selected rows. `offset` skips rows before pagination. Numeric parsing and invalid-value fallback follow ListPages.
- Pagination follows the ListPages path pairs: `/p/<page>` or `/<prefix>_p/<page>` when `urlAttrPrefix` is set. Missing, zero, negative, fractional, or malformed values mean page 1. This native contract chooses saved-page path pagination rather than a new RPC continuation: the controls use the ListPages `div.pager` structure and path rewriting discipline, while every page render reapplies the current viewer permission filter. Because a permission-filtered total would require scanning the whole revision history, the pager is lookahead-based rather than a total-count pager: it emits the current page, a previous link when applicable, and a next link only when one visible row beyond the current window is known to exist. An out-of-range page renders no rows.

## Visibility and storage contract

- The query reads only existing durable storage: `page_revision` revision type, timestamps, number, page/site/user IDs, changes, comments, hidden fields, title, slug, tags, and preview; `page` latest revision, deletion state, and current category; `page_category` only for current permission decisions; user and imported-user identity rows for actor filtering and display. No migration or backfill is required.
- A revision is visible only when its page is currently live (`page.deleted_at IS NULL`) and the viewer may view that page now. Historical permissions are not stored, so current page visibility is the only safe boundary. All revisions of a currently deleted page are excluded, including the revisions before deletion.
- Lifecycle revisions such as delete and undelete are listable when the page is currently live and otherwise visible. Because a currently deleted page is not visible, its delete revision is not listable to ordinary viewers through this module.
- A revision whose `hidden` array is nonempty is excluded entirely. The hidden-field lattice is a redaction boundary and this module does not partially infer which scalar remains safe.
- `current="yes"` is evaluated after storage selection but before permission filtering; it means latest stored revision of the page, not latest visible revision of some other kind.
- The output is viewer-dependent and request-dependent. It is runtime-rendered for the current viewer and must not enter the anonymous article cache or any viewer-independent compiled-output cache.

## Template variables

The template uses ListPages `%%name%%` spelling. Unknown variables remain unsubstituted. Scalar text is inserted as escaped text through the same compatibility fragment mechanism as ListPages; linked values are generated safe HTML.

Supported row variables are `title`, `title_linked`, `name`, `slug`, `fullname`, `category`, `tags`, `comments`, `preview`, `created_by`, `createdby`, `created_by_linked`, `user`, `user_linked`, `created_at`, `revision_id`, `revision_number`, `revision_type`, `changes`, `change_flags`, `current`, `page_id`, and `index`. `created_by` is the revision actor in this module because the row subject is the revision. `created_at` supports the ListPages date-format suffix. `current` is `yes` for the page's latest revision and `no` otherwise. `index` is the one-based row index in the rendered page.

`change_flags` is the SiteChanges letter sequence: `N` for a creation revision; otherwise `S` for wikitext, `T` for title or alternate title, `R` for slug/rename, `A` for tags, and `M` for parent metadata. `prependLine`, `appendLine`, `separate`, and `wrapper` follow the ListPages output discipline. `separate` defaults to yes and wraps rows in `div.list-pages-item`; `wrapper` defaults to yes and emits `div.list-pages-box`.

## Cost bound

Every render uses keyset pagination ordered by `(created_at, revision_id)` and scans at most 5,000 candidate rows in batches of at most 250. It scans only enough candidates to satisfy the requested page window plus one lookahead row, subject to that cap. At most 32 ListRevisions invocations execute in one page render; later invocations remain literal. If the cap is exhausted before the requested window is complete, the invocation renders the explicit error `ListRevisions query exceeded its bounded scan.` rather than returning partial results. This bounds each invocation to 20 batches, 250 rows per batch, and 250 rendered rows; template substitution is bounded by the same 250-row page maximum. The bound is enforced in the query loop and is testable with a page carrying more revisions than one batch.

## Suggested public TDD seams

- Selection tests for current-only, type/change, user, date, page/category/tag, combinations, reverse order, limit, and offset
- Visibility tests for denied categories, hidden revisions, deleted pages, and lifecycle revisions on live pages
- Pagination tests for stable complete windows without duplicates or gaps
- Cost tests crossing the batch boundary and reaching the enforced scan cap
- Browser evidence for a saved page rendering visible revision rows as the querying viewer
