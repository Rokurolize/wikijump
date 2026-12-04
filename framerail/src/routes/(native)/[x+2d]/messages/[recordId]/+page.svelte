<script lang="ts">
  import { resolve } from "$app/paths"
  import type { PageProps } from "./$types"

  let { data }: PageProps = $props()
</script>

<div id="page-content">
  {#if !data.message}
    <h1>{data.internationalization?.messages}</h1>
    <p class="error-block">{data.internationalization?.["private-messages.missing"]}</p>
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
  {/if}
</div>
