use super::structs::{
    ContentGateDecision, ContentGateEvaluation, ContentGatePreferenceMode,
    ContentGateViewerContext, TriggeredContentGate, UpsertSiteContentGate,
    UserSiteContentGatePreferenceOutput,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page_content_gate::{self, Entity as PageContentGate};
use crate::models::site_content_gate::{
    self, Entity as SiteContentGate, Model as SiteContentGateModel,
};
use crate::models::user::Entity as User;
use crate::models::user_site_content_gate_preference::{
    self, Entity as UserSiteContentGatePreference,
};
use crate::services::ServiceContext;
use crate::services::content_warning::normalize_content_warning_tag;
use crate::utils::now;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, FromQueryResult,
    QueryFilter, QueryOrder, Set, Statement, Value,
};
use std::collections::{BTreeMap, BTreeSet};
use time::{Date, OffsetDateTime};

#[derive(Debug)]
pub struct ContentGateService;

pub fn calculate_age_years(birthday: Date, today: Date) -> i32 {
    let mut years = today.year() - birthday.year();
    if (today.month() as u8, today.day()) < (birthday.month() as u8, birthday.day()) {
        years -= 1;
    }
    years.max(0)
}

pub fn can_modify_page_content_gate(
    gate: &SiteContentGateModel,
    actor_role_ids: &[i64],
    actor_is_admin: bool,
) -> bool {
    if actor_is_admin || gate.allowed_editor_role_ids.is_empty() {
        return true;
    }
    actor_role_ids
        .iter()
        .any(|role_id| gate.allowed_editor_role_ids.contains(role_id))
}

pub fn evaluate_content_gates(
    gates: &[SiteContentGateModel],
    viewer: ContentGateViewerContext,
    user_site_preferences: &BTreeMap<String, ContentGatePreferenceMode>,
    today: Date,
) -> ContentGateEvaluation {
    if gates.is_empty() {
        return ContentGateEvaluation {
            decision: ContentGateDecision::Allow,
            gates: Vec::new(),
            required_min_age: None,
        };
    }

    let triggered: Vec<TriggeredContentGate> = gates
        .iter()
        .map(|g| TriggeredContentGate {
            content_gate_id: g.content_gate_id,
            tag: g.tag.clone(),
            label: g.label.clone(),
            warning_message: g.warning_message.clone(),
            min_age: g.min_age,
            require_membership: g.require_membership,
            require_authenticated: g.require_authenticated,
        })
        .collect();

    let required_min_age = gates.iter().filter_map(|g| g.min_age).max();

    // 1. Hard authentication / membership requirements
    let needs_membership = gates.iter().any(|g| g.require_membership);
    let needs_auth = needs_membership || gates.iter().any(|g| g.require_authenticated);
    if needs_auth && !viewer.authenticated {
        return ContentGateEvaluation {
            decision: ContentGateDecision::DenyAuthentication,
            gates: triggered,
            required_min_age,
        };
    }
    if needs_membership && !viewer.is_site_member {
        return ContentGateEvaluation {
            decision: ContentGateDecision::DenyMembership,
            gates: triggered,
            required_min_age,
        };
    }

    // 2. Age restriction (enforced if user has a birthday set)
    if let (Some(min_age), Some(birthday)) = (required_min_age, viewer.birthday) {
        let age = calculate_age_years(birthday, today);
        if age < i32::from(min_age) {
            return ContentGateEvaluation {
                decision: ContentGateDecision::DenyAge,
                gates: triggered,
                required_min_age: Some(min_age),
            };
        }
    }

    // 3. Per-site user preferences: hide_always > gate (default) > show_always
    let mut any_hide = false;
    let mut all_show_always = true;
    for gate in gates {
        let pref = user_site_preferences
            .get(&gate.tag)
            .copied()
            .unwrap_or(ContentGatePreferenceMode::Gate);
        match pref {
            ContentGatePreferenceMode::HideAlways => {
                any_hide = true;
                all_show_always = false;
            }
            ContentGatePreferenceMode::Gate => {
                all_show_always = false;
            }
            ContentGatePreferenceMode::ShowAlways => {}
        }
    }

    let decision = if any_hide {
        ContentGateDecision::Hide
    } else if all_show_always {
        ContentGateDecision::Allow
    } else {
        ContentGateDecision::ConfirmGate
    };

    ContentGateEvaluation {
        decision,
        gates: triggered,
        required_min_age,
    }
}

impl ContentGateService {
    pub async fn list_site_gates(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<Vec<SiteContentGateModel>> {
        SiteContentGate::find()
            .filter(site_content_gate::Column::SiteId.eq(site_id))
            .order_by_asc(site_content_gate::Column::Tag)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to list content gates for site ID {site_id}"),
                    ErrorType::ContentGate,
                )
            })
    }

    pub async fn upsert_site_gate(
        ctx: &ServiceContext<'_>,
        input: UpsertSiteContentGate,
    ) -> Result<SiteContentGateModel> {
        let tag = normalize_content_warning_tag(&input.tag)?;
        let label = input.label.trim().to_owned();
        if label.is_empty() {
            bail!(Error::new(
                "content gate label cannot be empty",
                ErrorType::BadRequest,
            ));
        }
        if let Some(age) = input.min_age
            && !(1..=120).contains(&age)
        {
            bail!(Error::new(
                "content gate min_age must be between 1 and 120",
                ErrorType::BadRequest,
            ));
        }

        let existing = SiteContentGate::find()
            .filter(site_content_gate::Column::SiteId.eq(input.site_id))
            .filter(site_content_gate::Column::Tag.eq(tag.clone()))
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to query content gate '{tag}' for site ID {}",
                        input.site_id
                    ),
                    ErrorType::ContentGate,
                )
            })?;

        if let Some(current) = existing {
            let mut active: site_content_gate::ActiveModel = current.into();
            active.label = Set(label);
            active.warning_message = Set(input.warning_message.trim().to_owned());
            active.min_age = Set(input.min_age);
            active.require_membership = Set(input.require_membership);
            active.require_authenticated = Set(input.require_authenticated);
            active.allowed_editor_role_ids = Set(input.allowed_editor_role_ids);
            active.updated_at = Set(Some(now()));
            active.update(ctx.transaction()).await.or_raise(|| {
                Error::new(
                    format!("failed to update content gate '{tag}'"),
                    ErrorType::ContentGate,
                )
            })
        } else {
            let active = site_content_gate::ActiveModel {
                site_id: Set(input.site_id),
                tag: Set(tag.clone()),
                label: Set(label),
                warning_message: Set(input.warning_message.trim().to_owned()),
                min_age: Set(input.min_age),
                require_membership: Set(input.require_membership),
                require_authenticated: Set(input.require_authenticated),
                allowed_editor_role_ids: Set(input.allowed_editor_role_ids),
                ..Default::default()
            };
            active.insert(ctx.transaction()).await.or_raise(|| {
                Error::new(
                    format!("failed to create content gate '{tag}'"),
                    ErrorType::ContentGate,
                )
            })
        }
    }

    pub async fn delete_site_gate(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        content_gate_id: i64,
    ) -> Result<bool> {
        let res = SiteContentGate::delete_many()
            .filter(site_content_gate::Column::SiteId.eq(site_id))
            .filter(site_content_gate::Column::ContentGateId.eq(content_gate_id))
            .exec(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to delete content gate ID {content_gate_id}"),
                    ErrorType::ContentGate,
                )
            })?;
        Ok(res.rows_affected > 0)
    }

    pub async fn list_page_gates(
        ctx: &ServiceContext<'_>,
        page_id: i64,
    ) -> Result<Vec<SiteContentGateModel>> {
        let links = PageContentGate::find()
            .filter(page_content_gate::Column::PageId.eq(page_id))
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to load content gates for page ID {page_id}"),
                    ErrorType::ContentGate,
                )
            })?;
        if links.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<i64> = links.into_iter().map(|l| l.content_gate_id).collect();
        SiteContentGate::find()
            .filter(site_content_gate::Column::ContentGateId.is_in(ids))
            .order_by_asc(site_content_gate::Column::Tag)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to resolve content gate definitions for page ID {page_id}"
                    ),
                    ErrorType::ContentGate,
                )
            })
    }

    pub async fn set_page_gates(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
        tags: &[String],
        actor_user_id: i64,
        actor_role_ids: &[i64],
        actor_is_admin: bool,
    ) -> Result<Vec<SiteContentGateModel>> {
        let mut normalized_tags = BTreeSet::new();
        for raw in tags {
            normalized_tags.insert(normalize_content_warning_tag(raw)?);
        }

        let site_gates = Self::list_site_gates(ctx, site_id).await?;
        let by_tag: BTreeMap<String, SiteContentGateModel> =
            site_gates.into_iter().map(|g| (g.tag.clone(), g)).collect();

        let mut desired_gates = Vec::new();
        for tag in &normalized_tags {
            let gate = by_tag.get(tag).ok_or_else(|| {
                Error::new(
                    format!(
                        "content gate tag '{tag}' is not configured on site ID {site_id}"
                    ),
                    ErrorType::ContentGateNotFound,
                )
            })?;
            desired_gates.push(gate.clone());
        }

        let current_gates = Self::list_page_gates(ctx, page_id).await?;
        let current_ids: BTreeSet<i64> =
            current_gates.iter().map(|g| g.content_gate_id).collect();
        let desired_ids: BTreeSet<i64> =
            desired_gates.iter().map(|g| g.content_gate_id).collect();

        // Verify actor role permissions for every added or removed gate
        for gate in &current_gates {
            if !desired_ids.contains(&gate.content_gate_id)
                && !can_modify_page_content_gate(gate, actor_role_ids, actor_is_admin)
            {
                bail!(Error::new(
                    format!("role not permitted to remove content gate '{}'", gate.tag),
                    ErrorType::ContentGateRoleRestricted {
                        tag: gate.tag.clone(),
                    },
                ));
            }
        }
        for gate in &desired_gates {
            if !current_ids.contains(&gate.content_gate_id)
                && !can_modify_page_content_gate(gate, actor_role_ids, actor_is_admin)
            {
                bail!(Error::new(
                    format!("role not permitted to apply content gate '{}'", gate.tag),
                    ErrorType::ContentGateRoleRestricted {
                        tag: gate.tag.clone(),
                    },
                ));
            }
        }

        // Remove unselected gates
        for gate in &current_gates {
            if !desired_ids.contains(&gate.content_gate_id) {
                PageContentGate::delete_by_id((page_id, gate.content_gate_id))
                    .exec(ctx.transaction())
                    .await
                    .or_raise(|| {
                        Error::new(
                            format!(
                                "failed to remove content gate from page ID {page_id}"
                            ),
                            ErrorType::ContentGate,
                        )
                    })?;
            }
        }

        // Insert newly selected gates
        for gate in &desired_gates {
            if !current_ids.contains(&gate.content_gate_id) {
                let active = page_content_gate::ActiveModel {
                    page_id: Set(page_id),
                    content_gate_id: Set(gate.content_gate_id),
                    applied_by_user_id: Set(Some(actor_user_id)),
                    ..Default::default()
                };
                active.insert(ctx.transaction()).await.or_raise(|| {
                    Error::new(
                        format!("failed to attach content gate to page ID {page_id}"),
                        ErrorType::ContentGate,
                    )
                })?;
            }
        }

        Ok(desired_gates)
    }

    pub async fn list_user_preferences(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        site_id: i64,
    ) -> Result<Vec<UserSiteContentGatePreferenceOutput>> {
        let rows = UserSiteContentGatePreference::find()
            .filter(user_site_content_gate_preference::Column::UserId.eq(user_id))
            .filter(user_site_content_gate_preference::Column::SiteId.eq(site_id))
            .order_by_asc(user_site_content_gate_preference::Column::Tag)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to list content gate preferences for user ID {user_id} on site ID {site_id}"
                    ),
                    ErrorType::ContentGate,
                )
            })?;
        Ok(rows
            .into_iter()
            .map(|r| UserSiteContentGatePreferenceOutput {
                site_id: r.site_id,
                tag: r.tag,
                mode: ContentGatePreferenceMode::from_db(&r.mode),
                created_at: r.created_at,
                updated_at: r.updated_at,
            })
            .collect())
    }

    pub async fn set_user_preference(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        site_id: i64,
        tag: &str,
        mode: ContentGatePreferenceMode,
    ) -> Result<UserSiteContentGatePreferenceOutput> {
        let tag = normalize_content_warning_tag(tag)?;
        #[derive(Debug, FromQueryResult)]
        struct Timestamps {
            created_at: OffsetDateTime,
            updated_at: OffsetDateTime,
        }
        let stmt = Statement::from_sql_and_values(
            ctx.transaction().get_database_backend(),
            "INSERT INTO user_site_content_gate_preference (user_id, site_id, tag, mode, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, NOW(), NOW()) \
             ON CONFLICT (user_id, site_id, tag) DO UPDATE SET mode = EXCLUDED.mode, updated_at = NOW() \
             RETURNING created_at, updated_at",
            [
                Value::from(user_id),
                Value::from(site_id),
                Value::from(tag.clone()),
                Value::from(mode.as_str()),
            ],
        );
        let ts = Timestamps::find_by_statement(stmt)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to save content gate preference for user ID {user_id}"
                    ),
                    ErrorType::ContentGate,
                )
            })?
            .ok_or_else(|| {
                Error::new(
                    "content gate preference upsert returned no row",
                    ErrorType::ContentGate,
                )
            })?;

        Ok(UserSiteContentGatePreferenceOutput {
            site_id,
            tag,
            mode,
            created_at: ts.created_at,
            updated_at: ts.updated_at,
        })
    }

    pub async fn remove_user_preference(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        site_id: i64,
        tag: &str,
    ) -> Result<bool> {
        let tag = normalize_content_warning_tag(tag)?;
        let res = UserSiteContentGatePreference::delete_many()
            .filter(user_site_content_gate_preference::Column::UserId.eq(user_id))
            .filter(user_site_content_gate_preference::Column::SiteId.eq(site_id))
            .filter(user_site_content_gate_preference::Column::Tag.eq(tag))
            .exec(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to remove content gate preference for user ID {user_id}"
                    ),
                    ErrorType::ContentGate,
                )
            })?;
        Ok(res.rows_affected > 0)
    }

    pub async fn evaluate_for_page(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
        viewer_user_id: Option<i64>,
        is_site_member: bool,
    ) -> Result<Option<ContentGateEvaluation>> {
        let gates = Self::list_page_gates(ctx, page_id).await?;
        if gates.is_empty() {
            return Ok(None);
        }

        let (birthday, prefs) = if let Some(user_id) = viewer_user_id {
            let user = User::find_by_id(user_id)
                .one(ctx.transaction())
                .await
                .or_raise(|| {
                    Error::new(
                        format!(
                            "failed to load user ID {user_id} for content gate check"
                        ),
                        ErrorType::ContentGate,
                    )
                })?;
            let pref_list = Self::list_user_preferences(ctx, user_id, site_id).await?;
            let map: BTreeMap<String, ContentGatePreferenceMode> =
                pref_list.into_iter().map(|p| (p.tag, p.mode)).collect();
            (user.and_then(|u| u.birthday), map)
        } else {
            (None, BTreeMap::new())
        };

        let viewer = ContentGateViewerContext {
            authenticated: viewer_user_id.is_some(),
            is_site_member,
            birthday,
        };
        Ok(Some(evaluate_content_gates(
            &gates,
            viewer,
            &prefs,
            now().date(),
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::page_content_gate::Model as PageContentGateModel;
    use crate::models::user::Model as UserModel;
    use crate::models::user_site_content_gate_preference::Model as PreferenceModel;
    use crate::services::context::test_state::sample_user;
    use crate::services::user::test_support::Script;
    use time::macros::date;
    use time::{Duration, Month};

    fn gate(
        tag: &str,
        min_age: Option<i16>,
        require_membership: bool,
    ) -> SiteContentGateModel {
        SiteContentGateModel {
            content_gate_id: 1,
            site_id: 10,
            tag: tag.to_owned(),
            label: format!("Label {tag}"),
            warning_message: format!("Warning for {tag}"),
            min_age,
            require_membership,
            require_authenticated: false,
            allowed_editor_role_ids: vec![5],
            created_at: now(),
            updated_at: None,
        }
    }

    #[test]
    fn calculates_age_accurately_across_birthday_boundary() {
        let today = Date::from_calendar_date(2026, Month::December, 10).unwrap();
        let exact_18 = Date::from_calendar_date(2008, Month::December, 10).unwrap();
        let day_before_18 = Date::from_calendar_date(2008, Month::December, 11).unwrap();
        assert_eq!(calculate_age_years(exact_18, today), 18);
        assert_eq!(calculate_age_years(day_before_18, today), 17);
    }

    #[test]
    fn enforces_membership_age_and_per_site_user_preferences() {
        let today = Date::from_calendar_date(2026, Month::December, 10).unwrap();
        let adult_gate = gate("adult", Some(18), true);
        let prefs = BTreeMap::new();

        // Anonymous blocked by membership/auth
        let anon = evaluate_content_gates(
            std::slice::from_ref(&adult_gate),
            ContentGateViewerContext::default(),
            &prefs,
            today,
        );
        assert_eq!(anon.decision, ContentGateDecision::DenyAuthentication);
        assert!(anon.protects_content());

        // Authenticated non-member blocked by membership
        let non_member = evaluate_content_gates(
            std::slice::from_ref(&adult_gate),
            ContentGateViewerContext {
                authenticated: true,
                is_site_member: false,
                birthday: Some(Date::from_calendar_date(1995, Month::May, 1).unwrap()),
            },
            &prefs,
            today,
        );
        assert_eq!(non_member.decision, ContentGateDecision::DenyMembership);

        // Underage member blocked by age
        let underage = evaluate_content_gates(
            std::slice::from_ref(&adult_gate),
            ContentGateViewerContext {
                authenticated: true,
                is_site_member: true,
                birthday: Some(
                    Date::from_calendar_date(2010, Month::January, 1).unwrap(),
                ),
            },
            &prefs,
            today,
        );
        assert_eq!(underage.decision, ContentGateDecision::DenyAge);

        // Eligible adult member defaults to ConfirmGate
        let adult_viewer = ContentGateViewerContext {
            authenticated: true,
            is_site_member: true,
            birthday: Some(Date::from_calendar_date(2000, Month::January, 1).unwrap()),
        };
        let default_eval = evaluate_content_gates(
            std::slice::from_ref(&adult_gate),
            adult_viewer,
            &prefs,
            today,
        );
        assert_eq!(default_eval.decision, ContentGateDecision::ConfirmGate);

        // Per-site ShowAlways allows immediately
        let show_prefs = BTreeMap::from([(
            String::from("adult"),
            ContentGatePreferenceMode::ShowAlways,
        )]);
        let show_eval = evaluate_content_gates(
            std::slice::from_ref(&adult_gate),
            adult_viewer,
            &show_prefs,
            today,
        );
        assert_eq!(show_eval.decision, ContentGateDecision::Allow);

        // Per-site HideAlways hides content
        let hide_prefs = BTreeMap::from([(
            String::from("adult"),
            ContentGatePreferenceMode::HideAlways,
        )]);
        let hide_eval =
            evaluate_content_gates(&[adult_gate], adult_viewer, &hide_prefs, today);
        assert_eq!(hide_eval.decision, ContentGateDecision::Hide);
        assert!(hide_eval.protects_content());
    }

    #[test]
    fn checks_role_permissions_for_modifying_page_content_gates() {
        let restricted = gate("adult", Some(18), false);
        assert!(!can_modify_page_content_gate(&restricted, &[1, 2], false));
        assert!(can_modify_page_content_gate(&restricted, &[5], false));
        assert!(can_modify_page_content_gate(&restricted, &[], true));
    }

    fn numbered(content_gate_id: i64, tag: &str) -> SiteContentGateModel {
        SiteContentGateModel {
            content_gate_id,
            created_at: OffsetDateTime::UNIX_EPOCH,
            ..gate(tag, None, false)
        }
    }

    fn link(content_gate_id: i64) -> PageContentGateModel {
        PageContentGateModel {
            page_id: 20,
            content_gate_id,
            applied_by_user_id: Some(42),
            created_at: OffsetDateTime::UNIX_EPOCH,
        }
    }

    fn upsert(tag: &str, label: &str, min_age: Option<i16>) -> UpsertSiteContentGate {
        UpsertSiteContentGate {
            site_id: 10,
            tag: str!(tag),
            label: str!(label),
            warning_message: str!(" Adults only "),
            min_age,
            require_membership: true,
            require_authenticated: false,
            allowed_editor_role_ids: vec![5, 6],
        }
    }

    #[test]
    fn a_page_without_gates_is_allowed_to_everyone() {
        let evaluation = evaluate_content_gates(
            &[],
            ContentGateViewerContext::default(),
            &BTreeMap::new(),
            date!(2026 - 12 - 10),
        );
        assert_eq!(evaluation.decision, ContentGateDecision::Allow);
        assert!(evaluation.gates.is_empty());
        assert_eq!(evaluation.required_min_age, None);
        assert!(!evaluation.protects_content());
    }

    #[test]
    fn the_strictest_of_several_gates_decides() {
        let today = date!(2026 - 12 - 10);
        let gates = [
            gate("mild", Some(13), false),
            gate("adult", Some(18), false),
        ];
        let viewer = |birthday| ContentGateViewerContext {
            authenticated: true,
            is_site_member: false,
            birthday: Some(birthday),
        };
        let show_both = BTreeMap::from([
            (str!("mild"), ContentGatePreferenceMode::ShowAlways),
            (str!("adult"), ContentGatePreferenceMode::ShowAlways),
        ]);
        let show_mild = BTreeMap::from([
            (str!("mild"), ContentGatePreferenceMode::ShowAlways),
            (str!("adult"), ContentGatePreferenceMode::Gate),
        ]);
        let hide_mild = BTreeMap::from([
            (str!("mild"), ContentGatePreferenceMode::HideAlways),
            (str!("adult"), ContentGatePreferenceMode::ShowAlways),
        ]);
        let adult = date!(2008 - 12 - 10);
        for (birthday, preferences, expected) in [
            (
                date!(2008 - 12 - 11),
                &show_both,
                ContentGateDecision::DenyAge,
            ),
            (adult, &show_both, ContentGateDecision::Allow),
            (adult, &show_mild, ContentGateDecision::ConfirmGate),
            (adult, &hide_mild, ContentGateDecision::Hide),
        ] {
            let evaluation =
                evaluate_content_gates(&gates, viewer(birthday), preferences, today);
            assert_eq!(evaluation.decision, expected);
            assert_eq!(evaluation.required_min_age, Some(18));
            let tags: Vec<_> = evaluation.gates.iter().map(|gate| &gate.tag).collect();
            assert_eq!(tags, ["mild", "adult"]);
        }
    }

    #[test]
    fn a_gate_for_signed_in_readers_does_not_need_membership() {
        let gates = [SiteContentGateModel {
            require_authenticated: true,
            ..gate("spoiler", None, false)
        }];
        for (authenticated, expected) in [
            (false, ContentGateDecision::DenyAuthentication),
            (true, ContentGateDecision::ConfirmGate),
        ] {
            let viewer = ContentGateViewerContext {
                authenticated,
                ..Default::default()
            };
            let evaluation = evaluate_content_gates(
                &gates,
                viewer,
                &BTreeMap::new(),
                date!(2026 - 12 - 10),
            );
            assert_eq!(evaluation.decision, expected);
        }
    }

    async fn site_gates(ctx: &ServiceContext<'_>) -> Result<Vec<SiteContentGateModel>> {
        ContentGateService::list_site_gates(ctx, 10).await
    }

    #[tokio::test]
    async fn gates_of_a_site_are_listed_by_tag() {
        let script = Script::default().rows([numbered(1, "adult")]);
        let (gates, sql) = script.run(site_gates).await;
        assert_eq!(gates.unwrap(), [numbered(1, "adult")]);
        assert!(sql[0].contains(r#"WHERE "site_content_gate"."site_id" = 10"#));
        assert!(sql[0].ends_with(r#"ORDER BY "site_content_gate"."tag" ASC"#));
        script
            .assert_failures_surface(ErrorType::ContentGate, site_gates)
            .await;
    }

    async fn save_gate(ctx: &ServiceContext<'_>) -> Result<SiteContentGateModel> {
        let input = upsert(" Adult ", " Adults ", Some(18));
        ContentGateService::upsert_site_gate(ctx, input).await
    }

    #[tokio::test]
    async fn saving_a_new_gate_inserts_the_trimmed_values() {
        let script = Script::default().no_rows().rows([numbered(1, "adult")]);
        let (gate, sql) = script.run(save_gate).await;
        assert_eq!(gate.unwrap().content_gate_id, 1);
        assert!(sql[0].contains(r#""site_content_gate"."site_id" = 10"#));
        assert!(sql[0].contains(r#""site_content_gate"."tag" = 'adult'"#));
        assert!(sql[1].starts_with(r#"INSERT INTO "site_content_gate""#));
        let values =
            "VALUES (10, 'adult', 'Adults', 'Adults only', 18, TRUE, FALSE, ARRAY [5,6]";
        assert!(sql[1].contains(values), "{}", sql[1]);
        script
            .assert_failures_surface(ErrorType::ContentGate, save_gate)
            .await;
    }

    #[tokio::test]
    async fn saving_an_existing_gate_updates_it_in_place() {
        let script = Script::default()
            .rows([numbered(7, "adult")])
            .rows([numbered(7, "adult")]);
        let (gate, sql) = script.run(save_gate).await;
        assert_eq!(gate.unwrap().content_gate_id, 7);
        assert!(sql[1].starts_with(r#"UPDATE "site_content_gate" SET "#));
        for assignment in [
            r#""label" = 'Adults'"#,
            r#""warning_message" = 'Adults only'"#,
            r#""min_age" = 18"#,
            r#""require_membership" = TRUE"#,
            r#""require_authenticated" = FALSE"#,
            r#""allowed_editor_role_ids" = ARRAY [5,6]"#,
            r#""updated_at" = '"#,
            r#"WHERE "site_content_gate"."content_gate_id" = 7"#,
        ] {
            assert!(sql[1].contains(assignment), "{assignment}");
        }
        assert!(!sql[1].contains(r#""tag" ="#));
        script
            .assert_failures_surface(ErrorType::ContentGate, save_gate)
            .await;
    }

    #[tokio::test]
    async fn the_age_limit_is_accepted_only_from_1_to_120() {
        for age in [1, 120] {
            let (gate, sql) = Script::default()
                .no_rows()
                .rows([numbered(1, "adult")])
                .run(async |ctx| {
                    let input = upsert("adult", "Adults", Some(age));
                    ContentGateService::upsert_site_gate(ctx, input).await
                })
                .await;
            gate.unwrap();
            assert!(sql[1].contains(&format!("'Adults only', {age}, ")));
        }
        for input in [
            upsert("adult", "Adults", Some(0)),
            upsert("adult", "Adults", Some(121)),
            upsert("adult", "  ", Some(18)),
            upsert("  ", "Adults", Some(18)),
        ] {
            let (gate, _) = Script::default()
                .run(async |ctx| ContentGateService::upsert_site_gate(ctx, input).await)
                .await;
            assert_eq!(gate.unwrap_err().error_type, ErrorType::BadRequest);
        }
    }

    async fn delete_gate(ctx: &ServiceContext<'_>) -> Result<bool> {
        ContentGateService::delete_site_gate(ctx, 10, 7).await
    }

    #[tokio::test]
    async fn deleting_a_gate_is_limited_to_its_site() {
        for (rows, expected) in [(1, true), (0, false)] {
            let script = Script::default().affected(rows);
            let (deleted, sql) = script.run(delete_gate).await;
            assert_eq!(deleted.unwrap(), expected);
            assert!(sql[0].starts_with(r#"DELETE FROM "site_content_gate""#));
            assert!(sql[0].contains(r#""site_content_gate"."site_id" = 10"#));
            assert!(sql[0].contains(r#""site_content_gate"."content_gate_id" = 7"#));
            script
                .assert_failures_surface(ErrorType::ContentGate, delete_gate)
                .await;
        }
    }

    async fn page_gates(ctx: &ServiceContext<'_>) -> Result<Vec<SiteContentGateModel>> {
        ContentGateService::list_page_gates(ctx, 20).await
    }

    #[tokio::test]
    async fn gates_of_a_page_are_resolved_through_its_links() {
        let (gates, sql) = Script::default().no_rows().run(page_gates).await;
        assert!(gates.unwrap().is_empty());
        assert!(sql[0].contains(r#"WHERE "page_content_gate"."page_id" = 20"#));

        let gates = [numbered(1, "adult"), numbered(2, "gore")];
        let script = Script::default()
            .rows([link(1), link(2)])
            .rows(gates.clone());
        let (listed, sql) = script.run(page_gates).await;
        assert_eq!(listed.unwrap(), gates);
        assert!(sql[1].contains(r#""content_gate_id" IN (1, 2)"#));
        script
            .assert_failures_surface(ErrorType::ContentGate, page_gates)
            .await;
    }

    /// Sets the gates of page 20, which has "adult" and "gore", on a site that also defines "spoiler".
    async fn set_gates(
        ctx: &ServiceContext<'_>,
        tags: &[&str],
        role_ids: &[i64],
        is_admin: bool,
    ) -> Result<Vec<SiteContentGateModel>> {
        let tags: Vec<String> = tags.iter().map(|tag| str!(tag)).collect();
        ContentGateService::set_page_gates(ctx, 10, 20, &tags, 42, role_ids, is_admin)
            .await
    }

    fn page_with_two_gates() -> Script {
        let site_gates = [
            numbered(1, "adult"),
            numbered(2, "gore"),
            numbered(3, "spoiler"),
        ];
        Script::default()
            .rows(site_gates.clone())
            .rows([link(1), link(2)])
            .rows(site_gates.into_iter().take(2))
    }

    async fn swap_gates(ctx: &ServiceContext<'_>) -> Result<Vec<SiteContentGateModel>> {
        set_gates(ctx, &[" Spoiler ", "adult", "ADULT"], &[5], false).await
    }

    #[tokio::test]
    async fn setting_page_gates_writes_only_the_difference() {
        let script = page_with_two_gates().affected(1).rows([link(3)]);
        let (gates, sql) = script.run(swap_gates).await;
        assert_eq!(
            gates.unwrap(),
            [numbered(1, "adult"), numbered(3, "spoiler")]
        );
        assert!(sql[0].contains(r#""site_content_gate"."site_id" = 10"#));
        assert!(sql[3].starts_with(r#"DELETE FROM "page_content_gate""#));
        assert!(sql[3].contains(r#""page_content_gate"."page_id" = 20"#));
        assert!(sql[3].contains(r#""page_content_gate"."content_gate_id" = 2"#));
        assert!(sql[4].starts_with(r#"INSERT INTO "page_content_gate""#));
        assert!(sql[4].contains("VALUES (20, 3, 42)"));
        script
            .assert_failures_surface(ErrorType::ContentGate, swap_gates)
            .await;
    }

    #[tokio::test]
    async fn page_gates_can_be_changed_by_an_admin_or_left_alone_by_anyone() {
        let removal = page_with_two_gates().affected(1).affected(1);
        for (script, tags, is_admin) in [
            (removal, vec![], true),
            (page_with_two_gates(), vec!["adult", "gore"], false),
        ] {
            let (gates, _) = script
                .run(async |ctx| set_gates(ctx, &tags, &[], is_admin).await)
                .await;
            assert_eq!(gates.unwrap().len(), tags.len());
        }
    }

    #[tokio::test]
    async fn restricted_and_unknown_page_gates_are_refused_without_a_write() {
        let site_only = Script::default().rows([numbered(1, "adult")]);
        let restricted =
            |tag: &str| ErrorType::ContentGateRoleRestricted { tag: str!(tag) };
        for (script, tags, expected) in [
            (page_with_two_gates(), vec!["adult"], restricted("gore")),
            (
                page_with_two_gates(),
                vec!["adult", "gore", "spoiler"],
                restricted("spoiler"),
            ),
            (site_only, vec!["nope"], ErrorType::ContentGateNotFound),
            (Script::default(), vec!["adult", " "], ErrorType::BadRequest),
        ] {
            let (gates, sql) = script
                .run(async |ctx| set_gates(ctx, &tags, &[4, 6], false).await)
                .await;
            assert_eq!(gates.unwrap_err().error_type, expected);
            assert!(sql.iter().all(|sql| sql.starts_with("SELECT")));
        }
    }

    fn preference(tag: &str, mode: &str) -> PreferenceModel {
        PreferenceModel {
            user_id: 42,
            site_id: 10,
            tag: str!(tag),
            mode: str!(mode),
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: OffsetDateTime::UNIX_EPOCH + Duration::DAY,
        }
    }

    fn preference_output(
        tag: &str,
        mode: ContentGatePreferenceMode,
    ) -> UserSiteContentGatePreferenceOutput {
        UserSiteContentGatePreferenceOutput {
            site_id: 10,
            tag: str!(tag),
            mode,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: OffsetDateTime::UNIX_EPOCH + Duration::DAY,
        }
    }

    async fn preferences(
        ctx: &ServiceContext<'_>,
    ) -> Result<Vec<UserSiteContentGatePreferenceOutput>> {
        ContentGateService::list_user_preferences(ctx, 42, 10).await
    }

    #[tokio::test]
    async fn preferences_are_listed_for_one_user_and_site() {
        let script = Script::default().rows([
            preference("adult", "show_always"),
            preference("gore", "hide_always"),
        ]);
        let (listed, sql) = script.run(preferences).await;
        assert_eq!(
            listed.unwrap(),
            [
                preference_output("adult", ContentGatePreferenceMode::ShowAlways),
                preference_output("gore", ContentGatePreferenceMode::HideAlways),
            ]
        );
        assert!(sql[0].contains(r#"."user_id" = 42"#));
        assert!(sql[0].contains(r#"."site_id" = 10"#));
        script
            .assert_failures_surface(ErrorType::ContentGate, preferences)
            .await;
    }

    async fn hide_adult(
        ctx: &ServiceContext<'_>,
    ) -> Result<UserSiteContentGatePreferenceOutput> {
        let mode = ContentGatePreferenceMode::HideAlways;
        ContentGateService::set_user_preference(ctx, 42, 10, " Adult ", mode).await
    }

    #[tokio::test]
    async fn a_preference_is_stored_under_the_normalized_tag() {
        let script = Script::default().rows([preference("adult", "hide_always")]);
        let (saved, sql) = script.run(hide_adult).await;
        let expected = preference_output("adult", ContentGatePreferenceMode::HideAlways);
        assert_eq!(saved.unwrap(), expected);
        assert!(sql[0].contains("VALUES (42, 10, 'adult', 'hide_always', NOW(), NOW())"));
        script
            .assert_failures_surface(ErrorType::ContentGate, hide_adult)
            .await;

        let (saved, _) = Script::default().no_rows().run(hide_adult).await;
        let error = saved.unwrap_err();
        assert_eq!(error.error_type, ErrorType::ContentGate);
        assert!(error.message.contains("returned no row"));
    }

    async fn remove_adult(ctx: &ServiceContext<'_>) -> Result<bool> {
        ContentGateService::remove_user_preference(ctx, 42, 10, " Adult ").await
    }

    #[tokio::test]
    async fn removing_a_preference_touches_one_user_site_and_tag() {
        for (rows, expected) in [(1, true), (0, false)] {
            let script = Script::default().affected(rows);
            let (removed, sql) = script.run(remove_adult).await;
            assert_eq!(removed.unwrap(), expected);
            assert!(
                sql[0].starts_with(r#"DELETE FROM "user_site_content_gate_preference""#)
            );
            for predicate in [
                r#"."user_id" = 42"#,
                r#"."site_id" = 10"#,
                r#"."tag" = 'adult'"#,
            ] {
                assert!(sql[0].contains(predicate), "{predicate}");
            }
            script
                .assert_failures_surface(ErrorType::ContentGate, remove_adult)
                .await;
        }
    }

    #[tokio::test]
    async fn an_empty_preference_tag_is_refused_before_any_statement() {
        let (outcomes, _) = Script::default()
            .run(async |ctx| {
                let mode = ContentGatePreferenceMode::Gate;
                let set = ContentGateService::set_user_preference(ctx, 42, 10, " ", mode);
                let remove = ContentGateService::remove_user_preference(ctx, 42, 10, " ");
                (set.await, remove.await)
            })
            .await;
        assert_eq!(outcomes.0.unwrap_err().error_type, ErrorType::BadRequest);
        assert_eq!(outcomes.1.unwrap_err().error_type, ErrorType::BadRequest);
    }

    fn gated_page() -> Script {
        Script::default()
            .rows([link(1)])
            .rows([SiteContentGateModel {
                min_age: Some(18),
                ..numbered(1, "adult")
            }])
    }

    async fn visit(
        ctx: &ServiceContext<'_>,
        user_id: Option<i64>,
    ) -> Result<Option<ContentGateEvaluation>> {
        ContentGateService::evaluate_for_page(ctx, 10, 20, user_id, false).await
    }

    #[tokio::test]
    async fn a_page_is_evaluated_with_the_birthday_and_preferences_of_its_reader() {
        let adult = UserModel {
            birthday: Some(date!(1990 - 01 - 01)),
            ..sample_user(42)
        };
        let newborn = UserModel {
            birthday: Some(now().date()),
            ..sample_user(42)
        };
        let show = preference("adult", "show_always");
        let reader = |user: UserModel| gated_page().rows([user]).rows([show.clone()]);
        for (script, user_id, expected) in [
            (gated_page(), None, ContentGateDecision::ConfirmGate),
            (reader(adult.clone()), Some(42), ContentGateDecision::Allow),
            (reader(newborn), Some(42), ContentGateDecision::DenyAge),
            (
                gated_page().rows([adult.clone()]).no_rows(),
                Some(42),
                ContentGateDecision::ConfirmGate,
            ),
        ] {
            let (evaluation, _) = script.run(async |ctx| visit(ctx, user_id).await).await;
            assert_eq!(evaluation.unwrap().unwrap().decision, expected);
        }

        let script = reader(adult);
        let (_, sql) = script.run(async |ctx| visit(ctx, Some(42)).await).await;
        assert!(sql[2].contains(r#""user"."user_id" = 42"#));
        assert!(sql[3].contains(r#"."site_id" = 10"#));
        script
            .assert_failures_surface(ErrorType::ContentGate, async |ctx| {
                visit(ctx, Some(42)).await
            })
            .await;
    }

    #[tokio::test]
    async fn an_ungated_page_has_no_evaluation() {
        let (evaluation, _) = Script::default()
            .no_rows()
            .run(async |ctx| visit(ctx, Some(42)).await)
            .await;
        assert_eq!(evaluation.unwrap(), None);
    }
}
