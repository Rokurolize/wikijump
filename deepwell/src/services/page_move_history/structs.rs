use time::OffsetDateTime;

#[derive(Debug, Clone)]
pub struct RecordPageMove<'a> {
    pub site_id: i64,
    pub page_id: i64,
    pub revision_id: i64,
    pub moved_by_user_id: i64,
    pub from_category_id: i64,
    pub from_slug: &'a str,
    pub to_category_id: i64,
    pub to_slug: &'a str,
}

#[derive(Debug, Clone)]
pub struct PageMoveHistoryEntry {
    pub page_id: i64,
    pub current_slug: String,
    pub current_title: String,
    pub current_category_id: i64,
    pub destination_slug: String,
    pub moved_by_user_id: i64,
    pub moved_at: OffsetDateTime,
    pub deleted: bool,
}

#[derive(Debug, Clone)]
pub struct PageMoveHistoryList {
    pub entries: Vec<PageMoveHistoryEntry>,
    pub scan_exceeded: bool,
}
