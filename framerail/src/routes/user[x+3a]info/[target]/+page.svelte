<script lang="ts">
  import { resolve } from "$app/paths"
  import { errorPopupState } from "$lib/layout/stores.svelte"
  import {
    USER_INFO_TABS,
    initialUserInfoTabState,
    selectUserInfoTab,
    userInfoTabClass
  } from "$lib/user-info-tabs.js"
  import { showUserProfileActionAuthenticationGuard } from "$lib/user-profile-action-auth-guard.js"

  import type { PageProps } from "./$types"

  let { data, form }: PageProps = $props()

  let tabState = $state(initialUserInfoTabState())
  let reportDialogOpen = $state(false)
  let reportTarget = $derived("user" in data ? data.user : undefined)
</script>

{#if data.view === "user_missing" && "error" in data}
  <div id="page-content">
    <div class="error-block">{data.error}</div>
  </div>
{:else if "user" in data && "privateMessageControl" in data}
  <div id="page-content">
    <div class="col-md-3">
      <ul id="ui-tabs" class="nav nav-pills nav-stacked">
        {#each USER_INFO_TABS as tab (tab.id)}
          <li class={userInfoTabClass(tabState, tab.id)}>
            <!-- svelte-ignore a11y_invalid_attribute -->
            <a
              id={tab.id}
              href="javascript:;"
              onclick={(event) => {
                event.preventDefault()
                tabState = selectUserInfoTab(tabState, tab.id)
              }}>{tab.label}</a
            >
          </li>
        {/each}
      </ul>
    </div>

    <div class="col-md-9" data-user-id={data.user.userId}>
      {#if !data.user_session}
        <a
          href={resolve(data.privateMessageControl.authenticationPath)}
          data-action="write-private-message"
          data-target-user-id={data.user.userId}
        >
          {data.privateMessageControl.label}
        </a>

        <!-- svelte-ignore a11y_invalid_attribute -->
        <a
          class="btn btn-default btn-xs"
          href="javascript:;"
          role="button"
          data-action="add-to-contacts"
          data-target-user-id={data.user.userId}
          onclick={(event) => {
            event.preventDefault()
            showUserProfileActionAuthenticationGuard(errorPopupState)
          }}
        >
          <i class="icon-book" aria-hidden="true"></i>
          {data.contactControl.label}
        </a>

        <!-- svelte-ignore a11y_invalid_attribute -->
        <a
          class="btn btn-danger btn-xs pull-right"
          href="javascript:;"
          role="button"
          data-action="flag-user-as-abusive"
          data-target-user-id={data.user.userId}
          onclick={(event) => {
            event.preventDefault()
            showUserProfileActionAuthenticationGuard(errorPopupState)
          }}
        >
          {data.abuseReportControl.label}
        </a>
      {:else}
        <a
          href={resolve(`-/messages/compose?to=${encodeURIComponent(data.user.slug)}`)}
          data-action="write-private-message"
          data-target-user-id={data.user.userId}
        >
          {data.privateMessageControl.label}
        </a>

        {#if data.contactControl.state !== "self"}
          {#if data.contactControl.state === "none"}
            <form method="POST" action="?/contact" style="display: inline">
              <input type="hidden" name="targetUserId" value={data.user.userId} />
              <button
                class="btn btn-default btn-xs"
                type="submit"
                data-action="add-to-contacts"
                data-target-user-id={data.user.userId}
              >
                <i class="icon-book" aria-hidden="true"></i>
                {data.contactControl.label}
              </button>
            </form>
          {:else}
            <span
              class="btn btn-default btn-xs disabled"
              data-contact-state={data.contactControl.state}
              data-target-user-id={data.user.userId}
            >
              <i class="icon-book" aria-hidden="true"></i>
              {data.contactControl.label}
            </span>
          {/if}
        {/if}

        <!-- svelte-ignore a11y_invalid_attribute -->
        <a
          class="btn btn-danger btn-xs pull-right"
          href="javascript:;"
          role="button"
          data-action="flag-user-as-abusive"
          data-target-user-id={data.user.userId}
          onclick={(event) => {
            event.preventDefault()
            reportDialogOpen = true
          }}
        >
          {data.abuseReportControl.label}
        </a>
      {/if}

      {#if (form as any)?.report}
        <div class="report-success" data-report-id={(form as any).report.report_id}>
          Report submitted.
        </div>
      {/if}

      <h1 class="profile-title">
        {#if data.user.avatar}
          <img alt="" src={data.user.avatar} />
        {/if}
        {data.user.name}
      </h1>

      <div id="user-info-area">
        <div class="profile-box">
          <dl class="dl-horizontal">
            <dt>Wikidot user since:</dt>
            <dd><span class="odate">{data.user.createdAt}</span></dd>

            {#if data.user.accountType}
              <dt>Account type:</dt>
              <dd>
                {data.user.accountType === "regular" ? "free" : data.user.accountType}
              </dd>
            {/if}

            {#if data.user.karmaLevel}
              <dt>Karma level:</dt>
              <dd>{data.user.karmaLevel}</dd>
            {/if}
          </dl>
        </div>
      </div>
    </div>
  </div>
{/if}

{#if reportDialogOpen && reportTarget}
  <div
    class="report-dialog"
    role="dialog"
    aria-modal="true"
    aria-labelledby="report-dialog-title"
  >
    <div class="title modal-header" id="report-dialog-title">Flag user</div>
    <div class="content modal-body">
      <h1>Is <em>{reportTarget.name}</em> an abusive user?</h1>
      <p>
        If you think this user violates wikidot.com <a
          href="https://www.wikidot.com/legal:terms-of-service"
          target="_blank"
          rel="noopener noreferrer">Terms of Service</a
        >, posts objectionable content, may offend by his/her actions etc., you can flag
        him/her as abusive.
        <br /><br />
        No user will be automatically blocked, banned nor removed but the responsible authorities
        will be notified about the user and (if necessary) take some action.
        <br /><br />
        Click below to toggle the flag.
      </p>
      <form method="POST" action="?/report">
        <input type="hidden" name="targetUserId" value={reportTarget.userId} />
        <p id="flag-user-options-flag" style="text-align: center">
          <span class="flag-user-ok btn btn-success">This user is OK</span>
          <button class="flag-user-abusive btn btn-default" type="submit"
            >This user is abusive</button
          >
        </p>
      </form>
    </div>
    <div class="button-bar">
      <button type="button" onclick={() => (reportDialogOpen = false)}
        >Close this window</button
      >
    </div>
  </div>
{/if}

<style>
  .report-dialog {
    position: fixed;
    z-index: 1000;
    top: 20%;
    left: 50%;
    width: min(36rem, 90vw);
    padding: 1rem;
    background: white;
    border: 1px solid #999;
    box-shadow: 0 0.25rem 1rem rgb(0 0 0 / 35%);
    transform: translateX(-50%);
  }
</style>
