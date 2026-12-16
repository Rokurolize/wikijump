/*
 * endpoints/routes/page.rs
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

use crate::endpoints::all::*;
use crate::error::prelude::*;
use crate::runtime::ServerState;
use jsonrpsee::server::RpcModule;

pub(crate) fn register(module: &mut RpcModule<ServerState>) -> Result<()> {
    // Page
    register_rpc!(module, "page_create", page_create);
    register_rpc!(module, "page_get", page_get);
    register_rpc!(module, "page_redirect_status", page_redirect_status);
    register_rpc!(module, "page_view_permission", page_view_permission);
    register_rpc!(module, "page_lifecycle_identity", page_lifecycle_identity);
    register_rpc!(module, "page_watchers", page_watchers);
    register_rpc!(module, "page_watchers_roster", page_watchers_roster);
    register_rpc!(module, "page_who_rated", page_who_rated);
    register_rpc!(module, "page_meta_tags", page_meta_tags);
    register_rpc!(module, "page_meta_tag_set", page_meta_tag_set);
    register_rpc!(module, "page_meta_tag_delete", page_meta_tag_delete);
    register_rpc!(module, "site_meta_tags", site_meta_tags);
    register_rpc!(module, "site_meta_tag_set", site_meta_tag_set);
    register_rpc!(module, "site_meta_tag_delete", site_meta_tag_delete);
    register_rpc!(module, "site_tag_get", site_tag_get);
    register_rpc!(module, "site_tag_list", site_tag_list);
    register_rpc!(module, "site_tag_list_applicable", site_tag_list_applicable);
    register_rpc!(module, "site_tag_create", site_tag_create);
    register_rpc!(module, "site_tag_update", site_tag_update);
    register_rpc!(module, "site_tag_delete", site_tag_delete);
    register_rpc!(module, "site_tag_relations", site_tag_relations);
    register_rpc!(module, "site_tag_relation_add", site_tag_relation_add);
    register_rpc!(module, "site_tag_relation_remove", site_tag_relation_remove);
    register_rpc!(
        module,
        "site_tag_check_application",
        site_tag_check_application
    );
    register_rpc!(module, "site_tag_rule_list", site_tag_rule_list);
    register_rpc!(module, "site_tag_rule_create", site_tag_rule_create);
    register_rpc!(module, "site_tag_rule_update", site_tag_rule_update);
    register_rpc!(module, "site_tag_rule_delete", site_tag_rule_delete);
    register_rpc!(
        module,
        "site_tag_migration_preview",
        site_tag_migration_preview
    );
    register_rpc!(
        module,
        "site_tag_migration_execute",
        site_tag_migration_execute
    );
    register_rpc!(module, "page_get_direct", page_get_direct);
    register_rpc!(module, "page_get_deleted", page_get_deleted);
    register_rpc!(module, "page_milestones", page_milestones);
    register_rpc!(module, "page_get_license", page_get_license);
    register_rpc!(module, "page_get_score", page_get_score);
    register_rpc!(module, "page_get_files", page_get_files);
    register_rpc!(module, "page_tags_select", page_tags_select);
    register_rpc!(module, "page_select", page_select);
    register_rpc!(module, "page_query_find", page_query_find);
    register_rpc!(module, "page_query_count", page_query_count);
    register_rpc!(module, "wikidot_list_pages_feed", wikidot_list_pages_feed);
    register_rpc!(
        module,
        "wikidot_list_pages_module",
        wikidot_list_pages_module
    );
    register_rpc!(module, "wikidot_search_site", wikidot_search_site);
    register_rpc!(module, "wikigrep_search", wikigrep_search);
    register_rpc!(module, "collab_edit_join", collab_edit_join);
    register_rpc!(module, "collab_edit_submit_op", collab_edit_submit_op);
    register_rpc!(
        module,
        "collab_edit_update_cursor",
        collab_edit_update_cursor
    );
    register_rpc!(module, "collab_edit_leave", collab_edit_leave);
    register_rpc!(module, "collab_edit_snapshot", collab_edit_snapshot);
    register_rpc!(module, "openapi_spec", openapi_spec);
    register_rpc!(module, "openapi_verify_request", openapi_verify_request);
    register_rpc!(module, "autocomplete_query", autocomplete_query);
    register_rpc!(module, "page_component_usage", page_component_usage);
    register_rpc!(module, "ftml_standard_css", ftml_standard_css_endpoint);
    register_rpc!(module, "ftml_parse_warnings", ftml_parse_warnings);
    register_rpc!(module, "ftml_render_whitespace", ftml_render_whitespace);
    register_rpc!(module, "ftml_json_schema", ftml_json_schema_endpoint);
    register_rpc!(module, "ftml_render_markdown", ftml_render_markdown);
    register_rpc!(
        module,
        "ftml_render_html_with_source_map",
        ftml_render_html_with_source_map
    );
    register_rpc!(module, "ftml_reverse_render_html", ftml_reverse_render_html);
    register_rpc!(module, "search_forum_posts", search_forum_posts);
    register_rpc!(module, "site_tag_search", site_tag_search);
    register_rpc!(
        module,
        "wikidot_categories_page_list_module",
        wikidot_categories_page_list_module
    );
    register_rpc!(
        module,
        "wikidot_site_changes_module",
        wikidot_site_changes_module
    );
    register_rpc!(
        module,
        "wikidot_site_changes_feed",
        wikidot_site_changes_feed
    );
    register_rpc!(module, "wikidot_sitemap", wikidot_sitemap);
    register_rpc!(module, "wikidot_forum_module", wikidot_forum_module);
    register_rpc!(module, "wikidot_forum_feed", wikidot_forum_feed);
    register_rpc!(
        module,
        "wikidot_members_list_module",
        wikidot_members_list_module
    );
    register_rpc!(
        module,
        "wikidot_page_discussion_create",
        wikidot_page_discussion_create
    );
    register_rpc!(module, "wikidot_page_preview", wikidot_page_preview);
    register_rpc!(module, "mail_form_submit", mail_form_submit);
    register_rpc!(module, "wikidot_legacy_set_tags", wikidot_legacy_set_tags);
    register_rpc!(module, "page_edit", page_edit);
    register_rpc!(module, "page_create_permission", page_create_permission);
    register_rpc!(module, "page_edit_permission", page_edit_permission);
    register_rpc!(module, "page_move_permission", page_move_permission);
    register_rpc!(module, "page_delete_permission", page_delete_permission);
    register_rpc!(module, "page_deletion_decide", page_deletion_decide);
    register_rpc!(module, "page_delete", page_delete);
    register_rpc!(module, "page_move", page_move);
    register_rpc!(module, "page_rollback", page_rollback);
    register_rpc!(module, "page_undo", page_undo);
    register_rpc!(module, "page_rerender", page_rerender);
    register_rpc!(module, "page_restore", page_restore);
    register_rpc!(module, "page_set_layout", page_set_layout);
    register_rpc!(module, "page_set_license", page_set_license);
    register_rpc!(module, "page_get_bot_access", page_get_bot_access);
    register_rpc!(module, "page_set_bot_access", page_set_bot_access);
    register_rpc!(
        module,
        "page_get_length_extension",
        page_get_length_extension
    );
    register_rpc!(
        module,
        "page_set_length_extension",
        page_set_length_extension
    );
    register_rpc!(module, "page_set_rating_disabled", page_set_rating_disabled);
    register_rpc!(module, "page_set_restrictions", page_set_restrictions);
    register_rpc!(module, "page_set_theme", page_set_theme);

    // Page edit lock
    register_rpc!(module, "page_edit_lock_acquire", page_edit_lock_acquire);
    register_rpc!(
        module,
        "page_edit_lock_force_acquire",
        page_edit_lock_force_acquire
    );
    register_rpc!(module, "page_edit_lock_renew", page_edit_lock_renew);
    register_rpc!(module, "page_edit_lock_release", page_edit_lock_release);

    // Page lock
    register_rpc!(module, "page_lock_create", page_lock_create);
    register_rpc!(module, "page_lock_remove", page_lock_remove);
    register_rpc!(module, "page_lock_get_history", page_lock_get_history);
    register_rpc!(module, "page_lock_whitelist_get", page_lock_whitelist_get);
    register_rpc!(module, "page_lock_whitelist_set", page_lock_whitelist_set);
    register_rpc!(module, "page_lock_release_get", page_lock_release_get);
    register_rpc!(module, "page_lock_release_grant", page_lock_release_grant);
    register_rpc!(module, "page_lock_release_revoke", page_lock_release_revoke);
    register_rpc!(
        module,
        "page_lock_set_allowed_roles",
        page_lock_set_allowed_roles
    );

    // Page hold
    register_rpc!(module, "page_hold_create", page_hold_create);
    register_rpc!(module, "page_hold_lift", page_hold_lift);
    register_rpc!(module, "page_hold_get", page_hold_get);
    register_rpc!(module, "page_hold_get_history", page_hold_get_history);

    // Multi-part pages
    register_rpc!(module, "page_part_list", page_part_list);
    register_rpc!(module, "page_part_get", page_part_get);
    register_rpc!(module, "page_part_create", page_part_create);
    register_rpc!(module, "page_part_update", page_part_update);
    register_rpc!(module, "page_part_delete", page_part_delete);
    register_rpc!(module, "page_part_reorder", page_part_reorder);

    // Mass page & tag operations
    register_rpc!(module, "mass_tag_preview", mass_tag_preview);
    register_rpc!(module, "mass_tag_apply", mass_tag_apply);
    register_rpc!(module, "page_mass_rename_preview", page_mass_rename_preview);
    register_rpc!(module, "page_mass_rename_apply", page_mass_rename_apply);

    // Page attributions
    register_rpc!(
        module,
        "page_attribution_get_page",
        page_attribution_get_page
    );
    register_rpc!(module, "page_attribution_update", page_attribution_update);
    register_rpc!(module, "page_attribution_delete", page_attribution_delete);

    // Page revisions
    register_rpc!(module, "page_revision_create", page_revision_edit);
    register_rpc!(module, "page_revision_edit", page_revision_edit);
    register_rpc!(module, "page_revision_get", page_revision_get);
    register_rpc!(module, "page_revision_get_by_id", page_revision_get_by_id);
    register_rpc!(module, "page_revision_count", page_revision_count);
    register_rpc!(module, "page_revision_diff", page_revision_diff);
    register_rpc!(module, "page_revision_range", page_revision_range);
    register_rpc!(module, "page_revision_undo", page_revision_undo);
    register_rpc!(module, "page_revision_blame", page_revision_blame);

    // Page links
    register_rpc!(module, "page_get_links_from", page_links_from_get);
    register_rpc!(module, "page_get_links_to", page_links_to_get);
    register_rpc!(
        module,
        "page_get_links_to_missing",
        page_links_to_missing_get
    );
    register_rpc!(
        module,
        "page_get_missing_files_from",
        page_missing_files_from_get
    );
    register_rpc!(
        module,
        "page_get_missing_files_to",
        page_missing_files_to_get
    );
    register_rpc!(module, "site_get_missing_files", site_missing_files_get);
    register_rpc!(module, "page_get_urls_from", page_links_external_from);
    register_rpc!(module, "page_get_urls_to", page_links_external_to);
    register_rpc!(module, "page_get_usage_warnings", page_usage_warnings_get);
    register_rpc!(module, "page_links_broken_get", page_links_broken_get);

    // Sandbox export
    register_rpc!(module, "sandbox_export_preview", sandbox_export_preview);
    register_rpc!(module, "sandbox_export_execute", sandbox_export_execute);

    // Page parents
    register_rpc!(module, "parent_set", parent_set);
    register_rpc!(module, "parent_get", parent_get);
    register_rpc!(module, "parent_remove", parent_remove);
    register_rpc!(module, "parent_relationships_get", parent_relationships_get);
    register_rpc!(
        module,
        "parent_get_direct_metadata",
        parent_get_direct_metadata
    );
    register_rpc!(module, "parent_get_all", parent_get_all);
    register_rpc!(module, "parent_update", parent_update);
    register_rpc!(module, "parent_trace", parent_trace);
    register_rpc!(module, "parent_get_graph", parent_graph_get);
    register_rpc!(module, "child_get_all", child_get_all);

    // Page duplicate title check (#2950), lint (#2953), and category redirect policy (#2956)
    register_rpc!(
        module,
        "page_check_duplicate_titles",
        page_check_duplicate_titles
    );
    register_rpc!(module, "page_lint_wikitext", page_lint_wikitext);
    register_rpc!(
        module,
        "category_set_redirect_policy",
        category_set_redirect_policy
    );

    // Translation links (#2925)
    register_rpc!(module, "translation_link", translation_link);
    register_rpc!(module, "translation_unlink", translation_unlink);
    register_rpc!(
        module,
        "translation_list_for_source",
        translation_list_for_source
    );
    register_rpc!(
        module,
        "translation_list_outdated",
        translation_list_outdated
    );
    register_rpc!(module, "translation_mark_synced", translation_mark_synced);

    // Tag declaration files (#2947)
    register_rpc!(module, "tag_declarations_parse", tag_declarations_parse);
    register_rpc!(
        module,
        "tag_declarations_validate",
        tag_declarations_validate
    );
    register_rpc!(
        module,
        "tag_declarations_expand_query",
        tag_declarations_expand_query
    );
    register_rpc!(
        module,
        "tag_declarations_generate_docs",
        tag_declarations_generate_docs
    );

    // Collaborative pages
    register_rpc!(
        module,
        "collaborative_page_configure",
        collaborative_page_configure
    );
    register_rpc!(
        module,
        "collaborative_page_get_config",
        collaborative_page_get_config
    );
    register_rpc!(module, "collaborative_entry_add", collaborative_entry_add);
    register_rpc!(module, "collaborative_entry_edit", collaborative_entry_edit);
    register_rpc!(
        module,
        "collaborative_entry_remove",
        collaborative_entry_remove
    );
    register_rpc!(
        module,
        "collaborative_entry_moderate",
        collaborative_entry_moderate
    );
    register_rpc!(module, "collaborative_entry_list", collaborative_entry_list);

    // Component deprecation notices
    register_rpc!(
        module,
        "component_deprecation_set",
        component_deprecation_set
    );
    register_rpc!(
        module,
        "component_deprecation_clear",
        component_deprecation_clear
    );
    register_rpc!(
        module,
        "component_deprecation_get",
        component_deprecation_get
    );
    register_rpc!(
        module,
        "component_deprecation_list_for_page",
        component_deprecation_list_for_page
    );

    // Denied page-edit vandalism-target metrics
    register_rpc!(
        module,
        "page_edit_denied_metrics_get",
        page_edit_denied_metrics_get
    );
    register_rpc!(
        module,
        "page_edit_denied_attempts_list",
        page_edit_denied_attempts_list
    );

    // Page empty-page policy & visibility policy
    register_rpc!(module, "page_check_empty_policy", page_check_empty_policy);
    register_rpc!(
        module,
        "page_set_visibility_policy",
        page_set_visibility_policy
    );

    // Page pull requests
    register_rpc!(module, "page_pull_request_create", page_pull_request_create);
    register_rpc!(module, "page_pull_request_get", page_pull_request_get);
    register_rpc!(module, "page_pull_request_list", page_pull_request_list);
    register_rpc!(module, "page_pull_request_merge", page_pull_request_merge);
    register_rpc!(module, "page_pull_request_reject", page_pull_request_reject);
    register_rpc!(module, "page_pull_request_close", page_pull_request_close);

    // Page series
    register_rpc!(module, "page_series_create", page_series_create);
    register_rpc!(module, "page_series_get", page_series_get);
    register_rpc!(module, "page_series_list", page_series_list);
    register_rpc!(module, "page_series_append_page", page_series_append_page);
    register_rpc!(module, "page_series_reorder", page_series_reorder);
    register_rpc!(module, "page_series_remove_page", page_series_remove_page);
    register_rpc!(module, "page_series_navigation", page_series_navigation);
    register_rpc!(module, "page_series_delete", page_series_delete);

    Ok(())
}
