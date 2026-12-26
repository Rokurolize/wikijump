export const MAX_PAGE_SOURCE_LENGTH = 200_001

export function countPageSourceCharacters(source: string): number {
  return Array.from(source).length
}

export function formatPageSourceLength(source: string): string {
  return `${countPageSourceCharacters(source)}/${MAX_PAGE_SOURCE_LENGTH}`
}
