<script lang="ts">
  import { fromAction } from "svelte/attachments"
  import { goto } from "$app/navigation"
  import { deserialize } from "$app/forms"
  import { resolveWikidotPageRoute } from "$lib/wikidot/page-route"
  import { errorPopupState } from "$lib/layout/stores.svelte"
  import {
    currentEditFailureMessage,
    currentEditorLabels
  } from "$lib/wikidot/editor-labels-client"
  import { buildWikidotSectionEditSubmission } from "$lib/wikidot/wikidot-edit-sections"
  import { classifyEditLeaseSaveError } from "$lib/wikidot/wikidot-edit-lease.js"
  import { savedPageRoute } from "$lib/wikidot/page-save-navigation"
  import { editDeniedPopup } from "$lib/wikidot/wikidot-locale"
  import WikitextEditor from "$lib/component/WikitextEditor.svelte"
  import { superForm } from "sveltekit-superforms"
  import { onDestroy, onMount, untrack } from "svelte"

  import EditLeaseDialog from "./EditLeaseDialog.svelte"
  import { createPageEditLeaseSession, startEditLeaseTimers } from "./edit-lease-client"

  import type { EditLeaseConflict } from "$lib/wikidot/wikidot-edit-lease.js"
  import type { EditPermissionResult } from "$lib/wikidot/page-lock-status"
  import type { PageProps } from "./$types"

  type EditSection = {
    index: number
    level: number
    start: number
    end: number
  }

  let {
    data,
    params,
    section,
    close
  }: PageProps & { section: EditSection; close: () => void } = $props()
  const labels = $derived(currentEditorLabels())
  const originalSource = untrack(() => data.wikitext ?? "")
  const selectedSection = untrack(() => section)
  let permissionState = $state<"checking" | "allowed" | "denied">("checking")

  const leaseSession = createPageEditLeaseSession()
  let leaseSnapshot = $state<{
    status: string
    conflicts: EditLeaseConflict[]
    seconds: number
    superseded: boolean
    sessionExpired: boolean
  }>({
    status: "idle",
    conflicts: [],
    seconds: 0,
    superseded: false,
    sessionExpired: false
  })
  let leaseDialog = $state<"page_changed" | "other_locks" | null>(null)
  let stopLeaseTimers: (() => void) | undefined

  const syncLease = () => {
    leaseSnapshot = {
      status: leaseSession.status,
      conflicts: leaseSession.conflictRows(),
      seconds: leaseSession.secondsRemaining(),
      superseded: leaseSession.status === "superseded",
      sessionExpired: leaseSession.sessionExpired
    }
  }

  const cancelSection = async () => {
    await leaseSession.close()
    close()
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

  const viewCurrentPage = () => {
    leaseDialog = null
    close()
  }

  const reloadEditor = async () => {
    leaseDialog = null
    await leaseSession.close()
    window.location.reload()
  }

  const copySectionText = () => {
    void navigator.clipboard?.writeText($form.wikitext)
  }

  onMount(() => {
    let active = true
    stopLeaseTimers = startEditLeaseTimers(leaseSession, syncLease)

    const startLease = async () => {
      try {
        const opening = leaseSession.open("section", selectedSection.index)
        syncLease()
        await opening
      } catch (error) {
        if (!active) return
        errorPopupState.current = {
          state: true,
          message: currentEditFailureMessage(error),
          data: null
        }
        close()
        return
      }
      if (active) syncLease()
    }

    const checkEditPermission = async () => {
      try {
        const response = await fetch("?/editPermission", {
          method: "POST",
          body: ""
        }).then((res) => res.text())
        const result = deserialize<
          { res: EditPermissionResult },
          { message: string; code: string; data: Record<string, unknown> }
        >(response)

        if (!active) return
        if (result.type === "success" && result.data?.res?.can_edit === true) {
          permissionState = "allowed"
          void startLease()
          return
        }

        permissionState = "denied"
        if (result.type === "failure" && result.data?.message) {
          errorPopupState.current = {
            state: true,
            message: result.data.message,
            data: result.data
          }
        } else {
          errorPopupState.current = editDeniedPopup(
            result.type === "success" ? result.data?.res : undefined,
            data.internationalization,
            data.site.locale
          )
        }
        close()
      } catch {
        if (!active) return
        permissionState = "denied"
        errorPopupState.current = editDeniedPopup(
          undefined,
          data.internationalization,
          data.site.locale
        )
        close()
      }
    }

    void checkEditPermission()
    return () => {
      active = false
    }
  })

  onDestroy(() => {
    stopLeaseTimers?.()
    void leaseSession.close()
  })

  const { form, enhance } = superForm(
    untrack(() => data.forms.pageEditForm),
    {
      dataType: "json",
      onSubmit: async ({ jsonData, cancel }) => {
        const fields = leaseSession.saveFields()
        const submission = fields
          ? {
              ...$form,
              siteId: data.site.site_id,
              pageId: data.page?.page_id,
              lastRevisionId: fields.lastRevisionId,
              wikitext: $form.wikitext,
              lockId: fields.lockId,
              "lockSecret": fields.lockSecret,
              leaseMode: fields.mode,
              sectionIndex: fields.sectionIndex ?? null
            }
          : buildWikidotSectionEditSubmission(
              $form,
              {
                siteId: data.site.site_id,
                pageId: data.page?.page_id,
                revisionId: data.page_revision?.revision_id,
                title: data.page_revision?.title ?? "",
                altTitle: data.page_revision?.alt_title ?? "",
                tags: data.page_revision?.tags?.join(" ") ?? "",
                source: originalSource
              },
              selectedSection,
              $form.wikitext
            )
        const allowed =
          (await sectionEditor?.requestSaveGuard(() => jsonData(submission))) ?? true
        if (!allowed) {
          cancel()
          return
        }
        if (fields) {
          jsonData(submission)
          return
        }
        jsonData(submission)
      },
      onResult: async ({ result, cancel }) => {
        if (result.type === "success" && result.data) {
          cancel()
          leaseSession.noteSaveSucceeded(result.data.res)
          syncLease()
          goto(
            resolveWikidotPageRoute(
              savedPageRoute(
                params.slug,
                result.data.redirectEffective === true,
                params.extra
              )
            ),
            {
              reset: false
            }
          )
        }
        if (result.type === "failure" && result.data) {
          const kind = classifyEditLeaseSaveError((result.data as { code?: number }).code)
          if (kind) {
            leaseSession.noteSaveRejected(kind)
            leaseDialog = kind
            syncLease()
            return
          }
          errorPopupState.current = {
            state: true,
            message: currentEditFailureMessage({ ...result.data, status: result.status }),
            data: result.data.data
          }
        }
      }
    }
  )

  let sectionEditor:
    | {
        requestSaveGuard: (continuation: () => void) => Promise<boolean>
        wasResumed: () => boolean
      }
    | undefined

  $form.title = untrack(() => data.page_revision?.title ?? "")
  $form.altTitle = untrack(() => data.page_revision?.alt_title ?? "")
  $form.tags = untrack(() => data.page_revision?.tags?.join(" ") ?? "")
  $form.comments = untrack(() => data.page_revision?.comments ?? "")
  $form.wikitext = originalSource.slice(selectedSection.start, selectedSection.end)
</script>

<div id="edit-section-content">
  <h1 class="page-edit-header">{labels.sectionHeading}</h1>
  {#if permissionState === "checking"}
    <p role="status" aria-live="polite">{labels.checkingPermission}</p>
  {:else if permissionState === "allowed" && leaseSnapshot.status === "acquiring"}
    <p role="status" aria-live="polite">{labels.acquiringLock}</p>
  {:else if permissionState === "allowed" && leaseSnapshot.status === "conflict"}
    <p role="alert" aria-live="assertive">{labels.lockConflict}</p>
  {:else if permissionState === "allowed"}
    {#if leaseSnapshot.superseded}
      <p class="edit-lease-superseded" role="alert" aria-live="assertive">
        {labels.lockSuperseded}
        <button class="btn" onclick={reacquireLease} type="button">
          {labels.takeLockBack}
        </button>
      </p>
    {/if}
    {#if leaseSnapshot.sessionExpired}
      <p class="edit-session-expired" role="alert" aria-live="assertive">
        {labels.sessionExpired}
      </p>
    {/if}

    <form
      id="editor"
      class="editor"
      action="?/edit"
      method="POST"
      {@attach fromAction(enhance)}
    >
      <WikitextEditor
        bind:this={sectionEditor}
        name="wikitext"
        label={labels.source}
        bind:value={$form.wikitext}
      />
      <textarea
        name="comments"
        class="editor-comments"
        placeholder={data.internationalization?.["wiki-page-revision-comments"]}
      ></textarea>
      <div class="buttons alignleft">
        <input
          name="cancel"
          class="btn btn-danger"
          onclick={cancelSection}
          type="button"
          value={data.internationalization?.cancel}
        />
        <input
          name="save"
          class="btn btn-primary"
          type="submit"
          value={data.internationalization?.save}
        />
      </div>
    </form>
  {/if}
</div>

{#if leaseSnapshot.status === "conflict"}
  <EditLeaseDialog
    conflicts={leaseSnapshot.conflicts}
    kind="conflict"
    onCancel={cancelSection}
    onForce={forceLease}
  />
{/if}

{#if leaseDialog}
  <EditLeaseDialog
    kind={leaseDialog}
    onClose={() => (leaseDialog = null)}
    onCopyText={copySectionText}
    onLeave={cancelSection}
    onReacquire={reacquireLease}
    onReload={reloadEditor}
    onViewPage={viewCurrentPage}
  />
{/if}

<style lang="scss">
  .editor {
    display: flex;
    flex-direction: column;
    gap: 15px;
    align-items: stretch;
  }
</style>
