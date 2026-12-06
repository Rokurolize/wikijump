const EDIT_ARGUMENT = "edit"
const NOREDIRECT_ARGUMENT = "noredirect"
const BOOLEAN_VALUES = new Set(["true", "false", "0", "1"])

const routeSegments = (extra: string | undefined): string[] =>
  (extra ?? "").split("/").filter((segment) => segment !== "")

const isArgument = (segment: string, argument: string): boolean =>
  segment.toLowerCase() === argument

const isBooleanValue = (segment: string | undefined): boolean =>
  segment !== undefined && BOOLEAN_VALUES.has(segment.toLowerCase())

const withoutEditInvocation = (segments: string[]): string[] => {
  let editIndex = -1
  for (let index = segments.length - 1; index >= 0; index -= 1) {
    if (isArgument(segments[index], EDIT_ARGUMENT)) {
      editIndex = index
      break
    }
  }
  if (editIndex < 0) return segments
  const end = isBooleanValue(segments[editIndex + 1]) ? editIndex + 2 : editIndex + 1
  return [...segments.slice(0, editIndex), ...segments.slice(end)]
}

const withoutArgument = (segments: string[], argument: string): string[] => {
  const remaining: string[] = []
  for (let index = 0; index < segments.length; index += 1) {
    if (!isArgument(segments[index], argument)) {
      remaining.push(segments[index])
    } else if (isBooleanValue(segments[index + 1])) {
      index += 1
    }
  }
  return remaining
}

export const savedPageRoute = (
  slug: string,
  redirectEffective: boolean,
  extra?: string
): string => {
  const remaining = withoutEditInvocation(routeSegments(extra))
  const segments = redirectEffective
    ? [...withoutArgument(remaining, NOREDIRECT_ARGUMENT), NOREDIRECT_ARGUMENT, "true"]
    : remaining
  return segments.length > 0 ? `${slug}/${segments.join("/")}` : slug
}

export const canceledPageRoute = (
  slug: string,
  options: { noRedirect?: boolean; noRender?: boolean }
): string =>
  `${slug}${options.noRender ? "/norender" : ""}${options.noRedirect ? "/noredirect/true" : ""}`
