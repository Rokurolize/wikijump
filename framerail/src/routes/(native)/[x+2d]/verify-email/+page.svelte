<script lang="ts">
  import { fromAction } from "svelte/attachments"
  import { errorPopupState } from "$lib/layout/stores.svelte"
  import { superForm } from "sveltekit-superforms"
  import { untrack } from "svelte"

  import type { PageProps } from "./$types"

  let { data, form: actionData }: PageProps = $props()

  let sent = $derived(actionData?.sent === true)
  let recoverySent = $derived(actionData?.recoverySent === true)

  type ActionFailureData = {
    message?: string | null
    data?: unknown
  }

  const onResult = async ({
    result
  }: {
    result: { type: string; data?: ActionFailureData }
  }) => {
    if (result.type === "failure" && result.data) {
      errorPopupState.current = {
        state: true,
        message: result.data.message ?? null,
        data: result.data.data
      }
    }
  }

  const { form, enhance } = superForm(
    untrack(() => data.verifyForm),
    { onResult }
  )
  const { form: recoveryForm, enhance: recoveryEnhance } = superForm(
    untrack(() => data.recoveryForm),
    { onResult }
  )
</script>

<h1>{data.internationalization?.["wiki-auth-verify-email"]}</h1>
<p class="auth-notice">{data.internationalization?.["wiki-auth-verify-email.intro"]}</p>
{#if recoverySent}
  <p role="status" class="auth-notice">
    {data.internationalization?.["wiki-auth-verify-email.recovery-sent"]}
  </p>
{:else if sent}
  <p role="status" class="auth-notice">
    {data.internationalization?.["wiki-auth-verify-email.email-sent"]}
  </p>
{:else}
  <form
    id="verify-email"
    class="login-form"
    method="POST"
    action="?/issue"
    {@attach fromAction(enhance)}
  >
    <label class="visually-hidden" for="verify-email-address">
      {data.internationalization?.email}
    </label>
    <input
      id="verify-email-address"
      name="email"
      class="auth-name-or-email"
      autocomplete="email"
      placeholder={data.internationalization?.email}
      type="email"
      bind:value={$form.email}
    />
    <div class="action-row auth-actions">
      <button class="action-button auth-button button-login clickable" type="submit">
        {data.internationalization?.["wiki-auth-verify-email.resend-email"] ??
          data.internationalization?.send}
      </button>
    </div>
  </form>

  <h2>{data.internationalization?.["wiki-auth-verify-email.recovery"]}</h2>
  <p class="auth-notice">
    {data.internationalization?.["wiki-auth-verify-email.recovery-intro"]}
  </p>
  <form
    id="recover-email"
    class="login-form"
    method="POST"
    action="?/recover"
    {@attach fromAction(recoveryEnhance)}
  >
    <label class="visually-hidden" for="recover-email-username">
      {data.internationalization?.username}
    </label>
    <input
      id="recover-email-username"
      name="username"
      class="auth-name-or-email"
      autocomplete="username"
      placeholder={data.internationalization?.username}
      type="text"
      bind:value={$recoveryForm.username}
    />
    <label class="visually-hidden" for="recover-email-password">
      {data.internationalization?.password}
    </label>
    <input
      id="recover-email-password"
      name="password"
      class="auth-password"
      autocomplete="current-password"
      placeholder={data.internationalization?.password}
      type="password"
      bind:value={$recoveryForm.password}
    />
    <label class="visually-hidden" for="recover-email-address">
      {data.internationalization?.email}
    </label>
    <input
      id="recover-email-address"
      name="email"
      class="auth-name-or-email"
      autocomplete="email"
      placeholder={data.internationalization?.email}
      type="email"
      bind:value={$recoveryForm.email}
    />
    <div class="action-row auth-actions">
      <button class="action-button auth-button button-login clickable" type="submit">
        {data.internationalization?.["wiki-auth-verify-email.correct-email"] ??
          data.internationalization?.send}
      </button>
    </div>
  </form>
{/if}

<style lang="scss">
  .login-form {
    display: flex;
    flex-direction: column;
    gap: 1em;
    align-items: center;
    justify-content: center;

    .action-row {
      justify-content: center;
    }

    .visually-hidden {
      position: absolute;
      width: 1px;
      height: 1px;
      padding: 0;
      margin: -1px;
      overflow: hidden;
      white-space: nowrap;
      border: 0;
      clip: rect(0, 0, 0, 0);
    }
  }

  .auth-notice {
    text-align: center;
  }
</style>
