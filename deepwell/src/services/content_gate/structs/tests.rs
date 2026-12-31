/*
 * services/content_gate/structs/tests.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 *
 * This program is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
 * GNU Affero General Public License for more details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with this program. If not, see <http://www.gnu.org/licenses/>.
 */

use super::*;

#[test]
fn preference_modes_survive_storage_and_unknown_values_keep_the_gate() {
    for (mode, stored) in [
        (ContentGatePreferenceMode::ShowAlways, "show_always"),
        (ContentGatePreferenceMode::Gate, "gate"),
        (ContentGatePreferenceMode::HideAlways, "hide_always"),
    ] {
        assert_eq!(mode.as_str(), stored);
        assert_eq!(ContentGatePreferenceMode::from_db(stored), mode);
    }
    for unknown in ["", "SHOW_ALWAYS", "always"] {
        assert_eq!(
            ContentGatePreferenceMode::from_db(unknown),
            ContentGatePreferenceMode::Gate,
        );
    }
}
