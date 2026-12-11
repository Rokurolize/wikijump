<script lang="ts">
  import { deserialize } from "$app/forms"
  import { errorPopupState } from "$lib/layout/stores.svelte"
  import { getPageLayoutContext } from "$lib/layout/page-layout-context"
  import { Layout } from "$lib/types"
  import { SvelteMap } from "svelte/reactivity"

  import type { PageProps } from "./$types"
  import type { Nullable, Optional, PageVoteModel } from "$lib/types"
  import type { PageScore } from "$lib/server/deepwell/page"

  let { data }: PageProps = $props()

  const pageLayoutContext = getPageLayoutContext()
  const pageRating = $derived(data.page_rating)

  let showVoteList = $state<boolean>(false)
  let voteMap = new SvelteMap<number, PageVoteModel>()
  let voteRating = $state<number>()
  let scoreHidden = $state<boolean>(false)
  let currentVote = $state<number>()
  let currentVoteRequest = 0
  let whoRatedBody = $state<string>("")

  async function getWikidotWhoRated() {
    const pageId = data.page?.page_id
    if (pageId === undefined) return
    const response = await fetch("/ajax-module-connector.php", {
      method: "POST",
      headers: { "content-type": "application/x-www-form-urlencoded" },
      body: new URLSearchParams({
        moduleName: "pagerate/WhoRatedPageModule",
        pageId: String(pageId)
      })
    })
    const result = (await response.json()) as {
      status: string
      body?: string
      message?: string
    }
    if (response.ok && result.status === "ok" && typeof result.body === "string") {
      whoRatedBody = result.body
      showVoteList = true
      return
    }
    errorPopupState.current = {
      state: true,
      message: result.message ?? "Unable to list page ratings",
      data: {}
    }
  }

  async function getVoteList() {
    const res = await fetch(`?/voteGet`, {
      method: "POST",
      body: JSON.stringify({
        siteId: data.site.site_id,
        pageId: data.page?.page_id,
        slug: data.page?.slug
      })
    }).then((res) => res.text())

    const result = deserialize<
      { res: PageVoteModel[] },
      { message: string; code: string; data: Record<string, unknown> }
    >(res)

    if (result.type === "failure" && result.data?.message) {
      errorPopupState.current = {
        state: true,
        message: result.data.message,
        data: result.data.data
      }
    } else if (result.type === "success" && result.data?.res) {
      voteMap.clear()
      result.data.res.forEach((vote) => {
        voteMap.set(vote.user_id, vote)
      })
    }
  }

  async function castVote(value = 0) {
    const res = await fetch(`?/voteCast`, {
      method: "POST",
      body: JSON.stringify({
        pageId: data.page?.page_id,
        value
      })
    }).then((res) => res.text())

    const result = deserialize<
      { res: Optional<PageVoteModel> },
      { message: string; code: string; data: Record<string, unknown> }
    >(res)

    if (result.type === "failure" && result.data?.message) {
      errorPopupState.current = {
        state: true,
        message: result.data.message,
        data: result.data.data
      }
    } else if (result.type === "success") {
      currentVoteRequest += 1
      currentVote = result.data?.res?.value ?? value
      await fetchVoteRating()
    }
  }

  async function cancelVote() {
    const res = await fetch(`?/voteCancel`, {
      method: "POST",
      body: JSON.stringify({
        pageId: data.page?.page_id
      })
    }).then((res) => res.text())

    const result = deserialize<
      { res: PageVoteModel },
      { message: string; code: string; data: Record<string, unknown> }
    >(res)

    if (result.type === "failure" && result.data?.message) {
      errorPopupState.current = {
        state: true,
        message: result.data.message,
        data: result.data.data
      }
    } else if (result.type === "success") {
      currentVoteRequest += 1
      currentVote = undefined
      await fetchVoteRating()
    }
  }

  async function fetchCurrentVote() {
    const pageId = data.page?.page_id
    if (pageId === undefined) return
    const request = ++currentVoteRequest
    const res = await fetch(`?/voteCurrent`, {
      method: "POST",
      body: JSON.stringify({
        siteId: data.site.site_id,
        pageId
      })
    }).then((res) => res.text())

    const result = deserialize<
      { res: Nullable<PageVoteModel> },
      { message: string; code: string; data: Record<string, unknown> }
    >(res)

    if (request !== currentVoteRequest) return

    if (result.type === "failure" && result.data?.message) {
      errorPopupState.current = {
        state: true,
        message: result.data.message,
        data: result.data.data
      }
    } else if (result.type === "success") {
      currentVote = result.data?.res?.value
    }
  }

  async function fetchVoteRating() {
    const res = await fetch(`?/score`, {
      method: "POST",
      body: JSON.stringify({})
    }).then((res) => res.text())

    const result = deserialize<
      { res: PageScore },
      { message: string; code: string; data: Record<string, unknown> }
    >(res)

    if (result.type === "failure" && result.data?.message) {
      errorPopupState.current = {
        state: true,
        message: result.data.message,
        data: result.data.data
      }
    } else if (result.type === "success" && result.data?.res) {
      voteRating = result.data.res.score ?? undefined
      scoreHidden = Boolean(
        result.data.res.score_hidden || result.data.res.score === null
      )
    }
  }

  function starAsset(index: number) {
    const threshold = index + 1
    const rating = voteRating ?? 0
    const asset =
      rating >= threshold
        ? "star-on.png"
        : rating >= threshold - 0.5
          ? "star-half.png"
          : "star-off.png"
    return `/common--images/jquery-raty/${asset}`
  }

  $effect(() => {
    fetchVoteRating()
    fetchCurrentVote()
  })
</script>

{#if pageLayoutContext.current === Layout.WIKIDOT}
  <h1 class="page-vote-header">
    {data.internationalization["wiki-page-vote"]}
  </h1>
  <p>{data.internationalization["wiki-page-vote.description"]}</p>
  <div class="page-rate-widget-area">
    {#if pageRating.rating_type === "stars"}
      <div class="page-rate-widget">
        <div
          style:cursor="pointer"
          style:width="100px"
          class="page-rate-widget-start"
          data-rating={voteRating ?? 0}
        >
          {#each ["Poor", "Fair", "Good", "Very Good", "Excellent"] as title, index (title)}
            <button
              class="star-button"
              aria-pressed={currentVote === index + 1}
              class:voted={currentVote === index + 1}
              onclick={() => castVote(index + 1)}
              {title}
              type="button"
            >
              <img alt={`${index + 1}`} src={starAsset(index)} />
            </button>{#if index < 4}&nbsp;{/if}
          {/each}
          <input name="score" type="hidden" />
        </div>
      </div>
    {:else}
      <div class="page-rate-widget-box">
        <span class="rate-points">
          {data.internationalization["wiki-page-vote.score"]}&nbsp;
          <span class="number prw54353">{scoreHidden ? "hidden" : voteRating}</span>
        </span><span class="rateup btn btn-default">
          <!-- svelte-ignore a11y_invalid_attribute -->
          <a
            href="javascript:;"
            aria-pressed={currentVote === 1}
            class:voted={currentVote === 1}
            onclick={() => castVote(1)}
            aria-label={data.internationalization["wiki-page-vote.like"]}
            role="button"
            title={data.internationalization["wiki-page-vote.like"]}
            type="button"
          >
            +
          </a>
        </span>{#if pageRating.rating_type === "plus_minus"}<span
            class="ratedown btn btn-default"
          >
            <!-- svelte-ignore a11y_invalid_attribute -->
            <a
              href="javascript:;"
              aria-pressed={currentVote === -1}
              class:voted={currentVote === -1}
              onclick={() => castVote(-1)}
              aria-label={data.internationalization["wiki-page-vote.dislike"]}
              role="button"
              title={data.internationalization["wiki-page-vote.dislike"]}
              type="button"
            >
              –
            </a>
          </span>{/if}<span class="cancel btn btn-default">
          <!-- svelte-ignore a11y_invalid_attribute -->
          <a
            href="javascript:;"
            onclick={cancelVote}
            aria-label={data.internationalization["wiki-page-vote.cancel"]}
            title={data.internationalization["wiki-page-vote.cancel"]}
            type="button"
          >
            x
          </a>
        </span>
      </div>
    {/if}
  </div>
  {#if pageRating.visibility === "visible"}
    <p>
      <!-- svelte-ignore a11y_invalid_attribute -->
      <a href="javascript:;" onclick={getWikidotWhoRated}>
        {data.internationalization["wiki-page-vote.who-rated"]}
      </a>
    </p>
    <div id="who-rated-page-area">
      {#if showVoteList}
        {@html whoRatedBody}
      {/if}
    </div>
  {/if}
{:else}
  <h2 class="page-vote-header">
    {data.internationalization["wiki-page-vote"]}
  </h2>
  <div class="vote-panel">
    <div class="action-row vote-action">
      {#if pageRating.visibility === "visible"}
        <button
          class="action-button view-vote-list clickable"
          onclick={() =>
            getVoteList().then(() => {
              showVoteList = true
            })}
          type="button"
        >
          {data.internationalization["wiki-page-vote.list"]}
        </button>
      {/if}
      <div class="action-button vote-rating">
        <span class="vote-desc">
          {data.internationalization["wiki-page-vote.score"]}
        </span>
        <span class="vote-rating-number">{voteRating}</span>
      </div>
      <div class="action-button cast-vote">
        <span class="vote-desc">
          {data.internationalization["wiki-page-vote.set"]}
        </span>
        {#if pageRating.rating_type === "stars"}
          {#each [1, 2, 3, 4, 5] as value (value)}
            <button
              class="vote-subbutton clickable"
              aria-pressed={currentVote === value}
              class:voted={currentVote === value}
              onclick={() => castVote(value)}
              type="button"
            >
              {value}
            </button>
          {/each}
        {:else}
          <button
            class="vote-subbutton clickable"
            aria-pressed={currentVote === 1}
            class:voted={currentVote === 1}
            onclick={() => castVote(1)}
            type="button"
          >
            +1
          </button>
          {#if pageRating.rating_type === "plus_minus"}
            <button
              class="vote-subbutton clickable"
              aria-pressed={currentVote === -1}
              class:voted={currentVote === -1}
              onclick={() => castVote(-1)}
              type="button"
            >
              -1
            </button>
          {/if}
        {/if}
      </div>
      <button
        class="action-button remove-vote clickable"
        onclick={cancelVote}
        type="button"
      >
        {data.internationalization["wiki-page-vote.remove"]}
      </button>
    </div>
    {#if showVoteList}
      <ul class="vote-list">
        {#each [...voteMap].sort((a, b) => b[0] - a[0]) as [userId, vote] (vote.page_vote_id)}
          <li class="vote-item" data-id={vote.page_vote_id} data-user-id={userId}>
            {data.internationalization["wiki-page-vote.user"]}
            {vote.user_id}: {vote.value}
            <time class="vote-created-at" datetime={vote.created_at}>
              {new Date(vote.created_at).toLocaleString()}
            </time>
          </li>
        {/each}
      </ul>
    {/if}
  </div>
{/if}

<style global lang="scss">
  .page-rate-widget-area {
    text-align: center;
  }

  .page-rate-widget-box a.voted,
  .vote-subbutton.voted {
    box-shadow: inset 0 0 0 2px currentColor;
  }

  .page-rate-widget-start .star-button {
    padding: 0;
    color: inherit;
    cursor: pointer;
    background: none;
    border: 0;
  }

  .page-rate-widget-start .star-button.voted img {
    outline: 2px solid currentColor;
    outline-offset: -2px;
  }
</style>
