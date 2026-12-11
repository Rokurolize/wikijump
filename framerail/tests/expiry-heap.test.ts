import assert from "node:assert/strict"
import test from "node:test"

import {
  ExpiryHeap,
  type ExpiryEntry
} from "../src/lib/server/cache/article-response/expiry-heap.ts"

function makeEntry(key: string, expiresAt: number): ExpiryEntry {
  return { key, expiresAt, heapIndex: -1 }
}

function assertHeapInvariants(heap: ExpiryHeap) {
  for (let i = 0; i < heap.entries.length; i += 1) {
    assert.equal(heap.entries[i].heapIndex, i, `heapIndex mismatch at ${i}`)
    const left = i * 2 + 1
    const right = left + 1
    if (left < heap.entries.length) {
      assert.ok(
        heap.entries[i].expiresAt <= heap.entries[left].expiresAt,
        `left child invariant violated at ${i}`
      )
    }
    if (right < heap.entries.length) {
      assert.ok(
        heap.entries[i].expiresAt <= heap.entries[right].expiresAt,
        `right child invariant violated at ${i}`
      )
    }
  }
}

test("ExpiryHeap ignores NaN entries and maintains min-order across inserts and root removals", () => {
  const heap = new ExpiryHeap()
  assert.equal(heap.first(), undefined)

  const immortal = makeEntry("immortal", Number.NaN)
  heap.insert(immortal)
  assert.equal(heap.first(), undefined)
  assert.equal(immortal.heapIndex, -1)

  const values = [50, 20, 40, 10, 30, 25, 60, 15, 35]
  const entries = values.map((v, i) => makeEntry(`k${i}`, v))
  for (const entry of entries) {
    heap.insert(entry)
    assertHeapInvariants(heap)
  }

  const popped: number[] = []
  while (heap.first()) {
    const top = heap.first()!
    popped.push(top.expiresAt)
    heap.remove(top)
    assert.equal(top.heapIndex, -1)
    assertHeapInvariants(heap)
  }
  assert.deepEqual(
    popped,
    [...values].sort((a, b) => a - b)
  )
})

test("ExpiryHeap interior removal exercises both sift-up and sift-down branches and idempotent remove", () => {
  const heap = new ExpiryHeap()
  const e10 = makeEntry("10", 10)
  const e50 = makeEntry("50", 50)
  const e20 = makeEntry("20", 20)
  const e60 = makeEntry("60", 60)
  const e70 = makeEntry("70", 70)
  const e25 = makeEntry("25", 25)
  const e22 = makeEntry("22", 22)

  for (const e of [e10, e50, e20, e60, e70, e25, e22]) {
    heap.insert(e)
  }
  assertHeapInvariants(heap)

  heap.remove(e60)
  assert.equal(e60.heapIndex, -1)
  assertHeapInvariants(heap)

  heap.remove(e60)
  assertHeapInvariants(heap)

  heap.remove(e20)
  assertHeapInvariants(heap)

  heap.clear()
  assert.equal(heap.entries.length, 0)
  assert.equal(heap.first(), undefined)
})
