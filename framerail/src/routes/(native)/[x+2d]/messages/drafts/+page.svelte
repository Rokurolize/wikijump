<script lang="ts">
  import { resolve } from "$app/paths"
  import MessagePagination from "../MessagePagination.svelte"
  import type { PageProps } from "./$types"

  let { data }: PageProps = $props()
</script>

<div id="page-content">
  <h1>{data.internationalization?.["private-messages.drafts"]}</h1>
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
  <MessagePagination
    pagination={data.pagination}
    total={data.list.total}
    baseHref={resolve("-/messages/drafts")}
    {data}
  />
  {#if data.list.drafts.length === 0}
    <p class="private-message-empty">
      {data.internationalization?.["private-messages.drafts-empty"]}
    </p>
  {:else}
    <table class="private-message-list">
      <thead>
        <tr>
          <th>{data.internationalization?.["private-messages.subject"]}</th>
          <th>{data.internationalization?.["private-messages.to"]}</th>
          <th>{data.internationalization?.["private-messages.date"]}</th>
        </tr>
      </thead>
      <tbody>
        {#each data.list.drafts as draft (draft.message_draft_id)}
          <tr>
            <td>
              <a href={resolve(`-/messages/drafts/${draft.message_draft_id}`)}>
                {draft.subject}
              </a>
            </td>
            <td>
              {draft.recipients
                .map(
                  (recipient) =>
                    recipient.user_name ?? recipient.user_slug ?? recipient.user_id
                )
                .join(", ")}
            </td>
            <td>
              <time datetime={draft.updated_at ?? draft.created_at}>
                {draft.updated_at ?? draft.created_at}
              </time>
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
  {/if}
</div>
