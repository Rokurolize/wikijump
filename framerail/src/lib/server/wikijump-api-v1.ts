export const WIKIJUMP_API_VERSION = "1.0.0"

export type WikijumpApiV1Index = {
  version: string
  status: "ok"
  endpoints: {
    index: string
    teapot: string
    forumPostSource: string
  }
}

export function buildApiV1Index(): WikijumpApiV1Index {
  return {
    version: WIKIJUMP_API_VERSION,
    status: "ok",
    endpoints: {
      index: "/api/v1",
      teapot: "/api/v1/teapot",
      forumPostSource: "/api/v1/forum/posts/{id}/source"
    }
  }
}

const textEncoder = new TextEncoder()
const API_V1_INDEX_BODY = JSON.stringify(buildApiV1Index())
const API_V1_INDEX_CONTENT_LENGTH = textEncoder
  .encode(API_V1_INDEX_BODY)
  .byteLength.toString()

export function buildApiV1IndexResponse(): Response {
  return new Response(API_V1_INDEX_BODY, {
    headers: {
      "content-length": API_V1_INDEX_CONTENT_LENGTH,
      "content-type": "application/json"
    }
  })
}

const API_V1_TEAPOT_BODY = JSON.stringify({
  status: 418,
  error: "I'm a teapot",
  message: "Short and stout."
})

export function buildApiV1TeapotResponse(): Response {
  return new Response(API_V1_TEAPOT_BODY, {
    status: 418,
    headers: {
      "content-type": "application/json; charset=utf-8"
    }
  })
}

export function parsePositiveIntId(raw: string | undefined): number | null {
  if (!raw || !/^[1-9][0-9]*$/u.test(raw)) return null
  const parsed = Number(raw)
  return Number.isSafeInteger(parsed) && parsed > 0 ? parsed : null
}
