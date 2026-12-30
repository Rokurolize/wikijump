import { strict as assert } from "node:assert"
import { after, before, test } from "node:test"

import { installWikidotNewPageHelper } from "../src/lib/wikidot/wikidot-new-page-helper.ts"
import type { WikidotNewPageRoot } from "../src/lib/wikidot/wikidot-new-page-helper.ts"
import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

const hooks = registerNodeTestModuleHooks()
after(() => hooks.deregister())

class FakeElement {}

class FakeSelect extends FakeElement {
  name = "template"
  value = ""
}

class FakeForm extends FakeElement {
  elements: FakeElement[] = []
  templateSelect: FakeSelect | null = null

  getAttribute(): string | null {
    return null
  }

  closest() {
    return null
  }

  querySelector(selector: string) {
    return selector === "select[name='template']" ? this.templateSelect : null
  }
}

const stubDomGlobals = () => {
  Object.assign(globalThis, {
    Element: FakeElement,
    HTMLFormElement: FakeForm,
    HTMLSelectElement: FakeSelect
  })
}

const restoreDomGlobals = () => {
  for (const name of ["Element", "HTMLFormElement", "HTMLSelectElement"]) {
    Reflect.deleteProperty(globalThis, name)
  }
}

before(stubDomGlobals)
after(restoreDomGlobals)

const makeHarness = () => {
  const alerts: string[] = []
  const notifications: string[] = []
  const root = {
    location: {
      href: "https://wiki.example.test/source-page",
      origin: "https://wiki.example.test",
      reload() {}
    },
    document: undefined,
    alert(message: string) {
      alerts.push(message)
    }
  } as unknown as WikidotNewPageRoot
  const helper = installWikidotNewPageHelper(root, (message) => {
    notifications.push(message)
  })
  return { helper, alerts, notifications }
}

const submitEvent = (form: FakeForm) =>
  ({
    target: form,
    preventDefault() {},
    stopPropagation() {}
  }) as unknown as Event

test("NewPage callback errors notify with data.message instead of alerting", () => {
  const { helper, alerts, notifications } = makeHarness()

  helper.callbacks.create({ status: "error", message: "The page already exists" })

  assert.deepEqual(notifications, ["The page already exists"])
  assert.deepEqual(alerts, [])
})

test("NewPage callback errors fall back to data.status, then the literal message", () => {
  const fromStatus = makeHarness()
  fromStatus.helper.callbacks.create({ status: "invalid request" })
  assert.deepEqual(fromStatus.notifications, ["invalid request"])
  assert.deepEqual(fromStatus.alerts, [])

  const fromLiteral = makeHarness()
  fromLiteral.helper.callbacks.create({})
  assert.deepEqual(fromLiteral.notifications, ["NewPage request failed"])
  assert.deepEqual(fromLiteral.alerts, [])
})

test("an empty NewPage template select notifies instead of alerting", () => {
  const { helper, alerts, notifications } = makeHarness()
  const form = new FakeForm()
  form.templateSelect = new FakeSelect()
  form.getAttribute = () => "NewPageHelperModule.listeners.create"

  const result = helper.listeners.create(submitEvent(form))

  assert.equal(result, false)
  assert.deepEqual(notifications, ["Please select a template."])
  assert.deepEqual(alerts, [])
})

test("a failed NewPage fetch notifies instead of alerting", async (t) => {
  const { helper, alerts, notifications } = makeHarness()
  t.mock.method(globalThis, "fetch", () => Promise.reject(new Error("network down")))
  const form = new FakeForm()
  form.templateSelect = Object.assign(new FakeSelect(), { value: "default" })

  helper.listeners.create(submitEvent(form))
  await new Promise((resolve) => setImmediate(resolve))

  assert.deepEqual(notifications, ["NewPage request failed"])
  assert.deepEqual(alerts, [])
})

test("NewPage helper removes its submit listener and remounts once", () => {
  const listeners: Array<(event: Event) => void> = []
  const active = new Set<(event: Event) => void>()
  const root = {
    location: {
      href: "https://wiki.example.test/source-page",
      origin: "https://wiki.example.test",
      reload() {}
    },
    document: {
      addEventListener(_type: string, listener: (event: Event) => void) {
        listeners.push(listener)
        active.add(listener)
      },
      removeEventListener(_type: string, listener: (event: Event) => void) {
        active.delete(listener)
      },
      cookie: ""
    }
  } as unknown as WikidotNewPageRoot
  const notifications: string[] = []
  const first = installWikidotNewPageHelper(root, (message) =>
    notifications.push(message)
  )
  const form = new FakeForm()
  form.templateSelect = new FakeSelect()
  form.getAttribute = () => "NewPageHelperModule.listeners.create"
  const dispatch = () => active.forEach((listener) => listener(submitEvent(form)))
  assert.equal(
    installWikidotNewPageHelper(root, () => notifications.push("duplicate")),
    first
  )
  dispatch()
  assert.deepEqual(notifications, ["Please select a template."])
  first()
  first()
  dispatch()
  assert.deepEqual(notifications, ["Please select a template."])
  const second = installWikidotNewPageHelper(root, (message) =>
    notifications.push(message)
  )
  assert.equal(listeners.length, 2)
  dispatch()
  assert.deepEqual(notifications, [
    "Please select a template.",
    "Please select a template."
  ])
  second()
})
