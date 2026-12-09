<script lang="ts">
  import { wikidotFoldableLists } from "$lib/wikidot/wikidot-foldable-lists"
  import { wikidotFootnotes } from "$lib/wikidot/wikidot-footnotes"
  import { wikidotForumThread } from "$lib/wikidot/wikidot-forum-thread"
  import { wikidotTabviews } from "$lib/wikidot/wikidot-tabviews"
  import { wikidotToc } from "$lib/wikidot/wikidot-toc"

  interface Props {
    body: string
    threadId?: number | null
    copiedMessage?: string
  }

  let { body, threadId = undefined, copiedMessage = "" }: Props = $props()
  const threadParameters = $derived({ threadId, copiedMessage })
</script>

{#if threadId === undefined}
  <div
    id="page-content"
    use:wikidotTabviews
    use:wikidotFoldableLists
    use:wikidotToc
    use:wikidotFootnotes
  >
    {@html body}
  </div>
{:else}
  <div
    id="page-content"
    use:wikidotForumThread={threadParameters}
    use:wikidotTabviews
    use:wikidotFoldableLists
    use:wikidotToc
    use:wikidotFootnotes
  >
    {@html body}
  </div>
{/if}
