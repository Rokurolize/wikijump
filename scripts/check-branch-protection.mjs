#!/usr/bin/env node
import {execFileSync} from "node:child_process"

const repository = process.env.WIKIJUMP_BRANCH_PROTECTION_REPOSITORY ?? "Rokurolize/wikijump"
const branch = process.env.WIKIJUMP_BRANCH_PROTECTION_BRANCH ?? "develop"
let protection
try {
  protection = JSON.parse(execFileSync("gh", ["api", `repos/${repository}/branches/${branch}/protection`], {encoding: "utf8", stdio: ["ignore", "pipe", "pipe"]}))
} catch (error) {
  console.error(`branch protection: unable to read ${repository}:${branch}: ${error.message}`)
  process.exit(1)
}
const expectations = [
  ["enforce_admins.enabled", protection.enforce_admins?.enabled, true, "administrator bypass is disabled"],
  ["required_linear_history.enabled", protection.required_linear_history?.enabled, false, "ordinary two-parent merge commits remain allowed"],
  ["allow_force_pushes.enabled", protection.allow_force_pushes?.enabled, false, "force pushes are disabled"],
  ["allow_deletions.enabled", protection.allow_deletions?.enabled, false, "branch deletion is disabled"],
]
const failures = expectations.filter(([, actual, expected]) => actual !== expected)
for (const [path, actual, expected, reason] of failures) console.error(`branch protection: ${path} is ${actual}, expected ${expected}: ${reason}`)
if (failures.length > 0) process.exit(1)
console.log(`branch protection: ${repository}:${branch} merge constraints ok`)
