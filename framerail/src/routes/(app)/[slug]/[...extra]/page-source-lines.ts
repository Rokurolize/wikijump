export function pageSourceLineCount(source: string): number {
  if (source.length === 0) return 1
  let count = 1
  for (let i = 0; i < source.length; i++) {
    if (source.charCodeAt(i) === 10) count++
  }
  return count
}
