use super::structs::{
    ClearComponentDeprecationInput, ClearComponentDeprecationOutput,
    ComponentDeprecationAction, ComponentDeprecationNotice, GetComponentDeprecationInput,
    ListPageComponentDeprecationsInput, SetComponentDeprecationInput,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::component_deprecation::{self, Entity as ComponentDeprecation};
use crate::models::page::{self, Entity as Page};
use crate::models::page_connection::{self, Entity as PageConnection};
use crate::services::ServiceContext;
use crate::types::ConnectionType;
use crate::utils::now;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, QueryFilter, QueryOrder, Set,
};
use std::collections::HashMap;
use time::OffsetDateTime;

pub const MAX_DEPRECATION_MESSAGE_LENGTH: usize = 2000;
pub const MAX_REPLACEMENT_SLUG_LENGTH: usize = 255;

pub fn normalize_deprecation_message(message: Option<String>) -> Result<Option<String>> {
    let Some(raw) = message else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > MAX_DEPRECATION_MESSAGE_LENGTH {
        bail!(Error::new(
            format!(
                "deprecation message must be at most {MAX_DEPRECATION_MESSAGE_LENGTH} characters"
            ),
            ErrorType::BadRequest,
        ));
    }
    Ok(Some(trimmed.to_owned()))
}

pub fn normalize_replacement_slug(
    action: ComponentDeprecationAction,
    replacement_slug: Option<String>,
) -> Result<Option<String>> {
    let cleaned = replacement_slug
        .map(|s| s.trim().trim_start_matches('/').to_owned())
        .filter(|s| !s.is_empty());

    if let Some(ref slug) = cleaned
        && slug.chars().count() > MAX_REPLACEMENT_SLUG_LENGTH
    {
        bail!(Error::new(
            format!(
                "replacement slug must be at most {MAX_REPLACEMENT_SLUG_LENGTH} characters"
            ),
            ErrorType::BadRequest,
        ));
    }

    if action == ComponentDeprecationAction::Replace && cleaned.is_none() {
        bail!(Error::new(
            "replacement_slug is required when action is 'replace'",
            ErrorType::BadRequest,
        ));
    }

    Ok(cleaned)
}

pub fn should_show_deprecation_notice(
    viewer_user_id: Option<i64>,
    page_creator_id: Option<i64>,
    page_attribution_user_ids: &[i64],
    viewer_is_site_staff: bool,
) -> bool {
    if viewer_is_site_staff {
        return true;
    }
    let Some(viewer_id) = viewer_user_id else {
        return false;
    };
    page_creator_id == Some(viewer_id) || page_attribution_user_ids.contains(&viewer_id)
}

pub fn format_deprecation_banner_text(
    component_slug: &str,
    action: ComponentDeprecationAction,
    replacement_slug: Option<&str>,
    message: Option<&str>,
    deadline_at: Option<OffsetDateTime>,
) -> String {
    let mut parts = vec![format!(
        "A component in use on this page ({component_slug}) has been deprecated."
    )];
    match action {
        ComponentDeprecationAction::Remove => {
            parts.push("Recommended action: remove it from this page.".to_owned());
        }
        ComponentDeprecationAction::Replace => {
            if let Some(replacement) = replacement_slug {
                parts.push(format!("Recommended action: switch to {replacement}."));
            } else {
                parts.push(
                    "Recommended action: replace it with its successor component."
                        .to_owned(),
                );
            }
        }
        ComponentDeprecationAction::Update => {
            parts.push(
                "Recommended action: update its usage per the component instructions."
                    .to_owned(),
            );
        }
        ComponentDeprecationAction::Other => {
            parts.push(
                "Please see the component page for migration instructions.".to_owned(),
            );
        }
    }
    if let Some(deadline) = deadline_at {
        parts.push(format!(
            "Please update this page before {:04}-{:02}-{:02}.",
            deadline.year(),
            u8::from(deadline.month()),
            deadline.day(),
        ));
    }
    if let Some(note) = message.filter(|m| !m.trim().is_empty()) {
        parts.push(note.trim().to_owned());
    }
    parts.push(
        "This message is only visible to the author of this page, site admins, and site moderators."
            .to_owned(),
    );
    parts.join(" ")
}

fn build_notice(
    row: component_deprecation::Model,
    component_slug: String,
) -> ComponentDeprecationNotice {
    let action = ComponentDeprecationAction::parse_str(&row.action);
    let banner_text = format_deprecation_banner_text(
        &component_slug,
        action,
        row.replacement_slug.as_deref(),
        row.message.as_deref(),
        row.deadline_at,
    );
    ComponentDeprecationNotice {
        component_page_id: row.component_page_id,
        component_slug,
        action,
        replacement_slug: row.replacement_slug,
        message: row.message,
        deadline_at: row.deadline_at,
        banner_text,
    }
}

#[derive(Debug)]
pub struct ComponentDeprecationService;

impl ComponentDeprecationService {
    pub async fn set(
        ctx: &ServiceContext<'_>,
        input: SetComponentDeprecationInput,
    ) -> Result<ComponentDeprecationNotice> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to set component deprecation for page ID {}",
                    input.component_page_id
                ),
                ErrorType::Page,
            )
        };
        let replacement_slug =
            normalize_replacement_slug(input.action, input.replacement_slug)?;
        let message = normalize_deprecation_message(input.message)?;

        let page = Page::find_by_id(input.component_page_id)
            .filter(page::Column::SiteId.eq(input.site_id))
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?
            .ok_or_else(|| {
                Error::new(
                    format!(
                        "component page ID {} not found in site ID {}",
                        input.component_page_id, input.site_id
                    ),
                    ErrorType::PageNotFound,
                )
            })?;

        let timestamp = now();
        let actor_id = ctx.request().user_id;
        let existing = ComponentDeprecation::find()
            .filter(
                component_deprecation::Column::ComponentPageId
                    .eq(input.component_page_id),
            )
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?;

        let saved = match existing {
            Some(row) => {
                let mut active: component_deprecation::ActiveModel = row.into();
                active.action = Set(input.action.as_str().to_owned());
                active.replacement_slug = Set(replacement_slug);
                active.message = Set(message);
                active.deadline_at = Set(input.deadline_at);
                active.deprecated_by = Set(actor_id);
                active.updated_at = Set(timestamp);
                active
                    .update(ctx.transaction())
                    .await
                    .or_raise(make_error)?
            }
            None => {
                let active = component_deprecation::ActiveModel {
                    site_id: Set(input.site_id),
                    component_page_id: Set(input.component_page_id),
                    action: Set(input.action.as_str().to_owned()),
                    replacement_slug: Set(replacement_slug),
                    message: Set(message),
                    deadline_at: Set(input.deadline_at),
                    deprecated_by: Set(actor_id),
                    created_at: Set(timestamp),
                    updated_at: Set(timestamp),
                    ..Default::default()
                };
                active
                    .insert(ctx.transaction())
                    .await
                    .or_raise(make_error)?
            }
        };

        Ok(build_notice(saved, page.slug))
    }

    pub async fn clear(
        ctx: &ServiceContext<'_>,
        input: ClearComponentDeprecationInput,
    ) -> Result<ClearComponentDeprecationOutput> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to clear component deprecation for page ID {}",
                    input.component_page_id
                ),
                ErrorType::Page,
            )
        };
        let result = ComponentDeprecation::delete_many()
            .filter(
                Condition::all()
                    .add(component_deprecation::Column::SiteId.eq(input.site_id))
                    .add(
                        component_deprecation::Column::ComponentPageId
                            .eq(input.component_page_id),
                    ),
            )
            .exec(ctx.transaction())
            .await
            .or_raise(make_error)?;

        Ok(ClearComponentDeprecationOutput {
            cleared: result.rows_affected > 0,
        })
    }

    pub async fn get(
        ctx: &ServiceContext<'_>,
        input: GetComponentDeprecationInput,
    ) -> Result<Option<ComponentDeprecationNotice>> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to load component deprecation for page ID {}",
                    input.component_page_id
                ),
                ErrorType::Page,
            )
        };
        let Some(row) = ComponentDeprecation::find()
            .filter(
                Condition::all()
                    .add(component_deprecation::Column::SiteId.eq(input.site_id))
                    .add(
                        component_deprecation::Column::ComponentPageId
                            .eq(input.component_page_id),
                    ),
            )
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?
        else {
            return Ok(None);
        };

        let slug = Page::find_by_id(row.component_page_id)
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?
            .map(|p| p.slug)
            .unwrap_or_default();

        Ok(Some(build_notice(row, slug)))
    }

    pub async fn list_for_page(
        ctx: &ServiceContext<'_>,
        input: ListPageComponentDeprecationsInput,
    ) -> Result<Vec<ComponentDeprecationNotice>> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to load deprecated components for page ID {}",
                    input.page_id
                ),
                ErrorType::Page,
            )
        };
        let connections = PageConnection::find()
            .filter(
                Condition::all()
                    .add(page_connection::Column::FromPageId.eq(input.page_id))
                    .add(page_connection::Column::ConnectionType.is_in([
                        ConnectionType::IncludeMessy,
                        ConnectionType::IncludeElements,
                        ConnectionType::Component,
                    ])),
            )
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;

        if connections.is_empty() {
            return Ok(Vec::new());
        }

        let included_ids: Vec<i64> = connections.iter().map(|c| c.to_page_id).collect();
        let deprecations = ComponentDeprecation::find()
            .filter(
                Condition::all()
                    .add(component_deprecation::Column::SiteId.eq(input.site_id))
                    .add(
                        component_deprecation::Column::ComponentPageId
                            .is_in(included_ids),
                    ),
            )
            .order_by_asc(component_deprecation::Column::ComponentPageId)
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;

        if deprecations.is_empty() {
            return Ok(Vec::new());
        }

        let page_ids: Vec<i64> =
            deprecations.iter().map(|d| d.component_page_id).collect();
        let slug_map: HashMap<i64, String> = Page::find()
            .filter(page::Column::PageId.is_in(page_ids))
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?
            .into_iter()
            .map(|p| (p.page_id, p.slug))
            .collect();

        Ok(deprecations
            .into_iter()
            .map(|row| {
                let slug = slug_map
                    .get(&row.component_page_id)
                    .cloned()
                    .unwrap_or_default();
                build_notice(row, slug)
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::context::RequestContext;
    use crate::services::context::test_database::TestDatabase;
    use crate::services::context::test_state::sample_page;
    use time::macros::datetime;

    #[test]
    fn visibility_restricts_deprecation_banner_to_authors_and_staff() {
        assert!(!should_show_deprecation_notice(
            None,
            Some(10),
            &[20],
            false
        ));
        assert!(!should_show_deprecation_notice(
            Some(99),
            Some(10),
            &[20],
            false
        ));
        assert!(should_show_deprecation_notice(
            Some(10),
            Some(10),
            &[20],
            false
        ));
        assert!(should_show_deprecation_notice(
            Some(20),
            Some(10),
            &[20],
            false
        ));
        assert!(should_show_deprecation_notice(
            Some(99),
            Some(10),
            &[20],
            true
        ));
    }

    #[test]
    fn replacement_slug_validation_enforces_replace_requirement() {
        assert!(
            normalize_replacement_slug(ComponentDeprecationAction::Replace, None)
                .is_err()
        );
        assert_eq!(
            normalize_replacement_slug(
                ComponentDeprecationAction::Replace,
                Some(" /component:new-box ".to_owned()),
            )
            .unwrap(),
            Some("component:new-box".to_owned())
        );
        assert_eq!(
            normalize_replacement_slug(ComponentDeprecationAction::Remove, None).unwrap(),
            None
        );
    }

    #[test]
    fn banner_text_includes_component_action_deadline_and_audience_note() {
        let text = format_deprecation_banner_text(
            "component:old-widget",
            ComponentDeprecationAction::Replace,
            Some("component:new-widget"),
            Some("Legacy styles will be removed."),
            Some(datetime!(2027-03-01 00:00 UTC)),
        );
        assert!(text.contains("component:old-widget"));
        assert!(text.contains("component:new-widget"));
        assert!(text.contains("2027-03-01"));
        assert!(text.contains("Legacy styles will be removed."));
        assert!(text.contains("only visible to the author"));
    }
    #[test]
    fn messages_are_trimmed_and_limited_in_length() {
        let longest = "界".repeat(MAX_DEPRECATION_MESSAGE_LENGTH);
        for (raw, expected) in [
            (None, None),
            (Some(" \n"), None),
            (Some(" note "), Some("note")),
            (Some(longest.as_str()), Some(longest.as_str())),
        ] {
            let message = normalize_deprecation_message(raw.map(str::to_owned)).unwrap();
            assert_eq!(message.as_deref(), expected);
        }
        let error = normalize_deprecation_message(Some(longest + "界")).unwrap_err();
        assert_eq!(error.error_type, ErrorType::BadRequest);
    }

    #[test]
    fn replacement_slugs_are_limited_in_length() {
        let action = ComponentDeprecationAction::Other;
        let longest = "a".repeat(MAX_REPLACEMENT_SLUG_LENGTH);
        let slug = normalize_replacement_slug(action, Some(format!("/{longest}")));
        assert_eq!(slug.unwrap(), Some(longest.clone()));
        let error = normalize_replacement_slug(action, Some(longest + "a")).unwrap_err();
        assert_eq!(error.error_type, ErrorType::BadRequest);
        assert!(error.message.contains("at most 255 characters"));
    }

    #[test]
    fn each_action_has_its_own_name_and_advice() {
        for (action, name, advice) in [
            (
                ComponentDeprecationAction::Remove,
                "remove",
                "remove it from this page.",
            ),
            (
                ComponentDeprecationAction::Replace,
                "replace",
                "replace it with its successor component.",
            ),
            (
                ComponentDeprecationAction::Update,
                "update",
                "update its usage per the component instructions.",
            ),
            (
                ComponentDeprecationAction::Other,
                "other",
                "see the component page for migration instructions.",
            ),
        ] {
            assert_eq!(action.as_str(), name);
            let stored = format!(" {} ", name.to_uppercase());
            assert_eq!(ComponentDeprecationAction::parse_str(&stored), action);
            let text =
                format_deprecation_banner_text("box", action, None, Some(" "), None);
            assert!(text.contains(&format!("{advice} This message is only visible")));
            assert!(!text.contains("before"));
        }
    }

    fn deprecation(component_page_id: i64) -> component_deprecation::Model {
        component_deprecation::Model {
            component_deprecation_id: 30,
            site_id: 1,
            component_page_id,
            action: "replace".to_owned(),
            replacement_slug: Some("component:new".to_owned()),
            message: Some("Use the new one.".to_owned()),
            deadline_at: None,
            deprecated_by: Some(7),
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: OffsetDateTime::UNIX_EPOCH,
        }
    }

    fn replace_input() -> SetComponentDeprecationInput {
        SetComponentDeprecationInput {
            site_id: 1,
            component_page_id: 10,
            action: ComponentDeprecationAction::Replace,
            replacement_slug: Some("/component:new".to_owned()),
            message: Some(" Use the new one. ".to_owned()),
            deadline_at: None,
        }
    }

    fn expected_notice(
        component_page_id: i64,
        component_slug: &str,
    ) -> ComponentDeprecationNotice {
        let action = ComponentDeprecationAction::Replace;
        let new_slug = "component:new";
        let note = "Use the new one.";
        ComponentDeprecationNotice {
            component_page_id,
            component_slug: component_slug.to_owned(),
            action,
            replacement_slug: Some(new_slug.to_owned()),
            message: Some(note.to_owned()),
            deadline_at: None,
            banner_text: format_deprecation_banner_text(
                component_slug,
                action,
                Some(new_slug),
                Some(note),
                None,
            ),
        }
    }

    #[tokio::test]
    async fn deprecating_a_component_creates_or_updates_its_only_record() {
        let inserted =
            "(1, 10, 'replace', 'component:new', 'Use the new one.', NULL, 7, ";
        let updated = "\"action\" = 'replace', \"replacement_slug\" = 'component:new'";
        let previous = component_deprecation::Model {
            action: "remove".to_owned(),
            replacement_slug: None,
            deprecated_by: None,
            ..deprecation(10)
        };
        for (existing, written) in [
            (None, ["INSERT INTO \"component_deprecation\"", inserted]),
            (
                Some(previous),
                ["UPDATE \"component_deprecation\"", updated],
            ),
        ] {
            let request = RequestContext {
                user_id: Some(7),
                ..Default::default()
            };
            let runtime = TestDatabase::new()
                .rows(["FROM \"page\"", "\"site_id\" = 1"], [sample_page()])
                .rows("FROM \"component_deprecation\"", existing)
                .rows(written[0], [deprecation(10)])
                .request(request)
                .start()
                .await;
            let set = async |ctx: &ServiceContext<'_>| {
                ComponentDeprecationService::set(ctx, replace_input()).await
            };
            let notice = set(&runtime.ctx()).await.unwrap();
            assert_eq!(notice, expected_notice(10, "sample"));
            assert_eq!(runtime.count(written), 1);
            assert_eq!(runtime.assert_every_failure_is_reported(set).await, 3);
        }
    }

    #[tokio::test]
    async fn only_a_page_of_the_site_can_be_deprecated() {
        let runtime = TestDatabase::new().start().await;
        let ctx = runtime.ctx();
        let foreign = ComponentDeprecationService::set(&ctx, replace_input()).await;
        assert_eq!(foreign.unwrap_err().error_type, ErrorType::PageNotFound);
        assert_eq!(runtime.count("INSERT INTO"), 0);
    }

    #[tokio::test]
    async fn clearing_tells_whether_there_was_a_deprecation() {
        let input = ClearComponentDeprecationInput {
            site_id: 1,
            component_page_id: 10,
        };
        for (rows, cleared) in [(1, true), (0, false)] {
            let runtime = TestDatabase::new()
                .affects(
                    [
                        "DELETE FROM \"component_deprecation\"",
                        "\"site_id\" = 1",
                        "\"component_page_id\" = 10",
                    ],
                    rows,
                )
                .start()
                .await;
            let clear = async |ctx: &ServiceContext<'_>| {
                ComponentDeprecationService::clear(ctx, input.clone()).await
            };
            let output = clear(&runtime.ctx()).await.unwrap();
            assert_eq!(output, ClearComponentDeprecationOutput { cleared });
            assert_eq!(runtime.assert_every_failure_is_reported(clear).await, 1);
        }
    }

    #[tokio::test]
    async fn a_deprecation_is_read_with_the_slug_its_page_has_now() {
        let input = GetComponentDeprecationInput {
            site_id: 1,
            component_page_id: 10,
        };
        for (existing, page, expected, statements) in [
            (None, None, None, 1),
            (
                Some(deprecation(10)),
                None,
                Some(expected_notice(10, "")),
                2,
            ),
            (
                Some(deprecation(10)),
                Some(sample_page()),
                Some(expected_notice(10, "sample")),
                2,
            ),
        ] {
            let runtime = TestDatabase::new()
                .rows("FROM \"component_deprecation\"", existing)
                .rows("FROM \"page\"", page)
                .start()
                .await;
            let get = async |ctx: &ServiceContext<'_>| {
                ComponentDeprecationService::get(ctx, input.clone()).await
            };
            assert_eq!(get(&runtime.ctx()).await.unwrap(), expected);
            let failed = runtime.assert_every_failure_is_reported(get).await;
            assert_eq!(failed, statements);
        }
    }

    #[tokio::test]
    async fn a_page_lists_the_deprecated_components_it_includes() {
        let input = ListPageComponentDeprecationsInput {
            site_id: 1,
            page_id: 20,
        };
        let connection = |to_page_id| page_connection::Model {
            from_page_id: 20,
            to_page_id,
            connection_type: ConnectionType::Component,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            count: 1,
        };
        let connections = vec![connection(10), connection(11)];
        for (connections, deprecations, expected, statements) in [
            (vec![], vec![], vec![], 1),
            (connections.clone(), vec![], vec![], 2),
            (
                connections,
                vec![deprecation(10), deprecation(11)],
                vec![expected_notice(10, "sample"), expected_notice(11, "")],
                3,
            ),
        ] {
            let runtime = TestDatabase::new()
                .rows(
                    ["FROM \"page_connection\"", "\"from_page_id\" = 20"],
                    connections,
                )
                .rows(
                    [
                        "FROM \"component_deprecation\"",
                        "\"component_page_id\" IN (10, 11)",
                    ],
                    deprecations,
                )
                .rows(
                    ["FROM \"page\"", "\"page_id\" IN (10, 11)"],
                    [sample_page()],
                )
                .start()
                .await;
            let list = async |ctx: &ServiceContext<'_>| {
                ComponentDeprecationService::list_for_page(ctx, input.clone()).await
            };
            assert_eq!(list(&runtime.ctx()).await.unwrap(), expected);
            let failed = runtime.assert_every_failure_is_reported(list).await;
            assert_eq!(failed, statements);
        }
    }
}
