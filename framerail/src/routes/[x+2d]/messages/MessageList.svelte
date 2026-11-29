<script lang="ts">
  import { resolve } from "$app/paths"
  import type { MessageSummaryView } from "$lib/server/deepwell/message"

  let {
    messages,
    emptyLabel,
    data
  }: {
    messages: MessageSummaryView[]
    emptyLabel: string
    data: Record<string, any>
  } = $props()
</script>

{#if messages.length === 0}
  <p class="private-message-empty">{emptyLabel}</p>
{:else}
  <table class="private-message-list">
    <thead>
      <tr>
        <th>{data.internationalization?.["private-messages.subject"]}</th>
        <th>{data.internationalization?.["private-messages.from"]}</th>
        <th>{data.internationalization?.["private-messages.to"]}</th>
        <th>{data.internationalization?.["private-messages.date"]}</th>
      </tr>
    </thead>
    <tbody>
      {#each messages as message (message.record_id)}
        <tr class:private-message-unread={message.flag_inbox && !message.flag_read}>
          <td>
            <a href={resolve(`-/messages/${message.record_id}`)}>{message.subject}</a>
            {#if message.flag_inbox}
              <span class="private-message-state">
                {message.flag_read
                  ? data.internationalization?.["private-messages.read"]
                  : data.internationalization?.["private-messages.unread"]}
              </span>
            {/if}
          </td>
          <td
            >{message.sender.user_name ??
              message.sender.user_slug ??
              message.sender.user_id}</td
          >
          <td>
            {message.recipients
              .map(
                (recipient) =>
                  recipient.user_name ?? recipient.user_slug ?? recipient.user_id
              )
              .join(", ")}
          </td>
          <td><time datetime={message.created_at}>{message.created_at}</time></td>
        </tr>
      {/each}
    </tbody>
  </table>
{/if}
