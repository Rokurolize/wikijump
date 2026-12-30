<script lang="ts">
  import { fromAction } from "svelte/attachments"
  import { goto } from "$app/navigation"
  import { errorPopupState } from "$lib/layout/stores.svelte"
  import { toast } from "$lib/component/scripts/toasts.svelte"
  import { getPageLayoutContext } from "$lib/layout/page-layout-context"
  import { Layout } from "$lib/types"
  import { resolveWikidotPageRoute } from "$lib/wikidot/page-route"
  import { focusAfterNavigation } from "$lib/util/editor-focus"
  import {
    currentEditFailureMessage,
    currentEditorLabels,
    formatEditorLabel
  } from "$lib/wikidot/editor-labels-client"
  import { classifyEditLeaseSaveError } from "$lib/wikidot/wikidot-edit-lease.js"
  import { canceledPageRoute, savedPageRoute } from "$lib/wikidot/page-save-navigation"
  import { defaultPageTitleFromSlug } from "$lib/wikidot/wikidot-page-title"
  import { formatPageSourceLength } from "$lib/wikidot/editor-source-length"
  import {
    DEFAULT_PAGE_SAVE_TIMEOUT_MS,
    PageSaveController
  } from "$lib/page-save-controller"
  import { findInsecureHttpAssetUrls } from "$lib/insecure-http-assets"
  import { superForm } from "sveltekit-superforms"
  import { onDestroy, onMount, untrack } from "svelte"

  import EditorPropertiesPanel from "$lib/component/EditorPropertiesPanel.svelte"
  import PageLockStatus from "$lib/component/PageLockStatus.svelte"
  import WikitextEditor from "$lib/component/WikitextEditor.svelte"
  import WikitextPreviewPane from "$lib/component/WikitextPreviewPane.svelte"
  import {
    classifyPropertyActionError,
    diffParents,
    firstPropertyError,
    hasPropertyErrors,
    IDLE_PROPERTIES_REPORT,
    parentReportMessage,
    splitSpaceSeparated,
    validateProperties
  } from "$lib/wikidot/editor-properties"

  import DataFormEditor from "./DataFormEditor.svelte"
  import EditDraftDialog from "./EditDraftDialog.svelte"
  import EditLeaseDialog from "./EditLeaseDialog.svelte"
  import {
    createPageDraftEditLeaseSession,
    discardPageDraft,
    getPageDraft,
    startEditLeaseTimers,
    synchronizePageDraft
  } from "./edit-lease-client"

  import type { ParentChange, PropertiesReport } from "$lib/wikidot/editor-properties"
  import type { EditLeaseConflict } from "$lib/wikidot/wikidot-edit-lease.js"
  import type { PageDraftContent, PageDraftPayload } from "./edit-lease-client"
  import type { PageProps } from "./$types"

  let { data, params }: PageProps = $props()
  const pageLayoutContext = getPageLayoutContext()
  const labels = $derived(currentEditorLabels())
  let announcement = $state("")

  const leaseRequired = untrack(
    () => typeof data.page?.page_id === "number" && data.page.page_id > 0
  )
  let activeDraftPayload: PageDraftPayload | null = null
  const pageDraftPayload = (): PageDraftPayload =>
    activeDraftPayload ?? {
      ...(typeof data.page?.page_id === "number" && data.page.page_id > 0
        ? { pageId: data.page.page_id }
        : {}),
      title: $form.title ?? "",
      wikitext: $form.wikitext ?? "",
      comments: $form.comments ?? ""
    }
  const leaseSession = createPageDraftEditLeaseSession(pageDraftPayload)
  let leaseSnapshot = $state<{
    status: string
    conflicts: EditLeaseConflict[]
    seconds: number
    superseded: boolean
  }>({
    status: "idle",
    conflicts: [],
    seconds: 0,
    superseded: false
  })
  let leaseDialog = $state<"page_changed" | "other_locks" | null>(null)
  let stopLeaseTimers: (() => void) | undefined
  let stopDraftInterval: (() => void) | undefined
  let draftDialog = $state<PageDraftContent | null>(null)
  let draftCheckState = $state<"idle" | "checking" | "ready" | "error">("idle")
  let draftSyncError = $state<string | null>(null)
  let draftActionBusy = $state(false)
  let draftBaselineFingerprint: string | null = null
  let initialDraftFingerprint: string | null = null
  let filterOverrideAvailable = $state(false)
  let bypassFilter = $state(false)
  let draftSyncInFlight = false
  let draftDebounce: ReturnType<typeof setTimeout> | undefined
  const draftsEnabled = untrack(() => !data.data_form)

  let initialParents = $state<string[]>([])
  let parentReady = $state(false)
  let canMoveParent = $state(false)
  let propertiesReport = $state<PropertiesReport>({ ...IDLE_PROPERTIES_REPORT })
  let pendingParentChange: ParentChange | null = null
  let saveRedirectEffective = $state(false)
  let parentResultResolve: ((applied: boolean) => void) | null = null
  type ThemeKind = "inherit" | "built_in" | "external" | "custom"
  let themeType = $state<ThemeKind>(untrack(() => data.page?.theme_kind ?? "inherit"))
  let themeBuiltinId = $state(untrack(() => data.page?.theme_builtin_id ?? 1))
  let themeExternalUrl = $state(untrack(() => data.page?.theme_external_url ?? ""))
  let themeCustomCss = $state(untrack(() => data.page?.theme_custom_css ?? ""))
  let themeReport = $state("")
  let themeSaving = $state(false)

  const currentLayoutLabel = untrack(() => {
    const layout = data.page?.layout
    if (!layout) {
      return data.internationalization?.["wiki-page-layout.default"] ?? "Default"
    }
    return data.internationalization?.[`wiki-page-layout.${layout}`] ?? String(layout)
  })

  const syncLease = () => {
    leaseSnapshot = {
      status: leaseSession.status,
      conflicts: leaseSession.conflictRows(),
      seconds: leaseSession.secondsRemaining(),
      superseded: leaseSession.status === "superseded"
    }
    if (leaseSession.status === "held") void ensureDraftChecked()
  }

  const draftFingerprint = (payload: PageDraftPayload = pageDraftPayload()) =>
    JSON.stringify(payload)

  const canSynchronizeDraft = () =>
    draftsEnabled &&
    draftCheckState === "ready" &&
    draftDialog === null &&
    (!leaseRequired || leaseSession.status === "held")

  async function ensureDraftChecked() {
    if (!draftsEnabled || draftCheckState !== "idle") return
    if (leaseRequired && leaseSession.status !== "held") return
    draftCheckState = "checking"
    try {
      const draft = (await getPageDraft(data.page?.page_id)) as PageDraftContent | null
      if (draft) {
        draftDialog = draft
      } else {
        draftBaselineFingerprint = initialDraftFingerprint
      }
      draftCheckState = "ready"
    } catch (error) {
      draftSyncError = currentEditFailureMessage(error, labels.draftCheckError)
      draftCheckState = "error"
    }
  }

  async function synchronizeDraft(force = false): Promise<boolean> {
    if (!canSynchronizeDraft() || draftSyncInFlight) return false
    const payload = { ...pageDraftPayload() }
    const fingerprint = draftFingerprint(payload)
    if (!force && fingerprint === draftBaselineFingerprint) return true
    draftSyncInFlight = true
    activeDraftPayload = payload
    try {
      let synchronized = false
      if (leaseRequired) {
        synchronized = await leaseSession.renew()
        if (!synchronized) {
          const error = leaseSession.lastRenewError as {
            code?: unknown
          } | null
          if (error?.code !== 4304) {
            draftSyncError = currentEditFailureMessage(error, labels.draftSyncFailure)
          }
        }
      } else {
        await synchronizePageDraft(payload)
        synchronized = true
      }
      if (synchronized) {
        draftBaselineFingerprint = fingerprint
        draftSyncError = null
      }
      return synchronized
    } catch (error) {
      draftSyncError = currentEditFailureMessage(error, labels.draftSyncFailure)
      return false
    } finally {
      activeDraftPayload = null
      draftSyncInFlight = false
    }
  }

  const restoreDraft = () => {
    const draft = draftDialog
    if (!draft) return
    $form.title = draft.title
    $form.wikitext = draft.wikitext
    $form.comments = draft.comments
    draftDialog = null
    draftBaselineFingerprint = draftFingerprint({
      ...(typeof data.page?.page_id === "number" && data.page.page_id > 0
        ? { pageId: data.page.page_id }
        : {}),
      title: draft.title,
      wikitext: draft.wikitext,
      comments: draft.comments
    })
    draftSyncError = null
    announcement = labels.draftRestored
  }

  const discardDraft = async () => {
    if (draftActionBusy) return
    draftActionBusy = true
    try {
      await discardPageDraft(data.page?.page_id)
      draftDialog = null
      draftBaselineFingerprint = initialDraftFingerprint
      draftSyncError = null
      announcement = labels.draftDiscarded
    } catch (error) {
      draftSyncError = currentEditFailureMessage(error, labels.draftDiscardFailure)
    } finally {
      draftActionBusy = false
    }
  }

  function cancelEdit() {
    void leaseSession.close()
    void goto(
      resolveWikidotPageRoute(
        canceledPageRoute(params.slug, {
          noRender: data.options.no_render,
          noRedirect: data.options.no_redirect
        })
      ),
      {
        reset: false
      }
    ).then(focusAfterNavigation)
  }

  const reopenLease = async (reopen: () => Promise<unknown>) => {
    try {
      await reopen()
    } catch (error) {
      errorPopupState.current = {
        state: true,
        message: currentEditFailureMessage(error),
        data: null
      }
    }
    syncLease()
  }

  const forceLease = () => reopenLease(() => leaseSession.forceOpen())

  const reacquireLease = () => {
    leaseDialog = null
    return reopenLease(() => leaseSession.reopen())
  }

  const reloadEditor = async () => {
    leaseDialog = null
    await leaseSession.close()
    window.location.reload()
  }

  const copyEditorText = () => {
    void navigator.clipboard?.writeText($form.wikitext)
  }

  onMount(() => {
    const interval = setInterval(() => {
      void synchronizeDraft()
    }, 15000)
    stopDraftInterval = () => clearInterval(interval)
    if (!leaseRequired) {
      void ensureDraftChecked()
      return
    }
    stopLeaseTimers = startEditLeaseTimers(leaseSession, syncLease, () =>
      synchronizeDraft(true)
    )
    void (async () => {
      try {
        const opening = leaseSession.open("page", undefined)
        syncLease()
        await opening
      } catch (error) {
        errorPopupState.current = {
          state: true,
          message: currentEditFailureMessage(error),
          data: null
        }
        cancelEdit()
        return
      }
      syncLease()
    })()
  })

  onDestroy(() => {
    stopLeaseTimers?.()
    stopDraftInterval?.()
    clearTimeout(draftDebounce)
    saveController.destroy()
    void leaseSession.close()
  })

  const saveController = new PageSaveController(DEFAULT_PAGE_SAVE_TIMEOUT_MS)
  let saveInFlight = $state(false)
  let saveCancelNotice = $state<string | null>(null)
  let wikitextEditor:
    | {
        requestSaveGuard: (continuation: () => void) => Promise<boolean>
        wasResumed: () => boolean
      }
    | undefined

  function cancelInFlightSave() {
    if (!saveController.cancel()) return
    saveInFlight = false
    saveCancelNotice = "Page save cancelled. Your edits are still in the editor."
    propertiesReport = {
      state: "failed",
      step: "content",
      message: saveCancelNotice
    }
  }

  const { form, enhance } = superForm(
    untrack(() => data.forms.pageEditForm),
    {
      dataType: "json",
      onSubmit: async ({ jsonData, cancel }) => {
        saveCancelNotice = null
        const errors = propertiesErrors
        if (hasPropertyErrors(errors)) {
          propertiesReport = {
            state: "invalid",
            message: firstPropertyError(errors) ?? labels.checkProperties
          }
          cancel()
          return
        }

        saveInFlight = true
        saveController.start({
          onTimeout: () => {
            saveInFlight = false
            saveCancelNotice =
              "Page save timed out due to a network issue. Your edits are still in the editor."
            propertiesReport = {
              state: "failed",
              step: "content",
              message: saveCancelNotice
            }
          }
        })

        const fields = leaseRequired ? leaseSession.saveFields() : undefined
        const nextParents = splitSpaceSeparated($form.parent ?? "")
        const change = diffParents(initialParents, nextParents)
        pendingParentChange = change.add.length || change.remove.length ? change : null
        propertiesReport = {
          state: "saving",
          step: pendingParentChange ? "parent" : "content",
          message: pendingParentChange
            ? labels.saveContentAndParent
            : labels.saveProperties
        }
        const submitForm = {
          ...$form,
          ...(bypassFilter ? { bypassFilter: true } : {}),
          siteId: data.site.site_id,
          pageId: data.page?.page_id,
          lastRevisionId: fields
            ? fields.lastRevisionId
            : data.page_revision?.revision_id,
          ...(fields
            ? {
                lockId: fields.lockId,
                "lockSecret": fields.lockSecret,
                leaseMode: fields.mode,
                sectionIndex: fields.sectionIndex ?? null
              }
            : {})
        }
        const allowed =
          (await wikitextEditor?.requestSaveGuard(() => jsonData(submitForm))) ?? true
        if (allowed) jsonData(submitForm)
        else if (!wikitextEditor?.wasResumed()) cancel()
      },
      onResult: async ({ result, cancel }) => {
        saveController.finish("completed")
        saveInFlight = false
        if (result.type === "success" && result.data) {
          cancel()
          filterOverrideAvailable = false
          bypassFilter = false
          if (leaseRequired) {
            leaseSession.noteSaveSucceeded(result.data.res)
            syncLease()
          }
          if (pendingParentChange) {
            propertiesReport = {
              state: "saving",
              step: "parent",
              message: labels.saveParent
            }
            const applied = await runParentMutation()
            if (!applied) return
          }
          const contentFlags = Array.isArray(result.data.res?.content_flags)
            ? result.data.res.content_flags
            : []
          for (const flag of contentFlags) {
            toast(
              "warning",
              typeof flag?.public_reason === "string" && flag.public_reason !== ""
                ? flag.public_reason
                : labels.contentFlagWarning
            )
          }
          saveRedirectEffective = result.data.redirectEffective === true
          announcement = labels.saveResult
          void goto(
            resolveWikidotPageRoute(
              savedPageRoute(params.slug, saveRedirectEffective, params.extra)
            ),
            {
              reset: false
            }
          ).then(focusAfterNavigation)
        }
        if (result.type === "failure" && result.data) {
          if ((result.data as { code?: number }).code === 5100) {
            filterOverrideAvailable = true
          }
          const kind = leaseRequired
            ? classifyEditLeaseSaveError((result.data as { code?: number }).code)
            : null
          if (kind) {
            leaseSession.noteSaveRejected(kind)
            leaseDialog = kind
            syncLease()
            return
          }
          propertiesReport = {
            state: "failed",
            step: "content",
            message: parentReportMessage(
              false,
              classifyPropertyActionError(
                { ...result.data, status: result.status },
                "content"
              )
            )
          }
          errorPopupState.current = {
            state: true,
            message: currentEditFailureMessage({ ...result.data, status: result.status }),
            data: result.data.data
          }
        }
      },
      onError: () => {
        saveController.finish("error")
        saveInFlight = false
        saveCancelNotice =
          "Page save failed due to a network error. Your edits are still in the editor."
        propertiesReport = {
          state: "failed",
          step: "content",
          message: saveCancelNotice
        }
      }
    }
  )

  const insecureHttpAssets = $derived(findInsecureHttpAssetUrls($form.wikitext ?? ""))

  const { submit: submitParentForm, enhance: parentEnhance } = superForm(
    untrack(() => data.forms.pageParentForm),
    {
      dataType: "json",
      onSubmit: async ({ jsonData }) => {
        const change = pendingParentChange
        jsonData({
          siteId: data.site.site_id,
          pageId: data.page?.page_id,
          addParents: change?.add.length ? change.add : undefined,
          removeParents: change?.remove.length ? change.remove : undefined
        })
      },
      onResult: async ({ result, cancel }) => {
        cancel()
        const applied = result.type === "success"
        if (!applied && result.type === "failure" && result.data) {
          propertiesReport = {
            state: "partial",
            step: "parent",
            message: parentReportMessage(
              true,
              classifyPropertyActionError(
                { ...result.data, status: result.status },
                "parent"
              )
            )
          }
        } else if (!applied) {
          propertiesReport = {
            state: "partial",
            step: "parent",
            message: parentReportMessage(true, labels.parentMoveFailure)
          }
          announcement = labels.savePartial
        } else {
          propertiesReport = {
            state: "saved",
            message: labels.saveParentSuccess
          }
          announcement = labels.saveResult
        }
        parentResultResolve?.(applied)
        parentResultResolve = null
        pendingParentChange = null
      }
    }
  )

  const { submit: submitThemeForm, enhance: themeEnhance } = superForm(
    untrack(() => data.forms.pageThemeForm),
    {
      dataType: "json",
      onSubmit: async ({ jsonData, cancel }) => {
        if (!data.page?.page_id || themeSaving) {
          cancel()
          return
        }
        themeSaving = true
        themeReport = labels.propertiesThemeSaving
        jsonData({
          siteId: data.site.site_id,
          pageId: data.page.page_id,
          themeType,
          builtinId: themeBuiltinId,
          externalUrl: themeExternalUrl,
          customCss: themeCustomCss
        })
      },
      onResult: async ({ result, cancel }) => {
        cancel()
        themeSaving = false
        if (result.type === "success") {
          themeReport = labels.propertiesThemeSuccess
          announcement = labels.propertiesThemeSuccess
          return
        }
        themeReport = labels.propertiesThemeFailure
        if (result.type === "failure" && result.data) {
          errorPopupState.current = {
            state: true,
            message: currentEditFailureMessage({ ...result.data, status: result.status }),
            data: result.data.data
          }
        }
      }
    }
  )

  function savePageTheme() {
    submitThemeForm()
  }

  function runParentMutation(): Promise<boolean> {
    return new Promise<boolean>((resolve) => {
      parentResultResolve = resolve
      submitParentForm()
    })
  }

  function retryParentChange() {
    const change = diffParents(initialParents, splitSpaceSeparated($form.parent ?? ""))
    if (!change.add.length && !change.remove.length) return
    pendingParentChange = change
    propertiesReport = {
      state: "saving",
      step: "parent",
      message: labels.saveParentApply
    }
    void runParentMutation().then((applied) => {
      if (applied) {
        goto(
          resolveWikidotPageRoute(
            savedPageRoute(params.slug, saveRedirectEffective, params.extra)
          ),
          {
            reset: false
          }
        )
      }
    })
  }

  // For a new page there is no stored title yet: mirror live Wikidot's
  // editor, which pre-fills the title field -- with the title carried in
  // the URL when one was supplied (e.g. by a NewPage module), and with
  // the title derived from the page name otherwise. An existing page
  // always starts from its stored title, even when that title is empty.
  $form.title = untrack(
    () =>
      data.page_revision?.title ??
      data.options.title ??
      defaultPageTitleFromSlug(params.slug)
  )
  $form.altTitle = untrack(() => data.page_revision?.alt_title ?? "")
  $form.wikitext = untrack(() => data.wikitext ?? "")
  $form.tags = untrack(() => data.page_revision?.tags?.join(" ") ?? "")
  $form.comments = untrack(() => data.page_revision?.comments ?? "")
  $form.parent = ""

  const propertiesErrors = $derived(
    validateProperties({
      tags: $form.tags,
      parent: $form.parent ?? "",
      selfSlug: params.slug,
      parentReady
    })
  )
  initialDraftFingerprint = untrack(() => draftFingerprint())

  $effect(() => {
    if (!canSynchronizeDraft()) return
    const fingerprint = draftFingerprint()
    if (fingerprint === draftBaselineFingerprint) return
    clearTimeout(draftDebounce)
    draftDebounce = setTimeout(() => {
      void synchronizeDraft()
    }, 2000)
  })
</script>

<p
  class="editor-announcer visually-hidden"
  role="status"
  aria-live="polite"
  aria-atomic="true"
  data-editor-announcement
>
  {announcement}
</p>

<PageLockStatus status={data.page_lock_status} />

{#if leaseRequired && leaseSnapshot.status === "acquiring"}
  <p role="status" aria-live="polite">{labels.acquiringLock}</p>
{:else if leaseRequired && leaseSnapshot.status === "conflict"}
  <p role="alert" aria-live="assertive">{labels.lockConflict}</p>
{:else}
  {#if leaseSnapshot.superseded}
    <p class="edit-lease-superseded" role="alert" aria-live="assertive">
      {labels.lockSuperseded}
      <button class="btn" onclick={reacquireLease} type="button">
        {labels.takeLockBack}
      </button>
    </p>
  {/if}

  {#if draftSyncError}
    <p class="edit-draft-sync-error" role="alert" aria-live="assertive">
      {formatEditorLabel(labels, "draftSyncError", { message: draftSyncError })}
    </p>
  {/if}

  {#if data.data_form}
    {#key `edit:${params.slug}:${data.page_revision?.revision_id ?? 0}`}
      <DataFormEditor
        creating={false}
        definition={data.data_form.definition}
        editForm={data.forms.pageEditForm}
        initialAltTitle={data.page_revision?.alt_title ?? ""}
        initialComments={data.page_revision?.comments ?? ""}
        initialSource={data.wikitext ?? ""}
        initialTags={data.page_revision?.tags?.join(" ") ?? ""}
        initialTitle={data.page_revision?.title ?? ""}
        initialValues={data.data_form.values}
        lastRevisionId={data.page_revision?.revision_id}
        noRedirect={data.options.no_redirect}
        noRender={data.options.no_render}
        leaseSaveFields={() => (leaseRequired ? leaseSession.saveFields() : undefined)}
        onLeaseSaveFailure={(failure) => {
          const kind = classifyEditLeaseSaveError(failure.code)
          if (!kind) return false
          leaseSession.noteSaveRejected(kind)
          leaseDialog = kind
          syncLease()
          return true
        }}
        onLeaseSaveSuccess={(res) => {
          leaseSession.noteSaveSucceeded(res as { revision_id?: number })
          syncLease()
        }}
        pageId={data.page?.page_id}
        pagepaths={data.data_form.pagepaths}
        siteId={data.site.site_id}
        slug={params.slug}
      />
    {/key}
  {:else}
    {#if pageLayoutContext.current === Layout.WIKIDOT}
      <h1 class="page-edit-header">
        {data.internationalization?.["wiki-page-edit"]}
      </h1>
    {:else}
      <h2 class="page-edit-header">
        {data.internationalization?.["wiki-page-edit"]}
      </h2>
    {/if}

    <form
      id="editor"
      class="editor"
      action="?/edit"
      method="POST"
      {@attach fromAction(enhance)}
    >
      <EditorPropertiesPanel
        bind:title={$form.title}
        bind:altTitle={$form.altTitle}
        bind:tags={$form.tags}
        bind:comments={$form.comments}
        bind:parent={$form.parent}
        bind:initialParent={initialParents}
        bind:parentReady
        bind:canMove={canMoveParent}
        bind:report={propertiesReport}
        bind:themeType
        bind:themeBuiltinId
        bind:themeExternalUrl
        bind:themeCustomCss
        bind:themeReport
        {themeSaving}
        onSaveTheme={savePageTheme}
        errors={propertiesErrors}
        {currentLayoutLabel}
        onRetryParent={retryParentChange}
        pageId={data.page?.page_id}
        slug={params.slug}
        {labels}
      >
        <WikitextEditor
          bind:this={wikitextEditor}
          name="wikitext"
          label={labels.source}
          bind:value={$form.wikitext}
        />
      </EditorPropertiesPanel>
      {#if filterOverrideAvailable}
        <div class="filter-override" role="group" aria-label={labels.filterOverride}>
          <label class="filter-override-label">
            <input type="checkbox" bind:checked={bypassFilter} />
            {labels.filterOverride}
          </label>
          <p class="filter-override-hint">{labels.filterOverrideHint}</p>
        </div>
      {/if}
      {#if pageLayoutContext.current === Layout.WIKIDOT}
        {#if insecureHttpAssets.length > 0}
          <div class="wj-http-asset-warning" role="alert">
            Warning: this page references {insecureHttpAssets.length} insecure
            <code>http://</code> asset URL(s) (e.g.
            <code>{insecureHttpAssets[0].url}</code>). Please switch them to
            <code>https://</code> so browsers do not block mixed content.
          </div>
        {/if}
        {#if saveCancelNotice}
          <p class="wj-save-status-notice" role="status">{saveCancelNotice}</p>
        {/if}
        <div class="buttons alignleft">
          <input
            name="cancel"
            class="btn btn-danger"
            onclick={cancelEdit}
            type="button"
            value={data.internationalization?.cancel}
          />
          <input
            name="save"
            class="btn btn-primary"
            type="submit"
            disabled={saveInFlight}
            value={data.internationalization?.save}
          />
          {#if saveInFlight}
            <button class="btn btn-warning" onclick={cancelInFlightSave} type="button">
              Cancel save
            </button>
          {/if}
          <span class="editor-source-length" data-editor-source-length>
            {formatPageSourceLength($form.wikitext ?? "")}
          </span>
        </div>
      {:else}
        {#if insecureHttpAssets.length > 0}
          <div class="wj-http-asset-warning" role="alert">
            Warning: this page references {insecureHttpAssets.length} insecure
            <code>http://</code> asset URL(s) (e.g.
            <code>{insecureHttpAssets[0].url}</code>). Please switch them to
            <code>https://</code> so browsers do not block mixed content.
          </div>
        {/if}
        {#if saveCancelNotice}
          <p class="wj-save-status-notice" role="status">{saveCancelNotice}</p>
        {/if}
        <div class="action-row editor-actions">
          <button
            class="action-button editor-button button-cancel clickable"
            onclick={cancelEdit}
            type="button"
          >
            {data.internationalization?.cancel}
          </button>
          <button
            class="action-button editor-button button-save clickable"
            disabled={saveInFlight}
            type="submit"
          >
            {data.internationalization?.save}
          </button>
          {#if saveInFlight}
            <button
              class="action-button editor-button clickable"
              onclick={cancelInFlightSave}
              type="button"
            >
              Cancel save
            </button>
          {/if}
          <span class="editor-source-length" data-editor-source-length>
            {formatPageSourceLength($form.wikitext ?? "")}
          </span>
        </div>
      {/if}
    </form>
    <form
      id="ed6-parent-mutation"
      action="?/parentSet"
      method="POST"
      {@attach fromAction(parentEnhance)}
      hidden
      aria-hidden="true"
    ></form>
    <form
      id="ed6-theme-mutation"
      action="?/themeSet"
      method="POST"
      {@attach fromAction(themeEnhance)}
      hidden
      aria-hidden="true"
    ></form>
    <WikitextPreviewPane
      siteId={data.site.site_id}
      title={$form.title}
      wikitext={$form.wikitext}
      label={labels.preview}
      {labels}
    />
  {/if}
{/if}

{#if draftDialog}
  <EditDraftDialog
    title={draftDialog.title}
    onDiscard={discardDraft}
    onDismiss={() => (draftDialog = null)}
    onRestore={restoreDraft}
    {labels}
  />
{/if}

{#if leaseRequired && leaseSnapshot.status === "conflict"}
  <EditLeaseDialog
    conflicts={leaseSnapshot.conflicts}
    kind="conflict"
    onCancel={cancelEdit}
    onForce={forceLease}
  />
{/if}

{#if leaseDialog}
  <EditLeaseDialog
    kind={leaseDialog}
    onClose={() => (leaseDialog = null)}
    onCopyText={data.data_form ? undefined : copyEditorText}
    onLeave={cancelEdit}
    onReacquire={reacquireLease}
    onReload={reloadEditor}
    onViewPage={cancelEdit}
  />
{/if}

<style lang="scss">
  .editor-actions {
    padding: 0 0 2em;
  }

  .filter-override-label {
    display: flex;
    gap: 0.5em;
    align-items: center;
    font-weight: 600;
  }

  .filter-override-hint {
    margin: 0.25em 0 0;
    font-size: 0.875em;
  }

  .editor-source-length {
    align-self: center;
    margin-inline-start: 0.25em;
    font-size: 0.875em;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
    opacity: 0.75;
  }

  .editor {
    display: flex;
    flex-direction: column;
    gap: 15px;
    align-items: stretch;
    justify-content: stretch;
    width: 100%;
  }

  @media (width <= 480px), (pointer: coarse) {
    .editor-actions button,
    .buttons input[type="button"],
    .buttons input[type="submit"] {
      min-height: 2.75rem;
    }
  }

  .visually-hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    padding: 0;
    margin: -1px;
    overflow: hidden;
    white-space: nowrap;
    border: 0;
    clip-path: inset(50%);
  }
</style>
