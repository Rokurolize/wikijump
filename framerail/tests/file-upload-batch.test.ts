import assert from "node:assert/strict"
import test from "node:test"

import {
  formatFileSize,
  MAX_MULTI_FILE_UPLOAD,
  mergeQueuedFiles,
  removeQueuedFile
} from "../src/lib/file-upload-batch.ts"

test("mergeQueuedFiles deduplicates case-insensitively and enforces batch cap", () => {
  const first = mergeQueuedFiles(
    [],
    [
      { name: "image.png", size: 1024 },
      { name: "doc.pdf", size: 2048 }
    ]
  )
  assert.equal(first.files.length, 2)
  assert.deepEqual(first.skippedDuplicates, [])
  assert.equal(first.overflowCount, 0)

  const second = mergeQueuedFiles(
    first.files,
    [
      { name: "IMAGE.PNG", size: 500 },
      { name: "extra.txt", size: 10 }
    ],
    3
  )
  assert.equal(second.files.length, 3)
  assert.deepEqual(second.skippedDuplicates, ["IMAGE.PNG"])
  assert.equal(second.overflowCount, 0)

  const capped = mergeQueuedFiles(
    second.files,
    [
      { name: "fourth.txt", size: 10 },
      { name: "fifth.txt", size: 10 }
    ],
    3
  )
  assert.equal(capped.files.length, 3)
  assert.equal(capped.overflowCount, 2)
  assert.equal(MAX_MULTI_FILE_UPLOAD, 25)
})

test("removeQueuedFile removes the target index without mutating input", () => {
  const items = [
    { name: "a.png", size: 1 },
    { name: "b.png", size: 2 },
    { name: "c.png", size: 3 }
  ]
  const removed = removeQueuedFile(items, 1)
  assert.deepEqual(
    removed.map((f) => f.name),
    ["a.png", "c.png"]
  )
  assert.equal(items.length, 3)
  assert.equal(removeQueuedFile(items, 99).length, 3)
})

test("formatFileSize formats bytes, KB, and MB cleanly", () => {
  assert.equal(formatFileSize(512), "512 B")
  assert.equal(formatFileSize(1536), "1.5 KB")
  assert.equal(formatFileSize(2 * 1024 * 1024), "2.0 MB")
})
