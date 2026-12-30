<script lang="ts">
  import { untrack } from "svelte"
  import { PagePane } from "$lib/types"
  import {
    addTagsToList,
    computeTagDiff,
    parseTagsInput,
    resolvePageTagsHelpCopy,
    toggleTagInList
  } from "$lib/tag-editor"

  import type { PageProps } from "./$types"

  let { pagePaneState = $bindable(), data }: PageProps & { pagePaneState: PagePane } =
    $props()

  const initialTags = untrack(() =>
    parseTagsInput((data.page_revision?.tags ?? []).join(" "))
  )
  let originalTags = $derived(parseTagsInput((data.page_revision?.tags ?? []).join(" ")))
  let selectedTags = $state<string[]>(initialTags)
  let pendingTagInput = $state("")
  let rawTagsText = $state(initialTags.join(" "))
  let initializedRevisionId = $state<number | undefined>(
    untrack(() => data.page_revision?.revision_id)
  )

  $effect(() => {
    const revId = data.page_revision?.revision_id
    if (revId !== initializedRevisionId) {
      initializedRevisionId = revId
      const initial = parseTagsInput((data.page_revision?.tags ?? []).join(" "))
      selectedTags = initial
      rawTagsText = initial.join(" ")
    }
  })

  let tagDiff = $derived(computeTagDiff(originalTags, selectedTags))
  let helpCopy = $derived(resolvePageTagsHelpCopy(data.site.page_tags_help_copy))

  function syncSelectedTags(next: string[]) {
    selectedTags = next
    rawTagsText = next.join(" ")
  }

  function handleAddPendingTags() {
    if (!pendingTagInput.trim()) return
    syncSelectedTags(addTagsToList(selectedTags, pendingTagInput))
    pendingTagInput = ""
  }

  function handlePendingKeydown(event: KeyboardEvent) {
    if (event.key === "Enter" || event.key === ",") {
      event.preventDefault()
      handleAddPendingTags()
    }
  }

  function handleRawTagsInput(event: Event) {
    const target = event.currentTarget as HTMLInputElement
    rawTagsText = target.value
    selectedTags = parseTagsInput(target.value)
  }
</script>

<h1 class="page-tags-header">{data.internationalization?.tags}</h1>

<p class="page-tags-help">{helpCopy}</p>

<form id="page-tags" class="page-tags-form" action="?/edit" method="POST">
  <input name="siteId" type="hidden" value={data.site.site_id} />
  <input name="pageId" type="hidden" value={data.page?.page_id} />
  <input name="lastRevisionId" type="hidden" value={data.page_revision?.revision_id} />
  <input name="title" type="hidden" value={data.page_revision?.title ?? ""} />
  <input name="altTitle" type="hidden" value={data.page_revision?.alt_title ?? ""} />
  <input name="wikitext" type="hidden" value={data.wikitext ?? ""} />
  <input name="comments" type="hidden" value="" />

  <div class="tag-chips-section" aria-label="Page tags">
    {#if selectedTags.length === 0 && tagDiff.removed.length === 0}
      <span class="tag-chips-empty">No tags selected.</span>
    {:else}
      <ul class="tag-chip-list">
        {#each tagDiff.unchanged as tag (tag)}
          <li>
            <button
              type="button"
              class="tag-chip tag-chip--unchanged"
              title={`Remove tag "${tag}"`}
              onclick={() => syncSelectedTags(toggleTagInList(selectedTags, tag))}
            >
              <span>{tag}</span>
              <span class="tag-chip-action" aria-hidden="true">&times;</span>
            </button>
          </li>
        {/each}
        {#each tagDiff.added as tag (tag)}
          <li>
            <button
              type="button"
              class="tag-chip tag-chip--added"
              title={`New tag — click to remove "${tag}"`}
              onclick={() => syncSelectedTags(toggleTagInList(selectedTags, tag))}
            >
              <span>+{tag}</span>
              <span class="tag-chip-action" aria-hidden="true">&times;</span>
            </button>
          </li>
        {/each}
        {#each tagDiff.removed as tag (tag)}
          <li>
            <button
              type="button"
              class="tag-chip tag-chip--removed"
              title={`Removed tag — click to restore "${tag}"`}
              onclick={() => syncSelectedTags(toggleTagInList(selectedTags, tag))}
            >
              <span>-{tag}</span>
              <span class="tag-chip-action" aria-hidden="true">&#8634;</span>
            </button>
          </li>
        {/each}
      </ul>
    {/if}
  </div>

  {#if tagDiff.hasChanges}
    <div class="tag-diff-summary" role="status" aria-live="polite">
      <span>Pending changes:</span>
      {#if tagDiff.added.length > 0}
        <span class="tag-diff-count tag-diff-count--added">
          +{tagDiff.added.length} added
        </span>
      {/if}
      {#if tagDiff.removed.length > 0}
        <span class="tag-diff-count tag-diff-count--removed">
          -{tagDiff.removed.length} removed
        </span>
      {/if}
    </div>
  {/if}

  <div class="tag-add-row">
    <input
      id="page-tags-add-input"
      type="text"
      placeholder="Add tag(s)..."
      bind:value={pendingTagInput}
      onkeydown={handlePendingKeydown}
    />
    <button type="button" class="btn btn-default" onclick={handleAddPendingTags}>
      Add
    </button>
  </div>

  <label class="page-tags-raw-label" for="page-tags-input">
    All tags (space-separated)
  </label>
  <input
    id="page-tags-input"
    name="tags"
    type="text"
    value={rawTagsText}
    oninput={handleRawTagsInput}
  />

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
      value={data.internationalization?.save}
    />
  </div>
</form>

<style lang="scss">
  .page-tags-help {
    margin: 0.4rem 0 0.85rem;
    font-size: 0.92em;
    line-height: 1.45;
    color: #444;
  }

  .page-tags-form {
    padding-bottom: 2em;
  }

  .tag-chips-section {
    margin-bottom: 0.75rem;
  }

  .tag-chips-empty {
    font-size: 0.9em;
    font-style: italic;
    color: #666;
  }

  .tag-chip-list {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
    padding: 0;
    margin: 0;
    list-style: none;
  }

  .tag-chip {
    display: inline-flex;
    gap: 0.35rem;
    align-items: center;
    padding: 0.2rem 0.55rem;
    font-size: 0.9em;
    color: #222;
    cursor: pointer;
    background: #f5f5f5;
    border: 1px solid #ccc;
    border-radius: 999px;
  }

  .tag-chip--added {
    font-weight: 600;
    color: #137333;
    background: #e6f4ea;
    border-color: #34a853;
  }

  .tag-chip--removed {
    color: #c5221f;
    text-decoration: line-through;
    background: #fce8e6;
    border-color: #ea4335;
  }

  .tag-chip-action {
    font-weight: 700;
    opacity: 0.8;
  }

  .tag-diff-summary {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    align-items: center;
    margin-bottom: 0.75rem;
    font-size: 0.9em;
  }

  .tag-diff-count--added {
    font-weight: 600;
    color: #137333;
  }

  .tag-diff-count--removed {
    font-weight: 600;
    color: #c5221f;
  }

  .tag-add-row {
    display: flex;
    gap: 0.5rem;
    margin-bottom: 0.75rem;
  }

  #page-tags-add-input {
    box-sizing: border-box;
    flex: 1;
  }

  .page-tags-raw-label {
    display: block;
    margin-bottom: 0.25rem;
    font-size: 0.85em;
    color: #555;
  }

  #page-tags-input {
    box-sizing: border-box;
    width: 100%;
    margin-bottom: 0.75rem;
  }
</style>
