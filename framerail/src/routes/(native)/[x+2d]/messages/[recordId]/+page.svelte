<script lang="ts">
  import { resolve } from "$app/paths"
  import type { PageProps } from "./$types"

  let { data, form }: PageProps = $props()
</script>

<div id="page-content">
  {#if !data.message}
    <h1>{data.internationalization?.messages}</h1>
    {#if data.deleted}
      <p class="error-block" data-testid="private-message-deleted">
        This private message has been deleted.
      </p>
    {:else}
      <p class="error-block">{data.internationalization?.["private-messages.missing"]}</p>
    {/if}
  {:else}
    <h1>{data.message.subject}</h1>
    <nav class="private-message-nav" aria-label={data.internationalization?.messages}>
      <a href={resolve("-/messages")}>{data.internationalization?.inbox}</a>
      <a href={resolve("-/messages/sent")}>{data.internationalization?.sent}</a>
      <a href={resolve("-/messages/compose")}>
        {data.internationalization?.["private-messages.compose"]}
      </a>
    </nav>
    <dl class="private-message-metadata">
      <dt>{data.internationalization?.["private-messages.from"]}</dt>
      <dd>
        {data.message.sender.user_name ??
          data.message.sender.user_slug ??
          data.message.sender.user_id}
      </dd>
      <dt>{data.internationalization?.["private-messages.to"]}</dt>
      <dd>
        {data.message.recipients
          .map(
            (recipient) => recipient.user_name ?? recipient.user_slug ?? recipient.user_id
          )
          .join(", ")}
      </dd>
      <dt>{data.internationalization?.["private-messages.date"]}</dt>
      <dd><time datetime={data.message.created_at}>{data.message.created_at}</time></dd>
    </dl>
    {#if data.message.first_contact_context}
      {const ctx = $derived(data.message.first_contact_context)}
      <aside class="first-contact-context" data-testid="first-contact-context">
        <h2>First message from this user</h2>
        <ul>
          {#if ctx.account_age_days !== null}
            <li>Account age: {ctx.account_age_days} days</li>
          {/if}
          <li>Messages sent in the last hour: {ctx.messages_sent_last_hour}</li>
          {#if ctx.mutual_sites.length > 0}
            <li>
              Mutual sites:
              <ul>
                {#each ctx.mutual_sites as site (site.site_id)}
                  <li>
                    {site.site_name} (member for {site.sender_membership_age_days} days)
                  </li>
                {/each}
              </ul>
            </li>
          {:else}
            <li>Mutual sites: none</li>
          {/if}
        </ul>
      </aside>
    {/if}
    {#if data.message.flag_inbox}
      <p class="private-message-state">
        {data.message.flag_read
          ? data.internationalization?.["private-messages.read"]
          : data.internationalization?.["private-messages.unread"]}
      </p>
    {/if}
    <article class="private-message-body">
      {@html data.message.body_html}
    </article>
    <p>
      <a
        class="private-message-reply"
        href={resolve(
          `-/messages/compose?replyTo=${data.message.record_id}&to=${encodeURIComponent(data.message.sender.user_slug ?? "")}`
        )}
      >
        {data.internationalization?.["private-messages.reply"]}
      </a>
    </p>
    {#if data.message.flag_inbox}
      <section class="private-message-block-sender">
        {#if form?.senderBlocked}
          <p class="private-message-block-status">Sender blocked.</p>
          <form method="POST" action="?/unblockSender">
            <input
              type="hidden"
              name="targetUserId"
              value={data.message.sender.user_id}
            />
            <button type="submit" data-action="unblock-sender">Unblock sender</button>
          </form>
        {:else}
          <form method="POST" action="?/blockSender">
            <input
              type="hidden"
              name="targetUserId"
              value={data.message.sender.user_id}
            />
            {#if form?.blockError}
              <p class="error-block">{form.blockError}</p>
            {/if}
            <button type="submit" data-action="block-sender">Block sender</button>
          </form>
        {/if}
      </section>
      <section class="private-message-report">
        {#if form?.reported}
          <p class="private-message-report-status">Message reported to administration.</p>
        {:else}
          <form method="POST" action="?/reportMessage">
            <label for="report-reason">Report reason</label>
            <select id="report-reason" name="reason">
              <option value="abusive">Abusive or harassing</option>
              <option value="spam">Spam</option>
              <option value="other">Other</option>
            </select>
            <label for="report-body">Details (optional)</label>
            <textarea id="report-body" name="body" rows="3" maxlength="2000"></textarea>
            {#if form?.reportError}
              <p class="error-block">{form.reportError}</p>
            {/if}
            <button type="submit">Report message</button>
          </form>
        {/if}
      </section>
    {/if}
  {/if}
</div>
