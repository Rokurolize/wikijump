<script lang="ts">
  import { defaultAvatarDataUri } from "$lib/default-avatar"

  let {
    username,
    avatarUrl = null,
    size = 48,
    className = ""
  }: {
    username: string
    avatarUrl?: string | null
    size?: number
    className?: string
  } = $props()

  const src = $derived(
    avatarUrl && avatarUrl.trim().length > 0
      ? avatarUrl
      : defaultAvatarDataUri(username, size)
  )
</script>

<img
  class={`wj-user-avatar ${className}`.trim()}
  {src}
  alt={`${username} avatar`}
  width={size}
  height={size}
  loading="lazy"
/>
