import { _BRIDGE_SOURCE } from "../src/routes/-/compare-pane-bridge.js/+server"
import { expect, test } from "./hermetic-playwright"

const block = `<div class="collapsible-block">
  <div class="collapsible-block-folded"><a class="collapsible-block-link" href="javascript:;">Show</a></div>
  <div class="collapsible-block-unfolded" style="display:none">
    <div class="collapsible-block-unfolded-link"><a class="collapsible-block-link" href="javascript:;">Hide</a></div>
    <div class="collapsible-block-unfolded-link"><a class="collapsible-block-link" href="javascript:;">Hide</a></div>
  </div>
</div>`
const view = `<div class="yui-navset"><ul class="yui-nav">
  <li class="selected"><a href="#first">First</a></li>
  <li><a href="#second"><em>Second</em></a></li>
</ul></div>`
const pane = `${block.repeat(2)}${view.repeat(2)}
<script>
  ${_BRIDGE_SOURCE}
  window.addEventListener("message", ({data}) => {
    if (data.type === "barrier") document.body.dataset.barrier = data.id
    if (data.type === "wj-compare-tab" || data.type === "wj-compare-collapsible") {
      document.body.dataset.messages = String(Number(document.body.dataset.messages || 0) + 1)
    }
  })
  document.addEventListener("click", event => {
    event.preventDefault()
    const link = event.target.closest("a")
    const block = link.closest(".collapsible-block")
    if (block) {
      const open = link.parentElement.classList.contains("collapsible-block-folded")
      block.children[0].style.display = open ? "none" : "block"
      block.children[1].style.display = open ? "block" : "none"
    } else {
      link.closest("ul").querySelector(".selected").classList.remove("selected")
      link.parentElement.classList.add("selected")
    }
  })
</script>`

test("compare controls mirror by block and tab view without echoing", async ({
  page
}) => {
  const errors: string[] = []
  page.on("pageerror", (error) => errors.push(error.message))
  await page.route("http://*.localhost/**", (route) =>
    route.fulfill({ contentType: "text/html", body: pane })
  )
  await page.route("http://localhost/compare", (route) =>
    route.fulfill({
      contentType: "text/html",
      body: `<iframe src="http://left.localhost/article?_wj_compare_pane=1"></iframe>
             <iframe src="http://right.localhost/article?_wj_compare_pane=1"></iframe>`
    })
  )
  await page.goto("http://localhost/compare")
  const left = page.frameLocator("iframe").first()
  const right = page.frameLocator("iframe").last()
  const show = left.getByText("Show").last()
  const hide = right.getByText("Hide").last()
  const send = async (messages: object[], id: string) => {
    await left.locator("body").evaluate(
      (_, { messages, id }) => {
        for (const message of messages) parent.frames[1].postMessage(message, "*")
        parent.frames[1].postMessage({ type: "barrier", id }, "*")
      },
      { messages, id }
    )
    await expect(right.locator("body")).toHaveAttribute("data-barrier", id)
  }
  const toggle = async (enabled: boolean) => {
    await page.evaluate((syncControls) => {
      for (let i = 0; i < frames.length; i++) {
        frames[i].postMessage(
          { type: "wj-compare-display", syncControls, zoom: syncControls ? 90 : 100 },
          "*"
        )
      }
    }, enabled)
    for (const frame of [left, right]) {
      await expect(frame.locator("html")).toHaveCSS("zoom", enabled ? "0.9" : "1")
    }
  }

  await show.click()
  await send([], "disabled")
  await expect(hide).toBeHidden()
  await left.getByText("Hide").last().click()
  await toggle(true)
  await show.click()
  await expect(hide).toBeVisible()
  await expect(right.getByText("Show").first()).toBeVisible()
  await hide.click()
  await expect(show).toBeVisible()

  await left.locator("em").last().click()
  await expect(right.locator(".selected")).toHaveText(["First", "Second"])
  await right
    .locator(".yui-nav")
    .first()
    .locator("a")
    .last()
    .evaluate((link) => link.remove())
  await send(
    [
      { type: "wj-compare-tab", index: 0, tabIndex: 1 },
      { type: "wj-compare-collapsible", index: 2, open: true },
      { type: "wj-compare-collapsible", index: "0", open: true },
      { type: "wj-compare-tab", index: 0, tabIndex: -1 },
      { type: "wj-compare-tab", index: 0, tabIndex: 2 },
      { type: "wj-compare-tab", index: 2, tabIndex: 1 }
    ],
    "invalid"
  )
  await expect(left.locator("body")).toHaveAttribute("data-messages", "1")
  await expect(right.locator("body")).toHaveAttribute("data-messages", "8")
  await expect(right.locator(".selected")).toHaveText(["First", "Second"])
  await expect(right.locator(".collapsible-block-unfolded:visible")).toHaveCount(0)
  await toggle(false)
  await show.click()
  await send([{ type: "wj-compare-collapsible", index: 1, open: true }], "off")
  await expect(hide).toBeHidden()
  await expect(right.locator("body")).toHaveAttribute("data-messages", "9")
  expect(errors).toEqual([])
})
