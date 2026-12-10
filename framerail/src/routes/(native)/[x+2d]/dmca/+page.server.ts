import { PUBLISHED_DMCA_NOTICES, resolveDmcaArchiveUrl } from "$lib/dmca-notices"

export async function load({ parent }) {
  const parentData = await parent()
  return {
    ...parentData,
    notices: [...PUBLISHED_DMCA_NOTICES],
    externalArchiveUrl: resolveDmcaArchiveUrl()
  }
}
