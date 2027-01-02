/*
 * services/render/runtime_modules/rate.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

#![allow(clippy::wildcard_imports)]

use super::*;
use crate::services::render::rate_actions::scan_rate_occurrences;

pub(in crate::services::render) fn render_rate_module(
    body: Option<&str>,
    page_info: &PageInfo<'_>,
    context: &RateModuleContext,
) -> String {
    match context.rating_type {
        PageRatingType::Stars => render_read_only_star_rate_module(
            context.score,
            context.rating_votes,
            body.unwrap_or(""),
        ),
        PageRatingType::Plus | PageRatingType::PlusMinus => {
            render_read_only_rate_module_with_easter_egg(
                context.score,
                &page_info.language,
                context.rating_type,
                context.nice_score_easter_egg,
            )
        }
    }
}

impl RenderService {
    pub fn legacy_rate_action_registry_from_wikidot_source(
        source: &str,
        rating_type: PageRatingType,
    ) -> RateActionRegistry {
        Self::rate_action_registry_from_wikidot_source(source, rating_type)
    }

    pub(crate) fn rate_action_registry_from_wikidot_source(
        source: &str,
        rating_type: PageRatingType,
    ) -> RateActionRegistry {
        RateActionRegistry::from_authored_wikidot_source(source, rating_type)
    }

    pub(in crate::services::render) fn suppress_rate_modules_in_list_pages_content(
        wikitext: String,
        settings: &WikitextSettings,
    ) -> String {
        if !settings.enable_page_syntax || !RATE_MODULE_REGEX.is_match(&wikitext) {
            return wikitext;
        }

        let (occurrences, _) = scan_rate_occurrences(&wikitext);
        let mut output = String::new();
        let mut cursor = 0;
        for occurrence in occurrences {
            if occurrence.start < cursor {
                continue;
            }
            if occurrence.inline {
                output.push_str(&wikitext[cursor..occurrence.end]);
            } else if occurrence.footnote {
                continue;
            } else {
                output.push_str(&wikitext[cursor..occurrence.start]);
            }
            cursor = occurrence.end;
        }
        if cursor == 0 {
            return wikitext;
        }
        output.push_str(&wikitext[cursor..]);
        output
    }
}

#[cfg(test)]
#[path = "rate_tests.rs"]
mod tests;
