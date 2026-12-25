<script lang="ts">
  import { deserialize } from "$app/forms"
  import { refreshAll } from "$app/navigation"
  import { errorPopupState } from "$lib/layout/stores.svelte"
  import { getPageLayoutContext } from "$lib/layout/page-layout-context"
  import {
    comparableHistoryTimelineNumbers,
    defaultHistoryComparePair,
    isComparableHistoryRevision
  } from "$lib/history-compare-defaults"
  import {
    buildRevisionDiffView,
    formatRevisionDiffGapLabel,
    INITIAL_REVISION_DIFF_MODE,
    revisionDiffHasGaps,
    type RevisionDiffMode
  } from "$lib/revision-diff-hunks"

  import { Layout } from "$lib/types"
  import {
    computeHistoryTagDeltas,
    HISTORY_PER_PAGE_OPTIONS,
    historyPagerModel,
    paginateHistoryEntries,
    wikidotHistoryActionTitles,
    wikidotHistoryHeaders,
    wikidotRevisionDate,
    wikidotRevisionFlags,
    wikidotRevisionSourceHtml
  } from "$lib/wikidot-history-contract"
  import { onDestroy, tick } from "svelte"
  import { SvelteMap, SvelteSet } from "svelte/reactivity"

  import type { PageProps } from "./$types"
  import type {
    PageRevisionModelFiltered,
    PageHistoryEntry,
    CreatePageRevisionOutput,
    PageRevisionDiffOutput
  } from "$lib/server/deepwell/page"
  import type { Optional } from "$lib/types"
  import RevisionAuthor from "./RevisionAuthor.svelte"
  import PageSourceView from "./PageSourceView.svelte"
  import WikidotRevisionAuthor from "./WikidotRevisionAuthor.svelte"

  interface Props extends PageProps {
    setShowRevision: (val: boolean) => void
    setRevision: (rev: Optional<PageRevisionModelFiltered>) => void
    setRevisionContext: (context: string | null) => void
  }

  let { setShowRevision, setRevision, setRevisionContext, data }: Props = $props()

  const pageLayoutContext = getPageLayoutContext()

  let revisionMap = new SvelteMap<number, PageHistoryEntry>()
  let revision = $state<Optional<PageRevisionModelFiltered>>(undefined)
  let showRevisionSource = $state<boolean>(false)
  let fromRevisionNumber = $state<Optional<number>>(undefined)
  let toRevisionNumber = $state<Optional<number>>(undefined)
  let filterAll = $state(true)
  let filterSource = $state(false)
  let filterTitle = $state(false)
  let filterMove = $state(false)
  let filterTags = $state(false)
  let filterMeta = $state(false)
  let filterFiles = $state(false)
  let historyPerPage = $state(HISTORY_PER_PAGE_OPTIONS[0])
  let historyPage = $state(1)
  let historyTotalPages = $state(1)

  const activeHistoryTypes = () => {
    if (filterAll) return ["all"]
    const types = []
    if (filterSource) types.push("source")
    if (filterTitle) types.push("title")
    if (filterMove) types.push("move")
    if (filterTags) types.push("tags")
    if (filterMeta) types.push("meta")
    if (filterFiles) types.push("files")
    return types
  }

  let visibleHistoryEntries = $derived(
    paginateHistoryEntries(
      [...revisionMap.values()].sort((a, b) => b.timeline_number - a.timeline_number),
      historyPage,
      historyPerPage
    ).entries
  )

  let historyTagDeltas = $derived(computeHistoryTagDeltas([...revisionMap.values()]))

  const historyInternationalization = (key: string, fallback: string) => {
    const translated =
      data.internationalization?.[
        key as keyof NonNullable<typeof data.internationalization>
      ]
    return typeof translated === "string" && translated !== key ? translated : fallback
  }

  let historyPager = $derived(
    historyPagerModel(historyPage, historyTotalPages, {
      pageWord: historyInternationalization("wiki-page-revision-pager.page", "page"),
      ofWord: historyInternationalization("wiki-page-revision-pager.of", "of")
    })
  )
  let revisionDiff = $state<Optional<PageRevisionDiffOutput>>(undefined)
  let revisionDiffLoading = $state(false)
  let revisionDiffMode = $state<RevisionDiffMode>(INITIAL_REVISION_DIFF_MODE)
  const revisionDiffExpandedGaps = new SvelteSet<number>()
  let revisionDiffCompareButton = $state<HTMLButtonElement | undefined>(undefined)
  let revisionDiffRequestId = 0
  let revisionRequestId = 0
  let editingRevisionId = $state<Optional<number>>(undefined)
  let editingComments = $state("")
  let editingRevisionSaving = $state(false)
  let active = true
  let latestRevisionNumber = $derived(Math.max(...revisionMap.keys()))

  onDestroy(() => {
    active = false
    revisionDiffRequestId += 1
    revisionRequestId += 1
  })

  const SVELTEKIT_ACTION_HEADERS = {
    accept: "application/json",
    "content-type": "text/plain;charset=UTF-8",
    "x-sveltekit-action": "true"
  }

  async function fetchHistory() {
    const res = await fetch("?/history", {
      method: "POST",
      headers: SVELTEKIT_ACTION_HEADERS,
      body: JSON.stringify({
        siteId: data.site.site_id,
        pageId: data.page?.page_id,
        includeFileRevisions: pageLayoutContext.current === Layout.WIKIDOT,
        types: activeHistoryTypes(),
        page: historyPage,
        perPage: historyPerPage
      })
    }).then((res) => res.text())

    const result = deserialize<
      {
        res: {
          entries: PageHistoryEntry[]
          total: number
          page: number
          perPage: number
          totalPages: number
        }
      },
      { message: string; code: string; data: Record<string, unknown> }
    >(res)

    if (!active) return

    if (result.type === "failure" && result.data?.message) {
      errorPopupState.current = {
        state: true,
        message: result.data.message,
        data: result.data
      }
    } else if (result.type === "success" && result.data?.res) {
      revisionMap.clear()
      result.data.res.entries.forEach((rawRevision) => {
        const rev: PageHistoryEntry = {
          ...rawRevision,
          history_kind: rawRevision.history_kind ?? "page",
          history_row_id: rawRevision.history_row_id ?? String(rawRevision.revision_id),
          timeline_number: rawRevision.timeline_number ?? rawRevision.revision_number,
          page_revision_number:
            rawRevision.page_revision_number === undefined
              ? rawRevision.history_kind === "file"
                ? null
                : rawRevision.revision_number
              : rawRevision.page_revision_number
        }
        revisionMap.set(rev.timeline_number, rev)
      })
      historyTotalPages = result.data.res.totalPages
      historyPage = result.data.res.page
      historyPerPage = result.data.res.perPage
      const visible = paginateHistoryEntries(
        [...revisionMap.values()].sort((a, b) => b.timeline_number - a.timeline_number),
        historyPage,
        historyPerPage
      ).entries
      const defaultPair = defaultHistoryComparePair(visible)
      fromRevisionNumber = defaultPair?.[0]
      toRevisionNumber = defaultPair?.[1]
      editingRevisionId = undefined
      editingComments = ""
      editingRevisionSaving = false
      clearRevisionDiff()
    }
  }

  async function updateHistoryList() {
    historyPage = 1
    await fetchHistory()
  }

  async function updateHistoryPage(page: number) {
    historyPage = page
    await fetchHistory()
  }

  async function fetchRevisionDiff() {
    if (
      fromRevisionNumber === undefined ||
      toRevisionNumber === undefined ||
      fromRevisionNumber === toRevisionNumber
    ) {
      return
    }

    const fromRevision = revisionMap.get(fromRevisionNumber)?.page_revision_number
    const toRevision = revisionMap.get(toRevisionNumber)?.page_revision_number
    if (
      fromRevision === undefined ||
      fromRevision === null ||
      toRevision === undefined ||
      toRevision === null
    ) {
      return
    }

    const restoreCompareFocus = document.activeElement === revisionDiffCompareButton
    const requestedFromRevisionNumber = fromRevisionNumber
    const requestedToRevisionNumber = toRevisionNumber
    const requestId = ++revisionDiffRequestId
    revisionDiffLoading = true
    try {
      const res = await fetch("?/revisionDiff", {
        method: "POST",
        headers: SVELTEKIT_ACTION_HEADERS,
        body: JSON.stringify({
          siteId: data.site.site_id,
          pageId: data.page?.page_id,
          fromRevisionNumber: fromRevision,
          toRevisionNumber: toRevision
        })
      }).then((response) => response.text())

      const result = deserialize<
        { res: Optional<PageRevisionDiffOutput> },
        { message: string; code: string; data: Record<string, unknown> }
      >(res)

      if (
        !active ||
        requestId !== revisionDiffRequestId ||
        requestedFromRevisionNumber !== fromRevisionNumber ||
        requestedToRevisionNumber !== toRevisionNumber
      ) {
        return
      }

      if (result.type === "failure" && result.data?.message) {
        errorPopupState.current = {
          state: true,
          message: result.data.message,
          data: result.data
        }
      } else if (result.type === "success") {
        revisionDiff = result.data?.res
        revisionDiffMode = INITIAL_REVISION_DIFF_MODE
        revisionDiffExpandedGaps.clear()
      }
    } finally {
      if (requestId === revisionDiffRequestId) {
        revisionDiffLoading = false
        if (restoreCompareFocus) {
          await tick()
          revisionDiffCompareButton?.focus()
        }
      }
    }
  }

  function clearRevisionDiff() {
    revisionDiffRequestId += 1
    revisionDiff = undefined
    revisionDiffLoading = false
    revisionDiffMode = INITIAL_REVISION_DIFF_MODE
    revisionDiffExpandedGaps.clear()
  }

  function toggleRevisionDiffMode() {
    revisionDiffMode = revisionDiffMode === "full" ? "changes" : "full"
    revisionDiffExpandedGaps.clear()
  }

  function expandRevisionDiffGap(start: number) {
    revisionDiffExpandedGaps.add(start)
  }

  function revisionDiffGapLabel(count: number) {
    return formatRevisionDiffGapLabel(
      historyInternationalization(
        "wiki-page-revision-diff.show-unchanged",
        "Show {count} unchanged lines"
      ),
      count
    )
  }

  let revisionDiffHasCollapsibleGaps = $derived(
    revisionDiff ? revisionDiffHasGaps(revisionDiff.lines) : false
  )
  let revisionDiffView = $derived(
    revisionDiff
      ? buildRevisionDiffView(
          revisionDiff.lines,
          revisionDiffMode,
          revisionDiffExpandedGaps
        )
      : []
  )

  function swapRevisionDiff() {
    const previousFrom = fromRevisionNumber
    fromRevisionNumber = toRevisionNumber
    toRevisionNumber = previousFrom
    clearRevisionDiff()
  }

  function revisionTypeLabel(entry: PageHistoryEntry) {
    const key =
      entry.history_kind === "file"
        ? `wiki-page-file-revision-type.${entry.revision_type}`
        : `wiki-page-revision-type.${entry.revision_type}`
    return data.internationalization?.[
      key as keyof NonNullable<typeof data.internationalization>
    ]
  }

  function revisionUnavailableLabel() {
    const key = "wiki-page-revision-view-unavailable"
    const translated = data.internationalization?.[key]
    return translated && translated !== key
      ? translated
      : "Historical page snapshot unavailable"
  }

  function compareUnavailableLabel() {
    const key = "wiki-page-revision-diff.unavailable"
    const translated = data.internationalization?.[key]
    return translated && translated !== key
      ? translated
      : "There are not two page revisions available to compare"
  }

  let comparableTimelineNumbers = $derived(
    comparableHistoryTimelineNumbers([...revisionMap.values()])
  )
  let comparePairValid = $derived(
    fromRevisionNumber !== undefined &&
      toRevisionNumber !== undefined &&
      fromRevisionNumber !== toRevisionNumber &&
      comparableTimelineNumbers.includes(fromRevisionNumber) &&
      comparableTimelineNumbers.includes(toRevisionNumber)
  )

  async function getRevision(
    timelineNumber: number,
    compiledHtml: boolean,
    wikitext: boolean
  ): Promise<boolean> {
    const entry = revisionMap.get(timelineNumber)
    const revisionNumber = entry?.page_revision_number
    if (revisionNumber === undefined || revisionNumber === null) return false
    const requestId = ++revisionRequestId

    const res = await fetch("?/revision", {
      method: "POST",
      headers: SVELTEKIT_ACTION_HEADERS,
      body: JSON.stringify({
        siteId: data.site.site_id,
        pageId: data.page?.page_id,
        revisionNumber,
        compiledHtml,
        wikitext
      })
    }).then((res) => res.text())

    const result = deserialize<
      { res: Optional<PageRevisionModelFiltered> },
      { message: string; code: string; data: Record<string, unknown> }
    >(res)

    if (!active || requestId !== revisionRequestId) return false

    if (result.type === "failure" && result.data?.message) {
      errorPopupState.current = {
        state: true,
        message: result.data.message,
        data: result.data
      }
      return false
    } else if (result.type === "success" && result.data?.res) {
      setRevision(result.data.res)
      revision = result.data.res
      return true
    }

    return false
  }

  async function rollbackRevision(timelineNumber: number, comments?: string) {
    const entry = revisionMap.get(timelineNumber)
    if (entry?.history_kind !== "page") return
    if (!canEditPage) return
    const label = data.internationalization?.["wiki-page-revision-rollback"] ?? "Revert"
    // eslint-disable-next-line no-alert
    if (!globalThis.confirm(`${label} ${entry.revision_number}?`)) return

    const res = await fetch("?/rollback", {
      method: "POST",
      headers: SVELTEKIT_ACTION_HEADERS,
      body: JSON.stringify({
        siteId: data.site.site_id,
        pageId: data.page?.page_id,
        revisionNumber: entry.revision_number,
        lastRevisionId: data.page_revision?.revision_id,
        comments
      })
    }).then((res) => res.text())

    const result = deserialize<
      { res: Optional<CreatePageRevisionOutput> },
      { message: string; code: string; data: Record<string, unknown> }
    >(res)

    if (!active) return

    if (result.type === "failure" && result.data?.message) {
      errorPopupState.current = {
        state: true,
        message: result.data.message,
        data: result.data
      }
    } else if (result.type === "success" && result.data?.res) {
      refreshAll()
    }
  }

  function startEditingRevisionComment(entry: PageHistoryEntry) {
    if (!canEditPage || entry.history_kind !== "page") return
    editingRevisionId = entry.revision_id
    editingComments = entry.comments ?? ""
  }

  function cancelEditingRevisionComment() {
    editingRevisionId = undefined
    editingComments = ""
    editingRevisionSaving = false
  }

  async function saveRevisionComment(entry: PageHistoryEntry) {
    if (!canEditPage || entry.history_kind !== "page" || editingRevisionSaving) return
    editingRevisionSaving = true
    try {
      const res = await fetch("?/revisionEdit", {
        method: "POST",
        headers: SVELTEKIT_ACTION_HEADERS,
        body: JSON.stringify({
          siteId: data.site.site_id,
          pageId: data.page?.page_id,
          revisionId: entry.revision_id,
          comments: editingComments
        })
      }).then((response) => response.text())

      const result = deserialize<
        { res: Optional<PageRevisionModelFiltered> },
        { message: string; code: string; data: Record<string, unknown> }
      >(res)

      if (!active) return

      if (result.type === "failure" && result.data?.message) {
        errorPopupState.current = {
          state: true,
          message: result.data.message,
          data: result.data
        }
      } else if (result.type === "success" && result.data?.res) {
        const updated = result.data.res
        const existing = revisionMap.get(entry.timeline_number)
        if (existing) {
          revisionMap.set(entry.timeline_number, {
            ...existing,
            comments: updated.comments,
            hidden: updated.hidden
          })
        }
        if (revision?.revision_id === entry.revision_id) {
          revision = {
            ...revision,
            comments: updated.comments,
            hidden: updated.hidden
          }
          setRevision(revision)
          setRevisionContext(updated.comments ?? null)
        }
        editingRevisionId = undefined
        editingComments = ""
      }
    } finally {
      if (active) {
        editingRevisionSaving = false
      }
    }
  }

  let canEditPage = $state(false)

  async function fetchEditPermission() {
    const res = await fetch("?/editPermission", {
      method: "POST",
      headers: SVELTEKIT_ACTION_HEADERS,
      body: JSON.stringify({})
    }).then((res) => res.text())

    const result = deserialize<
      { res: { can_edit: boolean } },
      { message: string; code: string; data: Record<string, unknown> }
    >(res)

    if (!active) return
    canEditPage = result.type === "success" && result.data?.res?.can_edit === true
  }

  $effect(() => {
    fetchHistory()
  })

  $effect(() => {
    void fetchEditPermission()
  })
</script>

{#if pageLayoutContext.current === Layout.WIKIDOT}
  <h1 id="wikidot-history-heading" class="page-revision-header">
    {data.internationalization?.["wiki-page-revision-history"]}
  </h1>
  <form id="history-form-1">
    <table class="form">
      <tbody>
        <tr>
          <td>
            {historyInternationalization(
              "wiki-page-revision-filter.show",
              "Show page changes:"
            )}
          </td>
          <td>
            <label for="rev-type-all">
              <input
                class="checkbox"
                type="checkbox"
                id="rev-type-all"
                bind:checked={filterAll}
              />&nbsp;{historyInternationalization(
                "wiki-page-revision-filter.all",
                "ALL"
              )}
            </label><br />
            <label for="rev-type-source">
              <input
                class="checkbox"
                type="checkbox"
                id="rev-type-source"
                bind:checked={filterSource}
              />&nbsp;{historyInternationalization(
                "wiki-page-revision-filter.source",
                "source changes"
              )}
            </label><br />
            <label for="rev-type-title">
              <input
                class="checkbox"
                type="checkbox"
                id="rev-type-title"
                bind:checked={filterTitle}
              />&nbsp;{historyInternationalization(
                "wiki-page-revision-filter.title",
                "title changes"
              )}
            </label><br />
            <label for="rev-type-move">
              <input
                class="checkbox"
                type="checkbox"
                id="rev-type-move"
                bind:checked={filterMove}
              />&nbsp;{historyInternationalization(
                "wiki-page-revision-filter.move",
                "page name changes"
              )}
            </label><br />
            <label for="rev-type-tags">
              <input
                class="checkbox"
                type="checkbox"
                id="rev-type-tags"
                bind:checked={filterTags}
              />&nbsp;{historyInternationalization(
                "wiki-page-revision-filter.tags",
                "tags changes"
              )}
            </label><br />
            <label for="rev-type-meta">
              <input
                class="checkbox"
                type="checkbox"
                id="rev-type-meta"
                bind:checked={filterMeta}
              />&nbsp;{historyInternationalization(
                "wiki-page-revision-filter.meta",
                "metadata changes"
              )}
            </label><br />
            <label for="rev-type-files">
              <input
                class="checkbox"
                type="checkbox"
                id="rev-type-files"
                bind:checked={filterFiles}
              />&nbsp;{historyInternationalization(
                "wiki-page-revision-filter.files",
                "files changes"
              )}
            </label>
          </td>
        </tr>
        <tr>
          <td>
            {historyInternationalization(
              "wiki-page-revision-perpage",
              "Revisions per page:"
            )}
          </td>
          <td>
            <select id="h-perpage" bind:value={historyPerPage}>
              {#each HISTORY_PER_PAGE_OPTIONS as perPageOption (perPageOption)}
                <option value={perPageOption}>{perPageOption}</option>
              {/each}
            </select>
          </td>
        </tr>
      </tbody>
    </table>
    <div class="buttons">
      <input
        type="button"
        class="btn btn-default btn-sm"
        value={historyInternationalization(
          "wiki-page-revision-update-list",
          "Update list"
        )}
        onclick={updateHistoryList}
      />
      <input
        type="button"
        class="btn btn-default btn-sm"
        value={historyInternationalization(
          "wiki-page-revision-compare-versions",
          "Compare versions"
        )}
        name="compare"
        id="history-compare-button"
        onclick={fetchRevisionDiff}
      />
    </div>
  </form>
  <!-- the scrollable revision list must be keyboard focusable -->
  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <div
    id="revision-list"
    class="revision-list"
    role="region"
    aria-labelledby="wikidot-history-heading"
    tabindex="0"
  >
    {#if historyTotalPages > 1}
      {const pagerPrev = $derived(historyPager.prev)}
      {const pagerNext = $derived(historyPager.next)}
      <div class="pager">
        <span class="pager-no">{historyPager.label}</span>
        {#if pagerPrev !== null}
          <!-- svelte-ignore a11y_invalid_attribute -->
          <span class="target">
            <a href="javascript:;" onclick={() => updateHistoryPage(pagerPrev)}>
              &laquo; {historyInternationalization(
                "wiki-page-revision-pager.previous",
                "previous"
              )}
            </a>
          </span>
        {/if}
        {#each historyPager.numbers as segment (segment.kind === "dots" ? "dots" : segment.page)}
          {#if segment.kind === "dots"}
            <span class="dots">...</span>
          {:else if segment.current}
            <span class="current">{segment.page}</span>
          {:else}
            <!-- svelte-ignore a11y_invalid_attribute -->
            <span class="target">
              <a href="javascript:;" onclick={() => updateHistoryPage(segment.page ?? 1)}>
                {segment.page}
              </a>
            </span>
          {/if}
        {/each}
        {#if historyPager.trailingDots}
          <span class="dots">...</span>
        {/if}
        {#if pagerNext !== null}
          <!-- svelte-ignore a11y_invalid_attribute -->
          <span class="target">
            <a href="javascript:;" onclick={() => updateHistoryPage(pagerNext)}>
              {historyInternationalization("wiki-page-revision-pager.next", "next")} &raquo;
            </a>
          </span>
        {/if}
      </div>
    {/if}
    <table class="page-history">
      <tbody>
        <tr>
          {#each wikidotHistoryHeaders(data.site.locale) as heading, index (index)}
            <td>{heading || " "}</td>
          {/each}
        </tr>
        <!-- Here we sort the list in descending order. Entries keep their
             global timeline numbers so numbering stays continuous across
             filter pages. -->
        {#each visibleHistoryEntries as revisionItem (revisionItem.timeline_number)}
          {const date = $derived(wikidotRevisionDate(revisionItem.created_at))}
          <tr id={`revision-row-${revisionItem.history_row_id}`}>
            <td>{revisionItem.timeline_number + 1}.</td>
            <td style:width="5em">
              <input
                id={revisionItem.history_row_id}
                type="radio"
                name="from"
                value={revisionItem.revision_id}
                checked={revisionItem.timeline_number === fromRevisionNumber}
                disabled={!isComparableHistoryRevision(revisionItem)}
                title={isComparableHistoryRevision(revisionItem)
                  ? ""
                  : compareUnavailableLabel()}
                aria-label={`${data.internationalization?.["wiki-page-revision-diff.from"]}: ${revisionItem.timeline_number + 1}`}
                onchange={() => {
                  fromRevisionNumber = revisionItem.timeline_number
                  clearRevisionDiff()
                }}
              />
              <input
                id={revisionItem.history_row_id}
                type="radio"
                name="to"
                value={revisionItem.revision_id}
                checked={revisionItem.timeline_number === toRevisionNumber}
                disabled={!isComparableHistoryRevision(revisionItem)}
                title={isComparableHistoryRevision(revisionItem)
                  ? ""
                  : compareUnavailableLabel()}
                aria-label={`${data.internationalization?.["wiki-page-revision-diff.to"]}: ${revisionItem.timeline_number + 1}`}
                onchange={() => {
                  toRevisionNumber = revisionItem.timeline_number
                  clearRevisionDiff()
                }}
              />
            </td>
            <td>
              {#each wikidotRevisionFlags(revisionItem, data.site.locale) as flag (flag.code)}
                <span class="spantip" title={flag.title}>{flag.code}</span>
              {/each}
            </td>
            <td style:width="5em" class="optionstd">
              <!-- svelte-ignore a11y_invalid_attribute -->
              {#if revisionItem.history_kind === "file" && (revisionItem.page_revision_number === null || revisionItem.page_revision_number === undefined)}
                <span
                  class="revision-view-unavailable"
                  aria-label={revisionUnavailableLabel()}
                  title={revisionUnavailableLabel()}
                >
                  {revisionUnavailableLabel()}
                </span>
              {:else}
                <a
                  href="javascript:;"
                  title={wikidotHistoryActionTitles(data.site.locale).view}
                  onclick={async (event) => {
                    event.stopPropagation()
                    if (!(await getRevision(revisionItem.timeline_number, true, false))) {
                      return
                    }
                    if (!active) return
                    setRevisionContext(revisionItem.comments ?? null)
                    setShowRevision(true)
                    showRevisionSource = false
                  }}
                >
                  V
                </a>
              {/if}
              <!-- svelte-ignore a11y_invalid_attribute -->
              <a
                href="javascript:;"
                title={wikidotHistoryActionTitles(data.site.locale).source}
                onclick={async (event) => {
                  event.stopPropagation()
                  if (
                    !(await getRevision(revisionItem.timeline_number, false, true)) ||
                    !active
                  ) {
                    return
                  }
                  setShowRevision(false)
                  showRevisionSource = true
                }}
              >
                S
              </a>
              {#if canEditPage && revisionItem.history_kind === "page" && revisionItem.timeline_number < latestRevisionNumber}
                <!-- svelte-ignore a11y_invalid_attribute -->
                <a
                  href="javascript:;"
                  title={wikidotHistoryActionTitles(data.site.locale).rollback}
                  onclick={(event) => {
                    event.stopPropagation()
                    rollbackRevision(revisionItem.timeline_number)
                  }}
                >
                  R
                </a>
              {/if}
              {#if canEditPage && revisionItem.history_kind === "page"}
                <!-- svelte-ignore a11y_invalid_attribute -->
                <a
                  href="javascript:;"
                  class="revision-edit-comment-trigger"
                  title={historyInternationalization(
                    "wiki-page-revision-edit-comment",
                    "Edit comment"
                  )}
                  onclick={(event) => {
                    event.stopPropagation()
                    startEditingRevisionComment(revisionItem)
                  }}
                >
                  E
                </a>
              {/if}
            </td>
            <td style:width="15em">
              <WikidotRevisionAuthor
                author={revisionItem.author}
                userId={revisionItem.user_id}
              />
            </td>
            <td style:padding="0 0.5em" style:width="7em">
              {#if date}<span class={date.className}>{date.text}</span>{/if}
            </td>
            <td style:font-size="90%">
              {#if editingRevisionId === revisionItem.revision_id}
                <form
                  class="revision-comment-edit-form"
                  onsubmit={(event) => {
                    event.preventDefault()
                    void saveRevisionComment(revisionItem)
                  }}
                >
                  <input
                    type="text"
                    class="revision-comment-edit-input"
                    aria-label={historyInternationalization(
                      "wiki-page-revision-edit-comment",
                      "Edit comment"
                    )}
                    placeholder={data.internationalization?.[
                      "wiki-page-revision-comments"
                    ]}
                    bind:value={editingComments}
                    disabled={editingRevisionSaving}
                  />
                  <button
                    type="submit"
                    class="btn btn-default btn-sm revision-comment-edit-save"
                    disabled={editingRevisionSaving}
                  >
                    {historyInternationalization("save", "Save")}
                  </button>
                  <button
                    type="button"
                    class="btn btn-default btn-sm revision-comment-edit-cancel"
                    disabled={editingRevisionSaving}
                    onclick={cancelEditingRevisionComment}
                  >
                    {historyInternationalization("cancel", "Cancel")}
                  </button>
                </form>
              {:else}
                {revisionItem.comments}
                {const tagDelta = $derived(
                  historyTagDeltas.get(revisionItem.history_row_id)
                )}
                {#if tagDelta && (tagDelta.added.length > 0 || tagDelta.removed.length > 0)}
                  <div class="revision-tag-changes">
                    <span class="revision-tag-changes-label">
                      {tagDelta.createdWithTags ? "Created with tags:" : "Tags:"}
                    </span>
                    {#each tagDelta.added as tag (tag)}
                      <span class="revision-tag-delta revision-tag-delta--added">
                        +{tag}
                      </span>
                    {/each}
                    {#each tagDelta.removed as tag (tag)}
                      <span class="revision-tag-delta revision-tag-delta--removed">
                        -{tag}
                      </span>
                    {/each}
                  </div>
                {/if}
              {/if}
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>

  {#if showRevisionSource}
    <div id="history-subarea">
      {@html wikidotRevisionSourceHtml(revision?.wikitext ?? "")}
    </div>
  {/if}
{:else}
  <h2 class="page-revision-header">
    {data.internationalization?.["wiki-page-revision-history"]}
  </h2>
  <div class="revision-list">
    <div class="revision-header">
      <div class="revision-attribute action"></div>
      <div class="revision-attribute revision-number">
        {data.internationalization?.["wiki-page-revision-number"]}
      </div>
      <div class="revision-attribute revision-type">
        {data.internationalization?.["wiki-page-revision-type"]}
      </div>
      <div class="revision-attribute created-at">
        {data.internationalization?.["wiki-page-revision-created-at"]}
      </div>
      <div class="revision-attribute user">
        {data.internationalization?.["wiki-page-revision-user"]}
      </div>
      <div class="revision-attribute comments">
        {data.internationalization?.["wiki-page-revision-comments"]}
      </div>
    </div>
    <!-- Here we sort the list in descending order. -->
    {#each [...revisionMap].sort((a, b) => b[0] - a[0]) as [, revisionItem] (revisionItem.timeline_number)}
      <div class="revision-row" data-id={revisionItem.history_row_id}>
        <div class="revision-attribute action">
          {#if ["create", "regular"].includes(revisionItem.revision_type)}
            {#if revisionItem.history_kind === "page"}
              <button
                class="action-button view-revision clickable"
                onclick={async (event) => {
                  event.stopPropagation()
                  if (
                    !(await getRevision(revisionItem.timeline_number, true, false)) ||
                    !active
                  ) {
                    return
                  }
                  setRevisionContext(revisionItem.comments ?? null)
                  setShowRevision(true)
                  showRevisionSource = false
                }}
                type="button"
              >
                {data.internationalization?.view}
              </button>
              <button
                class="action-button view-revision-source clickable"
                onclick={async (event) => {
                  event.stopPropagation()
                  if (
                    !(await getRevision(revisionItem.timeline_number, false, true)) ||
                    !active
                  ) {
                    return
                  }
                  setShowRevision(false)
                  showRevisionSource = true
                }}
                type="button"
              >
                {data.internationalization?.["wiki-page-view-source"]}
              </button>
              {#if canEditPage}
                <button
                  class="action-button revision-rollback clickable"
                  onclick={(event) => {
                    event.stopPropagation()
                    rollbackRevision(revisionItem.timeline_number)
                  }}
                  type="button"
                >
                  {data.internationalization?.["wiki-page-revision-rollback"]}
                </button>
              {/if}
            {/if}
          {/if}
          {#if canEditPage && revisionItem.history_kind === "page"}
            <button
              class="action-button revision-edit-comment clickable"
              onclick={(event) => {
                event.stopPropagation()
                startEditingRevisionComment(revisionItem)
              }}
              type="button"
            >
              {historyInternationalization(
                "wiki-page-revision-edit-comment",
                "Edit comment"
              )}
            </button>
          {/if}
        </div>
        <div class="revision-attribute revision-number">
          {revisionItem.revision_number}
        </div>
        <div class="revision-attribute revision-type">
          {revisionTypeLabel(revisionItem)}
        </div>
        <div class="revision-attribute created-at">
          {new Date(revisionItem.created_at).toLocaleString()}
        </div>
        <div class="revision-attribute user">
          <RevisionAuthor author={revisionItem.author} />
        </div>
        <div class="revision-attribute comments">
          {#if editingRevisionId === revisionItem.revision_id}
            <form
              class="revision-comment-edit-form"
              onsubmit={(event) => {
                event.preventDefault()
                void saveRevisionComment(revisionItem)
              }}
            >
              <input
                type="text"
                class="revision-comment-edit-input"
                aria-label={historyInternationalization(
                  "wiki-page-revision-edit-comment",
                  "Edit comment"
                )}
                placeholder={data.internationalization?.["wiki-page-revision-comments"]}
                bind:value={editingComments}
                disabled={editingRevisionSaving}
              />
              <button
                type="submit"
                class="action-button clickable revision-comment-edit-save"
                disabled={editingRevisionSaving}
              >
                {historyInternationalization("save", "Save")}
              </button>
              <button
                type="button"
                class="action-button clickable revision-comment-edit-cancel"
                disabled={editingRevisionSaving}
                onclick={cancelEditingRevisionComment}
              >
                {historyInternationalization("cancel", "Cancel")}
              </button>
            </form>
          {:else}
            {revisionItem.comments}
            {const tagDelta = $derived(historyTagDeltas.get(revisionItem.history_row_id))}
            {#if tagDelta && (tagDelta.added.length > 0 || tagDelta.removed.length > 0)}
              <div class="revision-tag-changes">
                <span class="revision-tag-changes-label">
                  {tagDelta.createdWithTags ? "Created with tags:" : "Tags:"}
                </span>
                {#each tagDelta.added as tag (tag)}
                  <span class="revision-tag-delta revision-tag-delta--added">+{tag}</span>
                {/each}
                {#each tagDelta.removed as tag (tag)}
                  <span class="revision-tag-delta revision-tag-delta--removed">
                    -{tag}
                  </span>
                {/each}
              </div>
            {/if}
          {/if}
        </div>
      </div>
    {/each}
  </div>

  {#if showRevisionSource}
    <PageSourceView source={revision?.wikitext ?? ""} />
  {/if}
{/if}

{#if revisionMap.size >= 2}
  <section class="revision-diff-panel" aria-labelledby="revision-diff-heading">
    <h2 id="revision-diff-heading">
      {data.internationalization?.["wiki-page-revision-diff"]}
    </h2>
    <div class="revision-diff-controls">
      <label for="revision-diff-from">
        {data.internationalization?.["wiki-page-revision-diff.from"]}
      </label>
      <select
        id="revision-diff-from"
        onchange={clearRevisionDiff}
        bind:value={fromRevisionNumber}
      >
        {#each comparableTimelineNumbers as revisionNumber (revisionNumber)}
          <option value={revisionNumber}>{revisionNumber + 1}</option>
        {/each}
      </select>
      <label for="revision-diff-to">
        {data.internationalization?.["wiki-page-revision-diff.to"]}
      </label>
      <select
        id="revision-diff-to"
        onchange={clearRevisionDiff}
        bind:value={toRevisionNumber}
      >
        {#each comparableTimelineNumbers as revisionNumber (revisionNumber)}
          <option value={revisionNumber}>{revisionNumber + 1}</option>
        {/each}
      </select>
      <button class="action-button clickable" onclick={swapRevisionDiff} type="button">
        {data.internationalization?.["wiki-page-revision-diff.swap"]}
      </button>
      <button
        bind:this={revisionDiffCompareButton}
        class="action-button clickable"
        disabled={revisionDiffLoading || !comparePairValid}
        onclick={fetchRevisionDiff}
        type="button"
      >
        {revisionDiffLoading
          ? data.internationalization?.["wiki-page-revision-diff.loading"]
          : data.internationalization?.["wiki-page-revision-diff.compare"]}
      </button>
      {#if revisionDiffHasCollapsibleGaps}
        <button
          class="action-button clickable revision-diff-mode"
          onclick={toggleRevisionDiffMode}
          type="button"
        >
          {revisionDiffMode === "full"
            ? data.internationalization?.["wiki-page-revision-diff.show-changes-only"]
            : data.internationalization?.["wiki-page-revision-diff.show-full"]}
        </button>
      {/if}
    </div>
    {#if !comparePairValid}
      <p class="revision-diff-unavailable">{compareUnavailableLabel()}</p>
    {/if}
    {#if revisionDiff}
      {#if revisionDiff.lines.length === 0}
        <p>{data.internationalization?.["wiki-page-revision-diff.no-changes"]}</p>
      {:else}
        <pre
          class="revision-diff"
          aria-live="polite">{#each revisionDiffView as segment (segment.type === "gap" ? `gap-${segment.start}` : `line-${segment.index}`)}{#if segment.type === "gap"}<span
                class="revision-diff-gap"
                ><button
                  class="revision-diff-gap-expand clickable"
                  onclick={() => expandRevisionDiffGap(segment.start)}
                  type="button"
                  >{revisionDiffGapLabel(segment.end - segment.start)}</button
                >&#10;</span
              >{:else}{const line = $derived(revisionDiff.lines[segment.index])}<span
                class={[
                  "revision-diff-line",
                  {
                    added: line.kind === "added",
                    removed: line.kind === "removed",
                    unchanged: line.kind === "unchanged"
                  }
                ]}
                >{line.kind === "added"
                  ? "+"
                  : line.kind === "removed"
                    ? "-"
                    : " "}{line.text}&#10;</span
              >{/if}{/each}</pre>
      {/if}
    {/if}
  </section>
{/if}

<style lang="scss">
  .revision-list {
    max-width: 100%;
  }

  #revision-list {
    box-sizing: border-box;
    width: 100%;
    min-width: 0;
    max-width: 100%;
    overflow-x: auto;
    overscroll-behavior-x: contain;
  }

  .revision-diff-panel {
    margin-top: 1rem;
  }

  .revision-comment-edit-form {
    display: flex;
    flex-wrap: wrap;
    gap: 0.35rem;
    align-items: center;
  }

  .revision-tag-changes {
    display: flex;
    flex-wrap: wrap;
    gap: 0.25rem;
    align-items: center;
    margin-top: 0.2rem;
    font-size: 0.85em;
  }

  .revision-tag-changes-label {
    font-weight: 600;
    color: #555;
  }

  .revision-tag-delta {
    display: inline-block;
    padding: 0.05rem 0.35rem;
    font-family: monospace;
    border-radius: 3px;
  }

  .revision-tag-delta--added {
    color: #137333;
    background-color: #e6f4ea;
  }

  .revision-tag-delta--removed {
    color: #c5221f;
    text-decoration: line-through;
    background-color: #fce8e6;
  }

  .revision-comment-edit-input {
    flex: 1 1 12rem;
    min-width: 12rem;
  }

  .revision-diff-unavailable {
    margin-top: 0.5rem;
  }

  .revision-diff-controls {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    align-items: center;
  }

  .revision-diff {
    box-sizing: border-box;
    width: 100%;
    min-width: 0;
    max-width: 100%;
    padding: 0.75rem;
    margin-top: 0.75rem;
    overflow: auto;
    word-break: normal;
    overflow-wrap: anywhere !important;
    white-space: pre-wrap !important;

    .revision-diff-line {
      display: block;
    }

    .revision-diff-gap {
      display: block;
    }

    .revision-diff-gap-expand {
      padding: 0 0.5em;
      font: inherit;
      color: inherit;
      cursor: pointer;
      background: rgb(240 240 240);
      border: 1px solid rgb(190 190 190);
      border-radius: 0.25em;
    }

    .added {
      background: rgb(220 255 220);
    }

    .removed {
      background: rgb(255 225 225);
    }
  }

  :global(#action-area pre.revision-diff > .revision-diff-line) {
    box-sizing: border-box;
    max-width: 100%;
    overflow-wrap: anywhere !important;
    white-space: pre-wrap !important;
  }

  :global(#action-area .revision-diff .revision-diff-line.added) {
    color: #173421 !important;
    background-color: rgb(220 255 220) !important;
  }

  :global(#action-area .revision-diff .revision-diff-line.removed) {
    color: #4a2020 !important;
    background-color: rgb(255 225 225) !important;
  }
</style>
