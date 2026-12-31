<script lang="ts">
  import { resolve } from "$app/paths"
  import { ADMIN_SECTIONS, type AdminSection } from "$lib/admin/admin-sections"
  import { resolvedAdminSection } from "$lib/admin/admin-section-loader"
  import type { PageProps } from "./$types"

  let { data, form }: PageProps = $props()

  const section = $derived(
    (ADMIN_SECTIONS as readonly string[]).includes(String(data.adminSection))
      ? (data.adminSection as AdminSection)
      : "all"
  )
  const Section = $derived(resolvedAdminSection(section))
</script>

<nav class="admin-section-nav" aria-label="Admin sections">
  {#each ADMIN_SECTIONS.filter((candidate) => candidate !== "all") as candidate (candidate)}
    <a
      href={resolve(`-/admin?section=${candidate}`)}
      aria-current={section === candidate ? "page" : undefined}
    >
      {candidate}
    </a>
  {/each}
</nav>

{#if Section}
  <Section {data} {form} />
{:else}
  <p role="status">Loading admin section…</p>
{/if}

<style global lang="scss">
  .site-info {
    padding: 0 0 2em;
  }

  .editor {
    display: flex;
    flex-direction: column;
    gap: 15px;
    align-items: stretch;
    justify-content: stretch;
    width: 100%;
  }

  .action-row {
    display: flex;
    flex-direction: row;
    gap: 10px;
    align-items: stretch;
    justify-content: flex-end;
    width: 100%;
  }

  .admin-section {
    margin-top: 2rem;
  }

  .admin-section-nav {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem 1rem;
    margin: 1rem 0;
  }

  .checkbox-label {
    display: flex;
    gap: 0.5rem;
    align-items: center;
  }

  .navigation-fields {
    display: flex;
    flex-direction: column;
    gap: 15px;
  }

  .navigation-fields.inherited {
    display: none;
  }

  .license-fields {
    display: flex;
    flex-direction: column;
    gap: 15px;
  }

  .license-fields.inherited {
    display: none;
  }

  .rating-fields {
    display: flex;
    flex-direction: column;
    gap: 15px;
  }

  .rating-fields.inherited,
  #page-rating-settings .default-category {
    display: none;
  }

  #sm-license-noind.default-category {
    display: none;
  }
</style>
