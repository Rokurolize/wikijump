<script lang="ts">
  import { page } from "$app/state"

  const i18n = $derived(
    (page.error as { internationalization?: Record<string, string> } | null)
      ?.internationalization ??
      (page.data as { internationalization?: Record<string, string> } | null)
        ?.internationalization
  )

  const title = $derived(
    page.status === 404
      ? (i18n?.["error-http.not-found-title"] ?? "Not Found")
      : page.status === 403
        ? (i18n?.["error-http.forbidden-title"] ?? "Forbidden")
        : page.status >= 500
          ? (i18n?.["error-http.internal-title"] ?? "Internal Error")
          : (i18n?.["error-http.request-title"] ?? i18n?.["error"] ?? "Request Error")
  )

  const message = $derived(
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
  <title>{title}</title>
</svelte:head>

<main id="route-error" data-status={page.status}>
  <h1>{title}</h1>
  <p>{message}</p>
</main>
