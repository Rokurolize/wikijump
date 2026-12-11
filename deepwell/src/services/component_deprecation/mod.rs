mod service;
mod structs;

pub use self::service::{
    ComponentDeprecationService, MAX_DEPRECATION_MESSAGE_LENGTH,
    MAX_REPLACEMENT_SLUG_LENGTH, format_deprecation_banner_text,
    normalize_deprecation_message, normalize_replacement_slug,
    should_show_deprecation_notice,
};
pub use self::structs::{
    ClearComponentDeprecationInput, ClearComponentDeprecationOutput,
    ComponentDeprecationAction, ComponentDeprecationNotice, GetComponentDeprecationInput,
    ListPageComponentDeprecationsInput, SetComponentDeprecationInput,
};
