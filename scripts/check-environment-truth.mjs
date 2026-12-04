import {execFileSync} from "node:child_process"

export const NONSTANDARD_THEME_VARIABLES = [
  "WIKIJUMP_THEME_RPC_URL",
  "WIKIJUMP_THEME_ADMIN_EMAIL",
  "WIKIJUMP_THEME_ADMIN_PASSWORD"
]

export function filesDefiningVariables(variables = NONSTANDARD_THEME_VARIABLES, root = process.cwd(), grep = null) {
  const found = new Map(variables.map((variable) => [variable, []]))
  for (const variable of variables) {
    let output = ""
    try {
      output = grep ? grep(variable) : execFileSync("git", ["grep", "-l", "-F", variable, "--", ".", ":!AGENTS.md", ":!scripts/check-environment-truth.mjs", ":!.github/tests/environment-truth.test.mjs"], {cwd: root, encoding: "utf8"})
    } catch (error) {
      if (error.status !== 1) throw error
    }
    found.set(variable, output.split("\n").filter(Boolean))
  }
  return found
}

if (process.argv[1] === new URL(import.meta.url).pathname) {
  const found = filesDefiningVariables()
  const violations = [...found.entries()].filter(([, files]) => files.length > 0)
  if (violations.length > 0) {
    for (const [variable, files] of violations) console.error(`${variable} is defined by tracked code: ${files.join(", ")}`)
    process.exit(1)
  }
  console.log("environment truth: ok")
}
