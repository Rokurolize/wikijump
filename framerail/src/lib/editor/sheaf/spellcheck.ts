/**
 * FTML-aware integrated spellchecking with pluggable Hunspell/dictionary
 * support and persistent user words.
 */

import type { Diagnostic } from "@codemirror/lint"
import type { EditorState, Extension, Line, Text } from "@codemirror/state"
import { Decoration, EditorView, type ViewUpdate } from "@codemirror/view"
import type { SheafSettings } from "../settings"
import type { StorageLike } from "../state"

export const PERSONAL_DICTIONARY_STORAGE_KEY = "wikijump:sheaf-personal-dict:v1"

/**
 * Dictionary backend contract compatible with Hunspell WASM or in-memory
 * lexicons.
 */
export interface SpellDictionary {
  locale: string
  hasWord(word: string): boolean
  suggest?(word: string): string[]
}

/** Word token extracted from visible prose outside FTML markup. */
export interface SpellToken {
  word: string
  from: number
  to: number
}

/**
 * Persistent per-user dictionary for custom terminology and in-universe
 * terms.
 */
export class PersonalDictionary {
  readonly #words: Set<string>

  constructor(initialWords: Iterable<string> = []) {
    this.#words = new Set(
      Array.from(initialWords, (w) => w.trim().toLowerCase()).filter(Boolean)
    )
  }

  add(word: string): void {
    const normalized = word.trim().toLowerCase()
    if (normalized) this.#words.add(normalized)
  }

  remove(word: string): boolean {
    return this.#words.delete(word.trim().toLowerCase())
  }

  has(word: string): boolean {
    return this.#words.has(word.trim().toLowerCase())
  }

  list(): string[] {
    return Array.from(this.#words).sort()
  }

  save(storage: StorageLike | null | undefined): boolean {
    if (!storage) return false
    try {
      storage.setItem(PERSONAL_DICTIONARY_STORAGE_KEY, JSON.stringify(this.list()))
      return true
    } catch {
      return false
    }
  }

  static load(storage: StorageLike | null | undefined): PersonalDictionary {
    if (!storage) return new PersonalDictionary()
    try {
      const raw = storage.getItem(PERSONAL_DICTIONARY_STORAGE_KEY)
      if (!raw) return new PersonalDictionary()
      const parsed: unknown = JSON.parse(raw)
      if (!Array.isArray(parsed)) return new PersonalDictionary()
      return new PersonalDictionary(
        parsed.filter((v): v is string => typeof v === "string")
      )
    } catch {
      return new PersonalDictionary()
    }
  }
}

/**
 * Heuristics to suppress common false positives (acronyms, camelCase
 * identifiers, SCP-XXXX item codes, and numbers).
 *
 * @param word - Candidate token
 * @returns `true` if the token should be skipped by spellchecking
 */
export function shouldIgnoreSpellToken(word: string): boolean {
  if (word.length <= 1) return true
  if (/^[A-Z0-9_-]{2,}$/.test(word)) return true
  if (/\d/.test(word)) return true
  if (/[a-z][A-Z]/.test(word)) return true
  return false
}

function maskMarkup(source: string): string {
  return source
    .replace(/\[\[code(?:\s+[^\]]*)?\]\][\s\S]*?\[\[\/code\]\]/gi, (m) =>
      " ".repeat(m.length)
    )
    .replace(/\[\[html\]\][\s\S]*?\[\[\/html\]\]/gi, (m) => " ".repeat(m.length))
    .replace(/\[!--[\s\S]*?--\]/g, (m) => " ".repeat(m.length))
    .replace(/@@[\s\S]*?@@/g, (m) => " ".repeat(m.length))
    .replace(/\[\[[^\]]+\]\]/g, (m) => " ".repeat(m.length))
    .replace(/https?:\/\/\S+/gi, (m) => " ".repeat(m.length))
}

export function extractSpellcheckTokens(source: string): SpellToken[] {
  return proseTokens(maskMarkup(source), 0)
}

function proseTokens(masked: string, offset: number): SpellToken[] {
  const tokens: SpellToken[] = []
  const wordRe = /[A-Za-z][A-Za-z'-]*[A-Za-z]|[A-Za-z]/g
  for (const match of masked.matchAll(wordRe)) {
    const word = match[0]
    if (shouldIgnoreSpellToken(word)) continue
    const from = offset + match.index
    tokens.push({ word, from, to: from + word.length })
  }
  return tokens
}

/**
 * Runs FTML-aware spellchecking against a dictionary and optional personal
 * dictionary, returning CodeMirror-compatible diagnostics.
 *
 * @param source - FTML document text
 * @param dictionary - Active locale dictionary
 * @param personal - Optional user personal dictionary
 * @returns Diagnostics for unknown words
 */
export function checkFtmlSpelling(
  source: string,
  dictionary: SpellDictionary,
  personal?: PersonalDictionary
): Diagnostic[] {
  return checkTokens(extractSpellcheckTokens(source), dictionary, personal)
}

function checkTokens(
  tokens: SpellToken[],
  dictionary: SpellDictionary,
  personal?: PersonalDictionary
): Diagnostic[] {
  const diagnostics: Diagnostic[] = []
  for (const token of tokens) {
    const lower = token.word.toLowerCase()
    if (
      personal?.has(lower) ||
      dictionary.hasWord(token.word) ||
      dictionary.hasWord(lower)
    ) {
      continue
    }
    const suggestions = dictionary.suggest?.(token.word).slice(0, 3) ?? []
    const hint = suggestions.length > 0 ? ` Suggestions: ${suggestions.join(", ")}` : ""
    diagnostics.push({
      from: token.from,
      to: token.to,
      severity: "info",
      message: `Unknown word "${token.word}" (${dictionary.locale}).${hint}`
    })
  }
  return diagnostics
}

function cursorLines(state: EditorState): Line[] {
  const lines: Line[] = []
  for (const { head } of state.selection.ranges) {
    const line = state.doc.lineAt(head)
    if (lines.at(-1)?.from !== line.from) lines.push(line)
  }
  return lines
}

export function cursorLinesChanged(
  update: Pick<ViewUpdate, "selectionSet" | "startState" | "state">
): boolean {
  if (!update.selectionSet) return false
  const before = cursorLines(update.startState)
  const after = cursorLines(update.state)
  return (
    before.length !== after.length ||
    before.some((line, i) => line.from !== after[i].from)
  )
}

const spellcheckLine = Decoration.line({ attributes: { spellcheck: "true" } })

export function browserSpellcheck({
  spellcheck,
  spellcheckNearCursor
}: SheafSettings): Extension {
  return [
    EditorView.contentAttributes.of({
      spellcheck: String(spellcheck && !spellcheckNearCursor)
    }),
    spellcheck && spellcheckNearCursor
      ? EditorView.decorations.compute(["doc", "selection"], (state) =>
          Decoration.set(
            cursorLines(state).map((line) => spellcheckLine.range(line.from))
          )
        )
      : []
  ]
}

export function createFtmlSpellcheckLinter(
  dictionary: SpellDictionary,
  personal?: PersonalDictionary,
  nearCursor = false
): (view: Pick<EditorView, "state">) => Diagnostic[] {
  let previousDoc: Text | undefined
  let masked = ""
  return ({ state }) => {
    if (!nearCursor) return checkFtmlSpelling(state.doc.toString(), dictionary, personal)
    if (state.doc !== previousDoc) {
      masked = maskMarkup(state.doc.toString())
      previousDoc = state.doc
    }
    const tokens = cursorLines(state).flatMap(({ from, to }) =>
      proseTokens(masked.slice(from, to), from)
    )
    return checkTokens(tokens, dictionary, personal)
  }
}
