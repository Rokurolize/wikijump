export const MESSAGE_PER_PAGE_OPTIONS = [25, 50, 100, 200] as const
export const MESSAGE_DEFAULT_PER_PAGE = 50
export type MessagePerPage = (typeof MESSAGE_PER_PAGE_OPTIONS)[number]

export interface MessagePagination {
  page: number
  perPage: MessagePerPage
  offset: number
}

function parsePage(value: string | null): number {
  if (value === null || !/^\d+$/u.test(value)) return 1
  const page = Number(value)
  return Number.isSafeInteger(page) && page >= 1 ? page : 1
}

function parsePerPage(value: string | null): MessagePerPage {
  if (value === null || !/^\d+$/u.test(value)) return MESSAGE_DEFAULT_PER_PAGE
  const perPage = Number(value)
  return (MESSAGE_PER_PAGE_OPTIONS as readonly number[]).includes(perPage)
    ? (perPage as MessagePerPage)
    : MESSAGE_DEFAULT_PER_PAGE
}

export function parseMessagePagination(searchParams: URLSearchParams): MessagePagination {
  const perPage = parsePerPage(searchParams.get("perPage"))
  const page = parsePage(searchParams.get("page"))
  const offset = (page - 1) * perPage
  if (!Number.isSafeInteger(offset)) {
    return { page: 1, perPage, offset: 0 }
  }
  return { page, perPage, offset }
}

export function messagePageHref(baseHref: string, page: number, perPage: number): string {
  const parameters = new URLSearchParams({
    page: page.toString(),
    perPage: perPage.toString()
  })
  return `${baseHref}?${parameters.toString()}`
}
