import {
  measureSerializedPageFieldBytes,
  projectPageViewData
} from "../src/lib/server/load/page-data.ts"

const bodySizes = process.argv.slice(2).map(Number)
const sizes = bodySizes.length > 0 ? bodySizes : [32_000, 500_000, 2_000_000]

for (const bodySize of sizes) {
  for (const route of ["public", "view"] as const) {
    const data = {
      route,
      compiled_body_html: `<p>${"x".repeat(bodySize)}</p>`,
      wikitext: "x".repeat(bodySize),
      compiled_side_bar_html: "<aside>sidebar</aside>",
      compiled_top_bar_html: "<nav>top bar</nav>",
      compiled_body_styles: [".page { color: red; }"],
      authorship: { creator: "unused" },
      page_reading_time: { word_count: bodySize },
      view: "found",
      options: { edit: false, debug: false, no_render: false }
    }
    const before = measureSerializedPageFieldBytes(data)
    const projected = projectPageViewData(data)
    const after = measureSerializedPageFieldBytes(projected)
    const beforeBytes = Buffer.byteLength(JSON.stringify(data), "utf8")
    const afterBytes = Buffer.byteLength(JSON.stringify(projected), "utf8")
    console.log(
      JSON.stringify({
        bodySize,
        route,
        before,
        after,
        beforeTotalBytes: beforeBytes,
        afterTotalBytes: afterBytes,
        savedBytes: beforeBytes - afterBytes,
        savedPercent: Number(
          (((beforeBytes - afterBytes) / beforeBytes) * 100).toFixed(2)
        )
      })
    )
  }
}
