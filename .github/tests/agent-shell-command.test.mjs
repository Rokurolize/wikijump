import assert from "node:assert/strict"
import test from "node:test"
import {evaluateShellCommand} from "../../scripts/check-agent-shell-command.mjs"

const home = "/home/roku"
const repoRoot = "/home/roku/src/Rokurolize/wikijump"
const verdict = (command) => evaluateShellCommand(command, {home, repoRoot})

test("home-rooted broad searches are blocked", () => {
  for (const command of [
    "find ~ -name target",
    "find /home/roku -name target",
    "rg -l secret ~",
    "rg secret $HOME",
    "grep -R secret ${HOME}",
    "cd /tmp && find /home/roku -type f",
    "find -L ~ -name target",
    "timeout 30 find ~ -name target",
    "env FOO=bar rg secret ~",
    "timeout -k 5 30 grep -R secret /home/roku"
  ]) {
    const result = verdict(command)
    assert.equal(result.allowed, false, command)
    assert.match(result.findings.join(" "), /home directory/u)
  }
})

test("scoped repository searches are allowed", () => {
  for (const command of [
    "rg secret ~/src/Rokurolize/wikijump",
    "find /home/roku/src/Rokurolize/wikijump -name target",
    "grep -R secret /home/roku/src/Rokurolize/wikijump/src",
    "rg secret"
  ]) assert.equal(verdict(command).allowed, true, command)
})

test("Windows Git invocation is blocked", () => {
  assert.equal(verdict("git.exe status").allowed, false)
  assert.equal(verdict("/mnt/c/Program Files/Git/cmd/git.exe status").allowed, false)
  assert.equal(verdict("timeout 30 git.exe status").allowed, false)
  assert.equal(verdict("env FOO=bar git.exe status").allowed, false)
  assert.equal(verdict("git status").allowed, true)
})

test("literal secrets in command lines are blocked", () => {
  for (const command of [
    "DEEPWELL_RPC_TOKEN=abc123 node x.mjs",
    "SESSION=abc123 node x.mjs",
    "node x.mjs --password secret",
    "node x.mjs --token=abc123",
    "psql postgres://user:secret@localhost/db"
  ]) assert.equal(verdict(command).allowed, false, command)
})

test("indirect secret references and ordinary options are allowed", () => {
  for (const command of [
    "node x.mjs --password=$PASSWORD",
    "node x.mjs --token",
    "psql postgres://localhost/db"
  ]) assert.equal(verdict(command).allowed, true, command)
})

test("Cargo targets stay inside the checkout and broad target deletion is blocked", () => {
  assert.equal(verdict("CARGO_TARGET_DIR=/tmp/cargo cargo test").allowed, false)
  assert.equal(verdict("CARGO_TARGET_DIR=target/preflight/wws cargo test").allowed, true)
  assert.equal(verdict("timeout 30 rm -rf target").allowed, false)
  assert.equal(verdict("rm -rf target").allowed, false)
  assert.equal(verdict("rm -rf ./target/preflight").allowed, false)
  assert.equal(verdict("rm target -rf").allowed, false)
  assert.equal(verdict("rm -rf /tmp/task-owned-output").allowed, true)
})

test("cross-repo gh pr commands allow Rokurolize/ftml only and still block unscoped or non-allowlisted repos", () => {
  for (const command of [
    "gh pr create --repo Rokurolize/ftml --title x --body y",
    "gh pr create --repo=Rokurolize/ftml --title x --body y",
    "gh -R Rokurolize/ftml pr edit 42 --title x",
    "gh pr merge 42 --repo Rokurolize/ftml --squash",
    "gh pr comment 42 --repo Rokurolize/ftml --body ok",
    "gh pr close 42 --repo Rokurolize/ftml",
    "gh pr view 42 --repo Rokurolize/ftml"
  ]) assert.equal(verdict(command).allowed, true, command)

  for (const command of [
    "gh pr create --title x --body y",
    "gh pr merge 42",
    "gh pr create --repo scpwiki/ftml --title x --body y",
    "gh pr merge 42 --repo scpwiki/ftml",
    "gh pr create --repo scpwiki/wikijump --title x --body y",
    "gh pr create --repo other/ftml --title x --body y",
    "gh pr create --repo Rokurolize/other --title x --body y",
    "gh issue create --repo Rokurolize/ftml --title x --body y",
    "gh issue edit 42 --repo Rokurolize/ftml --add-label x",
    "gh pr view 1 --repo Rokurolize/ftml; gh pr view 2 --repo Rokurolize/ftml"
  ]) assert.equal(verdict(command).allowed, false, command)
})
