export interface SidebarGestureConfig {
  edgeZonePx: number
  swipeThresholdPx: number
  horizontalBiasRatio: number
}

export const DEFAULT_SIDEBAR_GESTURE_CONFIG: Readonly<SidebarGestureConfig> =
  Object.freeze({
    edgeZonePx: 32,
    swipeThresholdPx: 48,
    horizontalBiasRatio: 1.25
  })

export type SidebarSwipeOutcome = "open" | "close" | null

export function evaluateSidebarSwipe(
  start: { x: number; y: number },
  end: { x: number; y: number },
  isOpen: boolean,
  config: SidebarGestureConfig = DEFAULT_SIDEBAR_GESTURE_CONFIG
): SidebarSwipeOutcome {
  const dx = end.x - start.x
  const dy = end.y - start.y
  const absX = Math.abs(dx)
  const absY = Math.abs(dy)

  if (absX < config.swipeThresholdPx) return null
  if (absX <= absY * config.horizontalBiasRatio) return null

  if (!isOpen && start.x <= config.edgeZonePx && dx > 0) {
    return "open"
  }
  if (isOpen && dx < 0) {
    return "close"
  }
  return null
}

export interface InstallSidebarGesturesOptions {
  isOpen: () => boolean
  onOpen: () => void
  onClose: () => void
  config?: Partial<SidebarGestureConfig>
}

export class SwipeObserver {
  private disconnectFn: (() => void) | null = null
  private readonly options: InstallSidebarGesturesOptions

  constructor(options: InstallSidebarGesturesOptions) {
    this.options = options
  }

  observe(target: Document | HTMLElement): () => void {
    this.disconnect()
    this.disconnectFn = installSidebarGestures(target, this.options)
    return () => this.disconnect()
  }

  disconnect(): void {
    if (this.disconnectFn) {
      this.disconnectFn()
      this.disconnectFn = null
    }
  }
}

export function installSidebarGestures(
  target: Document | HTMLElement,
  options: InstallSidebarGesturesOptions
): () => void {
  const config: SidebarGestureConfig = {
    ...DEFAULT_SIDEBAR_GESTURE_CONFIG,
    ...options.config
  }
  let touchStart: { x: number; y: number } | null = null

  const onTouchStart = (event: Event) => {
    const touchEvent = event as TouchEvent
    if (touchEvent.touches?.length !== 1) {
      touchStart = null
      return
    }
    const touch = touchEvent.touches[0]
    touchStart = { x: touch.clientX, y: touch.clientY }
  }

  const onTouchEnd = (event: Event) => {
    if (!touchStart) return
    const touchEvent = event as TouchEvent
    const touch = touchEvent.changedTouches?.[0]
    const start = touchStart
    touchStart = null
    if (!touch) return

    const outcome = evaluateSidebarSwipe(
      start,
      { x: touch.clientX, y: touch.clientY },
      options.isOpen(),
      config
    )
    if (outcome === "open") options.onOpen()
    else if (outcome === "close") options.onClose()
  }

  const onTouchCancel = () => {
    touchStart = null
  }

  const onKeyDown = (event: Event) => {
    const keyEvent = event as KeyboardEvent
    if (keyEvent.key === "Escape" && options.isOpen()) {
      options.onClose()
    }
  }

  target.addEventListener("touchstart", onTouchStart, { passive: true })
  target.addEventListener("touchend", onTouchEnd, { passive: true })
  target.addEventListener("touchcancel", onTouchCancel, { passive: true })
  target.addEventListener("keydown", onKeyDown)

  return () => {
    touchStart = null
    target.removeEventListener("touchstart", onTouchStart)
    target.removeEventListener("touchend", onTouchEnd)
    target.removeEventListener("touchcancel", onTouchCancel)
    target.removeEventListener("keydown", onKeyDown)
  }
}
