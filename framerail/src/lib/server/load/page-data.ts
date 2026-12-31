const unusedSerializedPageFields = ["authorship", "page_reading_time"] as const

const shouldEmbedWikitext = (data: Record<string, unknown>): boolean => {
  if (data.view !== "found") return true
  const options = data.options
  if (!options || typeof options !== "object") return false
  const pageOptions = options as {
    edit?: unknown
    debug?: unknown
    no_render?: unknown
  }
  return Boolean(pageOptions.edit || pageOptions.debug || pageOptions.no_render)
}

export type SerializedPageFieldBytes = Record<string, number>

export const measureSerializedPageFieldBytes = (
  data: Record<string, unknown>
): SerializedPageFieldBytes => {
  const encoder = new TextEncoder()
  return Object.fromEntries(
    Object.entries(data).map(([key, value]) => [
      key,
      encoder.encode(JSON.stringify({ [key]: value })).byteLength
    ])
  )
}

export const projectPageViewData = <T extends object>(data: T) => {
  const projected = { ...data } as Record<string, unknown>
  for (const field of unusedSerializedPageFields) delete projected[field]
  if (!shouldEmbedWikitext(projected)) delete projected.wikitext
  return projected as Omit<T, (typeof unusedSerializedPageFields)[number]>
}

export const buildPageLoadData = <TParentData, TViewData extends object, TForms>(
  parentData: TParentData,
  viewData: TViewData,
  forms: TForms
): TParentData & TViewData & { forms: TForms } => {
  const loadData = {
    ...parentData,
    ...projectPageViewData(viewData)
  } as TParentData & TViewData & { forms: TForms }
  if (Object.keys(forms as object).length > 0) loadData.forms = forms
  return loadData
}
