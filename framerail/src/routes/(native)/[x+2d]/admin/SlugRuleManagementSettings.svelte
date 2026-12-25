<script lang="ts">
  import { fromAction } from "svelte/attachments"
  import { enhance } from "$app/forms"
  import { refreshAll } from "$app/navigation"
  import { errorPopupState } from "$lib/layout/stores.svelte"

  import type { PageProps } from "./$types"

  let { data }: { data: PageProps["data"] } = $props()

  type SlugRuleLabelKey =
    | "admin-slug-rules.heading"
    | "admin-slug-rules.description"
    | "admin-slug-rules.pattern"
    | "admin-slug-rules.kind"
    | "admin-slug-rules.kind-blacklist"
    | "admin-slug-rules.kind-whitelist"
    | "admin-slug-rules.note"
    | "admin-slug-rules.create"
    | "admin-slug-rules.delete"
    | "admin-slug-rules.empty"
    | "admin-slug-rules.id"
    | "admin-slug-rules.actions"

  function label(key: SlugRuleLabelKey): string {
    return data.internationalization[key] ?? key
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

  const rules = $derived(data.slugRules?.rules ?? [])
</script>

{#if data.slugRules !== null}
  <section id="slug-rule-management" class="admin-section">
    <div class="page-header"><h2>{label("admin-slug-rules.heading")}</h2></div>
    <p>{label("admin-slug-rules.description")}</p>

    <form
      class="form-horizontal editor"
      action="?/slugRuleCreate"
      method="POST"
      {@attach fromAction(enhance, () => () => {
        return async ({ result, update }) => {
          await applyResult(result)
          await update({ reset: result.type === "success" })
        }
      })}
    >
      <h3>{label("admin-slug-rules.create")}</h3>
      <div class="form-group">
        <label for="slug-rule-pattern-create">{label("admin-slug-rules.pattern")}</label>
        <input id="slug-rule-pattern-create" name="pattern" required maxlength="4096" />
      </div>
      <div class="form-group">
        <label for="slug-rule-kind-create">{label("admin-slug-rules.kind")}</label>
        <select id="slug-rule-kind-create" name="kind">
          <option value="blacklist">{label("admin-slug-rules.kind-blacklist")}</option>
          <option value="whitelist">{label("admin-slug-rules.kind-whitelist")}</option>
        </select>
      </div>
      <div class="form-group">
        <label for="slug-rule-note-create">{label("admin-slug-rules.note")}</label>
        <input id="slug-rule-note-create" name="note" maxlength="4096" />
      </div>
      <button class="btn btn-primary" type="submit">
        {label("admin-slug-rules.create")}
      </button>
    </form>

    {#if rules.length === 0}
      <p>{label("admin-slug-rules.empty")}</p>
    {:else}
      <table class="slug-rule-table">
        <thead>
          <tr>
            <th>{label("admin-slug-rules.id")}</th>
            <th>{label("admin-slug-rules.pattern")}</th>
            <th>{label("admin-slug-rules.kind")}</th>
            <th>{label("admin-slug-rules.note")}</th>
            <th>{label("admin-slug-rules.actions")}</th>
          </tr>
        </thead>
        <tbody>
          {#each rules as rule (rule.slug_rule_id)}
            <tr data-slug-rule-id={rule.slug_rule_id}>
              <td>{rule.slug_rule_id}</td>
              <td><code>{rule.pattern}</code></td>
              <td>
                {rule.kind === "whitelist"
                  ? label("admin-slug-rules.kind-whitelist")
                  : label("admin-slug-rules.kind-blacklist")}
              </td>
              <td>{rule.note ?? ""}</td>
              <td>
                <form
                  action="?/slugRuleDelete"
                  method="POST"
                  {@attach fromAction(enhance, () => () => {
                    return async ({ result, update }) => {
                      await applyResult(result)
                      await update({ reset: false })
                    }
                  })}
                >
                  <input type="hidden" name="slugRuleId" value={rule.slug_rule_id} />
                  <button class="btn btn-secondary" type="submit">
                    {label("admin-slug-rules.delete")}
                  </button>
                </form>
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    {/if}
  </section>
{/if}
