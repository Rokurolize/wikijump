<script lang="ts">
  import {
    currentPageLockStatusLabels,
    formatPageLockStatusReason
  } from "$lib/wikidot/page-lock-status-labels"
  import { activePageLock } from "$lib/wikidot/page-lock-status"

  import type { PageLockStatus } from "$lib/wikidot/page-lock-status"

  interface Props {
    status?: PageLockStatus | null
  }
  let { status = null }: Props = $props()

  const labels = $derived(currentPageLockStatusLabels())
  const lock = $derived(activePageLock(status))
  const reason = $derived(lock?.reason?.trim() ?? "")
</script>

{#if lock}
  <div class="page-lock-status" role="status" data-page-lock-status>
    <span class="page-lock-status-state">{labels.lockStatus}</span>
    <span class="page-lock-status-reason">
      {#if reason}
        {formatPageLockStatusReason(reason)}
      {:else}
        {labels.lockReasonNone}
      {/if}
    </span>
    {#if lock.can_edit}
      <span class="page-lock-status-editable">{labels.lockStatusEditable}</span>
    {/if}
  </div>
{/if}

<style>
  .page-lock-status {
    display: flex;
    flex-wrap: wrap;
    gap: 0.25rem 0.75rem;
    align-items: baseline;
    padding: 0.35rem 0.6rem;
    margin: 0.5rem 0;
    font-size: 0.85em;
    border: 1px solid currentColor;
    border-radius: 2px;
  }

  .page-lock-status-state {
    font-weight: bold;
  }
</style>
