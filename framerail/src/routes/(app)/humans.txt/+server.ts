import type { RequestHandler } from "./$types"

const HUMANS_TXT = [
  "/* PROJECT */",
  "Name: Wikijump",
  "Description: Open-source wiki platform compatible with Wikidot sites, built with Deepwell (Rust), Framerail (SvelteKit), and FTML.",
  "Repository: https://github.com/Rokurolize/wikijump",
  "About: /-/about",
  "License: GNU Affero General Public License v3.0 (AGPL-3.0)",
  "",
  "/* TEAM */",
  "Maintainers: Wikijump Team & Contributors",
  "",
  "/* TECHNOLOGY */",
  "Backend: Deepwell (Rust, SeaORM, PostgreSQL, Redis)",
  "Frontend: Framerail (SvelteKit, TypeScript)",
  "Markup: FTML (Rust)"
].join("\n")

const HUMANS_TXT_HEADERS = {
  "cache-control": "public, max-age=3600",
  "content-type": "text/plain; charset=utf-8"
}

export const GET: RequestHandler = () =>
  new Response(`${HUMANS_TXT}\n`, {
    status: 200,
    headers: HUMANS_TXT_HEADERS
  })

export const HEAD: RequestHandler = () =>
  new Response(null, {
    status: 200,
    headers: HUMANS_TXT_HEADERS
  })
