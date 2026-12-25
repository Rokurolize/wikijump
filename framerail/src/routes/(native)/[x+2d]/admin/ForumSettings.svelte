<script lang="ts">
  import { fromAction } from "svelte/attachments"
  import { enhance } from "$app/forms"
  import { discussionFormValues } from "$lib/admin-forum.js"
  import { errorPopupState } from "$lib/layout/stores.svelte"
  import { superForm } from "sveltekit-superforms"
  import { untrack } from "svelte"

  import type { PageProps } from "./$types"

  let { data }: { data: PageProps["data"] } = $props()

  type ForumLabelKey =
    | "admin-forum.enabled-heading"
    | "admin-forum.enabled-description"
    | "admin-forum.enabled-toggle"
    | "admin-forum.enabled-submit"
    | "admin-forum.disabled-notice"
    | "admin-forum.signatures-enabled-heading"
    | "admin-forum.signatures-enabled-description"
    | "admin-forum.signatures-enabled-toggle"
    | "admin-forum.signatures-enabled-submit"
    | "admin-forum.signatures-disabled-notice"
    | "admin-forum.tier-locks-heading"
    | "admin-forum.tier-locks-description"
    | "admin-forum.tier-lock"
    | "admin-forum.tier-unlock"
    | "admin-forum.tier-locked"
    | "admin-forum.tier-reason"
    | "admin-forum.tier-reason-placeholder"
    | "admin-forum.tier-no-forums"

  function label(key: ForumLabelKey): string {
    return data.internationalization[key] ?? key
  }

  const { form: forumNestingFormData, enhance: enhanceForumNesting } = superForm(
    untrack(() => data.forumNestingForm),
    {
      dataType: "json",
      resetForm: false,
      onSubmit: async ({ jsonData }) => {
        jsonData({
          ...$forumNestingFormData,
          siteId: data.site.site_id,
          expectedSettingsRevision: data.site.settings_revision
        })
      },
      onResult: async ({ result }) => {
        if (result.type === "success" && result.data?.res) {
          data.site = result.data.res
        }
        if (result.type === "failure" && result.data) {
          errorPopupState.current = {
            state: true,
            message: result.data?.message,
            data: result.data?.data
          }
        }
      }
    }
  )

  const { form: discussionFormData, enhance: enhanceDiscussion } = superForm(
    untrack(() => data.discussionForm),
    {
      dataType: "json",
      resetForm: false,
      onSubmit: async ({ jsonData }) => {
        jsonData({
          ...$discussionFormData,
          siteId: data.site.site_id
        })
      },
      onResult: async ({ result }) => {
        if (result.type === "success" && result.data?.res) {
          const updatedCategory = result.data.res
          const categoryIndex = data.categories.findIndex(
            (category) => category.category_id === updatedCategory.category_id
          )
          if (categoryIndex !== -1) {
            data.categories[categoryIndex] = updatedCategory
            $discussionFormData.expectedSettingsRevision =
              updatedCategory.settings_revision
          }
        }
        if (result.type === "failure" && result.data) {
          errorPopupState.current = {
            state: true,
            message: result.data?.message,
            data: result.data?.data
          }
        }
      }
    }
  )

  function loadDiscussionCategory(categoryId: number) {
    const category = data.categories.find(
      (candidate) => candidate.category_id === categoryId
    )
    if (!category) return
    const values = discussionFormValues(category)
    $discussionFormData.categoryId = values.categoryId
    $discussionFormData.expectedSettingsRevision = category.settings_revision
    $discussionFormData.state = values.state
  }

  function handleDiscussionCategoryChange() {
    loadDiscussionCategory($discussionFormData.categoryId)
  }

  $effect(() => {
    $forumNestingFormData.siteId = data.site.site_id
    $forumNestingFormData.expectedSettingsRevision = data.site.settings_revision
    $forumNestingFormData.maxNestLevel = data.site.forum_max_nest_level
  })

  $effect(() => {
    if (
      data.categories.length > 0 &&
      !data.categories.some(
        (category) => category.category_id === $discussionFormData.categoryId
      )
    ) {
      loadDiscussionCategory(data.categories[0].category_id)
    }
  })
</script>

<section id="forum-availability-settings" class="admin-section">
  <div class="page-header"><h2>{label("admin-forum.enabled-heading")}</h2></div>
  <p>{label("admin-forum.enabled-description")}</p>
  {#if !data.site_settings.forum_enabled}
    <p class="forum-disabled-notice">{label("admin-forum.disabled-notice")}</p>
  {/if}
  <form class="editor" action="?/forumEnabled" method="POST">
    <input name="siteId" type="hidden" value={data.site.site_id} />
    <input
      name="expectedSettingsRevision"
      type="hidden"
      value={data.site.settings_revision}
    />
    <label class="control-label" for="forum-enabled">
      {label("admin-forum.enabled-toggle")}
    </label>
    <input
      id="forum-enabled"
      name="forumEnabled"
      type="checkbox"
      value="on"
      checked={data.site_settings.forum_enabled}
    />
    <div class="action-row">
      <button type="submit">{label("admin-forum.enabled-submit")}</button>
    </div>
  </form>
</section>

<section id="forum-signatures-settings" class="admin-section">
  <div class="page-header">
    <h2>{label("admin-forum.signatures-enabled-heading")}</h2>
  </div>
  <p>{label("admin-forum.signatures-enabled-description")}</p>
  {#if !data.site_settings.forum_signatures_enabled}
    <p class="forum-disabled-notice">
      {label("admin-forum.signatures-disabled-notice")}
    </p>
  {/if}
  <form class="editor" action="?/forumSignaturesEnabled" method="POST">
    <input name="siteId" type="hidden" value={data.site.site_id} />
    <input
      name="expectedSettingsRevision"
      type="hidden"
      value={data.site.settings_revision}
    />
    <label class="control-label" for="forum-signatures-enabled">
      {label("admin-forum.signatures-enabled-toggle")}
    </label>
    <input
      id="forum-signatures-enabled"
      name="forumSignaturesEnabled"
      type="checkbox"
      value="on"
      checked={data.site_settings.forum_signatures_enabled}
    />
    <div class="action-row">
      <button type="submit">{label("admin-forum.signatures-enabled-submit")}</button>
    </div>
  </form>
</section>

<section id="forum-settings" class="admin-section">
  <h2>Forum settings</h2>
  <p>Choose the maximum nesting level for forum replies, from flat to ten levels.</p>

  <form
    class="editor forum-nesting-editor"
    action="?/forumNesting"
    method="POST"
    {@attach fromAction(enhanceForumNesting)}
  >
    <label for="max-nest-level">Maximum nesting level</label>
    <select
      id="max-nest-level"
      name="maxNestLevel"
      bind:value={$forumNestingFormData.maxNestLevel}
    >
      {#each Array.from({ length: 11 }, (_, value) => value) as level (level)}
        <option value={level}>{level}</option>
      {/each}
    </select>
    <input name="siteId" type="hidden" bind:value={$forumNestingFormData.siteId} />
    <div class="action-row editor-actions">
      <button
        id="sm-forum-nesting-save"
        class="action-button editor-button button-save clickable"
        type="submit"
      >
        Save changes
      </button>
    </div>
  </form>
</section>

<section id="per-page-discussion-settings" class="admin-section">
  <h2>Per page discussion</h2>
  <p>Choose whether pages in each category receive a dedicated Discuss action.</p>

  {#if data.categories.length > 0}
    {const discussionCategory = $derived(
      data.categories.find(
        (category) => category.category_id === $discussionFormData.categoryId
      )
    )}
    <form
      class="editor discussion-editor"
      action="?/discussion"
      method="POST"
      {@attach fromAction(enhanceDiscussion)}
    >
      <label for="sm-forum-perpage-cats">Category</label>
      <select
        id="sm-forum-perpage-cats"
        name="categoryId"
        onchange={handleDiscussionCategoryChange}
        bind:value={$discussionFormData.categoryId}
      >
        {#each data.categories as category (category.category_id)}
          <option value={category.category_id}>{category.slug}</option>
        {/each}
      </select>

      {#if discussionCategory?.slug !== "_default"}
        <label class="radio-label">
          <input
            name="state"
            type="radio"
            value="default"
            bind:group={$discussionFormData.state}
          />
          default
        </label>
      {/if}
      <label class="radio-label">
        <input
          id={`cat234-${$discussionFormData.categoryId}-e`}
          name="state"
          type="radio"
          value="enable"
          bind:group={$discussionFormData.state}
        />
        enable
      </label>
      <label class="radio-label">
        <input
          id={`cat234-${$discussionFormData.categoryId}-d`}
          name="state"
          type="radio"
          value="disable"
          bind:group={$discussionFormData.state}
        />
        disable
      </label>

      <input name="siteId" type="hidden" bind:value={$discussionFormData.siteId} />
      <div class="action-row editor-actions">
        <button
          id="sm-forum-perpage-save"
          class="action-button editor-button button-save clickable"
          type="submit"
        >
          Save changes
        </button>
      </div>
    </form>
  {:else}
    <p>No page categories are available.</p>
  {/if}
</section>

<section id="forum-tier-lock-settings" class="admin-section">
  <div class="page-header">
    <h2>{label("admin-forum.tier-locks-heading")}</h2>
  </div>
  <p>{label("admin-forum.tier-locks-description")}</p>

  {#if data.forumStructure?.length}
    {#each data.forumStructure as group (group.forum_group_id)}
      <div class="forum-tier-lock-group">
        <div class="forum-tier-lock-row">
          <strong>{group.name}</strong>
          {#if group.active_lock}
            <span class="forum-tier-lock-status">{label("admin-forum.tier-locked")}</span>
            {#if group.active_lock.reason}
              <span class="forum-tier-lock-reason">({group.active_lock.reason})</span>
            {/if}
            <form
              method="POST"
              action="?/forumGroupUnlock"
              {@attach fromAction(enhance)}
              class="forum-tier-lock-form"
            >
              <input type="hidden" name="siteId" value={data.site.site_id} />
              <input type="hidden" name="forumGroupId" value={group.forum_group_id} />
              <button type="submit">{label("admin-forum.tier-unlock")}</button>
            </form>
          {:else}
            <form
              method="POST"
              action="?/forumGroupLock"
              {@attach fromAction(enhance)}
              class="forum-tier-lock-form"
            >
              <input type="hidden" name="siteId" value={data.site.site_id} />
              <input type="hidden" name="forumGroupId" value={group.forum_group_id} />
              <input type="hidden" name="lockType" value="permission-only" />
              <input
                type="text"
                name="reason"
                placeholder={label("admin-forum.tier-reason-placeholder")}
                aria-label={label("admin-forum.tier-reason")}
              />
              <button type="submit">{label("admin-forum.tier-lock")}</button>
            </form>
          {/if}
        </div>

        {#each group.categories as category (category.forum_category_id)}
          <div class="forum-tier-lock-row forum-tier-lock-category">
            <span>{category.name}</span>
            {#if category.active_lock}
              <span class="forum-tier-lock-status">
                {label("admin-forum.tier-locked")}
              </span>
              {#if category.active_lock.reason}
                <span class="forum-tier-lock-reason">
                  ({category.active_lock.reason})
                </span>
              {/if}
              <form
                method="POST"
                action="?/forumCategoryUnlock"
                {@attach fromAction(enhance)}
                class="forum-tier-lock-form"
              >
                <input type="hidden" name="siteId" value={data.site.site_id} />
                <input
                  type="hidden"
                  name="forumCategoryId"
                  value={category.forum_category_id}
                />
                <button type="submit">{label("admin-forum.tier-unlock")}</button>
              </form>
            {:else}
              <form
                method="POST"
                action="?/forumCategoryLock"
                {@attach fromAction(enhance)}
                class="forum-tier-lock-form"
              >
                <input type="hidden" name="siteId" value={data.site.site_id} />
                <input
                  type="hidden"
                  name="forumCategoryId"
                  value={category.forum_category_id}
                />
                <input type="hidden" name="lockType" value="permission-only" />
                <input
                  type="text"
                  name="reason"
                  placeholder={label("admin-forum.tier-reason-placeholder")}
                  aria-label={label("admin-forum.tier-reason")}
                />
                <button type="submit">{label("admin-forum.tier-lock")}</button>
              </form>
            {/if}
          </div>
        {/each}
      </div>
    {/each}
  {:else}
    <p>{label("admin-forum.tier-no-forums")}</p>
  {/if}
</section>

<style>
  .forum-tier-lock-group {
    padding: 0.75rem;
    margin-bottom: 0.75rem;
    border: 1px solid var(--admin-border, #ccc);
  }

  .forum-tier-lock-row {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    align-items: center;
    margin-bottom: 0.5rem;
  }

  .forum-tier-lock-category {
    margin-left: 1.5rem;
  }

  .forum-tier-lock-form {
    display: inline-flex;
    gap: 0.5rem;
    align-items: center;
  }

  .forum-tier-lock-status {
    font-weight: 600;
  }
</style>
