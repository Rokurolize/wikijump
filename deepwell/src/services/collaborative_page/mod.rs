mod service;
mod structs;

pub use self::service::{
    CollaborativePageService, apply_entry_template, can_add_entry, can_edit_entry,
    can_remove_entry, render_collaborative_entries_wikitext,
};
pub use self::structs::{
    AddCollaborativeEntryInput, CollaborativeModerationStatus, CollaborativeOrder,
    ConfigureCollaborativePageInput, EditCollaborativeEntryInput,
    GetCollaborativeConfigInput, ListCollaborativeEntriesInput,
    ModerateCollaborativeEntryInput, RemoveCollaborativeEntryInput,
};
