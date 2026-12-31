import { client } from "$lib/server/deepwell"

import type { RequestContext } from "$lib/server/request-context"

const HEXADECIMAL_DATA = /^(?:[0-9a-f]{2})*$/iu

export async function siteBackupExport(
  siteId: number,
  context: RequestContext = {}
): Promise<Buffer<ArrayBuffer>> {
  const archiveHex: string = await client.request(
    "site_backup_export",
    { site: siteId },
    context
  )
  if (!HEXADECIMAL_DATA.test(archiveHex)) {
    throw new Error("Deepwell returned invalid hexadecimal site backup data")
  }
  return Buffer.from(archiveHex, "hex")
}
