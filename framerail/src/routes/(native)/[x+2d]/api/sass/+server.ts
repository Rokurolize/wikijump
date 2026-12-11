import { compileSassSource } from "$lib/server/sass-compile"
import { json } from "@sveltejs/kit"
import type { RequestHandler } from "./$types"

export const POST: RequestHandler = async ({ request }) => {
  let payload: unknown
  try {
    payload = await request.json()
  } catch {
    return json({ ok: false, error: "Invalid JSON request body." }, { status: 400 })
  }

  if (!payload || typeof payload !== "object" || Array.isArray(payload)) {
    return json(
      { ok: false, error: "Request body must be a JSON object." },
      { status: 400 }
    )
  }

  const { source, syntax, style } = payload as Record<string, unknown>
  if (typeof source !== "string") {
    return json(
      { ok: false, error: "Missing required 'source' string." },
      { status: 400 }
    )
  }

  const result = compileSassSource({
    source,
    syntax: syntax === "indented" ? "indented" : "scss",
    style: style === "compressed" ? "compressed" : "expanded"
  })

  if (!result.ok) {
    return json(
      {
        ok: false,
        error: result.error,
        line: result.line,
        column: result.column
      },
      { status: result.status }
    )
  }

  return json({
    ok: true,
    css: result.css,
    syntax: result.syntax,
    style: result.style
  })
}
