<script lang="ts">
  import { fromAction } from "svelte/attachments"
  import { deserialize } from "$app/forms"
  import {
    deletionControls,
    type DeletionDecision,
    type PageDeletePermission
  } from "$lib/page-deletion"
  import { goto, refreshAll } from "$app/navigation"
  import { errorPopupState } from "$lib/layout/stores.svelte"
  import { getPageLayoutContext } from "$lib/layout/page-layout-context"
  import { DeleteOptions, Layout, PagePane } from "$lib/types"
  import { resolveWikidotPageRoute } from "$lib/wikidot/page-route"
  import { superForm } from "sveltekit-superforms"
  import { untrack } from "svelte"

  import type { PageProps } from "./$types"

  let {
    pagePaneState = $bindable(),
    data,
    permission
  }: PageProps & { pagePaneState: PagePane; permission: PageDeletePermission } = $props()

  const pageLayoutContext = getPageLayoutContext()

  let status = $state(untrack(() => permission))
  let controls = $derived(deletionControls(status))
  let busy = $state(false)
  let failed = $state(false)
  let deletionMessage = $state("")

  async function decide(decision?: DeletionDecision) {
    if (busy) return
    busy = true
    failed = false
    try {
      const response = await fetch(
        decision ? "?/deletionDecision" : "?/deletePermission",
        {
          method: "POST",
          body: decision
            ? JSON.stringify({
                siteId: data.site.site_id,
                pageId: data.page?.page_id,
                lastRevisionId: data.page_revision?.revision_id,
                decision
              })
            : ""
        }
      )
      const result = deserialize<{ res: PageDeletePermission }, { message: string }>(
        await response.text()
      )
      if (
        result.type === "success" &&
        result.data?.res &&
        deletionControls(result.data.res).canOpen
      ) {
        status = result.data.res
      } else {
        failed = true
      }
    } catch {
      failed = true
    } finally {
      busy = false
    }
  }

  const { form, enhance } = superForm(
    untrack(() => data.forms.pageDeleteForm),
    {
      dataType: "json",
      onSubmit: async ({ jsonData }) => {
        const submitForm = {
          ...$form,
          ...($form.option === DeleteOptions.Delete && { deletionMessage }),
          siteId: data.site.site_id,
          pageId: data.page?.page_id,
          lastRevisionId: data.page_revision?.revision_id
        }
        jsonData(submitForm)
      },
      onResult: async ({ result, cancel }) => {
        if (result.type === "success" && result.data) {
          if (result.data.option === DeleteOptions.Move) {
            cancel()
            goto(resolveWikidotPageRoute(result.data.res.new_slug), {
              reset: false
            })
            pagePaneState = PagePane.None
          } else if (result.data.option === DeleteOptions.Delete) {
            pagePaneState = PagePane.None
            refreshAll()
          }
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

  $form.option = DeleteOptions.Move
  if ($form.option === DeleteOptions.Move) {
    $form.newSlug = `deleted:${untrack(() => data.page?.slug)}`
  }
  if (untrack(() => permission.consensus || permission.staff_override)) {
    $form.option = DeleteOptions.Delete
  }
</script>

{#if pageLayoutContext.current === Layout.WIKIDOT}
  <h1 class="page-delete-header">
    {data.internationalization?.["wiki-page-delete"]}
  </h1>
{:else}
  <h2 class="page-delete-header">
    {data.internationalization?.["wiki-page-delete"]}
  </h2>
{/if}

<form
  id="page-delete"
  class="page-delete"
  action="?/delete"
  method="POST"
  {@attach fromAction(enhance)}
>
  <div>
    <input
      id="page-delete-option-move"
      name="option"
      type="radio"
      value={DeleteOptions.Move}
      bind:group={$form.option}
    />
    <label class="page-delete-option option-move" for="page-delete-option-move">
      {data.internationalization?.["wiki-page-move"]}
    </label>
  </div>
  <div>
    <input
      id="page-delete-option-delete"
      name="option"
      type="radio"
      value={DeleteOptions.Delete}
      bind:group={$form.option}
    />
    <label class="page-delete-option option-delete" for="page-delete-option-delete">
      {data.internationalization?.["wiki-page-delete"]}
    </label>
  </div>

  {#if $form.option === DeleteOptions.Delete}
    {#if controls.override}
      <p>{data.internationalization?.["wiki-page-delete.override"]}</p>
    {/if}
    {#if status.consensus}
      <div aria-live="polite">
        <p>{data.internationalization?.["wiki-page-delete.consensus"]}</p>
        <p>
          {data.internationalization?.["wiki-page-delete.approvals"]}
          {status.consensus.approval_count} / {status.consensus.author_count}
        </p>
        {#if controls.canDelete && !controls.override}
          <p>{data.internationalization?.["wiki-page-delete.ready"]}</p>
        {/if}
        {#if failed}
          <p role="alert">{data.internationalization?.["wiki-page-delete.failed"]}</p>
        {/if}
      </div>
      <div class="buttons">
        {#if controls.action === "withdraw"}
          <button type="button" disabled={busy} onclick={() => decide("withdraw")}>
            {data.internationalization?.["wiki-page-delete.withdraw"]}
          </button>
        {:else}
          <button type="button" disabled={busy} onclick={() => decide("approve")}>
            {controls.action === "request"
              ? data.internationalization?.["wiki-page-delete.request"]
              : data.internationalization?.["wiki-page-delete.approve"]}
          </button>
        {/if}
        {#if controls.canReject}
          <button type="button" disabled={busy} onclick={() => decide("reject")}>
            {data.internationalization?.["wiki-page-delete.reject"]}
          </button>
        {/if}
        <button type="button" disabled={busy} onclick={() => decide()}>
          {data.internationalization?.["wiki-page-delete.refresh"]}
        </button>
      </div>
    {/if}
    {#if controls.canDelete}
      <label for="deletion-message">
        {data.internationalization?.["wiki-page-delete.message"]}
      </label>
      <textarea id="deletion-message" name="deletionMessage" bind:value={deletionMessage}
      ></textarea>
    {/if}
  {/if}

  {#if pageLayoutContext.current === Layout.WIKIDOT}
    {#if $form.option === DeleteOptions.Move}
      <input
        name="new-slug"
        class="page-move-new-slug"
        placeholder={data.internationalization?.["wiki-page-move.new-slug"]}
        type="text"
        bind:value={$form.newSlug}
      />
      <textarea
        name="comments"
        class="page-move-comments"
        placeholder={data.internationalization?.["wiki-page-revision-comments"]}
        bind:value={$form.comments}></textarea>
    {/if}
    <div class="buttons">
      <input
        class="btn btn-danger"
        onclick={() => (pagePaneState = PagePane.None)}
        type="button"
        value={data.internationalization?.cancel}
      />
      <input
        class="btn btn-primary"
        type="submit"
        disabled={busy ||
          ($form.option === DeleteOptions.Delete && (!controls.canDelete || failed))}
        value={data.internationalization?.confirm}
      />
    </div>
  {:else}
    {#if $form.option === DeleteOptions.Move}
      <input
        name="new-slug"
        class="page-move-new-slug"
        placeholder={data.internationalization?.["wiki-page-move.new-slug"]}
        type="text"
        bind:value={$form.newSlug}
      />
    {/if}
    <textarea
      name="comments"
      class="page-move-comments"
      placeholder={data.internationalization?.["wiki-page-revision-comments"]}
      bind:value={$form.comments}></textarea>
    <div class="action-row page-delete-actions">
      <button
        class="action-button page-delete-button button-cancel clickable"
        onclick={() => (pagePaneState = PagePane.None)}
        type="button"
      >
        {data.internationalization?.cancel}
      </button>
      <button
        class="action-button page-delete-button button-confirm clickable"
        type="submit"
        disabled={busy ||
          ($form.option === DeleteOptions.Delete && (!controls.canDelete || failed))}
      >
        {data.internationalization?.confirm}
      </button>
    </div>
  {/if}
</form>

<style lang="scss">
  .page-delete {
    display: flex;
    flex-direction: column;
    gap: 15px;
    align-items: stretch;
    justify-content: stretch;
    width: 100%;
    padding: 0 0 2em;
  }
</style>
