import assert from "node:assert/strict"
import { readFile } from "node:fs/promises"
import { test } from "node:test"
import { parse } from "svelte/compiler"

type AstNode = {
  type?: string
  name?: string
  attributes?: AstNode[]
  value?: AstNode[] | AstNode
  data?: string
  expression?: {
    type?: string
    object?: { type?: string; name?: string }
    property?: { type?: string; name?: string }
  }
  [key: string]: unknown
}

const getStaticAttributeValue = (
  element: AstNode,
  attributeName: string
): string | undefined => {
  const attribute = element.attributes?.find(
    (node) => node.type === "Attribute" && node.name === attributeName
  )
  if (!attribute) return undefined
  const value = attribute.value
  if (Array.isArray(value) && value.length === 1 && value[0]?.type === "Text") {
    return value[0].data
  }
  return undefined
}

test("every restore radio in WikiPageError binds group to $restoreForm.pageId", async () => {
  const source = await readFile(
    new URL("../src/routes/(app)/WikiPageError.svelte", import.meta.url),
    "utf8"
  )
  const ast = parse(source, { modern: true }) as unknown as AstNode

  const restoreRadios: AstNode[] = []
  const visit = (node: unknown) => {
    if (!node || typeof node !== "object") return
    const record = node as AstNode
    if (
      record.type === "RegularElement" &&
      record.name === "input" &&
      getStaticAttributeValue(record, "type") === "radio" &&
      getStaticAttributeValue(record, "name") === "pageId" &&
      getStaticAttributeValue(record, "class") === "page-restore-id"
    ) {
      restoreRadios.push(record)
    }
    for (const value of Object.values(record)) {
      if (Array.isArray(value)) value.forEach(visit)
      else visit(value)
    }
  }

  visit(ast.fragment)

  assert.equal(
    restoreRadios.length,
    2,
    "expected restore radio inputs in both Wikidot and Wikijump layout branches"
  )

  for (const radio of restoreRadios) {
    const bindGroup = radio.attributes?.find(
      (node) => node.type === "BindDirective" && node.name === "group"
    )
    assert.ok(
      bindGroup,
      "restore radio input must declare bind:group={$restoreForm.pageId}"
    )
    assert.equal(bindGroup.expression?.type, "MemberExpression")
    assert.equal(bindGroup.expression?.object?.type, "Identifier")
    assert.equal(bindGroup.expression?.object?.name, "$restoreForm")
    assert.equal(bindGroup.expression?.property?.type, "Identifier")
    assert.equal(bindGroup.expression?.property?.name, "pageId")
  }
})
