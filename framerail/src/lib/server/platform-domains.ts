import { parseDeploymentEnvironment } from "./deployment-environment.ts"

const DEFAULT_PLATFORM_DOMAINS = {
  local: { main: "wikijump.localhost", files: "wjfiles.localhost" },
  dev: { main: "wikijump.dev", files: "wjfiles.dev" },
  prod: { main: "wikijump.com", files: "wjfiles.com" }
}

const HOSTNAME =
  /^(?:[a-z0-9](?:[a-z0-9-]*[a-z0-9])?\.)*[a-z0-9](?:[a-z0-9-]*[a-z0-9])?$/u

// Single-label names that are special-use (RFC 6761 and common private
// conventions) rather than public suffixes delegated to unrelated
// registrants, so scoping a cookie to them cannot share it beyond the
// operator's own hosts.
const SPECIAL_USE_SINGLE_LABELS = new Set([
  "localhost",
  "local",
  "internal",
  "intranet",
  "home",
  "lan",
  "corp",
  "private",
  "test",
  "example",
  "invalid"
])

const configuredHostname = (
  value: string | undefined,
  name: string,
  fallback: string
): string => {
  if (value === undefined || value === "") return fallback
  if (!HOSTNAME.test(value)) {
    throw new Error(
      `${name} must be a bare lowercase hostname (set the port with WIKIJUMP_HTTPS_PORT): ${JSON.stringify(value)}`
    )
  }
  if (!value.includes(".") && !SPECIAL_USE_SINGLE_LABELS.has(value)) {
    // Site hosts live one level below the main domain and the session
    // cookie is scoped to it, so a bare public suffix ("com") as the main
    // domain would be rejected by browsers as a public-suffix cookie
    // domain and silently break session sharing. Single labels that are
    // special-use names rather than delegated public suffixes, such as
    // "localhost" for the local mirror stack, stay valid.
    throw new Error(
      `${name} must be a domain with at least two labels (or a special-use single label such as "localhost"), not a bare public suffix: ${JSON.stringify(value)}`
    )
  }
  return value
}

const configuredHttpsPort = (value: string | undefined): number => {
  if (value === undefined || value === "") return 443
  const port = Number(value)
  if (!/^[0-9]+$/u.test(value) || !Number.isInteger(port) || port < 1 || port > 65535) {
    throw new Error(`WIKIJUMP_HTTPS_PORT must be a TCP port: ${JSON.stringify(value)}`)
  }
  return port
}

export const LOCAL_MIRROR_FILE_ASSET_SITES = [
  "scp-wiki",
  "scp-jp",
  "scpko",
  "scp-wiki-cn",
  "etinjat",
  "evernight-aquarium",
  "scp-int",
  "scp-cs",
  "scp-wiki-de",
  "lafundacionscp",
  "fondationscp",
  "scp-id",
  "fondazionescp",
  "scp-pl",
  "scp-pt-br",
  "scp-th",
  "scp-ukrainian",
  "scp-vn",
  "scp-zh-tr"
]

export const platformDomains = ({
  deploymentEnvironment = parseDeploymentEnvironment(),
  env = process.env
}: {
  deploymentEnvironment?: "local" | "dev" | "prod"
  env?: Record<string, string | undefined>
} = {}): { main: string; files: string; httpsPort: number } => {
  const defaults = DEFAULT_PLATFORM_DOMAINS[deploymentEnvironment]
  return {
    main: configuredHostname(
      env.WIKIJUMP_MAIN_DOMAIN,
      "WIKIJUMP_MAIN_DOMAIN",
      defaults.main
    ),
    files: configuredHostname(
      env.WIKIJUMP_FILES_DOMAIN,
      "WIKIJUMP_FILES_DOMAIN",
      defaults.files
    ),
    httpsPort: configuredHttpsPort(env.WIKIJUMP_HTTPS_PORT)
  }
}

export const platformHttpsOrigin = (
  host: string,
  { httpsPort }: { httpsPort: number }
): string => (httpsPort === 443 ? `https://${host}` : `https://${host}:${httpsPort}`)
