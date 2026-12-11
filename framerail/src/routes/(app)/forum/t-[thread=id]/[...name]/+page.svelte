<script lang="ts">
  import ForumModuleBody from "$lib/ForumModuleBody.svelte"

  import type { PageData } from "./$types"

  interface Props {
    data: PageData
  }

  let { data }: Props = $props()

  $effect(() => {
    const threadId = data.forumThreadId
    if (!Number.isSafeInteger(threadId) || threadId === null) return
    const globalObject = globalThis as typeof globalThis & {
      WIKIDOT?: { forumThreadId?: number }
    }
    const wikidot = globalObject.WIKIDOT ?? (globalObject.WIKIDOT = {})
    wikidot.forumThreadId = threadId
    return () => {
      if (wikidot.forumThreadId === threadId) delete wikidot.forumThreadId
    }
  })
</script>

<ForumModuleBody
  body={data.body}
  threadId={data.forumThreadId}
  copiedMessage={data.internationalization?.["forum-post-permalink-copied"]}
/>
{#if data.backlinks && data.backlinks.length > 0}
  <section class="forum-thread-backlinks" aria-label="Pages linking to this thread">
    <h2>Pages linking to this thread</h2>
    <ul>
      {#each data.backlinks as backlink (backlink.page_id)}
        <li>
          <!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- dynamic wiki page slug -->
          <a href={`/${backlink.slug}`}>{backlink.title}</a>
        </li>
      {/each}
    </ul>
  </section>
{/if}
