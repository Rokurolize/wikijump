<script lang="ts">
  import type { WikitextSyntaxDiagnostic } from "$lib/wikidot/wikitext-syntax-diagnostics"
  import {
    describeWikitextIssue,
    wikitextInterfaceText,
    wikitextLineAt,
    type WikitextMessageLocale
  } from "$lib/wikidot/wikitext-syntax-messages"

  let {
    heading,
    problems,
    source,
    locale,
    onJump,
    onFix
  }: {
    heading: string
    problems: readonly WikitextSyntaxDiagnostic[]
    source: string
    locale: WikitextMessageLocale
    onJump: (problem: WikitextSyntaxDiagnostic) => void
    onFix: (problem: WikitextSyntaxDiagnostic) => void
  } = $props()

  const MAX_LISTED = 5
  const text = $derived(wikitextInterfaceText(locale))
  const listed = $derived(
    problems.slice(0, MAX_LISTED).map((problem) => ({
      problem,
      line: wikitextLineAt(source, problem.from),
      ...describeWikitextIssue(problem, source, locale)
    }))
  )
</script>

<section class="wikitext-problems" aria-label={heading}>
  <p class="wikitext-problems-heading" role="status">{heading}</p>
  <ul>
    {#each listed as { problem, line, title, help } (problem)}
      <li
        class={[
          "wikitext-problem",
          { "wikitext-problem-hint": problem.severity !== "error" }
        ]}
      >
        <button
          type="button"
          class="wikitext-problem-jump"
          onclick={() => onJump(problem)}
        >
          {text.line(line)}
        </button>
        <span class="wikitext-problem-text">
          <strong>{title}</strong>
          {help}
        </span>
        {#if problem.fix}
          <button
            type="button"
            class="wikitext-problem-fix"
            onclick={() => onFix(problem)}
          >
            {text.fix}
          </button>
        {/if}
      </li>
    {/each}
  </ul>
</section>

<style>
  .wikitext-problems {
    padding: 0.5rem 0.75rem;
    margin-block: 0.35rem 0;
    font-size: 0.88em;
    line-height: 1.5;
    color: var(--col-text, rgb(20, 20, 20));
    background: var(--col-background-dim, rgb(255, 255, 255));
    border: 1px solid var(--col-border, rgb(180, 180, 180));
  }

  .wikitext-problems-heading {
    margin: 0 0 0.35rem;
    font-weight: 700;
  }

  ul {
    padding: 0;
    margin: 0;
    list-style: none;
  }

  .wikitext-problem {
    display: flex;
    gap: 0.6rem;
    align-items: baseline;
    padding: 0.3rem 0 0.3rem 0.6rem;
    border-inline-start: 4px solid rgb(200, 45, 45);
  }

  .wikitext-problem + .wikitext-problem {
    margin-block-start: 0.35rem;
  }

  .wikitext-problem-hint {
    border-inline-start-color: rgb(215, 150, 20);
  }

  .wikitext-problem-text {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .wikitext-problem strong {
    display: block;
  }

  .wikitext-problem button {
    flex: none;
    font: inherit;
    cursor: pointer;
  }

  .wikitext-problem-jump {
    padding: 0;
    color: rgb(42, 100, 170);
    text-decoration: underline;
    background: none;
    border: 0;
  }

  @media (width <= 480px), (pointer: coarse) {
    .wikitext-problem button {
      min-width: 2.75rem;
      min-height: 2.75rem;
    }
  }
</style>
