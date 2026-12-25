<script lang="ts">
  import { fromAction } from "svelte/attachments"
  import { enhance } from "$app/forms"
  import type { PageProps } from "./$types"

  let { data }: { data: PageProps["data"] } = $props()
  let name = $state("")
  let content = $state("")
</script>

<section id="site-meta-tag-settings" class="admin-section">
  <h2>Site Meta Tags</h2>
  <p>
    Configure site-wide <code>&lt;meta&gt;</code> tags applied to all pages. By default,
    <code>viewport</code> is set to <code>width=device-width, initial-scale=1.0</code>.
  </p>

  {#if data.siteMetaTags && data.siteMetaTags.length > 0}
    <table class="table">
      <thead>
        <tr>
          <th>Name</th>
          <th>Content</th>
          <th>Action</th>
        </tr>
      </thead>
      <tbody>
        {#each data.siteMetaTags as tag (`${tag.name}:${tag.content}`)}
          <tr>
            <td><code>{tag.name}</code></td>
            <td><code>{tag.content}</code></td>
            <td>
              <form
                method="POST"
                action="?/siteMetaTagDelete"
                {@attach fromAction(enhance)}
              >
                <input type="hidden" name="name" value={tag.name} />
                <button type="submit" class="btn btn-danger btn-small">Remove</button>
              </form>
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
  {/if}

  <form
    method="POST"
    action="?/siteMetaTagSet"
    class="form-horizontal"
    {@attach fromAction(enhance)}
  >
    <div class="control-group">
      <label class="control-label" for="sm-meta-name">Name</label>
      <div class="controls">
        <input
          id="sm-meta-name"
          name="name"
          type="text"
          placeholder="viewport"
          required
          bind:value={name}
        />
      </div>
    </div>
    <div class="control-group">
      <label class="control-label" for="sm-meta-content">Content</label>
      <div class="controls">
        <input
          id="sm-meta-content"
          name="content"
          type="text"
          placeholder="width=device-width, initial-scale=1.0"
          required
          bind:value={content}
        />
      </div>
    </div>
    <button id="sm-meta-save" class="btn btn-primary" type="submit">Add Meta Tag</button>
  </form>
</section>
