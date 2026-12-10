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
    use time::Month;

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
}
