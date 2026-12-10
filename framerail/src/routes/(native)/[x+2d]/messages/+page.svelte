<script lang="ts">
  import { resolve } from "$app/paths"
  import { observeInboxDesktopNotifications } from "$lib/desktop-notifications"
  import MessageList from "./MessageList.svelte"
  import SiteBlocks from "./SiteBlocks.svelte"

  import type { PageProps } from "./$types"

  let { data, form }: PageProps = $props()

  $effect(() => {
    const title =
      data.internationalization?.["private-messages.desktop-notification-title"] ??
      "New private message"
    observeInboxDesktopNotifications({
      enabled: Boolean(data.user_session?.user.desktop_notifications_enabled),
      displayMode: data.user_session?.user.notification_display_mode ?? "standard",
      messages: data.list.messages.map((message) => ({
        record_id: message.record_id,
        subject: message.subject,
        sender_name: message.sender.user_name,
        flag_read: message.flag_read,
        flag_inbox: message.flag_inbox
      })),
      title: (message) =>
        message.sender_name ? `${title}: ${message.sender_name}` : title
    })
  })
</script>

<div id="page-content">
  <h1>{data.internationalization?.inbox}</h1>
  <nav class="private-message-nav" aria-label={data.internationalization?.messages}>
    <a href={resolve("-/messages")}>{data.internationalization?.inbox}</a>
    <a href={resolve("-/messages/sent")}>{data.internationalization?.sent}</a>
    <a href={resolve("-/messages/drafts")}>
      {data.internationalization?.["private-messages.drafts"]}
    </a>
    <a href={resolve("-/messages/compose")}>
      {data.internationalization?.["private-messages.compose"]}
    </a>
  </nav>
  <MessageList
    messages={data.list.messages}
    emptyLabel={data.internationalization?.["private-messages.inbox-empty"] ?? ""}
    {data}
    pagination={data.pagination}
    total={data.list.total}
    baseHref={resolve("-/messages")}
    showReadState
  />
  <SiteBlocks blocks={data.siteBlocks.blocks} {data} {form} />
</div>
