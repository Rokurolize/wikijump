import { isIP } from "node:net"

function normalizeIpCandidate(raw: string): string | null {
  const trimmed = raw.trim().replace(/^"|"$/gu, "")
  if (!trimmed) return null

  let host = trimmed
  if (host.startsWith("[")) {
    const closing = host.indexOf("]")
    if (closing === -1) return null
    host = host.slice(1, closing)
  } else if (/^\d{1,3}(?:\.\d{1,3}){3}:\d+$/u.test(host)) {
    host = host.slice(0, host.lastIndexOf(":"))
  }

  const zoneIndex = host.indexOf("%")
  if (zoneIndex !== -1) host = host.slice(0, zoneIndex)

  return isIP(host) !== 0 ? host : null
}

function parseForwardedForHeader(headerValue: string): string | null {
  for (const entry of headerValue.split(",")) {
    for (const part of entry.split(";")) {
      const [key, value] = part.split("=", 2)
      if (key?.trim().toLowerCase() !== "for" || !value) continue
      const candidate = normalizeIpCandidate(value)
      if (candidate) return candidate
    }
  }
  return null
}

export function resolveClientIp(request: Request, socketPeer: string): string {
  const normalizedPeer = normalizeIpCandidate(socketPeer) ?? socketPeer
  if (isTrustedProxyPeer(normalizedPeer)) {
    const forwardedFor = request.headers.get("x-forwarded-for")
    if (forwardedFor) {
      for (const part of forwardedFor.split(",")) {
        const candidate = normalizeIpCandidate(part)
        if (candidate) return candidate
      }
    }
    const forwarded = request.headers.get("forwarded")
    if (forwarded) {
      const candidate = parseForwardedForHeader(forwarded)
      if (candidate) return candidate
    }
  }
  return normalizedPeer
}

function ipv4FromMappedHex(rest: string): string | null {
  const parts = rest.split(":")
  if (parts.length !== 2) return null
  const high = Number.parseInt(parts[0], 16)
  const low = Number.parseInt(parts[1], 16)
  if (
    !Number.isInteger(high) ||
    !Number.isInteger(low) ||
    high < 0 ||
    high > 0xffff ||
    low < 0 ||
    low > 0xffff
  ) {
    return null
  }
  return `${(high >> 8) & 0xff}.${high & 0xff}.${(low >> 8) & 0xff}.${low & 0xff}`
}

export function isTrustedProxyPeer(peer: string): boolean {
  const normalized = normalizeIpCandidate(peer)
  if (!normalized) return false
  const kind = isIP(normalized)
  if (kind === 4) {
    const [a, b] = normalized.split(".").map(Number)
    if (a === 127) return true
    if (a === 10) return true
    if (a === 172 && b >= 16 && b <= 31) return true
    if (a === 192 && b === 168) return true
    return false
  }
  if (kind === 6) {
    const lower = normalized.toLowerCase()
    if (lower.startsWith("::ffff:")) {
      const embedded = lower.slice("::ffff:".length)
      if (isIP(embedded) === 4) return isTrustedProxyPeer(embedded)
      const decoded = ipv4FromMappedHex(embedded)
      if (decoded) return isTrustedProxyPeer(decoded)
    }
    if (lower === "::1") return true
    if (lower.startsWith("fc") || lower.startsWith("fd")) return true
    const firstHextet = Number.parseInt(lower.split(":", 1)[0] || "0", 16)
    return firstHextet >= 0xfe80 && firstHextet <= 0xfebf
  }
  return false
}
