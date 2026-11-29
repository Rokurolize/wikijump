# BrokenRedirects Module

- Feature ID: `module-brokenredirects`
- Category: `module`
- Documentation status: `native-no-live-contract`
- Specification source: Wikijump-native product contract for issue #3194
- Behavioral authority: this native specification; no live Wikidot behavior is claimed or implied

## Purpose

Implement the `BrokenRedirects` module as a member-facing report of effective Redirect-module destinations that do not resolve to existing pages on the current site.

## Implementation contract

- The module recognizes `[[module BrokenRedirects]]` case-insensitively at inline or own-line module positions outside literal regions. Whitespace after the module name introduces the ignored head; punctuation or additional name characters do not form this module.
- The module has no arguments and no body. Nonempty heads are ignored rather than changing selection, so duplicate, unknown, empty, or differently quoted argument-shaped text has no effect. A later `[[/module]]` marker has no special ownership for this module; the opening invocation still executes once and the closing marker remains ordinary page text.
- Syntax-only preview must not execute the module, query the link graph, or emit report rows.
- Redirect connections are extracted from the same validated Redirect scanner used by page view and `page_redirect_status`; the scanner is not duplicated. Extraction happens only when the effective layout allows a Redirect module.
- A same-site local Redirect destination contributes one `redirect` page connection. External URLs, protocol-relative destinations, malformed destinations, unsafe schemes, dot-segment paths, self-redirects, and other scanner-invalid destinations contribute no connection. Absolute `http` and `https` URLs are external destinations for this report even when their host currently routes to the same site, because the connection graph records page-name destinations rather than deployment URL aliases. A local path with extra segments contributes the page-name segment after normalization; query strings and fragments are not part of the target slug.
- Redirect connections are maintained through the same create, edit, rerender, move, missing-reference, and present/missing reconciliation mechanisms as other page connections.
- The report groups connection rows by broken target slug. A target is broken when no live page with that slug exists on the current site. Rows whose destinations resolve to live pages are absent. A present connection whose target was deleted is broken until normal rerender maintenance rewrites it.
- Output is visible only to members of the current site. Anonymous viewers and nonmembers receive no module output.
- Both sides of a row are permission-filtered for the current viewer: a redirect source is shown only when the viewer may view that source page, and a target row is shown only when the viewer may view pages in the target's category. A target in the reserved `_admin` category is shown only to viewers with administrative access.
- Output begins with `h1` text `List of broken redirects`, emits `div.broken-redirects-module`, and contains `table.form.grid` with headers `Redirected from` and `Broken destination`. Source pages are linked by title; the broken destination is a `class="newpage"` link using the target slug as its label.
- Rows are ordered by case-insensitive target slug with the slug as a deterministic tie-breaker. Source entries inside a row are ordered by case-insensitive title with the source slug as a deterministic tie-breaker.
- One render scans at most 10,000 redirect connection rows. If the cap is exceeded, the module invocation remains literal and emits no partial or misleading report.
- The report is visibility-sensitive and query-dependent. Stored or cached output must not be treated as viewer-independent.
- `WantedPages` remains limited to ordinary internal page-link targets and must not include redirect connections.

## Suggested public TDD seams

- Redirect connection extraction tests through page creation, edit, removal, move, deletion, target creation, and rerendering
- Saved-page rendering through Deepwell's public page-view interface
- Permission tests for restricted redirect sources and restricted target categories
- Framerail browser verification with one broken redirect and one healthy redirect

## Feature-specific implementation notes

- The module is a native proposal and must not be represented as Wikidot compatibility behavior.
- The editor completion and hover catalog includes the module as an application-provided native module.
