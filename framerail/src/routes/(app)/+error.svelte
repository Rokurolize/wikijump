<script lang="ts" module>
  import { isPageErrorData } from "$lib/page-error-data"

  const httpStatusTitle = (status: number, i18n?: Record<string, string>): string =>
    status === 404
      ? (i18n?.["error-http.not-found-title"] ?? "Not Found")
      : status === 403
        ? (i18n?.["error-http.forbidden-title"] ?? "Forbidden")
        : status >= 500
          ? (i18n?.["error-http.internal-title"] ?? "Internal Error")
          : (i18n?.["error-http.request-title"] ?? i18n?.["error"] ?? "Request Error")

  export const appErrorDocumentTitle = (
    status: number,
    error: unknown,
    fallbackI18n?: Record<string, string>
  ): string => {
    const errorI18n =
      error && typeof error === "object"
        ? (error as { internationalization?: Record<string, string> })
            .internationalization
        : undefined
    const i18n = errorI18n ?? fallbackI18n
    if (status === 404 && isPageErrorData(error) && error.view === "missing") {
      const name = (error.site as { name?: unknown }).name
      if (typeof name === "string" && name.trim().length > 0) {
        return name
      }
    }
    return httpStatusTitle(status, i18n)
  }
</script>

<script lang="ts">
  import { page } from "$app/state"
  import WikiPageError from "./WikiPageError.svelte"

  const pageErrorData = $derived(isPageErrorData(page.error) ? page.error : null)
  const i18n = $derived(
    (page.error as { internationalization?: Record<string, string> } | null)
      ?.internationalization ??
      (page.data as { internationalization?: Record<string, string> } | null)
        ?.internationalization
  )
  const documentTitle = $derived(appErrorDocumentTitle(page.status, page.error, i18n))

  const httpErrorMessage = $derived(
    page.status === 404
      ? (i18n?.["error-http.not-found-message"] ??
          i18n?.["error-api.NOT_FOUND"] ??
          "The requested resource could not be found.")
      : page.status === 403
        ? (i18n?.["error-http.forbidden-message"] ??
          i18n?.["error-api.FORBIDDEN"] ??
          "You do not have permission to access this resource.")
        : page.status >= 500
          ? (i18n?.["error-http.internal-message"] ??
            i18n?.["error-api.INTERNAL"] ??
            "Something went wrong while handling your request.")
          : (i18n?.["error-http.request-message"] ??
            i18n?.["error-api.GENERIC"] ??
            "The request could not be completed.")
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
