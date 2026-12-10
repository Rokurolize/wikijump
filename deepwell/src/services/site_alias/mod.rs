mod service;
mod structs;

pub use self::service::{
    SiteAliasService, normalize_site_alias_slug, validate_site_alias_slug,
};
pub use self::structs::{
    CreateSiteAliasInput, DeleteSiteAliasInput, ListSiteAliasesInput,
    ResolveSiteAliasInput, SiteAliasResolution,
};
