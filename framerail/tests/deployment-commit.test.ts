import assert from "node:assert/strict"
import { mkdtemp, rm, writeFile } from "node:fs/promises"
import { tmpdir } from "node:os"
import path from "node:path"
import test from "node:test"

import {
  readDeploymentGitCommit,
  readDeploymentGitCommitSync
} from "../src/lib/server/deployment-commit.ts"

test("reads a trimmed deployment git commit", async (t) => {
  const directory = await mkdtemp(path.join(tmpdir(), "framerail-deployment-commit-"))
  t.after(() => rm(directory, { recursive: true, force: true }))
  const file = path.join(directory, "commit")
  await writeFile(file, "0123456789abcdef\n")

  assert.equal(
    await readDeploymentGitCommit({ path: file, fallback: "fallback" }),
    "0123456789abcdef"
  )
})

test("falls back when the deployment commit is missing or empty", async (t) => {
  const directory = await mkdtemp(path.join(tmpdir(), "framerail-deployment-commit-"))
  t.after(() => rm(directory, { recursive: true, force: true }))
  const file = path.join(directory, "commit")
  await writeFile(file, "\n")

  assert.equal(
    await readDeploymentGitCommit({ path: file, fallback: "fallback" }),
    "fallback"
  )
  assert.equal(
    await readDeploymentGitCommit({
      path: path.join(directory, "missing"),
      fallback: "fallback"
    }),
    "fallback"
  )
})

test("reads a trimmed deployment git commit synchronously", async (t) => {
  const directory = await mkdtemp(path.join(tmpdir(), "framerail-deployment-commit-"))
  t.after(() => rm(directory, { recursive: true, force: true }))
  const file = path.join(directory, "commit")
  await writeFile(file, "0123456789abcdef\n")

  assert.equal(
    readDeploymentGitCommitSync({ path: file, fallback: "fallback" }),
    "0123456789abcdef"
  )
})

test("synchronous reader falls back when the deployment commit is missing or empty", async (t) => {
  const directory = await mkdtemp(path.join(tmpdir(), "framerail-deployment-commit-"))
  t.after(() => rm(directory, { recursive: true, force: true }))
  const file = path.join(directory, "commit")
  await writeFile(file, "\n")

  assert.equal(
    readDeploymentGitCommitSync({ path: file, fallback: "fallback" }),
    "fallback"
  )
  assert.equal(
    readDeploymentGitCommitSync({
      path: path.join(directory, "missing"),
      fallback: "fallback"
    }),
    "fallback"
  )
})
