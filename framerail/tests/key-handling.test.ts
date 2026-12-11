import assert from "node:assert/strict"
import test from "node:test"

import { KeyObserver } from "../src/lib/dom/key-handling.ts"

function makeFakeTarget() {
  const listeners = new Map<string, Set<(evt: unknown) => void>>()
  return {
    listeners,
    addEventListener(type: string, fn: (evt: unknown) => void) {
      if (!listeners.has(type)) listeners.set(type, new Set())
      listeners.get(type)!.add(fn)
    },
    removeEventListener(type: string, fn: (evt: unknown) => void) {
      listeners.get(type)?.delete(fn)
    },
    dispatch(type: string, evt: Record<string, unknown>) {
      for (const fn of listeners.get(type) ?? []) {
        fn({ type, ...evt })
      }
    }
  }
}

test("KeyObserver routes keydown, mouse buttons, click types, update, and destroy", () => {
  const target = makeFakeTarget()
  const log: string[] = []
  let prevented = 0

  const observer = new KeyObserver(target as unknown as HTMLElement, [
    { key: "Enter", preventDefault: true, do: () => log.push("enter") },
    { key: "left-click", do: () => log.push("left") },
    { key: "right-click", preventDefault: true, do: () => log.push("right") },
    { key: "dblclick", do: () => log.push("dbl") }
  ])

  const preventDefault = () => {
    prevented += 1
  }

  target.dispatch("keydown", { key: "Enter", preventDefault })
  target.dispatch("keydown", { key: "Escape", preventDefault })
  target.dispatch("mousedown", { button: 0, preventDefault })
  target.dispatch("mousedown", { button: 2, preventDefault })
  target.dispatch("mousedown", { button: 1, preventDefault })
  target.dispatch("dblclick", { preventDefault })

  assert.deepEqual(log, ["enter", "left", "right", "dbl"])
  assert.equal(prevented, 2)

  observer.update([{ key: "Escape", do: () => log.push("esc") }])
  target.dispatch("keydown", { key: "Enter", preventDefault })
  target.dispatch("keydown", { key: "Escape", preventDefault })
  assert.deepEqual(log, ["enter", "left", "right", "dbl", "esc"])

  observer.destroy()
  for (const set of target.listeners.values()) {
    assert.equal(set.size, 0)
  }
})
