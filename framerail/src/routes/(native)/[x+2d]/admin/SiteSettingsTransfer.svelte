<script lang="ts">
  import { resolve } from "$app/paths"
  import { SvelteURLSearchParams } from "svelte/reactivity"

  import type { PageProps } from "./$types"

  let { data }: { data: PageProps["data"] } = $props()

  type CategoryKey =
    "general" | "page_categories" | "bans" | "roles" | "forum_structure" | "membership"

  const ALL_CATEGORIES: CategoryKey[] = [
    "general",
    "page_categories",
    "bans",
    "roles",
    "forum_structure",
    "membership"
  ]

  let exportCategories = $state<CategoryKey[]>([...ALL_CATEGORIES])
  let importCategories = $state<CategoryKey[]>([...ALL_CATEGORIES])
  let importFile = $state<File | null>(null)
  let importFileName = $state("")
  let detectedCategories = $state<CategoryKey[]>([])
  let confirmImport = $state(false)
  let importing = $state(false)
  let importError = $state<string | null>(null)
  let importResult = $state<{
    snapshot: string
    applied_categories: string[]
    failed_category: string | null
    failed_field: string | null
    error: string | null
  } | null>(null)

  function label(key: string): string {
    return (data.internationalization as Record<string, string>)[key] ?? key
  }

  function categoryLabel(category: CategoryKey): string {
    if (category === "general") return label("admin-settings-transfer.category-general")
    if (category === "page_categories") {
      return label("admin-settings-transfer.category-page-categories")
    }
    if (category === "bans") return label("admin-settings-transfer.category-bans")
    if (category === "roles") return label("admin-settings-transfer.category-roles")
    if (category === "forum_structure") {
      return label("admin-settings-transfer.category-forum-structure")
    }
    return label("admin-settings-transfer.category-membership")
  }

  function toggleExportCategory(category: CategoryKey, checked: boolean) {
    if (checked) {
      if (!exportCategories.includes(category)) {
        exportCategories = [...exportCategories, category]
      }
    } else {
      exportCategories = exportCategories.filter((value) => value !== category)
    }
  }

  function toggleImportCategory(category: CategoryKey, checked: boolean) {
    if (checked) {
      if (!importCategories.includes(category)) {
        importCategories = [...importCategories, category]
      }
    } else {
      importCategories = importCategories.filter((value) => value !== category)
    }
  }

  function exportHref() {
    const params = new SvelteURLSearchParams()
    for (const category of exportCategories) params.append("category", category)
    const query = params.toString()
    return resolve(
      query ? `-/admin/site-settings-export?${query}` : "-/admin/site-settings-export"
    )
  }

  async function onFileChange(event: Event) {
    const target = event.currentTarget as HTMLInputElement
    const file = target.files?.[0] ?? null
    importFile = file
    importFileName = file?.name ?? ""
    importResult = null
    importError = null
    confirmImport = false
    detectedCategories = []
    if (!file) return
    try {
      const text = await file.text()
      const detected: CategoryKey[] = []
      if (/^\[general\]/mu.test(text)) detected.push("general")
      if (/^\[\[page_categories\]\]/mu.test(text)) detected.push("page_categories")
      if (/^\[\[bans\]\]/mu.test(text)) detected.push("bans")
      if (/^\[\[roles\]\]/mu.test(text)) detected.push("roles")
      if (/^\[{1,2}forum_structure[.\]]/mu.test(text)) detected.push("forum_structure")
      if (
        /^\[membership\]/mu.test(text) ||
        /^\[\[membership\.(members|invitations)\]\]/mu.test(text)
      ) {
        detected.push("membership")
      }
      detectedCategories = detected
      if (detected.length > 0) importCategories = detected
    } catch {
      detectedCategories = []
    }
  }

  function selectedImportCategories(): CategoryKey[] {
    return importCategories.filter((category) => detectedCategories.includes(category))
  }

  async function submitImport() {
    if (!importFile) return
    const categories = selectedImportCategories()
    if (categories.length === 0) {
      importError = label("admin-settings-transfer.error-no-categories")
      return
    }
    importing = true
    importError = null
    importResult = null
    try {
      const formData = new FormData()
      formData.append("document", importFile)
      for (const category of categories) formData.append("category", category)
      const response = await fetch(resolve("-/admin/site-settings-import"), {
        method: "POST",
        body: formData,
        credentials: "same-origin"
      })
      const payload = await response.json().catch(() => null)
      if (!response.ok) {
        importError =
          typeof payload?.error === "string"
            ? payload.error
            : label("admin-settings-transfer.error-import-failed")
        return
      }
      importResult = payload
      if (payload?.error) {
        importError = payload.error
      }
    } catch {
      importError = label("admin-settings-transfer.error-import-failed")
    } finally {
      importing = false
    }
  }

  function downloadSnapshot() {
    if (!importResult?.snapshot) return
    const binary = atob(importResult.snapshot)
    const bytes = new Uint8Array(binary.length)
    for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i)
    const blob = new Blob([bytes], { type: "application/toml; charset=utf-8" })
    const url = URL.createObjectURL(blob)
    const a = document.createElement("a")
    const slug = String(data.site?.slug ?? `site-${data.site?.site_id ?? "unknown"}`)
      .toLowerCase()
      .replace(/[^a-z0-9-]+/gu, "-")
      .replace(/^-+|-+$/gu, "")
    a.href = url
    a.download = `${slug || "site"}-settings-snapshot.toml`
    document.body.appendChild(a)
    a.click()
    a.remove()
    URL.revokeObjectURL(url)
  }
</script>

<section id="site-settings-transfer" class="admin-section">
  <div class="page-header"><h2>{label("admin-settings-transfer.heading")}</h2></div>
  <p>{label("admin-settings-transfer.description")}</p>

  <div class="settings-transfer-block">
    <h3>{label("admin-settings-transfer.export-heading")}</h3>
    <p>{label("admin-settings-transfer.export-description")}</p>
    <div class="settings-transfer-categories">
      {#each ALL_CATEGORIES as category (category)}
        <label class="checkbox-label">
          <input
            type="checkbox"
            checked={exportCategories.includes(category)}
            onchange={(event) =>
              toggleExportCategory(category, event.currentTarget.checked)}
          />
          {categoryLabel(category)}
        </label>
      {/each}
    </div>
    <div class="action-row">
      <a
        class="button"
        href={exportCategories.length > 0 ? exportHref() : undefined}
        aria-disabled={exportCategories.length === 0}
        download
      >
        {label("admin-settings-transfer.export-download")}
      </a>
    </div>
  </div>

  <div class="settings-transfer-block">
    <h3>{label("admin-settings-transfer.import-heading")}</h3>
    <p>{label("admin-settings-transfer.import-description")}</p>

    <div class="editor">
      <label class="text">
        <span>{label("admin-settings-transfer.import-file")}</span>
        <input
          type="file"
          accept=".toml,text/plain,application/toml"
          onchange={onFileChange}
        />
      </label>

      {#if importFileName}
        <p class="settings-transfer-filename">{importFileName}</p>
      {/if}

      {#if detectedCategories.length > 0}
        <div class="settings-transfer-categories">
          <p>{label("admin-settings-transfer.import-categories")}</p>
          {#each ALL_CATEGORIES as category (category)}
            <label class="checkbox-label">
              <input
                type="checkbox"
                checked={importCategories.includes(category)}
                disabled={!detectedCategories.includes(category)}
                onchange={(event) =>
                  toggleImportCategory(category, event.currentTarget.checked)}
              />
              {categoryLabel(category)}
              {#if !detectedCategories.includes(category)}
                <span class="settings-transfer-muted">
                  ({label("admin-settings-transfer.category-not-in-file")})
                </span>
              {/if}
            </label>
          {/each}
        </div>

        <label class="checkbox-label settings-transfer-confirm">
          <input type="checkbox" bind:checked={confirmImport} />
          {label("admin-settings-transfer.import-confirm")}
        </label>

        {#if confirmImport}
          <div class="settings-transfer-warning">
            <p>{label("admin-settings-transfer.import-confirm-detail")}</p>
            <ul>
              {#each selectedImportCategories() as category (category)}
                <li>{categoryLabel(category)}</li>
              {/each}
            </ul>
          </div>
        {/if}

        <div class="action-row">
          <button
            type="button"
            onclick={submitImport}
            disabled={importing ||
              !confirmImport ||
              selectedImportCategories().length === 0}
          >
            {importing
              ? label("admin-settings-transfer.importing")
              : label("admin-settings-transfer.import-submit")}
          </button>
        </div>
      {/if}

      {#if importError}
        <p class="settings-transfer-error" role="alert">{importError}</p>
      {/if}

      {#if importResult}
        <div class="settings-transfer-result">
          {#if importResult.error}
            <p class="settings-transfer-error" role="alert">
              {label("admin-settings-transfer.import-failed")}
              {#if importResult.failed_category}
                ({importResult.failed_category}{importResult.failed_field
                  ? `: ${importResult.failed_field}`
                  : ""})
              {/if}
            </p>
          {:else}
            <p class="settings-transfer-success">
              {label("admin-settings-transfer.import-success")}
            </p>
          {/if}
          <div class="action-row">
            <button type="button" onclick={downloadSnapshot}>
              {label("admin-settings-transfer.download-snapshot")}
            </button>
          </div>
        </div>
      {/if}
    </div>
  </div>
</section>

<style lang="scss">
  .settings-transfer-block {
    padding-top: 1rem;
    margin-top: 1rem;
    border-top: 1px solid var(--col-border, #ccc);
  }

  .settings-transfer-categories {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    margin: 0.75rem 0;
  }

  .settings-transfer-muted {
    opacity: 0.75;
  }

  .settings-transfer-warning {
    padding: 0.75rem 1rem;
    border: 1px solid var(--col-border, #ccc);
  }

  .settings-transfer-error {
    color: var(--col-danger, #b00020);
  }

  .settings-transfer-success {
    color: var(--col-success, #1a7f37);
  }

  .settings-transfer-filename,
  .settings-transfer-result {
    margin-top: 0.75rem;
  }
</style>
