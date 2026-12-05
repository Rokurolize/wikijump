import { FALLBACK_LOCALE } from "./locales.ts"

const defaults = {
  fallbackLocale: FALLBACK_LOCALE,
  translateKeys: {
    "error": {},
    "close": {},

    "footer-powered-by": {},
    "terms-conditions": {},
    "privacy": {},
    "docs": {},
    "security": {},
    "footer-license-unless": {},

    "spinny-label.active": {},
    "spinny-label.error": {},
    "spinny-label.success": {},
    "spinny-label.warning": {},
    "message-loading": {},
    "noscript-notice": {},

    "field-required": {},
    "hold-to-show-password": {},
    "user-display-preferences.color-scheme": {},
    "user-display-preferences.color-scheme-system": {},
    "user-display-preferences.color-scheme-light": {},
    "user-display-preferences.color-scheme-dark": {},
    "user-display-preferences.font": {},
    "user-display-preferences.font-default": {},
    "user-display-preferences.font-open-dyslexic": {},
    "user-display-preferences.font-open-dyslexic-note": {},
    "chrome-locale-switcher.label": {},
    "chrome-locale-switcher.switch": {}
  },
  translateStripKeys: ["footer-license-unless"],
  page: {
    history: {
      revisionNumber: -1,
      limit: 20
    }
  }
}

export default defaults
