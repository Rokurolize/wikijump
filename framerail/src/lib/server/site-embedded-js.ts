import { createHash } from "node:crypto"

export const MAX_SITE_EMBEDDED_JS_BYTES = 64 * 1024

export type SiteEmbeddedJsSettingsInput = {
  enabled?: boolean | null
  script?: string | null
}

export type SiteEmbeddedJsPayload = {
  script: string
  cspHash: string
}

export function computeSiteScriptCspHash(script: string): string {
  const digest = createHash("sha256").update(script, "utf8").digest("base64")
  return `'sha256-${digest}'`
}

export function buildSiteEmbeddedJsPayload(
  settings: SiteEmbeddedJsSettingsInput | null | undefined
): SiteEmbeddedJsPayload | null {
  if (!settings?.enabled || typeof settings.script !== "string") {
    return null
  }
  const script = settings.script
  if (script.trim().length === 0) {
    return null
  }
  if (Buffer.byteLength(script, "utf8") > MAX_SITE_EMBEDDED_JS_BYTES) {
    return null
  }
  if (/<\/script/iu.test(script)) {
    return null
  }
  return {
    script,
    cspHash: computeSiteScriptCspHash(script)
  }
}
