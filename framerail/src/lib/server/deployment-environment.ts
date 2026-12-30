const DEPLOYMENT_ENVIRONMENTS = new Set(["local", "dev", "prod"])

export const parseDeploymentEnvironment = ({
  framerailEnv = process.env.FRAMERAIL_ENV,
  nodeEnv = process.env.NODE_ENV
}: { framerailEnv?: string | null; nodeEnv?: string | null } = {}):
  "local" | "dev" | "prod" => {
  if (framerailEnv === undefined || framerailEnv === null || framerailEnv === "") {
    return nodeEnv === "development" ? "local" : "prod"
  }
  if (!DEPLOYMENT_ENVIRONMENTS.has(framerailEnv)) {
    throw new Error(`Invalid FRAMERAIL_ENV: ${JSON.stringify(framerailEnv)}`)
  }
  return framerailEnv as "local" | "dev" | "prod"
}

// Whether cross-site POSTs are origin-checked, and the origins trusted
// when they are not. Disabling the check is a legitimate local and
// development setting, but in production the guard it controls is the
// only origin check for cookie-authenticated state-changing requests:
// refuse the setting outright there, so a deployment mistake cannot
// silently serve production traffic unguarded. The guard itself is
// crossSitePostResponse in the cross-site-post module.
export const parseCsrfCheckOrigin = ({
  csrfCheckOrigin = process.env.FRAMERAIL_CSRF_CHECK_ORIGIN,
  deploymentEnvironment = parseDeploymentEnvironment()
}: {
  csrfCheckOrigin?: string | null
  deploymentEnvironment?: "local" | "dev" | "prod"
} = {}): boolean => {
  if (
    csrfCheckOrigin === undefined ||
    csrfCheckOrigin === null ||
    csrfCheckOrigin === ""
  ) {
    return deploymentEnvironment !== "local"
  }
  if (csrfCheckOrigin === "true") return true
  if (csrfCheckOrigin === "false" && deploymentEnvironment === "prod") {
    throw new Error("FRAMERAIL_CSRF_CHECK_ORIGIN=false is not allowed in production")
  }
  if (csrfCheckOrigin === "false") return false
  throw new Error(
    `Invalid FRAMERAIL_CSRF_CHECK_ORIGIN: ${JSON.stringify(csrfCheckOrigin)}`
  )
}

export const csrfTrustedOrigins = (
  input?: Parameters<typeof parseCsrfCheckOrigin>[0]
): string[] => (parseCsrfCheckOrigin(input) ? [] : ["*"])
