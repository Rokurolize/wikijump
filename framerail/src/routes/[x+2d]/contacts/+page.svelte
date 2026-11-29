<script lang="ts">
  import type { PageProps } from "./$types"

  let { data, form }: PageProps = $props()
</script>

<div id="page-content" class="contacts-page">
  <h1>{data.contactLabels.contacts}</h1>
  {#if form?.message}
    <p class="error-block" role="alert">{data.contactLabels.error}</p>
  {/if}

  <section aria-labelledby="contact-list-heading">
    <h2 id="contact-list-heading">{data.contactLabels.list}</h2>
    {#if data.contactList.contacts.length === 0}
      <p>{data.contactLabels.listEmpty}</p>
    {:else}
      <ul id="contact-list">
        {#each data.contactList.contacts as contact (contact.relation_id)}
          <li data-contact-user-id={contact.user.user_id}>
            <span>{contact.user.name}</span>
            <form method="POST" action="?/remove">
              <input type="hidden" name="relationId" value={contact.relation_id} />
              <button type="submit">{data.contactLabels.remove}</button>
            </form>
          </li>
        {/each}
      </ul>
    {/if}
  </section>

  <section aria-labelledby="incoming-contact-requests-heading">
    <h2 id="incoming-contact-requests-heading">{data.contactLabels.incoming}</h2>
    {#if data.contactList.incoming_requests.length === 0}
      <p>{data.contactLabels.incomingEmpty}</p>
    {:else}
      <ul id="incoming-contact-requests">
        {#each data.contactList.incoming_requests as request (request.relation_id)}
          <li data-contact-user-id={request.user.user_id}>
            <span>{request.user.name}</span>
            <form method="POST" action="?/accept">
              <input type="hidden" name="relationId" value={request.relation_id} />
              <button type="submit">{data.contactLabels.accept}</button>
            </form>
            <form method="POST" action="?/decline">
              <input type="hidden" name="relationId" value={request.relation_id} />
              <button type="submit">{data.contactLabels.decline}</button>
            </form>
          </li>
        {/each}
      </ul>
    {/if}
  </section>

  <section aria-labelledby="outgoing-contact-requests-heading">
    <h2 id="outgoing-contact-requests-heading">{data.contactLabels.outgoing}</h2>
    {#if data.contactList.outgoing_requests.length === 0}
      <p>{data.contactLabels.outgoingEmpty}</p>
    {:else}
      <ul id="outgoing-contact-requests">
        {#each data.contactList.outgoing_requests as request (request.relation_id)}
          <li data-contact-user-id={request.user.user_id}>
            <span>{request.user.name}</span>
            <form method="POST" action="?/cancel">
              <input type="hidden" name="relationId" value={request.relation_id} />
              <button type="submit">{data.contactLabels.cancel}</button>
            </form>
          </li>
        {/each}
      </ul>
    {/if}
  </section>
</div>

<style lang="scss">
  .contacts-page li {
    align-items: center;
    display: flex;
    gap: 0.75rem;
    margin-block: 0.5rem;
  }

  .contacts-page li form {
    display: inline;
  }
</style>
