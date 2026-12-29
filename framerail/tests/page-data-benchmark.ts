import {
  measureSerializedPageFieldBytes,
  projectPageViewData
} from "../src/lib/server/load/page-data.ts"

const sum = (values: Record<string, number>) =>
  Object.values(values).reduce((total, bytes) => total + bytes, 0)

const bodySizes = process.argv.slice(2).map(Number)
const sizes = bodySizes.length > 0 ? bodySizes : [32_000, 500_000, 2_000_000]

for (const bodySize of sizes) {
  for (const route of ["public", "view"] as const) {
    const data = {
      route,
      compiled_body_html: `<p>${"x".repeat(bodySize)}</p>`,
      compiled_side_bar_html: "<aside>sidebar</aside>",
      compiled_top_bar_html: "<nav>top bar</nav>",
      compiled_body_styles: [".page { color: red; }"],
      authorship: { creator: "unused" },
      page_reading_time: { word_count: bodySize }
    }
    const before = measureSerializedPageFieldBytes(data)
    const after = measureSerializedPageFieldBytes(projectPageViewData(data))
    console.log(
      JSON.stringify({
        bodySize,
        route,
        before,
        after,
        beforeTotalBytes: sum(before),
        afterTotalBytes: sum(after),
        savedBytes: sum(before) - sum(after)
      })
    )
  }
}
