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
