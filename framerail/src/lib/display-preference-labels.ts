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
  localeOrder: "user-display-locale-order.label",
  localeOrderPrimary: "user-display-locale-order.primary",
  localeOrderFallback: "user-display-locale-order.fallback",
  localeOrderMoveUp: "user-display-locale-order.move-up",
  localeOrderMoveDown: "user-display-locale-order.move-down",
  localeOrderRemove: "user-display-locale-order.remove",
  localeOrderAddLabel: "user-display-locale-order.add-label",
  localeOrderChooseLanguage: "user-display-locale-order.choose-language",
  localeOrderAdd: "user-display-locale-order.add",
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
  localeOrder: "Language order",
  localeOrderPrimary: "Primary",
  localeOrderFallback: "Fallback { $index }",
  localeOrderMoveUp: "Move { $locale } up",
  localeOrderMoveDown: "Move { $locale } down",
  localeOrderRemove: "Remove { $locale }",
  localeOrderAddLabel: "Add a display language",
  localeOrderChooseLanguage: "Choose a language",
  localeOrderAdd: "Add",
  localeLabel: "Display language",
  localeSwitch: "Switch language"
}

export const interpolateDisplayPreferenceLabel = (
  template: string,
  variables: Record<string, string | number> = {}
): string =>
  template.replace(/\{\s*\$\s*([a-zA-Z0-9_]+)\s*\}/gu, (match, name: string) =>
    Object.hasOwn(variables, name) ? String(variables[name]) : match
  )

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
