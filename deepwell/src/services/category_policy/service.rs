use super::structs::{
    CategoryContentPolicy, CategoryPolicyView, CategoryTemplateSchema, TemplateFieldSpec,
    TemplateFieldType, TemplateLinkInfo, UpsertCategoryPolicyInput,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::category_policy::{
    self, Entity as CategoryPolicy, Model as CategoryPolicyModel,
};
use crate::models::page::{self, Entity as Page};
use crate::services::ServiceContext;
use crate::utils::{get_category_name, now};
use regex::Regex;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, IntoActiveModel, QueryFilter,
    QueryOrder, Set,
};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::LazyLock;

const SITE_WIDE_POLICY_KEY: &str = "_site";

static MODULE_NAME_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\[\[module\s+([A-Za-z0-9_-]+)").expect("valid module regex")
});
static HTML_BLOCK_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\[\[html\b").expect("valid html block regex"));

/// Canonical path for a category template (`templates/{category}`).
pub fn template_page_canonical_path(category_slug: &str) -> String {
    let cat = normalize_category_slug(category_slug);
    format!("templates/{cat}")
}

/// Legacy Wikidot slug for a category template (`{category}:_template`, or `_template` for `_default`).
pub fn template_page_legacy_slug(category_slug: &str) -> String {
    let cat = normalize_category_slug(category_slug);
    if cat == "_default" {
        "_template".to_owned()
    } else {
        format!("{cat}:_template")
    }
}

/// Resolves a category slug from either `templates/{category}` or `{category}:_template` / `_template`.
pub fn resolve_template_category_from_path(path: &str) -> Option<String> {
    let trimmed = path.trim().trim_start_matches('/').to_ascii_lowercase();
    if let Some(rest) = trimmed.strip_prefix("templates/") {
        let cat = rest.trim_matches('/');
        if !cat.is_empty() && !cat.contains('/') {
            return Some(cat.to_owned());
        }
        return None;
    }
    if trimmed == "_template" {
        return Some("_default".to_owned());
    }
    if let Some(cat) = trimmed.strip_suffix(":_template")
        && !cat.is_empty()
    {
        return Some(cat.to_owned());
    }
    None
}

/// Builds a child-page-to-template link structure from any page slug.
pub fn child_page_template_link(page_slug: &str) -> TemplateLinkInfo {
    let cat = normalize_category_slug(get_category_name(page_slug));
    TemplateLinkInfo {
        canonical_path: template_page_canonical_path(&cat),
        legacy_slug: template_page_legacy_slug(&cat),
        category_slug: cat,
    }
}

/// Generates the default metadata-only template schema for any category
/// consisting of `title`, `content`, and `tags`.
pub fn default_category_template(category_slug: &str) -> CategoryTemplateSchema {
    let cat = normalize_category_slug(category_slug);
    CategoryTemplateSchema {
        category_slug: cat,
        is_generated_default: true,
        fields: vec![
            TemplateFieldSpec {
                name: "title".to_owned(),
                label: "Title".to_owned(),
                field_type: TemplateFieldType::Text,
                required: true,
                default_value: None,
                only_if_tag: None,
                only_if_field: None,
            },
            TemplateFieldSpec {
                name: "content".to_owned(),
                label: "Content".to_owned(),
                field_type: TemplateFieldType::Wikitext,
                required: true,
                default_value: None,
                only_if_tag: None,
                only_if_field: None,
            },
            TemplateFieldSpec {
                name: "tags".to_owned(),
                label: "Tags".to_owned(),
                field_type: TemplateFieldType::Tags,
                required: false,
                default_value: None,
                only_if_tag: None,
                only_if_field: None,
            },
        ],
    }
}

/// Returns the active template fields for a page given its current tags and metadata values.
pub fn active_template_fields<'a>(
    schema: &'a CategoryTemplateSchema,
    page_tags: &[String],
    field_values: &BTreeMap<String, String>,
) -> Vec<&'a TemplateFieldSpec> {
    schema
        .fields
        .iter()
        .filter(|field| {
            let tag_ok = field.only_if_tag.as_ref().is_none_or(|required_tag| {
                page_tags
                    .iter()
                    .any(|tag| tag.eq_ignore_ascii_case(required_tag))
            });
            let field_ok = field.only_if_field.as_ref().is_none_or(|(key, expected)| {
                field_values
                    .get(key)
                    .is_some_and(|actual| actual.eq_ignore_ascii_case(expected))
            });
            tag_ok && field_ok
        })
        .collect()
}

/// Merges arbitrary site-level settings with category-level overrides.
pub fn merge_effective_settings(
    site_defaults: &BTreeMap<String, Value>,
    category_overrides: &BTreeMap<String, Value>,
) -> BTreeMap<String, Value> {
    let mut merged = site_defaults.clone();
    for (key, value) in category_overrides {
        merged.insert(key.clone(), value.clone());
    }
    merged
}

/// Validates page wikitext and tags against a category's content policy,
/// returning a list of human-readable policy violations (empty if compliant).
pub fn validate_page_against_content_policy(
    policy: &CategoryContentPolicy,
    wikitext: &str,
    tags: &[String],
) -> Vec<String> {
    let mut violations = Vec::new();

    if let Some(max_bytes) = policy.max_wikitext_bytes
        && wikitext.len() > max_bytes
    {
        violations.push(format!(
            "wikitext length {} exceeds category maximum of {} bytes",
            wikitext.len(),
            max_bytes
        ));
    }

    if policy.allow_html_blocks == Some(false) && HTML_BLOCK_REGEX.is_match(wikitext) {
        violations.push("[[html]] blocks are disallowed in this category".to_owned());
    }

    for cap in MODULE_NAME_REGEX.captures_iter(wikitext) {
        let module = cap[1].to_ascii_lowercase();
        if policy
            .disallowed_modules
            .iter()
            .any(|m| m.eq_ignore_ascii_case(&module))
        {
            violations.push(format!("module '{module}' is disallowed in this category"));
        }
        if let Some(allowed) = &policy.allowed_modules
            && !allowed.iter().any(|m| m.eq_ignore_ascii_case(&module))
        {
            violations.push(format!(
                "module '{module}' is not in the category allowlist"
            ));
        }
    }

    for required_tag in &policy.required_tags {
        if !tags.iter().any(|t| t.eq_ignore_ascii_case(required_tag)) {
            violations.push(format!("required category tag '{required_tag}' is missing"));
        }
    }

    for disallowed_tag in &policy.disallowed_tags {
        if tags.iter().any(|t| t.eq_ignore_ascii_case(disallowed_tag)) {
            violations.push(format!(
                "tag '{disallowed_tag}' is disallowed in this category"
            ));
        }
    }

    violations
}

fn normalize_category_slug(raw: &str) -> String {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        "_default".to_owned()
    } else {
        trimmed
    }
}

fn model_to_view(model: CategoryPolicyModel) -> CategoryPolicyView {
    let settings_overrides =
        serde_json::from_value(model.settings_overrides).unwrap_or_default();
    let content_policy = serde_json::from_value(model.content_policy).unwrap_or_default();
    let template_schema = model
        .template_schema
        .and_then(|v| serde_json::from_value::<CategoryTemplateSchema>(v).ok())
        .unwrap_or_else(|| default_category_template(&model.category_slug));
    let template_link = TemplateLinkInfo {
        canonical_path: template_page_canonical_path(&model.category_slug),
        legacy_slug: template_page_legacy_slug(&model.category_slug),
        category_slug: model.category_slug.clone(),
    };
    CategoryPolicyView {
        site_id: model.site_id,
        category_slug: model.category_slug,
        settings_overrides,
        content_policy,
        template_schema,
        template_link,
        require_template_for_creation: model.require_template_for_creation,
    }
}

#[derive(Debug)]
pub struct CategoryPolicyService;

impl CategoryPolicyService {
    pub async fn get(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        raw_category_slug: &str,
    ) -> Result<CategoryPolicyView> {
        let category_slug = normalize_category_slug(raw_category_slug);
        let txn = ctx.transaction();
        let existing = CategoryPolicy::find()
            .filter(
                Condition::all()
                    .add(category_policy::Column::SiteId.eq(site_id))
                    .add(category_policy::Column::CategorySlug.eq(&category_slug)),
            )
            .one(txn)
            .await
            .or_raise(|| {
                Error::new("failed to load category policy", ErrorType::PageCategory)
            })?;

        Ok(match existing {
            Some(model) => model_to_view(model),
            None => CategoryPolicyView {
                site_id,
                template_schema: default_category_template(&category_slug),
                template_link: TemplateLinkInfo {
                    canonical_path: template_page_canonical_path(&category_slug),
                    legacy_slug: template_page_legacy_slug(&category_slug),
                    category_slug: category_slug.clone(),
                },
                category_slug,
                settings_overrides: BTreeMap::new(),
                content_policy: CategoryContentPolicy::default(),
                require_template_for_creation: false,
            },
        })
    }

    pub async fn list_for_site(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<Vec<CategoryPolicyView>> {
        let txn = ctx.transaction();
        let models = CategoryPolicy::find()
            .filter(category_policy::Column::SiteId.eq(site_id))
            .order_by_asc(category_policy::Column::CategorySlug)
            .all(txn)
            .await
            .or_raise(|| {
                Error::new("failed to list category policies", ErrorType::PageCategory)
            })?;
        Ok(models.into_iter().map(model_to_view).collect())
    }

    pub async fn upsert(
        ctx: &ServiceContext<'_>,
        input: UpsertCategoryPolicyInput,
    ) -> Result<CategoryPolicyView> {
        let category_slug = normalize_category_slug(&input.category_slug);
        let txn = ctx.transaction();
        let existing = CategoryPolicy::find()
            .filter(
                Condition::all()
                    .add(category_policy::Column::SiteId.eq(input.site_id))
                    .add(category_policy::Column::CategorySlug.eq(&category_slug)),
            )
            .one(txn)
            .await
            .or_raise(|| {
                Error::new("failed to load category policy", ErrorType::PageCategory)
            })?;

        let saved = if let Some(existing) = existing {
            let mut active = existing.into_active_model();
            if let Some(overrides) = input.settings_overrides {
                active.settings_overrides = Set(serde_json::to_value(overrides)
                    .or_raise(|| {
                        Error::new(
                            "failed to serialize category settings overrides",
                            ErrorType::PageCategory,
                        )
                    })?);
            }
            if let Some(policy) = input.content_policy {
                active.content_policy =
                    Set(serde_json::to_value(policy).or_raise(|| {
                        Error::new(
                            "failed to serialize category content policy",
                            ErrorType::PageCategory,
                        )
                    })?);
            }
            if let Some(mut schema) = input.template_schema {
                schema.category_slug = category_slug.clone();
                schema.is_generated_default = false;
                active.template_schema =
                    Set(Some(serde_json::to_value(schema).or_raise(|| {
                        Error::new(
                            "failed to serialize category template schema",
                            ErrorType::PageCategory,
                        )
                    })?));
            }
            if let Some(require_template) = input.require_template_for_creation {
                active.require_template_for_creation = Set(require_template);
            }
            active.updated_at = Set(Some(now()));
            active.update(txn).await.or_raise(|| {
                Error::new("failed to update category policy", ErrorType::PageCategory)
            })?
        } else {
            let settings_overrides =
                serde_json::to_value(input.settings_overrides.unwrap_or_default())
                    .or_raise(|| {
                        Error::new(
                            "failed to serialize category settings overrides",
                            ErrorType::PageCategory,
                        )
                    })?;
            let content_policy = serde_json::to_value(
                input.content_policy.unwrap_or_default(),
            )
            .or_raise(|| {
                Error::new(
                    "failed to serialize category content policy",
                    ErrorType::PageCategory,
                )
            })?;
            let template_schema = match input.template_schema {
                Some(mut schema) => {
                    schema.category_slug = category_slug.clone();
                    schema.is_generated_default = false;
                    Some(serde_json::to_value(schema).or_raise(|| {
                        Error::new(
                            "failed to serialize category template schema",
                            ErrorType::PageCategory,
                        )
                    })?)
                }
                None => None,
            };
            let active = category_policy::ActiveModel {
                site_id: Set(input.site_id),
                category_slug: Set(category_slug),
                settings_overrides: Set(settings_overrides),
                content_policy: Set(content_policy),
                template_schema: Set(template_schema),
                require_template_for_creation: Set(input
                    .require_template_for_creation
                    .unwrap_or(false)),
                ..Default::default()
            };
            active.insert(txn).await.or_raise(|| {
                Error::new("failed to insert category policy", ErrorType::PageCategory)
            })?
        };

        Ok(model_to_view(saved))
    }

    /// Checks whether creating a page in `category_slug` is allowed when
    /// `require_template_for_creation` is enabled on either the category or
    /// the `_site` site-wide policy.
    pub async fn check_creation_allowed(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        raw_category_slug: &str,
    ) -> Result<()> {
        let category_slug = normalize_category_slug(raw_category_slug);
        let txn = ctx.transaction();

        let policies = CategoryPolicy::find()
            .filter(category_policy::Column::SiteId.eq(site_id))
            .filter(
                category_policy::Column::CategorySlug
                    .is_in([SITE_WIDE_POLICY_KEY, &category_slug]),
            )
            .all(txn)
            .await
            .or_raise(|| {
                Error::new("failed to load category policies", ErrorType::PageCategory)
            })?;
        let require_template = policies
            .iter()
            .any(|policy| policy.require_template_for_creation);

        if !require_template {
            return Ok(());
        }

        if policies.iter().any(|policy| {
            policy.category_slug == category_slug && policy.template_schema.is_some()
        }) {
            return Ok(());
        }

        let legacy_slug = template_page_legacy_slug(&category_slug);
        let has_legacy_template = Page::find()
            .filter(
                Condition::all()
                    .add(page::Column::SiteId.eq(site_id))
                    .add(page::Column::Slug.eq(&legacy_slug))
                    .add(page::Column::DeletedAt.is_null()),
            )
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to check category template page",
                    ErrorType::PageCategory,
                )
            })?
            .is_some();

        if !has_legacy_template {
            return Err(Error::new(
                format!(
                    "cannot create page in category '{category_slug}': a category template is required"
                ),
                ErrorType::PageCategory,
            )
            .into());
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::context::test_state::state_with_database;
    use sea_orm::{DatabaseBackend, DbErr, MockDatabase, TransactionTrait};

    #[test]
    fn default_template_includes_title_content_and_tags() {
        let schema = default_category_template("scp");
        assert!(schema.is_generated_default);
        let names: Vec<&str> = schema.fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, vec!["title", "content", "tags"]);
    }

    #[test]
    fn conditional_template_fields_filter_by_tag_and_field_value() {
        let mut schema = default_category_template("_default");
        schema.is_generated_default = false;
        schema.fields.push(TemplateFieldSpec {
            name: "scp_title".to_owned(),
            label: "SCP Title".to_owned(),
            field_type: TemplateFieldType::Text,
            required: false,
            default_value: None,
            only_if_tag: Some("scp".to_owned()),
            only_if_field: None,
        });
        schema.fields.push(TemplateFieldSpec {
            name: "attributes".to_owned(),
            label: "Attributes".to_owned(),
            field_type: TemplateFieldType::MultiSelect,
            required: false,
            default_value: None,
            only_if_tag: None,
            only_if_field: Some(("page_type".to_owned(), "scp".to_owned())),
        });

        let empty_values = BTreeMap::new();
        let tale_fields =
            active_template_fields(&schema, &["tale".to_owned()], &empty_values);
        assert_eq!(tale_fields.len(), 3);

        let mut scp_values = BTreeMap::new();
        scp_values.insert("page_type".to_owned(), "scp".to_owned());
        let scp_fields =
            active_template_fields(&schema, &["scp".to_owned()], &scp_values);
        assert_eq!(scp_fields.len(), 5);
    }

    #[test]
    fn template_paths_resolve_both_canonical_and_legacy_forms() {
        assert_eq!(template_page_canonical_path("scp"), "templates/scp");
        assert_eq!(template_page_legacy_slug("_default"), "_template");
        assert_eq!(template_page_legacy_slug("scp"), "scp:_template");
        assert_eq!(
            resolve_template_category_from_path("/templates/scp"),
            Some("scp".to_owned())
        );
        assert_eq!(
            resolve_template_category_from_path("scp:_template"),
            Some("scp".to_owned())
        );
        assert_eq!(
            resolve_template_category_from_path("_template"),
            Some("_default".to_owned())
        );
        let link = child_page_template_link("fragment:scp-173-a");
        assert_eq!(link.category_slug, "fragment");
        assert_eq!(link.canonical_path, "templates/fragment");
        assert_eq!(link.legacy_slug, "fragment:_template");
    }

    #[test]
    fn category_settings_merge_and_content_policy_validation() {
        let mut site_defaults = BTreeMap::new();
        site_defaults.insert("rating_enabled".to_owned(), Value::Bool(true));
        site_defaults.insert("forum_enabled".to_owned(), Value::Bool(true));

        let mut overrides = BTreeMap::new();
        overrides.insert("rating_enabled".to_owned(), Value::Bool(false));
        overrides.insert(
            "custom_banner".to_owned(),
            Value::String("staff".to_owned()),
        );

        let effective = merge_effective_settings(&site_defaults, &overrides);
        assert_eq!(effective.get("rating_enabled"), Some(&Value::Bool(false)));
        assert_eq!(effective.get("forum_enabled"), Some(&Value::Bool(true)));
        assert_eq!(
            effective.get("custom_banner"),
            Some(&Value::String("staff".to_owned()))
        );

        let policy = CategoryContentPolicy {
            allowed_modules: None,
            disallowed_modules: vec!["MailForm".to_owned()],
            required_tags: vec!["scp".to_owned()],
            disallowed_tags: vec!["archived".to_owned()],
            max_wikitext_bytes: Some(200),
            allow_html_blocks: Some(false),
        };
        let violations = validate_page_against_content_policy(
            &policy,
            "[[module MailForm]]\n[[html]]<b>x</b>[[/html]]",
            &["archived".to_owned()],
        );
        assert_eq!(violations.len(), 4);
    }

    #[tokio::test]
    async fn site_and_category_policies_are_checked_with_one_query() {
        let policy = |category_slug: &str, require_template, has_schema: bool| {
            category_policy::Model {
                category_policy_id: 1,
                created_at: time::OffsetDateTime::UNIX_EPOCH,
                updated_at: None,
                site_id: 1,
                category_slug: category_slug.to_owned(),
                settings_overrides: serde_json::json!({}),
                content_policy: serde_json::json!({}),
                template_schema: has_schema.then(|| serde_json::json!({})),
                require_template_for_creation: require_template,
            }
        };
        let database = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([
                vec![policy("scp", false, false)],
                vec![
                    policy(SITE_WIDE_POLICY_KEY, true, false),
                    policy("scp", false, true),
                ],
                vec![
                    policy(SITE_WIDE_POLICY_KEY, false, true),
                    policy("scp", true, false),
                ],
            ])
            .append_query_results([Vec::<page::Model>::new()])
            .append_query_errors([DbErr::Custom("policy query failed".to_owned())])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let check = || CategoryPolicyService::check_creation_allowed(&ctx, 1, "scp");

        check().await.expect("no template is required");
        check().await.expect("the category has a template");
        let error = check()
            .await
            .expect_err("the site-wide template is not the category's");
        assert!(error.to_string().contains("template is required"));
        let error = check()
            .await
            .expect_err("a failed policy query should be reported");
        assert_eq!(error.error_type, ErrorType::PageCategory);
    }
}
