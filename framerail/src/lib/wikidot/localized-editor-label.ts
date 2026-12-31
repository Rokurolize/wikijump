export const interpolateEditorLabel = (
  template: string,
  variables: Record<string, string | number> = {}
): string =>
  template.replace(/\{\s*\$\s*([a-zA-Z0-9_]+)\s*\}/gu, (match, name: string) =>
    Object.hasOwn(variables, name) ? String(variables[name]) : match
  )

export const localizedEditorLabel = (
  catalogue: Record<string, string | undefined> | undefined,
  key: string,
  fallback: string
): string => {
  const translated = catalogue?.[key]
  return typeof translated === "string" && translated.trim() !== "" && translated !== key
    ? translated
    : fallback
}
