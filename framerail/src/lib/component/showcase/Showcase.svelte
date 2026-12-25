<script lang="ts">
  import type {
    ShowcaseComponent,
    ShowcaseComponentResolved,
    ShowcasePropDoc
  } from "./types"

  let {
    component,
    props: propFactory = () => ({})
  }: {
    component: ShowcaseComponent
    props?: () => Record<string, unknown>
  } = $props()

  let resolved = $state<ShowcaseComponentResolved | null>(null)
  let loadError = $state<string | null>(null)
  let currentProps = $state<Record<string, unknown>>({})
  let resetVersion = $state(0)

  function resetProps() {
    currentProps = { ...propFactory() }
    resetVersion += 1
  }

  $effect(() => {
    let cancelled = false
    loadError = null
    Promise.resolve(component)
      .then((value) => {
        if (cancelled) return
        resolved = value
        resetProps()
      })
      .catch((error: unknown) => {
        if (cancelled) return
        resolved = null
        loadError = error instanceof Error ? error.message : String(error)
      })
    return () => {
      cancelled = true
    }
  })

  function isBooleanProp(prop: ShowcasePropDoc): boolean {
    return prop.type === "boolean" || typeof currentProps[prop.name] === "boolean"
  }

  function isStringProp(prop: ShowcasePropDoc): boolean {
    return prop.type === "string" || typeof currentProps[prop.name] === "string"
  }
</script>

<section class="wj-showcase" aria-label={resolved?.docs.name ?? "Component Showcase"}>
  {#if loadError}
    <p class="wj-showcase-error" role="alert">{loadError}</p>
  {:else if !resolved}
    <p class="wj-showcase-loading">Loading component…</p>
  {:else}
    {const TargetComponent = $derived(resolved.component)}
    <header class="wj-showcase-header">
      <h3 class="wj-showcase-title">{resolved.docs.name}</h3>
      <button type="button" class="wj-showcase-reset" onclick={resetProps}>
        Reset
      </button>
    </header>

    {#if resolved.docs.description}
      <p class="wj-showcase-description">{resolved.docs.description}</p>
    {/if}

    <div class="wj-showcase-stage">
      {#key resetVersion}
        <TargetComponent {...currentProps} />
      {/key}
    </div>

    {#if resolved.docs.props.length > 0}
      <section class="wj-showcase-section">
        <h4>Props</h4>
        <table>
          <thead>
            <tr>
              <th>Name</th>
              <th>Type</th>
              <th>Default</th>
              <th>Control</th>
            </tr>
          </thead>
          <tbody>
            {#each resolved.docs.props as prop (prop.name)}
              <tr>
                <td><code>{prop.name}</code></td>
                <td><code>{prop.type}</code></td>
                <td>
                  <code>{prop.defaultValue ?? (prop.required ? "required" : "—")}</code>
                </td>
                <td>
                  {#if isBooleanProp(prop)}
                    <input
                      type="checkbox"
                      checked={Boolean(currentProps[prop.name])}
                      onchange={(event) => {
                        currentProps = {
                          ...currentProps,
                          [prop.name]: event.currentTarget.checked
                        }
                      }}
                    />
                  {:else if isStringProp(prop)}
                    <input
                      type="text"
                      value={String(currentProps[prop.name] ?? "")}
                      oninput={(event) => {
                        currentProps = {
                          ...currentProps,
                          [prop.name]: event.currentTarget.value
                        }
                      }}
                    />
                  {:else}
                    <span>—</span>
                  {/if}
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      </section>
    {/if}

    {#if resolved.docs.events.length > 0}
      <section class="wj-showcase-section">
        <h4>Events</h4>
        <ul>
          {#each resolved.docs.events as ev (ev.name)}
            <li>
              <code>{ev.name}</code>
              {#if ev.detail}
                <span>: <code>{ev.detail}</code></span>
              {/if}
            </li>
          {/each}
        </ul>
      </section>
    {/if}

    {#if resolved.docs.slots.length > 0}
      <section class="wj-showcase-section">
        <h4>Slots / Snippets</h4>
        <ul>
          {#each resolved.docs.slots as slot (slot.name)}
            <li><code>{slot.name}</code></li>
          {/each}
        </ul>
      </section>
    {/if}
  {/if}
</section>

<style lang="scss">
  .wj-showcase {
    padding: 1rem;
    margin: 1rem 0;
    border: 1px solid rgb(200, 200, 200);
    border-radius: 0.35rem;
  }

  .wj-showcase-header {
    display: flex;
    gap: 0.75rem;
    align-items: center;
    justify-content: space-between;
    margin-bottom: 0.75rem;
  }

  .wj-showcase-title {
    margin: 0;
  }

  .wj-showcase-stage {
    padding: 1rem;
    margin-bottom: 1rem;
    border: 1px dashed rgb(180, 180, 180);
  }

  .wj-showcase-section {
    margin-top: 0.75rem;
  }
</style>
