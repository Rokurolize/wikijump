<script lang="ts">
  import { resolve } from "$app/paths"
  import MessageList from "./MessageList.svelte"
  import SiteBlocks from "./SiteBlocks.svelte"

  import type { PageProps } from "./$types"

  let { data, form }: PageProps = $props()
</script>

<div id="page-content">
  <h1>{data.internationalization?.inbox}</h1>
  <nav class="private-message-nav" aria-label={data.internationalization?.messages}>
    <a href={resolve("-/messages")}>{data.internationalization?.inbox}</a>
    <a href={resolve("-/messages/sent")}>{data.internationalization?.sent}</a>
    <a href={resolve("-/messages/drafts")}
      >{data.internationalization?.["private-messages.drafts"]}</a
    >
    <a href={resolve("-/messages/compose")}
      >{data.internationalization?.["private-messages.compose"]}</a
    >
  </nav>
  <MessageList
    messages={data.list.messages}
    emptyLabel={data.internationalization?.["private-messages.inbox-empty"] ?? ""}
    {data}
  />
  <SiteBlocks blocks={data.siteBlocks.blocks} {data} {form} />
</div>
