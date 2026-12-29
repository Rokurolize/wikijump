import { readFileSync } from "node:fs"
import { readFile } from "node:fs/promises"

export const readDeploymentGitCommit = async ({
  path = "/etc/wikijump-git-commit",
  fallback = null
}: { path?: string; fallback?: string | null } = {}): Promise<string | null> => {
  try {
    const commit = (await readFile(path, "utf8")).trim()
    if (commit) return commit
  } catch {
    return fallback
  }
  return fallback
}

export const readDeploymentGitCommitSync = ({
  path = "/etc/wikijump-git-commit",
  fallback = null
}: { path?: string; fallback?: string | null } = {}): string | null => {
  try {
    const commit = readFileSync(path, "utf8").trim()
    if (commit) return commit
  } catch {
    return fallback
  }
  return fallback
}
