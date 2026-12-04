import {
  loadUserSettings,
  userContentWarningTagDeleteAction,
  userContentWarningTagSetAction,
  userDisplaySettingsAction,
  userLocaleSwitchAction,
  userPasswordChangeAction
} from "$lib/server/load/user-settings"

export async function load({ parent, locals }) {
  return loadUserSettings(parent, locals)
}

export const actions = {
  contentWarningSet: userContentWarningTagSetAction,
  contentWarningDelete: userContentWarningTagDeleteAction,
  display: userDisplaySettingsAction,
  locale: userLocaleSwitchAction,
  password: userPasswordChangeAction
}
