<script lang="ts">
  import { filterDmcaNotices, type DmcaNoticeType } from "$lib/dmca-notices"
  import type { PageProps } from "./$types"

  let { data }: PageProps = $props()

  let noticeType = $state<DmcaNoticeType | "all">("all")
  let query = $state("")

  const filteredNotices = $derived(filterDmcaNotices(data.notices, { noticeType, query }))
</script>

<svelte:head>
  <title>DMCA Transparency Log | {data.site?.name ?? "Wikijump"}</title>
</svelte:head>

<section id="wj-dmca-log" class="dmca-transparency-page">
  <header class="dmca-header">
    <h1>DMCA Transparency Log</h1>
    <p>
      As a transparency measure, redacted copies of valid DMCA takedown notices,
      counter-notices, and retractions processed for this platform are published here with
      personal contact information removed.
    </p>
    {#if data.externalArchiveUrl}
      <p class="dmca-external-archive">
        Full public repository:
        <!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- configured external HTTPS transparency repository -->
        <a href={data.externalArchiveUrl} rel="external noreferrer">
          {data.externalArchiveUrl}
        </a>
      </p>
    {/if}
  </header>

  <div class="dmca-filters">
    <label for="dmca-type-filter">Notice type</label>
    <select id="dmca-type-filter" bind:value={noticeType}>
      <option value="all">All notices</option>
      <option value="takedown">Takedown</option>
      <option value="counter-notice">Counter-notice</option>
      <option value="retraction">Retraction</option>
    </select>

    <label for="dmca-search-input">Search</label>
    <input
      id="dmca-search-input"
      type="search"
      placeholder="Filter by ID, path, or summary"
      bind:value={query}
    />
  </div>

  {#if filteredNotices.length === 0}
    <p class="dmca-empty" role="status">
      {data.notices.length === 0
        ? "No redacted DMCA notices have been published yet."
        : "No published DMCA notices match the current filter."}
    </p>
  {:else}
    <ol class="dmca-notice-list">
      {#each filteredNotices as notice (notice.id)}
        <li class="dmca-notice-card" data-notice-id={notice.id}>
          <div class="dmca-notice-meta">
            <strong>{notice.id}</strong>
            <span class="dmca-badge">{notice.noticeType}</span>
            <span class="dmca-badge">{notice.status}</span>
            <time datetime={notice.receivedDate}>Received {notice.receivedDate}</time>
          </div>
          <p class="dmca-notice-summary">{notice.summary}</p>
          {#if notice.affectedPaths.length > 0}
            <p class="dmca-notice-paths">
              Affected paths:
              {#each notice.affectedPaths as path, index (path)}
                {#if index > 0},
                {/if}<code>{path}</code>
              {/each}
            </p>
          {/if}
          <details class="dmca-redacted-copy">
            <summary>View redacted notice</summary>
            <pre>{notice.redactedText}</pre>
          </details>
          {#if notice.externalUrl}
            <!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- verified external HTTPS notice record -->
            <a href={notice.externalUrl} rel="external noreferrer">
              View archived record
            </a>
          {/if}
        </li>
      {/each}
    </ol>
  {/if}
</section>

<style lang="scss">
  .dmca-transparency-page {
    display: flex;
    flex-direction: column;
    gap: 1.25rem;
  }

  .dmca-header h1 {
    margin-top: 0;
  }

  .dmca-filters {
    display: flex;
    flex-wrap: wrap;
    gap: 0.75rem;
    align-items: center;
  }

  .dmca-notice-list {
    display: flex;
    flex-direction: column;
    gap: 1rem;
    padding-left: 0;
    list-style: none;
  }

  .dmca-notice-card {
    padding: 1rem;
    border: 1px solid var(--wj-border, #ccc);
    border-radius: 0.5rem;
  }

  .dmca-notice-meta {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    align-items: center;
  }

  .dmca-badge {
    padding: 0.1rem 0.45rem;
    font-size: 0.85em;
    border: 1px solid var(--wj-border, #ccc);
    border-radius: 0.25rem;
  }

  .dmca-redacted-copy pre {
    padding: 0.75rem;
    overflow-x: auto;
    white-space: pre-wrap;
    background: var(--wj-mild-text, #f5f5f5);
    border-radius: 0.35rem;
  }
</style>
