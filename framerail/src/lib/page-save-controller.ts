export const DEFAULT_PAGE_SAVE_TIMEOUT_MS = 30_000

export type PageSaveStopReason = "completed" | "cancelled" | "timeout" | "error"

export interface PageSaveHandle {
  signal: AbortSignal
  cancel: () => void
  finish: (reason?: PageSaveStopReason) => void
}

export interface PageSaveControllerOptions {
  timeoutMs?: number
  onTimeout?: () => void
  onCancel?: () => void
}

export class PageSaveController {
  private readonly timeoutMs: number
  private activeController: AbortController | null = null
  private timer: ReturnType<typeof setTimeout> | null = null
  private lastStopReason: PageSaveStopReason | null = null
  private activeOnCancel: (() => void) | null = null

  constructor(timeoutMs: number = DEFAULT_PAGE_SAVE_TIMEOUT_MS) {
    this.timeoutMs = Math.max(100, timeoutMs)
  }

  get isSaving(): boolean {
    return this.activeController !== null
  }

  get stopReason(): PageSaveStopReason | null {
    return this.lastStopReason
  }

  start(options: PageSaveControllerOptions = {}): PageSaveHandle {
    this.finish("completed")
    const controller = new AbortController()
    this.activeController = controller
    this.lastStopReason = null
    this.activeOnCancel = options.onCancel ?? null

    const duration = Math.max(100, options.timeoutMs ?? this.timeoutMs)
    this.timer = setTimeout(() => {
      if (this.activeController !== controller) return
      this.lastStopReason = "timeout"
      this.clearTimer()
      this.activeController = null
      this.activeOnCancel = null
      controller.abort(new Error("Page save timed out"))
      options.onTimeout?.()
    }, duration)

    return {
      signal: controller.signal,
      cancel: () => this.cancel(),
      finish: (reason = "completed") => this.finish(reason)
    }
  }

  cancel(): boolean {
    const controller = this.activeController
    if (!controller) return false
    const onCancel = this.activeOnCancel
    this.clearTimer()
    this.activeController = null
    this.activeOnCancel = null
    this.lastStopReason = "cancelled"
    controller.abort(new Error("Page save cancelled by user"))
    onCancel?.()
    return true
  }

  finish(reason: PageSaveStopReason = "completed"): void {
    this.clearTimer()
    if (this.activeController) {
      this.activeController = null
      this.activeOnCancel = null
      this.lastStopReason = reason
    }
  }

  destroy(): void {
    this.clearTimer()
    if (this.activeController) {
      this.activeController.abort(new Error("Page save controller destroyed"))
      this.activeController = null
      this.activeOnCancel = null
    }
  }

  private clearTimer(): void {
    if (this.timer !== null) {
      clearTimeout(this.timer)
      this.timer = null
    }
  }
}
