pub(super) mod color_and_inline_protection;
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
pub(super) mod wikidot_link_protection;
pub(super) mod wikidot_residual_markers;
pub(super) mod wikidot_social;

pub(super) use self::hosted_code::{HostedCodeSourceBlock, scan_hosted_code_blocks};
pub(super) use self::html_fragments::CompatHtmlFragments;
