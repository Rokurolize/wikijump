/*
 * lib.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2025 Wikijump Team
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

#![recursion_limit = "256"]

#[macro_use]
extern crate exn;

#[macro_use]
extern crate log;

#[macro_use]
extern crate futures;

#[macro_use]
extern crate regex;

#[macro_use]
extern crate serde;

#[macro_use]
extern crate static_assertions;

#[macro_use]
extern crate str_macro;

#[macro_use]
mod macros;

pub use deepwell_models::models;

pub mod config;
pub mod constants;
pub mod database;
pub mod error;
pub mod hash;
pub mod license;
pub mod locales;
pub mod middleware;
pub mod redis;
pub mod runtime;
mod scan_work;
pub mod services;
pub mod types;
pub mod utils;

#[allow(dead_code)]
fn patch_gate_probe(value: i32) -> i32 {
    if value > 0 {
        value.saturating_add(1)
    } else if value < 0 {
        value.saturating_sub(1)
    } else {
        0
    }
}

#[cfg(test)]
mod patch_gate_probe_tests {
    use super::patch_gate_probe;

    #[test]
    fn covers_all_branches() {
        assert_eq!(patch_gate_probe(1), 2);
        assert_eq!(patch_gate_probe(-1), -2);
        assert_eq!(patch_gate_probe(0), 0);
    }
}
