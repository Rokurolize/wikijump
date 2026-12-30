import type { WikitextSyntaxDiagnostic } from "./wikitext-syntax-diagnostics"

export type WikitextSaveGuardController = {
  request: (
    diagnostics: readonly WikitextSyntaxDiagnostic[],
    continuation: () => void | Promise<void>
  ) => Promise<boolean>
  jump: () => void
  saveAnyway: () => void
  dismiss: () => void
  isOpen: () => boolean
  wasResumed: () => boolean
}

export const createWikitextSaveGuard = (options: {
  onJump: (diagnostic: WikitextSyntaxDiagnostic) => void
  onOpen: () => void
  onClose: () => void
}): WikitextSaveGuardController => {
  let pending: (() => void | Promise<void>) | undefined
  let first: WikitextSyntaxDiagnostic | undefined
  let open = false
  let running = false
  let settle: ((allowed: boolean) => void) | undefined
  let resumed = false

  const close = () => {
    open = false
    pending = undefined
    first = undefined
    settle = undefined
    options.onClose()
  }

  const jump = () => {
    const diagnostic = first
    const resolve = settle
    close()
    resolve?.(false)
    if (diagnostic) options.onJump(diagnostic)
  }

  const saveAnyway = () => {
    if (!open || running) return
    const continuation = pending
    const resolve = settle
    resumed = true
    running = true
    close()
    resolve?.(false)
    if (continuation) void continuation()
    queueMicrotask(() => {
      running = false
    })
  }

  const request = async (
    diagnostics: readonly WikitextSyntaxDiagnostic[],
    continuation: () => void | Promise<void>
  ): Promise<boolean> => {
    if (running) return false
    resumed = false
    if (diagnostics.length === 0) return true
    if (open) return false
    first = diagnostics[0]
    pending = continuation
    open = true
    options.onOpen()
    return await new Promise<boolean>((resolve) => {
      settle = resolve
    })
  }

  return {
    request,
    jump,
    saveAnyway,
    dismiss: jump,
    isOpen: () => open,
    wasResumed: () => resumed
  }
}
