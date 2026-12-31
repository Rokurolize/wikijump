import { PUBLISHED_DMCA_NOTICES, resolveDmcaArchiveUrl } from "$lib/dmca-notices"

export function load() {
  return {
    notices: [...PUBLISHED_DMCA_NOTICES],
    externalArchiveUrl: resolveDmcaArchiveUrl()
  }
}
