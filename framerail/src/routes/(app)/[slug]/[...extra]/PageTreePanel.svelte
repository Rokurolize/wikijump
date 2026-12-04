<script lang="ts">
  import { resolveWikidotPageRoute } from "$lib/wikidot/page-route"
  import { getPageLayoutContext } from "$lib/layout/page-layout-context"
  import { Layout } from "$lib/types"

  import { fetchChildren } from "./children-data"
  import type { ChildPage } from "./children-data"
  import type { PageProps } from "./$types"

  let { data }: PageProps = $props()

  const pageLayoutContext = getPageLayoutContext()
  let wikidot = $derived(pageLayoutContext.current === Layout.WIKIDOT)
  let children = $state<ChildPage[]>([])
  let loaded = $state(false)
  let generation = 0

  $effect(() => {
    const pageId = data.page?.page_id
    const slug = data.page?.slug
    const current = ++generation
    children = []
    loaded = false

    void (async () => {
      const result = await fetchChildren(fetch, pageId, slug)
      if (current !== generation) return
      if (result !== null) {
        children = result
        loaded = true
      }
    })()

    return () => {
      if (generation === current) generation += 1
    }
  })
</script>

{#if loaded && children.length}
  <div id="page-tree-panel" class="page-tree-panel">
    {#if wikidot}
      <h1 class="page-children-header">
        {data.internationalization?.["wiki-page-children"]}
      </h1>
    {:else}
      <h2 class="page-children-header">
        {data.internationalization?.["wiki-page-children"]}
      </h2>
    {/if}
    <ul class="page-children">
      {#each children as child (child.slug)}
        <li class="page-child">
          <a href={resolveWikidotPageRoute(child.slug)}>{child.title || child.slug}</a>
        </li>
      {/each}
    </ul>
  </div>
{/if}

<style lang="scss">
  .page-tree-panel {
    width: 100%;
    padding: 0 0 2em;
  }

  .page-children {
    display: flex;
    flex-direction: column;
    gap: 15px;
    align-items: stretch;
    justify-content: stretch;
    width: 100%;
    padding: 0;
    margin: 0;
    list-style: none;
  }
</style>
