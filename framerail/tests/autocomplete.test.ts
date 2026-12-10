import assert from "node:assert/strict"
import { readFile } from "node:fs/promises"
import test from "node:test"

import { compile } from "svelte/compiler"

import {
  buildAutocompleteEndpointUrl,
  createAutocompleteController,
  createSiteAutocompleteFetcher,
  filterAndRankSuggestions,
  normalizeAutocompleteQuery,
  type AutocompleteSuggestion
} from "../src/lib/autocomplete.ts"

test("normalizeAutocompleteQuery trims and collapses whitespace", () => {
  assert.equal(normalizeAutocompleteQuery("  scp   173 \t "), "scp 173")
  assert.equal(normalizeAutocompleteQuery("   "), "")
})

test("filterAndRankSuggestions orders exact, prefix, word-boundary, and substring matches", () => {
  const candidates: AutocompleteSuggestion[] = [
    { value: "my-scp-tale", label: "My SCP Tale", kind: "pages" },
    { value: "xscp-001", label: "XSCP 001", kind: "pages" },
    { value: "scp-173", label: "SCP-173", kind: "pages" },
    { value: "scp", label: "SCP", kind: "pages" },
    { value: "unrelated", label: "Other", kind: "pages" }
  ]

  const ranked = filterAndRankSuggestions("scp", candidates, 3)
  assert.deepEqual(
    ranked.map((item) => item.value),
    ["scp", "scp-173", "my-scp-tale"]
  )
})

test("createAutocompleteController supersedes stale requests and respects minQueryLength", async () => {
  const updates: {
    loading: boolean
    values: string[]
    error: string | null
  }[] = []

  const pendingResolvers: ((items: AutocompleteSuggestion[]) => void)[] = []
  let firstAborted = false

  const controller = createAutocompleteController({
    minQueryLength: 2,
    debounceMs: 0,
    fetcher: (query, signal) => {
      if (query === "sc") {
        signal.addEventListener("abort", () => {
          firstAborted = true
        })
        return new Promise((resolve) => {
          pendingResolvers.push(resolve)
        })
      }
      return Promise.resolve([{ value: "scp-173", label: "SCP-173", kind: "pages" }])
    },
    onUpdate: (state) => {
      updates.push({
        loading: state.loading,
        values: state.suggestions.map((s) => s.value),
        error: state.error
      })
    }
  })

  controller.request("s")
  assert.deepEqual(updates.at(-1), { loading: false, values: [], error: null })

  controller.request("sc")
  controller.request("scp")
  assert.equal(firstAborted, true)

  pendingResolvers[0]?.([{ value: "stale-result", label: "Stale", kind: "pages" }])
  await new Promise((resolve) => setTimeout(resolve, 10))

  assert.deepEqual(updates.at(-1), {
    loading: false,
    values: ["scp-173"],
    error: null
  })
})

test("Autocomplete.svelte compiles cleanly for SSR", async () => {
  const source = await readFile(
    new URL("../src/lib/component/Autocomplete.svelte", import.meta.url),
    "utf8"
  )
  const compiled = compile(source, {
    filename: "Autocomplete.svelte",
    generate: "server"
  })
  assert.ok(compiled.js.code.includes("wj-autocomplete"))
})

test("buildAutocompleteEndpointUrl and createSiteAutocompleteFetcher support pages, users, and members", async () => {
  assert.equal(
    buildAutocompleteEndpointUrl("members", "  alice  ", 15),
    "/-/autocomplete?kind=members&q=alice&limit=15"
  )

  let requestedUrl = ""
  const fakeFetch: typeof fetch = (async (input) => {
    requestedUrl = String(input)
    return new Response(
      JSON.stringify({
        query: "start",
        kind: "pages",
        suggestions: [{ value: "start", label: "Welcome", kind: "pages" }]
      }),
      { status: 200, headers: { "Content-Type": "application/json" } }
    )
  }) as typeof fetch

  const fetcher = createSiteAutocompleteFetcher("pages", 10, fakeFetch)
  const results = await fetcher("start", new AbortController().signal)
  assert.equal(requestedUrl, "/-/autocomplete?kind=pages&q=start&limit=10")
  assert.deepEqual(results, [{ value: "start", label: "Welcome", kind: "pages" }])
})
