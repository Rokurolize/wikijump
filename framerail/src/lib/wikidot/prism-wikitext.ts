import type PrismType from "prismjs"

import catalog from "./wikitext-catalog.json" with { type: "json" }

type PrismInstance = typeof PrismType

const escapeRegExp = (value: string) => value.replace(/[.*+?^${}()|[\]\\]/gu, "\\$&")

const constructNames = Array.from(
  new Set([
    ...catalog.blocks.flatMap((block) => block.names),
    ...catalog.modules.flatMap((module) => module.names)
  ])
).sort((a, b) => b.length - a.length || a.localeCompare(b))

const constructAlternation = constructNames.map(escapeRegExp).join("|")
const blockNamePattern = new RegExp(
  `^(\\[\\[\\/?\\s*(?:module\\s+)?(?:[*=><]|f>|f<)?)(${constructAlternation})(?=\\s|_|\\]|$)`,
  "im"
)

const embeddedLanguage = (
  Prism: PrismInstance,
  embed: string,
  start: string,
  end = start
) => {
  const pattern = new RegExp(
    `(\\[\\[\\s*${start}[^]*?\\]\\])([^]*?(?=\\[\\[\\/\\s*${end}\\s*\\]\\]))`,
    "im"
  )
  return {
    pattern,
    lookbehind: true,
    get inside() {
      return Prism.languages[embed]
    }
  }
}

export function registerPrismWikitext(Prism: PrismInstance): void {
  const embedded = (embed: string, start: string, end?: string) =>
    embeddedLanguage(Prism, embed, start, end)
  const codePatterns: Record<string, ReturnType<typeof embedded>> = {}
  const highlightLanguages = Array.from(
    new Set([
      "wikitext",
      ...Object.keys(Prism.languages).filter((language) => {
        const grammar = Prism.languages[language]
        return grammar !== undefined && typeof grammar !== "function"
      })
    ])
  )

  for (const language of highlightLanguages) {
    codePatterns[`code-${language}`] = embedded(
      language,
      `code[^]*?type\\s*=\\s*"\\s*${language}\\s*"`,
      "code"
    )
  }

  const grammar = {
    "comment": /\[!--[^]*?--\]/im,

    "variable": /%%[A-Za-z0-9_-]+%%|\{\$[A-Za-z0-9_-]+\}/,

    "escape-nl": {
      pattern: / (_|\\)$/im,
      alias: "escaped"
    },

    "escape-at": {
      pattern: /@@[^]+?@@/i,
      alias: "escaped"
    },

    "escape-bracket": {
      pattern: /@<[^]+?>@/im,
      alias: "escaped"
    },

    "link-triple": {
      pattern: /(\[{3}(?!\[))([^\n[\]]+)((?!\]{4})\]{3})/,
      inside: {
        "punctuation": /\[\[\[|\]\]\]|\|/,
        "url": /[^[\]|]+/
      }
    },

    "embedded-css": embedded("css", "css"),
    "embedded-css-module": embedded("css", "module\\s*css", "module"),
    "embedded-html": embedded("markup", "html"),
    "embedded-math": embedded("latex", "math"),

    ...codePatterns,
    "code": embedded("plaintext", "code"),

    "block": {
      pattern:
        /((\[{2}(?!\[)\s*(?!\/))|(\[{2}\/\s*))(((?:[*=><](?![*=><])|f>|f<)(?![^\S\r\n]|(\s*(?!\]{3})\]{2})))?)([^\\#*\s\]]+?)(_?(?=[^\S\r\n]|\s*(?!\]{3})\]{2}|$))([^]*?)(\s*(?!\]{3})\]{2})/im,
      inside: {
        "block-name": {
          pattern: blockNamePattern,
          lookbehind: true,
          alias: "tag"
        },
        "argument": {
          pattern: /(\S+?)(\s*=\s*)/i,
          inside: {
            "attr-name": /[^\s=]/i,
            "operator": /=/i
          }
        },
        "string": /"[^"]*"/i,
        "punctuation": /\[\/|[[\]]/i,
        "block-label": {
          pattern: /([^\s\]=](?![="]))+/i,
          alias: "string"
        }
      }
    },

    "table-mark": {
      pattern: /(\|{2,})([~=]?)/i,
      alias: "punctuation"
    },

    "blockquote": {
      pattern: /^\s*>(?:[\t ]*>)*/im,
      alias: "keyword"
    },

    "list-hash": {
      pattern: /^\s*#(?!#)(?:[\t ]*#(?!#))*/im,
      alias: "keyword"
    },

    "list-star": {
      pattern: /^\s*\*(?!\*)(?:[\t ]*\*(?!\*))*/im,
      alias: "keyword"
    },

    "hr": {
      pattern: /(^(?:\s*|>*|\|\|[~=]?))(?:-{3,}|={3,})\s*$/im,
      lookbehind: true,
      alias: "keyword"
    },

    "heading": {
      pattern: /(^(?:\s*|>*|\|\|[~=]?))(?:\++\*?)\s+(?!$)/im,
      lookbehind: true,
      alias: "keyword"
    },

    "colored-text": {
      pattern: /##\w+\|/i,
      inside: {
        "punctuation": /##|\|/i,
        "constant": /\w+/i
      }
    },

    "colored-text-end": {
      pattern: /##/i,
      alias: "punctuation"
    },

    "formatting": {
      pattern: /\*\*|\/\/|__|--|,,|\^\^|\{\{|\}\}/i,
      alias: "operator"
    }
  }

  Prism.languages.wikitext = grammar
  Prism.languages.wikidot = grammar
  Prism.languages.wikijump = grammar
}
