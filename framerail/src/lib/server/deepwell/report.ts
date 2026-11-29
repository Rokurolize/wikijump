import type { RequestContext } from "../request-context"
import { client } from "$lib/server/deepwell"

export interface ReportCreateOutput {
  report_id: number
  created: boolean
}

export async function reportCreate(
  objectType: "user" | "message",
  objectId: string,
  reason: string,
  body: string | null,
  ipAddress: string,
  requestContext: RequestContext = {}
): Promise<ReportCreateOutput> {
  return client.request(
    "report_create",
    {
      object_type: objectType,
      object_id: objectId,
      reason,
      body,
      ip_address: ipAddress
    },
    requestContext
  )
}
