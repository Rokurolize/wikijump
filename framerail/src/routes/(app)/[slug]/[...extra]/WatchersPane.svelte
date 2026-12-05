<script lang="ts">
  import { deserialize } from "$app/forms"
  import { getPageLayoutContext } from "$lib/layout/page-layout-context"
  import { Layout } from "$lib/types"

  import WatchersList from "./WatchersList.svelte"

  import type { UserInfo } from "$lib/types"
  import type { PageProps } from "./$types"

  type WatchersState =
    | { status: "loading" }
    | { status: "failure" }
    | { status: "success"; items: UserInfo[] }

  let {
    data,
    onPaneReadStateChange,
    initialState
  }: PageProps & {
    onPaneReadStateChange?: (state: "loading" | "success" | "failure") => void
    initialState?: WatchersState
  } = $props()
  const pageLayoutContext = getPageLayoutContext()
  let wikidot = $derived(pageLayoutContext.current === Layout.WIKIDOT)
  // svelte-ignore state_referenced_locally
  let state = $state<WatchersState>(initialState ?? { status: "loading" })
  let requestId = 0
  let requestController: AbortController | undefined

  function reportReadState(readState: "loading" | "success" | "failure") {
    onPaneReadStateChange?.(readState)
  }

  async function getWatchers(pageId: number | undefined) {
    requestController?.abort()
    const currentRequestId = ++requestId
    const controller = new AbortController()
    requestController = controller
    state = { status: "loading" }
    reportReadState("loading")

    try {
      const response = await fetch("?/watchers", {
        method: "POST",
        body: JSON.stringify({ pageId }),
        signal: controller.signal
      })
      const responseBody = await response.text()
      if (!response.ok) throw new Error("Watchers request failed.")

      const result = deserialize<
        { res: UserInfo[] },
        { message: string; code: string; data: Record<string, unknown> }
      >(responseBody)

      if (currentRequestId !== requestId) return
      if (result.type !== "success" || !Array.isArray(result.data?.res)) {
        state = { status: "failure" }
        reportReadState("failure")
        return
      }

      state = { status: "success", items: result.data.res }
      reportReadState("success")
    } catch {
      if (currentRequestId === requestId && !controller.signal.aborted) {
        state = { status: "failure" }
        reportReadState("failure")
      }
    } finally {
      if (requestController === controller) requestController = undefined
    }
  }

  $effect(() => {
    const pageId = data.page?.page_id
    void getWatchers(pageId)

    return () => {
      requestId += 1
      requestController?.abort()
      requestController = undefined
    }
  })
</script>

<!--
  Wikidot inserts the module result only on success. Pending and failed reads
  render no child elements; the parent also hides the action area and Close.
  Native layout retains its loading and error/retry controls.
-->
{#if !wikidot || state.status === "success"}
  <h1 class="page-watchers-header">Watchers</h1>
  {#if state.status === "loading"}
    <p role="status">Loading…</p>
  {:else if state.status === "failure"}
    <p role="alert">
      Could not load watchers.
      <button
        aria-label="Retry loading watchers"
        onclick={() => void getWatchers(data.page?.page_id)}
        type="button"
      >
        Retry
      </button>
    </p>
  {:else if data.page?.from_wikidot && !data.user_session && state.items.length === 0}
    <!-- WJ2172 live evidence (scp-3352/scp-9506): anonymous WhoWatchesModule body was whitespace-only. -->
  {:else if state.items.length === 0 && data.page?.from_wikidot}
    <p>
      {data.internationalization?.["wiki-page-watchers-unimported"] ??
        "The watcher list for this imported page is unavailable because its subscriptions were not imported."}
    </p>
  {:else}
    <WatchersList watchers={state.items} />
  {/if}
{/if}
