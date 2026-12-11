/**
 * Automatic FTML formatting assistance (list/blockquote continuation and
 * block indentation).
 */

import type { KeyBinding } from "@codemirror/view"

/** Result of computing an automatic newline continuation for a line. */
export interface ContinuationEdit {
  /**
   * Whether the line prefix should be replaced (e.g., exiting an empty
   * list/quote item).
   */
  clearCurrentLine: boolean
  /** Prefix inserted on the new line after `\n`. */
  insertPrefix: string
}

const QUOTE_RE = /^(\s*>+\s?)(.*)$/
const LIST_RE = /^(\s*(?:\*+|#+)\s+)(.*)$/
const INDENT_UNIT = "  "

/**
 * Computes automatic continuation when pressing Enter on an FTML line.
 *
 * @param lineBeforeCursor - Text on the current line up to the cursor
 * @returns Continuation action, or `null` when default newline behavior
 *   applies
 */
export function computeEnterContinuation(
  lineBeforeCursor: string
): ContinuationEdit | null {
  const quoteMatch = QUOTE_RE.exec(lineBeforeCursor)
  if (quoteMatch) {
    const [, prefix, rest] = quoteMatch
    if (rest.trim() === "") {
      return { clearCurrentLine: true, insertPrefix: "" }
    }
    const normalizedPrefix = prefix.endsWith(" ") ? prefix : `${prefix} `
    return { clearCurrentLine: false, insertPrefix: normalizedPrefix }
  }

  const listMatch = LIST_RE.exec(lineBeforeCursor)
  if (listMatch) {
    const [, prefix, rest] = listMatch
    if (rest.trim() === "") {
      return { clearCurrentLine: true, insertPrefix: "" }
    }
    return { clearCurrentLine: false, insertPrefix: prefix }
  }

  return null
}

/**
 * Indents or outdents an FTML line, nesting list markers (`*`/`#`) or
 * adding spaces inside block tags.
 *
 * @param line - Full line text
 * @param direction - `"indent"` or `"outdent"`
 * @returns Updated line text
 */
export function computeBlockIndent(
  line: string,
  direction: "indent" | "outdent"
): string {
  const listMatch = /^(\s*)(\*+|#+)(\s+.*)$/.exec(line)
  if (listMatch) {
    const [, leading, markers, tail] = listMatch
    const markerChar = markers[0]
    if (direction === "indent") {
      return `${leading}${markers}${markerChar}${tail}`
    }
    if (markers.length > 1) {
      return `${leading}${markers.slice(0, -1)}${tail}`
    }
    return `${leading}${tail.trimStart()}`
  }

  if (direction === "indent") {
    return `${INDENT_UNIT}${line}`
  }
  if (line.startsWith(INDENT_UNIT)) {
    return line.slice(INDENT_UNIT.length)
  }
  if (line.startsWith("\t") || line.startsWith(" ")) {
    return line.slice(1)
  }
  return line
}

/**
 * CodeMirror 6 key bindings for automatic FTML list/blockquote
 * continuation and nested indentation.
 */
export const sheafFormattingKeymap: readonly KeyBinding[] = [
  {
    key: "Enter",
    run(view) {
      const selection = view.state.selection.main
      if (!selection.empty) return false
      const line = view.state.doc.lineAt(selection.head)
      const beforeCursor = line.text.slice(0, selection.head - line.from)
      const edit = computeEnterContinuation(beforeCursor)
      if (!edit) return false

      if (edit.clearCurrentLine) {
        view.dispatch({
          changes: { from: line.from, to: selection.head, insert: "" },
          selection: { anchor: line.from }
        })
        return true
      }

      const insertion = `\n${edit.insertPrefix}`
      view.dispatch({
        changes: { from: selection.head, to: selection.head, insert: insertion },
        selection: { anchor: selection.head + insertion.length }
      })
      return true
    }
  },
  {
    key: "Tab",
    run(view) {
      const selection = view.state.selection.main
      const line = view.state.doc.lineAt(selection.head)
      const updated = computeBlockIndent(line.text, "indent")
      if (updated === line.text) return false
      const delta = updated.length - line.text.length
      view.dispatch({
        changes: { from: line.from, to: line.to, insert: updated },
        selection: { anchor: selection.head + delta }
      })
      return true
    }
  },
  {
    key: "Shift-Tab",
    run(view) {
      const selection = view.state.selection.main
      const line = view.state.doc.lineAt(selection.head)
      const updated = computeBlockIndent(line.text, "outdent")
      if (updated === line.text) return false
      const delta = line.text.length - updated.length
      view.dispatch({
        changes: { from: line.from, to: line.to, insert: updated },
        selection: { anchor: Math.max(line.from, selection.head - delta) }
      })
      return true
    }
  }
]
