<script lang="ts">
  import { compatibilityPrivateMessageDestination } from "$lib/wikidot/private-message-destination.js"
  import { errorPopupState } from "$lib/layout/stores.svelte"
  import {
    USER_INFO_TABS,
    initialUserInfoTabState,
    selectUserInfoTab,
    userInfoTabClass
  } from "$lib/user-info-tabs.js"
  import { showUserProfileActionAuthenticationGuard } from "$lib/user-profile-action-auth-guard.js"
  import { activateWikidotFlagUser } from "$lib/wikidot/wikidot-flag-user.js"
  import {
    PRO_BADGE_SRC,
    karmaBadgeSrc,
    karmaBadgeSrcForLabel
  } from "$lib/karma-pro-badges.js"

  import type { PageProps } from "./$types"

  let { data }: PageProps = $props()

  const WIKIDOT_KARMA_DOC_URL = "https://www.wikidot.com/doc:karma"
  const karmaImageSrc = (
    karma: number | undefined,
    karmaLevel: string | undefined
  ) => (karma !== undefined ? karmaBadgeSrc(karma) : karmaBadgeSrcForLabel(karmaLevel))

  let tabState = $state(initialUserInfoTabState())

  const activateFlagUser = (event: MouseEvent, targetUserId: number) => {
    event.preventDefault()
    void activateWikidotFlagUser(targetUserId, {
      showAuthenticationGuard: () =>
        showUserProfileActionAuthenticationGuard(errorPopupState)
    }).catch(() => {})
  }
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
              }}
            >
              {tab.label}
            </a>
          </li>
        {/each}
      </ul>
    </div>

    <div class="col-md-9" data-user-id={data.user.userId}>
      <!-- eslint-disable svelte/no-navigation-without-resolve -- measured compatibility destination carries its route in the fragment -->
      <a
        href={compatibilityPrivateMessageDestination(data.user.userId)}
        data-action="write-private-message"
        data-target-user-id={data.user.userId}
      >
        {data.privateMessageControl.label}
      </a>
      <!-- eslint-enable svelte/no-navigation-without-resolve -->

      {#if !data.user_session}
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
          onclick={(event) => activateFlagUser(event, data.user.userId)}
        >
          {data.abuseReportControl.label}
        </a>
      {:else}
        {#if data.contactControl.state !== "self"}
          {#if data.contactControl.state === "none"}
            <form method="POST" action="?/contact" style:display="inline">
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

        {#if data.blockControl?.canBlock}
          {#if data.blockControl.blockedByMe}
            <form method="POST" action="?/unblockUser" style:display="inline">
              <input type="hidden" name="targetUserId" value={data.user.userId} />
              <button
                class="btn btn-default btn-xs"
                type="submit"
                data-action="unblock-user"
                data-target-user-id={data.user.userId}
              >
                Unblock user
              </button>
            </form>
          {:else}
            <form method="POST" action="?/blockUser" style:display="inline">
              <input type="hidden" name="targetUserId" value={data.user.userId} />
              <button
                class="btn btn-warning btn-xs"
                type="submit"
                data-action="block-user"
                data-target-user-id={data.user.userId}
              >
                Block user
              </button>
            </form>
          {/if}
        {/if}

        <!-- svelte-ignore a11y_invalid_attribute -->
        <a
          class="btn btn-danger btn-xs pull-right"
          href="javascript:;"
          role="button"
          data-action="flag-user-as-abusive"
          data-target-user-id={data.user.userId}
          onclick={(event) => activateFlagUser(event, data.user.userId)}
        >
          {data.abuseReportControl.label}
        </a>
      {/if}

      <h1 class="profile-title">
        {#if data.user.avatar}
          <img alt="" src={data.user.avatar} />
        {/if}
        {data.user.name}
      </h1>
      {#if data.user.staffPositions.length > 0}
        <div class="user-staff-positions" data-testid="user-staff-positions">
          {#each data.user.staffPositions as position (position)}
            <span class="staff-position">{position}</span>
          {/each}
        </div>
      {/if}

      <div id="user-info-area">
        <div class="profile-box">
          <dl class="dl-horizontal">
            {#if data.user.realName}
              <dt>Real name:</dt>
              <dd>{data.user.realName}</dd>
            {/if}

            {#if data.user.gender}
              <dt>Gender:</dt>
              <dd>{data.user.gender}</dd>
            {/if}

            {#if data.user.birthday}
              <dt>Birthday:</dt>
              <dd>{data.user.birthday}</dd>
            {/if}

            {#if data.user.location}
              <dt>From:</dt>
              <dd>{data.user.location}</dd>
            {/if}

            {#if data.user.website && data.user.websiteHref}
              <dt>Website:</dt>
              <!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- user-supplied external website URL -->
              <dd><a href={data.user.websiteHref}>{data.user.website}</a></dd>
            {/if}

            <dt>Wikidot user since:</dt>
            <dd>
              {#if data.user.since}
                <span class={data.user.since.className}>{data.user.since.text}</span>
              {:else}
                <span class="odate">{data.user.createdAt}</span>
              {/if}
            </dd>

            {#if data.user.accountType || data.user.isPro}
              <dt>Account type:</dt>
              <dd>
                {#if data.user.isPro}
                  Pro
                  <img
                    src={PRO_BADGE_SRC}
                    alt="Pro account"
                    class="pro-badge-svg"
                    width="28"
                    height="12"
                  />
                {:else if data.user.accountType}
                  {data.user.accountType === "regular" ? "free" : data.user.accountType}
                {/if}
              </dd>
            {/if}

            {#if data.karmaEnabled && data.user.karmaLevel}
              <dt>Karma level:</dt>
              <dd>
                {data.user.karmaLevel}
                <img
                  src={karmaImageSrc(data.user.karma, data.user.karmaLevel)}
                  alt="karma level"
                  class="karma-badge-svg"
                  width="26"
                  height="12"
                />
                <!-- eslint-disable-next-line svelte/no-navigation-without-resolve, svelte/no-target-blank -- live profile karma link is target="_blank" with no rel -->
                (<a href={WIKIDOT_KARMA_DOC_URL} target="_blank">what is this?</a>)
              </dd>
            {/if}
          </dl>
        </div>
      </div>
    </div>
  </div>
{/if}
