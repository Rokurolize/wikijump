export type BanSearchMessages = Record<string, string | undefined>

export function listenForBanSearch(node: HTMLElement, messages: BanSearchMessages) {
  const onSubmit = async (event: SubmitEvent) => {
    const form = event.target
    if (
      !(form instanceof HTMLFormElement) ||
      !form.classList.contains("ban-search-form")
    ) {
      return
    }
    event.preventDefault()
    const input = form.querySelector<HTMLInputElement>('input[name="user"]')
    const result = form.querySelector<HTMLElement>(".ban-search-result")
    const submit = form.querySelector<HTMLButtonElement>('button[type="submit"]')
    if (!input || !result) return
    const show = (key: string, fallback: string) => {
      result.hidden = false
      result.textContent = messages[key] ?? fallback
    }
    const user = input.value.trim()
    if (!user) {
      show("wiki-page-module-ban-search-invalid", "Enter exactly one user name.")
      return
    }
    if (submit) submit.disabled = true
    try {
      const body = new URLSearchParams()
      body.set("moduleName", "moderation/BanSearchModule")
      body.set("user", user)
      const response = await fetch("/ajax-module-connector.php", {
        method: "POST",
        headers: { "content-type": "application/x-www-form-urlencoded" },
        body,
        credentials: "same-origin"
      })
      const output = (await response.json()) as {
        outcome?: string
        public_reason?: string | null
      }
      const outcome = output.outcome ?? "invalid"
      const fallbacks: Record<string, string> = {
        member: "This user is a member of the site.",
        guest: "This user is not a member of the site.",
        banned: "This user is banned from the site.",
        unavailable: "Ban search is not available on this site.",
        rate_limited: "Too many lookups. Try again shortly.",
        sign_in: "Sign in to use ban search.",
        invalid: "Enter exactly one user name."
      }
      show(
        `wiki-page-module-ban-search-${outcome.replace(/_/g, "-")}`,
        fallbacks[outcome] ?? fallbacks.invalid
      )
      if (outcome === "banned" && output.public_reason) {
        result.textContent += ` ${output.public_reason}`
      }
    } catch {
      show("wiki-page-module-ban-search-invalid", "Enter exactly one user name.")
    } finally {
      if (submit) submit.disabled = false
    }
  }
  node.addEventListener("submit", onSubmit, true)
  return () => node.removeEventListener("submit", onSubmit, true)
}
