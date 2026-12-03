/*
 * tls.rs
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

use crate::error::prelude::*;
use rustls::crypto::{CryptoProvider, aws_lc_rs};
use rustls::{CipherSuite, NamedGroup};

pub(crate) fn install_crypto_provider() -> Result<()> {
    let provider = aws_lc_rs::default_provider();
    if !valid_provider(&provider) {
        return Err(crypto_provider_error().into());
    }

    if provider.install_default().is_ok() {
        return Ok(());
    }

    match CryptoProvider::get_default() {
        Some(provider) if valid_provider(provider) => Ok(()),
        _ => Err(crypto_provider_error().into()),
    }
}

fn valid_provider(provider: &CryptoProvider) -> bool {
    let hybrid_first = provider.kx_groups.first().map(|group| group.name())
        == Some(NamedGroup::X25519MLKEM768);
    let classical_fallback = provider
        .kx_groups
        .iter()
        .any(|group| group.name() == NamedGroup::X25519);
    let aes256 = provider
        .cipher_suites
        .iter()
        .position(|suite| suite.suite() == CipherSuite::TLS13_AES_256_GCM_SHA384);
    let aes128 = provider
        .cipher_suites
        .iter()
        .position(|suite| suite.suite() == CipherSuite::TLS13_AES_128_GCM_SHA256);

    hybrid_first
        && classical_fallback
        && matches!((aes256, aes128), (Some(aes256), Some(aes128)) if aes256 < aes128)
}

fn crypto_provider_error() -> Error {
    Error::new(
        "failed to install rustls aws-lc-rs crypto provider",
        ErrorType::ServerSetup,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aws_lc_rs_provider_prefers_hybrid_x25519_mlkem_and_aes256() {
        assert!(valid_provider(&aws_lc_rs::default_provider()));
    }
}
