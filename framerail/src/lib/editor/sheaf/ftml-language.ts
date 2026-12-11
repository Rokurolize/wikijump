/** CodeMirror 6 StreamLanguage syntax definition for FTML / Wikidot markup. */

import { StreamLanguage, type StringStream } from "@codemirror/language"

/** Mutable tokenizer state carried across lines in FTML streams. */
export interface FtmlStreamState {
  inComment: boolean
  inCodeBlock: boolean
}

/** CodeMirror 6 `StreamLanguage` parser for FTML syntax highlighting. */
export const ftmlLanguage = StreamLanguage.define<FtmlStreamState>({
  name: "ftml",
  startState(): FtmlStreamState {
    return { inComment: false, inCodeBlock: false }
  },
  token(stream: StringStream, state: FtmlStreamState): string | null {
    if (state.inComment) {
      if (stream.match("--]")) {
        state.inComment = false
      } else {
        stream.next()
      }
      return "comment"
    }

    if (state.inCodeBlock) {
      if (stream.match(/\[\[\/code\]\]/i)) {
        state.inCodeBlock = false
        return "keyword"
      }
      stream.next()
      return "monospace"
    }

    if (stream.sol()) {
      if (stream.match(/^\+{1,6}\s+.*/)) return "heading"
      if (stream.match(/^>+\s?/)) return "quote"
      if (stream.match(/^\s*[*#]+\s+/)) return "list"
    }

    if (stream.match("[!--")) {
      state.inComment = true
      return "comment"
    }

    if (stream.match(/\[\[code(?:\s+[^\]]*)?\]\]/i)) {
      state.inCodeBlock = true
      return "keyword"
    }

    if (stream.match(/\[\[\[[^\]]+\]\]\]/)) return "link"
    if (stream.match(/\[\[\/?[a-zA-Z_*=<>][a-zA-Z0-9_-]*[^\]]*\]\]/)) return "keyword"
    if (stream.match(/@@[^@]+@@/)) return "literal"
    if (stream.match(/\*\*[^*]+\*\*/)) return "strong"
    if (stream.match(/\/\/[^/]+\/\//)) return "emphasis"
    if (stream.match(/\{\{[^}]+\}\}/)) return "monospace"

    stream.next()
    return null
  }
})
