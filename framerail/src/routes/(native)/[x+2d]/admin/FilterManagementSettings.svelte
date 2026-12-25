<script lang="ts">
  import { fromAction } from "svelte/attachments"
  import { enhance } from "$app/forms"
  import { refreshAll } from "$app/navigation"
  import { errorPopupState } from "$lib/layout/stores.svelte"
  import type { FilterRule, FilterType } from "$lib/server/deepwell/filter"

  import type { PageProps } from "./$types"

  let { data }: { data: PageProps["data"] } = $props()

  type FilterLabelKey =
    | "admin-filters.heading"
    | "admin-filters.description"
    | "admin-filters.scope"
    | "admin-filters.scope-site"
    | "admin-filters.scope-platform"
    | "admin-filters.create"
    | "admin-filters.regex"
    | "admin-filters.description-label"
    | "admin-filters.types"
    | "admin-filters.case-sensitive"
    | "admin-filters.actions"
    | "admin-filters.update"
    | "admin-filters.delete"
    | "admin-filters.restore"
    | "admin-filters.active"
    | "admin-filters.deleted"
    | "admin-filters.empty"
    | "admin-filters.id"
    | "admin-filters.user"
    | "admin-filters.email"
    | "admin-filters.page"
    | "admin-filters.file"
    | "admin-filters.forum"
    | "admin-filters.message"
    | "admin-filters.match-kind"
    | "admin-filters.match-kind-regex"
    | "admin-filters.match-kind-substring"
    | "admin-filters.severity"
    | "admin-filters.severity-block"
    | "admin-filters.severity-flag"
    | "admin-filters.public-reason"

  function label(key: FilterLabelKey): string {
    return data.internationalization[key] ?? key
  }

  const filterTypes: { value: FilterType; key: FilterLabelKey }[] = [
    { value: "User", key: "admin-filters.user" },
    { value: "Email", key: "admin-filters.email" },
    { value: "Page", key: "admin-filters.page" },
    { value: "File", key: "admin-filters.file" },
    { value: "Forum", key: "admin-filters.forum" },
    { value: "Message", key: "admin-filters.message" }
  ]

  function typesFor(rule: FilterRule): FilterType[] {
    const result: FilterType[] = []
    if (rule.affects_user) result.push("User")
    if (rule.affects_email) result.push("Email")
    if (rule.affects_page) result.push("Page")
    if (rule.affects_file) result.push("File")
    if (rule.affects_forum) result.push("Forum")
    if (rule.affects_message) result.push("Message")
    return result
  }

  function isCaseSensitive(rule: FilterRule): boolean {
    return !rule.regex.startsWith("(?i)")
  }

  function displayRegex(rule: FilterRule): string {
    return isCaseSensitive(rule) ? rule.regex : rule.regex.slice(4)
  }

  function applyResult(result: {
    type: string
    data?: { message?: unknown; data?: unknown }
  }): Promise<void> {
    if (result.type === "failure" && result.data?.message) {
      errorPopupState.current = {
        state: true,
        message: String(result.data.message),
        data: result.data.data
      }
    }
    return refreshAll()
  }

  const siteFilters = $derived(data.siteFilters?.filters ?? [])
  const platformFilters = $derived(data.platformFilters?.filters ?? [])
</script>

{#if data.siteFilters !== null}
  <section id="filter-management" class="admin-section">
    <div class="page-header"><h2>{label("admin-filters.heading")}</h2></div>
    <p>{label("admin-filters.description")}</p>

    <form
      class="form-horizontal editor"
      action="?/filterCreate"
      method="POST"
      {@attach fromAction(enhance, () => () => {
        return async ({ result, update }) => {
          await applyResult(result)
          await update({ reset: result.type === "success" })
        }
      })}
    >
      <h3>{label("admin-filters.create")}</h3>
      <div class="form-group">
        <label for="filter-scope-create">{label("admin-filters.scope")}</label>
        <select id="filter-scope-create" name="scope">
          <option value="site">{label("admin-filters.scope-site")}</option>
          {#if data.isPlatformStaff}
            <option value="platform">{label("admin-filters.scope-platform")}</option>
          {/if}
        </select>
      </div>
      <div class="form-group">
        <label for="filter-regex-create">{label("admin-filters.regex")}</label>
        <input id="filter-regex-create" name="regex" required maxlength="4096" />
      </div>
      <div class="form-group">
        <label for="filter-description-create">
          {label("admin-filters.description-label")}
        </label>
        <input id="filter-description-create" name="description" maxlength="4096" />
      </div>
      <div class="form-group">
        <label for="filter-match-kind-create">{label("admin-filters.match-kind")}</label>
        <select id="filter-match-kind-create" name="matchKind">
          <option value="regex">{label("admin-filters.match-kind-regex")}</option>
          <option value="substring">{label("admin-filters.match-kind-substring")}</option>
        </select>
      </div>
      <div class="form-group">
        <label for="filter-severity-create">{label("admin-filters.severity")}</label>
        <select id="filter-severity-create" name="severity">
          <option value="block">{label("admin-filters.severity-block")}</option>
          <option value="flag">{label("admin-filters.severity-flag")}</option>
        </select>
      </div>
      <div class="form-group">
        <label for="filter-public-reason-create">
          {label("admin-filters.public-reason")}
        </label>
        <input id="filter-public-reason-create" name="publicReason" maxlength="300" />
      </div>
      <fieldset>
        <legend>{label("admin-filters.types")}</legend>
        {#each filterTypes as filterType (filterType.value)}
          <label class="checkbox-label">
            <input type="checkbox" name="filterTypes" value={filterType.value} />
            {label(filterType.key)}
          </label>
        {/each}
      </fieldset>
      <label class="checkbox-label">
        <input type="checkbox" name="caseSensitive" value="true" checked />
        {label("admin-filters.case-sensitive")}
      </label>
      <div class="action-row">
        <button class="btn btn-primary" type="submit">
          {label("admin-filters.create")}
        </button>
      </div>
    </form>

    {#snippet filterTable(rules: FilterRule[], heading: string)}
      <h3>{heading}</h3>
      {#if rules.length === 0}
        <p>{label("admin-filters.empty")}</p>
      {:else}
        <table class="filter-table">
          <thead>
            <tr>
              <th>{label("admin-filters.id")}</th>
              <th>{label("admin-filters.regex")}</th>
              <th>{label("admin-filters.match-kind")}</th>
              <th>{label("admin-filters.severity")}</th>
              <th>{label("admin-filters.types")}</th>
              <th>{label("admin-filters.description-label")}</th>
              <th>{label("admin-filters.actions")}</th>
            </tr>
          </thead>
          <tbody>
            {#each rules as rule (rule.filter_id)}
              <tr data-filter-id={rule.filter_id}>
                <td>{rule.filter_id}</td>
                <td>
                  <code>{rule.regex}</code>
                  <div>
                    {rule.deleted_at === null
                      ? label("admin-filters.active")
                      : label("admin-filters.deleted")}
                  </div>
                </td>
                <td>
                  {label(
                    rule.match_kind === "substring"
                      ? "admin-filters.match-kind-substring"
                      : "admin-filters.match-kind-regex"
                  )}
                </td>
                <td>
                  {label(
                    rule.severity === "flag"
                      ? "admin-filters.severity-flag"
                      : "admin-filters.severity-block"
                  )}
                </td>
                <td>
                  {typesFor(rule)
                    .map((type) =>
                      label(`admin-filters.${type.toLowerCase()}` as FilterLabelKey)
                    )
                    .join(", ")}
                </td>
                <td>{rule.description ?? ""}</td>
                <td>
                  <details>
                    <summary>{label("admin-filters.update")}</summary>
                    <form
                      class="editor"
                      action="?/filterUpdate"
                      method="POST"
                      {@attach fromAction(enhance, () => () => {
                        return async ({ result, update }) => {
                          await applyResult(result)
                          await update({ reset: false })
                        }
                      })}
                    >
                      <input type="hidden" name="filterId" value={rule.filter_id} />
                      <label>
                        {label("admin-filters.regex")}
                        <input
                          name="regex"
                          required
                          maxlength="4096"
                          value={displayRegex(rule)}
                        />
                      </label>
                      <label>
                        {label("admin-filters.description-label")}
                        <input
                          name="description"
                          maxlength="4096"
                          value={rule.description ?? ""}
                        />
                      </label>
                      <label>
                        {label("admin-filters.match-kind")}
                        <select name="matchKind">
                          <option value="regex" selected={rule.match_kind === "regex"}>
                            {label("admin-filters.match-kind-regex")}
                          </option>
                          <option
                            value="substring"
                            selected={rule.match_kind === "substring"}
                          >
                            {label("admin-filters.match-kind-substring")}
                          </option>
                        </select>
                      </label>
                      <label>
                        {label("admin-filters.severity")}
                        <select name="severity">
                          <option value="block" selected={rule.severity === "block"}>
                            {label("admin-filters.severity-block")}
                          </option>
                          <option value="flag" selected={rule.severity === "flag"}>
                            {label("admin-filters.severity-flag")}
                          </option>
                        </select>
                      </label>
                      <label>
                        {label("admin-filters.public-reason")}
                        <input
                          name="publicReason"
                          maxlength="300"
                          value={rule.public_reason ?? ""}
                        />
                      </label>
                      <fieldset>
                        <legend>{label("admin-filters.types")}</legend>
                        {#each filterTypes as filterType (filterType.value)}
                          <label class="checkbox-label">
                            <input
                              type="checkbox"
                              name="filterTypes"
                              value={filterType.value}
                              checked={typesFor(rule).includes(filterType.value)}
                            />
                            {label(filterType.key)}
                          </label>
                        {/each}
                      </fieldset>
                      <label class="checkbox-label">
                        <input
                          type="checkbox"
                          name="caseSensitive"
                          value="true"
                          checked={isCaseSensitive(rule)}
                        />
                        {label("admin-filters.case-sensitive")}
                      </label>
                      <button class="btn btn-primary" type="submit">
                        {label("admin-filters.update")}
                      </button>
                    </form>
                  </details>
                  <form
                    action={rule.deleted_at === null
                      ? "?/filterDelete"
                      : "?/filterRestore"}
                    method="POST"
                    {@attach fromAction(enhance, () => () => {
                      return async ({ result, update }) => {
                        await applyResult(result)
                        await update({ reset: false })
                      }
                    })}
                  >
                    <input type="hidden" name="filterId" value={rule.filter_id} />
                    <button class="btn btn-secondary" type="submit">
                      {rule.deleted_at === null
                        ? label("admin-filters.delete")
                        : label("admin-filters.restore")}
                    </button>
                  </form>
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      {/if}
    {/snippet}

    {@render filterTable(siteFilters, label("admin-filters.scope-site"))}
    {#if data.isPlatformStaff && data.platformFilters !== null}
      {@render filterTable(platformFilters, label("admin-filters.scope-platform"))}
    {/if}
  </section>
{/if}

<style lang="scss">
  .filter-table {
    width: 100%;
    border-collapse: collapse;

    th,
    td {
      padding: 0.4rem;
      vertical-align: top;
      text-align: left;
      border-bottom: 1px solid #ddd;
    }
  }
</style>
