<script lang="ts">
  import {
    createAutocompleteController,
    type AutocompleteFetcher,
    type AutocompleteSuggestion
  } from "$lib/autocomplete"

  interface Props {
    id?: string
    name?: string
    label?: string
    value?: string
    placeholder?: string
    minQueryLength?: number
    debounceMs?: number
    emptyMessage?: string
    loadingMessage?: string
    fetcher: AutocompleteFetcher
    onSelect?: (suggestion: AutocompleteSuggestion) => void
  }

  let {
    id = "wj-autocomplete",
    name,
    label,
    value = $bindable(""),
    placeholder = "",
    minQueryLength = 1,
    debounceMs = 150,
    emptyMessage = "No matches found.",
    loadingMessage = "Loading...",
    fetcher,
    onSelect
  }: Props = $props()

  let open = $state(false)
  let loading = $state(false)
  let error = $state<string | null>(null)
  let suggestions = $state<AutocompleteSuggestion[]>([])
  let activeIndex = $state(-1)

  const listboxId = $derived(`${id}-listbox`)
  const activeDescendant = $derived(
    open && activeIndex >= 0 && activeIndex < suggestions.length
      ? `${id}-option-${activeIndex}`
      : undefined
  )

  const controller = $derived(
    createAutocompleteController({
      fetcher,
      minQueryLength,
      debounceMs,
      onUpdate: (state) => {
        loading = state.loading
        suggestions = state.suggestions
        error = state.error
        activeIndex = state.suggestions.length > 0 ? 0 : -1
      }
    })
  )

  $effect(() => {
    return () => {
      controller.cancel()
    }
  })

  function handleInput(event: Event) {
    const nextValue = (event.currentTarget as HTMLInputElement).value
    value = nextValue
    open = nextValue.trim().length >= minQueryLength
    controller.request(nextValue)
  }

  function selectSuggestion(suggestion: AutocompleteSuggestion) {
    value = suggestion.value
    open = false
    activeIndex = -1
    onSelect?.(suggestion)
  }

  function handleKeydown(event: KeyboardEvent) {
    if (!open && (event.key === "ArrowDown" || event.key === "ArrowUp")) {
      if (suggestions.length > 0) {
        open = true
        activeIndex = 0
      }
      return
    }

    if (!open) return

    if (event.key === "ArrowDown") {
      event.preventDefault()
      if (suggestions.length > 0) {
        activeIndex = (activeIndex + 1) % suggestions.length
      }
    } else if (event.key === "ArrowUp") {
      event.preventDefault()
      if (suggestions.length > 0) {
        activeIndex = (activeIndex - 1 + suggestions.length) % suggestions.length
      }
    } else if (
      event.key === "Enter" &&
      activeIndex >= 0 &&
      activeIndex < suggestions.length
    ) {
      event.preventDefault()
      selectSuggestion(suggestions[activeIndex])
    } else if (event.key === "Escape") {
      event.preventDefault()
      open = false
      activeIndex = -1
    }
  }
</script>

<div class="wj-autocomplete">
  {#if label}
    <label class="wj-autocomplete-label" for={id}>{label}</label>
  {/if}
  <input
    {id}
    {name}
    {placeholder}
    type="text"
    role="combobox"
    class="wj-autocomplete-input"
    aria-autocomplete="list"
    aria-expanded={open}
    aria-controls={listboxId}
    aria-activedescendant={activeDescendant}
    autocomplete="off"
    {value}
    oninput={handleInput}
    onkeydown={handleKeydown}
  />
  {#if open}
    <ul id={listboxId} class="wj-autocomplete-list" role="listbox">
      {#if loading}
        <li class="wj-autocomplete-status" role="presentation">{loadingMessage}</li>
      {:else if error}
        <li class="wj-autocomplete-status is-error" role="alert">{error}</li>
      {:else if suggestions.length === 0}
        <li class="wj-autocomplete-status" role="presentation">{emptyMessage}</li>
      {:else}
        {#each suggestions as suggestion, index (suggestion.value)}
          <li
            id={`${id}-option-${index}`}
            class="wj-autocomplete-option"
            class:is-active={index === activeIndex}
            role="option"
            aria-selected={index === activeIndex}
            onmousedown={(event) => {
              event.preventDefault()
              selectSuggestion(suggestion)
            }}
          >
            <span class="wj-autocomplete-option-label">{suggestion.label}</span>
            {#if suggestion.subtitle}
              <span class="wj-autocomplete-option-subtitle">{suggestion.subtitle}</span>
            {/if}
          </li>
        {/each}
      {/if}
    </ul>
  {/if}
</div>

<style lang="scss">
  .wj-autocomplete {
    position: relative;
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
  }

  .wj-autocomplete-label {
    font-size: 0.85em;
    color: var(--col-text-subtle);
  }

  .wj-autocomplete-input {
    width: 100%;
    min-height: 2rem;
    padding: 0.25em 0.5em;
    color: var(--col-text);
    background: var(--col-background-dim);
    border: solid 0.075rem var(--col-border);
    border-radius: 0.25em;
  }

  .wj-autocomplete-list {
    position: absolute;
    top: 100%;
    right: 0;
    left: 0;
    z-index: 20;
    max-height: 16rem;
    padding: 0.25rem 0;
    margin: 0.15rem 0 0;
    overflow-y: auto;
    list-style: none;
    background: var(--col-background);
    border: solid 0.075rem var(--col-border);
    border-radius: 0.25em;
    box-shadow: 0 0.25rem 0.75rem rgb(0 0 0 / 15%);
  }

  .wj-autocomplete-option {
    display: flex;
    gap: 0.5rem;
    align-items: baseline;
    justify-content: space-between;
    padding: 0.35rem 0.6rem;
    cursor: pointer;

    &.is-active,
    &:hover {
      background: var(--col-background-dim);
    }
  }

  .wj-autocomplete-option-subtitle {
    font-size: 0.82em;
    color: var(--col-text-subtle);
  }

  .wj-autocomplete-status {
    padding: 0.4rem 0.6rem;
    font-size: 0.85em;
    color: var(--col-text-subtle);

    &.is-error {
      color: var(--col-danger);
    }
  }
</style>
