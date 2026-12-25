<script lang="ts">
  import { resolve } from "$app/paths"
  import MessagePagination from "./MessagePagination.svelte"
  import type { MessagePagination as MessagePaginationState } from "$lib/private-message-pagination"
  import type { PrivateMessageViewData } from "$lib/private-message-view-data"
  import type { MessageSummaryView } from "$lib/server/deepwell/message"

  let {
    messages,
    emptyLabel,
    data,
    pagination,
    total,
    baseHref,
    showReadState = false
  }: {
    messages: MessageSummaryView[]
    emptyLabel: string
    data: PrivateMessageViewData
    pagination: MessagePaginationState
    total: number
    baseHref: string
    showReadState?: boolean
  } = $props()
</script>

<MessagePagination {pagination} {total} {baseHref} {data} />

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
        <tr
          class={{
            "private-message-unread":
              showReadState && message.flag_inbox && !message.flag_read
          }}
        >
          <td>
            <a href={resolve(`-/messages/${message.record_id}`)}>{message.subject}</a>
            {#if showReadState && message.flag_inbox}
              <span class="private-message-state">
                {message.flag_read
                  ? data.internationalization?.["private-messages.read"]
                  : data.internationalization?.["private-messages.unread"]}
              </span>
              {#if message.flag_read}
                <form
                  method="POST"
                  action="?/markUnread"
                  class="private-message-read-state"
                >
                  <input type="hidden" name="recordId" value={message.record_id} />
                  <button type="submit">
                    {data.internationalization?.["private-messages.mark-unread"]}
                  </button>
                </form>
              {:else}
                <form
                  method="POST"
                  action="?/markRead"
                  class="private-message-read-state"
                >
                  <input type="hidden" name="recordId" value={message.record_id} />
                  <button type="submit">
                    {data.internationalization?.["private-messages.mark-read"]}
                  </button>
                </form>
              {/if}
            {/if}
          </td>
          <td>
            {message.sender.user_name ??
              message.sender.user_slug ??
              message.sender.user_id}
          </td>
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
