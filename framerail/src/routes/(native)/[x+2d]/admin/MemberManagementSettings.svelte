<script lang="ts">
  import { resolve } from "$app/paths"
  import {
    availableQuickPromotionRoles,
    filterMembersByRole,
    summarizeMemberRoles,
    type MemberRoleFilter
  } from "$lib/admin/member-management"
  import { SvelteURLSearchParams } from "svelte/reactivity"

  import type { SiteMemberAccepted } from "$lib/server/deepwell/membership"
  import type { PageProps } from "./$types"

  let { data, actionData = null }: { data: PageProps["data"]; actionData?: unknown } =
    $props()

  type MemberLabelKey =
    | "admin-members"
    | "admin-members.heading"
    | "admin-members.empty"
    | "admin-members.user"
    | "admin-members.joined"
    | "admin-members.join-state"
    | "admin-members.roles"
    | "admin-members.staff-designation"
    | "admin-members.actions"
    | "admin-members.join-state-created-site"
    | "admin-members.join-state-self-joined"
    | "admin-members.join-state-password"
    | "admin-members.join-state-accepted"
    | "admin-members.join-state-invitation"
    | "admin-members.join-state-imported"
    | "admin-members.save-roles"
    | "admin-members.remove-member"
    | "admin-members.remove-reason"
    | "admin-members.no-assignable-roles"
    | "admin-members.role-expires"
    | "admin-members.showing"
    | "admin-members.previous"
    | "admin-members.next"
    | "admin-members.deleted-user"
    | "admin-members.search-label"
    | "admin-members.search-help"
    | "admin-members.search-submit"
    | "admin-members.search-clear"
    | "admin-members.empty-search"

  function label(key: MemberLabelKey): string {
    return data.internationalization[key] ?? key
  }

  function isStaffRole(name: string): boolean {
    return name === "staff"
  }

  function joinStateLabel(accepted: SiteMemberAccepted): string {
    switch (accepted.cause) {
      case "created_site":
        return label("admin-members.join-state-created-site")
      case "self_joined":
        return label("admin-members.join-state-self-joined")
      case "password":
        return label("admin-members.join-state-password")
      case "accepted":
        return label("admin-members.join-state-accepted")
      case "invitation":
        return label("admin-members.join-state-invitation")
      case "imported":
        return label("admin-members.join-state-imported")
    }
  }

  function actionMessage(actionData: unknown): string | null {
    if (!actionData || typeof actionData !== "object") return null
    if (!("memberManagement" in actionData) || !("message" in actionData)) return null
    return typeof actionData.message === "string" ? actionData.message : null
  }

  const memberActionMessage = $derived(actionMessage(actionData))
  const emptySiteMembers = { members: [], total: 0, offset: 0, limit: 25 }
  const siteMembers = $derived(data.siteMembers ?? emptySiteMembers)
  const assignableRoles = $derived(data.roles.filter((role) => !role.is_virtual))
  let roleFilter = $state<MemberRoleFilter>("all")
  const visibleMembers = $derived(filterMembersByRole(siteMembers.members, roleFilter))
  const roleSummary = $derived(summarizeMemberRoles(siteMembers.members, assignableRoles))
  const firstMember = $derived(
    siteMembers.members.length === 0 ? 0 : siteMembers.offset + 1
  )
  const lastMember = $derived(
    Math.min(siteMembers.offset + siteMembers.members.length, siteMembers.total)
  )
  const hasPreviousMembers = $derived(siteMembers.offset > 0)
  const hasNextMembers = $derived(
    siteMembers.offset + siteMembers.limit < siteMembers.total
  )
  const previousMembersOffset = $derived(
    Math.max(0, siteMembers.offset - siteMembers.limit)
  )
  const nextMembersOffset = $derived(siteMembers.offset + siteMembers.limit)
  const membersSearch = $derived(data.membersSearch ?? "")

  function membersPageHref(offset: number): string {
    const params = new SvelteURLSearchParams()
    if (membersSearch) params.set("membersSearch", membersSearch)
    if (offset > 0) params.set("membersOffset", String(offset))
    const query = params.toString()
    const adminPath = resolve("-/admin")
    return query ? `${adminPath}?${query}` : adminPath
  }
</script>

{#if data.siteMembers !== null}
  <section id="wikidot-member-management" class="admin-section">
    <div class="page-header"><h2>{label("admin-members.heading")}</h2></div>
    {#if memberActionMessage}
      <div class="wj-error-panel">
        <p>{memberActionMessage}</p>
      </div>
    {/if}

    <form class="member-search-form" action={resolve("-/admin")} method="GET">
      <div class="member-search-controls">
        <label class="member-search-label" for="member-roster-search">
          {label("admin-members.search-label")}
        </label>
        <input
          id="member-roster-search"
          name="membersSearch"
          type="search"
          maxlength="200"
          value={membersSearch}
        />
        <button type="submit">{label("admin-members.search-submit")}</button>
        {#if membersSearch}
          <a class="member-search-clear" href={resolve("-/admin")}>
            {label("admin-members.search-clear")}
          </a>
        {/if}
      </div>
      <p class="member-search-help">{label("admin-members.search-help")}</p>
    </form>

    {#if assignableRoles.length > 0}
      <form class="member-quick-promote-form" action="?/memberPromote" method="POST">
        <input name="siteId" type="hidden" value={data.site.site_id} />
        <label class="member-search-label" for="member-quick-promote-query">
          Quick promote
        </label>
        <input
          id="member-quick-promote-query"
          name="memberQuery"
          type="text"
          maxlength="200"
          placeholder="Username, slug, or user ID"
          required
        />
        <select name="roleName" aria-label="Role to grant">
          {#each assignableRoles as role (role.role_id)}
            <option value={role.name}>{role.name}</option>
          {/each}
        </select>
        <button class="btn btn-primary btn-small" type="submit">Promote</button>
      </form>
    {/if}

    {#if siteMembers.members.length > 0 && assignableRoles.length > 0}
      <div class="member-role-toolbar">
        <label class="member-role-filter-label" for="member-role-filter">
          Filter by role
        </label>
        <select id="member-role-filter" bind:value={roleFilter}>
          <option value="all">All roles ({siteMembers.members.length})</option>
          {#each roleSummary.roleCounts as item (item.roleId)}
            <option value={String(item.roleId)}>{item.name} ({item.count})</option>
          {/each}
          <option value="unassigned">
            No custom role ({roleSummary.unassignedCount})
          </option>
        </select>
        <div class="member-role-summary-chips" aria-label="Role counts on current page">
          {#each roleSummary.roleCounts as item (item.roleId)}
            <span class="member-role-chip">{item.name}: {item.count}</span>
          {/each}
          {#if roleSummary.unassignedCount > 0}
            <span class="member-role-chip">
              Unassigned: {roleSummary.unassignedCount}
            </span>
          {/if}
        </div>
      </div>
    {/if}

    {#if siteMembers.members.length === 0}
      <p>
        {membersSearch
          ? label("admin-members.empty-search")
          : label("admin-members.empty")}
      </p>
    {:else}
      <div class="member-pagination">
        <span>
          {label("admin-members.showing")}
          {firstMember}-{lastMember} / {siteMembers.total}
        </span>
        <span class="member-pagination-links">
          {#if hasPreviousMembers}
            <!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- query-preserving href built from the resolved admin route -->
            <a href={membersPageHref(previousMembersOffset)}>
              {label("admin-members.previous")}
            </a>
          {/if}
          {#if hasNextMembers}
            <!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- query-preserving href built from the resolved admin route -->
            <a href={membersPageHref(nextMembersOffset)}>
              {label("admin-members.next")}
            </a>
          {/if}
        </span>
      </div>
      <div class="member-table-wrapper">
        <table class="member-table">
          <thead>
            <tr>
              <th>{label("admin-members.user")}</th>
              <th>{label("admin-members.joined")}</th>
              <th>{label("admin-members.join-state")}</th>
              <th>{label("admin-members.roles")}</th>
              <th>{label("admin-members.actions")}</th>
            </tr>
          </thead>
          <tbody>
            {#each visibleMembers as member (member.user_id)}
              <tr data-member-user-id={member.user_id}>
                <td>
                  {#if member.user_slug === null}
                    <span>{label("admin-members.deleted-user")}</span>
                  {:else}
                    <a href={resolve(`-/user/${member.user_slug}`)}>{member.user_name}</a>
                  {/if}
                  <span class="member-user-id">({member.user_id})</span>
                </td>
                <td>
                  <time datetime={member.joined_at}>{member.joined_at.slice(0, 10)}</time>
                </td>
                <td>{joinStateLabel(member.accepted)}</td>
                <td>
                  {#if member.roles.length !== 0}
                    <div class="member-current-roles">
                      {#each member.roles as memberRole (memberRole.role_id)}
                        <span
                          class={[
                            "member-role-chip",
                            {
                              "member-role-chip-designation": isStaffRole(memberRole.name)
                            }
                          ]}
                        >
                          {memberRole.name}
                          {#if isStaffRole(memberRole.name)}
                            <span class="member-role-designation-label">
                              {label("admin-members.staff-designation")}
                            </span>
                          {/if}
                        </span>
                      {/each}
                    </div>
                  {/if}
                  {#if assignableRoles.length === 0}
                    {label("admin-members.no-assignable-roles")}
                  {:else}
                    <details class="member-promotion-menu">
                      <summary class="member-menu-summary member-promotion-summary">
                        Promotion &amp; roles
                      </summary>
                      <form
                        class="member-roles-form"
                        action="?/memberRoles"
                        method="POST"
                      >
                        <input name="siteId" type="hidden" value={data.site.site_id} />
                        <input name="userId" type="hidden" value={member.user_id} />
                        <span class="member-role-options">
                          {#each assignableRoles as role (role.role_id)}
                            <label class="checkbox-label">
                              <input
                                type="checkbox"
                                name="roleIds"
                                value={role.role_id}
                                checked={member.roles.some(
                                  (memberRole) => memberRole.role_id === role.role_id
                                )}
                              />
                              <span class="member-role-checkbox-text">
                                {role.name}
                                {#if isStaffRole(role.name)}
                                  <span class="member-role-designation-label">
                                    {label("admin-members.staff-designation")}
                                  </span>
                                {/if}
                              </span>
                            </label>
                          {/each}
                        </span>
                        <button class="btn btn-primary btn-small" type="submit">
                          {label("admin-members.save-roles")}
                        </button>
                      </form>
                    </details>
                    {#if member.roles.some((role) => role.expires_at !== null)}
                      <div class="member-role-expiry">
                        {#each member.roles.filter((role) => role.expires_at !== null) as role (role.role_id)}
                          <span>
                            {role.name}
                            {label("admin-members.role-expires")}
                            {role.expires_at?.slice(0, 10)}
                          </span>
                        {/each}
                      </div>
                    {/if}
                    {#each availableQuickPromotionRoles(member, assignableRoles) as quickRole (quickRole.role_id)}
                      <form
                        class="member-quick-promote-inline"
                        action="?/memberPromote"
                        method="POST"
                      >
                        <input name="siteId" type="hidden" value={data.site.site_id} />
                        <input name="userId" type="hidden" value={member.user_id} />
                        <input name="roleName" type="hidden" value={quickRole.name} />
                        <button class="btn btn-default btn-small" type="submit">
                          Promote to {quickRole.name}
                        </button>
                      </form>
                    {/each}
                  {/if}
                </td>
                <td>
                  <details class="member-discipline-menu">
                    <summary class="member-menu-summary member-discipline-summary">
                      Disciplinary actions
                    </summary>
                    <div class="member-discipline-panel">
                      <form
                        class="member-remove-form"
                        action="?/memberRemove"
                        method="POST"
                      >
                        <input name="siteId" type="hidden" value={data.site.site_id} />
                        <input name="userId" type="hidden" value={member.user_id} />
                        <label
                          class="control-label"
                          for="member-remove-reason-{member.user_id}"
                        >
                          {label("admin-members.remove-reason")}
                        </label>
                        <input
                          id="member-remove-reason-{member.user_id}"
                          class="text"
                          name="reason"
                          type="text"
                          maxlength="200"
                          required
                        />
                        <button class="btn btn-warning btn-small" type="submit">
                          {label("admin-members.remove-member")}
                        </button>
                      </form>
                      <form
                        class="member-ban-form"
                        action="?/memberRemoveAndBan"
                        method="POST"
                      >
                        <input name="siteId" type="hidden" value={data.site.site_id} />
                        <input name="userId" type="hidden" value={member.user_id} />
                        <label
                          class="control-label"
                          for="member-ban-reason-{member.user_id}"
                        >
                          Ban reason
                        </label>
                        <input
                          id="member-ban-reason-{member.user_id}"
                          class="text"
                          name="publicReason"
                          type="text"
                          maxlength="200"
                          required
                        />
                        <label
                          class="control-label"
                          for="member-ban-private-reason-{member.user_id}"
                        >
                          Private staff note (optional)
                        </label>
                        <input
                          id="member-ban-private-reason-{member.user_id}"
                          class="text"
                          name="privateReason"
                          type="text"
                          maxlength="500"
                        />
                        <button class="btn btn-danger btn-small" type="submit">
                          Remove &amp; ban
                        </button>
                      </form>
                      <a class="member-ban-link" href="#wikidot-blocks-settings">
                        Manage ban
                      </a>
                    </div>
                  </details>
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
  </section>
{/if}

<style>
  .member-search-form {
    margin: 0 0 0.9rem;
  }

  .member-quick-promote-form {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    align-items: center;
    margin: 0 0 0.9rem;
  }

  .member-quick-promote-inline {
    display: inline-block;
    margin: 0.35rem 0.35rem 0 0;
  }

  .member-search-controls {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    align-items: center;
  }

  .member-search-label {
    font-weight: 600;
  }

  .member-search-controls input {
    min-width: 18rem;
    max-width: 100%;
    padding: 0.35rem 0.5rem;
  }

  .member-search-controls button {
    padding: 0.35rem 0.7rem;
  }

  .member-search-clear {
    white-space: nowrap;
  }

  .member-role-toolbar {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem 0.75rem;
    align-items: center;
    margin-bottom: 0.75rem;
  }

  .member-role-filter-label {
    font-weight: 600;
  }

  .member-role-summary-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 0.35rem;
  }

  .member-ban-link {
    display: inline-block;
    margin-top: 0.4rem;
    font-size: 0.9em;
  }

  .member-search-help {
    margin: 0.3rem 0 0;
    font-size: 0.9rem;
    color: #555;
  }

  .member-pagination {
    display: flex;
    gap: 1rem;
    justify-content: space-between;
    margin-bottom: 0.75rem;
  }

  .member-pagination-links {
    display: flex;
    gap: 0.75rem;
  }

  .member-table-wrapper {
    overflow-x: auto;
  }

  .member-table {
    width: 100%;
    border-collapse: collapse;
  }

  .member-table th,
  .member-table td {
    padding: 0.5rem;
    vertical-align: top;
    text-align: left;
    border-bottom: 1px solid #ccc;
  }

  .member-user-id {
    color: #666;
  }

  .member-roles-form,
  .member-remove-form,
  .member-ban-form {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    align-items: flex-start;
  }

  .member-promotion-menu,
  .member-discipline-menu {
    padding: 0.35rem 0.5rem;
    border-radius: 0.25rem;
  }

  .member-promotion-menu {
    background: #f5f8ff;
    border: 1px solid #bfd1ee;
  }

  .member-discipline-menu {
    background: #fff7f7;
    border: 1px solid #e6b8b8;
  }

  .member-menu-summary {
    font-weight: 600;
    cursor: pointer;
  }

  .member-discipline-summary {
    color: #8b1e1e;
  }

  .member-discipline-panel {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    margin-top: 0.5rem;
  }

  .member-role-options {
    display: flex;
    flex-wrap: wrap;
    gap: 0.25rem 0.75rem;
  }

  .member-current-roles {
    display: flex;
    flex-wrap: wrap;
    gap: 0.25rem;
    margin-bottom: 0.5rem;
  }

  .member-role-chip {
    padding: 0.1rem 0.35rem;
    background: #eee;
    border-radius: 0.25rem;
  }

  .member-role-chip-designation {
    background: #eef4ff;
    border: 1px solid #7597c9;
  }

  .member-role-designation-label {
    padding: 0 0.25rem;
    margin-left: 0.25rem;
    font-size: 0.85em;
    color: #294f83;
    border: 1px solid currentcolor;
    border-radius: 0.25rem;
  }

  .member-role-checkbox-text {
    display: inline-flex;
    gap: 0.25rem;
    align-items: center;
  }

  .member-role-expiry {
    display: flex;
    flex-direction: column;
    margin-top: 0.5rem;
    font-size: 0.9em;
    color: #666;
  }
</style>
