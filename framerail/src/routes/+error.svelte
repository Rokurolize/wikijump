<script lang="ts">
  import { page } from "$app/state"

  const title = $derived(
    page.status === 404
      ? "Not Found"
      : page.status === 403
        ? "Forbidden"
        : page.status >= 500
          ? "Internal Error"
          : "Request Error"
  )

  const message = $derived(
    page.status === 404
      ? "The requested resource could not be found."
      : page.status === 403
        ? "You do not have permission to access this resource."
        : page.status >= 500
          ? "Something went wrong while handling your request."
          : "The request could not be completed."
  )
</script>

<svelte:head>
  <title>{title}</title>
</svelte:head>

<main id="route-error" data-status={page.status}>
  <h1>{title}</h1>
  <p>{message}</p>
</main>
