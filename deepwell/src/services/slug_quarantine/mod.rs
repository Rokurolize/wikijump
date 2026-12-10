mod service;
mod structs;

pub use self::service::{SlugQuarantineService, build_quarantine_reason};
pub use self::structs::{
    CheckConfusableSlugInput, CreateSlugQuarantineInput, ListSlugQuarantineInput,
    ReviewSlugQuarantineInput,
};
