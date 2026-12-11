import assert from "node:assert/strict"
import { readFile } from "node:fs/promises"
import { resolve } from "node:path"
import { test } from "node:test"
import { fileURLToPath } from "node:url"

import { extractSvelteComponentDocs } from "../src/lib/component/showcase/extract-docs.ts"
import { svelteDocsPlugin } from "../src/lib/component/showcase/vite-plugin-svelte-docs.ts"

const framerailRoot = fileURLToPath(new URL("..", import.meta.url))

test("extractSvelteComponentDocs parses Svelte 5 runes props, events, and snippets", () => {
  const source = `
<script lang="ts">
  let {
    label,
    disabled = false,
    onclick
  }: {
    label: string
    disabled?: boolean
    onclick?: () => void
  } = $props()
</script>
<button {disabled} {onclick}>{@render children?.()}{label}</button>
`
  const docs = extractSvelteComponentDocs(source, "DemoButton")
  assert.equal(docs.name, "DemoButton")
  assert.deepEqual(
    docs.props.map((p) => ({ name: p.name, type: p.type, required: p.required })),
    [
      { name: "label", type: "string", required: true },
      { name: "disabled", type: "boolean", required: false },
      { name: "onclick", type: "() => void", required: false }
    ]
  )
  assert.deepEqual(
    docs.events.map((e) => e.name),
    ["click"]
  )
  assert.deepEqual(
    docs.slots.map((s) => s.name),
    ["children"]
  )
})

test("svelteDocsPlugin transforms ?docs imports for real Svelte components", async () => {
  const plugin = svelteDocsPlugin()
  const load = typeof plugin.load === "function" ? plugin.load : plugin.load?.handler
  assert.ok(load, "expected load hook on svelteDocsPlugin")

  const buttonPath = resolve(framerailRoot, "src/lib/component/Button.svelte")
  const transformed = await load.call({} as never, `${buttonPath}?docs`, {} as never)
  assert.equal(typeof transformed, "string")
  assert.ok((transformed as string).includes("export const docs ="))
  assert.ok((transformed as string).includes('"name":"Button"'))

  const ignored = await load.call({} as never, buttonPath, {} as never)
  assert.equal(ignored, null)
})

test("Storybook config and component stories exist", async () => {
  const mainSource = await readFile(resolve(framerailRoot, ".storybook/main.ts"), "utf8")
  assert.ok(mainSource.includes("@storybook/sveltekit"))
  const buttonStory = await readFile(
    resolve(framerailRoot, "src/lib/component/Button.stories.ts"),
    "utf8"
  )
  assert.ok(buttonStory.includes("Components/Button"))
})
