<script lang="ts">
  import { pageSourceLineCount } from "./page-source-lines"

  let { source = "" }: { source: string } = $props()

  let textarea = $state<HTMLTextAreaElement>()
  let gutter = $state<HTMLDivElement>()

  const lineCount = $derived(pageSourceLineCount(source))
  const lineNumbers = $derived(Array.from({ length: lineCount }, (_, i) => i + 1))

  function syncScroll() {
    if (gutter && textarea) gutter.scrollTop = textarea.scrollTop
  }

  function syncMetrics() {
    if (!gutter || !textarea) return
    const cs = getComputedStyle(textarea)
    const props = [
      "fontFamily",
      "fontSize",
      "fontWeight",
      "fontStyle",
      "fontStretch",
      "lineHeight",
      "letterSpacing",
      "wordSpacing",
      "tabSize",
      "paddingTop",
      "borderTopWidth",
      "borderBottomWidth"
    ] as const
    for (const prop of props) {
      gutter.style[prop] = cs[prop]
    }
    const scrollbarH =
      textarea.offsetHeight -
      textarea.clientHeight -
      (parseFloat(cs.borderTopWidth) || 0) -
      (parseFloat(cs.borderBottomWidth) || 0)
    gutter.style.paddingBottom = `calc(${cs.paddingBottom} + ${Math.max(0, scrollbarH)}px)`
    syncScroll()
  }

  $effect(() => {
    if (!textarea) return
    syncMetrics()
    if (typeof ResizeObserver === "undefined") return
    const ro = new ResizeObserver(() => {
      syncMetrics()
    })
    ro.observe(textarea)
    return () => ro.disconnect()
  })
</script>

<div class="page-source-wrap">
  <div class="page-source-line-numbers" aria-hidden="true" bind:this={gutter}>
    {#each lineNumbers as lineNumber (lineNumber)}
      <div class="page-source-line-number">{lineNumber}</div>
    {/each}
  </div>
  <textarea
    class="page-source page-source-textarea"
    readonly
    bind:this={textarea}
    onscroll={syncScroll}>{source}</textarea
  >
</div>

<style lang="scss">
  .page-source-wrap {
    display: flex;
    width: 100%;
    height: 60vh;
    min-height: 8rem;
    overflow: hidden;
    resize: vertical;
  }

  .page-source-line-numbers {
    box-sizing: border-box;
    flex: 0 0 auto;
    min-width: 3.25rem;
    padding: 2px 0.5rem;
    overflow: hidden;
    font-family: monospace;
    line-height: normal;
    color: #777;
    text-align: right;
    white-space: pre;
    user-select: none;
    background: #f7f7f7;
    border: 1px solid #ccc;
    border-right: 0;
  }

  .page-source-line-number {
    white-space: pre;
  }

  .page-source-textarea {
    flex: 1 1 auto;
    width: 100%;
    min-width: 0;
    height: 100%;
    margin: 0;
    overflow: auto;
    overflow-wrap: normal;
    white-space: pre;
    resize: none;
  }
</style>
