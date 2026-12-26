<script lang="ts">
  import { page } from "$app/state"

  import type { TranslatedKeys } from "$lib/types"

  type AdminErrorData = NonNullable<typeof page.error> & {
    html?: string
    internationalization?: TranslatedKeys
  }

  let errorData: AdminErrorData = $derived(page.error as AdminErrorData)
  const heading = $derived(errorData?.internationalization?.["error"] ?? "Error")
</script>

<svelte:head>
  <title>{heading}</title>
</svelte:head>

<h1>{heading}</h1>

{#if errorData?.view === "admin_permissions"}
  {errorData.internationalization?.["admin-unauthorized"] ??
    "You are not authorized to access this administration page."}
  {@html errorData.html ?? ""}
{:else}
  {errorData?.internationalization?.["error-api.GENERIC"] ??
    "Something went wrong with your request."}
{/if}
