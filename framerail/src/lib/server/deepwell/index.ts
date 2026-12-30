import { JSONRPCClient } from "json-rpc-2.0"

import type { Nullable } from "$lib/types"
import type { JSONRPCRequest } from "json-rpc-2.0"
import type { RequestContext } from "../request-context"
import { stripPrivateDeepwellErrorData } from "./public-error.ts"
import { deepwellRpcAuthorization } from "./rpc-auth.ts"
import { deepwellJsonRpcUrl } from "./url.ts"

export const DEEPWELL_HOST = process.env.DEEPWELL_HOST || "localhost"
export const DEEPWELL_PORT = process.env.DEEPWELL_PORT || 2747
export const DEEPWELL_URL = deepwellJsonRpcUrl(DEEPWELL_HOST, DEEPWELL_PORT)
export const DEEPWELL_RPC_TIMEOUT_MS = 30_000

export const client = new JSONRPCClient<RequestContext>(sendJsonRpcRequest)

export async function sendJsonRpcRequest(
  request: JSONRPCRequest,
  reqContext: RequestContext = {},
  timeoutMs = DEEPWELL_RPC_TIMEOUT_MS
): Promise<void> {
  const headers = deepwellRequestHeaders(reqContext)
  const controller = new AbortController()
  const timeout = setTimeout(() => controller.abort(), timeoutMs)

  try {
    const response = await fetch(DEEPWELL_URL, {
      method: "POST",
      redirect: "error",
      headers,
      body: JSON.stringify(request),
      signal: controller.signal
    })

    if (!response.ok) {
      throw new Error(`DEEPWELL RPC transport returned HTTP ${response.status}`)
    }
    const data = stripPrivateDeepwellErrorData(await response.json())
    client.receive(data)
  } catch (error) {
    if (error instanceof Error && error.name === "AbortError") {
      throw new Error("DEEPWELL RPC transport timed out", { cause: error })
    }
    throw error
  } finally {
    clearTimeout(timeout)
  }
}

export function deepwellRequestHeaders(
  reqContext: RequestContext = {},
  authorization = deepwellRpcAuthorization()
): Record<string, string> {
  const headers: Record<string, string> = {
    authorization,
    "content-type": "application/json"
  }

  if (reqContext?.sessionToken) {
    headers["X-Deepwell-Session-Token"] = reqContext.sessionToken
  }
  if (reqContext?.siteId) {
    headers["X-Deepwell-Site-Id"] = reqContext.siteId.toString()
  }
  if (reqContext?.page) {
    const page = reqContext.page.toString()
    if (/^[ -~]+$/u.test(page)) {
      headers["X-Deepwell-Page"] = page
    } else {
      headers["X-Deepwell-Page-Encoded"] = encodeURIComponent(page)
    }
  }
  if (reqContext?.localPageMutationActor) {
    headers["X-Deepwell-Local-Page-Mutation-Actor"] = "-1"
  }

  return headers
}

export async function ping(): Promise<void> {
  await client.request("ping", {})
}

export interface PostgresStatus {
  ok: boolean
  version: Nullable<string>
  error: Nullable<string>
}

export interface RedisStatus {
  ok: boolean
  server_name: Nullable<string>
  redis_version: Nullable<string>
  valkey_version: Nullable<string>
  error: Nullable<string>
}

export interface S3Status {
  ok: boolean
  probe_key: string
  status_code: Nullable<number>
  error: Nullable<string>
}

export interface InstanceStatus {
  ok: boolean
  postgres: PostgresStatus
  redis: RedisStatus
  s3: S3Status
}

export async function status(): Promise<InstanceStatus> {
  return client.request("status", {})
}

export type RegistrationMode = "open" | "passcode" | "closed"

interface Info {
  package: PackageInfo
  compile_info: CompileInfo

  current_time: string
  hostname: string
  config_path: string
  registration_open: boolean
  registration_mode: RegistrationMode
  registration_challenge_required?: boolean
}

interface PackageInfo {
  name: string
  description: string
  license: string
  repository: string
  version: string
}

interface CompileInfo {
  built_at: string
  rustc_version: string
  cargo_version: string
  endian: string
  target: string
  threads: number
  git_commit: Nullable<string>
  ftml_commit: string
}

export async function info(): Promise<Info> {
  return client.request("info", {})
}

console.info(`Using DEEPWELL service at ${DEEPWELL_URL}`)
