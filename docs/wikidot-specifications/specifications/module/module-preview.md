# Preview Module

- Feature ID: `module-preview`
- Category: `module`
- Documentation status: `native-no-live-contract`
- Specification source: Wikijump-native product contract for issue #3017
- Behavioral authority: this native specification; no live Wikidot behavior is claimed or implied

## Purpose

Implement `[[module Preview]]` as page-authored, revision-owned metadata whose body supplies a plain-text preview to listings without appearing in the normal page view.

## Shared page-metadata ownership model

Preview is the first instance of Wikijump-native author-facing page metadata. Such metadata is stored on the page revision that owns the source from which it was extracted, is validated when the revision is rendered or saved, and is read by consumers as stored metadata rather than by rescanning page bodies at list-render time. Future override modules for issue #3335, such as description or title overrides, must use the same ownership model and validation boundary; they must not introduce a second mutable metadata side channel. The existing `page_meta_tag` table is not this model: it stores mutable multi-valued HTML head metadata at page or site scope, outside revision history, and must not be reused as the ownership mechanism for wikitext-authored revision metadata. Render-time display variables remain separate: they are evaluated for a viewer, listing, or request and are not author-facing metadata merely because their spelling appears inside a module body.

## Recognition and restricted body

- `[[module Preview]]` is recognized case-insensitively as an own-line body module outside code and other literal regions. The opening invocation must have no arguments and must have a nonempty body closed by `[[/module]]`.
- The body is restricted rich text. Formatting, links, lists, tables, and other ordinary authored text structures may contribute text. Executable modules and include/component composition are forbidden; a body containing an executable-looking `[[module` or `[[include` construct outside literal regions is not a valid Preview body.
- The first valid Preview invocation in source order supplies the metadata. Later valid invocations render no output and do not replace the first value. Argument-bearing, unclosed, nested-module, include-bearing, literal, or otherwise malformed uses do not own metadata and remain on the existing literal or unknown-module failure boundary.
- The valid invocation is consumed by rendering and produces no visible output in the normal page view, page preview, or selected-content rendering. Syntax-only preview does not execute or consume it.
- Extraction operates on the effective top-level page source after blueprint-template composition and before include expansion. Recognition is limited to that source: a Preview invocation supplied by an included page is not a valid metadata invocation and remains on the existing unknown-module rendering boundary. Included pages therefore cannot contribute, hide, or remove a page's Preview metadata. This keeps the stored value tied to the owning page revision rather than to arbitrary transitive include content.

## Extraction and storage

- Preview extraction runs in the save/render pipeline whenever the effective page source is rendered for a revision.
- The restricted body is rendered with the platform wikitext parser as rich text, then converted to plain text by the same HTML text extraction used for existing ListPages preview text. Wikijump does not maintain a second plaintext extraction algorithm for this module.
- The full normalized plaintext value is stored in the nullable `page_revision.preview` column. `NULL` means that the revision has no stored preview; it is not the same as an author-facing empty override. Whitespace-only or textually empty valid bodies store `NULL` and therefore do not suppress fallback behavior.
- No database backfill is required. Existing revisions have `NULL` until they are edited or rerendered. Because the module previously had no supported behavior, dormant source does not acquire metadata until the revision passes through the new render pipeline.
- The renderer epoch changes when recognition or consumption changes compiled output, so normal rerender policy can distinguish output compiled before native recognition.

## Revision, rollback, deletion, and restoration semantics

- Creating or editing wikitext stores the value extracted for the new revision. Full and navigation-only rerenders both recompute the value because both load the effective source; a navigation-only rerender still does not write body HTML artifacts.
- A metadata-only edit that does not change wikitext carries forward the previous revision's stored preview, just as it carries forward other source-derived render artifacts.
- Rollback creates a new revision from the target revision's wikitext and therefore restores the target revision's preview through the same extraction path rather than copying a mutable page-level value. When the target wikitext is hidden, rollback follows the existing hidden-field rule and leaves wikitext unset; in that case the new revision carries forward the current metadata just as it carries forward the current source.
- Tombstone revisions preserve the prior revision row's value as historical metadata. Deleted pages are not listed through ordinary ListPages queries. Resurrection rerenders the restored source and stores the resulting value on the resurrection revision.
- The value is revision data, not independently editable page data. There is no API input that sets it directly. This change does not add a public revision-API exposure for the field; a future consumer contract can expose it deliberately after deciding how hidden or suppressed revisions are represented.

## ListPages consumption

- `%%preview%%` and `%%preview(n)%%` prefer the selected row's stored preview when it is non-`NULL`.
- When no stored preview exists, these variables retain the existing fallback: plaintext is derived from the row's compiled body HTML with the existing ListPages extraction and truncation behavior.
- The stored value is full plaintext; the existing default 200-character preview transformation or explicit `(n)` transformation is still applied at substitution time. Invalid preview-length forms retain their existing behavior.
- `%%summary%%`, `%%first_paragraph%%`, `%%content%%`, raw wikitext variables, and content-section variables are not redefined by this feature.

## Cache and invalidation boundary

A Preview change is part of a target page revision. ListPages rows consume it through the same latest-revision projection used for other revision-owned row fields, and listing cache keys must include the same row/revision freshness inputs already used when revision-owned content affects a listing. Rendering a listing must not scan the target page's source to discover Preview metadata. Because valid Preview output is deterministic for the effective revision source, the module is revision-local for the owning page; it is not viewer-dependent or request-dependent. Template composition is already an input to rendering that source, while includes are outside the extraction boundary.

## Out of scope and future consumers

This feature does not add a public `/{slug}/preview` route. A future route or API consumer should read the stored revision-owned value through the same contract as ListPages. Issue #3335's generic override modules are not implemented here; this specification only fixes the ownership, validation, storage, and consumer boundary they must share.

## Suggested public TDD seams

- Revision extraction for create, edit, removal, no-module absence, rollback, deletion, and resurrection
- Restricted-body acceptance and rejection for modules, includes, malformed invocations, literals, and repeated invocations
- ListPages stored-preview preference, truncation, fallback, and cache-order behavior
- Framerail browser evidence that editing and saving a Preview body changes the visible listing preview
