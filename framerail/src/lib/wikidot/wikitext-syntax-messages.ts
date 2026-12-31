import { isJapaneseWikidotLocale } from "./wikidot-locale.ts"
import type {
  WikitextSyntaxCode,
  WikitextSyntaxDiagnostic
} from "./wikitext-syntax-diagnostics.ts"

export type WikitextMessageLocale = "en" | "ja"
export type WikitextSyntaxMessage = { title: string; help: string }

type Details = { subject: string; opener: string; line: number; parent: string }
type Describe = (details: Details) => WikitextSyntaxMessage
type Messages = Record<WikitextSyntaxCode, Describe>

const parentTags: Readonly<Record<string, string>> = {
  "[[tab]]": "[[tabview]]",
  "[[row]]": "[[table]]",
  "[[cell]]": "[[row]]",
  "[[hcell]]": "[[row]]",
  "[[li]]": "[[ul]]"
}
const inlineNames: Readonly<
  Record<string, Record<WikitextMessageLocale, string> & { example: string }>
> = {
  "**": { ja: "太字", en: "bold", example: "**text**" },
  "//": { ja: "斜体", en: "italics", example: "//text//" },
  "__": { ja: "下線", en: "underline", example: "__text__" },
  "{{": { ja: "等幅文字", en: "teletype", example: "{{text}}" },
  "##": { ja: "文字の色", en: "text color", example: "##blue|text##" },
  "^^": { ja: "上付き文字", en: "superscript", example: "^^text^^" },
  ",,": { ja: "下付き文字", en: "subscript", example: ",,text,," }
}
const closerOf = (tag: string): string => tag.replace("[[", "[[/")

const japanese: Messages = {
  "unclosed-block": ({ subject, opener }) => ({
    title: `${opener}が閉じられていないようです`,
    help: `囲みたい部分の終わりに${subject}を書いてください。閉じないと、${opener}が文字のまま表示されることがあります。`
  }),
  "stray-closer": ({ subject, opener }) => ({
    title: `${subject}に対応する${opener}が見つかりません`,
    help: `前に${opener}を書き忘れたか、${subject}が1つ多いようです。不要なら${subject}を消してください。`
  }),
  "crossed-block": ({ subject, opener, line }) => ({
    title: `${subject}の順番が入れ替わっているようです`,
    help: `${line}行目の${opener}より先に、外側のタグが閉じられています。あとから開いたタグを先に閉じてください。`
  }),
  "unterminated-attribute-quote": () => ({
    title: '値の終わりの"が抜けているようです',
    help: '値は、class="name"のように両側を"で囲んでください。'
  }),
  "inline-block-crossing": ({ subject, line }) => ({
    title: `${inlineNames[subject].ja}の${subject}が段落をまたいでいるようです`,
    help: `${line}行目の${subject}との間に空行があるため、組になりません。段落ごとに${inlineNames[subject].example}のように囲んでください。`
  }),
  "unterminated-comment": () => ({
    title: "コメントが閉じられていないようです",
    help: "コメントの終わりに--]を書いてください。"
  }),
  "missing-bracket": ({ subject }) => {
    if (
      subject.startsWith("[[[") ||
      (subject.includes("|") && !subject.startsWith("[[include"))
    ) {
      return {
        title: "ページへのリンクのかっこが足りないようです",
        help: "ページへのリンクは、[[[page-name|表示する文字]]]のように3つずつのかっこで囲んでください。"
      }
    }
    if (/^\[\*?(?:https?|ftp):/u.test(subject)) {
      return {
        title: "外部リンクが閉じられていないようです",
        help: "外部リンクは、[https://example.com 表示する文字]のように最後を]で閉じてください。"
      }
    }
    return {
      title: "タグのかっこが足りないようです",
      help: "タグは、[[と]]のように2つずつのかっこで囲んでください。"
    }
  },
  "missing-slash": ({ subject, opener, line }) => ({
    title: "閉じるタグの/が抜けているかもしれません",
    help: `${line}行目の${opener}を閉じるつもりなら、${subject}と書いてください。`
  }),
  "misspelled-tag": ({ subject }) => ({
    title: `${subject}の書き間違いかもしれません`,
    help: `この名前のタグは見つかりません。${subject}のつもりなら、つづりを直してください。`
  }),
  "misspelled-module": ({ subject }) => ({
    title: "モジュールの書き方が違うかもしれません",
    help: `[[module ${subject}]]のつもりなら、そのように直してください。`
  }),
  "malformed-closer": ({ subject }) => ({
    title: "閉じるタグの書き方が違うようです",
    help: `空白や余分な記号を入れずに、${subject}と書いてください。`
  }),
  "typographic-character": ({ subject }) => ({
    title:
      subject === "\u3000"
        ? "タグの中に全角の空白があるようです"
        : `タグに使えない記号${subject}があるようです`,
    help: 'タグのかっこ、引用符、空白には、半角の[ ]、"、空白を使ってください。'
  }),
  "unquoted-attribute": ({ subject }) => ({
    title: `${subject}の値が"で囲まれていないようです`,
    help: `${subject}="値"のように書いてください。囲まないと、この設定が無視されることがあります。`
  }),
  "text-after-opener": ({ subject }) => ({
    title: `${subject}のあとに改行が必要かもしれません`,
    help: `同じ行に続けて書くと、${subject}が文字のまま表示されることがあります。`
  }),
  "misplaced-block": ({ subject, parent }) => ({
    title: `${subject}の置き場所が違うようです`,
    help: `${subject}は、${parent}と${closerOf(parent)}の間に書いてください。`
  }),
  "unclosed-inline": ({ subject }) => ({
    title: `${inlineNames[subject].ja}の${subject}が閉じられていないかもしれません`,
    help: `${inlineNames[subject].example}のように両側を囲んでください。ただの文字として書いたなら、このままで問題ありません。`
  }),
  "unfinished-table-row": () => ({
    title: "表の行の終わりに||が抜けているようです",
    help: "行の最後にも||を書いてください。抜けていると、最後のセルが表示されないことがあります。"
  }),
  "missing-space": ({ subject }) => ({
    title: `${subject}のあとに空白が必要かもしれません`,
    help: subject.startsWith("+")
      ? `見出しにするなら、${subject}のあとに半角の空白を入れてください。`
      : subject.startsWith(">")
        ? `引用にするなら、${subject}のあとに半角の空白を入れてください。空白がないと、この行が表示されないことがあります。`
        : `リストにするなら、${subject}のあとに半角の空白を入れてください。`
  })
}

const english: Messages = {
  "unclosed-block": ({ subject, opener }) => ({
    title: `${opener} does not seem to be closed`,
    help: `Write ${subject} where the block should end. Until then, ${opener} may show up as plain text.`
  }),
  "stray-closer": ({ subject, opener }) => ({
    title: `No ${opener} was found for this ${subject}`,
    help: `Either ${opener} is missing above, or this ${subject} is one too many and can be removed.`
  }),
  "crossed-block": ({ subject, opener, line }) => ({
    title: `${subject} seems to be out of order`,
    help: `An outer tag was closed before ${opener} from line ${line}. Close the tag you opened last first.`
  }),
  "unterminated-attribute-quote": () => ({
    title: 'The closing " of this value seems to be missing',
    help: 'Put " on both sides of the value, as in class="name".'
  }),
  "inline-block-crossing": ({ subject, line }) => ({
    title: `The ${inlineNames[subject].en} marker ${subject} seems to span two paragraphs`,
    help: `A blank line separates it from the ${subject} on line ${line}, so they do not pair. Mark each paragraph on its own, as in ${inlineNames[subject].example}.`
  }),
  "unterminated-comment": () => ({
    title: "This comment does not seem to be closed",
    help: "Write --] where the comment should end."
  }),
  "missing-bracket": ({ subject }) => {
    if (
      subject.startsWith("[[[") ||
      (subject.includes("|") && !subject.startsWith("[[include"))
    ) {
      return {
        title: "This page link seems to be missing a bracket",
        help: "Use three brackets on each side, as in [[[page-name|link text]]]."
      }
    }
    if (/^\[\*?(?:https?|ftp):/u.test(subject)) {
      return {
        title: "This external link does not seem to be closed",
        help: "End it with ], as in [https://example.com link text]."
      }
    }
    return {
      title: "This tag seems to be missing a bracket",
      help: "Use two brackets on each side: [[ and ]]."
    }
  },
  "missing-slash": ({ subject, opener, line }) => ({
    title: "This closing tag may be missing its /",
    help: `To close ${opener} from line ${line}, write ${subject}.`
  }),
  "misspelled-tag": ({ subject }) => ({
    title: `Did you mean ${subject}?`,
    help: `There is no tag with this name. If you meant ${subject}, correct the spelling.`
  }),
  "misspelled-module": ({ subject }) => ({
    title: `Did you mean [[module ${subject}]]?`,
    help: `If so, write it as [[module ${subject}]].`
  }),
  "malformed-closer": ({ subject }) => ({
    title: "This closing tag seems to be written differently",
    help: `Write ${subject}, with no spaces or extra characters.`
  }),
  "typographic-character": ({ subject }) => ({
    title:
      subject === "\u3000"
        ? "This tag seems to contain a full-width space"
        : `This tag seems to contain ${subject}, which does not work here`,
    help: 'Use the plain characters [ ] and ", and an ordinary space, inside tags.'
  }),
  "unquoted-attribute": ({ subject }) => ({
    title: `The value of ${subject} seems to be missing its quotes`,
    help: `Write ${subject}="value". Without quotes, this setting may be ignored.`
  }),
  "text-after-opener": ({ subject }) => ({
    title: `${subject} may need a line break after it`,
    help: `With text on the same line, ${subject} may show up as plain text.`
  }),
  "misplaced-block": ({ subject, parent }) => ({
    title: `${subject} seems to be in the wrong place`,
    help: `Put ${subject} between ${parent} and ${closerOf(parent)}.`
  }),
  "unclosed-inline": ({ subject }) => ({
    title: `This ${inlineNames[subject].en} marker ${subject} may not be closed`,
    help: `Mark both sides, as in ${inlineNames[subject].example}. If you meant it as plain text, leave it as it is.`
  }),
  "unfinished-table-row": () => ({
    title: "This table row seems to be missing its last ||",
    help: "End the row with || too. Without it, the last cell may not be shown."
  }),
  "missing-space": ({ subject }) => ({
    title: `${subject} may need a space after it`,
    help: subject.startsWith("+")
      ? `For a heading, put a space after ${subject}.`
      : subject.startsWith(">")
        ? `For a quote, put a space after ${subject}. Without it, this line may not be shown.`
        : `For a list, put a space after ${subject}.`
  })
}

const messages: Record<WikitextMessageLocale, Messages> = { en: english, ja: japanese }
const interfaceText = {
  en: { fix: "Fix it", line: (line: number) => `Line ${line}` },
  ja: { fix: "直す", line: (line: number) => `${line}行目` }
}
const guardSummaries = {
  en: (count: number) =>
    `${count} possible ${count === 1 ? "mistake" : "mistakes"} found. You can save without fixing ${count === 1 ? "it" : "them"}.`,
  ja: (count: number) =>
    `間違いかもしれない箇所が${count}件あります。直さなくても保存できます。`
}

export const wikitextMessageLocale = (
  locales: readonly string[] | undefined
): WikitextMessageLocale => (isJapaneseWikidotLocale(locales?.[0]) ? "ja" : "en")

export const wikitextInterfaceText = (locale: WikitextMessageLocale) =>
  interfaceText[locale]

export const wikitextGuardSummary = (
  count: number,
  locale: WikitextMessageLocale
): string => guardSummaries[locale](count)

export const wikitextLineAt = (source: string, offset: number): number =>
  source.slice(0, offset).split("\n").length

export const describeWikitextIssue = (
  issue: WikitextSyntaxDiagnostic,
  source: string,
  locale: WikitextMessageLocale
): WikitextSyntaxMessage =>
  messages[locale][issue.code]({
    subject: issue.subject,
    opener: issue.subject.replace("[[/", "[["),
    line: wikitextLineAt(source, issue.relatedFrom ?? issue.from),
    parent: parentTags[issue.subject]
  })
