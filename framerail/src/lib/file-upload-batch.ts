export const MAX_MULTI_FILE_UPLOAD = 25

export type QueuedFileLike = {
  name: string
  size: number
}

export type MergeQueuedFilesResult<T extends QueuedFileLike> = {
  files: T[]
  skippedDuplicates: string[]
  overflowCount: number
}

export function mergeQueuedFiles<T extends QueuedFileLike>(
  existing: readonly T[],
  incoming: readonly T[],
  maxFiles = MAX_MULTI_FILE_UPLOAD
): MergeQueuedFilesResult<T> {
  const files: T[] = [...existing]
  const seen = new Set(existing.map((entry) => entry.name.trim().toLowerCase()))
  const skippedDuplicates: string[] = []
  let overflowCount = 0

  for (const item of incoming) {
    const key = item.name.trim().toLowerCase()
    if (seen.has(key)) {
      skippedDuplicates.push(item.name)
      continue
    }
    if (files.length >= maxFiles) {
      overflowCount += 1
      continue
    }
    seen.add(key)
    files.push(item)
  }

  return { files, skippedDuplicates, overflowCount }
}

export function removeQueuedFile<T>(existing: readonly T[], index: number): T[] {
  if (index < 0 || index >= existing.length) return [...existing]
  return existing.filter((_, idx) => idx !== index)
}

export function formatFileSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return "0 B"
  if (bytes < 1024) return `${Math.round(bytes)} B`
  const units = ["KB", "MB", "GB"]
  let value = bytes / 1024
  let unitIndex = 0
  while (value >= 1024 && unitIndex < units.length - 1) {
    value /= 1024
    unitIndex += 1
  }
  return `${value.toFixed(1)} ${units[unitIndex]}`
}
