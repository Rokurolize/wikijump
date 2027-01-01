pub(super) mod color_and_inline_protection;
pub(super) use deepwell_render::compat::fallback_code;
mod fallback_render;
pub(super) use deepwell_render::compat::footnote_dom;
pub(super) mod hosted_code;
mod html_fragments;
pub(super) mod link_targets;
pub(super) mod preparation;
pub(super) mod shared_helpers;
pub(super) use deepwell_render::compat::text_fragments;
pub(super) mod wikidot_compat_restore;
pub(super) mod wikidot_embed;
pub(super) mod wikidot_embed_video;
pub(super) mod wikidot_gallery;
pub(super) use deepwell_render::compat::wikidot_inline_markers;
pub(super) mod wikidot_link_protection;
pub(super) mod wikidot_residual_markers;
pub(super) mod wikidot_social;

pub(super) use self::color_and_inline_protection::sanitize_wikidot_compat_inline_tag;
pub(super) use self::fallback_code::{
    CompatCodeBlock, WikidotCompatibilityFallbackOutput, WikidotHtmlBlockEmission,
    mark_comment_wrapped_code_blocks, scan_compat_code_blocks,
};
#[cfg(test)]
pub(in crate::services::render) use self::fallback_render::WikidotCompatibilityFallbackDecision;
pub(super) use self::html_fragments::CompatHtmlFragments;
