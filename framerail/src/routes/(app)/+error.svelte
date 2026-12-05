<script lang="ts" module>
  import { isPageErrorData } from "$lib/page-error-data"

  const httpStatusTitle = (status: number): string =>
    status === 404
      ? "Not Found"
      : status === 403
        ? "Forbidden"
        : status >= 500
          ? "Internal Error"
          : "Request Error"

  export const appErrorDocumentTitle = (status: number, error: unknown): string => {
    if (status === 404 && isPageErrorData(error) && error.view === "missing") {
      const name = (error.site as { name?: unknown }).name
      return typeof name === "string" ? name : ""
    }
    return httpStatusTitle(status)
  }
</script>

<script lang="ts">
  import { page } from "$app/state"
  import WikiPageError from "./WikiPageError.svelte"

  const pageErrorData = $derived(isPageErrorData(page.error) ? page.error : null)
  const documentTitle = $derived(appErrorDocumentTitle(page.status, page.error))

  const httpErrorMessage = $derived(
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
  <title>{documentTitle}</title>
</svelte:head>

{#if pageErrorData}
  <WikiPageError errorData={pageErrorData} />
{:else}
  <main id="route-error" data-status={page.status}>
    <h1>{documentTitle}</h1>
    <p>{httpErrorMessage}</p>
  </main>
{/if}
