import type { WikitextSyntaxDiagnostic } from "./wikitext-syntax-diagnostics"

export type WikitextSaveGuardController = {
  request: (diagnostics: readonly WikitextSyntaxDiagnostic[]) => Promise<boolean>
  jump: () => void
  saveAnyway: () => void
  dismiss: () => void
  isOpen: () => boolean
}

export const createWikitextSaveGuard = (options: {
  onJump: (diagnostic: WikitextSyntaxDiagnostic) => void
  onOpen: () => void
  onClose: () => void
}): WikitextSaveGuardController => {
  let first: WikitextSyntaxDiagnostic | undefined
  let open = false
  let settle: ((allowed: boolean) => void) | undefined

  const close = () => {
    open = false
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
    if (!open) return
    const resolve = settle
    close()
    resolve?.(true)
  }

  const request = (
    diagnostics: readonly WikitextSyntaxDiagnostic[]
  ): Promise<boolean> => {
    if (diagnostics.length === 0) return Promise.resolve(true)
    if (open) return Promise.resolve(false)
    first = diagnostics[0]
    open = true
    options.onOpen()
    return new Promise<boolean>((resolve) => {
      settle = resolve
    })
  }

  return { request, jump, saveAnyway, dismiss: jump, isOpen: () => open }
}
