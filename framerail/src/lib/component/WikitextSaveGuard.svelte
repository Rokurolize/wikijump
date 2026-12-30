<script lang="ts">
  import type { WikitextSyntaxDiagnostic } from "$lib/wikidot/wikitext-syntax-diagnostics"

  let {
    diagnostics,
    title,
    jumpLabel,
    saveAnywayLabel,
    onJump,
    onSaveAnyway,
    onDismiss
  }: {
    diagnostics: readonly WikitextSyntaxDiagnostic[]
    title: string
    jumpLabel: string
    saveAnywayLabel: string
    onJump: () => void
    onSaveAnyway: () => void
    onDismiss: () => void
  } = $props()

  let dialog: HTMLDivElement
  let jumpButton: HTMLButtonElement
  let lastActive: Element | null = null

  $effect(() => {
    if (!dialog) return
    lastActive = document.activeElement
    jumpButton?.focus()
    const keydown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault()
        onDismiss()
        return
      }
      if (event.key !== "Tab") return
      const focusable = Array.from(
        dialog.querySelectorAll<HTMLElement>(
          'button:not([disabled]), [href], input, textarea, select, [tabindex]:not([tabindex="-1"])'
        )
      )
      if (focusable.length === 0) return
      const index = focusable.indexOf(document.activeElement as HTMLElement)
      const next =
        focusable[
          (index + (event.shiftKey ? -1 : 1) + focusable.length) % focusable.length
        ]
      event.preventDefault()
      next?.focus()
    }
    dialog.addEventListener("keydown", keydown)
    return () => {
      dialog.removeEventListener("keydown", keydown)
      ;(lastActive as HTMLElement | null)?.focus?.()
    }
  })
</script>

<div
  class="wikitext-save-guard-backdrop"
  role="presentation"
  onclick={(event) => event.target === event.currentTarget && onDismiss()}
>
  <div
    bind:this={dialog}
    class="wikitext-save-guard"
    role="dialog"
    aria-modal="true"
    aria-labelledby="wikitext-save-guard-title"
  >
    <h2 id="wikitext-save-guard-title">{title}</h2>
    <p>
      {diagnostics.length} issue{diagnostics.length === 1 ? "" : "s"} found in the source.
    </p>
    <ul>
      {#each diagnostics as diagnostic}
        <li>{diagnostic.message}</li>
      {/each}
    </ul>
    <div class="wikitext-save-guard-actions">
      <button bind:this={jumpButton} type="button" onclick={onJump}>{jumpLabel}</button>
      <button type="button" onclick={onSaveAnyway}>{saveAnywayLabel}</button>
    </div>
  </div>
</div>

<style>
  .wikitext-save-guard-backdrop {
    position: fixed;
    z-index: 1000;
    inset: 0;
    display: grid;
    place-items: center;
    padding: 1rem;
    background: rgb(0 0 0 / 45%);
  }

  .wikitext-save-guard {
    width: min(32rem, 100%);
    padding: 1rem;
    color: var(--col-text, #111);
    background: var(--col-background-dim, #fff);
    border: 1px solid var(--col-border, #777);
    box-shadow: 0 0.5rem 2rem rgb(0 0 0 / 35%);
  }

  .wikitext-save-guard-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    justify-content: flex-end;
  }
</style>
