/*
 * services/render/service/tests/render_deadline.rs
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

use super::parse_eligibility::oversized_multi_include_expansion_source;
use super::*;

#[test]
fn oversized_parse_eligible_wikidot_pages_get_extended_render_deadline() {
    let mut config = Config::integration_testing();
    config.preprocess_timeout = Duration::from_millis(500);
    config.render_timeout = Duration::from_millis(2_000);
    let source = oversized_multi_include_expansion_source(768_001);

    assert!(!RenderService::should_use_wikidot_compatibility_fallback(
        &source,
        &fallback_test_page_info("lv05-large", "LV05 Large")
    ));
    assert_eq!(
        RenderService::ftml_compat_render_timeout(&config, &source, 0),
        Duration::from_secs(MIN_DENSE_FTML_COMPAT_RENDER_TIMEOUT_SECS)
    );
}

#[test]
fn dense_parse_eligible_wikidot_pages_get_extended_render_deadline() {
    let mut config = Config::integration_testing();
    config.preprocess_timeout = Duration::from_millis(500);
    config.render_timeout = Duration::from_millis(2_000);
    let mut source = String::new();
    for index in 0..180 {
        source.push_str(&format!("[[include component:expanded-{index} p=value]]\n"));
    }
    for index in 0..760 {
        source.push_str(&format!(
            ".expanded-style-{index} {{ --accent-{index}: #b01; color: #111; }}\n"
        ));
    }
    for index in 0..520 {
        source.push_str(&format!(
            "* [[[expanded-style-resource-{index}|Style Resource {index}]]]\n"
        ));
    }

    assert!(source.len() < MAX_FTML_COMPAT_PARSE_BYTES);
    assert_eq!(
        RenderService::ftml_compat_render_timeout(&config, &source, 0),
        Duration::from_secs(MIN_DENSE_FTML_COMPAT_RENDER_TIMEOUT_SECS)
    );
}

#[test]
fn large_tabbed_wikidot_pages_get_extended_render_deadline() {
    let mut config = Config::integration_testing();
    config.preprocess_timeout = Duration::from_millis(500);
    config.render_timeout = Duration::from_millis(2_000);
    let mut source = String::new();
    source.push_str("[[tabview]]\n");
    for index in 0..24 {
        source.push_str(&format!("[[tab Section {index}]]\n"));
        source.push_str("ordinary author page prose\n".repeat(220).as_str());
        source.push_str("[[/tab]]\n");
    }
    source.push_str("[[/tabview]]\n");
    while source.len() < 140_000 {
        source.push_str("ordinary author page prose\n");
    }

    assert!(source.len() < MAX_FTML_COMPAT_PARSE_BYTES);
    assert!(
        RenderService::wikidot_compat_parse_complexity_score(&source)
            < MAX_FTML_COMPAT_DENSE_PARSE_SCORE
    );
    assert_eq!(
        RenderService::ftml_compat_render_timeout(&config, &source, 0),
        Duration::from_secs(MIN_DENSE_FTML_COMPAT_RENDER_TIMEOUT_SECS)
    );
}
#[test]
fn ordinary_wikidot_pages_keep_configured_render_deadline() {
    let mut config = Config::integration_testing();
    config.preprocess_timeout = Duration::from_millis(500);
    config.render_timeout = Duration::from_millis(2_000);
    let source = "ordinary component prose line\n".repeat(20_000);

    assert_eq!(
        RenderService::ftml_compat_render_timeout(&config, &source, 0),
        Duration::from_millis(2_500)
    );
}
