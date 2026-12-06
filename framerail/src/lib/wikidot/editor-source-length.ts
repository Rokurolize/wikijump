// Mirrors Deepwell's MAX_PAGE_SOURCE_LENGTH in deepwell/src/services/page/service.rs,
// where the save path rejects longer sources after counting str::chars().
export const MAX_PAGE_SOURCE_LENGTH = 200_001

export function countPageSourceCharacters(source: string): number {
  return Array.from(source).length
}

export function formatPageSourceLength(source: string): string {
  return `${countPageSourceCharacters(source)}/${MAX_PAGE_SOURCE_LENGTH}`
}
