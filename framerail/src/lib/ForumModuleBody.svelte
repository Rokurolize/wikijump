<script lang="ts">
  import { wikidotForumThread } from "$lib/wikidot/wikidot-forum-thread"

  interface Props {
    body: string
    threadId?: number | null
    copiedMessage?: string
  }

  let { body, threadId = undefined, copiedMessage = "" }: Props = $props()
  const threadParameters = $derived({ threadId, copiedMessage })
</script>

{#if threadId === undefined}
  <div id="page-content">{@html body}</div>
{:else}
  <div id="page-content" use:wikidotForumThread={threadParameters}>{@html body}</div>
{/if}
