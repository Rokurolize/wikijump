import { SvelteSet } from "svelte/reactivity"
import { timeout } from "../../util/timeout.ts"

interface Toast {
  type: "success" | "danger" | "warning" | "info" | "error"
  message: string
  remove: () => void
}

class ToastStore {
  items = new SvelteSet<Toast>()
}

export const toasts = new ToastStore()

export function toast(
  type: "success" | "danger" | "warning" | "info" | "error",
  message: string,
  time = 5000
) {
  const remove = () => {
    toasts.items.delete(toastData)
  }
  const toastData = { type, message, remove }
  toasts.items.add(toastData)
  if (time) timeout(time, remove)
}
