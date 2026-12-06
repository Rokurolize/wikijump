import type { RequestHandler } from "./$types"

const SECURITY_TXT = [
  "Contact: mailto:security@wikijump.org",
  "Preferred-Languages: en",
  "Policy: https://github.com/Rokurolize/wikijump/blob/develop/SECURITY.md",
  "Expires: 2027-12-06T00:00:00Z"
].join("\n")

const SECURITY_TXT_HEADERS = {
  "cache-control": "public, max-age=3600",
  "content-type": "text/plain; charset=utf-8"
}

export const GET: RequestHandler = () =>
  new Response(`${SECURITY_TXT}\n`, {
    status: 200,
    headers: SECURITY_TXT_HEADERS
  })

export const HEAD: RequestHandler = () =>
  new Response(null, {
    status: 200,
    headers: SECURITY_TXT_HEADERS
  })
