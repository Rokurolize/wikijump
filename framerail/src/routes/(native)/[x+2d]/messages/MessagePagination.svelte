<script lang="ts">
  import {
    MESSAGE_PER_PAGE_OPTIONS,
    messagePageHref
  } from "$lib/private-message-pagination"

  import type { MessagePagination } from "$lib/private-message-pagination"
  import type { PrivateMessageViewData } from "$lib/private-message-view-data"

  let {
    pagination,
    total,
    baseHref,
    data
  }: {
    pagination: MessagePagination
    total: number
    baseHref: string
    data: PrivateMessageViewData
  } = $props()
</script>

<div class="private-message-pagination">
  <form method="GET" action={baseHref} class="private-message-page-size">
    <input type="hidden" name="page" value="1" />
    <label for="private-message-per-page">
      {data.internationalization?.["private-messages.page-size"]}
    </label>
    <select id="private-message-per-page" name="perPage">
      {#each MESSAGE_PER_PAGE_OPTIONS as option (option)}
        <option value={option} selected={option === pagination.perPage}>{option}</option>
      {/each}
    </select>
    <button type="submit">{data.internationalization?.["private-messages.apply"]}</button>
  </form>
  <div class="private-message-pagination-links">
    {#if pagination.page > 1}
      <!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- query-preserving href built from the resolved message route -->
      <a href={messagePageHref(baseHref, pagination.page - 1, pagination.perPage)}>
        {data.internationalization?.["private-messages.previous"]}
      </a>
    {/if}
    {#if pagination.offset + pagination.perPage < total}
      <!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- query-preserving href built from the resolved message route -->
      <a href={messagePageHref(baseHref, pagination.page + 1, pagination.perPage)}>
        {data.internationalization?.["private-messages.next"]}
      </a>
    {/if}
  </div>
</div>
