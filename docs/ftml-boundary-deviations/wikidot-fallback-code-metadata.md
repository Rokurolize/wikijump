# Deviation: Wikidot fallback code metadata

## Shim

`scan_compat_code_blocks` in `deepwell/src/services/render/compat/fallback_code.rs` is the temporary BND-01 hand parser for complete line-oriented Wikidot `[[code]]` blocks reached by the oversized compatibility fallback. It preserves source order, body text, and the `type` and `name` metadata required to materialize hosted `/local--code/` resources. It normalizes `name` with `wikidot_normalize::normalize`, the same spelling FTML emits in named code links, so the stored key has one canonical form.

## Reason it lives in Wikijump

Deepwell persists rendered code blocks through `TextBlockService` and serves them from runtime-owned `/local--code/` routes. The BND-01 fallback previously emitted a visual code block while discarding that metadata, so an imported component could render documentation but lose the CSS or JavaScript resource referenced by an include consumer. Retaining the metadata at this runtime boundary prevents that data loss without teaching the normal Deepwell render path a theme slug, component slug, or other content-specific rule.

## Why FTML is not yet sufficient

FTML exposes parsed `CodeBlock` values on successful parses, but the BND-01 oversized fallback is entered precisely when the full input is not sent through the normal FTML parse. FTML does not yet offer a delayed code-block structure that can be extracted conservatively from such preserved input and later evaluated or persisted by the caller.

## Fail-closed contract

The scanner accepts only complete, non-nested line-oriented blocks with quoted attributes. Attribute names are ASCII case-insensitive. Duplicate `type` or `name` attributes, empty values, a language longer than 64 bytes, a name longer than 255 bytes, malformed or unmatched markers, nested openers, unclosed blocks, and more than 4,096 blocks reject the complete scan. The empty and 255-byte checks run on the raw attribute text before normalization; the stored name is always the normalized spelling, and a value that normalizes to empty (such as a single space) is rejected later by text-block storage. Rejection produces no partial metadata; the compatibility renderer keeps the original source text so unsupported input cannot disappear or be reinterpreted as trusted output. Marker-like text inside a code body remains content unless the whole trimmed line is an exact case-insensitive closing marker.

## Named code link allowlist caller contract

FTML's named `wj-code-link` is a Wikijump-native surface, and Deepwell is the only caller that can distinguish own-source code blocks from blocks contributed by `[[include]]` or ListPages. When `select_hosted_code_blocks` persists from the pre-expansion own-source scan, `select_code_link_allowlist` builds `Some(allowed)` by anchoring raw own-source blocks to rendered tree blocks in source order by the same localized content key used for persistence. A name is allowed only when every rendered occurrence of that normalized name is anchored to an own-source block with the same name. An unanchored rendered occurrence, including a non-colliding include contribution, omits the name. An own-source named block that does not anchor also omits its name when a rendered block shares it, because the rendered copy may be an include contribution or a visible copy whose bytes are stored under a hidden block. A collision between an include-contributed and an own-source named block therefore fails closed: the name is omitted and FTML suppresses the link on both copies instead of emitting a wrong-target link. Uncollided own-source names stay linked in source order.

When the own-source scan is absent or empty, and when the comment-merge branch can store included blocks, the caller passes `None` so FTML keeps its standalone source-order owner behavior exactly. The allowlist never adds store rows, never maps included blocks into the host store, and never changes `/local--code/<page>/<n>` indices; unnamed `/code/<n>` links and structural include provenance remain out of scope.

## Evidence and tests

The focused tests in `deepwell/src/services/render/compat/fallback_code.rs` cover multiple blocks, mixed HTML and code source ordering, uppercase attributes, marker text inside a body, whitespace after a closer, malformed and unbalanced markers, nested openers, duplicate and invalid metadata, overlong names, the exact block-count boundary, and the normalized spellings the scanner stores. Existing compatibility-renderer tests cover emitted HTML, literal preservation of an unclosed block, collapsible composition, and preservation of hosted code metadata.

## FTML backlog decision

This remains existing BND-01 debt and does not establish a second supported Wikidot grammar in Deepwell. Add a delayed FTML code structure that preserves raw source span, body, language, name, validity, and source order without requiring the surrounding document to render successfully. The Wikijump runtime should consume that structure to persist hosted code resources while FTML remains independent of page storage and routing.

## Owner

Rokurolize.
