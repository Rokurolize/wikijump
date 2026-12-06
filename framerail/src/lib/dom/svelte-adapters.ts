import { FocusGroup, type FocusGroupDirection } from "./focus"
import { KeyObserver, type InputHandler } from "./key-handling"

export function focusGroup(node: HTMLElement, direction: FocusGroupDirection) {
  const observer = new FocusGroup(node, direction)
  return {
    update: (direction: FocusGroupDirection) => observer.update(direction),
    destroy: () => observer.destroy()
  }
}

export function keyHandle(target: HTMLElement, handlers: InputHandler[]) {
  const observer = new KeyObserver(target, handlers)
  return {
    update: (handlers: InputHandler[]) => observer.update(handlers),
    destroy: () => observer.destroy()
  }
}
