import assert from "node:assert/strict"
import { registerHooks } from "node:module"
import test from "node:test"

import { ADMIN_SECTIONS } from "../src/lib/admin/admin-sections.ts"
import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

registerNodeTestModuleHooks()
registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier.endsWith(".svelte")) {
      return {
        url: `data:text/javascript,${encodeURIComponent(
          "export default class TestSvelteComponent {}"
        )}`,
        shortCircuit: true
      }
    }
    return nextResolve(specifier, context)
  }
})
const { loadAdminSection, resolvedAdminSection } =
  await import("../src/lib/admin/admin-section-loader.ts")
const adminPage = await import("../src/routes/(native)/[x+2d]/admin/+page.ts")

test("admin section loader resolves every section once and reuses the component", async () => {
  for (const section of ADMIN_SECTIONS) {
    const existing = resolvedAdminSection(section)
    const component = await loadAdminSection(section)
    assert.ok(component)
    if (existing) assert.equal(existing, component)
    assert.equal(resolvedAdminSection(section), component)
    assert.equal(await loadAdminSection(section), component)
  }
})

test("the admin page loader preloads the requested section and forwards server data", async () => {
  const data = { adminSection: "members", site: { site_id: 17 } }
  assert.equal(await adminPage.load({ data } as never), data)

  const fallback = { site: { site_id: 17 } }
  assert.equal(await adminPage.load({ data: fallback } as never), fallback)

  const invalid = { adminSection: "unknown", site: { site_id: 17 } }
  assert.equal(await adminPage.load({ data: invalid } as never), invalid)
})
