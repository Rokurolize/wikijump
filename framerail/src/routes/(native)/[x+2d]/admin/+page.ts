import { loadAdminSection } from "$lib/admin/admin-section-loader"
import { parseAdminSection } from "$lib/admin/admin-sections"

import type { PageLoad } from "./$types"

export const load: PageLoad = async ({ data }) => {
  const section = parseAdminSection(data.adminSection) ?? "all"
  await loadAdminSection(section)
  return data
}
