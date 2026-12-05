<script lang="ts">
  import { resolve } from "$app/paths"
  import type {
    PrivateMessageComposeForm,
    PrivateMessageErrorKey,
    PrivateMessageViewData
  } from "$lib/private-message-view-data"

  let {
    data,
    form,
    draftId = "",
    composeKey = "",
    recipient = "",
    subject = "",
    wikitext = "",
    replyTo = ""
  }: {
    data: PrivateMessageViewData
    form?: PrivateMessageComposeForm | null
    draftId?: string
    composeKey?: string
    recipient?: string
    subject?: string
    wikitext?: string
    replyTo?: string
  } = $props()

  const errorKey = $derived(form?.errorKey)
  const errorText = $derived(
    (errorKey
      ? data.internationalization?.[errorKey as PrivateMessageErrorKey]
      : undefined) ?? form?.message
  )
  const cancelHref = $derived(
    draftId ? resolve("-/messages/drafts") : resolve("-/messages")
  )
</script>

{#if errorKey}
  <p class="error-block" role="alert">
    {errorText}
  </p>
{:else if form?.message}
  <p class="error-block" role="alert">{form.message}</p>
{/if}

<form class="private-message-compose" method="POST">
  <input type="hidden" name="draftId" value={form?.draftId ?? draftId} />
  <input type="hidden" name="composeKey" value={form?.composeKey ?? composeKey} />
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
    <a class="private-message-cancel" href={cancelHref}>
      {data.internationalization?.cancel}
    </a>
  </div>
</form>
