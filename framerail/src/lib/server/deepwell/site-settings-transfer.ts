import { client } from "$lib/server/deepwell"

import type { RequestContext } from "$lib/server/request-context"

const HEXADECIMAL_DATA = /^(?:[0-9a-f]{2})*$/iu

export interface SiteSettingsExportResult {
  document: Buffer<ArrayBuffer>
  categories: string[]
}

export interface SiteSettingsImportResult {
  snapshot: Buffer<ArrayBuffer>
  applied_categories: string[]
  failed_category?: string | null
  failed_field?: string | null
  error?: string | null
}

export async function siteSettingsExport(
  siteId: number,
  categories: string[] | undefined,
  ipAddress: string,
  context: RequestContext = {}
): Promise<SiteSettingsExportResult> {
  const result = await client.request(
    "site_settings_export",
    {
      site: siteId,
      categories,
      ip_address: ipAddress
    },
    context
  )
  const documentHex = result?.document
  if (typeof documentHex !== "string" || !HEXADECIMAL_DATA.test(documentHex)) {
    throw new Error("Deepwell returned invalid hexadecimal site settings export data")
  }
  return {
    document: Buffer.from(documentHex, "hex"),
    categories: Array.isArray(result?.categories)
      ? result.categories.filter((value: unknown) => typeof value === "string")
      : []
  }
}

export async function siteSettingsImport(
  siteId: number,
  document: Buffer<ArrayBuffer> | Uint8Array,
  categories: string[] | undefined,
  ipAddress: string,
  context: RequestContext = {}
): Promise<SiteSettingsImportResult> {
  const documentHex = Buffer.isBuffer(document)
    ? document.toString("hex")
    : Buffer.from(document).toString("hex")
  const result = await client.request(
    "site_settings_import",
    {
      site: siteId,
      document: documentHex,
      categories,
      ip_address: ipAddress
    },
    context
  )
  const snapshotHex = result?.snapshot
  if (typeof snapshotHex !== "string" || !HEXADECIMAL_DATA.test(snapshotHex)) {
    throw new Error("Deepwell returned invalid hexadecimal site settings snapshot data")
  }
  return {
    snapshot: Buffer.from(snapshotHex, "hex"),
    applied_categories: Array.isArray(result?.applied_categories)
      ? result.applied_categories.filter((value: unknown) => typeof value === "string")
      : [],
    failed_category:
      typeof result?.failed_category === "string" ? result.failed_category : null,
    failed_field: typeof result?.failed_field === "string" ? result.failed_field : null,
    error: typeof result?.error === "string" ? result.error : null
  }
}
