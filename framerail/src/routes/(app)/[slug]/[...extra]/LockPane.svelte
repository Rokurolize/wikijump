<script lang="ts">
  import { fromAction } from "svelte/attachments"
  import { deserialize } from "$app/forms"
  import { customLicenseSourceForEdit, licenseOptionsFor } from "$lib/admin/admin-license"
  import { errorPopupState, pageLayoutState } from "$lib/layout/stores.svelte"
  import { Layout, PageLockType, PagePane } from "$lib/types"
  import { resolveLockPermissionDisplay } from "$lib/wikidot/page-lock-permissions"
  import { superForm } from "sveltekit-superforms"
  import { untrack } from "svelte"

  import type {
    PageHoldModel,
    PageLockModel,
    PageLockReleaseModel
  } from "$lib/server/deepwell/page"
  import type { PageProps } from "./$types"

  class LockPanePageMissingError extends Error {
    constructor() {
      super("LockPane route data did not include a page.")
      this.name = "LockPanePageMissingError"
    }
  }

  let { pagePaneState = $bindable(), data }: PageProps & { pagePaneState: PagePane } =
    $props()

  const loadedPage = $derived.by(() => {
    const page = data.page
    if (!page) throw new LockPanePageMissingError()
    return page
  })

  const { form, enhance } = superForm(
    untrack(() => data.forms.pageLockForm),
    {
      dataType: "json",
      onSubmit: async ({ jsonData }) => {
        jsonData({
          ...$form,
          siteId: data.site.site_id,
          pageId: loadedPage.page_id,
          expiresAt: $form.expiresAt ? new Date($form.expiresAt).toISOString() : undefined
        })
      },
      onResult: async ({ result }) => {
        if (result.type === "success") {
          await fetchLockHistory()
          await fetchWhitelist()
          await fetchReleases()
        } else if (result.type === "failure" && result.data) {
          errorPopupState.current = {
            state: true,
            message: result.data.message,
            data: result.data.data
          }
        }
      }
    }
  )

  $form.siteId = untrack(() => data.site.site_id)
  $form.pageId = untrack(() => loadedPage.page_id)
  $form.lockType = PageLockType.PermissionOnly
  $form.reason = ""
  $form.overrideExisting = false

  let lockHistory = $state<PageLockModel[]>([])
  let whitelist = $state<number[]>([])
  let whitelistUserId = $state("")
  let whitelistMessage = $state("")
  let releases = $state<PageLockReleaseModel[]>([])
  let releaseUserId = $state("")
  let releaseExpiresAt = $state("")
  let releaseReason = $state("")
  let releaseMessage = $state("")
  let ratingDisabled = $state(untrack(() => data.page?.rating_disabled ?? false))
  let sourceRestricted = $state(untrack(() => data.page?.source_restricted ?? false))
  let historyRestricted = $state(untrack(() => data.page?.history_restricted ?? false))
  let activeHold = $state<PageHoldModel | null>(null)
  let holdHistory = $state<PageHoldModel[]>([])
  let holdReason = $state("")
  let holdMessage = $state("")

  let pageLicenseInherit = $state(untrack(() => data.page?.license === null))
  let pageLicense = $state(
    untrack(
      () =>
        data.page?.license ??
        (data.site as { license?: string }).license ??
        "cc-by-sa-4.0"
    )
  )
  let pageLicenseOther = $state(
    untrack(() => customLicenseSourceForEdit(data.page?.license_other ?? ""))
  )

  async function setPageLicense() {
    const license = pageLicenseInherit ? null : pageLicense
    const licenseOther =
      !pageLicenseInherit && pageLicense === "other" ? pageLicenseOther : null
    const res = await fetch("?/licenseSet", {
      method: "POST",
      body: JSON.stringify({
        siteId: data.site.site_id,
        pageId: loadedPage.page_id,
        license,
        licenseOther
      })
    }).then((res) => res.text())

    const result = deserialize<
      { license: string | null; licenseOther: string | null },
      { message: string; code: string; data: Record<string, unknown> }
    >(res)

    if (result.type === "failure" && result.data?.message) {
      errorPopupState.current = {
        state: true,
        message: result.data.message,
        data: result.data.data ?? result.data
      }
    } else if (result.type === "success") {
      pageLicenseInherit = license === null
      if (data.page) {
        data.page.license = license
        data.page.license_other = licenseOther
      }
    }
  }

  async function setRatingDisabled(disabled: boolean) {
    const res = await fetch("?/ratingDisabledSet", {
      method: "POST",
      body: JSON.stringify({
        siteId: data.site.site_id,
        pageId: loadedPage.page_id,
        ratingDisabled: disabled
      })
    }).then((res) => res.text())

    const result = deserialize<
      { ratingDisabled: boolean },
      { message: string; code: string; data: Record<string, unknown> }
    >(res)

    if (result.type === "failure" && result.data?.message) {
      errorPopupState.current = {
        state: true,
        message: result.data.message,
        data: result.data
      }
    } else if (result.type === "success") {
      ratingDisabled = disabled
      if (data.page) data.page.rating_disabled = disabled
    }
  }

  async function setPageRestrictions() {
    const res = await fetch("?/restrictionsSet", {
      method: "POST",
      body: JSON.stringify({
        siteId: data.site.site_id,
        pageId: loadedPage.page_id,
        sourceRestricted,
        historyRestricted
      })
    }).then((res) => res.text())

    const result = deserialize<
      { sourceRestricted: boolean; historyRestricted: boolean },
      { message: string; code: string; data: Record<string, unknown> }
    >(res)

    if (result.type === "failure" && result.data?.message) {
      errorPopupState.current = {
        state: true,
        message: result.data.message,
        data: result.data
      }
    } else if (result.type === "success" && data.page) {
      data.page.source_restricted = sourceRestricted
      data.page.history_restricted = historyRestricted
    }
  }

  function whitelistFailure(result: {
    data?: { message?: string; data?: Record<string, unknown> }
  }) {
    if (result.data?.message) {
      errorPopupState.current = {
        state: true,
        message: result.data.message,
        data: result.data.data
      }
    }
  }

  async function fetchWhitelist() {
    const res = await fetch("?/lockWhitelistGet", {
      method: "POST",
      body: JSON.stringify({
        siteId: data.site.site_id,
        pageId: loadedPage.page_id
      })
    }).then((res) => res.text())

    const result = deserialize<
      { res: number[] },
      { message: string; code: string; data: Record<string, unknown> }
    >(res)

    if (result.type === "failure") {
      whitelistFailure(result)
    } else if (result.type === "success" && result.data?.res) {
      whitelist = result.data.res
    }
  }

  async function saveWhitelist(userIds: number[]) {
    const res = await fetch("?/lockWhitelistSet", {
      method: "POST",
      body: JSON.stringify({
        siteId: data.site.site_id,
        pageId: loadedPage.page_id,
        userIds
      })
    }).then((res) => res.text())

    const result = deserialize<
      { res: number[] },
      { message: string; code: string; data: Record<string, unknown> }
    >(res)

    if (result.type === "failure") {
      whitelistFailure(result)
    } else if (result.type === "success" && result.data?.res) {
      whitelist = result.data.res
      whitelistUserId = ""
      whitelistMessage =
        data.internationalization?.["wiki-page-lock.whitelist-toast"] ?? ""
      await fetchLockHistory()
    }
  }

  function addWhitelistUser() {
    const userId = Number.parseInt(whitelistUserId, 10)
    if (!Number.isFinite(userId) || whitelist.includes(userId)) return
    void saveWhitelist([...whitelist, userId])
  }

  function removeWhitelistUser(userId: number) {
    void saveWhitelist(whitelist.filter((id) => id !== userId))
  }

  async function removeLock() {
    const res = await fetch("?/lockRemove", {
      method: "POST",
      body: JSON.stringify({
        siteId: data.site.site_id,
        pageId: loadedPage.page_id
      })
    }).then((res) => res.text())

    const result = deserialize<
      Record<string, never>,
      { message: string; code: string; data: Record<string, unknown> }
    >(res)

    if (result.type === "failure" && result.data?.message) {
      errorPopupState.current = {
        state: true,
        message: result.data.message,
        data: result.data
      }
    } else {
      await fetchLockHistory()
      await fetchWhitelist()
      await fetchReleases()
    }
  }

  function lockWasOverridden(lock: PageLockModel, newerLock: PageLockModel): boolean {
    if (!lock.deleted_at) return false
    const deletedAt = new Date(lock.deleted_at).getTime()
    const newerCreatedAt = new Date(newerLock.created_at).getTime()
    return Math.abs(newerCreatedAt - deletedAt) < 5000
  }

  function getLockStatus(
    lock: PageLockModel,
    index: number
  ): keyof typeof data.internationalization {
    if (lock.deleted_at) {
      if (index > 0 && lockWasOverridden(lock, lockHistory[index - 1])) {
        return "wiki-page-lock.history-overridden"
      }
      return "wiki-page-lock.history-removed"
    }
    if (lock.expires_at && new Date(lock.expires_at) < new Date()) {
      return "wiki-page-lock.history-expired"
    }
    return "wiki-page-lock.history-active"
  }

  async function fetchReleases() {
    const res = await fetch("?/lockReleaseGet", {
      method: "POST",
      body: JSON.stringify({
        siteId: data.site.site_id,
        pageId: loadedPage.page_id
      })
    }).then((res) => res.text())

    const result = deserialize<
      { res: PageLockReleaseModel[] },
      { message: string; code: string; data: Record<string, unknown> }
    >(res)

    if (result.type === "failure") {
      whitelistFailure(result)
    } else if (result.type === "success" && result.data?.res) {
      releases = result.data.res
    }
  }

  async function grantRelease() {
    const userId = Number.parseInt(releaseUserId, 10)
    if (!Number.isFinite(userId) || !releaseExpiresAt) return
    const res = await fetch("?/lockReleaseGrant", {
      method: "POST",
      body: JSON.stringify({
        siteId: data.site.site_id,
        pageId: loadedPage.page_id,
        userId,
        expiresAt: new Date(releaseExpiresAt).toISOString(),
        reason: releaseReason
      })
    }).then((res) => res.text())

    const result = deserialize<
      { res: PageLockReleaseModel },
      { message: string; code: string; data: Record<string, unknown> }
    >(res)

    if (result.type === "failure") {
      whitelistFailure(result)
    } else if (result.type === "success") {
      releaseUserId = ""
      releaseExpiresAt = ""
      releaseReason = ""
      releaseMessage =
        data.internationalization?.["wiki-page-lock.release-toast-grant"] ?? ""
      await fetchReleases()
      await fetchLockHistory()
    }
  }

  async function revokeRelease(releaseId: number) {
    const res = await fetch("?/lockReleaseRevoke", {
      method: "POST",
      body: JSON.stringify({
        siteId: data.site.site_id,
        pageId: loadedPage.page_id,
        releaseId
      })
    }).then((res) => res.text())

    const result = deserialize<
      { res: PageLockReleaseModel },
      { message: string; code: string; data: Record<string, unknown> }
    >(res)

    if (result.type === "failure") {
      whitelistFailure(result)
    } else if (result.type === "success") {
      releaseMessage =
        data.internationalization?.["wiki-page-lock.release-toast-revoke"] ?? ""
      await fetchReleases()
      await fetchLockHistory()
    }
  }

  function getReleaseStatus(
    release: PageLockReleaseModel
  ): keyof typeof data.internationalization {
    if (release.revoked_at) return "wiki-page-lock.release-status-revoked"
    if (release.consumed_at) return "wiki-page-lock.release-status-consumed"
    if (new Date(release.expires_at) <= new Date()) {
      return "wiki-page-lock.release-status-expired"
    }
    return "wiki-page-lock.release-status-active"
  }
  async function fetchLockHistory() {
    const res = await fetch("?/lockHistory", {
      method: "POST",
      body: JSON.stringify({
        siteId: data.site.site_id,
        pageId: loadedPage.page_id
      })
    }).then((res) => res.text())

    const result = deserialize<
      { res: PageLockModel[] },
      { message: string; code: string; data: Record<string, unknown> }
    >(res)

    if (result.type === "failure" && result.data?.message) {
      errorPopupState.current = {
        state: true,
        message: result.data.message,
        data: result.data
      }
    } else if (result.type === "success" && result.data?.res) {
      lockHistory = result.data.res
    }
  }

  async function fetchActiveHold() {
    const res = await fetch("?/holdGet", {
      method: "POST",
      body: JSON.stringify({
        siteId: data.site.site_id,
        pageId: loadedPage.page_id
      })
    }).then((res) => res.text())

    const result = deserialize<
      { res: PageHoldModel | null },
      { message: string; code: string; data: Record<string, unknown> }
    >(res)

    if (result.type === "failure" && result.data?.message) {
      errorPopupState.current = {
        state: true,
        message: result.data.message,
        data: result.data.data
      }
    } else if (result.type === "success") {
      activeHold = result.data?.res ?? null
    }
  }

  async function fetchHoldHistory() {
    const res = await fetch("?/holdHistory", {
      method: "POST",
      body: JSON.stringify({
        siteId: data.site.site_id,
        pageId: loadedPage.page_id
      })
    }).then((res) => res.text())

    const result = deserialize<
      { res: PageHoldModel[] },
      { message: string; code: string; data: Record<string, unknown> }
    >(res)

    if (result.type === "failure" && result.data?.message) {
      errorPopupState.current = {
        state: true,
        message: result.data.message,
        data: result.data.data
      }
    } else if (result.type === "success" && result.data?.res) {
      holdHistory = result.data.res
    }
  }

  async function createHold() {
    const reason = holdReason.trim()
    if (!reason) return
    const res = await fetch("?/holdCreate", {
      method: "POST",
      body: JSON.stringify({
        siteId: data.site.site_id,
        pageId: loadedPage.page_id,
        reason
      })
    }).then((res) => res.text())

    const result = deserialize<
      { res: PageHoldModel },
      { message: string; code: string; data: Record<string, unknown> }
    >(res)

    if (result.type === "failure" && result.data?.message) {
      errorPopupState.current = {
        state: true,
        message: result.data.message,
        data: result.data.data
      }
    } else if (result.type === "success") {
      holdReason = ""
      holdMessage = data.internationalization?.["wiki-page-hold.toast-create"] ?? ""
      await fetchActiveHold()
      await fetchHoldHistory()
    }
  }

  async function liftHold() {
    const res = await fetch("?/holdLift", {
      method: "POST",
      body: JSON.stringify({
        siteId: data.site.site_id,
        pageId: loadedPage.page_id
      })
    }).then((res) => res.text())

    const result = deserialize<
      { res: PageHoldModel },
      { message: string; code: string; data: Record<string, unknown> }
    >(res)

    if (result.type === "failure" && result.data?.message) {
      errorPopupState.current = {
        state: true,
        message: result.data.message,
        data: result.data.data
      }
    } else if (result.type === "success") {
      holdMessage = data.internationalization?.["wiki-page-hold.toast-lift"] ?? ""
      await fetchActiveHold()
      await fetchHoldHistory()
    }
  }

  $effect(() => {
    fetchLockHistory()
    fetchWhitelist()
    fetchReleases()
    fetchActiveHold()
    fetchHoldHistory()
  })
</script>

{#if pageLayoutState.current === Layout.WIKIDOT}
  <h1 class="page-lock-header">{data.internationalization?.["wiki-page-lock"]}</h1>
{:else}
  <h2 class="page-lock-header">{data.internationalization?.["wiki-page-lock"]}</h2>
{/if}

<section class="page-hold" data-page-hold>
  <h3 class="page-hold-header">
    {data.internationalization?.["wiki-page-hold"]}
  </h3>

  {#if activeHold}
    <div class="page-hold-active" data-page-hold-active>
      <p class="page-hold-active-message">
        {data.internationalization?.["wiki-page-hold.active"]}
      </p>
      <dl class="page-hold-details">
        <dt>{data.internationalization?.["wiki-page-hold.reason"]}</dt>
        <dd data-page-hold-reason>{activeHold.reason}</dd>
        <dt>{data.internationalization?.["wiki-page-hold.creator"]}</dt>
        <dd data-page-hold-creator>{activeHold.user_id}</dd>
        <dt>{data.internationalization?.["wiki-page-hold.created-at"]}</dt>
        <dd data-page-hold-created-at>
          {new Date(activeHold.created_at).toLocaleString()}
        </dd>
      </dl>
      {#if pageLayoutState.current === Layout.WIKIDOT}
        <div class="buttons">
          <button
            class="btn btn-danger clickable"
            data-page-hold-lift
            onclick={liftHold}
            type="button"
          >
            {data.internationalization?.["wiki-page-hold.lift"]}
          </button>
        </div>
      {:else}
        <div class="action-row page-hold-actions">
          <button
            class="action-button page-hold-button button-lift clickable"
            data-page-hold-lift
            onclick={liftHold}
            type="button"
          >
            {data.internationalization?.["wiki-page-hold.lift"]}
          </button>
        </div>
      {/if}
    </div>
  {:else}
    <p class="page-hold-none" data-page-hold-none>
      {data.internationalization?.["wiki-page-hold.none"]}
    </p>
    <div class="page-hold-place">
      <label class="page-lock-field-label" for="page-hold-reason">
        {data.internationalization?.["wiki-page-hold.reason"]}
      </label>
      <textarea
        id="page-hold-reason"
        class="page-hold-reason"
        data-page-hold-reason-input
        placeholder={data.internationalization?.["wiki-page-hold.reason-placeholder"]}
        bind:value={holdReason}></textarea>
      {#if pageLayoutState.current === Layout.WIKIDOT}
        <div class="buttons">
          <button
            class="btn btn-primary clickable"
            data-page-hold-create
            onclick={createHold}
            type="button"
          >
            {data.internationalization?.["wiki-page-hold.place"]}
          </button>
        </div>
      {:else}
        <div class="action-row page-hold-actions">
          <button
            class="action-button page-hold-button button-place clickable"
            data-page-hold-create
            onclick={createHold}
            type="button"
          >
            {data.internationalization?.["wiki-page-hold.place"]}
          </button>
        </div>
      {/if}
    </div>
  {/if}

  {#if holdMessage}
    <p class="page-hold-toast" data-page-hold-toast>{holdMessage}</p>
  {/if}

  {#if holdHistory.length > 0}
    <h4 class="page-hold-history-header">
      {data.internationalization?.["wiki-page-hold.history"]}
    </h4>
    <div class="lock-history-list page-hold-history-list">
      <div class="lock-history-row lock-history-header-row">
        <div class="lock-history-attr">
          {data.internationalization?.["wiki-page-hold.history-status"]}
        </div>
        <div class="lock-history-attr">
          {data.internationalization?.["wiki-page-hold.history-user"]}
        </div>
        <div class="lock-history-attr">
          {data.internationalization?.["wiki-page-hold.history-created"]}
        </div>
        <div class="lock-history-attr">
          {data.internationalization?.["wiki-page-hold.history-lifted"]}
        </div>
        <div class="lock-history-attr">
          {data.internationalization?.["wiki-page-hold.history-reason"]}
        </div>
      </div>
      {#each holdHistory as hold (hold.page_hold_id)}
        <div class="lock-history-row" data-page-hold-history-row={hold.page_hold_id}>
          <div class="lock-history-attr">
            {hold.lifted_at
              ? data.internationalization?.["wiki-page-hold.history-status-lifted"]
              : data.internationalization?.["wiki-page-hold.history-status-active"]}
          </div>
          <div class="lock-history-attr">{hold.user_id}</div>
          <div class="lock-history-attr">
            {new Date(hold.created_at).toLocaleString()}
          </div>
          <div class="lock-history-attr">
            {hold.lifted_at ? new Date(hold.lifted_at).toLocaleString() : "—"}
          </div>
          <div class="lock-history-attr">{hold.reason || "—"}</div>
        </div>
      {/each}
    </div>
  {/if}
</section>

<form
  id="page-lock"
  class="page-lock"
  action="?/lockCreate"
  method="POST"
  {@attach fromAction(enhance)}
>
  <div class="page-lock-type-group">
    <label class="page-lock-field-label" for="page-lock-type-permission">
      <input
        id="page-lock-type-permission"
        name="lockType"
        type="radio"
        value={PageLockType.PermissionOnly}
        bind:group={$form.lockType}
      />
      {resolveLockPermissionDisplay(
        PageLockType.PermissionOnly,
        data.internationalization
      ).description}
    </label>
    <label class="page-lock-field-label" for="page-lock-type-author">
      <input
        id="page-lock-type-author"
        name="lockType"
        type="radio"
        value={PageLockType.AuthorOrPermissionOnly}
        bind:group={$form.lockType}
      />
      {resolveLockPermissionDisplay(
        PageLockType.AuthorOrPermissionOnly,
        data.internationalization
      ).description}
    </label>
  </div>

  <textarea
    name="reason"
    class="page-lock-reason"
    placeholder={data.internationalization?.["wiki-page-lock.reason"]}
    bind:value={$form.reason}></textarea>

  <label class="page-lock-field-label" for="page-lock-expires-at">
    {data.internationalization?.["wiki-page-lock.expires-at"]}
  </label>
  <input
    id="page-lock-expires-at"
    name="expiresAt"
    type="datetime-local"
    bind:value={$form.expiresAt}
  />

  <label class="page-lock-field-label">
    <input
      name="overrideExisting"
      type="checkbox"
      bind:checked={$form.overrideExisting}
    />
    {data.internationalization?.["wiki-page-lock.override"]}
  </label>

  {#if pageLayoutState.current === Layout.WIKIDOT}
    <div class="buttons">
      <input
        class="btn btn-danger"
        onclick={() => (pagePaneState = PagePane.None)}
        type="button"
        value={data.internationalization?.cancel}
      />
      <input
        class="btn btn-primary"
        type="submit"
        value={data.internationalization?.["wiki-page-lock"]}
      />
    </div>
  {:else}
    <div class="action-row page-lock-actions">
      <button
        class="action-button page-lock-button button-cancel clickable"
        onclick={() => (pagePaneState = PagePane.None)}
        type="button"
      >
        {data.internationalization?.cancel}
      </button>
      <button class="action-button page-lock-button button-lock clickable" type="submit">
        {data.internationalization?.["wiki-page-lock"]}
      </button>
    </div>
  {/if}
</form>

<section class="lock-whitelist" data-page-lock-whitelist>
  <h3 class="page-lock-whitelist-header">
    {data.internationalization?.["wiki-page-lock.whitelist"]}
  </h3>

  {#if whitelist.length === 0}
    <p class="page-lock-whitelist-none">
      {data.internationalization?.["wiki-page-lock.whitelist-none"]}
    </p>
  {:else}
    <ul class="page-lock-whitelist-list">
      {#each whitelist as userId (userId)}
        <li class="page-lock-whitelist-entry" data-whitelist-user={userId}>
          <span>{userId}</span>
          <button
            class="btn-remove-lock-text clickable"
            data-whitelist-remove
            onclick={() => removeWhitelistUser(userId)}
            type="button"
          >
            {data.internationalization?.["wiki-page-lock.remove"]}
          </button>
        </li>
      {/each}
    </ul>
  {/if}

  <div class="page-lock-whitelist-add">
    <label for="lock-whitelist-user-id">
      {data.internationalization?.["wiki-page-lock.whitelist-user"]}
    </label>
    <input
      id="lock-whitelist-user-id"
      data-whitelist-user-input
      type="number"
      bind:value={whitelistUserId}
    />
    <button
      class="btn btn-primary clickable"
      data-whitelist-add
      onclick={addWhitelistUser}
      type="button"
    >
      {data.internationalization?.["wiki-page-lock.whitelist-add"]}
    </button>
  </div>

  {#if whitelistMessage}
    <p class="page-lock-whitelist-toast" data-whitelist-toast>{whitelistMessage}</p>
  {/if}
</section>

<section class="lock-release" data-page-lock-release>
  <h3 class="page-lock-release-header">
    {data.internationalization?.["wiki-page-lock.release"]}
  </h3>

  {#if releases.length === 0}
    <p class="page-lock-release-none">
      {data.internationalization?.["wiki-page-lock.release-none"]}
    </p>
  {:else}
    <div class="lock-history-list lock-release-list">
      <div class="lock-history-row lock-history-header-row">
        <div class="lock-history-attr">
          {data.internationalization?.["wiki-page-lock.release-history-user"]}
        </div>
        <div class="lock-history-attr">
          {data.internationalization?.["wiki-page-lock.release-history-by"]}
        </div>
        <div class="lock-history-attr">
          {data.internationalization?.["wiki-page-lock.release-history-expires"]}
        </div>
        <div class="lock-history-attr">
          {data.internationalization?.["wiki-page-lock.release-history-status"]}
        </div>
        <div class="lock-history-attr">
          {data.internationalization?.["wiki-page-lock.release-history-reason"]}
        </div>
        <div class="lock-history-attr"></div>
      </div>
      {#each releases as release (release.page_lock_release_id)}
        <div class="lock-history-row" data-release-id={release.page_lock_release_id}>
          <div class="lock-history-attr">{release.user_id}</div>
          <div class="lock-history-attr">{release.created_by}</div>
          <div class="lock-history-attr">
            {new Date(release.expires_at).toLocaleString()}
          </div>
          <div class="lock-history-attr">
            {data.internationalization?.[getReleaseStatus(release)]}
          </div>
          <div class="lock-history-attr">{release.reason || "—"}</div>
          <div class="lock-history-attr">
            {#if getReleaseStatus(release) === "wiki-page-lock.release-status-active"}
              <button
                class="btn-remove-lock-text clickable"
                data-release-revoke
                onclick={() => revokeRelease(release.page_lock_release_id)}
                type="button"
              >
                {data.internationalization?.["wiki-page-lock.release-revoke"]}
              </button>
            {/if}
          </div>
        </div>
      {/each}
    </div>
  {/if}

  <div class="page-lock-release-grant">
    <label for="lock-release-user-id">
      {data.internationalization?.["wiki-page-lock.release-user"]}
    </label>
    <input
      id="lock-release-user-id"
      data-release-user-input
      type="number"
      bind:value={releaseUserId}
    />
    <label for="lock-release-expires-at">
      {data.internationalization?.["wiki-page-lock.release-expires-at"]}
    </label>
    <input
      id="lock-release-expires-at"
      data-release-expires-input
      type="datetime-local"
      bind:value={releaseExpiresAt}
    />
    <label for="lock-release-reason">
      {data.internationalization?.["wiki-page-lock.release-reason"]}
    </label>
    <input
      id="lock-release-reason"
      data-release-reason-input
      type="text"
      bind:value={releaseReason}
    />
    <button
      class="btn btn-primary clickable"
      data-release-grant
      onclick={grantRelease}
      type="button"
    >
      {data.internationalization?.["wiki-page-lock.release-grant"]}
    </button>
  </div>

  {#if releaseMessage}
    <p class="page-lock-release-toast" data-release-toast>{releaseMessage}</p>
  {/if}
</section>

<section class="page-rating-disable" data-page-rating-disable>
  <h3 class="page-lock-rating-header">
    {data.internationalization?.["wiki-page-lock.rating"]}
  </h3>
  <p class="page-lock-rating-status" data-page-rating-disabled-status>
    {ratingDisabled
      ? data.internationalization?.["wiki-page-lock.rating-status-disabled"]
      : data.internationalization?.["wiki-page-lock.rating-status-enabled"]}
  </p>
  {#if pageLayoutState.current === Layout.WIKIDOT}
    <div class="buttons">
      <button
        class="btn btn-primary clickable"
        data-page-rating-disable-toggle
        onclick={() => setRatingDisabled(!ratingDisabled)}
        type="button"
      >
        {ratingDisabled
          ? data.internationalization?.["wiki-page-lock.rating-enable"]
          : data.internationalization?.["wiki-page-lock.rating-disable"]}
      </button>
    </div>
  {:else}
    <div class="action-row page-lock-actions">
      <button
        class="action-button page-lock-button clickable"
        data-page-rating-disable-toggle
        onclick={() => setRatingDisabled(!ratingDisabled)}
        type="button"
      >
        {ratingDisabled
          ? data.internationalization?.["wiki-page-lock.rating-enable"]
          : data.internationalization?.["wiki-page-lock.rating-disable"]}
      </button>
    </div>
  {/if}
</section>

<section class="page-restrictions" data-page-restrictions>
  <h3 class="page-lock-restrictions-header">
    {data.internationalization?.["wiki-page-lock.restrictions"]}
  </h3>
  <label class="checkbox-label" for="page-source-restricted">
    <input id="page-source-restricted" type="checkbox" bind:checked={sourceRestricted} />
    {data.internationalization?.["wiki-page-lock.restrictions-source"]}
  </label>
  <label class="checkbox-label" for="page-history-restricted">
    <input
      id="page-history-restricted"
      type="checkbox"
      bind:checked={historyRestricted}
    />
    {data.internationalization?.["wiki-page-lock.restrictions-history"]}
  </label>
  <p class="muted">
    {data.internationalization?.["wiki-page-lock.restrictions-note"]}
  </p>
  <div class="action-row page-lock-actions">
    <button
      class="action-button page-lock-button clickable"
      data-page-restrictions-save
      onclick={setPageRestrictions}
      type="button"
    >
      {data.internationalization?.["wiki-page-lock.restrictions-save"]}
    </button>
  </div>
</section>

<section class="page-license" data-page-license>
  <h3 class="page-lock-license-header">
    {data.internationalization?.["wiki-page-lock.license"]}
  </h3>
  <p class="page-lock-license-status" data-page-license-status>
    {pageLicenseInherit
      ? data.internationalization?.["wiki-page-lock.license-status-inherited"]
      : data.internationalization?.["wiki-page-lock.license-status-custom"]}
  </p>

  <label class="checkbox-label" for="page-license-inherit">
    <input id="page-license-inherit" type="checkbox" bind:checked={pageLicenseInherit} />
    {data.internationalization?.["wiki-page-lock.license-inherit"]}
  </label>

  <div class={["page-license-fields", { inherited: pageLicenseInherit }]}>
    <label class="page-lock-field-label" for="page-license-select">
      {data.internationalization?.["wiki-page-lock.license-select"]}
    </label>
    <select
      id="page-license-select"
      bind:value={pageLicense}
      disabled={pageLicenseInherit}
    >
      {#each licenseOptionsFor(pageLicense) as option (option.value)}
        <option value={option.value}>{option.label}</option>
      {/each}
    </select>

    {#if pageLicense === "other" && !pageLicenseInherit}
      <label class="page-lock-field-label" for="page-license-other">
        {data.internationalization?.["wiki-page-lock.license-other"]}
      </label>
      <textarea
        id="page-license-other"
        maxlength="300"
        rows="4"
        bind:value={pageLicenseOther}></textarea>
      <p class="settings-note">
        {data.internationalization?.["wiki-page-lock.license-characters-left"]?.replace(
          "300",
          String(300 - pageLicenseOther.length)
        )}
      </p>
    {/if}
  </div>

  {#if pageLayoutState.current === Layout.WIKIDOT}
    <div class="buttons">
      <button
        class="btn btn-primary clickable"
        data-page-license-save
        onclick={setPageLicense}
        type="button"
      >
        {data.internationalization?.["wiki-page-lock.license-save"]}
      </button>
    </div>
  {:else}
    <div class="action-row page-lock-actions">
      <button
        class="action-button page-lock-button clickable"
        data-page-license-save
        onclick={setPageLicense}
        type="button"
      >
        {data.internationalization?.["wiki-page-lock.license-save"]}
      </button>
    </div>
  {/if}
</section>

<h3 class="page-lock-history-header">
  {data.internationalization?.["wiki-page-lock.history"]}
</h3>

{#if lockHistory.length === 0}
  <p class="page-lock-history-none">
    {data.internationalization?.["wiki-page-lock.history-none"]}
  </p>
{:else}
  <div class="lock-history-list">
    <div class="lock-history-row lock-history-header-row">
      <div class="lock-history-attr">
        {data.internationalization?.["wiki-page-lock.history-type"]}
      </div>
      <div class="lock-history-attr">
        {data.internationalization?.["wiki-page-lock.history-user"]}
      </div>
      <div class="lock-history-attr">
        {data.internationalization?.["wiki-page-lock.history-status"]}
      </div>
      <div class="lock-history-attr">
        {data.internationalization?.["wiki-page-lock.history-created"]}
      </div>
      <div class="lock-history-attr">
        {data.internationalization?.["wiki-page-lock.history-expires"]}
      </div>
      <div class="lock-history-attr">
        {data.internationalization?.["wiki-page-lock.history-reason"]}
      </div>
      <div class="lock-history-attr"></div>
    </div>
    {#each lockHistory as lock, index (lock.page_lock_id)}
      {const lockDisplay = $derived(
        resolveLockPermissionDisplay(lock.lock_type, data.internationalization)
      )}
      <div class="lock-history-row">
        <div class="lock-history-attr">
          <div class="lock-history-type-label">{lockDisplay.label}</div>
          <div class="lock-history-type-details" data-lock-permission-details>
            {lockDisplay.description}
          </div>
        </div>
        <div class="lock-history-attr">{lock.user_id}</div>
        <div class="lock-history-attr">
          {data.internationalization?.[getLockStatus(lock, index)]}
        </div>
        <div class="lock-history-attr">
          {new Date(lock.created_at).toLocaleString()}
        </div>
        <div class="lock-history-attr">
          {lock.expires_at ? new Date(lock.expires_at).toLocaleString() : "—"}
        </div>
        <div class="lock-history-attr">{lock.reason || "—"}</div>
        <div class="lock-history-attr">
          {#if getLockStatus(lock, index) === "wiki-page-lock.history-active"}
            {#if pageLayoutState.current === Layout.WIKIDOT}
              <button
                class="btn-remove-lock-text clickable"
                onclick={removeLock}
                type="button"
              >
                {data.internationalization?.["wiki-page-lock.remove"]}
              </button>
            {:else}
              <button
                class="btn-remove-lock clickable"
                onclick={removeLock}
                type="button"
              >
                {data.internationalization?.["wiki-page-lock.remove"]}
              </button>
            {/if}
          {/if}
        </div>
      </div>
    {/each}
  </div>
{/if}

<style lang="scss">
  .page-lock {
    display: flex;
    flex-direction: column;
    gap: 1em;
    align-items: stretch;
    width: 100%;
    padding: 0 0 2em;
  }

  .page-lock-type-group {
    display: flex;
    flex-direction: column;
    gap: 0.5em;
    margin: 0;
  }

  textarea.page-lock-reason {
    min-height: 5em;
    resize: vertical;
    border-radius: 0.25em;
  }

  .page-lock-field-label {
    cursor: pointer;
  }

  input[type="datetime-local"] {
    padding: 0.5em 1em;
    color: var(--wj-text);
    background-color: var(--wj-background);
    border: 1px solid var(--wj-border);
    border-radius: 0.5em;
  }

  .lock-history-list {
    display: table;
    width: 100%;

    .lock-history-header-row,
    .lock-history-row {
      display: table-row;

      .lock-history-attr {
        display: table-cell;
        padding: 0.3em 0.5em;
      }
    }

    .lock-history-header-row .lock-history-attr {
      font-weight: 600;
    }
  }

  .lock-history-type-label {
    font-weight: 600;
  }

  .lock-history-type-details {
    font-size: 0.85em;
    opacity: 0.85;
  }

  .btn-remove-lock-text {
    padding: 0;
    font-size: inherit;
    color: var(--danger, #c0392b);
    text-decoration: none;
    cursor: pointer;
    background: none;
    border: none;

    &:hover {
      text-decoration: underline;
    }
  }

  .btn-remove-lock {
    padding: 0.2em 0.6em;
    color: var(--danger, #c0392b);
    cursor: pointer;
    background: none;
    border: 1px solid var(--danger, #c0392b);
    border-radius: 0.25em;

    &:hover {
      color: var(--wj-background);
      background-color: var(--danger, #c0392b);
    }
  }

  .lock-whitelist,
  .lock-release {
    display: flex;
    flex-direction: column;
    gap: 0.5em;
    padding: 0 0 1.5em;
  }

  .page-lock-whitelist-list {
    display: flex;
    flex-direction: column;
    gap: 0.25em;
    padding: 0;
    margin: 0;
    list-style: none;
  }

  .page-lock-whitelist-entry {
    display: flex;
    gap: 0.75em;
    align-items: center;
  }

  .page-lock-whitelist-add,
  .page-lock-release-grant {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5em;
    align-items: center;
  }

  .page-lock-whitelist-add input,
  .page-lock-release-grant input {
    padding: 0.25em 0.5em;
    color: var(--wj-text);
    background-color: var(--wj-background);
    border: 1px solid var(--wj-border);
    border-radius: 0.25em;
  }

  .page-lock-whitelist-add input {
    width: 8em;
  }

  .page-lock-whitelist-toast,
  .page-lock-release-toast,
  .page-hold-toast {
    color: var(--wj-text-muted, inherit);
  }

  .page-hold {
    display: flex;
    flex-direction: column;
    gap: 0.5em;
    padding: 0 0 1.5em;
  }

  .page-hold-details {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 0.25em 0.75em;
    margin: 0;
  }

  .page-hold-details dt {
    font-weight: 600;
  }

  .page-hold-details dd {
    margin: 0;
  }

  .page-hold-place {
    display: flex;
    flex-direction: column;
    gap: 0.5em;
  }

  .page-restrictions .muted {
    color: var(--wj-text-muted, #666);
  }

  textarea.page-hold-reason {
    min-height: 5em;
    resize: vertical;
    border-radius: 0.25em;
  }
</style>
