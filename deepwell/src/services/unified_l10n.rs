/*
 * services/unified_l10n.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Canonical cross-stack localization message keys replacing legacy English
/// string keys (`OZONE.loc.messages`) across Deepwell and Framerail.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
pub enum MessageKey {
    CloseWindowPrompt,
    SavePageAction,
    CancelAction,
    ConfirmDeleteTitle,
    StatusOperational,
    StatusDegraded,
    StatusOutage,
    SpellcheckAddWord,
    SheafTogglePreview,
}

impl MessageKey {
    pub const ALL: &'static [Self] = &[
        Self::CloseWindowPrompt,
        Self::SavePageAction,
        Self::CancelAction,
        Self::ConfirmDeleteTitle,
        Self::StatusOperational,
        Self::StatusDegraded,
        Self::StatusOutage,
        Self::SpellcheckAddWord,
        Self::SheafTogglePreview,
    ];

    pub fn fluent_id(self) -> &'static str {
        match self {
            Self::CloseWindowPrompt => "close-window-prompt",
            Self::SavePageAction => "save-page-action",
            Self::CancelAction => "cancel-action",
            Self::ConfirmDeleteTitle => "confirm-delete-title",
            Self::StatusOperational => "status-operational",
            Self::StatusDegraded => "status-degraded",
            Self::StatusOutage => "status-outage",
            Self::SpellcheckAddWord => "spellcheck-add-word",
            Self::SheafTogglePreview => "sheaf-toggle-preview",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct UnifiedMessageCatalog {
    default_locale: String,
    bundles: BTreeMap<String, BTreeMap<String, String>>,
}

impl UnifiedMessageCatalog {
    pub fn new(default_locale: impl Into<String>) -> Self {
        Self {
            default_locale: default_locale.into(),
            bundles: BTreeMap::new(),
        }
    }

    pub fn with_core_defaults() -> Self {
        let mut catalog = Self::new("en");
        for (key, value) in [
            (MessageKey::CloseWindowPrompt, "Close window"),
            (MessageKey::SavePageAction, "Save"),
            (MessageKey::CancelAction, "Cancel"),
            (MessageKey::ConfirmDeleteTitle, "Confirm deletion"),
            (MessageKey::StatusOperational, "Operational"),
            (MessageKey::StatusDegraded, "Degraded performance"),
            (MessageKey::StatusOutage, "Service outage"),
            (MessageKey::SpellcheckAddWord, "Add to personal dictionary"),
            (MessageKey::SheafTogglePreview, "Toggle preview"),
        ] {
            catalog.register("en", key, value);
        }
        catalog.register("pl", MessageKey::CloseWindowPrompt, "Zamknij okno");
        catalog.register("ja", MessageKey::CloseWindowPrompt, "ウィンドウを閉じる");
        catalog
    }

    pub fn register(&mut self, locale: &str, key: MessageKey, value: impl Into<String>) {
        self.bundles
            .entry(locale.to_ascii_lowercase())
            .or_default()
            .insert(key.fluent_id().to_owned(), value.into());
    }

    /// Resolves a constant message key across preferred locales with
    /// deterministic fallback to the default locale (`en`).
    pub fn resolve(&self, preferred_locales: &[&str], key: MessageKey) -> Option<&str> {
        let id = key.fluent_id();
        for locale in preferred_locales {
            let normalized = locale.to_ascii_lowercase();
            if let Some(msg) = self.bundles.get(&normalized).and_then(|b| b.get(id)) {
                return Some(msg.as_str());
            }
            if let Some((lang, _)) = normalized.split_once('-')
                && let Some(msg) = self.bundles.get(lang).and_then(|b| b.get(id))
            {
                return Some(msg.as_str());
            }
        }
        self.bundles
            .get(&self.default_locale)
            .and_then(|b| b.get(id))
            .map(String::as_str)
    }

    /// Validates that no registered translation contains legacy untranslated
    /// developer placeholder prefixes.
    pub fn find_untranslated_markers(&self) -> Vec<(String, String)> {
        const SHORT_PREFIX: &str = concat!("UT", ":");
        const LONG_PREFIX: &str = concat!("UNTRANSLATED", ":");
        let mut hits = Vec::new();
        for (locale, entries) in &self.bundles {
            for (key, val) in entries {
                let trimmed = val.trim_start();
                if trimmed.starts_with(SHORT_PREFIX) || trimmed.starts_with(LONG_PREFIX) {
                    hits.push((locale.clone(), key.clone()));
                }
            }
        }
        hits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_preferred_locale_and_falls_back_to_english() {
        let catalog = UnifiedMessageCatalog::with_core_defaults();
        assert_eq!(
            catalog.resolve(&["pl-PL", "en"], MessageKey::CloseWindowPrompt),
            Some("Zamknij okno")
        );
        assert_eq!(
            catalog.resolve(&["fr-FR"], MessageKey::SavePageAction),
            Some("Save")
        );
        assert!(catalog.find_untranslated_markers().is_empty());
    }

    #[test]
    fn detects_untranslated_placeholder_markers() {
        let mut catalog = UnifiedMessageCatalog::with_core_defaults();
        catalog.register("de", MessageKey::CancelAction, concat!("UT", ": Cancel"));
        let hits = catalog.find_untranslated_markers();
        assert_eq!(hits, vec![("de".to_owned(), "cancel-action".to_owned())]);
    }
}
