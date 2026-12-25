<script lang="ts">
  import { fromAction } from "svelte/attachments"
  import { refreshAll } from "$app/navigation"
  import {
    formatPermissionCategory,
    groupRolePermissions,
    initialSelectedRolePermissions,
    permissionKey,
    resolveParentRoleName
  } from "$lib/admin/role-permissions"
  import { errorPopupState } from "$lib/layout/stores.svelte"
  import { untrack } from "svelte"
  import { superForm } from "sveltekit-superforms"

  import type { PageProps } from "./$types"

  let { data, actionData = null }: { data: PageProps["data"]; actionData?: unknown } =
    $props()

  function getRoleActionMessage(actionData: unknown): string | null {
    if (!actionData || typeof actionData !== "object") return null
    if (!("roleId" in actionData) || !("message" in actionData)) return null
    if (!("code" in actionData) || actionData.code !== 3110) return null
    return typeof actionData.message === "string" ? actionData.message : null
  }

  let roleActionMessage = $derived(getRoleActionMessage(actionData))

  const { form, enhance } = superForm(
    untrack(() => data.roleForm),
    {
      dataType: "json",
      resetForm: false,
      onSubmit: async ({ jsonData }) => {
        jsonData({ ...$form, siteId: data.site.site_id })
      },
      onResult: async ({ result }) => {
        if (result.type === "success" && result.data?.res) await refreshAll()
        if (result.type === "failure" && result.data) {
          errorPopupState.current = {
            state: true,
            message: result.data.message,
            data: result.data.data
          }
        }
      }
    }
  )

  let selectedPermissions = $derived(initialSelectedRolePermissions(data.rolePermissions))

  $effect(() => {
    $form.siteId = data.site.site_id
    $form.name = ""
    $form.description = ""
    $form.parentRoleId =
      data.roles.find((role) => !role.is_virtual)?.role_id ?? data.roles[0]?.role_id ?? 0
  })
</script>

<section id="wikidot-permissions-settings" class="admin-section">
  <div class="page-header"><h2>Permissions</h2></div>
  {#if roleActionMessage}
    <div class="wj-error-panel">
      <p>{roleActionMessage} Reload the admin page and retry.</p>
    </div>
  {/if}
  <h3>Create a role</h3>
  {#if data.roles.length === 0}
    <p>No roles are available to use as a parent.</p>
  {:else}
    <form
      class="editor"
      action="?/roleCreate"
      method="POST"
      {@attach fromAction(enhance)}
    >
      <label class="control-label" for="role-name">Role name</label>
      <input
        id="role-name"
        class="text"
        type="text"
        maxlength="100"
        bind:value={$form.name}
      />
      <label class="control-label" for="role-description">Description</label>
      <textarea
        id="role-description"
        class="text"
        maxlength="500"
        bind:value={$form.description}></textarea>
      <label class="control-label" for="role-parent">Inherits from</label>
      <select id="role-parent" bind:value={$form.parentRoleId}>
        {#each data.roles.filter((role) => !role.is_virtual) as role (role.role_id)}
          <option value={role.role_id}>{role.name}</option>
        {/each}
      </select>
      <div class="action-row">
        <button class="btn btn-primary" type="submit">Create role</button>
      </div>
    </form>
  {/if}

  <h3>Site roles</h3>
  {#if data.roles.length === 0}
    <p>No roles are configured for this site.</p>
  {:else}
    <div class="role-list">
      {#each data.roles as role, index (role.role_id)}
        {const parentRoleName = $derived(resolveParentRoleName(role, data.roles))}
        {const permissionGroups = $derived(
          groupRolePermissions(data.rolePermissions[index] ?? [])
        )}
        <div class="role" data-role-id={role.role_id}>
          <h4>
            {role.name}{#if role.is_virtual}
              <span class="muted">(built-in)</span>{/if}
          </h4>
          <p>{role.description}</p>
          <p class="role-meta muted">
            {#if parentRoleName}
              Inherits from: {parentRoleName} ·
            {/if}
            Revision {role.revision}
          </p>
          {#if !role.is_virtual}
            <form class="role-details" action="?/roleUpdateInfo" method="POST">
              <input name="siteId" type="hidden" value={data.site.site_id} />
              <input name="roleId" type="hidden" value={role.role_id} />
              <input name="expectedRoleRevision" type="hidden" value={role.revision} />
              <input name="name" type="text" maxlength="100" value={role.name} />
              <input
                name="description"
                type="text"
                maxlength="500"
                value={role.description}
              />
              <button type="submit">Save details</button>
            </form>
          {/if}
          {#if !role.is_virtual}
            <form class="permission-list" action="?/rolePermissions" method="POST">
              <input name="siteId" type="hidden" value={data.site.site_id} />
              <input name="roleId" type="hidden" value={role.role_id} />
              <input name="expectedRoleRevision" type="hidden" value={role.revision} />
              <input
                name="permissions"
                type="hidden"
                value={JSON.stringify(selectedPermissions[index] ?? [])}
              />
              {#each permissionGroups as group (group.resourceType)}
                <fieldset class="permission-group">
                  <legend>
                    {group.resourceType}
                    <span class="muted">
                      ({group.activeCount}/{group.entries.length} active)
                    </span>
                  </legend>
                  {#each group.entries as decorated (permissionKey(decorated.permission))}
                    <label class="checkbox-label">
                      <input
                        type="checkbox"
                        value={decorated.permission}
                        bind:group={selectedPermissions[index]}
                        disabled={!decorated.addable && !decorated.removable}
                      />
                      {decorated.permission.resource_type}:{formatPermissionCategory(
                        decorated.permission.resource_category
                      )}:{decorated.permission.action}
                      {#if !decorated.addable && !decorated.removable}
                        <span class="muted">(locked)</span>
                      {/if}
                    </label>
                  {/each}
                </fieldset>
              {/each}
              <label class="checkbox-label">
                <input name="cascadeRemovals" type="checkbox" value="true" checked />
                Cascade permission removals to child roles
              </label>
              <div class="action-row">
                <button type="submit">Save permissions</button>
              </div>
            </form>
          {/if}
          {#if !role.is_virtual}
            <form class="role-delete" action="?/roleDelete" method="POST">
              <input name="siteId" type="hidden" value={data.site.site_id} />
              <input name="roleId" type="hidden" value={role.role_id} />
              <input name="reparentChildren" type="hidden" value="true" />
              <button class="link-button" type="submit">delete role</button>
            </form>
          {/if}
        </div>
      {/each}
    </div>
  {/if}
</section>

<style>
  .wj-error-panel {
    padding: 0.75rem 1rem;
    margin-bottom: 1rem;
    color: #8c2500;
    background: #fff1ed;
    border: 1px solid #c4512c;
  }

  .role-list {
    display: grid;
    gap: 1.5rem;
  }

  .role {
    padding: 1rem;
    border: 1px solid #ccc;
  }

  .role-meta {
    margin-top: -0.25rem;
    margin-bottom: 0.75rem;
    font-size: 0.9em;
  }

  .permission-group {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
    width: 100%;
    padding: 0.5rem 0.75rem;
    border: 1px solid #ddd;
  }

  .role-details,
  .permission-list {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    align-items: flex-start;
    margin-bottom: 0.75rem;
  }

  .muted {
    color: #666;
  }

  .link-button {
    padding: 0;
    font: inherit;
    color: inherit;
    text-decoration: underline;
    cursor: pointer;
    background: none;
    border: 0;
  }
</style>
