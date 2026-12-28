import { readFileSync } from "node:fs"
import { test, expect } from "@playwright/test"

const source = readFileSync(
  new URL("../src/lib/popup/error.svelte", import.meta.url),
  "utf8"
)
const start = source.indexOf("@media (max-width: 600px)")
const brace = source.indexOf("{", start)
let end = brace + 1,
  depth = 1
while (depth > 0) {
  if (source[end] === "{") depth += 1
  else if (source[end] === "}") depth -= 1
  end += 1
}
const css = source.slice(start, end)

for (const native of [false, true]) {
  test(`mobile error rules apply to ${native ? "the native popup" : "no standard OZONE popup"}`, async ({
    page
  }) => {
    await page.setViewportSize({ width: 390, height: 844 })
    await page.setContent(
      `<style>${css}</style><div id="odialog-container"${native ? ' class="odialog-container"' : ""}><div class="owindow error"><div class="content"><p>Permission message</p></div><div class="button-bar"><a href="javascript:;">close message</a></div></div></div><div class="button-bar" id="unrelated">Unrelated</div>`
    )
    const state = await page.evaluate(() => ({
      bar: getComputedStyle(document.querySelector("#odialog-container .button-bar")!)
        .display,
      wrapping: getComputedStyle(document.querySelector("#odialog-container p")!)
        .overflowWrap,
      unrelated: getComputedStyle(document.getElementById("unrelated")!).display
    }))
    expect(state).toEqual({
      bar: native ? "flex" : "block",
      wrapping: native ? "anywhere" : "normal",
      unrelated: "block"
    })
  })
}

test("dialogs rendered inside an offset column are centered in the viewport", async ({
  page
}) => {
  const containerStart = source.indexOf("#odialog-container.odialog-container {")
  const containerCss = source.slice(
    containerStart,
    source.indexOf("}", containerStart) + 1
  )
  const baseCss = readFileSync(
    new URL("../static/wikidot/styles/wikidot-base-165bc434fd1d.css", import.meta.url),
    "utf8"
  )
  await page.setViewportSize({ width: 1742, height: 893 })
  await page.setContent(
    `<style>${baseCss}</style><style>${containerCss}</style><div style="margin-left: 600px"><div id="odialog-container" class="odialog-container" style="display: block"><div class="owindow">Page edit lock</div></div></div>`
  )
  const gaps = await page.locator(".owindow").evaluate((element) => {
    const rect = element.getBoundingClientRect()
    return {
      horizontal: rect.left - (document.documentElement.clientWidth - rect.right),
      vertical: rect.top - (document.documentElement.clientHeight - rect.bottom)
    }
  })
  expect(Math.abs(gaps.horizontal)).toBeLessThanOrEqual(1)
  expect(Math.abs(gaps.vertical)).toBeLessThanOrEqual(1)
})
