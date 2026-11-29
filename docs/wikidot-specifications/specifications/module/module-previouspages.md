# PreviousPages Module

- Feature ID: `module-previouspages`
- Category: `module`
- Documentation status: `native-no-live-contract`
- Specification source: Wikijump-native product contract for issue #2827
- Behavioral authority: this native specification; no live Wikidot behavior is claimed or implied

## Purpose

Implement the `PreviousPages` module as a member-facing report of pages that previously occupied a location on the current site before they were moved away.

## Implementation contract

- The module recognizes `[[module PreviousPages]]` case-insensitively outside literal regions. Whitespace after the module name introduces the module head.
- The optional `page` argument selects the reported location. It follows the module argument parser: argument keys are case-insensitive, the last `page` occurrence wins, and bare, single-quoted, or double-quoted values are accepted. Unknown arguments are ignored. The value is trimmed and normalized as a page slug. A malformed module head or an empty `page` value leaves the invocation literal.
- Without `page`, the reported location is the location of the page or missing-page route being rendered. On a missing page this is the requested missing location, not the `_404` blueprint page that supplies the module source.
- The module has no body. A later `[[/module]]` marker has no special ownership for this module; the opening invocation still executes once and the closing marker remains ordinary page text.
- Syntax-only preview must not execute the module or query move history.
- Move history is durable relational data written transactionally by the page move/rename operation. It is not scraped from audit entries at read time. No historical rows are backfilled from audit payloads; rows accrue only for moves after the schema is deployed.
- A history row records the site, moved page, move revision, actor, move time, source category and full source slug, and destination category and full destination slug.
- Rows for a location are ordered newest first by move time with the history row identity as the deterministic tie-breaker.
- The live page currently occupying the reported location is never listed as its own previous page. When a slug is reused, older departures remain in the report.
- Output is visible only to members of the current site. Anonymous viewers and nonmembers receive no module output.
- Each row is permission-filtered for the current viewer. A live moved page is shown only when the viewer may view it at its current location. A deleted moved page is shown only to a viewer who may access deleted-page state for that page through the existing deleted-page permission path.
- Output begins with `h1` text `Pages previously at this location`, emits `div.previous-pages-module`, and contains `table.form.grid` with headers `Page` and `Moved`. The page cell links the moved page's current location using its current title and includes the current full slug in parentheses. The move time is emitted as an RFC 3339 `time` element.
- One render scans at most 500 history rows for the reported location. If the cap is exceeded, the module invocation remains literal and emits no partial or misleading report.
- The report is visibility-sensitive and query-dependent. Stored or cached output must not be treated as viewer-independent.

## Suggested public TDD seams

- Move-history write tests through the public page move operation
- Read tests for ordering, slug reuse, explicit and default locations, malformed input, live-page permission filtering, deleted-page visibility, and scan-cap behavior
- Missing-page and saved-page rendering through Deepwell's public page-view interface
- Framerail browser verification that a visible row appears and then disappears when the current viewer loses access

## Feature-specific implementation notes

- The module is a native proposal and must not be represented as Wikidot compatibility behavior.
- The editor completion and hover catalog includes the module as an application-provided native module.
