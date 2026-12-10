<script lang="ts">
  import { getPageLayoutContext } from "$lib/layout/page-layout-context"
  import { Layout } from "$lib/types"
  import { resolveWikidotPageRoute } from "$lib/wikidot/page-route"

  import { fetchChildrenTree } from "./children-data"
  import type { ChildTreeNode } from "./children-data"

  let children = $state<ChildTreeNode[]>([])
  let { data } = $props()
  const pageLayoutContext = getPageLayoutContext()
  let wikidot = $derived(pageLayoutContext.current === Layout.WIKIDOT)

  $effect(() => {
    void fetchChildrenTree(fetch, data.page?.page_id, data.page?.slug).then((result) => {
      if (result !== null) children = result
    })
  })
</script>

{#snippet renderTree(nodes: ChildTreeNode[], isRoot: boolean)}
  <ul
    id={isRoot ? "page-children" : undefined}
    class={isRoot ? "page-children" : "page-children-nested"}
  >
    {#each nodes as child (child.slug)}
      <li class="page-child">
        <a href={resolveWikidotPageRoute(child.slug)}>{child.title || child.slug}</a>
        {#if child.children.length}
          {@render renderTree(child.children, false)}
        {/if}
      </li>
    {/each}
  </ul>
{/snippet}

{#if wikidot}
  <h1 class="page-children-header">
    {data.internationalization?.["wiki-page-children"]}
  </h1>
{:else}
  <h2 class="page-children-header">
    {data.internationalization?.["wiki-page-children"]}
  </h2>
{/if}
{#if children.length}
  {@render renderTree(children, true)}
{:else}
  <div class="page-children-message">
    {data.internationalization?.["wiki-page-children.no-children"]}
  </div>
{/if}

<style lang="scss">
  .page-children {
    display: flex;
    flex-direction: column;
    gap: 15px;
    align-items: stretch;
    justify-content: stretch;
    width: 100%;
    padding: 0 0 2em;
  }
</style>
