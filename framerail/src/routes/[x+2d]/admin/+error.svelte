<script lang="ts">
  import { page } from "$app/state"

  interface AdminErrorData {
    view?: string
    html?: string
    internationalization?: Record<string, string>
  }

  let errorData: AdminErrorData | null = $derived(
    page.error as unknown as AdminErrorData | null
  )
  const heading = $derived(errorData?.internationalization?.["error"] ?? "Error")
</script>

<svelte:head>
  <title>{heading}</title>
</svelte:head>

<h1>{heading}</h1>

<p><textarea class="debug">{JSON.stringify(page, null, 2)}</textarea></p>

<!--
Use svelte-switch-case package with {#switch data.view}
as soon as we can figure out prettier support for it.
-->
{#if errorData?.view === "admin_permissions"}
  {errorData.internationalization?.["admin-unauthorized"] ??
    "You are not authorized to access this administration page."}
  {@html errorData.html ?? ""}
{:else}
  {errorData?.internationalization?.["error-api.GENERIC"] ??
    "Something went wrong with your request."}
{/if}

<style global lang="scss">
  .debug {
    width: 100%;
    height: 60vh;
  }
</style>
