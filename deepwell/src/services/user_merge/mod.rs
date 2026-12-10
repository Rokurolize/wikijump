mod service;
mod structs;

pub use self::service::{
    MAX_CANONICAL_HOPS, MAX_MERGE_REASON_LENGTH, UserMergeService,
    resolve_canonical_from_map, validate_merge_request,
};
pub use self::structs::{
    GetUserMergeHistoryInput, MergeUserAccountsInput, MergeUserAccountsOutput,
    ResolveCanonicalUserInput, ResolveCanonicalUserOutput, UserMergeHistoryOutput,
    UserMergeSummary,
};
