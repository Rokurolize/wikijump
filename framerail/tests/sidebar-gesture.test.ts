import assert from "node:assert/strict"
import test from "node:test"

import { SwipeObserver, evaluateSidebarSwipe } from "../src/lib/sidebar-gesture.ts"

test("evaluates right edge swipe to open and leftward swipe to close", () => {
  assert.equal(evaluateSidebarSwipe({ x: 10, y: 100 }, { x: 90, y: 110 }, false), "open")
  assert.equal(evaluateSidebarSwipe({ x: 120, y: 100 }, { x: 200, y: 105 }, false), null)
  assert.equal(evaluateSidebarSwipe({ x: 180, y: 100 }, { x: 90, y: 105 }, true), "close")
  assert.equal(evaluateSidebarSwipe({ x: 10, y: 100 }, { x: 60, y: 220 }, false), null)
})

test("SwipeObserver attaches and detaches listeners cleanly", () => {
  const listeners = new Map<string, Set<EventListener>>()
  const fakeTarget = {
    addEventListener(type: string, fn: EventListener) {
      if (!listeners.has(type)) listeners.set(type, new Set())
      listeners.get(type)!.add(fn)
    },
    removeEventListener(type: string, fn: EventListener) {
      listeners.get(type)?.delete(fn)
    }
  } as unknown as Document

  let open = false
  const observer = new SwipeObserver({
    isOpen: () => open,
    onOpen: () => {
      open = true
    },
    onClose: () => {
      open = false
    }
  })

  const cleanup = observer.observe(fakeTarget)
  assert.equal(listeners.get("touchstart")?.size, 1)
  assert.equal(listeners.get("touchend")?.size, 1)

  cleanup()
  assert.equal(listeners.get("touchstart")?.size, 0)
  assert.equal(listeners.get("touchend")?.size, 0)
})
