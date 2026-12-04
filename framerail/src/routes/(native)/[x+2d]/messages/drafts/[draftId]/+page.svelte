<script lang="ts">
  import ComposeForm from "../../ComposeForm.svelte"

  import type { PageProps } from "./$types"

  let { data, form }: PageProps = $props()
</script>

<div id="page-content">
  <h1>{data.internationalization?.["private-messages.edit-draft"]}</h1>
  {#if data.draft}
    <ComposeForm
      {data}
      {form}
      draftId={data.draft.message_draft_id}
      recipient={data.draft.recipients
        .filter(({ recipient_type }) => recipient_type === "regular")
        .map((recipient) => recipient.user_slug ?? String(recipient.user_id))
        .join(", ")}
      subject={data.draft.subject}
      wikitext={data.draft.wikitext}
      replyTo={data.draft.reply_to ?? ""}
    />
    <form method="POST" action="?/delete" class="private-message-delete">
      <input type="hidden" name="draftId" value={data.draft.message_draft_id} />
      <button type="submit">{data.internationalization?.delete}</button>
    </form>
  {:else}
    <p class="error-block">{data.internationalization?.["private-messages.missing"]}</p>
  {/if}
</div>
