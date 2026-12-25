<script lang="ts">
  import { fromAction } from "svelte/attachments"
  import { enhance } from "$app/forms"
  import { refreshAll } from "$app/navigation"
  import { errorPopupState } from "$lib/layout/stores.svelte"
  import type { PageProps } from "./$types"

  let { data }: { data: PageProps["data"] } = $props()

  type ReviewLabelKey =
    | "admin-review.heading"
    | "admin-review.description"
    | "admin-review.empty"
    | "admin-review.item"
    | "admin-review.type"
    | "admin-review.reporter"
    | "admin-review.reason"
    | "admin-review.report-body"
    | "admin-review.object"
    | "admin-review.field"
    | "admin-review.submitted-value"
    | "admin-review.occurrences"
    | "admin-review.public-reason"
    | "admin-review.outcome"
    | "admin-review.outcome-action-taken"
    | "admin-review.outcome-no-action"
    | "admin-review.outcome-invalid-spam"
    | "admin-review.note"
    | "admin-review.resolve"
    | "admin-review.vandalism-score"
    | "admin-review.score-value"
    | "admin-review.threshold"
    | "admin-review.model-version"
    | "admin-review.heuristic-version"
    | "admin-review.factors"

  function label(key: ReviewLabelKey): string {
    return data.internationalization[key] ?? key
  }

  function applyResult(result: {
    type: string
    data?: { message?: unknown; data?: unknown }
  }): Promise<void> {
    if (result.type === "failure" && result.data?.message) {
      errorPopupState.current = {
        state: true,
        message: String(result.data.message),
        data: result.data.data
      }
    }
    return refreshAll()
  }

  const reviews = $derived(data.moderationReviews ?? [])
</script>

{#if data.moderationReviews !== null}
  <section id="moderation-review" class="admin-section">
    <div class="page-header"><h2>{label("admin-review.heading")}</h2></div>
    <p>{label("admin-review.description")}</p>
    {#if reviews.length === 0}
      <p>{label("admin-review.empty")}</p>
    {:else}
      {#each reviews as review (review.item.review_item_id)}
        {const incidence = $derived(review.incidences[0])}
        <article class="review-item" data-review-item-id={review.item.review_item_id}>
          <h3>{label("admin-review.item")} #{review.item.review_item_id}</h3>
          <dl>
            <dt>{label("admin-review.type")}</dt>
            <dd>{review.item.item_type}</dd>
            <dt>{label("admin-review.object")}</dt>
            <dd>{review.item.object_type}:{review.item.object_id}</dd>
            {#if review.item.reporter_user_id}
              <dt>{label("admin-review.reporter")}</dt>
              <dd>{review.item.reporter_user_id}</dd>
            {/if}
            {#if review.item.report_reason}
              <dt>{label("admin-review.reason")}</dt>
              <dd>{review.item.report_reason}</dd>
            {/if}
            {#if review.item.report_body}
              <dt>{label("admin-review.report-body")}</dt>
              <dd><pre>{review.item.report_body}</pre></dd>
            {/if}
            {#if review.item.field}
              <dt>{label("admin-review.field")}</dt>
              <dd>{review.item.field}</dd>
            {/if}
            <dt>{label("admin-review.occurrences")}</dt>
            <dd>{review.item.occurrence_count}</dd>
            {#if incidence?.public_reason}
              <dt>{label("admin-review.public-reason")}</dt>
              <dd>{incidence.public_reason}</dd>
            {/if}
            {#if incidence}
              <dt>{label("admin-review.submitted-value")}</dt>
              <dd><pre>{incidence.submitted_value}</pre></dd>
            {/if}
            {#if review.vandalism_score}
              {const score = $derived(review.vandalism_score)}
              <dt>{label("admin-review.vandalism-score")}</dt>
              <dd>
                <dl>
                  <dt>{label("admin-review.score-value")}</dt>
                  <dd>{score.score.toFixed(3)}</dd>
                  <dt>{label("admin-review.threshold")}</dt>
                  <dd>{score.threshold.toFixed(3)}</dd>
                  <dt>{label("admin-review.model-version")}</dt>
                  <dd>{score.model_version}</dd>
                  <dt>{label("admin-review.heuristic-version")}</dt>
                  <dd>{score.heuristic_version}</dd>
                  <dt>{label("admin-review.factors")}</dt>
                  <dd><pre>{JSON.stringify(score.factors, null, 2)}</pre></dd>
                </dl>
              </dd>
            {/if}
          </dl>
          <form
            class="editor"
            action="?/moderationReviewResolve"
            method="POST"
            {@attach fromAction(enhance, () => () => {
              return async ({ result, update }) => {
                await applyResult(result)
                await update({ reset: result.type === "success" })
              }
            })}
          >
            <input type="hidden" name="reviewItemId" value={review.item.review_item_id} />
            <label>
              {label("admin-review.outcome")}
              <select name="outcome" required>
                <option value="action_taken">
                  {label("admin-review.outcome-action-taken")}
                </option>
                <option value="no_action">
                  {label("admin-review.outcome-no-action")}
                </option>
                <option value="invalid_spam">
                  {label("admin-review.outcome-invalid-spam")}
                </option>
              </select>
            </label>
            <label>
              {label("admin-review.note")}
              <input name="resolutionNote" maxlength="1000" />
            </label>
            <div class="action-row">
              <button class="btn btn-primary" type="submit">
                {label("admin-review.resolve")}
              </button>
            </div>
          </form>
        </article>
      {/each}
    {/if}
  </section>
{/if}

<style lang="scss">
  .review-item {
    padding: 1rem 0;
    border-top: 1px solid #ddd;

    pre {
      overflow-wrap: anywhere;
      white-space: pre-wrap;
    }
  }
</style>
