<script lang="ts">
  import type { Snippet } from "svelte"

  let {
    ariaLabel,
    className = "",
    onclick,
    children
  }: {
    ariaLabel: string
    className?: string
    onclick?: (event: MouseEvent | KeyboardEvent) => void
    children?: Snippet
  } = $props()

  const handleKeydown = (event: KeyboardEvent) => {
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault()
      onclick?.(event)
    }
  }
</script>

<span
  class={`wj-fake-link ${className}`.trim()}
  role="button"
  tabindex="0"
  aria-label={ariaLabel}
  onclick={(event) => onclick?.(event)}
  onkeydown={handleKeydown}
>
  {#if children}
    {@render children()}
  {/if}
</span>

<style lang="scss">
  .wj-fake-link {
    color: var(--col-link, #b01);
    text-decoration: underline;
    cursor: pointer;
  }

  .wj-fake-link:focus-visible {
    outline: 2px solid var(--col-hint, #3264b4);
    outline-offset: 2px;
  }
</style>
