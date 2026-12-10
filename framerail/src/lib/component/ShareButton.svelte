<script lang="ts">
  import { toast } from "$lib/component/scripts/toasts.svelte"
  import { shareLink } from "$lib/share"

  interface Props {
    title?: string
    text?: string
    url?: string
    label?: string
    copiedMessage?: string
    failedMessage?: string
    class?: string
  }

  let {
    title,
    text,
    url,
    label = "Share",
    copiedMessage = "Link copied to clipboard.",
    failedMessage = "Unable to share this link.",
    class: className = ""
  }: Props = $props()

  let sharing = $state(false)

  async function handleShare() {
    if (sharing) return
    const resolvedUrl = url ?? (typeof window !== "undefined" ? window.location.href : "")
    if (!resolvedUrl) {
      toast("error", failedMessage)
      return
    }
    const resolvedTitle =
      title ?? (typeof document !== "undefined" ? document.title : undefined)
    sharing = true
    try {
      const outcome = await shareLink({
        title: resolvedTitle,
        text,
        url: resolvedUrl
      })
      if (outcome === "copied") toast("success", copiedMessage)
      else if (outcome === "failed") toast("error", failedMessage)
    } finally {
      sharing = false
    }
  }
</script>

<button
  class={className || undefined}
  disabled={sharing}
  onclick={handleShare}
  type="button"
>
  {label}
</button>
