<script lang="ts">
  import { fromAction } from "svelte/attachments"
  import { refreshAll } from "$app/navigation"
  import { resolve } from "$app/paths"
  import { errorPopupState } from "$lib/layout/stores.svelte"
  import { interpolateDisplayPreferenceLabel } from "$lib/display-preference-labels"
  import { superForm } from "sveltekit-superforms"
  import { untrack } from "svelte"
  import {
    addLocalePreference,
    moveLocalePreference,
    removeLocalePreference
  } from "$lib/user-locale-order.js"

  import type { PageProps } from "./$types"

  let { data, form: actionData }: PageProps = $props()
  let savedLocales = $state(
    untrack(() => [...(data.displaySettingsForm.data.locales ?? ["en"])])
  )
  let savedSignature = $state(
    untrack(() => data.user_session?.user.forum_signature ?? "")
  )
  let savedColorScheme = $state(
    untrack(() => data.displaySettingsForm.data.colorScheme ?? "system")
  )
  let savedFontPreference = $state(
    untrack(() => data.displaySettingsForm.data.fontPreference ?? "default")
  )
  let savedNoRedirect = $state(
    untrack(() => data.displaySettingsForm.data.noRedirect ?? false)
  )
  let savedDesktopNotificationsEnabled = $state(
    untrack(() => data.displaySettingsForm.data.desktopNotificationsEnabled ?? false)
  )
  let savedNotifyForumReplies = $state(
    untrack(() => data.displaySettingsForm.data.notifyForumReplies ?? true)
  )
  let savedNotificationDisplayMode = $state(
    untrack(() => data.displaySettingsForm.data.notificationDisplayMode ?? "standard")
  )
  let desktopNotificationPermission = $state<NotificationPermission | "unsupported">(
    "default"
  )
  let localeToAdd = $state("")
  let localeOrderAnnouncement = $state("")
  let availableLocales = $derived(
    data.userInterfaceLocales.filter(({ value }) => !$form.locales.includes(value))
  )

  const localeLabel = (value: string) =>
    data.userInterfaceLocales.find(({ value: localeValue }) => localeValue === value)
      ?.label ?? `${value} (current)`

  const announceLocaleOrder = () => {
    const labels = data.displayPreferenceLabels
    localeOrderAnnouncement = `${labels.localeOrder}: ${$form.locales
      .map((value, index) =>
        index === 0
          ? `${labels.localeOrderPrimary} ${localeLabel(value)}`
          : `${interpolateDisplayPreferenceLabel(labels.localeOrderFallback, { index })} ${localeLabel(value)}`
      )
      .join(", ")}`
  }

  let passwordStatus = $state("")
  const {
    form: passwordForm,
    enhance: passwordEnhance,
    errors: passwordErrors
  } = superForm(
    untrack(() => data.passwordChangeForm),
    {
      onResult: async ({ result }) => {
        passwordStatus = ""
        if (result.type === "success" && result.data?.passwordChanged) {
          const revoked = Number(result.data.otherSessionsRevoked ?? 0)
          passwordStatus = `Password changed. ${revoked} other session${
            revoked === 1 ? " was" : "s were"
          } signed out.`
        } else if (result.type === "success" && result.data?.passwordChanged === false) {
          passwordStatus = "Password unchanged."
        } else if (result.type === "failure" && result.data?.message) {
          errorPopupState.current = {
            state: true,
            message: result.data.message,
            data: result.data
          }
        }
      }
    }
  )

  const refreshDesktopNotificationPermission = () => {
    if (typeof Notification === "undefined") {
      desktopNotificationPermission = "unsupported"
      return
    }
    desktopNotificationPermission = Notification.permission
  }

  $effect(() => {
    refreshDesktopNotificationPermission()
  })

  const handleDesktopNotificationsChange = async (event: Event) => {
    const input = event.currentTarget as HTMLInputElement
    if (!input.checked) {
      $form.desktopNotificationsEnabled = false
      return
    }
    if (typeof Notification === "undefined") {
      desktopNotificationPermission = "unsupported"
      $form.desktopNotificationsEnabled = false
      return
    }
    if (Notification.permission === "granted") {
      desktopNotificationPermission = "granted"
      $form.desktopNotificationsEnabled = true
      return
    }
    if (Notification.permission === "denied") {
      desktopNotificationPermission = "denied"
      $form.desktopNotificationsEnabled = true
      return
    }
    const permission = await Notification.requestPermission()
    desktopNotificationPermission = permission
    $form.desktopNotificationsEnabled = true
  }

  const { form, enhance } = superForm(
    untrack(() => data.displaySettingsForm),
    {
      onResult: async ({ result }) => {
        if (result.type === "success") {
          savedLocales = [...$form.locales]
          savedSignature = $form.signature
          savedColorScheme = $form.colorScheme
          savedFontPreference = $form.fontPreference
          savedNoRedirect = $form.noRedirect
          savedDesktopNotificationsEnabled = $form.desktopNotificationsEnabled
          savedNotifyForumReplies = $form.notifyForumReplies
          savedNotificationDisplayMode = $form.notificationDisplayMode
          await refreshAll()
        } else if (result.type === "failure" && result.data) {
          errorPopupState.current = {
            state: true,
            message: result.data.message,
            data: result.data
          }
        }
      }
    }
  )
</script>

<h1>{data.internationalization?.settings}</h1>

<p><a href={resolve("-/messages")}>{data.internationalization?.messages}</a></p>

<form
  id="user-settings-form"
  action="?/display"
  method="POST"
  {@attach fromAction(enhance)}
>
  <input type="hidden" name="expectedUserRevision" value={$form.expectedUserRevision} />
  <p id="user-display-locales-label">
    {data.internationalization?.["user-profile-info.locales"]}
  </p>
  <ol id="user-display-locales" aria-labelledby="user-display-locales-label">
    {#each $form.locales as localeValue, index (localeValue)}
      <li class="locale-preference">
        <input type="hidden" name="locales" value={localeValue} />
        <span>
          {index === 0
            ? data.displayPreferenceLabels.localeOrderPrimary
            : interpolateDisplayPreferenceLabel(
                data.displayPreferenceLabels.localeOrderFallback,
                { index }
              )}: {localeLabel(localeValue)}
        </span>
        <button
          class="action-button button-order clickable"
          type="button"
          aria-label={interpolateDisplayPreferenceLabel(
            data.displayPreferenceLabels.localeOrderMoveUp,
            { locale: localeLabel(localeValue) }
          )}
          disabled={index === 0}
          onclick={() => {
            $form.locales = moveLocalePreference($form.locales, localeValue, -1)
            announceLocaleOrder()
          }}
        >
          ↑
        </button>
        <button
          class="action-button button-order clickable"
          type="button"
          aria-label={interpolateDisplayPreferenceLabel(
            data.displayPreferenceLabels.localeOrderMoveDown,
            { locale: localeLabel(localeValue) }
          )}
          disabled={index === $form.locales.length - 1}
          onclick={() => {
            $form.locales = moveLocalePreference($form.locales, localeValue, 1)
            announceLocaleOrder()
          }}
        >
          ↓
        </button>
        <button
          class="action-button button-order clickable"
          type="button"
          aria-label={interpolateDisplayPreferenceLabel(
            data.displayPreferenceLabels.localeOrderRemove,
            { locale: localeLabel(localeValue) }
          )}
          disabled={$form.locales.length === 1}
          onclick={() => {
            $form.locales = removeLocalePreference($form.locales, localeValue)
            announceLocaleOrder()
          }}
        >
          ×
        </button>
      </li>
    {/each}
  </ol>
  <div class="locale-add-row">
    <label for="user-display-locale-add">
      {data.displayPreferenceLabels.localeOrderAddLabel}
    </label>
    <select id="user-display-locale-add" bind:value={localeToAdd}>
      <option value="">
        {data.displayPreferenceLabels.localeOrderChooseLanguage}
      </option>
      {#each availableLocales as locale (locale.value)}
        <option value={locale.value}>{locale.label}</option>
      {/each}
    </select>
    <button
      class="action-button button-order clickable"
      type="button"
      disabled={!localeToAdd}
      onclick={() => {
        $form.locales = addLocalePreference($form.locales, localeToAdd)
        localeToAdd = ""
        announceLocaleOrder()
      }}
    >
      {data.displayPreferenceLabels.localeOrderAdd}
    </button>
  </div>
  <p class="visually-hidden" role="status" aria-live="polite">
    {localeOrderAnnouncement}
  </p>
  <label for="user-color-scheme">{data.displayPreferenceLabels.colorScheme}</label>
  <select id="user-color-scheme" name="colorScheme" bind:value={$form.colorScheme}>
    <option value="system">{data.displayPreferenceLabels.colorSchemeSystem}</option>
    <option value="light">{data.displayPreferenceLabels.colorSchemeLight}</option>
    <option value="dark">{data.displayPreferenceLabels.colorSchemeDark}</option>
  </select>
  <label for="user-font-preference">{data.displayPreferenceLabels.font}</label>
  <select
    id="user-font-preference"
    name="fontPreference"
    aria-describedby="user-font-preference-note"
    bind:value={$form.fontPreference}
  >
    <option value="default">{data.displayPreferenceLabels.fontDefault}</option>
    <option value="open-dyslexic">
      {data.displayPreferenceLabels.fontOpenDyslexic}
    </option>
  </select>
  <p id="user-font-preference-note" class="settings-note">
    {data.displayPreferenceLabels.fontOpenDyslexicNote}
  </p>
  <label for="user-no-redirect">{data.displayPreferenceLabels.noRedirect}</label>
  <input
    id="user-no-redirect"
    name="noRedirect"
    type="checkbox"
    aria-describedby="user-no-redirect-note"
    bind:checked={$form.noRedirect}
  />
  <p id="user-no-redirect-note" class="settings-note">
    {data.displayPreferenceLabels.noRedirectNote}
  </p>
  <label for="user-desktop-notifications">
    {data.displayPreferenceLabels.desktopNotifications}
  </label>
  <input
    id="user-desktop-notifications"
    name="desktopNotificationsEnabled"
    type="checkbox"
    aria-describedby="user-desktop-notifications-note"
    bind:checked={$form.desktopNotificationsEnabled}
    onchange={handleDesktopNotificationsChange}
  />
  <p id="user-desktop-notifications-note" class="settings-note">
    {data.displayPreferenceLabels.desktopNotificationsNote}
  </p>
  {#if desktopNotificationPermission === "denied"}
    <p class="settings-note" role="status">
      {data.displayPreferenceLabels.desktopNotificationsDenied}
    </p>
  {/if}
  <label for="user-notify-forum-replies"> Forum reply notifications </label>
  <input
    id="user-notify-forum-replies"
    name="notifyForumReplies"
    type="checkbox"
    aria-describedby="user-notify-forum-replies-note"
    bind:checked={$form.notifyForumReplies}
  />
  <p id="user-notify-forum-replies-note" class="settings-note">
    Receive notifications when someone replies to your forum posts or threads.
  </p>
  <label for="user-notification-display-mode"> Message notification display </label>
  <select
    id="user-notification-display-mode"
    name="notificationDisplayMode"
    aria-describedby="user-notification-display-mode-note"
    bind:value={$form.notificationDisplayMode}
  >
    <option value="standard">Standard</option>
    <option value="subtle">Subtle (non-flashing)</option>
    <option value="badge-only">Badge only (no popups)</option>
    <option value="muted">Muted (inbox only)</option>
  </select>
  <p id="user-notification-display-mode-note" class="settings-note">
    Choose a less obtrusive message notification style if you receive many private
    messages.
  </p>
  <label for="forum-signature-source"> Forum signature </label>
  <textarea
    id="forum-signature-source"
    name="signature"
    maxlength="400"
    rows="4"
    bind:value={$form.signature}></textarea>
  <p class="settings-note">
    400 characters maximum. Only 4 lines. Wiki syntax is supported.
  </p>
  <div class="action-row user-settings-actions">
    <button
      class="action-button button-cancel clickable"
      onclick={() => {
        $form.locales = [...savedLocales]
        localeToAdd = ""
        $form.signature = savedSignature
        $form.colorScheme = savedColorScheme
        $form.fontPreference = savedFontPreference
        $form.noRedirect = savedNoRedirect
        $form.desktopNotificationsEnabled = savedDesktopNotificationsEnabled
        $form.notifyForumReplies = savedNotifyForumReplies
        $form.notificationDisplayMode = savedNotificationDisplayMode
      }}
      type="button"
    >
      {data.internationalization?.cancel}
    </button>
    <button class="action-button button-save clickable" type="submit">
      {data.internationalization?.save}
    </button>
  </div>
</form>

<h2 id="user-content-warning-heading">
  {data.internationalization?.["user-content-warning-settings"]}
</h2>
<section
  id="user-content-warning-settings"
  aria-labelledby="user-content-warning-heading"
>
  <p class="settings-note">
    {data.internationalization?.["user-content-warning-settings.note"]}
  </p>
  <form action="?/contentWarningSet" method="POST" class="content-warning-add-form">
    <label for="content-warning-tag">
      {data.internationalization?.["user-content-warning-settings.tag"]}
    </label>
    <input id="content-warning-tag" name="tag" maxlength="256" required />
    <label for="content-warning-mode">
      {data.internationalization?.["user-content-warning-settings.mode"]}
    </label>
    <select id="content-warning-mode" name="mode">
      <option value="warn">
        {data.internationalization?.["user-content-warning-settings.warn"]}
      </option>
      <option value="hide">
        {data.internationalization?.["user-content-warning-settings.hide"]}
      </option>
    </select>
    <button class="action-button button-save clickable" type="submit">
      {data.internationalization?.["user-content-warning-settings.add"]}
    </button>
  </form>
  {#if actionData?.message}
    <p role="alert">{actionData.message}</p>
  {/if}
  {#if data.contentWarningPreferences.length === 0}
    <p>{data.internationalization?.["user-content-warning-settings.empty"]}</p>
  {:else}
    <ul class="content-warning-preference-list">
      {#each data.contentWarningPreferences as preference (preference.tag)}
        <li>
          <span class="content-warning-tag">{preference.tag}</span>
          <span>
            {preference.mode === "warn"
              ? data.internationalization?.["user-content-warning-settings.warn"]
              : data.internationalization?.["user-content-warning-settings.hide"]}
          </span>
          <form action="?/contentWarningDelete" method="POST">
            <input type="hidden" name="tag" value={preference.tag} />
            <button class="action-button button-cancel clickable" type="submit">
              {data.internationalization?.["user-content-warning-settings.remove"]}
            </button>
          </form>
        </li>
      {/each}
    </ul>
  {/if}
</section>

<h2 id="user-password-heading">Change password</h2>
<form
  id="user-password-form"
  action="?/password"
  method="POST"
  aria-labelledby="user-password-heading"
  {@attach fromAction(passwordEnhance)}
>
  <label for="user-current-password">Current password</label>
  <input
    id="user-current-password"
    name="currentPassword"
    type="password"
    autocomplete="current-password"
    required
    aria-invalid={$passwordErrors.currentPassword ? "true" : undefined}
    bind:value={$passwordForm.currentPassword}
  />
  <label for="user-new-password">New password</label>
  <input
    id="user-new-password"
    name="newPassword"
    type="password"
    autocomplete="new-password"
    required
    aria-invalid={$passwordErrors.newPassword ? "true" : undefined}
    aria-describedby="user-new-password-note"
    bind:value={$passwordForm.newPassword}
  />
  <p id="user-new-password-note" class="settings-note">
    {$passwordErrors.newPassword
      ? "Password must contain at least 15 characters."
      : "At least 15 characters. Other signed-in sessions will be signed out."}
  </p>
  <label for="user-confirm-password">Confirm new password</label>
  <input
    id="user-confirm-password"
    name="confirmPassword"
    type="password"
    autocomplete="new-password"
    required
    aria-invalid={$passwordErrors.confirmPassword ? "true" : undefined}
    aria-describedby={$passwordErrors.confirmPassword
      ? "user-confirm-password-error"
      : undefined}
    bind:value={$passwordForm.confirmPassword}
  />
  {#if $passwordErrors.confirmPassword}
    <p id="user-confirm-password-error" class="settings-note">
      The new passwords do not match.
    </p>
  {/if}
  <p role="status" aria-live="polite">{passwordStatus}</p>
  <div class="action-row user-password-actions">
    <button class="action-button button-save clickable" type="submit">
      Change password
    </button>
  </div>
</form>

<h2 id="user-account-security-heading">{data.accountSettingsLabels.heading}</h2>
<section id="user-account-entry-points" aria-labelledby="user-account-security-heading">
  <section id="user-email-verification-entry" class="account-entry">
    <h3>{data.accountSettingsLabels.verifyEmail}</h3>
    <p class="settings-note" id="user-email-verification-state">
      {data.emailVerified
        ? data.accountSettingsLabels.emailVerified
        : data.accountSettingsLabels.emailNotVerified}
    </p>
    <a id="user-email-verification-link" href={resolve("-/verify-email")}>
      {data.accountSettingsLabels.verifyEmail}
    </a>
  </section>
  <section id="user-contacts-entry" class="account-entry">
    <h3>{data.accountSettingsLabels.contacts}</h3>
    <p class="settings-note">{data.accountSettingsLabels.contactsNote}</p>
    <a id="user-contacts-link" href={resolve("-/contacts")}>
      {data.accountSettingsLabels.contacts}
    </a>
  </section>
  <section id="user-password-reset-entry" class="account-entry">
    <h3>{data.accountSettingsLabels.resetPassword}</h3>
    <p class="settings-note">{data.accountSettingsLabels.passwordResetNote}</p>
    <a id="user-password-reset-link" href={resolve("-/forgot")}>
      {data.accountSettingsLabels.resetPassword}
    </a>
  </section>
  <section id="user-delete-account-entry" class="account-entry">
    <h3>{data.accountSettingsLabels.deleteAccount}</h3>
    <p class="settings-note" id="user-delete-account-warning">
      {data.accountSettingsLabels.deleteAccountWarning}
    </p>
    <a id="user-delete-account-link" href={resolve("-/delete-account")}>
      {data.accountSettingsLabels.deleteAccount}
    </a>
  </section>
</section>

<style lang="scss">
  #user-account-entry-points {
    display: grid;
    gap: 1rem;
    max-width: 40rem;
  }

  .account-entry h3 {
    margin: 0;
  }

  .account-entry p {
    margin: 0.25rem 0;
  }

  #user-settings-form,
  #user-password-form,
  #user-content-warning-settings {
    display: grid;
    gap: 0.75rem;
    max-width: 40rem;
  }

  #forum-signature-source {
    min-height: 7rem;
  }

  .user-settings-actions,
  .user-password-actions {
    display: flex;
    gap: 0.5rem;
  }

  #user-display-locales {
    display: grid;
    gap: 0.5rem;
    padding-inline-start: 1.75rem;
    margin: 0;
    list-style: decimal;
  }

  .locale-preference,
  .locale-add-row {
    display: flex;
    gap: 0.5rem;
    align-items: center;
  }

  .locale-preference span {
    flex: 1;
  }

  .content-warning-add-form,
  .content-warning-preference-list li {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    align-items: center;
  }

  .content-warning-preference-list {
    display: grid;
    gap: 0.5rem;
    padding: 0;
    margin: 0;
    list-style: none;
  }

  .content-warning-tag {
    font-weight: bold;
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
</style>
