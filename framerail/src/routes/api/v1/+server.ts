import { buildApiV1IndexResponse } from "$lib/server/wikijump-api-v1"
import type { RequestHandler } from "./$types"

export const GET: RequestHandler = () => buildApiV1IndexResponse()
