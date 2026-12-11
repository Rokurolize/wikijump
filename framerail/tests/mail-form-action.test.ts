import assert from "node:assert/strict"
import test from "node:test"

import { handleMailFormAction } from "../src/lib/server/ajax-module-connector/mail-form.ts"

function makeFields(entries: Record<string, string>) {
  return new Map<string, string>(Object.entries(entries))
}

test("handleMailFormAction returns null for unrelated actions or events", async () => {
  const wrongAction = await handleMailFormAction({
    fields: makeFields({ action: "wiki/OtherAction", event: "sendForm" }),
    moduleName: "Empty",
    siteId: 1
  })
  assert.equal(wrongAction, null)

  const wrongEvent = await handleMailFormAction({
    fields: makeFields({ action: "wiki/MailFormAction", event: "otherEvent" }),
    moduleName: "Empty",
    siteId: 1
  })
  assert.equal(wrongEvent, null)
})

test("handleMailFormAction rejects malformed payloads, extra fields, and missing handler with not_ok", async () => {
  const base = {
    action: "wiki/MailFormAction",
    event: "sendForm",
    moduleName: "Empty",
    formdef: "def-1",
    formdata: JSON.stringify({ email: "a@example.test" }),
    callbackIndex: "7"
  }

  const cases: {
    fields: Record<string, string>
    moduleName: string | undefined
    withHandler?: boolean
  }[] = [
    { fields: base, moduleName: "Other", withHandler: true },
    { fields: { ...base, formdef: "" }, moduleName: "Empty", withHandler: true },
    { fields: { ...base, unexpected: "1" }, moduleName: "Empty", withHandler: true },
    {
      fields: { ...base, formdata: "{bad json" },
      moduleName: "Empty",
      withHandler: true
    },
    { fields: { ...base, formdata: "[]" }, moduleName: "Empty", withHandler: true },
    {
      fields: { ...base, formdata: JSON.stringify({ count: 3 }) },
      moduleName: "Empty",
      withHandler: true
    },
    { fields: base, moduleName: "Empty", withHandler: false }
  ]

  for (const item of cases) {
    const res = await handleMailFormAction({
      fields: makeFields(item.fields),
      moduleName: item.moduleName,
      siteId: 4,
      submitMailForm: item.withHandler ? async () => ({ status: "ok" }) : undefined
    })
    assert.ok(res)
    const body = (await res.json()) as Record<string, unknown>
    assert.equal(body.status, "not_ok")
    assert.equal(body.callbackIndex, "7")
    assert.equal(typeof body.CURRENT_TIMESTAMP, "number")
  }
})

test("handleMailFormAction maps ok, form_errors, unknown status, and thrown errors faithfully", async () => {
  const fields = makeFields({
    action: "wiki/MailFormAction",
    event: "sendForm",
    moduleName: "Empty",
    formdef: "contact-form",
    formdata: JSON.stringify({ name: "Ada" })
  })

  const okRes = await handleMailFormAction({
    fields,
    moduleName: "Empty",
    siteId: 9,
    submitMailForm: async (input) => {
      assert.equal(input.siteId, 9)
      assert.equal(input.formdef, "contact-form")
      assert.deepEqual(input.values, { name: "Ada" })
      return { status: "ok", success_msg: "Sent", success_page: "/thanks" }
    }
  })
  const okBody = (await okRes!.json()) as Record<string, unknown>
  assert.equal(okBody.status, "ok")
  assert.equal(okBody.successMsg, "Sent")
  assert.equal(okBody.successPage, "/thanks")
  assert.equal(okBody.callbackIndex, null)

  const errRes = await handleMailFormAction({
    fields,
    moduleName: "Empty",
    siteId: 9,
    submitMailForm: async () => ({
      status: "form_errors",
      errors: [{ field: "email", message: "Required" }]
    })
  })
  const errBody = (await errRes!.json()) as Record<string, unknown>
  assert.equal(errBody.status, "form_errors")
  assert.deepEqual(errBody.errors, { email: "Required" })

  const unknownRes = await handleMailFormAction({
    fields,
    moduleName: "Empty",
    siteId: 9,
    submitMailForm: async () => ({ status: "unexpected" })
  })
  const unknownBody = (await unknownRes!.json()) as Record<string, unknown>
  assert.equal(unknownBody.status, "not_ok")

  const thrownRes = await handleMailFormAction({
    fields,
    moduleName: "Empty",
    siteId: 9,
    submitMailForm: async () => {
      throw new Error("boom")
    }
  })
  const thrownBody = (await thrownRes!.json()) as Record<string, unknown>
  assert.equal(thrownBody.status, "not_ok")
})
