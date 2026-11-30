# Overrides Module

- Feature ID: `module-overrides`
- Category: `module`
- Documentation status: `native-no-live-contract`
- Specification source: Wikijump-native product contract for issue #3335
- Behavioral authority: this native specification; no live Wikidot behavior is claimed or implied

## Purpose

Implement page-authored, revision-owned presentation metadata overrides for a page's display title and description. The metadata is authored in wikitext, validated and stored with the revision that owns it, hidden from normal page output, and consumed only by the surfaces named here.

## Shared page-metadata ownership model

Overrides use the same ownership model as `[[module Preview]]`: metadata is extracted once from the effective top-level page source after blueprint-template composition and before include expansion, stored on the owning page revision, and consumed from that stored value rather than by rescanning page bodies at display time. The mutable `page_meta_tag` table is not the ownership mechanism. Overrides do not write to that table; where this specification says an override affects HTML head metadata, the effective view overlays the revision-owned value at read time.

## Recognized forms

The canonical form is a closer-less own-line module with one or both supported fields:

```wikidot
[[module Overrides title="Actually use this title" description="what this is about"]]
```

The field-specific body form supplies only the description:

```wikidot
[[module Description]]
what this is about
[[/module]]
```

Module names and field keys are ASCII case-insensitive. `Overrides` takes no body and no unknown arguments. Each `title` or `description` assignment must use the `=` operator and a single- or double-quoted value. Bare values, `!=` operators, duplicate keys in one invocation, unknown keys, trailing malformed argument text, a body on `Overrides`, inline invocations, and invocations inside literal regions are invalid. An `Overrides` invocation must assign at least one supported field.

`Description` takes no arguments and owns the body up to its own-line `[[/module]]` closer. Its body uses the same restricted rich-text-to-plaintext conversion as Preview: ordinary formatting may contribute text, while executable-looking module and include constructs outside literal regions make the invocation invalid. A whitespace-only `Description` body is valid and stores an empty description override.

When both forms appear, the first valid assignment for each field in effective source order wins. Later valid invocations are hidden but do not replace an already assigned field. Invalid invocations own nothing and remain on the existing literal or unknown-module failure boundary; they are never partially interpreted.

## Validation and value semantics

Override values are plaintext metadata, not wikitext. Argument values are used literally except for the plaintext normalization in this section; markup, links, entities, variables, and nested module syntax in argument values are not evaluated. `Description` bodies are first rendered as restricted rich text and converted to plaintext through the same extraction discipline used for Preview.

Leading and trailing Unicode whitespace is removed, and each remaining Unicode whitespace sequence is collapsed to one ASCII space. Other ASCII control characters are invalid. Values are limited to 4096 Unicode scalar values after normalization. A normalized title must be nonempty. A normalized description may be empty; an empty string is an explicit override that suppresses the normal description in the consuming surfaces. There is no escaping layer beyond the choice of single or double quotes in the argument parser, so a value cannot contain the quote character that delimits it.

## Storage, revision, rollback, deletion, and restoration

The normalized values are stored in the nullable `page_revision.override_title` and `page_revision.override_description` columns. `NULL` means no override. For description only, the empty string is distinct from `NULL` and means an explicit empty override.

Creating or editing wikitext stores the values extracted for the new revision. Full and navigation-only rerenders recompute them because both load the effective source. A metadata-only edit that does not change wikitext, title, alternate title, slug, tags, or parent remains the existing no-change rerender case. Rollback and undelete rerender the source owned by the target revision, so they restore that revision's override state. Deleting a page removes it from normal listings through the existing page-deletion rules; restoring it restores the revision-owned overrides with the revision. No database backfill is required, and existing revisions have `NULL` until edited or rerendered.

The valid invocation produces no visible output in normal page view, page preview, or selected-content rendering. Syntax-only preview does not execute or store the module. The stored override fields are internal implementation details and are not exposed through the public page-revision API.

## Consumption and precedence

The title override is presentation metadata only. It does not rename the page and does not replace the canonical title in the page's own header, browser title, edit forms, revision history, backlinks, breadcrumbs, parent/child relations, search results, ordering, selection, or page identity. ListPages uses the override title for `%%title%%`, `%%title_linked%%`, and `%%linked_title%%` when a row's latest revision stores one; those are display substitutions only. ListPages selection and ordering continue to use canonical page and revision fields.

The exact `%%description%%` ListPages variable uses the override description when the row's latest revision stores one, including an explicit empty override. The generated-content variables `%%summary%%`, `%%short%%`, `%%first_paragraph%%`, and `%%preview%%` are unchanged. This deliberately separates author-supplied description metadata from generated summaries even though legacy ListPages treats some of those names as aliases when no override exists.

On the page's own normal article view, a stored description override supersedes all mutable site- and page-scoped HTML head meta rows whose name is exactly `description`. The override is overlaid into the effective view as one page-scoped description value and does not mutate the `page_meta_tag` table. Other meta tag names are unaffected. The title override does not alter HTML head title or social metadata.

## Cache and rerender behavior

Editing or rerendering a revision invalidates that page's public content through the existing revision mutation fence. Because override values are stored on the latest revision, a listing rerender always reads the override state current for that target revision rather than scanning stale source. ListPages rows that link to a target participate in the existing incoming-link outdating discipline, so an override edit followed by the normal rerender settlement cannot leave a stale stored override in a rerendered listing. Pages whose compiled listings do not have any link dependency on the target follow the existing ListPages dependency limitations and are refreshed when they are otherwise outdated or rerendered; this specification does not claim a new query dependency graph.

Renderer epoch policy is unchanged: the epoch changes when recognition or consumption changes compiled output, allowing normal stale-artifact policy to distinguish output compiled before native recognition.

## Search indexing

Overrides are presentation metadata, not canonical page identity. They receive no dedicated search indexing: the `title:` search field continues to mean the canonical revision title and slug, and neither override is indexed as a title or description field. Wikijump's existing page search vector indexes the authored wikitext source rather than rendered or metadata-projected text, so the literal module invocation can contribute source terms in the same way as other authored source syntax. No additional hidden-value projection is added to search, and override edits do not require a search-specific invalidation path beyond the normal latest-revision vector refresh.

## Rejected alternatives

Changing the page's own displayed or editable title was rejected because the canonical title is structural page metadata used by edit forms, revision history, identity-oriented displays, ordering, and link labels. Overwriting it in the shared revision payload would either corrupt subsequent edits or require a parallel display-title payload through every page surface. The issue's wording does not justify that ambiguity when a coherent listing-display surface exists.

Storing overrides in `page_meta_tag` was rejected because that table is mutable, multi-valued, outside revision history, and unable to represent rollback-owned state. Reusing it would create the incompatible second metadata system the shared Preview model forbids.

Dedicated indexing of override text was rejected because hidden presentation metadata is not canonical identity or body content, and indexing it as either would make search results less explainable without a corresponding visible-page contract.
