/*
 * services/blueprint/service.rs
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

use super::structs::{BlueprintPageType, GetBlueprintPageOutput};
use super::template::{
    TemplatePlaceholder, TemplateReplacement, compose_legacy_template_with_resolver,
    compose_template_with_snapshot, exact_template_slug, template_content_sections,
    template_default_content, template_requires_page_snapshot,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::site::Model as SiteModel;
use crate::services::ServiceContext;
use crate::services::data_form::{
    parse_wikidot_data_form_definition,
    resolve_wikidot_data_form_pagepath_display_values,
    resolve_wikidot_data_form_placeholder, wikidot_data_form_custom_layout_source,
};
use crate::services::page_query::parse_static_wikidot_data_form_values;
use crate::services::render::PageContextSnapshot;
use crate::services::{
    CategoryService, DataFormDefinition, PageRevisionService, PageService, RenderService,
    TextService,
};
use crate::types::Reference;
use crate::utils::{split_category, strip_fluent_control_chars};
use fluent::{FluentArgs, FluentValue};
use ftml::prelude::{Layout, PageInfo, WikitextMode, WikitextSettings};
use ref_map::OptionRefMap;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;
use unic_langid::LanguageIdentifier;

#[derive(Debug)]
pub struct BlueprintPageService;

impl BlueprintPageService {
    pub(crate) fn template_default_content(template: &str) -> Option<&str> {
        template_default_content(template)
    }

    pub(crate) fn template_content_sections(content: &str) -> Vec<&str> {
        template_content_sections(content)
    }

    pub async fn get(
        ctx: &ServiceContext<'_>,
        site: &SiteModel,
        blueprint_type: BlueprintPageType,
        locales: &[LanguageIdentifier],
        layout: Layout,
        page_info: PageInfo<'_>,
        viewer_user_id: Option<i64>,
    ) -> Result<GetBlueprintPageOutput> {
        info!(
            "Getting blueprint page {:?} for site ID {}",
            blueprint_type, site.site_id,
        );

        let make_error = || {
            Error::new(
                format!(
                    "failed to get blueprint page type {:?} with layout {}, info {:?}",
                    blueprint_type,
                    layout.description(),
                    page_info,
                ),
                ErrorType::BlueprintPage,
            )
        };

        let config = ctx.config();
        let (slugs, translate_key) = match blueprint_type {
            BlueprintPageType::Template => {
                let slug = exact_template_slug(
                    page_info.category.as_deref(),
                    page_info.page.as_ref(),
                    &config.blueprint_page_template,
                )
                .ok_or_else(make_error)?;

                (vec![slug], "")
            }
            BlueprintPageType::Missing => {
                let slugs = Self::slugs_with_category(
                    &config.blueprint_page_missing,
                    page_info.category.ref_map(|s| s.as_ref()),
                );

                (slugs, "wiki-page-missing")
            }
            BlueprintPageType::Private => (
                vec![cow!(config.blueprint_page_private)],
                "wiki-page-private",
            ),
            BlueprintPageType::Banned => {
                (vec![cow!(config.blueprint_page_banned)], "wiki-page-banned")
            }
            BlueprintPageType::Unauthorized => (vec![], "admin-unauthorized"),
        };

        let (wikitext, from_site_page) = Self::get_wikitext(
            ctx,
            &slugs,
            translate_key,
            site.site_id,
            locales,
            &page_info,
        )
        .await
        .or_raise(make_error)?;

        let settings = WikitextSettings::from_mode(WikitextMode::Page, layout);
        let render_output = if matches!(blueprint_type, BlueprintPageType::Missing) {
            let category_id = match page_info.category.as_deref() {
                Some(category_slug) => CategoryService::get_optional(
                    ctx,
                    site.site_id,
                    Reference::Slug(Cow::Borrowed(category_slug)),
                )
                .await
                .or_raise(make_error)?
                .map(|category| category.category_id),
                None => None,
            };
            RenderService::render_missing_blueprint(
                ctx,
                wikitext.clone(),
                &page_info,
                &settings,
                viewer_user_id,
                site.site_id,
                category_id,
            )
            .await
            .or_raise(make_error)?
        } else {
            RenderService::render(ctx, wikitext.clone(), &page_info, &settings)
                .await
                .or_raise(make_error)?
        };

        Ok(GetBlueprintPageOutput {
            wikitext,
            from_site_page,
            render_output,
        })
    }

    pub(crate) async fn apply_page_template(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
        page_info: &PageInfo<'_>,
        category: Option<&str>,
        page: &str,
        wikitext: String,
    ) -> Result<String> {
        let template = Self::get_page_template(ctx, site_id, category, page).await?;
        Self::apply_loaded_page_template(
            ctx, site_id, page_id, page_info, template, wikitext, None, false,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn apply_loaded_page_template(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
        page_info: &PageInfo<'_>,
        template: Option<Arc<str>>,
        wikitext: String,
        revision_author: Option<i64>,
        new_revision: bool,
    ) -> Result<String> {
        let Some(template) = template else {
            return Ok(wikitext);
        };

        let definition = parse_wikidot_data_form_definition(&template)
            .filter(|definition| !definition.default_layout);
        let layout = definition
            .as_ref()
            .and_then(|_| wikidot_data_form_custom_layout_source(&template));
        if let (Some(definition), Some(layout)) = (definition, layout) {
            let snapshot = if template_requires_page_snapshot(layout) {
                crate::services::render::load_page_template_snapshot(
                    ctx,
                    site_id,
                    page_id,
                    page_info,
                    &wikitext,
                    ctx.request().user_id,
                    revision_author,
                    new_revision,
                )
                .await?
            } else {
                PageContextSnapshot::from_page_info(page_info)
            };
            let values = parse_static_wikidot_data_form_values(&wikitext);
            let display_definition = data_form_display_definition(&definition);
            let display_values = resolve_wikidot_data_form_pagepath_display_values(
                ctx,
                site_id,
                &display_definition,
                &values,
                ctx.request().user_id,
            )
            .await?;
            return Ok(compose_legacy_template_with_resolver(
                layout,
                |placeholder, output| {
                    let TemplatePlaceholder {
                        chain,
                        var_name,
                        argument,
                        format,
                    } = placeholder;
                    if chain.is_some() {
                        return None;
                    }
                    if var_name.eq_ignore_ascii_case("content") {
                        return Some(TemplateReplacement::plain(String::new()));
                    }
                    if let Some(field_name) = argument
                        && let Some((text, strip_preceding_star)) =
                            resolve_wikidot_data_form_placeholder(
                                &var_name.to_ascii_lowercase(),
                                field_name,
                                &display_definition,
                                &values,
                                &display_values,
                                output.ends_with('*'),
                            )
                    {
                        return Some(TemplateReplacement {
                            text,
                            strip_preceding_star,
                        });
                    }
                    snapshot
                        .resolve_variable_with(var_name, argument, format)
                        .map(TemplateReplacement::plain)
                },
            ));
        }

        let snapshot = crate::services::render::load_page_template_snapshot(
            ctx,
            site_id,
            page_id,
            page_info,
            &wikitext,
            ctx.request().user_id,
            revision_author,
            new_revision,
        )
        .await?;
        Ok(compose_template_with_snapshot(
            "_template",
            &template,
            &wikitext,
            &BTreeMap::new(),
            Some(&snapshot),
        ))
    }

    pub(crate) async fn get_page_template(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        category: Option<&str>,
        page: &str,
    ) -> Result<Option<Arc<str>>> {
        let template_page = &ctx.config().blueprint_page_template;
        let Some(template_slug) = exact_template_slug(category, page, template_page)
        else {
            return Ok(None);
        };

        let key = (site_id, template_slug.as_ref().to_owned());
        if let Some(cache) = ctx.render_ahead_cache()
            && let Some(value) = cache
                .templates
                .lock()
                .ok()
                .and_then(|map| map.get(&key).cloned())
        {
            return Ok(value);
        }
        let value: Option<Arc<str>> =
            Self::get_page_wikitext_optional(ctx, site_id, template_slug.as_ref())
                .await
                .or_raise(|| {
                    Error::new(
                        format!(
                            "failed to get page template '{}' on site ID {}",
                            template_slug, site_id,
                        ),
                        ErrorType::BlueprintPage,
                    )
                })?
                .map(Arc::from);
        if let Some(cache) = ctx.render_ahead_cache()
            && let Ok(mut map) = cache.templates.lock()
        {
            map.insert(key, value.clone());
        }
        Ok(value)
    }

    fn slugs_with_category<'a>(
        base_slug: &'a str,
        page_category: Option<&'a str>,
    ) -> Vec<Cow<'a, str>> {
        match split_category(base_slug) {
            (Some(_), slug) => vec![cow!(slug)],

            (None, slug) => {
                let mut slugs = Vec::with_capacity(2);
                slugs.push(cow!(slug));

                if let Some(ref category) = page_category {
                    slugs.insert(0, Cow::Owned(format!("{category}:{slug}")));
                }

                slugs
            }
        }
    }

    async fn get_wikitext(
        ctx: &ServiceContext<'_>,
        slugs: &[Cow<'_, str>],
        translate_key: &str,
        site_id: i64,
        locales: &[LanguageIdentifier],
        page_info: &PageInfo<'_>,
    ) -> Result<(String, bool)> {
        debug!(
            "Getting wikitext for blueprint page ({} slugs)",
            slugs.len(),
        );

        let make_error = || {
            Error::new(
                format!(
                    "failed to get blueprint wikitext for translation key '{}' for site ID {}",
                    translate_key, site_id,
                ),
                ErrorType::BlueprintPage,
            )
        };

        for slug in slugs {
            if let Some(text) =
                Self::get_page_wikitext_optional(ctx, site_id, slug.as_ref())
                    .await
                    .or_raise(make_error)?
            {
                return Ok((text, true));
            }
        }

        if translate_key.is_empty() {
            return Err(make_error().into());
        }

        let page = &page_info.page;
        let (category, full_slug) = match &page_info.category {
            Some(category) => (str!(category), format!("{category}:{page}")),
            None => (str!("_default"), str!(page)),
        };

        let mut args = FluentArgs::new();
        args.set("slug", FluentValue::String(Cow::Owned(full_slug)));
        args.set("page", fluent_str!(page));
        args.set("category", fluent_str!(category));
        args.set("domain", fluent_str!(ctx.config().main_domain_no_dot));

        let mut wikitext = ctx
            .localization()
            .translate(locales, translate_key, &args)?
            .into_owned();

        strip_fluent_control_chars(&mut wikitext);

        Ok((wikitext, false))
    }

    async fn get_page_wikitext_optional(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        slug: &str,
    ) -> Result<Option<String>> {
        let Some(page) =
            PageService::get_optional(ctx, site_id, Reference::Slug(cow!(slug))).await?
        else {
            return Ok(None);
        };

        let revision =
            PageRevisionService::get_latest(ctx, site_id, page.page_id).await?;
        let text = TextService::get(ctx, &revision.wikitext_hash).await?;
        Ok(Some(text))
    }
}

fn data_form_display_definition(definition: &DataFormDefinition) -> DataFormDefinition {
    let mut display = definition.clone();
    for field in &mut display.fields {
        if field.field_type.as_deref() == Some("hidden") {
            field.field_type = Some("text".to_owned());
        }
    }
    display
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::text;
    use crate::services::context::RenderAheadCache;
    use crate::services::context::test_state::{
        sample_category, sample_page, sample_revision, sample_site, state_with_database,
    };
    use crate::services::data_form::substitute_wikidot_data_form_layout_variables_with_display;
    use ftml::data::ScoreValue;
    use sea_orm::{
        DatabaseTransaction, DbBackend, DbErr, MockDatabase, TransactionTrait, Value,
    };

    #[tokio::test]
    async fn pages_in_one_batch_share_their_category_template() {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_errors([DbErr::Custom("offline".to_owned())])
            .append_query_results([[sample_page()]])
            .append_query_results([[sample_revision()]])
            .append_query_results([[text::Model {
                hash: sample_revision().wikitext_hash,
                contents: "%%content%%".to_owned(),
            }]])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction)
            .with_render_ahead_cache(Arc::new(RenderAheadCache::default()));
        let failed =
            BlueprintPageService::get_page_template(&ctx, 1, Some("news"), "one").await;
        assert!(failed.is_err());
        let mut templates = Vec::new();
        for page in ["one", "two"] {
            let template =
                BlueprintPageService::get_page_template(&ctx, 1, Some("news"), page)
                    .await
                    .unwrap();
            templates.push(template.unwrap());
        }
        assert_eq!(&*templates[0], "%%content%%");
        assert!(Arc::ptr_eq(&templates[0], &templates[1]));
    }

    #[tokio::test]
    async fn a_page_without_a_template_keeps_its_source() {
        let database = MockDatabase::new(DbBackend::Postgres).into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let page_info = PageInfo {
            page: cow!("one"),
            category: None,
            site: cow!("scp-wiki"),
            title: cow!("One"),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: Vec::new(),
            language: cow!("en"),
        };
        let source = BlueprintPageService::apply_loaded_page_template(
            &ctx,
            1,
            10,
            &page_info,
            None,
            "source".to_owned(),
            None,
            false,
        )
        .await
        .unwrap();
        assert_eq!(source, "source");
    }

    async fn empty_context() -> (crate::runtime::ServerState, DatabaseTransaction) {
        let database = MockDatabase::new(DbBackend::Postgres).into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        (state, transaction)
    }

    async fn snapshot_context() -> (crate::runtime::ServerState, DatabaseTransaction) {
        fn empty<T>() -> Vec<T> {
            Vec::new()
        }
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[sample_page()]])
            .append_query_results([[sample_category("anomalous-jp")]])
            .append_query_results([[sample_revision()]])
            .append_query_results([[sample_revision()]])
            .append_query_results([[BTreeMap::from([(
                "revision_count".to_owned(),
                Value::BigInt(Some(1)),
            )])]])
            .append_query_results([empty::<BTreeMap<String, Value>>()])
            .append_query_results([empty::<BTreeMap<String, Value>>()])
            .append_query_results([empty::<BTreeMap<String, Value>>()])
            .append_query_results([empty::<BTreeMap<String, Value>>()])
            .append_query_results([empty::<BTreeMap<String, Value>>()])
            .append_query_results([empty::<BTreeMap<String, Value>>()])
            .append_query_results([[sample_site()]])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        (state, transaction)
    }

    #[tokio::test]
    async fn custom_data_form_layout_composes_snapshot_and_form_variables() {
        let template = r#"[[module Rate]]
[[module css]]
.form-table > tbody > tr:nth-child(even) {
    background: #fff0f0;
}
[[/module]]
**削除の説明:** このページを削除するにはページ下部までスクロールし、「オプション (Options)」をクリックして折り畳みを展開した後に「削除 (Delete)」をクリックして下さい。
[[module ThemePreviewer noUi="true"]]
%%form_raw{redirect-b}%%/name/%%name%%%%form_raw{redirect-e}%%
%%form_raw{content}%% | %%form_data{tf2}%% | %%form_data{author}%%
====
[[div style="display:none"]]
[[form]]
fields:
  content:
    type: wiki
    height: 10
    join: true
  tf2:
    label: "移転用"
    type: select
    values:
      false: 使用しない
      true: 使用する
    default: false
  author:
    type: text
    join: true
  redirect-b:
    type: hidden
    value: '[[module Redirect destination="https://scp-jp.wikidot.com/log-of-anomalous-items-jp'
  redirect-e:
    type: hidden
    value: '"]]'
[[/form]]
[[/div]]
[[include :scp-jp:_template]]
"#;
        let wikitext = concat!(
            "content: \"**Ball**\"\n",
            "tf2: 'true'\n",
            "author: mizuno\n",
            "redirect-b: '[[module Redirect destination=\"https://scp-jp.wikidot.com/log-of-anomalous-items-jp'\n",
            "redirect-e: '\"]]'\n",
        );
        let definition = parse_wikidot_data_form_definition(template).unwrap();
        assert!(!definition.default_layout);
        assert!(!definition.supports_observed_create_edit());
        assert!(wikidot_data_form_custom_layout_source(template).is_some());

        let (state, transaction) = empty_context().await;
        let ctx = ServiceContext::new(&state, &transaction);
        let page_info = PageInfo {
            page: cow!("00018"),
            category: Some(cow!("anomalous-jp")),
            site: cow!("scp-jp"),
            title: cow!("00018"),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: Vec::new(),
            language: cow!("en"),
        };
        let source = BlueprintPageService::apply_loaded_page_template(
            &ctx,
            1,
            10,
            &page_info,
            Some(Arc::from(template)),
            wikitext.to_owned(),
            None,
            false,
        )
        .await
        .unwrap();

        assert_eq!(
            source,
            r#"[[module Rate]]
[[module css]]
.form-table > tbody > tr:nth-child(even) {
    background: #fff0f0;
}
[[/module]]
**削除の説明:** このページを削除するにはページ下部までスクロールし、「オプション (Options)」をクリックして折り畳みを展開した後に「削除 (Delete)」をクリックして下さい。
[[module ThemePreviewer noUi="true"]]
[[module Redirect destination="https://scp-jp.wikidot.com/log-of-anomalous-items-jp/name/00018"]]
**Ball** | 使用する | mizuno
"#,
        );
        assert!(source.contains("/log-of-anomalous-items-jp/name/00018"));
        assert!(!source.contains("%%name%%"));
        assert!(!source.contains("%%form_raw{"));
        assert!(!source.contains("%%form_data{"));
        assert!(!source.contains("===="));
        assert!(!source.contains("[[form]]"));
        assert!(!source.contains("[[include :scp-jp:_template]]"));
    }

    #[tokio::test]
    async fn custom_data_form_layout_does_not_rescan_page_content_or_form_values() {
        let template = concat!(
            "%%content%%|%%form_raw{x}%%|%%form_data{author}%%|%%name%%\n",
            "====\n",
            "[[form]]\n",
            "fields:\n",
            "  x:\n",
            "    type: text\n",
            "  author:\n",
            "    type: text\n",
            "  secret:\n",
            "    type: password\n",
            "[[/form]]\n",
        );
        let wikitext = concat!(
            "x: 'safe'\n",
            "author: '%%name%%/%%title%%'\n",
            "secret: 'raw-secret-scalar'\n",
            "%%form_raw{x}%%\n",
        );
        let (state, transaction) = empty_context().await;
        let ctx = ServiceContext::new(&state, &transaction);
        let page_info = PageInfo {
            page: cow!("00018"),
            category: Some(cow!("anomalous-jp")),
            site: cow!("scp-jp"),
            title: cow!("00018"),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: Vec::new(),
            language: cow!("en"),
        };
        let source = BlueprintPageService::apply_loaded_page_template(
            &ctx,
            1,
            10,
            &page_info,
            Some(Arc::from(template)),
            wikitext.to_owned(),
            None,
            false,
        )
        .await
        .unwrap();
        assert_eq!(source, "|safe|%%name%%/%%title%%|00018\n");
        assert!(!source.contains("raw-secret-scalar"));
        assert!(!source.contains("%%content%%"));
    }

    #[tokio::test]
    async fn snapshot_replacement_text_is_not_scanned_for_data_form_variables() {
        let template = concat!(
            "%%name%%|%%content%%|%%title%%|%%alt_title%%|%%summary%%|%%first_paragraph%%\n",
            "====\n",
            "[[form]]\n",
            "fields:\n",
            "  x:\n",
            "    type: text\n",
            "[[/form]]\n",
        );
        let wikitext = concat!(
            "x: 'FIELD-VALUE'\n",
            "%%form_raw{x}%% and %%form_data{x}%%\n",
        );
        let (state, transaction) = snapshot_context().await;
        let ctx = ServiceContext::new(&state, &transaction);
        let page_info = PageInfo {
            page: cow!("00018"),
            category: Some(cow!("anomalous-jp")),
            site: cow!("scp-jp"),
            title: cow!("T %%form_raw{x}%%"),
            alt_title: Some(cow!("A %%form_data{x}%%")),
            score: ScoreValue::Integer(0),
            tags: Vec::new(),
            language: cow!("en"),
        };
        let source = BlueprintPageService::apply_loaded_page_template(
            &ctx,
            1,
            10,
            &page_info,
            Some(Arc::from(template)),
            wikitext.to_owned(),
            None,
            false,
        )
        .await
        .unwrap();
        assert_eq!(
            source,
            concat!(
                "00018||T %%form_raw{x}%%|A %%form_data{x}%%|",
                "x: 'FIELD-VALUE'\n%%form_raw{x}%% and %%form_data{x}%%|",
                "x: 'FIELD-VALUE'\n%%form_raw{x}%% and %%form_data{x}%%\n",
            ),
        );
        assert_eq!(source.matches("%%form_raw{x}%%").count(), 3);
        assert_eq!(source.matches("%%form_data{x}%%").count(), 3);
        assert_eq!(source.matches("FIELD-VALUE").count(), 2);
        assert!(!source.contains("%%name%%"));
        assert!(!source.contains("%%content%%"));
    }

    #[tokio::test]
    async fn custom_data_form_layout_resolves_form_metadata_and_unknown_tokens() {
        let template = concat!(
            "%%parent::name%%|%%form_label{title_text}%%|%%form_hint{title_text}%%|",
            "%%form_unknown{title_text}%%|%%form_data{choice}%%|*%%form_data{ftp}%%\n",
            "====\n",
            "[[form]]\n",
            "fields:\n",
            "  title_text:\n",
            "    type: text\n",
            "    label: Title Label\n",
            "    hint: Title Hint\n",
            "  choice:\n",
            "    type: select\n",
            "    values:\n",
            "      a: Alpha\n",
            "  ftp:\n",
            "    type: url\n",
            "[[/form]]\n",
        );
        let wikitext = concat!(
            "title_text: 'ignored'\n",
            "choice: 'unknown-value'\n",
            "ftp: 'ftp://example.com/file'\n",
        );
        let (state, transaction) = snapshot_context().await;
        let ctx = ServiceContext::new(&state, &transaction);
        let page_info = PageInfo {
            page: cow!("00018"),
            category: Some(cow!("anomalous-jp")),
            site: cow!("scp-jp"),
            title: cow!("00018"),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: Vec::new(),
            language: cow!("en"),
        };
        let source = BlueprintPageService::apply_loaded_page_template(
            &ctx,
            1,
            10,
            &page_info,
            Some(Arc::from(template)),
            wikitext.to_owned(),
            None,
            false,
        )
        .await
        .unwrap();
        assert_eq!(
            source,
            concat!(
                "%%parent::name%%|Title Label|Title Hint|",
                "%%form_unknown{title_text}%%|unknown-value|",
                "[*ftp://example.com/file ftp://example.com/file]\n",
            ),
        );
    }

    #[tokio::test]
    async fn custom_data_form_layout_loads_snapshot_only_for_db_backed_variables() {
        let template = concat!(
            "%%created_at%%|%%form_raw{x}%%|%%name%%\n",
            "====\n",
            "[[form]]\n",
            "fields:\n",
            "  x:\n",
            "    type: text\n",
            "[[/form]]\n",
        );
        assert!(template_requires_page_snapshot(
            wikidot_data_form_custom_layout_source(template).unwrap()
        ));
        let (state, transaction) = snapshot_context().await;
        let ctx = ServiceContext::new(&state, &transaction);
        let page_info = PageInfo {
            page: cow!("00018"),
            category: Some(cow!("anomalous-jp")),
            site: cow!("scp-jp"),
            title: cow!("00018"),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: Vec::new(),
            language: cow!("en"),
        };
        let source = BlueprintPageService::apply_loaded_page_template(
            &ctx,
            1,
            10,
            &page_info,
            Some(Arc::from(template)),
            "x: 'safe'\n".to_owned(),
            None,
            false,
        )
        .await
        .unwrap();
        assert_eq!(
            source,
            "[[date 0 format=\"%e %b %Y, %H:%M|agohover\"]]|safe|00018\n",
        );
        assert!(!source.contains("%%created_at%%"));
    }

    #[tokio::test]
    async fn ordinary_template_composes_content_and_snapshot() {
        let (state, transaction) = snapshot_context().await;
        let ctx = ServiceContext::new(&state, &transaction);
        let page_info = PageInfo {
            page: cow!("00018"),
            category: Some(cow!("anomalous-jp")),
            site: cow!("scp-jp"),
            title: cow!("00018"),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: Vec::new(),
            language: cow!("en"),
        };
        let source = BlueprintPageService::apply_loaded_page_template(
            &ctx,
            1,
            10,
            &page_info,
            Some(Arc::from("%%name%%: %%content%%")),
            "BODY".to_owned(),
            None,
            false,
        )
        .await
        .unwrap();
        assert_eq!(source, "00018: BODY");
    }

    #[test]
    fn data_form_display_definition_normalizes_hidden_fields_only() {
        let definition = parse_wikidot_data_form_definition(concat!(
            "====\n",
            "[[form]]\n",
            "fields:\n",
            "  body:\n",
            "    type: wiki\n",
            "  hidden:\n",
            "    type: hidden\n",
            "    value: A\n",
            "  fixed:\n",
            "    type: static\n",
            "    value: B\n",
            "  secret:\n",
            "    type: password\n",
            "[[/form]]\n",
        ))
        .unwrap();
        let display = data_form_display_definition(&definition);
        assert_eq!(display.fields[0].field_type.as_deref(), Some("wiki"));
        assert_eq!(display.fields[1].field_type.as_deref(), Some("text"));
        assert_eq!(display.fields[2].field_type.as_deref(), Some("static"));
        assert_eq!(display.fields[3].field_type.as_deref(), Some("password"));
    }

    #[test]
    fn static_and_password_layout_variables_are_not_rewritten_or_leaked() {
        let definition = parse_wikidot_data_form_definition(concat!(
            "====\n",
            "[[form]]\n",
            "fields:\n",
            "  fixed:\n",
            "    type: static\n",
            "    value: Fixed value\n",
            "  secret:\n",
            "    type: password\n",
            "[[/form]]\n",
        ))
        .unwrap();
        let display = data_form_display_definition(&definition);
        let values = BTreeMap::from([
            ("fixed".to_owned(), "Fixed value".to_owned()),
            ("secret".to_owned(), "raw-secret-scalar".to_owned()),
        ]);
        let source = substitute_wikidot_data_form_layout_variables_with_display(
            "%%form_raw{fixed}%%|%%form_data{fixed}%%|%%form_raw{secret}%%|%%form_data{secret}%%",
            &display,
            &values,
            &BTreeMap::new(),
        );
        assert_eq!(
            source,
            "%%form_raw{fixed}%%|%%form_data{fixed}%%|%%form_raw{secret}%%|%%form_data{secret}%%",
        );
        assert!(!source.contains("raw-secret-scalar"));
    }
}
