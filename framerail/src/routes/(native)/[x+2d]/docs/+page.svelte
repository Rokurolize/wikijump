<script lang="ts">
  import {
    API_ENDPOINT_DOCS,
    COMPONENT_DOCS,
    DEVELOPER_DOC_SECTIONS,
    type DocSectionId
  } from "$lib/docs/developer-docs"
  import { filterRosettaEntries } from "$lib/docs/mediawiki-rosetta"

  let activeSection = $state<DocSectionId>("overview")
  let rosettaQuery = $state("")
  const filteredRosetta = $derived(filterRosettaEntries(rosettaQuery))
</script>

<svelte:head>
  <title>Wikijump Developer Documentation</title>
</svelte:head>

<div class="dev-docs-shell">
  <header class="dev-docs-header">
    <h1>Wikijump Developer Documentation</h1>
    <p>
      Dogfooded SvelteKit reference for DEEPWELL (Rust), Framerail (SvelteKit/TypeScript),
      FTML, OpenAPI 3.1.0 verification, Data Forms, and the MediaWiki Wikitext Rosetta.
    </p>
  </header>

  <div class="dev-docs-layout">
    <nav class="dev-docs-nav" aria-label="Developer documentation sections">
      <ul>
        {#each DEVELOPER_DOC_SECTIONS as section (section.id)}
          <li>
            <button
              type="button"
              class={{ active: activeSection === section.id }}
              aria-current={activeSection === section.id ? "page" : undefined}
              onclick={() => {
                activeSection = section.id
              }}
            >
              {section.title}
            </button>
          </li>
        {/each}
      </ul>
    </nav>

    <main class="dev-docs-content">
      {#if activeSection === "overview"}
        <section>
          <h2>Architecture Overview</h2>
          <p>
            Wikijump separates wiki parsing, API/database orchestration, and web rendering
            into three cooperating layers: <strong>FTML</strong> (Rust wikitext parser),
            <strong>DEEPWELL</strong> (Rust JSON-RPC 2.0 + SeaORM backend), and
            <strong>Framerail</strong> (SvelteKit 3 / Svelte 5 frontend).
          </p>
          <ul class="dev-docs-cards">
            {#each DEVELOPER_DOC_SECTIONS.slice(1) as card (card.id)}
              <li>
                <h3>{card.title}</h3>
                <p>{card.summary}</p>
              </li>
            {/each}
          </ul>
        </section>
      {:else if activeSection === "api"}
        <section>
          <h2>DEEPWELL API &amp; OpenAPI 3.1.0</h2>
          <p>
            DEEPWELL exposes JSON-RPC 2.0 methods with generated OpenAPI 3.1.0 schemas (<code>
              openapi_spec
            </code>) and JSON Schema request/response verification (<code>
              openapi_verify_request
            </code>).
          </p>
          <table class="dev-docs-table">
            <thead>
              <tr>
                <th>Method</th>
                <th>Tag</th>
                <th>Auth</th>
                <th>Summary</th>
                <th>Example Params</th>
              </tr>
            </thead>
            <tbody>
              {#each API_ENDPOINT_DOCS as endpoint (endpoint.method)}
                <tr>
                  <td><code>{endpoint.method}</code></td>
                  <td>{endpoint.tag}</td>
                  <td>{endpoint.authRequired ? "Required" : "Public"}</td>
                  <td>{endpoint.summary}</td>
                  <td><code>{endpoint.paramsExample}</code></td>
                </tr>
              {/each}
            </tbody>
          </table>
        </section>
      {:else if activeSection === "components"}
        <section>
          <h2>Svelte UI Components</h2>
          <ul class="dev-docs-cards">
            {#each COMPONENT_DOCS as comp (comp.name)}
              <li>
                <h3>{comp.name}</h3>
                <p><code>{comp.path}</code></p>
                <p>{comp.summary}</p>
                <p><strong>Props:</strong> {comp.props.join(", ")}</p>
              </li>
            {/each}
          </ul>
        </section>
      {:else if activeSection === "frontend"}
        <section>
          <h2>Frontend &amp; TypeScript Standards</h2>
          <ul>
            <li>
              <strong>TSDoc Conformance:</strong> Enforced via
              <code>framerail/tsdoc.json</code>,
              <code>scripts/tsdoc-lint.mjs</code>, and the
              <code>tsdoc/syntax</code>
              ESLint rule.
            </li>
            <li>
              <strong>RTL Test Locale:</strong> Use <code>ar-x-rtl</code>
              (<code>locales/test-locales/sheaf/ar-x-rtl.ftl</code>) and CSS logical
              properties (<code>margin-inline-start</code>,
              <code>padding-inline-end</code>,
              <code>border-inline-end</code>).
            </li>
            <li>
              <strong>Sheaf State &amp; Settings:</strong> Editor cursor, scroll position,
              and draft content persist via <code>src/lib/editor/state.ts</code>; user
              toggles persist via <code>src/lib/editor/settings.ts</code>.
            </li>
          </ul>
        </section>
      {:else if activeSection === "backend"}
        <section>
          <h2>Backend &amp; Rust Services</h2>
          <ul>
            <li>
              <strong>Wikigrep:</strong> <code>deepwell/src/services/wikigrep/</code> searches
              latest page revisions with literal/regex matching, ReDoS bounds, and context lines.
            </li>
            <li>
              <strong>Collaborative Editing:</strong>
              <code>deepwell/src/services/collaborative_edit/</code> implements Unicode-safe
              operational transformation (OT) with TP1 convergence and cursor shifting.
            </li>
            <li>
              <strong>Wikidot Admin Bridge:</strong>
              <code>deepwell/src/services/import/admin_bridge.rs</code> and
              <code>deepwell/importer/wikidot_admin_bridge.py</code> perform one-time
              offline imports of Wikidot <code>_admin</code> settings and ban lists.
            </li>
          </ul>
        </section>
      {:else if activeSection === "data-forms"}
        <section>
          <h2>Data Forms Revitalization</h2>
          <p>
            Implemented in <code>deepwell/src/services/data_form/revitalized.rs</code> alongside
            Wikidot parity data forms:
          </p>
          <ul>
            <li>Schema inheritance via <code>extends</code> with cycle detection.</li>
            <li>
              Multi-select (<code>multi_select</code>) and deselectable single-select
              fields.
            </li>
            <li>
              Field visibility conditionals (<code>equals</code>, <code>not_equals</code>,
              <code>contains</code>, <code>is_empty</code>, <code>is_not_empty</code>,
              <code>in</code>).
            </li>
            <li>Sanitized programmatic CSS custom properties (<code>--df-*</code>).</li>
            <li>
              <code>[[include]]</code> variable export and structured semantic HTML output.
            </li>
            <li>
              Non-page storage targets (<code>attachment_metadata</code>,
              <code>standalone_record</code>).
            </li>
          </ul>
        </section>
      {:else if activeSection === "rosetta"}
        <section>
          <h2>MediaWiki Wikitext Rosetta Guide</h2>
          <label class="rosetta-search">
            <span>Filter syntax entries:</span>
            <input
              type="search"
              placeholder="Search headings, templates, math, tables..."
              bind:value={rosettaQuery}
            />
          </label>
          <table class="dev-docs-table">
            <thead>
              <tr>
                <th>Category</th>
                <th>Feature</th>
                <th>MediaWiki</th>
                <th>Wikijump / FTML</th>
                <th>Notes</th>
              </tr>
            </thead>
            <tbody>
              {#each filteredRosetta as row (`${row.category}:${row.feature}`)}
                <tr>
                  <td>{row.category}</td>
                  <td>{row.feature}</td>
                  <td><pre>{row.mediawiki}</pre></td>
                  <td><pre>{row.wikijump}</pre></td>
                  <td>{row.notes}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </section>
      {/if}
    </main>
  </div>
</div>

<style lang="scss">
  .dev-docs-shell {
    max-width: 76rem;
    padding-block: 1.5rem;
    padding-inline: 1rem;
    margin-inline: auto;
  }

  .dev-docs-header {
    padding-block-end: 1rem;
    margin-block-end: 1.5rem;
    border-block-end: 1px solid var(--col-border, rgb(200, 200, 200));
  }

  .dev-docs-layout {
    display: grid;
    grid-template-columns: minmax(12rem, 16rem) 1fr;
    gap: 1.5rem;
  }

  .dev-docs-nav ul {
    padding: 0;
    margin: 0;
    list-style: none;
  }

  .dev-docs-nav button {
    display: block;
    width: 100%;
    padding-block: 0.45rem;
    padding-inline: 0.7rem;
    margin-block-end: 0.25rem;
    text-align: start;
    cursor: pointer;
    background: transparent;
    border: 1px solid transparent;
    border-radius: 3px;
  }

  .dev-docs-nav button.active {
    font-weight: 700;
    background: var(--col-background, rgb(242, 245, 250));
    border-color: var(--col-border, rgb(180, 190, 205));
  }

  .dev-docs-cards {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(16rem, 1fr));
    gap: 1rem;
    padding: 0;
    list-style: none;
  }

  .dev-docs-cards li {
    padding: 0.9rem;
    border: 1px solid var(--col-border, rgb(210, 210, 210));
    border-radius: 4px;
  }

  .dev-docs-table {
    width: 100%;
    font-size: 0.9em;
    border-collapse: collapse;
  }

  .dev-docs-table th,
  .dev-docs-table td {
    padding-block: 0.45rem;
    padding-inline: 0.6rem;
    vertical-align: top;
    text-align: start;
    border: 1px solid var(--col-border, rgb(210, 210, 210));
  }

  .dev-docs-table pre {
    margin: 0;
    white-space: pre-wrap;
  }

  .rosetta-search {
    display: flex;
    gap: 0.5rem;
    align-items: center;
    margin-block-end: 0.9rem;
  }

  .rosetta-search input {
    flex: 1;
    max-width: 24rem;
    padding-block: 0.3rem;
    padding-inline: 0.5rem;
  }

  @media (width <= 768px) {
    .dev-docs-layout {
      grid-template-columns: 1fr;
    }
  }
</style>
