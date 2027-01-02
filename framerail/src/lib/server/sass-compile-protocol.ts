export const MAX_SASS_SOURCE_BYTES = 200_000
export const MAX_SASS_OUTPUT_BYTES = 2_000_000
export const MAX_SASS_ERROR_BYTES = 8_192

export type SassSyntax = "scss" | "indented"
export type SassOutputStyle = "expanded" | "compressed"

export interface SassCompileRequest {
  source: string
  syntax?: SassSyntax
  style?: SassOutputStyle
}

export type SassCompileResult =
  | {
      ok: true
      css: string
      syntax: SassSyntax
      style: SassOutputStyle
    }
  | {
      ok: false
      status: number
      error: string
      line?: number
      column?: number
    }
