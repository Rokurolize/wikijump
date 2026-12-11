<script lang="ts">
  let {
    siteKey,
    fieldName = "h-captcha-response",
    token = $bindable("")
  }: {
    siteKey: string
    fieldName?: string
    token?: string
  } = $props()
</script>

{#if siteKey.trim().length > 0}
  <div class="wj-hcaptcha-container" data-provider="hcaptcha">
    <div class="h-captcha" data-sitekey={siteKey}></div>
    <input type="hidden" name={fieldName} value={token} />
  </div>
{/if}
