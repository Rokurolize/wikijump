<script lang="ts">
  import { karmaBadgeSrc } from "$lib/karma-pro-badges.js"
  import type { Nullable, UserInfo } from "$lib/types"

  interface Props {
    author: Nullable<UserInfo>
    userId?: number
  }

  let { author, userId }: Props = $props()
</script>

{#if author}
  {const profileUrl = $derived(author["user-profile-url"].replace(/^http:/u, "https:"))}
  <span class="printuser avatarhover">
    {#if author["user-avatar-data"]}
      <!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- absolute profile URL from user data -->
      <a href={profileUrl}>
        <img
          class="small"
          src={author["user-avatar-data"].replace(/^http:/u, "https:")}
          alt={author["user-name"]}
          style={`background-image:url(${karmaBadgeSrc(author["user-karma"])})`}
        />
      </a>
    {/if}
    <!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- absolute profile URL from user data -->
    <a href={profileUrl}>{author["user-name"]}</a>
  </span>
{:else}
  <span class="printuser deleted" data-id={userId}></span>
{/if}
