<script lang="ts">
  import { fromAction } from "svelte/attachments"
  import { errorPopupState } from "$lib/layout/stores.svelte"
  import type {
    SiteBanBatchOutcome,
    SiteBanBatchTargetResult
  } from "$lib/server/deepwell/blocks"
  import { untrack } from "svelte"
  import { superForm } from "sveltekit-superforms"

  import type { PageProps } from "./$types"

  let { data, actionData = null }: { data: PageProps["data"]; actionData?: unknown } =
    $props()

  type LookupUser = { user_id: number; name: string }
  type SiteBan = {
    metadata: {
      banned_until: string | null
      public_reason: string
      private_reason: string
    }
    created_at: string
  }
  type BatchActionData = {
    userIdsText: string
    results: SiteBanBatchTargetResult[] | null
  }
  type BlockLabelKey =
    | "admin-blocks.batch-heading"
    | "admin-blocks.batch-description"
    | "admin-blocks.user-ids"
    | "admin-blocks.user-ids-help"
    | "admin-blocks.reason"
    | "admin-blocks.private-reason"
    | "admin-blocks.ban-search-heading"
    | "admin-blocks.ban-search-description"
    | "admin-blocks.ban-search-enabled"
    | "admin-blocks.expires"
    | "admin-blocks.submit"
    | "admin-blocks.results-heading"
    | "admin-blocks.user"
    | "admin-blocks.outcome"
    | "admin-blocks.outcome-banned"
    | "admin-blocks.outcome-already-banned"
    | "admin-blocks.outcome-not-found"
    | "admin-blocks.outcome-not-permitted"
    | "admin-blocks.outcome-invalid"

  function label(key: BlockLabelKey): string {
    return data.internationalization[key] ?? key
  }

  function outcomeLabel(outcome: SiteBanBatchOutcome): string {
    switch (outcome) {
      case "banned":
        return label("admin-blocks.outcome-banned")
      case "already_banned":
        return label("admin-blocks.outcome-already-banned")
      case "not_found":
        return label("admin-blocks.outcome-not-found")
      case "not_permitted":
        return label("admin-blocks.outcome-not-permitted")
      case "invalid":
        return label("admin-blocks.outcome-invalid")
    }
  }

  const batchAction = $derived(
    actionData && typeof actionData === "object" && "blockBatch" in actionData
      ? ((actionData as { blockBatch?: BatchActionData }).blockBatch ?? null)
      : null
  )
  const batchMessage = $derived(
    batchAction &&
      actionData &&
      typeof actionData === "object" &&
      "message" in actionData &&
      typeof actionData.message === "string"
      ? actionData.message
      : null
  )

  let lookupUser = $state<LookupUser | null>(null)
  let lookupBan = $state<SiteBan | null>(null)

  const { form, enhance } = superForm(
    untrack(() => data.blockLookupForm),
    {
      dataType: "json",
      resetForm: false,
      onSubmit: async ({ jsonData }) => {
        jsonData({ ...$form, siteId: data.site.site_id })
      },
      onResult: async ({ result }) => {
        if (result.type === "success" && result.data) {
          const payload = result.data as {
            user?: LookupUser | null
            ban?: SiteBan | null
          }
          lookupUser = payload.user ?? null
          lookupBan = payload.ban ?? null
        }
        if (result.type === "failure" && result.data) {
          errorPopupState.current = {
            state: true,
            message: result.data.message,
            data: result.data.data
          }
        }
      }
    }
  )

  $effect(() => {
    const siteId = data.site.site_id
    const lookupUserId = lookupUser?.user_id
    untrack(() => {
      $form.siteId = siteId
      if (lookupUserId !== undefined) $form.userId = lookupUserId
    })
  })
</script>

<section id="wikidot-blocks-settings" class="admin-section">
  <div class="page-header"><h2>Blocks</h2></div>
  <div class="ban-search-settings">
    <h3>{label("admin-blocks.ban-search-heading")}</h3>
    <p>{label("admin-blocks.ban-search-description")}</p>
    <form class="editor" action="?/banSearchSettings" method="POST">
      <input name="siteId" type="hidden" value={data.site.site_id} />
      <input
        name="expectedSettingsRevision"
        type="hidden"
        value={data.site.settings_revision}
      />
      <label class="control-label" for="ban-search-enabled">
        {label("admin-blocks.ban-search-enabled")}
      </label>
      <input
        id="ban-search-enabled"
        name="banSearchEnabled"
        type="checkbox"
        value="on"
        checked={data.site_settings.ban_search_enabled}
      />
      <div class="action-row">
        <button class="btn btn-primary" type="submit">
          {label("admin-blocks.submit")}
        </button>
      </div>
    </form>
  </div>

  <form class="editor" action="?/blockLookup" method="POST" {@attach fromAction(enhance)}>
    <label class="control-label" for="block-user-id">User ID</label>
    <input
      id="block-user-id"
      class="text"
      type="number"
      min="1"
      step="1"
      bind:value={$form.userId}
    />
    <div class="action-row">
      <button class="btn btn-primary" type="submit">Check user</button>
    </div>
  </form>

  {#if lookupUser}
    <div class="lookup-result">
      <h3>{lookupUser.name} ({lookupUser.user_id})</h3>
      {#if lookupBan}
        <p>
          Blocked since {lookupBan.created_at}. {label("admin-blocks.reason")}: {lookupBan
            .metadata.public_reason}
          {label("admin-blocks.private-reason")}: {lookupBan.metadata.private_reason}
          {#if lookupBan.metadata.banned_until}
            Expires: {lookupBan.metadata.banned_until}
          {/if}
        </p>
        <form class="editor" action="?/blockRemove" method="POST">
          <input name="siteId" type="hidden" value={data.site.site_id} />
          <input name="userId" type="hidden" value={lookupUser.user_id} />
          <label class="control-label" for="unblock-reason">Unblock reason</label>
          <input
            id="unblock-reason"
            class="text"
            name="reason"
            type="text"
            maxlength="200"
            required
          />
          <div class="action-row">
            <button class="btn btn-primary" type="submit">Unblock user</button>
          </div>
        </form>
      {:else}
        <p>This user is not blocked from the site.</p>
        <form class="editor" action="?/blockSet" method="POST">
          <input name="siteId" type="hidden" value={data.site.site_id} />
          <input name="userId" type="hidden" value={lookupUser.user_id} />
          <label class="control-label" for="block-reason">
            {label("admin-blocks.reason")}
          </label>
          <input
            id="block-reason"
            class="text"
            name="reason"
            type="text"
            maxlength="200"
            required
          />
          <label class="control-label" for="block-private-reason">
            {label("admin-blocks.private-reason")}
          </label>
          <input
            id="block-private-reason"
            class="text"
            name="privateReason"
            type="text"
            maxlength="200"
          />
          <label class="control-label" for="block-until">Expires on (optional)</label>
          <input id="block-until" class="text" name="bannedUntil" type="date" />
          <div class="action-row">
            <button class="btn btn-primary" type="submit">Block user</button>
          </div>
        </form>
      {/if}
    </div>
  {/if}

  <div class="batch-blocks">
    <h3>{label("admin-blocks.batch-heading")}</h3>
    <p>{label("admin-blocks.batch-description")}</p>
    <form class="editor" action="?/blockBatch" method="POST">
      <input name="siteId" type="hidden" value={data.site.site_id} />
      <label class="control-label" for="batch-user-ids">
        {label("admin-blocks.user-ids")}
      </label>
      <textarea id="batch-user-ids" name="userIdsText" rows="5" required
        >{batchAction?.userIdsText ?? ""}</textarea
      >
      <p class="batch-help">{label("admin-blocks.user-ids-help")}</p>
      <label class="control-label" for="batch-block-reason">
        {label("admin-blocks.reason")}
      </label>
      <input
        id="batch-block-reason"
        class="text"
        name="reason"
        type="text"
        maxlength="200"
        required
      />
      <label class="control-label" for="batch-block-private-reason">
        {label("admin-blocks.private-reason")}
      </label>
      <input
        id="batch-block-private-reason"
        class="text"
        name="privateReason"
        type="text"
        maxlength="200"
      />
      <label class="control-label" for="batch-block-until">
        {label("admin-blocks.expires")}
      </label>
      <input id="batch-block-until" class="text" name="bannedUntil" type="date" />
      <div class="action-row">
        <button class="btn btn-primary" type="submit">
          {label("admin-blocks.submit")}
        </button>
      </div>
    </form>

    {#if batchMessage}
      <div class="wj-error-panel">
        <p>{batchMessage}</p>
      </div>
    {/if}
    {#if batchAction?.results}
      <h3>{label("admin-blocks.results-heading")}</h3>
      <table class="batch-results">
        <thead>
          <tr>
            <th>{label("admin-blocks.user")}</th>
            <th>{label("admin-blocks.outcome")}</th>
          </tr>
        </thead>
        <tbody>
          {#each batchAction.results as result (result.user_id)}
            <tr data-batch-user-id={result.user_id}>
              <td>{result.user_id}</td>
              <td data-batch-outcome={result.outcome}>{outcomeLabel(result.outcome)}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    {/if}
  </div>
</section>

<style>
  .lookup-result,
  .batch-blocks,
  .ban-search-settings {
    margin-top: 1.5rem;
  }

  .batch-help {
    margin-top: -0.5rem;
    font-size: 0.9em;
  }

  .batch-results {
    border-collapse: collapse;
  }

  .batch-results th,
  .batch-results td {
    padding: 0.25rem 0.75rem 0.25rem 0;
    text-align: left;
  }
</style>
