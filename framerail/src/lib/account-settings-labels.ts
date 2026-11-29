export const accountSettingsLabelKeys = {
  heading: "account-settings.heading",
  verifyEmail: "wiki-auth-verify-email",
  emailVerified: "account-settings.email-verified",
  emailNotVerified: "account-settings.email-not-verified",
  resetPassword: "reset-password",
  passwordResetNote: "account-settings.password-reset-note",
  contacts: "contacts",
  contactsNote: "account-settings.contacts-note",
  deleteAccount: "account-settings.delete-account",
  deleteAccountWarning: "account-settings.delete-account-warning"
} as const

export type AccountSettingsLabelId = keyof typeof accountSettingsLabelKeys
export type AccountSettingsLabels = Record<AccountSettingsLabelId, string>
export type AccountSettingsCatalogue = Record<string, string | undefined>

export const accountSettingsEnglishLabels: AccountSettingsLabels = {
  heading: "Account security",
  verifyEmail: "Verify Email",
  emailVerified: "Your email address is verified.",
  emailNotVerified: "Your email address is not verified.",
  resetPassword: "Reset Password",
  passwordResetNote: "Request a password reset link if you have forgotten your password.",
  contacts: "Contacts",
  contactsNote: "Manage your contacts and contact requests.",
  deleteAccount: "Delete account",
  deleteAccountWarning:
    "Deleting your account is permanent. Your wikis will stay hosted. We will email a confirmation link to your account address. Follow it, then confirm with your password."
}

export const buildAccountSettingsLabels = (
  catalogue: AccountSettingsCatalogue = {}
): AccountSettingsLabels => {
  const resolved = {} as AccountSettingsLabels
  for (const id of Object.keys(accountSettingsLabelKeys) as AccountSettingsLabelId[]) {
    const key = accountSettingsLabelKeys[id]
    const translated = catalogue[key]
    resolved[id] =
      typeof translated === "string" && translated.trim() !== "" && translated !== key
        ? translated
        : accountSettingsEnglishLabels[id]
  }
  return resolved
}
