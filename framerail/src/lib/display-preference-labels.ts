export const displayPreferenceLabelKeys = {
  colorScheme: "user-display-preferences.color-scheme",
  colorSchemeSystem: "user-display-preferences.color-scheme-system",
  colorSchemeLight: "user-display-preferences.color-scheme-light",
  colorSchemeDark: "user-display-preferences.color-scheme-dark",
  font: "user-display-preferences.font",
  fontDefault: "user-display-preferences.font-default",
  fontOpenDyslexic: "user-display-preferences.font-open-dyslexic",
  fontOpenDyslexicNote: "user-display-preferences.font-open-dyslexic-note",
  noRedirect: "user-display-preferences.no-redirect",
  noRedirectNote: "user-display-preferences.no-redirect-note",
  desktopNotifications: "user-display-preferences.desktop-notifications",
  desktopNotificationsNote: "user-display-preferences.desktop-notifications-note",
  desktopNotificationsDenied: "user-display-preferences.desktop-notifications-denied",
  localeLabel: "chrome-locale-switcher.label",
  localeSwitch: "chrome-locale-switcher.switch"
} as const

export type DisplayPreferenceLabelId = keyof typeof displayPreferenceLabelKeys
export type DisplayPreferenceLabels = Record<DisplayPreferenceLabelId, string>
export type DisplayPreferenceCatalogue = Record<string, string | undefined>

export const displayPreferenceEnglishLabels: DisplayPreferenceLabels = {
  colorScheme: "Color scheme",
  colorSchemeSystem: "Follow system",
  colorSchemeLight: "Light",
  colorSchemeDark: "Dark",
  font: "Font",
  fontDefault: "Default",
  fontOpenDyslexic: "OpenDyslexic",
  fontOpenDyslexicNote:
    "OpenDyslexic is not bundled in this installation. If it is installed on your device it is used; otherwise a wide system sans-serif fallback is applied.",
  noRedirect: "Do not follow redirects",
  noRedirectNote:
    "Stay on pages containing a Redirect module instead of following them, as if /noredirect/true were used on every view. An explicit /noredirect option on a page still wins for that view.",
  desktopNotifications: "Desktop notifications",
  desktopNotificationsNote:
    "Show a browser desktop notification when a new private message arrives while you are on the site. This is separate from in-page toasts. Your browser will ask for permission when you turn this on.",
  desktopNotificationsDenied:
    "Desktop notifications are blocked in your browser. To use them, allow notifications for this site in your browser settings, then turn this on again.",
  localeLabel: "Display language",
  localeSwitch: "Switch language"
}

export const buildDisplayPreferenceLabels = (
  catalogue: DisplayPreferenceCatalogue = {}
): DisplayPreferenceLabels => {
  const resolved = {} as DisplayPreferenceLabels
  for (const id of Object.keys(
    displayPreferenceLabelKeys
  ) as DisplayPreferenceLabelId[]) {
    const key = displayPreferenceLabelKeys[id]
    const translated = catalogue[key]
    resolved[id] =
      typeof translated === "string" && translated.trim() !== "" && translated !== key
        ? translated
        : displayPreferenceEnglishLabels[id]
  }
  return resolved
}
