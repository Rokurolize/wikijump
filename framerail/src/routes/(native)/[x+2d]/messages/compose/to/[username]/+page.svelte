<script lang="ts">
  import ComposeForm from "../../../ComposeForm.svelte"

  import type { PageProps } from "./$types"

  let { data, form }: PageProps = $props()
</script>

<div id="page-content">
  <h1>{data.internationalization?.["private-messages.compose"]}</h1>
  {#if data.compose}
    <ComposeForm
      {data}
      {form}
      recipient={data.compose.recipient}
      subject={data.compose.subject}
      wikitext={data.compose.wikitext}
      replyTo={data.compose.replyTo ?? ""}
      composeKey={data.compose.composeKey}
    />
  {:else}
    <p class="error-block" role="alert">
      {data.internationalization?.["private-messages.error-recipient-missing"]}
    </p>
  {/if}
</div>
