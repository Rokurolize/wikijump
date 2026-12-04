<script lang="ts">
  import type { SiteBlock } from "$lib/server/deepwell/site-block"
  import type { Locales } from "$lib/types"

  interface SiteBlocksData {
    internationalization?: Partial<Locales>
  }

  interface SiteBlockForm {
    [key: string]: unknown
    siteBlockErrorKey?: string
    siteBlockSuccessKey?: string
    siteBlockSite?: string
    message?: string
  }

  let {
    blocks,
    data,
    form
  }: {
    blocks: SiteBlock[]
    data: SiteBlocksData
    form: SiteBlockForm | null
  } = $props()

  function text(key: keyof Locales): string | undefined {
    return data.internationalization?.[key]
  }
</script>

<section class="site-blocks" aria-labelledby="site-blocks-heading">
  <h2 id="site-blocks-heading">{text("site-blocks.heading")}</h2>
  <p>{text("site-blocks.description")}</p>

  {#if form?.siteBlockErrorKey}
    <p class="error-block" role="alert">
      {text(form.siteBlockErrorKey as keyof Locales) ?? form.message}
    </p>
  {:else if form?.siteBlockSuccessKey}
    <p class="site-blocks-status" role="status">
      {text(form.siteBlockSuccessKey as keyof Locales)}
    </p>
  {/if}

  <form method="POST" action="?/blockSite" class="site-block-form">
    <label for="site-block-site">{text("site-blocks.site-label")}</label>
    <input
      id="site-block-site"
      name="site"
      type="text"
      required
      value={form?.siteBlockSite ?? ""}
    />
    <p class="site-block-help">{text("site-blocks.site-help")}</p>
    <button type="submit">{text("site-blocks.block")}</button>
  </form>

  {#if blocks.length === 0}
    <p class="site-blocks-empty">{text("site-blocks.empty")}</p>
  {:else}
    <ul class="site-block-list">
      {#each blocks as block (block.relation_id)}
        <li>
          <span class="site-block-site">{block.site.name} ({block.site.slug})</span>
          <form method="POST" action="?/unblockSite">
            <input type="hidden" name="relation_id" value={block.relation_id} />
            <button type="submit">{text("site-blocks.unblock")}</button>
          </form>
        </li>
      {/each}
    </ul>
  {/if}
</section>
