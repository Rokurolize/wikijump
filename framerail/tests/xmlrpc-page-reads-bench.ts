import assert from "node:assert/strict"
import { performance } from "node:perf_hooks"
import { getHeapStatistics } from "node:v8"

import * as currentPages from "../src/lib/server/ajax-module-connector-page-reads.ts"
import * as currentXml from "../src/lib/server/xmlrpc/protocol.ts"
import * as baselinePages from "./fixtures/ajax-page-reads-before-label-cache.ts"
import * as baselineXml from "./fixtures/xmlrpc-protocol-before-cursor.ts"

const SAMPLES = 15
const SAMPLE_MS = 40

const repeat = (count: number, item: (index: number) => string) =>
  Array.from({ length: count }, (_, index) => item(index)).join("")
const call = (value: string) =>
  `<?xml version="1.0"?><methodCall><methodName>pages.save_one</methodName><params><param><value>${value}</value></param></params></methodCall>`
const member = (name: string, value: string) =>
  `<member><name>${name}</name><value>${value}</value></member>`
const nestedStruct = (depth: number) => {
  let value = `<string>${"x".repeat(64)}</string>`
  for (let level = 0; level < depth; level += 1) {
    value = `<struct>${member(`level${level}`, value)}</struct>`
  }
  return value
}

const typicalCall = call(
  `<struct>${member("site", "<string>scp-wiki</string>")}${member("page", "<string>scp-173</string>")}${member("title", "<string>SCP-173</string>")}${member("tags", `<array><data>${repeat(8, (index) => `<value><string>tag-${index}</string></value>`)}</data></array>`)}</struct>`
)
const wideCall = call(
  `<struct>${repeat(2_000, (index) => member(`m${index}`, `<int>${index}</int>`))}</struct>`
)
const deepCall = call(nestedStruct(56))
const sourceCall = call(
  `<struct>${member("source", `<string>${"[[div class=&quot;a&quot;]] text\n".repeat(8_000)}</string>`)}</struct>`
)

const revisions = Array.from({ length: 200 }, (_, index) => ({
  revision_id: 1_000_000 + index,
  revision_type: index === 199 ? "create" : "regular",
  revision_number: 199 - index,
  created_at: "2023-11-14T22:46:40Z",
  user_id: index,
  author: {
    "user-id": index,
    "user-slug": `user-${index}`,
    "user-name": `User ${index}`,
    "user-karma": index % 6,
    "user-avatar-data": `http://www.wikidot.com/avatar.php?userid=${index}`,
    "user-profile-url": `http://www.wikidot.com/user:info/user-${index}`
  },
  changes: index % 3 === 0 ? ["wikitext", "tags"] : ["wikitext"],
  comments: index % 5 === 0 ? "Fixed <b> & more" : "Edited",
  wikitext: null,
  compiled_body_html: null
}))
const files = Array.from({ length: 200 }, (_, index) => ({
  file_id: index,
  name: `image-${index}.png`,
  mime: "image/png",
  size: 1_000 * index,
  content_type_label: "PNG image data"
}))
const votes = Array.from({ length: 1_000 }, (_, index) => ({
  user_id: index,
  user: {
    "user-id": index,
    "user-name": `User ${index}`,
    "user-slug": `user-${index}`
  },
  value: index % 7 === 0 ? -1 : 1
}))
const tags = Array.from({ length: 20 }, (_, index) => ({
  name: `name-${index}`,
  content: "Alpha & <Beta>",
  all_pages: index % 2 === 0
}))
const wikitext = '[[div class="block"]]\n**Item #:** plain text & more\n'.repeat(4_500)

type Pages = typeof currentPages
const page = (label: string, render: (pages: Pages) => string) => ({
  label,
  before: () => Buffer.from(render(baselinePages)),
  after: () => Buffer.from(render(currentPages))
})
const xml = (label: string, document: string) => ({
  label,
  before: () => baselineXml.parseXmlRpcCall(document),
  after: () => currentXml.parseXmlRpcCall(document)
})

const workloads = [
  xml("xmlrpc typical call", typicalCall),
  xml("xmlrpc 2,000 members", wideCall),
  xml("xmlrpc 56 levels", deepCall),
  xml("xmlrpc 250 KB source", sourceCall),
  page("history 200 rows en", (pages) => pages.renderWikidotPageRevisionList(revisions)),
  page("history 200 rows ja", (pages) =>
    pages.renderWikidotPageRevisionList(revisions, "ja")
  ),
  page("files 200 rows", (pages) => pages.renderWikidotPageFiles("scp-173", files)),
  page("who rated 1,000 votes", (pages) => pages.renderWikidotWhoRated(votes)),
  page("edit meta 20 tags", (pages) => pages.renderWikidotEditMeta(tags)),
  page("view source 250 KB", (pages) => pages.renderWikidotViewSource(wikitext))
]

const sample = (work: () => unknown, iterations: number) => {
  const allocated = getHeapStatistics().total_allocated_bytes
  const start = performance.now()
  for (let iteration = 0; iteration < iterations; iteration += 1) work()
  const elapsed = performance.now() - start
  return {
    microseconds: (elapsed * 1_000) / iterations,
    kilobytes:
      (getHeapStatistics().total_allocated_bytes - allocated) / iterations / 1_024
  }
}
const median = (values: number[]) =>
  values.sort((left, right) => left - right)[Math.floor(values.length / 2)]

for (const { label, before, after } of workloads) {
  assert.deepEqual(after(), before(), label)
  const calibrationEnd = performance.now() + SAMPLE_MS * 4
  let iterations = 0
  while (performance.now() < calibrationEnd) {
    before()
    after()
    iterations += 1
  }
  iterations = Math.max(1, Math.ceil(iterations / 4))
  const results = {
    before: [] as ReturnType<typeof sample>[],
    after: [] as ReturnType<typeof sample>[]
  }
  for (let round = 0; round < SAMPLES; round += 1) {
    results.before.push(sample(before, iterations))
    results.after.push(sample(after, iterations))
  }
  const summarize = (unit: "microseconds" | "kilobytes") => {
    const old = median(results.before.map((result) => result[unit]))
    const now = median(results.after.map((result) => result[unit]))
    return {
      before: Number(old.toFixed(2)),
      after: Number(now.toFixed(2)),
      ratio: Number((old / now).toFixed(2))
    }
  }
  console.log(
    JSON.stringify({
      label,
      microseconds: summarize("microseconds"),
      heap_kilobytes: summarize("kilobytes")
    })
  )
}
