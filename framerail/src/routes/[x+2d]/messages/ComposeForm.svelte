<script lang="ts">
  let {
    data,
    form,
    draftId = "",
    recipient = "",
    subject = "",
    wikitext = "",
    replyTo = ""
  }: {
    data: Record<string, any>
    form?: Record<string, any> | null
    draftId?: string
    recipient?: string
    subject?: string
    wikitext?: string
    replyTo?: string
  } = $props()

  const errorKey = $derived(form?.errorKey)
</script>

{#if errorKey}
  <p class="error-block" role="alert">
    {data.internationalization?.[errorKey] ?? form?.message}
  </p>
{:else if form?.message}
  <p class="error-block" role="alert">{form.message}</p>
{/if}

<form class="private-message-compose" method="POST">
  <input type="hidden" name="draftId" value={draftId} />
  <input type="hidden" name="replyTo" value={replyTo} />
  <input type="hidden" name="locale" value={data.locales?.[0] ?? "en"} />

  <label for="private-message-recipients">
    {data.internationalization?.["private-messages.recipients"]}
  </label>
  <input
    id="private-message-recipients"
    name="recipients"
    type="text"
    required
    value={form?.recipients ?? recipient}
    aria-describedby="private-message-recipients-help"
  />
  <p id="private-message-recipients-help" class="private-message-help">
    {data.internationalization?.["private-messages.recipients-help"]}
  </p>

  <label for="private-message-subject">
    {data.internationalization?.["private-messages.subject"]}
  </label>
  <input
    id="private-message-subject"
    name="subject"
    type="text"
    required
    value={form?.subject ?? subject}
  />

  <label for="private-message-body">
    {data.internationalization?.["private-messages.body"]}
  </label>
  <textarea id="private-message-body" name="wikitext" required rows="12"
    >{form?.wikitext ?? wikitext}</textarea
  >

  <div class="private-message-actions">
    <button type="submit" formaction="?/save">{data.internationalization?.save}</button>
    <button type="submit" formaction="?/send">{data.internationalization?.send}</button>
  </div>
</form>
