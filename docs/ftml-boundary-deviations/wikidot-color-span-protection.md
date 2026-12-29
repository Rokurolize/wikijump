# Deviation: Wikidot hash-prefixed hex colors

## Shim

`normalize_wikidot_hash_prefixed_hex_colors` in `deepwell/src/services/render/compat/color_and_inline_protection.rs` rewrites `###rrggbb|text##` to `##rrggbb|text##` for three-digit and six-digit hex colors before FTML parses the source. It leaves literal regions, longer hash runs, and a `###` that closes an earlier color span unchanged. FTML still parses and renders the span.

## Reason it lives in Wikijump

The defect is in FTML's color rule. The rewrite keeps affected pages rendering correctly until a fixed FTML revision is pinned.

## Why FTML is not yet sufficient

The pinned FTML renders `###rrggbb|text##` when the body is plain text, but leaves the markers literal when an inline container such as bold, italics, underline, or monospace is inside or around the span. One such span can also make other color spans in the same paragraph literal.

## Evidence

The local Wikidot reference renderer colors `**###fff|a##**` and `###fff|**a**##`, while the pinned FTML leaves both literal. Corpus pages use the bold form, including `fragment:nico-queer-001-2`. The focused regressions are `hash_prefixed_hex_colors_render_around_and_inside_inline_containers`, `hash_prefixed_hex_colors_render_without_shifted_matches`, and `hash_prefixed_hex_normalization_skips_literal_regions`.

## FTML backlog decision

This is an FTML color-rule defect and belongs in FTML. The rewrite does not cover other hash-prefixed descriptors: the reference also colors `###12345|**a**##`, which stays literal here.

## Owner

Rokurolize.
