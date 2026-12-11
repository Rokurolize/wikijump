mod service;
mod structs;

pub use self::service::{
    ContentGateService, calculate_age_years, can_modify_page_content_gate,
    evaluate_content_gates,
};
pub use self::structs::{
    ContentGateDecision, ContentGateEvaluation, ContentGatePreferenceMode,
    ContentGateViewerContext, TriggeredContentGate, UpsertSiteContentGate,
    UserSiteContentGatePreferenceOutput,
};
