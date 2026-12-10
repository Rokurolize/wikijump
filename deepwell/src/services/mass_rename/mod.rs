mod rewriter;
mod service;
mod structs;

pub use self::rewriter::{WikitextRewriteResult, rewrite_page_references};
pub use self::service::{MassRenameService, compute_mass_rename_lock_token};
pub use self::structs::{
    MassRenameApplyInput, MassRenameApplyOutput, MassRenamePagePreview,
    MassRenamePreviewInput, MassRenamePreviewOutput,
};
