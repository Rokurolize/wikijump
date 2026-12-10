mod service;
mod structs;

pub use self::service::{
    DEFAULT_READ_HISTORY_LIMIT, MAX_READ_HISTORY_CHECK_BATCH, MAX_READ_HISTORY_LIMIT,
    ReadHistoryService, has_unread_updates, normalize_read_history_limit,
};
pub use self::structs::{
    CheckReadHistoryInput, CheckReadHistoryOutput, ClearReadHistoryInput,
    ClearReadHistoryOutput, ListReadHistoryInput, ListReadHistoryOutput, MarkReadInput,
    ReadHistoryEntry, ReadHistoryStatus, UnmarkReadInput, UnmarkReadOutput,
};
