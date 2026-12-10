import { json } from "@sveltejs/kit"
import { buildApiV1Index } from "$lib/server/wikijump-api-v1"
import type { RequestHandler } from "./$types"

export const GET: RequestHandler = () => json(buildApiV1Index())
