import type { RequestHandler } from "./$types"

export const fallback: RequestHandler = () =>
  new Response("I'm a Teapot", {
    status: 418,
    headers: { "content-type": "text/plain" }
  })
