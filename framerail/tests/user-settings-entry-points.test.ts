import assert from "node:assert/strict"
import { fileURLToPath } from "node:url"
import { test } from "node:test"

import { createTestViteServer } from "./vite-test-server.ts"

const root = fileURLToPath(new URL("..", import.meta.url))

const catalogue = {
  "wiki-auth-verify-email": "Translated verify label",
  "reset-password": "Translated reset label",
  "account-settings.heading": "Translated heading",
  "account-settings.email-verified": "Translated verified state",
  "account-settings.email-not-verified": "Translated unverified state",
  "account-settings.password-reset-note": "Translated reset note",
  "account-settings.delete-account": "Translated delete label",
  "account-settings.delete-account-warning": "Translated delete warning"
}

test("settings load exposes localized entry-point copy and the signed-in user's verification state", async () => {
  const previousWorkingDirectory = process.cwd()
  let vite
  let client
  let originalRequest

  try {
    process.chdir(root)
    vite = await createTestViteServer()
    ;({ client } = await vite.ssrLoadModule("/src/lib/server/deepwell/index.ts"))
    const { loadUserSettings } = await vite.ssrLoadModule(
      "/src/lib/server/load/user-settings.ts"
    )
    originalRequest = client.request.bind(client)

    const translateCalls: {
      messages: Record<string, unknown>
      allow_missing: boolean
      strip_message_keys: string[]
    }[] = []
    client.request = async (
      method: string,
      params: {
        messages: Record<string, string | number | boolean | object>
        allow_missing: boolean
        strip_message_keys: string[]
      }
    ) => {
      if (method === "translate") {
        translateCalls.push(params)
        return Object.fromEntries(
          Object.keys(params.messages).map((key) => [
            key,
            catalogue[key as keyof typeof catalogue] ?? key
          ])
        )
      }
      throw new Error(`Unexpected Deepwell method ${method}`)
    }

    const load = (emailVerifiedAt: string | null) =>
      loadUserSettings(async () => ({
        locales: ["en"],
        user_session: {
          user: {
            user_id: 41,
            revision: 7,
            locales: ["en"],
            email_verified_at: emailVerifiedAt
          }
        }
      }))

    const verified = await load("2026-11-29T00:00:00Z")
    assert.equal(verified.emailVerified, true)
    assert.equal(verified.accountSettingsLabels.heading, "Translated heading")
    assert.equal(verified.accountSettingsLabels.verifyEmail, "Translated verify label")
    assert.equal(
      verified.accountSettingsLabels.emailVerified,
      "Translated verified state"
    )
    assert.equal(verified.accountSettingsLabels.resetPassword, "Translated reset label")
    assert.equal(verified.accountSettingsLabels.deleteAccount, "Translated delete label")
    assert.equal(
      verified.accountSettingsLabels.deleteAccountWarning,
      "Translated delete warning"
    )

    const unverified = await load(null)
    assert.equal(unverified.emailVerified, false)
    assert.equal(
      unverified.accountSettingsLabels.emailNotVerified,
      "Translated unverified state"
    )

    for (const call of translateCalls) {
      for (const key of Object.keys(catalogue)) {
        assert.ok(Object.hasOwn(call.messages, key), `translation requested ${key}`)
      }
      assert.equal(call.allow_missing, true)
      assert.deepEqual(call.strip_message_keys, [])
    }

    client.request = async () => ({})
    const fallback = await loadUserSettings(async () => ({
      locales: ["en"],
      user_session: {
        user: { user_id: 41, revision: 7, locales: ["en"], email_verified_at: null }
      }
    }))
    assert.equal(
      fallback.accountSettingsLabels.emailVerified,
      "Your email address is verified."
    )
    assert.equal(fallback.accountSettingsLabels.deleteAccount, "Delete account")
    assert.equal(
      fallback.accountSettingsLabels.deleteAccountWarning,
      "Deleting your account is permanent. Your wikis will stay hosted. We will email a confirmation link to your account address. Follow it, then confirm with your password."
    )
  } finally {
    if (client && originalRequest) client.request = originalRequest
    if (vite) await vite.close()
    process.chdir(previousWorkingDirectory)
  }
})
