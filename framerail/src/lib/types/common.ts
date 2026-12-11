import type { Locales } from "../../types"
export type { Locales }
export type Optional<T> = T | undefined
export type Nullable<T> = T | null
export type JsonValue =
  string | number | boolean | null | { [key: string]: JsonValue } | JsonValue[]
export type TranslateKeys = {
  [P in keyof Locales]?: Record<string, string | number>
}
export type TranslatedKeys = Partial<Locales>

export enum Layout {
  WIKIDOT = "wikidot",
  WIKIJUMP = "wikijump"
}

export enum License {
  CcBySa40 = "cc-by-sa-4.0",
  CcBy40 = "cc-by-4.0",
  CcByNd40 = "cc-by-nd-4.0",
  CcByNc40 = "cc-by-nc-4.0",
  CcByNcSa40 = "cc-by-nc-sa-4.0",
  CcByNcNd40 = "cc-by-nc-nd-4.0",
  CcBySa30 = "cc-by-sa-3.0",
  CcBy30 = "cc-by-3.0",
  CcByNd30 = "cc-by-nd-3.0",
  CcByNc30 = "cc-by-nc-3.0",
  CcByNcSa30 = "cc-by-nc-sa-3.0",
  CcByNcNd30 = "cc-by-nc-nd-3.0",
  CcBySa25 = "cc-by-sa-2.5",
  CcBy25 = "cc-by-2.5",
  CcByNd25 = "cc-by-nd-2.5",
  CcByNc25 = "cc-by-nc-2.5",
  CcByNcSa25 = "cc-by-nc-sa-2.5",
  CcByNcNd25 = "cc-by-nc-nd-2.5",
  GnuFdl13 = "gnu-fdl-1.3",
  GnuFdl12 = "gnu-fdl-1.2",
  GnuFdl11 = "gnu-fdl-1.1",
  Cc0 = "cc0"
}
