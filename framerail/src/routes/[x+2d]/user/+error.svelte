<script lang="ts">
  import { page } from "$app/state"

  import type { PageData } from "./$types"
  let errorData: PageData | null = $derived(page.error as unknown as PageData)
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
{#if errorData?.view === "user_missing"}
  {#if page.route.id === "/[x+2d]/user"}
    {errorData.internationalization?.["user-not-logged-in"] ?? "You are not logged in."}
  {:else}
    {errorData.internationalization?.["user-not-exist"] ??
      "The requested user does not exist."}
  {/if}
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
