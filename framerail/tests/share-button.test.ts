import assert from "node:assert/strict"
import { readFile } from "node:fs/promises"
import test from "node:test"

import { compile } from "svelte/compiler"

import { shareLink } from "../src/lib/share.ts"

const locales = ["en", "ja", "ko", "pl", "vi", "zh_Hans"]
const fluentRoot = new URL("../../locales/fluent/base/", import.meta.url)

test("shareLink uses navigator.share when available and passes normalized fields", async () => {
  const calls: ShareData[] = []
  const outcome = await shareLink(
    {
      title: "  SCP-173  ",
      text: "   ",
      url: "https://scp-wiki.wikijump.localhost/scp-173"
    },
    {
      canShare: () => true,
      share: async (data) => {
        calls.push(data)
      }
    }
  )

  assert.equal(outcome, "shared")
  assert.deepEqual(calls, [
    {
      title: "SCP-173",
      url: "https://scp-wiki.wikijump.localhost/scp-173"
    }
  ])
})

test("shareLink returns cancelled on AbortError without writing to clipboard", async () => {
  let copied = false
  const abortError = Object.assign(new Error("Share cancelled"), {
    name: "AbortError"
  })

  const outcome = await shareLink(
    {
      title: "SCP-173",
      url: "https://scp-wiki.wikijump.localhost/scp-173"
    },
    {
      share: async () => {
        throw abortError
      },
      clipboard: {
        writeText: async () => {
          copied = true
        }
      }
    }
  )

  assert.equal(outcome, "cancelled")
  assert.equal(copied, false)
})

test("shareLink falls back to clipboard when navigator.share fails with a non-abort error", async () => {
  let copiedUrl = ""
  const outcome = await shareLink(
    {
      title: "SCP-173",
      url: "https://scp-wiki.wikijump.localhost/scp-173"
    },
    {
      share: async () => {
        throw new Error("NotAllowedError")
      },
      clipboard: {
        writeText: async (text) => {
          copiedUrl = text
        }
      }
    }
  )

  assert.equal(outcome, "copied")
  assert.equal(copiedUrl, "https://scp-wiki.wikijump.localhost/scp-173")
})

test("shareLink falls back to clipboard when navigator.canShare returns false", async () => {
  let shared = false
  let copiedUrl = ""
  const outcome = await shareLink(
    {
      url: "https://scp-wiki.wikijump.localhost/forum/t-123/example"
    },
    {
      canShare: () => false,
      share: async () => {
        shared = true
      },
      clipboard: {
        writeText: async (text) => {
          copiedUrl = text
        }
      }
    }
  )

  assert.equal(shared, false)
  assert.equal(outcome, "copied")
  assert.equal(copiedUrl, "https://scp-wiki.wikijump.localhost/forum/t-123/example")
})

test("shareLink falls back to clipboard when navigator.share is unavailable", async () => {
  let copiedUrl = ""
  const outcome = await shareLink(
    {
      url: "https://scp-wiki.wikijump.localhost/scp-173"
    },
    {
      clipboard: {
        writeText: async (text) => {
          copiedUrl = text
        }
      }
    }
  )

  assert.equal(outcome, "copied")
  assert.equal(copiedUrl, "https://scp-wiki.wikijump.localhost/scp-173")
})

test("shareLink returns failed when neither share nor clipboard succeeds", async () => {
  assert.equal(
    await shareLink({ url: "https://scp-wiki.wikijump.localhost/scp-173" }, {}),
    "failed"
  )

  assert.equal(
    await shareLink(
      { url: "https://scp-wiki.wikijump.localhost/scp-173" },
      {
        clipboard: {
          writeText: async () => {
            throw new Error("clipboard denied")
          }
        }
      }
    ),
    "failed"
  )
})

test("ShareButton and CurrentPageActions server-compile cleanly", async () => {
  for (const relativePath of [
    "../src/lib/component/ShareButton.svelte",
    "../src/routes/(app)/[slug]/[...extra]/CurrentPageActions.svelte"
  ]) {
    const url = new URL(relativePath, import.meta.url)
    const source = await readFile(url, "utf8")
    assert.doesNotThrow(() =>
      compile(source, { filename: url.pathname, generate: "server" })
    )
  }
})

test("every base locale translates share button strings and Framerail types and requests them", async () => {
  for (const locale of locales) {
    const source = await readFile(new URL(`${locale}.ftl`, fluentRoot), "utf8")
    assert.match(source, /^share = .+$/mu, `${locale} defines share`)
    assert.match(source, /^\s+\.copied = .+$/mu, `${locale} defines share.copied`)
    assert.match(source, /^\s+\.failed = .+$/mu, `${locale} defines share.failed`)
  }

  const [types, presentation] = await Promise.all([
    readFile(new URL("../src/types/index.ts", import.meta.url), "utf8"),
    readFile(
      new URL("../src/lib/server/load/page/page-presentation.ts", import.meta.url),
      "utf8"
    )
  ])

  for (const key of ["share", "share.copied", "share.failed"]) {
    assert.ok(
      types.includes(`${key}: string`) || types.includes(`"${key}": string`),
      `types/index.ts types ${key}`
    )
    assert.ok(
      presentation.includes(`"${key}": {}`),
      `page-presentation.ts requests ${key}`
    )
  }
})
