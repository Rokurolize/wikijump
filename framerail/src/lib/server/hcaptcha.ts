export const DEFAULT_HCAPTCHA_VERIFY_URL = "https://api.hcaptcha.com/siteverify"

export interface HCaptchaServerConfig {
  enabled: boolean
  siteKey: string
  secretKey: string
  verifyUrl: string
}

export interface HCaptchaVerifyResult {
  ok: boolean
  skipped?: boolean
  errorCodes: string[]
}

export function readHCaptchaConfig(
  env: Record<string, string | undefined> = process.env
): HCaptchaServerConfig {
  const siteKey = (env.HCAPTCHA_SITE_KEY ?? "").trim()
  const secretKey = (env.HCAPTCHA_SECRET_KEY ?? "").trim()
  const verifyUrl = (env.HCAPTCHA_VERIFY_URL ?? DEFAULT_HCAPTCHA_VERIFY_URL).trim()
  return {
    enabled: siteKey.length > 0 && secretKey.length > 0,
    siteKey,
    secretKey,
    verifyUrl: verifyUrl || DEFAULT_HCAPTCHA_VERIFY_URL
  }
}

export function parseHCaptchaVerifyBody(raw: unknown): HCaptchaVerifyResult {
  if (!raw || typeof raw !== "object") {
    return { ok: false, errorCodes: ["invalid-json"] }
  }
  const record = raw as Record<string, unknown>
  const success = record.success === true
  const errorCodes = Array.isArray(record["error-codes"])
    ? record["error-codes"].filter((v): v is string => typeof v === "string")
    : []
  return { ok: success, errorCodes }
}

export async function verifyHCaptchaToken(
  token: string | null | undefined,
  remoteIp?: string | null,
  config: HCaptchaServerConfig = readHCaptchaConfig(),
  fetchImpl: typeof fetch = fetch
): Promise<HCaptchaVerifyResult> {
  if (!config.enabled) {
    return { ok: true, skipped: true, errorCodes: [] }
  }
  const trimmed = (token ?? "").trim()
  if (!trimmed) {
    return { ok: false, errorCodes: ["missing-input-response"] }
  }
  if (process.env.OFFLINE_LOCK) {
    return { ok: true, skipped: true, errorCodes: [] }
  }

  const body = new URLSearchParams({
    secret: config.secretKey,
    response: trimmed
  })
  if (remoteIp && remoteIp.trim().length > 0) {
    body.set("remoteip", remoteIp.trim())
  }

  const response = await fetchImpl(config.verifyUrl, {
    method: "POST",
    headers: { "content-type": "application/x-www-form-urlencoded" },
    body
  })
  if (!response.ok) {
    return { ok: false, errorCodes: [`http-${response.status}`] }
  }
  return parseHCaptchaVerifyBody(await response.json())
}
