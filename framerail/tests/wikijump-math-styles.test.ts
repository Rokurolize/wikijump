import assert from "node:assert/strict"
import { readFile } from "node:fs/promises"
import { describe, it } from "node:test"

describe("Wikijump math stylesheet wiring", () => {
  it("forwards components/math in main.scss and defines .wj-hidden", async () => {
    const mainScss = await readFile(
      new URL("../src/lib/css/main.scss", import.meta.url),
      "utf8"
    )
    const mathComponentScss = await readFile(
      new URL("../src/lib/css/components/_math.scss", import.meta.url),
      "utf8"
    )

    assert.match(mainScss, /^@forward "components\/math";$/m)
    assert.match(
      mathComponentScss,
      /^@forward "\.\.\/\.\.\/\.\.\/\.\.\/packages\/ftml-components\/src\/styles\/math";$/m
    )
    assert.match(mathComponentScss, /\.wj-hidden\s*\{\s*display:\s*none;\s*\}/)
  })

  it("styles math source hiding, equation numbers, and aligned mtable columns", async () => {
    const mathScss = await readFile(
      new URL("../packages/ftml-components/src/styles/_math.scss", import.meta.url),
      "utf8"
    )

    assert.match(mathScss, /\.wj-math-source\s*\{\s*display:\s*none;\s*\}/)
    assert.match(mathScss, /\.wj-math-ml\s*\{\s*display:\s*inline-block;\s*\}/)
    assert.match(mathScss, /\.wj-equation-number\s*\{[^}]*float:\s*right;/s)
    assert.match(
      mathScss,
      /\.wj-math-ml mtable\.ftml-math-align > mtr > mtd\.ftml-math-align-cell:nth-child\(odd\),\s*\.wj-math-ml mtable\[columnalign="left"\] > mtr > mtd:nth-child\(odd\)\s*\{[^}]*text-align:\s*right;\s*text-align:\s*-webkit-right;/s
    )
    assert.match(
      mathScss,
      /\.wj-math-ml mtable\.ftml-math-align > mtr > mtd\.ftml-math-align-cell:nth-child\(even\),\s*\.wj-math-ml mtable\[columnalign="left"\] > mtr > mtd:nth-child\(even\)\s*\{[^}]*text-align:\s*left;\s*text-align:\s*-webkit-left;/s
    )
    assert.match(
      mathScss,
      /\.wj-math-ml mo\[form="prefix"\] \+ mtable\.ftml-math-align > mtr > mtd\.ftml-math-align-cell,\s*\.wj-math-ml mo\[form="prefix"\] \+ mtable\[columnalign="left"\] > mtr > mtd\s*\{[^}]*text-align:\s*left;\s*text-align:\s*-webkit-left;/s
    )
  })
})
