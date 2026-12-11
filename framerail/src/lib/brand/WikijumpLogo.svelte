<script lang="ts">
  import { WIKIJUMP_BRAND } from "./tokens"

  let {
    size = 40,
    showWordmark = true,
    label = WIKIJUMP_BRAND.copy.logoAlt
  }: {
    size?: number
    showWordmark?: boolean
    label?: string
  } = $props()
</script>

<span class="wj-brand-lockup">
  <svg
    class="wj-brand-mark"
    viewBox="0 0 64 64"
    width={size}
    height={size}
    aria-hidden={showWordmark ? "true" : undefined}
    role={showWordmark ? undefined : "img"}
    aria-label={showWordmark ? undefined : label}
    focusable="false"
  >
    <rect
      x="4"
      y="4"
      width="56"
      height="56"
      rx="14"
      fill="var(--wj-brand-primary, #0068b5)"
    />
    <path
      d="M16 40L24 22L32 34L40 18L48 40"
      fill="none"
      stroke="var(--wj-brand-ink-inverse, #ffffff)"
      stroke-width="5"
      stroke-linecap="round"
      stroke-linejoin="round"
    />
    <path
      d="M35 18H44V27"
      fill="none"
      stroke="var(--wj-brand-primary-bright, #19a9ff)"
      stroke-width="4.5"
      stroke-linecap="round"
      stroke-linejoin="round"
    />
    <line
      x1="16"
      y1="47"
      x2="48"
      y2="47"
      stroke="var(--wj-brand-primary-bright, #19a9ff)"
      stroke-width="3.5"
      stroke-linecap="round"
    />
  </svg>
  {#if showWordmark}
    <span class="wj-brand-wordmark-text">{WIKIJUMP_BRAND.copy.name}</span>
  {/if}
</span>

<style lang="scss">
  .wj-brand-lockup {
    display: inline-flex;
    gap: 0.55rem;
    align-items: center;
  }

  .wj-brand-mark {
    display: block;
    flex: 0 0 auto;
  }

  .wj-brand-wordmark-text {
    line-height: 1;
  }
</style>
