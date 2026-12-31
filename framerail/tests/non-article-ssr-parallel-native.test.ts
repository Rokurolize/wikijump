import assert from "node:assert/strict"
import test from "node:test"
import { fileURLToPath } from "node:url"
import type { Cookies } from "@sveltejs/kit"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

const framerailRoot = fileURLToPath(new URL("..", import.meta.url))
process.chdir(framerailRoot)
registerNodeTestModuleHooks()

const { client } = await import("../src/lib/server/deepwell/index.ts")
const { clearTranslationCache } = await import("../src/lib/server/deepwell/translate.ts")
const { load: loadForumThread } =
  await import("../src/routes/(app)/forum/t-[thread=id]/[...name]/+page.server.ts")
const { loadInfo } = await import("../src/lib/server/load/info.ts")
const { loadUserSettings } = await import("../src/lib/server/load/user-settings.ts")
const { loadUser, sanitizeUserData } = await import("../src/lib/server/load/user.ts")
const {
  loadAccountMessages,
  loadComposeMessage,
  loadComposeMessageByUsername,
  loadMessageDraft,
  loadMessageList,
  loadMessageRecord,
  loadPrivateMessageBase
} = await import("../src/lib/server/load/messages.ts")

const createBarrier = (target: number) => {
  let arrived = 0
  let release!: () => void
  const promise = new Promise<void>((resolve) => {
    release = resolve
  })
  return {
    async arrive() {
      arrived += 1
      if (arrived >= target) {
        release()
        return
      }
      let timer: ReturnType<typeof setTimeout> | undefined
      try {
        await Promise.race([
          promise,
          new Promise<never>((_, reject) => {
            timer = setTimeout(
              () =>
                reject(
                  new Error(
                    `Expected ${target} concurrent RPCs, but only ${arrived} arrived`
                  )
                ),
              250
            )
          })
        ])
      } finally {
        if (timer) clearTimeout(timer)
      }
    },
    count: () => arrived
  }
}

const fullUser = {
  user_id: 41,
  user_type: "regular" as const,
  created_at: "2026-01-01T00:00:00Z",
  updated_at: "2026-06-01T00:00:00Z",
  revision: 7,
  deleted_at: null,
  name: "Fixture User",
  slug: "fixture-user",
  name_changes_left: 2,
  last_name_change_added_at: "2026-01-01T00:00:00Z",
  last_renamed_at: "2026-02-01T00:00:00Z",
  email: "fixture@example.invalid",
  email_verified_at: "2026-01-02T00:00:00Z",
  email_validation_info: { status: "verified", attempt: 1 },
  email_validation_at: "2026-01-02T00:00:00Z",
  locales: ["en", "ja"],
  color_scheme: "system" as const,
  font_preference: "default" as const,
  no_redirect: false,
  desktop_notifications_enabled: true,
  notify_forum_replies: true,
  message_email_forwarding: "disabled" as const,
  notification_display_mode: "subtle" as const,
  forum_signature: "Sig",
  avatar_s3_hash: [1, 2, 3, 4],
  real_name: "Fixture Real",
  pronouns: "they/them",
  birthday: "2000-01-01",
  location: "Tokyo",
  biography: "Bio",
  website: "https://example.invalid",
  user_page: "fixture-user"
}

const fullParent = {
  site: {
    site_id: 17,
    slug: "scp-wiki",
    name: "SCP Foundation",
    locale: "en"
  },
  site_settings: { theme: { name: "sigma-9" } },
  promoted_sites: [{ slug: "wanderers", name: "Wanderers", description: "Library" }],
  site_file_domain: "scp-wiki.wjfiles.test",
  license_name: "CC BY-SA 3.0",
  license_url: "https://creativecommons.org/licenses/by-sa/3.0/",
  license_kind: "cc-by-sa-3.0",
  license_html: null,
  locales: ["en"],
  user_session: { user: fullUser }
}

const makeParent =
  (overrides: Record<string, unknown> = {}) =>
  async () =>
    ({ ...structuredClone(fullParent), ...overrides }) as never

const siteRequest = (path: string) =>
  new Request(`https://wikijump.test${path}`, {
    headers: {
      "X-Wikijump-Site-Id": "17",
      "X-Wikijump-Site-Slug": "scp-wiki"
    }
  })

const locals = { requestContext: { siteId: 17, sessionToken: "tok" } } as App.Locals
const cookies = {
  get: (name: string) => (name === "wikijump_token" ? "tok" : undefined)
} as Cookies
const noCookies = { get: () => undefined } as unknown as Cookies

const sampleMessage = {
  record_id: "rec-1",
  sender: { user_id: 42, user_name: "Alice", user_slug: "alice" },
  recipients: [
    {
      user_id: 41,
      user_name: "Fixture User",
      user_slug: "fixture-user",
      recipient_type: "regular" as const
    }
  ],
  subject: "Hello",
  created_at: "2026-01-02T00:00:00Z",
  drafted_at: "2026-01-02T00:00:00Z",
  flag_read: false,
  flag_inbox: true,
  flag_outbox: false,
  flag_self: false,
  flag_trash: false,
  flag_star: false,
  tags: [],
  reply_to: null,
  forwarded_from: null
}

const DUPLICATED_LAYOUT_KEYS = [
  "site",
  "site_settings",
  "promoted_sites",
  "site_file_domain",
  "license_name",
  "license_url",
  "license_kind",
  "license_html"
]

const withMockClient = async (
  handler: typeof client.request,
  run: () => Promise<void>
) => {
  const original = client.request.bind(client)
  clearTranslationCache()
  client.request = handler
  try {
    await run()
  } finally {
    client.request = original
    clearTranslationCache()
  }
}

test("forum thread route runs translate and backlinks concurrently and isolates backlink errors", async () => {
  const barrier = createBarrier(2)
  await withMockClient(
    async (method, params) => {
      if (method === "wikidot_forum_module") {
        return {
          status: "ok",
          body: '<div>thread</div><script type="text/javascript">WIKIDOT.forumThreadId = 42;</script>',
          js_include: []
        }
      }
      if (method === "translate") {
        await barrier.arrive()
        return Object.fromEntries(
          Object.keys((params as { messages: Record<string, unknown> }).messages).map(
            (key) => [key, `t:${key}`]
          )
        )
      }
      if (method === "forum_thread_backlinks") {
        await barrier.arrive()
        return {
          forum_thread_id: 42,
          pages: [{ page_id: 1, slug: "scp-001", title: "SCP-001" }]
        }
      }
      throw new Error(`Unexpected RPC ${method}`)
    },
    async () => {
      const result = (await loadForumThread({
        params: { thread: "42", name: "example-thread" },
        request: siteRequest("/forum/t-42/example-thread"),
        cookies: noCookies,
        locals,
        parent: makeParent()
      } as never)) as Record<string, unknown>
      assert.equal(barrier.count(), 2)
      assert.deepEqual(result.backlinks, [
        { page_id: 1, slug: "scp-001", title: "SCP-001" }
      ])
      assert.deepEqual(result.internationalization, {
        "forum-post-permalink-copied": "t:forum-post-permalink-copied"
      })
    }
  )

  await withMockClient(
    async (method) => {
      if (method === "wikidot_forum_module") {
        return {
          status: "ok",
          body: '<div>thread</div><script type="text/javascript">WIKIDOT.forumThreadId = 42;</script>',
          js_include: []
        }
      }
      if (method === "translate") {
        return { "forum-post-permalink-copied": "Copied" }
      }
      if (method === "forum_thread_backlinks") {
        throw new Error("backlinks unavailable")
      }
      throw new Error(`Unexpected RPC ${method}`)
    },
    async () => {
      const result = (await loadForumThread({
        params: { thread: "42", name: "example-thread" },
        request: siteRequest("/forum/t-42/example-thread"),
        cookies: noCookies,
        locals,
        parent: makeParent()
      } as never)) as Record<string, unknown>
      assert.deepEqual(result.backlinks, [])
      assert.deepEqual(result.internationalization, {
        "forum-post-permalink-copied": "Copied"
      })
    }
  )

  let backlinkCalls = 0
  await withMockClient(
    async (method) => {
      if (method === "wikidot_forum_module") {
        return { status: "no_thread", body: "", js_include: [] }
      }
      if (method === "translate") return { "forum-post-permalink-copied": "Copied" }
      if (method === "forum_thread_backlinks") {
        backlinkCalls += 1
        return { forum_thread_id: 42, pages: [] }
      }
      throw new Error(`Unexpected RPC ${method}`)
    },
    async () => {
      const missing = (await loadForumThread({
        params: { thread: "42", name: "missing" },
        request: siteRequest("/forum/t-42/missing"),
        cookies: noCookies,
        locals,
        parent: makeParent()
      } as never)) as Record<string, unknown>
      assert.deepEqual(missing.backlinks, [])
      assert.equal(backlinkCalls, 0)
    }
  )

  await withMockClient(
    async (method) => {
      if (method === "wikidot_forum_module") {
        return {
          status: "ok",
          body: '<div>thread</div><script type="text/javascript">WIKIDOT.forumThreadId = 42;</script>',
          js_include: []
        }
      }
      if (method === "translate") return { "forum-post-permalink-copied": "Copied" }
      if (method === "forum_thread_backlinks") {
        backlinkCalls += 1
        return { forum_thread_id: 42, pages: [] }
      }
      throw new Error(`Unexpected RPC ${method}`)
    },
    async () => {
      const noSite = (await loadForumThread({
        params: { thread: "42", name: "example-thread" },
        request: siteRequest("/forum/t-42/example-thread"),
        cookies: noCookies,
        locals,
        parent: makeParent({ site: undefined })
      } as never)) as Record<string, unknown>
      assert.deepEqual(noSite.backlinks, [])
      assert.equal(backlinkCalls, 0)
    }
  )
})

test("loadInfo runs backend info and translation RPCs concurrently", async () => {
  const prevServerInfo = (globalThis as { serverInfo?: unknown }).serverInfo
  ;(globalThis as { serverInfo?: unknown }).serverInfo = {
    frontendName: "framerail",
    frontendDescription: "Frontend",
    frontendRepository: "https://example.invalid/repo",
    frontendVersion: "1.0.0",
    frontendLicense: "AGPL-3.0",
    pnpmVersion: "12.28.0",
    frontendGitCommit: "abc123"
  }
  const barrier = createBarrier(2)
  try {
    await withMockClient(
      async (method) => {
        if (method === "info") {
          await barrier.arrive()
          return {
            package: {
              name: "deepwell",
              description: "Backend",
              license: "AGPL-3.0",
              repository: "https://example.invalid/repo",
              version: "1.0.0"
            },
            compile_info: {
              rustc_version: "1.95.0",
              cargo_version: "1.95.0",
              built_at: "2026-12-31T00:00:00Z",
              git_commit: "def456",
              ftml_commit: "789abc"
            },
            internal_secret: "drop-me"
          }
        }
        if (method === "translate") {
          await barrier.arrive()
          return { "about-info": "About" }
        }
        throw new Error(`Unexpected RPC ${method}`)
      },
      async () => {
        const result = await loadInfo(makeParent())
        assert.equal(barrier.count(), 2)
        assert.equal(result.backend.package.name, "deepwell")
        assert.equal("internal_secret" in result.backend, false)
        assert.equal(result.frontend.git_commit, "abc123")
        assert.equal(result.internationalization["about-info"], "About")
      }
    )
  } finally {
    if (prevServerInfo === undefined) {
      delete (globalThis as { serverInfo?: unknown }).serverInfo
    } else {
      ;(globalThis as { serverInfo?: unknown }).serverInfo = prevServerInfo
    }
  }
})

test("loadUserSettings parallelizes translate and content warning fetches and drops parent payload duplication", async () => {
  const barrier = createBarrier(2)
  await withMockClient(
    async (method) => {
      if (method === "translate") {
        await barrier.arrive()
        return { settings: "Settings" }
      }
      if (method === "user_content_warning_tags_get") {
        await barrier.arrive()
        return [{ tag: "spiders", mode: "warn" }]
      }
      throw new Error(`Unexpected RPC ${method}`)
    },
    async () => {
      const result = (await loadUserSettings(makeParent(), locals)) as Record<
        string,
        unknown
      >
      assert.equal(barrier.count(), 2)
      assert.deepEqual(result.contentWarningPreferences, [
        { tag: "spiders", mode: "warn" }
      ])
      assert.equal(result.emailVerified, true)
      for (const key of [...DUPLICATED_LAYOUT_KEYS, "user_session", "locales"]) {
        assert.equal(Object.hasOwn(result, key), false, key)
      }
    }
  )

  await withMockClient(
    async (method) => {
      if (method === "translate") return { settings: "Settings" }
      throw new Error(`Unexpected RPC ${method}`)
    },
    async () => {
      const withoutLocals = await loadUserSettings(
        makeParent({
          user_session: { user: { user_id: 41, revision: 1 } }
        })
      )
      assert.deepEqual(withoutLocals.contentWarningPreferences, [])
      assert.equal(withoutLocals.emailVerified, false)
    }
  )
})

test("loadUser skips dead avatar blob_get RPCs, omits duplicated layout keys, and trims unused self user fields", async () => {
  const sanitized = sanitizeUserData(fullUser as never, false)
  for (const dropped of [
    "name_changes_left",
    "last_name_change_added_at",
    "last_renamed_at",
    "email_validation_info",
    "email_validation_at",
    "message_email_forwarding"
  ]) {
    assert.equal(Object.hasOwn(sanitized, dropped), false, dropped)
  }
  assert.equal(sanitized.email, "fixture@example.invalid")
  assert.equal(sanitized.forum_signature, "Sig")
  assert.deepEqual(sanitized.locales, ["en", "ja"])
  assert.equal(sanitized.notification_display_mode, "subtle")

  const methods: string[] = []
  await withMockClient(
    async (method) => {
      methods.push(method)
      if (method === "user_view") {
        return {
          type: "user_found",
          data: { user: fullUser, sites: [], site_bans: [] }
        }
      }
      if (method === "vote_list_user") return { votes: [], total: 0 }
      if (method === "translate") return { "user-profile-info": "Profile" }
      if (method === "blob_get") throw new Error("blob_get must not be called")
      throw new Error(`Unexpected RPC ${method}`)
    },
    async () => {
      const self = (await loadUser(
        siteRequest("/-/user"),
        cookies,
        makeParent()
      )) as Record<string, unknown>
      assert.equal(methods.includes("blob_get"), false)
      assert.ok(methods.includes("vote_list_user"))
      assert.ok(self.userEditForm)
      assert.equal(Object.hasOwn(self.user as object, "avatar"), false)
      for (const key of [...DUPLICATED_LAYOUT_KEYS, "user_session", "locales"]) {
        assert.equal(Object.hasOwn(self, key), false, key)
      }
    }
  )

  methods.length = 0
  await withMockClient(
    async (method) => {
      methods.push(method)
      if (method === "user_view") {
        return {
          type: "user_found",
          data: { user: fullUser, sites: [], site_bans: [] }
        }
      }
      if (method === "vote_list_user") return { votes: [], total: 0 }
      if (method === "translate") return { "user-profile-info": "Profile" }
      throw new Error(`Unexpected RPC ${method}`)
    },
    async () => {
      const selfBySlug = await loadUser(
        siteRequest("/-/user/fixture-user"),
        cookies,
        makeParent(),
        "fixture-user"
      )
      assert.equal(methods.includes("blob_get"), false)
      assert.ok(selfBySlug.voteHistory)
      assert.equal(Object.hasOwn(selfBySlug, "userEditForm"), false)
    }
  )

  methods.length = 0
  await withMockClient(
    async (method) => {
      methods.push(method)
      if (method === "user_view") {
        return {
          type: "user_found",
          data: { user: fullUser, sites: [], site_bans: [] }
        }
      }
      if (method === "translate") return { "user-profile-info": "Profile" }
      throw new Error(`Unexpected RPC ${method}`)
    },
    async () => {
      const ownNoCookie = await loadUser(siteRequest("/-/user"), noCookies, makeParent())
      assert.equal(methods.includes("blob_get"), false)
      assert.equal(methods.includes("vote_list_user"), false)
      assert.ok(ownNoCookie.userEditForm)
    }
  )
})

test("message loaders parallelize independent RPCs and drop duplicated parent layout fields", async () => {
  await withMockClient(
    async () => {
      throw new Error("should not call RPC when unauthenticated")
    },
    async () => {
      await assert.rejects(
        loadPrivateMessageBase(makeParent({ user_session: null }), locals),
        (err: { status?: number; location?: string }) =>
          err.status === 303 && err.location === "/-/login"
      )
    }
  )

  await withMockClient(
    async (method) => {
      if (method === "translate") return { inbox: "Inbox" }
      throw new Error(`Unexpected RPC ${method}`)
    },
    async () => {
      const base = await loadPrivateMessageBase(makeParent(), locals)
      assert.equal(base.internationalization.inbox, "Inbox")
      assert.equal(base.parentData.site.slug, "scp-wiki")

      const account = (await loadAccountMessages(makeParent())) as Record<string, unknown>
      assert.equal(typeof account.composeKey, "string")
      assert.ok(account.user_session)
      for (const key of [...DUPLICATED_LAYOUT_KEYS, "locales"]) {
        assert.equal(Object.hasOwn(account, key), false, key)
      }
    }
  )

  const inboxBarrier = createBarrier(3)
  await withMockClient(
    async (method) => {
      if (method === "translate") {
        await inboxBarrier.arrive()
        return { inbox: "Inbox" }
      }
      if (method === "message_inbox_list") {
        await inboxBarrier.arrive()
        return { messages: [sampleMessage], total: 1, offset: 0, limit: 50 }
      }
      if (method === "site_block_list") {
        await inboxBarrier.arrive()
        return { blocks: [] }
      }
      throw new Error(`Unexpected RPC ${method}`)
    },
    async () => {
      const inbox = (await loadMessageList(
        makeParent(),
        locals,
        "inbox",
        new URL("https://wikijump.test/-/messages")
      )) as Record<string, unknown>
      assert.equal(inboxBarrier.count(), 3)
      for (const key of [...DUPLICATED_LAYOUT_KEYS, "user_session", "locales"]) {
        assert.equal(Object.hasOwn(inbox, key), false, key)
      }
    }
  )

  for (const [folder, rpc] of [
    ["sent", "message_sent_list"],
    ["drafts", "message_draft_list"]
  ] as const) {
    const barrier = createBarrier(2)
    await withMockClient(
      async (method) => {
        if (method === "translate") {
          await barrier.arrive()
          return { [folder]: folder }
        }
        if (method === rpc) {
          await barrier.arrive()
          return folder === "drafts"
            ? { drafts: [], total: 0, offset: 0, limit: 50 }
            : { messages: [], total: 0, offset: 0, limit: 50 }
        }
        throw new Error(`Unexpected RPC ${method}`)
      },
      async () => {
        const result = (await loadMessageList(
          makeParent(),
          locals,
          folder,
          new URL(`https://wikijump.test/-/messages/${folder}`)
        )) as Record<string, unknown>
        assert.equal(barrier.count(), 2)
        assert.deepEqual(result.siteBlocks, { blocks: [] })
        for (const key of [...DUPLICATED_LAYOUT_KEYS, "user_session", "locales"]) {
          assert.equal(Object.hasOwn(result, key), false, key)
        }
      }
    )
  }

  const recordBarrier = createBarrier(2)
  await withMockClient(
    async (method) => {
      if (method === "translate") {
        await recordBarrier.arrive()
        return { messages: "Messages" }
      }
      if (method === "message_get") {
        await recordBarrier.arrive()
        return { ...sampleMessage, body_html: "<p>hi</p>" }
      }
      throw new Error(`Unexpected RPC ${method}`)
    },
    async () => {
      const record = (await loadMessageRecord(makeParent(), locals, "rec-1")) as Record<
        string,
        unknown
      >
      assert.equal(recordBarrier.count(), 2)
      assert.equal(record.deleted, false)
      assert.ok(record.message)
      for (const key of [...DUPLICATED_LAYOUT_KEYS, "user_session", "locales"]) {
        assert.equal(Object.hasOwn(record, key), false, key)
      }
    }
  )

  await withMockClient(
    async (method) => {
      if (method === "translate") return { messages: "Messages" }
      if (method === "message_get") {
        throw Object.assign(new Error("deleted"), { code: 2029 })
      }
      throw new Error(`Unexpected RPC ${method}`)
    },
    async () => {
      const deletedRecord = await loadMessageRecord(makeParent(), locals, "rec-del")
      assert.equal(deletedRecord.message, null)
      assert.equal(deletedRecord.deleted, false)
    }
  )

  const composeBarrier = createBarrier(2)
  await withMockClient(
    async (method) => {
      if (method === "translate") {
        await composeBarrier.arrive()
        return { messages: "Messages" }
      }
      if (method === "message_get") {
        await composeBarrier.arrive()
        return { ...sampleMessage, body_html: "<p>hi</p>" }
      }
      throw new Error(`Unexpected RPC ${method}`)
    },
    async () => {
      const reply = (await loadComposeMessage(
        makeParent(),
        locals,
        new URL("https://wikijump.test/-/messages/compose?replyTo=rec-1")
      )) as Record<string, unknown>
      assert.equal(composeBarrier.count(), 2)
      assert.deepEqual(
        {
          recipient: (reply.compose as { recipient: string }).recipient,
          subject: (reply.compose as { subject: string }).subject
        },
        { recipient: "alice", subject: "Re: Hello" }
      )
      for (const key of [...DUPLICATED_LAYOUT_KEYS, "user_session", "locales"]) {
        assert.equal(Object.hasOwn(reply, key), false, key)
      }
    }
  )

  await withMockClient(
    async (method) => {
      if (method === "translate") return { messages: "Messages" }
      if (method === "message_get") {
        return {
          ...sampleMessage,
          sender: { user_id: 41, user_name: "Fixture User", user_slug: "fixture-user" },
          recipients: [
            {
              user_id: 42,
              user_name: "Alice",
              user_slug: "alice",
              recipient_type: "regular" as const
            }
          ],
          subject: "Re: Existing"
        }
      }
      throw new Error(`Unexpected RPC ${method}`)
    },
    async () => {
      const selfReply = await loadComposeMessage(
        makeParent(),
        locals,
        new URL("https://wikijump.test/-/messages/compose?replyTo=rec-1")
      )
      assert.equal(selfReply.compose?.recipient, "alice")
      assert.equal(selfReply.compose?.subject, "Re: Existing")
    }
  )

  await withMockClient(
    async (method) => {
      if (method === "translate") return { messages: "Messages" }
      if (method === "message_get") {
        return {
          ...sampleMessage,
          sender: { user_id: 41, user_name: "Fixture User", user_slug: "fixture-user" },
          recipients: [],
          subject: "Re: Existing"
        }
      }
      throw new Error(`Unexpected RPC ${method}`)
    },
    async () => {
      const fallbackReply = await loadComposeMessage(
        makeParent(),
        locals,
        new URL(
          "https://wikijump.test/-/messages/compose?replyTo=rec-1&to=bob&subject=Custom"
        )
      )
      assert.equal(fallbackReply.compose?.recipient, "bob")
      assert.equal(fallbackReply.compose?.subject, "Custom")
    }
  )

  await withMockClient(
    async (method) => {
      if (method === "translate") return { messages: "Messages" }
      if (method === "message_get") throw new Error("missing")
      throw new Error(`Unexpected RPC ${method}`)
    },
    async () => {
      const missingReply = await loadComposeMessage(
        makeParent(),
        locals,
        new URL("https://wikijump.test/-/messages/compose?replyTo=missing")
      )
      assert.equal(missingReply.compose, null)
      assert.equal(missingReply.missingReplyTo, "missing")
    }
  )

  await withMockClient(
    async (method) => {
      if (method === "translate") return { messages: "Messages" }
      throw new Error(`Unexpected RPC ${method}`)
    },
    async () => {
      const plain = (await loadComposeMessage(
        makeParent(),
        locals,
        new URL("https://wikijump.test/-/messages/compose?to=alice")
      )) as Record<string, unknown>
      assert.equal((plain.compose as { recipient: string }).recipient, "alice")
      assert.equal(plain.missingReplyTo, null)
    }
  )

  const draftBarrier = createBarrier(2)
  await withMockClient(
    async (method) => {
      if (method === "translate") {
        await draftBarrier.arrive()
        return { messages: "Messages" }
      }
      if (method === "message_draft_get") {
        await draftBarrier.arrive()
        return {
          message_draft_id: "d1",
          created_at: "2026-01-01T00:00:00Z",
          updated_at: null,
          recipients: [],
          subject: "Draft",
          wikitext: "Body",
          reply_to: null,
          forwarded_from: null
        }
      }
      throw new Error(`Unexpected RPC ${method}`)
    },
    async () => {
      const draft = (await loadMessageDraft(makeParent(), locals, "d1")) as Record<
        string,
        unknown
      >
      assert.equal(draftBarrier.count(), 2)
      assert.ok(draft.draft)
      for (const key of [...DUPLICATED_LAYOUT_KEYS, "user_session", "locales"]) {
        assert.equal(Object.hasOwn(draft, key), false, key)
      }
    }
  )

  await withMockClient(
    async (method) => {
      if (method === "translate") return { messages: "Messages" }
      if (method === "message_draft_get") throw new Error("missing draft")
      throw new Error(`Unexpected RPC ${method}`)
    },
    async () => {
      const missingDraft = await loadMessageDraft(makeParent(), locals, "missing")
      assert.equal(missingDraft.draft, null)
    }
  )

  const toBarrier = createBarrier(2)
  await withMockClient(
    async (method) => {
      if (method === "translate") {
        await toBarrier.arrive()
        return { messages: "Messages" }
      }
      if (method === "user_get") {
        await toBarrier.arrive()
        return {
          user_id: 42,
          user_type: "regular",
          name: "Alice",
          slug: "alice",
          deleted_at: null,
          is_deleted: false
        }
      }
      throw new Error(`Unexpected RPC ${method}`)
    },
    async () => {
      const found = (await loadComposeMessageByUsername(
        makeParent(),
        locals,
        "alice"
      )) as Record<string, unknown>
      assert.equal(toBarrier.count(), 2)
      assert.equal((found.compose as { recipient: string }).recipient, "alice")
      assert.equal(found.missingRecipient, null)
      for (const key of [...DUPLICATED_LAYOUT_KEYS, "user_session", "locales"]) {
        assert.equal(Object.hasOwn(found, key), false, key)
      }
    }
  )

  await withMockClient(
    async (method) => {
      if (method === "translate") return { messages: "Messages" }
      if (method === "user_get") return null
      throw new Error(`Unexpected RPC ${method}`)
    },
    async () => {
      const missing = (await loadComposeMessageByUsername(
        makeParent(),
        locals,
        "ghost"
      )) as Record<string, unknown>
      assert.equal(missing.compose, null)
      assert.equal(missing.missingRecipient, "ghost")
    }
  )
})
