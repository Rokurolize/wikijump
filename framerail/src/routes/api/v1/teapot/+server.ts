import { buildApiV1TeapotResponse } from "$lib/server/wikijump-api-v1"
import type { RequestHandler } from "./$types"

export const fallback: RequestHandler = () => buildApiV1TeapotResponse()
