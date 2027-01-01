/*
 * services/site/service/lookup/tests.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 *
 * This program is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
 * GNU Affero General Public License for more details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with this program. If not, see <http://www.gnu.org/licenses/>.
 */

use super::*;
use crate::error::exn_any_error;
use crate::models::alias;
use crate::services::context::test_state::sample_site;
use crate::services::user::test_support::Script;
use time::OffsetDateTime;

fn site_alias(slug: &str, target_id: i64) -> alias::Model {
    alias::Model {
        alias_id: 5,
        alias_type: AliasType::Site,
        created_at: OffsetDateTime::UNIX_EPOCH,
        created_by: 42,
        target_id,
        slug: str!(slug),
    }
}

#[tokio::test]
async fn aliased_slug_resolves_to_the_site_it_points_to() {
    let target = SiteModel {
        site_id: 99,
        ..sample_site()
    };
    let (site, sql) = Script::default()
        .rows([site_alias("old-slug", 99)])
        .rows([target])
        .run(async |ctx| {
            SiteService::get_optional(ctx, Reference::from("old-slug")).await
        })
        .await;
    assert_eq!(site.unwrap().unwrap().site_id, 99);
    assert!(
        sql[0].contains(r#""alias"."slug" = 'old-slug'"#),
        "{}",
        sql[0]
    );
    assert!(sql[1].contains(r#""site"."site_id" = 99"#), "{}", sql[1]);
}

#[tokio::test]
async fn settings_lock_takes_the_row_of_the_referenced_site() {
    let by_id = Script::default().rows([sample_site()]);
    let by_slug = Script::default()
        .no_rows()
        .rows([sample_site()])
        .rows([sample_site()]);
    for (script, reference) in [
        (by_id, Reference::Id(1)),
        (by_slug, Reference::from("test-site")),
    ] {
        let lock = async |ctx: &ServiceContext<'_>| {
            SiteService::get_for_update(ctx, reference.clone()).await
        };
        let (site, sql) = script.run(&lock).await;
        assert_eq!(site.unwrap().site_id, 1);
        let lock_statement = sql.last().unwrap();
        assert!(lock_statement.contains(r#""site"."site_id" = 1"#));
        assert!(lock_statement.ends_with("FOR UPDATE"), "{lock_statement}");
        script.assert_failures_surface(ErrorType::Site, &lock).await;
    }
}

#[tokio::test]
async fn settings_of_a_missing_site_cannot_be_locked() {
    for (script, reference) in [
        (Script::default().no_rows(), Reference::Id(1)),
        (
            Script::default().no_rows().no_rows(),
            Reference::from("test-site"),
        ),
    ] {
        let (site, _) = script
            .run(async |ctx| SiteService::get_for_update(ctx, reference).await)
            .await;
        assert_eq!(site.unwrap_err().error_type, ErrorType::SiteNotFound);
    }
}

#[tokio::test]
async fn site_id_is_taken_from_an_id_as_is_and_looked_up_for_a_slug() {
    let get_id = async |ctx: &ServiceContext<'_>| {
        SiteService::get_id(ctx, Reference::from("test-site")).await
    };
    let (id, _) = Script::default()
        .run(async |ctx| SiteService::get_id(ctx, Reference::Id(7)).await)
        .await;
    assert_eq!(id.unwrap(), 7);

    let (id, sql) = Script::default()
        .no_rows()
        .rows([sample_site()])
        .run(&get_id)
        .await;
    assert_eq!(id.unwrap(), 1);
    assert!(
        sql[1].contains(r#""site"."slug" = 'test-site' AND "site"."deleted_at" IS NULL"#)
    );

    let (id, _) = Script::default().no_rows().no_rows().run(&get_id).await;
    assert!(exn_any_error(&id.unwrap_err(), |error| {
        error.error_type == ErrorType::SiteNotFound
    }));
}

#[tokio::test]
async fn forum_settings_come_from_the_site_row() {
    let forum_settings = async |ctx: &ServiceContext<'_>| {
        SiteService::get_forum_settings(ctx, Reference::Id(1)).await
    };
    let script = Script::default().rows([SiteModel {
        forum_max_nest_level: 6,
        ..sample_site()
    }]);
    let (settings, _) = script.run(&forum_settings).await;
    let settings = settings.unwrap();
    assert_eq!(settings.max_nest_level, 6);
    assert!(!settings.per_page_discussion);
    script
        .assert_failures_surface(ErrorType::Forum, &forum_settings)
        .await;
}
