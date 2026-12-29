const unusedSerializedPageFields = ["authorship", "page_reading_time"] as const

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
  return projected as Omit<T, (typeof unusedSerializedPageFields)[number]>
}

export const buildPageLoadData = <TParentData, TViewData extends object, TForms>(
  parentData: TParentData,
  viewData: TViewData,
  forms: TForms
): TParentData & TViewData & { forms: TForms } => {
  return {
    ...parentData,
    ...projectPageViewData(viewData),
    forms
  } as TParentData & TViewData & { forms: TForms }
}
