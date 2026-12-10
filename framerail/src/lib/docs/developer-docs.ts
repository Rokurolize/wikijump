/**
 * Structured content model for the Wikijump SvelteKit developer
 * documentation portal.
 */

export type DocSectionId =
  "overview" | "api" | "components" | "frontend" | "backend" | "data-forms" | "rosetta"

export interface ApiEndpointDoc {
  method: string
  tag: string
  summary: string
  authRequired: boolean
  paramsExample: string
}

export interface ComponentDoc {
  name: string
  path: string
  summary: string
  props: string[]
}

export const DEVELOPER_DOC_SECTIONS: readonly {
  id: DocSectionId
  title: string
  summary: string
}[] = [
  {
    id: "overview",
    title: "Architecture Overview",
    summary: "How Deepwell (Rust), Framerail (SvelteKit), and FTML fit together."
  },
  {
    id: "api",
    title: "API & OpenAPI",
    summary:
      "DEEPWELL JSON-RPC 2.0 endpoints, OpenAPI 3.1.0 conversion, and schema verification."
  },
  {
    id: "components",
    title: "Svelte UI Components",
    summary:
      "Sheaf/WikitextEditor, SheafSettingsMenu, DataFormEditor, and native UI primitives."
  },
  {
    id: "frontend",
    title: "Frontend & TypeScript",
    summary:
      "TSDoc conformance, RTL test locale (`ar-x-rtl`), logical CSS, and editor state persistence."
  },
  {
    id: "backend",
    title: "Backend & Rust",
    summary:
      "Deepwell service layer, Wikigrep, collaborative editing OT, and Wikidot admin bridge."
  },
  {
    id: "data-forms",
    title: "Data Forms Revitalization",
    summary:
      "Schema inheritance, multi-select, deselectable selects, conditionals, CSS vars, and HTML layouts."
  },
  {
    id: "rosetta",
    title: "MediaWiki Rosetta Guide",
    summary: "Side-by-side MediaWiki wikitext to Wikijump / FTML syntax comparison."
  }
]

export const API_ENDPOINT_DOCS: readonly ApiEndpointDoc[] = [
  {
    method: "openapi_spec",
    tag: "meta",
    summary:
      "Returns the generated OpenAPI 3.1.0 specification covering DEEPWELL RPC endpoints.",
    authRequired: false,
    paramsExample: "{}"
  },
  {
    method: "openapi_verify_request",
    tag: "meta",
    summary:
      "Validates a JSON-RPC request payload against the OpenAPI JSON Schema for a method.",
    authRequired: false,
    paramsExample:
      '{"method":"wikigrep_search","params":{"site_id":1,"pattern":"SCP-173"}}'
  },
  {
    method: "wikigrep_search",
    tag: "search",
    summary:
      "Searches latest page sources across a site using literal or regex patterns with context lines.",
    authRequired: false,
    paramsExample:
      '{"site_id":1,"pattern":"[[include","mode":"literal","context_lines":1}'
  },
  {
    method: "collab_edit_join",
    tag: "collaborative_edit",
    summary:
      "Opens or joins a live operational-transformation collaborative editing session.",
    authRequired: true,
    paramsExample: '{"site_id":1,"slug":"draft-collab","initial_document":"Hello"}'
  },
  {
    method: "collab_edit_submit_op",
    tag: "collaborative_edit",
    summary:
      "Transforms and applies a concurrent text operation to a collaborative editing session.",
    authRequired: true,
    paramsExample:
      '{"session_id":"collab:1:draft-collab","base_revision":0,"operation":{"components":[]}}'
  },
  {
    method: "import_wikidot_admin_bridge",
    tag: "import",
    summary:
      "One-time administrative bridge importing Wikidot _admin settings and ban records.",
    authRequired: true,
    paramsExample:
      '{"site_id":1,"dry_run":true,"settings":{"access_policy":"apply"},"bans":[]}'
  }
]

export const COMPONENT_DOCS: readonly ComponentDoc[] = [
  {
    name: "WikitextEditor",
    path: "framerail/src/lib/component/WikitextEditor.svelte",
    summary:
      "CodeMirror 6-powered Sheaf wikitext editor with live settings compartments, RTL direction tracking, and reopen state restoration.",
    props: ["value", "name", "label", "placeholder", "id", "storageKey"]
  },
  {
    name: "SheafSettingsMenu",
    path: "framerail/src/lib/component/SheafSettingsMenu.svelte",
    summary:
      "Accessible settings disclosure menu controlling gutters, spellcheck, word wrap, dark mode, debug mode, state restore, and RTL preview.",
    props: ["settings", "onChange"]
  },
  {
    name: "WikitextEditorToolbar",
    path: "framerail/src/lib/component/WikitextEditorToolbar.svelte",
    summary:
      "Formatting toolbar with keyboard shortcuts for headings, lists, links, images, tables, code, and math.",
    props: ["noteId", "labels", "onOperate"]
  },
  {
    name: "DataFormEditor",
    path: "framerail/src/routes/(app)/[slug]/[...extra]/DataFormEditor.svelte",
    summary: "Structured editor for Wikidot and revitalized Data Form schemas.",
    props: ["definition", "values", "pagepaths"]
  }
]
