<script lang="ts">
  import { fromAction } from "svelte/attachments"
  import { goto } from "$app/navigation"
  import { resolve } from "$app/paths"
  import { errorPopupState } from "$lib/layout/stores.svelte"
  import { authCancelDestination } from "$lib/auth-cancel.js"
  import { untrack } from "svelte"
  import { superForm } from "sveltekit-superforms"

  import type { PageProps } from "./$types"

  let { data, form: actionData }: PageProps = $props()

  let enhancedRegistrationSucceeded = $state(false)
  let isRegistered = $derived(
    actionData?.isRegistered === true || enhancedRegistrationSucceeded
  )
  type RegistrationChallengeView = {
    token: string
    operation: "add" | "subtract" | "multiply"
    left_operand: number
    right_operand: number
    expires_at: string
  }

  let currentChallenge = $derived(
    ((
      actionData as
        { registrationChallenge?: RegistrationChallengeView | null } | undefined
    )?.registrationChallenge ??
      data.registrationChallenge) as RegistrationChallengeView | null
  )
  let registrationFailed = $derived(
    (actionData as { registrationFailed?: boolean } | undefined)?.registrationFailed ===
      true
  )

  function challengeOperationSymbol(operation: "add" | "subtract" | "multiply") {
    switch (operation) {
      case "add":
        return "+"
      case "subtract":
        return "−"
      case "multiply":
        return "×"
    }
  }

  const cancelRegistration = async () => {
    await goto(resolve(authCancelDestination()), { replace: true })
  }

  const initialRegisterForm = untrack(
    () =>
      (actionData as { form?: typeof data.registerForm } | null)?.form ??
      data.registerForm
  )
  const { form, enhance, errors } = superForm(initialRegisterForm, {
    invalidateAll: false,
    resetForm: false,
    onResult: async ({ result, cancel }) => {
      if (result.type === "success" && result.data?.isRegistered) {
        enhancedRegistrationSucceeded = true
        cancel()
        return
      }

      if (result.type === "failure" && result.data?.message) {
        errorPopupState.current = {
          state: true,
          message: result.data?.message,
          data: result.data?.data
        }
      }
    }
  })
</script>

{#if data.registrationMode === "closed"}
  <p role="status" class="register-disabled">
    {data.internationalization?.["register.disabled-notice"]}
  </p>
{:else if isRegistered}
  <p role="status" class="register-success">
    {data.internationalization?.["register.toast"]}
    {data.internationalization?.["wiki-auth-verify-email.intro"]}
    <a href={resolve("-/verify-email")}>
      {data.internationalization?.["wiki-auth-verify-email.resend-email"]}
    </a>
    <a href={resolve("-/login")}>{data.internationalization?.login}</a>
  </p>
  <div class="register-account-scope-notice" data-testid="register-account-scope-notice">
    <p>
      You now have a Wikijump account, which does not automatically make you a member of
      individual wikis. After signing in, join each site you want to participate in.
    </p>
    <p>
      <!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- site join page on current wiki -->
      <a href="/system:join">Join this site</a>
    </p>
  </div>
{:else}
  <form
    id="register"
    class="register-form"
    action="?/register"
    method="POST"
    {@attach fromAction(enhance)}
  >
    <label for="username">
      {data.internationalization?.["username"]}
    </label>
    <div class="input-container">
      <input
        id="username"
        name="username"
        class="username"
        autocomplete="username"
        placeholder={data.internationalization?.["username.placeholder"]}
        required
        type="text"
        bind:value={$form.username}
      />
      <p class="description">{data.internationalization?.["username.info"]}</p>
    </div>

    <label for="email">
      {data.internationalization?.["email"]}
    </label>
    <div class="input-container">
      <input
        id="email"
        name="email"
        class="email"
        autocomplete="email"
        placeholder={data.internationalization?.["email.placeholder"]}
        required
        type="text"
        bind:value={$form.email}
      />
      <p class="description">{data.internationalization?.["email.info"]}</p>
      {#if $errors.email}
        <p class="error">{data.internationalization?.["error-form.email-invalid"]}</p>
      {/if}
    </div>

    <label for="password">
      {data.internationalization?.["password"]}
    </label>
    <div class="input-container">
      <input
        id="password"
        name="password"
        class="auth-password"
        autocomplete="new-password"
        aria-invalid={$errors.password ? "true" : undefined}
        aria-describedby={$errors.password ? "register-password-error" : undefined}
        placeholder={data.internationalization?.["password.placeholder"]}
        required
        type="password"
        bind:value={$form.password}
      />
      {#if $errors.password}
        <p id="register-password-error" class="error">
          {data.internationalization?.["error-form.password-too-short"]}
        </p>
      {/if}
    </div>

    <label for="confirm-password">
      {data.internationalization?.["confirm-password"]}
    </label>
    <div class="input-container">
      <input
        id="confirm-password"
        name="confirmPassword"
        class="confirm-password"
        autocomplete="new-password"
        aria-invalid={$errors.confirmPassword ? "true" : undefined}
        aria-describedby={$errors.confirmPassword
          ? "register-confirm-password-error"
          : undefined}
        placeholder={data.internationalization?.["password.placeholder"]}
        required
        type="password"
        bind:value={$form.confirmPassword}
      />
      {#if $errors.confirmPassword}
        <p id="register-confirm-password-error" class="error">
          {data.internationalization?.["error-form.password-mismatch"]}
        </p>
      {/if}
    </div>

    <label for="locale">
      {data.internationalization?.["dashboard-account.language"]}
    </label>
    <div class="input-container">
      <select id="locale" name="locale" multiple required bind:value={$form.locale}>
        {#each data.userInterfaceLocales as locale (locale.value)}
          <option value={locale.value}>{locale.label}</option>
        {/each}
      </select>
    </div>

    {#if data.registrationMode === "passcode"}
      <label for="passcode">{data.internationalization?.["register.passcode"]}</label>
      <div class="input-container">
        <input
          id="passcode"
          name="passcode"
          class="register-passcode"
          autocomplete="one-time-code"
          required
          type="text"
          bind:value={$form.passcode}
        />
        <p class="description">{data.internationalization?.["register.passcode-info"]}</p>
      </div>
    {/if}

    {#if currentChallenge}
      <label for="register-challenge-response">
        {data.internationalization?.["register.challenge"]}
      </label>
      <div class="input-container register-challenge">
        {#key currentChallenge.token}
          <input type="hidden" name="challengeToken" value={currentChallenge.token} />
        {/key}
        <p class="challenge-prompt" id="register-challenge-prompt">
          {data.internationalization?.["register.challenge-instruction"]}
          <strong>
            {currentChallenge.left_operand}
            {challengeOperationSymbol(currentChallenge.operation)}
            {currentChallenge.right_operand}
          </strong>
        </p>
        <input
          id="register-challenge-response"
          name="challengeResponse"
          class="register-challenge-response"
          autocomplete="off"
          inputmode="numeric"
          pattern="-?[0-9]+"
          aria-describedby={registrationFailed
            ? "register-challenge-prompt register-challenge-failure"
            : "register-challenge-prompt"}
          placeholder={data.internationalization?.["register.challenge-placeholder"]}
          required
          type="text"
          bind:value={$form.challengeResponse}
        />
        {#if registrationFailed}
          <p
            id="register-challenge-failure"
            class="error"
            role="status"
            aria-live="polite"
          >
            {data.internationalization?.["register.failure-retry"]}
          </p>
        {/if}
      </div>
    {/if}

    <div class="register-honeypot" aria-hidden="true">
      <label for="register-leave-blank">Please leave this checkbox blank</label>
      <input
        id="register-leave-blank"
        name="leaveBlank"
        type="checkbox"
        tabindex="-1"
        autocomplete="off"
      />
    </div>

    <p class="register-legal" id="register-legal-notice">
      {data.internationalization?.["register.legal-notice"]}<a
        class="register-legal-link"
        href={data.legalDestinations.termsOfService}
        rel="external"
      >
        {data.internationalization?.["register.legal-terms"]}
      </a>{data.internationalization?.["register.legal-conjunction"]}<a
        class="register-legal-link"
        href={data.legalDestinations.privacyPolicy}
        rel="external"
      >
        {data.internationalization?.["register.legal-privacy"]}
      </a>{data.internationalization?.["register.legal-suffix"]}
    </p>

    <div class="action-row auth-actions">
      <button
        class="action-button auth-button button-cancel clickable"
        onclick={cancelRegistration}
        type="button"
      >
        {data.internationalization?.cancel}
      </button>
      <button
        class="action-button auth-button button-create clickable"
        aria-describedby="register-legal-notice"
        type="submit"
      >
        {data.internationalization?.["create-account"]}
      </button>
      {#if currentChallenge}
        <button
          id="register-challenge-reload"
          class="action-button auth-button clickable challenge-reload"
          type="submit"
          formaction="?/reloadChallenge"
          formnovalidate
        >
          {data.internationalization?.["register.challenge-reload"]}
        </button>
      {/if}
    </div>
  </form>
{/if}

<style lang="scss">
  .register-form {
    display: grid;
    grid-template-columns: auto auto;

    gap: 1rem;
    justify-content: center;

    .input-container {
      display: flex;
      flex-direction: column;
      gap: 0.25rem;
      p {
        margin: 0;
        font-size: 0.8rem;
        &.description {
          color: #666;
        }
        &.error {
          color: red;
        }
      }
    }

    .register-honeypot {
      position: absolute;
      top: auto;
      left: -10000px;
      width: 1px;
      height: 1px;
      overflow: hidden;
    }

    .register-legal {
      grid-column: span 2;
      margin: 0;
      font-size: 0.8rem;
      color: #666;
      text-align: center;

      .register-legal-link {
        color: inherit;
        text-decoration: underline;
      }
    }

    .action-row {
      grid-column: span 2;
      justify-self: center;
    }

    @media (max-width: 600px) {
      grid-template-columns: minmax(0, 1fr);

      .input-container {
        min-width: 0;
      }

      .action-row,
      .register-legal {
        grid-column: auto;
      }

      .register-legal {
        text-align: start;
      }
    }
  }
</style>
