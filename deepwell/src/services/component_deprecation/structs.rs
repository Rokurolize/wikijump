use time::OffsetDateTime;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ComponentDeprecationAction {
    Remove,
    Replace,
    Update,
    Other,
}

impl ComponentDeprecationAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Remove => "remove",
            Self::Replace => "replace",
            Self::Update => "update",
            Self::Other => "other",
        }
    }

    pub fn parse_str(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "remove" => Self::Remove,
            "replace" => Self::Replace,
            "update" => Self::Update,
            _ => Self::Other,
        }
    }
}

#[derive(Deserialize, Debug, Clone)]
pub struct SetComponentDeprecationInput {
    pub site_id: i64,
    pub component_page_id: i64,
    pub action: ComponentDeprecationAction,
    #[serde(default)]
    pub replacement_slug: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub deadline_at: Option<OffsetDateTime>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ClearComponentDeprecationInput {
    pub site_id: i64,
    pub component_page_id: i64,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ClearComponentDeprecationOutput {
    pub cleared: bool,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetComponentDeprecationInput {
    pub site_id: i64,
    pub component_page_id: i64,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ListPageComponentDeprecationsInput {
    pub site_id: i64,
    pub page_id: i64,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ComponentDeprecationNotice {
    pub component_page_id: i64,
    pub component_slug: String,
    pub action: ComponentDeprecationAction,
    pub replacement_slug: Option<String>,
    pub message: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub deadline_at: Option<OffsetDateTime>,
    pub banner_text: String,
}
