use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TemplateFieldType {
    Text,
    Wikitext,
    Tags,
    Select,
    MultiSelect,
    Author,
    Theme,
    HtmlMeta,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct TemplateFieldSpec {
    pub name: String,
    pub label: String,
    pub field_type: TemplateFieldType,
    #[serde(default)]
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_value: Option<String>,
    /// When present, this field is only enabled if the page carries this tag.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only_if_tag: Option<String>,
    /// When present, this field is only enabled when another metadata field matches `(field_name, expected_value)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only_if_field: Option<(String, String)>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct CategoryTemplateSchema {
    pub category_slug: String,
    pub fields: Vec<TemplateFieldSpec>,
    #[serde(default)]
    pub is_generated_default: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
#[serde(default)]
pub struct CategoryContentPolicy {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_modules: Option<Vec<String>>,
    pub disallowed_modules: Vec<String>,
    pub required_tags: Vec<String>,
    pub disallowed_tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_wikitext_bytes: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_html_blocks: Option<bool>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct TemplateLinkInfo {
    pub category_slug: String,
    pub canonical_path: String,
    pub legacy_slug: String,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct CategoryPolicyView {
    pub site_id: i64,
    pub category_slug: String,
    pub settings_overrides: BTreeMap<String, Value>,
    pub content_policy: CategoryContentPolicy,
    pub template_schema: CategoryTemplateSchema,
    pub template_link: TemplateLinkInfo,
    pub require_template_for_creation: bool,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetCategoryPolicyInput {
    pub site_id: i64,
    pub category_slug: String,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ListCategoryPoliciesInput {
    pub site_id: i64,
}

#[derive(Deserialize, Debug, Clone)]
pub struct CheckCategoryCreationInput {
    pub site_id: i64,
    pub category_slug: String,
}

#[derive(Deserialize, Debug, Clone)]
pub struct UpsertCategoryPolicyInput {
    pub site_id: i64,
    pub category_slug: String,
    #[serde(default)]
    pub settings_overrides: Option<BTreeMap<String, Value>>,
    #[serde(default)]
    pub content_policy: Option<CategoryContentPolicy>,
    #[serde(default)]
    pub template_schema: Option<CategoryTemplateSchema>,
    #[serde(default)]
    pub require_template_for_creation: Option<bool>,
}
