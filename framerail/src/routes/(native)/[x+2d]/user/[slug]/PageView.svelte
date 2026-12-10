<script lang="ts">
  import { normalizePublicWebsiteUrl } from "$lib/public-website-url.js"
  import { toIntlLocales } from "$lib/wikidot/wikidot-locale"
  import type { userEditSchema } from "$lib/server/load/user"
  import type { UserVoteHistoryEntry } from "$lib/server/deepwell/vote"
  import type { InferOutput } from "valibot"
  import type { PageData } from "./$types"

  let {
    data,
    userData
  }: { data: PageData; userData: InferOutput<typeof userEditSchema> } = $props()

  let storedAvatar = $derived(
    data.user?.avatar_s3_hash
      ? `https://${data.site_file_domain}/-/avatar/${data.user.user_id}`
      : null
  )
  let previewAvatar = $state<string | null>(null)
  let avatar = $derived(previewAvatar ?? storedAvatar)
  let websiteHref = $derived(normalizePublicWebsiteUrl(userData?.website))

  const votePageHref = (target: number) =>
    `${data.voteHistory?.path ?? ""}?votesPage=${target}`
  const voteValueLabel = (vote: UserVoteHistoryEntry) =>
    vote.rating_system === "stars" || vote.value <= 0
      ? String(vote.value)
      : `+${vote.value}`
  const formatVoteDate = (createdAt: string): string => {
    const locales = data.locales?.length ? data.locales : ["en"]
    return new Date(createdAt).toLocaleString(toIntlLocales(locales), {
      timeZone: "UTC"
    })
  }

  $effect(() => {
    let url: string | undefined
    if (userData?.avatar) {
      url = URL.createObjectURL(userData.avatar)
      previewAvatar = url
    } else {
      previewAvatar = null
    }

    return () => {
      if (url) {
        URL.revokeObjectURL(url)
      }
    }
  })
</script>

<svelte:head>
  <title>{data.user?.name ?? data.user?.slug} | {data?.site?.name}</title>
</svelte:head>

<div class="user-info" data-id={data.user?.user_id}>
  {#if userData?.name}
    <h1 class="user-attribute name">
      {userData.name}
    </h1>
  {/if}

  {#if data.user && "is_platform_banned" in data.user && data.user.is_platform_banned}
    <div class="user-platform-banned-banner" role="status">
      <strong>Account banned</strong>
      {#if data.user.platform_ban_reason}
        <span class="user-platform-banned-reason">
          — {data.user.platform_ban_reason}
        </span>
      {/if}
    </div>
  {/if}

  {#if userData?.realName}
    <div class="user-attribute real-name">
      <span class="user-attribute-label">
        {data.internationalization?.["user-profile-info.real-name"]}
      </span>
      <span class="user-attribute-value">{userData.realName}</span>
    </div>
  {/if}

  {#if userData?.pronouns}
    <div class="user-attribute pronouns">
      <span class="user-attribute-label">
        {data.internationalization?.["user-profile-info.pronouns"]}
      </span>
      <span class="user-attribute-value">{userData.pronouns}</span>
    </div>
  {/if}

  {#if avatar}
    <div class="user-attribute avatar">
      <span class="user-attribute-label">
        {data.internationalization?.["user-profile-info.avatar"]}
      </span>
      <img
        class="user-attribute-value"
        alt={data.internationalization?.avatar}
        src={avatar}
      />
    </div>
  {/if}

  {#if userData?.birthday}
    <div class="user-attribute birthday">
      <span class="user-attribute-label">
        {data.internationalization?.["user-profile-info.birthday"]}
      </span>
      <span class="user-attribute-value">{userData.birthday}</span>
    </div>
  {/if}

  {#if userData?.location}
    <div class="user-attribute location">
      <span class="user-attribute-label">
        {data.internationalization?.["user-profile-info.location"]}
      </span>
      <span class="user-attribute-value">{userData.location}</span>
    </div>
  {/if}

  {#if userData?.website}
    <div class="user-attribute website">
      <span class="user-attribute-label">
        {data.internationalization?.["user-profile-info.website"]}
      </span>
      {#if websiteHref}
        <!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- user-supplied external website URL -->
        <a class="user-attribute-value website-link" href={websiteHref}>
          {userData.website}
        </a>
      {:else}
        <span class="user-attribute-value">{userData.website}</span>
      {/if}
    </div>
  {/if}

  {#if userData?.userPage}
    <div class="user-attribute user-page">
      <span class="user-attribute-label">
        {data.internationalization?.["user-profile-info.user-page"]}
      </span>
      <span class="user-attribute-value">{userData.userPage}</span>
    </div>
  {/if}

  {#if userData?.biography}
    <div class="user-attribute biography">
      <span class="user-attribute-label">
        {data.internationalization?.["user-profile-info.biography"]}
      </span>
      <span class="user-attribute-value">{userData.biography}</span>
    </div>
  {/if}

  {#if userData?.locales}
    <div class="user-attribute locales">
      <span class="user-attribute-label">
        {data.internationalization?.["user-profile-info.locales"]}
      </span>
      <span class="user-attribute-value">{userData.locales.split(" ").join(", ")}</span>
    </div>
  {/if}
</div>

{#if data.voteHistory}
  <section class="user-votes" aria-labelledby="user-votes-heading">
    <h2 id="user-votes-heading">
      {data.internationalization?.["user-profile-votes"]}
    </h2>

    {#if data.voteHistory.total > 0}
      <p class="user-votes-count">
        {data.internationalization?.["user-profile-votes-count"]}
      </p>

      <table class="user-votes-table">
        <thead>
          <tr>
            <th scope="col">
              {data.internationalization?.["user-profile-votes-page"]}
            </th>
            <th scope="col">
              {data.internationalization?.["user-profile-votes-value"]}
            </th>
            <th scope="col">
              {data.internationalization?.["user-profile-votes-date"]}
            </th>
          </tr>
        </thead>
        <tbody>
          {#each data.voteHistory.entries as vote (vote.page_vote_id)}
            <tr
              class="user-vote"
              data-page-id={vote.page_id}
              data-page-vote-id={vote.page_vote_id}
            >
              <td class="user-vote-page">
                <!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- article slugs are runtime data -->
                <a href={`/${vote.page_slug}`}>{vote.page_title || vote.page_slug}</a>
              </td>
              <td class="user-vote-value" data-rating-system={vote.rating_system}>
                {voteValueLabel(vote)}
              </td>
              <td class="user-vote-date">
                <time datetime={vote.created_at}>
                  {formatVoteDate(vote.created_at)}
                </time>
              </td>
            </tr>
          {/each}
        </tbody>
      </table>

      {#if data.voteHistory.pageCount > 1}
        <nav class="user-votes-pagination">
          {#if data.voteHistory.hasPrevious}
            <!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- current profile route with a page query -->
            <a href={votePageHref(data.voteHistory.page - 1)} rel="prev">
              {data.internationalization?.["user-profile-votes-previous"]}
            </a>
          {/if}
          {#if data.voteHistory.hasNext}
            <!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- current profile route with a page query -->
            <a href={votePageHref(data.voteHistory.page + 1)} rel="next">
              {data.internationalization?.["user-profile-votes-next"]}
            </a>
          {/if}
        </nav>
      {/if}
    {:else}
      <p class="user-votes-empty">
        {data.internationalization?.["user-profile-votes-empty"]}
      </p>
    {/if}
  </section>
{/if}

{#if (data.sites && data.sites.length > 0) || (data.siteBans && data.siteBans.length > 0)}
  <section class="user-sites" aria-labelledby="user-sites-heading">
    <h2 id="user-sites-heading">Sites</h2>

    {#if data.sites && data.sites.length > 0}
      <ul class="user-site-memberships">
        {#each data.sites as membership (membership.site_id)}
          <li class="user-site-membership" data-site-id={membership.site_id}>
            <span class="site-name">{membership.site_name}</span>
            <span class="site-slug">({membership.site_slug})</span>
          </li>
        {/each}
      </ul>
    {/if}

    {#if data.siteBans && data.siteBans.length > 0}
      <h3>Site bans</h3>
      <ul class="user-site-bans">
        {#each data.siteBans as ban (ban.site_id)}
          <li class="user-site-ban" data-site-id={ban.site_id}>
            <strong class="site-name">{ban.site_name}</strong>
            <span class="ban-duration">
              {#if ban.banned_until}
                Temporary (until {ban.banned_until}{#if ban.duration_days !== null}, {ban.duration_days}d{/if})
              {:else}
                Permanent
              {/if}
            </span>
            {#if ban.public_reason}
              <span class="ban-reason">{ban.public_reason}</span>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
  </section>
{/if}
