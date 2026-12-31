import { expect, test } from "./hermetic-playwright"

const SITE_HEADERS = {
  "X-Wikijump-Site-Id": "6000006",
  "X-Wikijump-Site-Slug": "www"
}

test("Wikijump math hides source, floats equation numbers, and aligns mtable columns", async ({
  page
}) => {
  await page.setExtraHTTPHeaders(SITE_HEADERS)
  await page.goto("/wikijump-math-layout")
  await expect(page.locator(".wj-math-block")).toHaveCount(6)

  const layout = await page.evaluate(() => {
    const sources = [...document.querySelectorAll<HTMLElement>(".wj-math-source")].map(
      (element) => ({
        display: getComputedStyle(element).display,
        height: element.getBoundingClientRect().height
      })
    )
    const standaloneHidden = document.getElementById("standalone-hidden")
    if (!standaloneHidden) throw new Error("missing #standalone-hidden")

    const blockGeometry = (name: string) => {
      const block = document.querySelector<HTMLElement>(
        `.wj-math-block[data-name="${name}"]`
      )
      if (!block) throw new Error(`missing block: ${name}`)
      const equationNumber = block.querySelector<HTMLElement>(".wj-equation-number")
      const mathMl = block.querySelector<HTMLElement>(".wj-math-ml")
      if (!equationNumber || !mathMl) throw new Error(`missing math children: ${name}`)
      const blockRect = block.getBoundingClientRect()
      const numberRect = equationNumber.getBoundingClientRect()
      const mathRect = mathMl.getBoundingClientRect()
      const rows = [...block.querySelectorAll("mtr")].map((row) =>
        [...row.querySelectorAll("mtd")].map((cell) => {
          const first = cell.firstElementChild
          const last = cell.lastElementChild
          if (!first || !last) throw new Error(`empty mtd in ${name}`)
          return {
            textAlign: getComputedStyle(cell).textAlign,
            contentLeft: first.getBoundingClientRect().left,
            contentRight: last.getBoundingClientRect().right
          }
        })
      )
      return {
        numberFloat: getComputedStyle(equationNumber).float,
        numberRightGap: Math.abs(blockRect.right - numberRect.right),
        numberClearOfMath: numberRect.left > mathRect.right,
        rows
      }
    }

    return {
      sources,
      standaloneHiddenDisplay: getComputedStyle(standaloneHidden).display,
      alignTwo: blockGeometry("align-two-col"),
      alignLongLhs: blockGeometry("align-long-lhs"),
      alignFour: blockGeometry("align-four-col"),
      matrix: blockGeometry("matrix"),
      cases: blockGeometry("cases"),
      casesClass: blockGeometry("cases-class")
    }
  })

  expect(layout.sources.length).toBe(7)
  for (const source of layout.sources) {
    expect(source.display).toBe("none")
    expect(source.height).toBe(0)
  }
  expect(layout.standaloneHiddenDisplay).toBe("none")

  for (const block of [
    layout.alignTwo,
    layout.alignLongLhs,
    layout.alignFour,
    layout.matrix,
    layout.cases,
    layout.casesClass
  ]) {
    expect(block.numberFloat).toBe("right")
    expect(block.numberRightGap).toBeLessThan(1)
    expect(block.numberClearOfMath).toBe(true)
  }

  for (const block of [layout.alignTwo, layout.alignLongLhs]) {
    expect(block.rows[0]![0]!.textAlign).toBe("-webkit-right")
    expect(block.rows[1]![0]!.textAlign).toBe("-webkit-right")
    expect(block.rows[0]![1]!.textAlign).toBe("-webkit-left")
    expect(block.rows[1]![1]!.textAlign).toBe("-webkit-left")
    expect(
      Math.abs(block.rows[0]![0]!.contentRight - block.rows[1]![0]!.contentRight)
    ).toBe(0)
    expect(
      Math.abs(block.rows[0]![1]!.contentLeft - block.rows[1]![1]!.contentLeft)
    ).toBe(0)
  }

  for (const col of [0, 2]) {
    expect(
      Math.abs(
        layout.alignFour.rows[0]![col]!.contentRight -
          layout.alignFour.rows[1]![col]!.contentRight
      )
    ).toBe(0)
  }
  for (const col of [1, 3]) {
    expect(
      Math.abs(
        layout.alignFour.rows[0]![col]!.contentLeft -
          layout.alignFour.rows[1]![col]!.contentLeft
      )
    ).toBe(0)
  }

  for (const row of layout.matrix.rows) {
    for (const cell of row) {
      expect(cell.textAlign).toBe("-webkit-center")
    }
  }

  for (const block of [layout.cases, layout.casesClass]) {
    for (const row of block.rows) {
      for (const cell of row) {
        expect(cell.textAlign).toBe("-webkit-left")
      }
    }
    expect(
      Math.abs(block.rows[0]![0]!.contentLeft - block.rows[1]![0]!.contentLeft)
    ).toBe(0)
    expect(
      Math.abs(block.rows[0]![1]!.contentLeft - block.rows[1]![1]!.contentLeft)
    ).toBe(0)
  }
})
