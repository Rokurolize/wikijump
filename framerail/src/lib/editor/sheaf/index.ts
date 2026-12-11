/** Public exports for the Sheaf FTML editor module. */

export {
  computeBlockIndent,
  computeEnterContinuation,
  sheafFormattingKeymap
} from "./formatting-assistance"
export type { ContinuationEdit } from "./formatting-assistance"
export { ftmlLanguage } from "./ftml-language"
export type { FtmlStreamState } from "./ftml-language"
export {
  completeFtml,
  diagnoseFtml,
  extractFtmlOutline,
  ftmlCompletionSource,
  ftmlLinterSource,
  hoverFtml
} from "./ftml-language-service"
export type {
  FtmlDiagnostic,
  FtmlHoverInfo,
  FtmlOutlineItem
} from "./ftml-language-service"
export {
  checkFtmlSpelling,
  createFtmlSpellcheckLinter,
  extractSpellcheckTokens,
  PERSONAL_DICTIONARY_STORAGE_KEY,
  PersonalDictionary,
  shouldIgnoreSpellToken
} from "./spellcheck"
export type { SpellDictionary, SpellToken } from "./spellcheck"
