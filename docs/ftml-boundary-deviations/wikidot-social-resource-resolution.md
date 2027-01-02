# Wikidot social resource resolution

- **Shim:** `DeepwellRenderHandle::render_social_with_context` in `deepwell/src/services/render/resource_handle.rs`, which allocates a page-wide social ID and calls `render_wikidot_social_module` in `deepwell/src/services/render/list_pages/rendering/selected_content.rs`.
- **Why this lives in Wikijump:** FTML owns the deterministic `[[social ...]]` grammar and emits typed `SocialButtons`, while final rendering still needs caller-owned page-preview versus saved-page URL selection, site display data, and browser `document.title` behavior. Deepwell is the first layer with that context.
- **Why FTML alone is insufficient:** FTML cannot know the caller's final page URL, site display name, or browser title. Slice 3b moved the former post-parse `resolve_wikidot_social_requirements` pass onto the FTML resource handle, and Wikijump still supplies the resolved HTML.
- **Evidence:** FTML `tests/fixtures/wikidot-parity/references-20260819-01.jsonl` and the `social-*` parity fixtures freeze anonymous read-only Wikidot PagePreview observations for default, selected, unknown, mixed, and case-invalid provider slots. Deepwell tests the handle path in `resource_handle.rs`, including `social_buttons_render_live_shape_with_unique_legacy_ids` and `page_body_and_list_page_rows_share_social_dom_id_allocator`.
- **Backlog decision:** accepted caller-runtime compatibility boundary, not parser debt. Provider-token grammar remains FTML-owned; URL/title/site/browser expansion remains Wikijump-owned.
- **Migration condition:** shrink this shim only if FTML gains an explicit caller-provided resource-resolution interface for page URL, site data, browser action context, and unique per-occurrence IDs.
- **Owner:** Wikijump render compatibility.
- **Review trigger:** any FTML Social requirement schema change, Wikidot Social evidence change, or FTML dependency pin update.
