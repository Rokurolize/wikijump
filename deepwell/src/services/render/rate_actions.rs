/*
 * services/render/rate_actions.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::legacy_actions::LegacyActionDescriptor;
use crate::hash::k12_hash;
use crate::services::settings::PageRatingType;
use std::borrow::Cow;

mod source;

pub(super) use source::scan_rate_occurrences;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case", tag = "type")]
pub enum RateBrowserAction {
    Rate {
        index: usize,
        fingerprint: String,
        value: i16,
    },
    RateCancel {
        index: usize,
        fingerprint: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RateBrowserActionRegistry {
    site_id: i64,
    page_id: i64,
    revision_id: i64,
    current_value: Option<i16>,
    actions: Vec<RateBrowserAction>,
}

impl RateBrowserActionRegistry {
    pub fn site_id(&self) -> i64 {
        self.site_id
    }

    pub fn page_id(&self) -> i64 {
        self.page_id
    }

    pub fn revision_id(&self) -> i64 {
        self.revision_id
    }

    pub fn current_value(&self) -> Option<i16> {
        self.current_value
    }

    pub fn actions(&self) -> &[RateBrowserAction] {
        &self.actions
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RateActionPolicy {
    pub enabled: bool,
    pub rating_disabled: bool,
    pub locked: bool,
    pub rating_type: PageRatingType,
}

impl RateActionPolicy {
    pub fn authored_registry(self, source: &str) -> Option<RateActionRegistry> {
        if !self.enabled || self.rating_disabled || self.locked {
            return None;
        }
        let registry =
            RateActionRegistry::from_authored_wikidot_source(source, self.rating_type);
        (!registry.is_empty()).then_some(registry)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RateActionRegistry {
    rating_type: PageRatingType,
    module_count: usize,
    actions: Vec<LegacyActionDescriptor>,
}

impl RateActionRegistry {
    pub(in crate::services::render) fn for_rendered_modules(
        module_count: usize,
        rating_type: PageRatingType,
    ) -> Self {
        let mut actions = Vec::with_capacity(
            module_count
                * match rating_type {
                    PageRatingType::Plus => 2,
                    PageRatingType::PlusMinus => 3,
                    PageRatingType::Stars => 5,
                },
        );
        for _ in 0..module_count {
            match rating_type {
                PageRatingType::Plus => {
                    actions.push(LegacyActionDescriptor::Rate(1));
                    actions.push(LegacyActionDescriptor::CancelRate);
                }
                PageRatingType::PlusMinus => {
                    actions.push(LegacyActionDescriptor::Rate(1));
                    actions.push(LegacyActionDescriptor::Rate(-1));
                    actions.push(LegacyActionDescriptor::CancelRate);
                }
                PageRatingType::Stars => {
                    actions.extend((1..=5).map(LegacyActionDescriptor::Rate));
                }
            }
        }
        Self {
            rating_type,
            module_count,
            actions,
        }
    }

    pub fn from_authored_wikidot_source(
        source: &str,
        rating_type: PageRatingType,
    ) -> Self {
        let source_registry =
            Self::from_authored_wikidot_source_with_scan_count(source, rating_type).0;
        if source_registry.is_empty() {
            return source_registry;
        }
        let layout = ftml::layout::Layout::Wikidot;
        let settings = ftml::settings::WikitextSettings::from_mode(
            ftml::settings::WikitextMode::Page,
            layout,
        );
        let mut prepared = source.to_owned();
        ftml::preprocess_for_layout(&mut prepared, layout);
        let tokens = ftml::tokenize(&prepared);
        let page_info = ftml::data::PageInfo {
            page: Cow::Borrowed("rate-page"),
            category: None,
            site: Cow::Borrowed("scp-wiki"),
            title: Cow::Borrowed("Rate Page"),
            alt_title: None,
            score: ftml::data::ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        let (tree, _) = ftml::parse(&tokens, &page_info, &settings).into();
        let registry = Self::from_module_invocations(&tree, layout, rating_type);
        if registry.module_count == source_registry.module_count {
            registry
        } else {
            source_registry
        }
    }

    pub(in crate::services::render) fn from_module_invocations(
        tree: &ftml::tree::SyntaxTree<'_>,
        layout: ftml::layout::Layout,
        rating_type: PageRatingType,
    ) -> Self {
        let module_count = tree
            .module_invocations(layout)
            .iter()
            .filter(|invocation| {
                !invocation.inside_footnote
                    && matches!(invocation.module, ftml::tree::Module::Rate { .. })
            })
            .count();
        Self::for_rendered_modules(module_count, rating_type)
    }

    fn from_authored_wikidot_source_with_scan_count(
        source: &str,
        rating_type: PageRatingType,
    ) -> (Self, usize) {
        let (occurrences, scanned_bytes) = scan_rate_occurrences(source);
        let mut cursor = 0;
        let mut module_count = 0;
        for occurrence in occurrences {
            if occurrence.start < cursor {
                continue;
            }
            cursor = occurrence.end;
            if !occurrence.inline && !occurrence.footnote {
                module_count += 1;
            }
        }
        (
            Self::for_rendered_modules(module_count, rating_type),
            scanned_bytes,
        )
    }

    pub fn resolve(
        &self,
        index: usize,
        fingerprint: &str,
    ) -> Option<&LegacyActionDescriptor> {
        (self.fingerprint(index).as_deref() == Some(fingerprint))
            .then(|| self.actions.get(index))
            .flatten()
    }

    pub fn is_empty(&self) -> bool {
        self.actions.is_empty()
    }

    fn fingerprint(&self, index: usize) -> Option<String> {
        let descriptor = self.actions.get(index)?;
        let mut input = b"wikijump-rate-action\0".to_vec();
        input.extend_from_slice(&index.to_le_bytes());
        match descriptor {
            LegacyActionDescriptor::Rate(value) => {
                input.push(b'r');
                input.extend_from_slice(&value.to_le_bytes());
            }
            LegacyActionDescriptor::CancelRate => input.push(b'c'),
            _ => return None,
        }
        Some(hex::encode(k12_hash(&input)))
    }

    fn browser_actions(&self) -> Vec<RateBrowserAction> {
        self.actions
            .iter()
            .enumerate()
            .map(|(index, descriptor)| {
                let fingerprint = self
                    .fingerprint(index)
                    .expect("Rate descriptors always have fingerprints");
                match descriptor {
                    LegacyActionDescriptor::Rate(value) => RateBrowserAction::Rate {
                        index,
                        fingerprint,
                        value: *value,
                    },
                    LegacyActionDescriptor::CancelRate => {
                        RateBrowserAction::RateCancel { index, fingerprint }
                    }
                    _ => unreachable!("Rate registries contain only Rate descriptors"),
                }
            })
            .collect()
    }

    pub fn browser_registry_for_wikidot_html(
        &self,
        body: &str,
        site_id: i64,
        page_id: i64,
        revision_id: i64,
        current_value: Option<i16>,
    ) -> Option<RateBrowserActionRegistry> {
        if self.module_count == 0 || !self.matches_rendered_html(body) {
            return None;
        }
        Some(RateBrowserActionRegistry {
            site_id,
            page_id,
            revision_id,
            current_value,
            actions: self.browser_actions(),
        })
    }

    fn matches_rendered_html(&self, body: &str) -> bool {
        let point_widgets = body.matches(r#"class="page-rate-widget-box""#).count();
        let star_widgets = body.matches(r#"class="page-rate-widget""#).count();
        let star_starts = body.matches(r#"class="page-rate-widget-start""#).count();
        let up_controls = body.matches(r#"class="rateup btn btn-default""#).count();
        let down_controls = body.matches(r#"class="ratedown btn btn-default""#).count();
        let cancel_controls = body.matches(r#"class="cancel btn btn-default""#).count();
        let up_handlers = body
            .matches(
                r#"onclick="WIKIDOT.modules.PageRateWidgetModule.listeners.rate(event, 1)""#,
            )
            .count();
        let down_handlers = body
            .matches(
                r#"onclick="WIKIDOT.modules.PageRateWidgetModule.listeners.rate(event, -1)""#,
            )
            .count();
        let cancel_handlers = body
            .matches(
                r#"onclick="WIKIDOT.modules.PageRateWidgetModule.listeners.cancelVote(event)""#,
            )
            .count();

        match self.rating_type {
            PageRatingType::Plus => {
                point_widgets == self.module_count
                    && star_widgets == 0
                    && star_starts == 0
                    && up_controls == self.module_count
                    && up_handlers == self.module_count
                    && down_controls == 0
                    && down_handlers == 0
                    && cancel_controls == self.module_count
                    && cancel_handlers == self.module_count
            }
            PageRatingType::PlusMinus => {
                point_widgets == self.module_count
                    && star_widgets == 0
                    && star_starts == 0
                    && up_controls == self.module_count
                    && up_handlers == self.module_count
                    && down_controls == self.module_count
                    && down_handlers == self.module_count
                    && cancel_controls == self.module_count
                    && cancel_handlers == self.module_count
            }
            PageRatingType::Stars => {
                point_widgets == 0
                    && star_widgets == self.module_count
                    && star_starts == self.module_count
                    && up_controls == 0
                    && down_controls == 0
                    && cancel_controls == 0
                    && up_handlers == 0
                    && down_handlers == 0
                    && cancel_handlers == 0
            }
        }
    }
}

#[cfg(test)]
mod tests;
