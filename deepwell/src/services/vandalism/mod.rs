mod config;
mod service;
mod structs;

pub use self::config::{
    VANDALISM_CONFIG_KEY, VandalismConfig, VandalismConfigService, VandalismWeights,
};
pub use self::service::VandalismScoringService;
pub use self::structs::{ScorePageEdit, VandalismScoreView};
