<script lang="ts">
  import { computeReadProgress, hasCompletedReading } from "$lib/join-read-gate"
  import { onMount } from "svelte"

  let {
    pageTitle,
    pageHtml,
    completed = $bindable(false),
    checkboxLabel = "I have read and understood this page"
  }: {
    pageTitle: string
    pageHtml: string
    completed?: boolean
    checkboxLabel?: string
  } = $props()

  let container: HTMLDivElement | undefined
  let scrolledToBottom = $state(false)
  let progressPercent = $state(0)

  const updateScrollState = () => {
    if (!container) return
    const metrics = {
      scrollTop: container.scrollTop,
      clientHeight: container.clientHeight,
      scrollHeight: container.scrollHeight
    }
    progressPercent = computeReadProgress(metrics)
    if (hasCompletedReading(metrics)) {
      scrolledToBottom = true
    }
  }

  onMount(() => {
    updateScrollState()
  })
</script>

<section class="join-read-gate" aria-label={pageTitle}>
  <header class="join-read-gate-header">
    <h3>{pageTitle}</h3>
    <span class="join-read-gate-progress" role="status" aria-live="polite">
      {scrolledToBottom ? "100% read" : `${progressPercent}% read`}
    </span>
  </header>
  <div
    class="join-read-gate-content"
    bind:this={container}
    onscroll={updateScrollState}
    role="region"
    aria-label={pageTitle}
  >
    <!-- eslint-disable-next-line svelte/no-at-html-tags -- trusted server-rendered wiki page HTML -->
    {@html pageHtml}
  </div>
  <label class="join-read-gate-ack">
    <input
      type="checkbox"
      name="requiredPageRead"
      disabled={!scrolledToBottom}
      bind:checked={completed}
    />
    <span>{checkboxLabel}</span>
  </label>
</section>

<style lang="scss">
  .join-read-gate {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    padding: 0.75rem;
    border: 1px solid var(--col-border, #ccc);
    border-radius: 4px;
  }

  .join-read-gate-header {
    display: flex;
    gap: 0.5rem;
    align-items: center;
    justify-content: space-between;
  }

  .join-read-gate-content {
    max-height: 18rem;
    padding: 0.75rem;
    overflow-y: auto;
    background: var(--col-background-dim, #fafafa);
    border: 1px solid var(--col-border, #ddd);
  }

  .join-read-gate-ack {
    display: inline-flex;
    gap: 0.45rem;
    align-items: center;
  }
</style>
