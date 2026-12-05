import type { PageRevisionDiffLine } from "$lib/server/deepwell/page"

export const REVISION_DIFF_CONTEXT_LINES = 3
export const REVISION_DIFF_COLLAPSE_THRESHOLD = 6

export type RevisionDiffMode = "full" | "changes"

export const INITIAL_REVISION_DIFF_MODE: RevisionDiffMode = "changes"

export type RevisionDiffViewSegment =
  { type: "line"; index: number } | { type: "gap"; start: number; end: number }

type HunkRange = [number, number]

const lineSegment = (index: number): RevisionDiffViewSegment => ({
  type: "line",
  index
})

const allLines = (lines: PageRevisionDiffLine[]): RevisionDiffViewSegment[] =>
  lines.map((_line, index) => lineSegment(index))

const mergeHunkRanges = (ranges: HunkRange[]): HunkRange[] => {
  const merged: HunkRange[] = []

  for (const [start, end] of ranges) {
    const previous = merged.at(-1)
    if (previous && start - previous[1] - 1 <= REVISION_DIFF_COLLAPSE_THRESHOLD) {
      previous[1] = Math.max(previous[1], end)
    } else {
      merged.push([start, end])
    }
  }

  return merged
}

const changeHunkRanges = (lines: PageRevisionDiffLine[]): HunkRange[] => {
  const lastIndex = lines.length - 1
  const ranges: HunkRange[] = []

  for (const [index, line] of lines.entries()) {
    if (line.kind === "unchanged") continue
    ranges.push([
      Math.max(0, index - REVISION_DIFF_CONTEXT_LINES),
      Math.min(lastIndex, index + REVISION_DIFF_CONTEXT_LINES)
    ])
  }

  return mergeHunkRanges(ranges)
}

const keepShortEdgeGapsVisible = (
  ranges: HunkRange[],
  lineCount: number
): HunkRange[] => {
  if (ranges.length === 0) return ranges

  const first = ranges[0]
  if (first[0] <= REVISION_DIFF_COLLAPSE_THRESHOLD) {
    first[0] = 0
  }

  const last = ranges[ranges.length - 1]
  if (lineCount - 1 - last[1] <= REVISION_DIFF_COLLAPSE_THRESHOLD) {
    last[1] = lineCount - 1
  }

  return ranges
}

export const buildRevisionDiffView = (
  lines: PageRevisionDiffLine[],
  mode: RevisionDiffMode,
  expandedGaps: Iterable<number> = []
): RevisionDiffViewSegment[] => {
  if (mode === "full" || lines.length === 0) {
    return allLines(lines)
  }

  const ranges = keepShortEdgeGapsVisible(changeHunkRanges(lines), lines.length)
  if (ranges.length === 0) {
    return allLines(lines)
  }

  const expanded = new Set(expandedGaps)
  const segments: RevisionDiffViewSegment[] = []
  let cursor = 0

  for (const [start, end] of ranges) {
    if (start > cursor) {
      if (expanded.has(cursor)) {
        for (let index = cursor; index < start; index += 1) {
          segments.push(lineSegment(index))
        }
      } else {
        segments.push({ type: "gap", start: cursor, end: start })
      }
    }

    for (let index = start; index <= end; index += 1) {
      segments.push(lineSegment(index))
    }

    cursor = end + 1
  }

  if (cursor < lines.length) {
    if (expanded.has(cursor)) {
      for (let index = cursor; index < lines.length; index += 1) {
        segments.push(lineSegment(index))
      }
    } else {
      segments.push({ type: "gap", start: cursor, end: lines.length })
    }
  }

  return segments
}

export const revisionDiffHasGaps = (lines: PageRevisionDiffLine[]): boolean =>
  buildRevisionDiffView(lines, "changes").some((segment) => segment.type === "gap")

export const formatRevisionDiffGapLabel = (template: string, count: number): string =>
  template.replaceAll("{count}", String(count))
