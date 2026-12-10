mod actions;
mod config;
mod service;
mod structs;

pub use self::actions::{
    VandalismActionKind, VandalismActionPlan, VandalismActionService,
    VandalismActionView, VandalismReviewDecision, VandalismUserRestrictionView,
    determine_vandalism_actions,
};
pub use self::config::{
    VANDALISM_CONFIG_KEY, VandalismConfig, VandalismConfigService, VandalismWeights,
};
pub use self::service::VandalismScoringService;
pub use self::structs::{ScorePageEdit, VandalismScoreView};
