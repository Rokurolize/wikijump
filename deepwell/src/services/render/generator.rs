/*
 * services/render/generator.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use std::sync::LazyLock;

pub const DEEPWELL_RENDERER_EPOCH: u32 = 55;

fn compose_compiled_generator(ftml_git_commit: &str, renderer_epoch: u32) -> String {
    format!(
        "{} v{}; ftml-git/{ftml_git_commit}; deepwell-render/v{renderer_epoch}",
        ftml::info::PKG_NAME,
        ftml::info::PKG_VERSION,
    )
}

pub(super) static COMPILED_GENERATOR: LazyLock<String> = LazyLock::new(|| {
    compose_compiled_generator(
        ftml::info::GIT_COMMIT_HASH.expect("ftml build records its full git commit"),
        DEEPWELL_RENDERER_EPOCH,
    )
});

pub(crate) fn compiled_generator_is_current(generator: &str) -> bool {
    generator == COMPILED_GENERATOR.as_str()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generator_changes_with_ftml_build_identity_and_renderer_epoch() {
        let first = compose_compiled_generator(
            "0000000000000000000000000000000000000000",
            DEEPWELL_RENDERER_EPOCH,
        );
        let different_ftml = compose_compiled_generator(
            "1111111111111111111111111111111111111111",
            DEEPWELL_RENDERER_EPOCH,
        );
        let different_epoch = compose_compiled_generator(
            "0000000000000000000000000000000000000000",
            DEEPWELL_RENDERER_EPOCH + 1,
        );

        assert_ne!(first, different_ftml);
        assert_ne!(first, different_epoch);
    }

    #[test]
    fn production_generator_incorporates_ftml_build_identity() {
        let ftml_git_commit =
            ftml::info::GIT_COMMIT_HASH.expect("ftml build records its full git commit");
        assert_eq!(ftml_git_commit.len(), 40);
        assert!(ftml_git_commit.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_eq!(
            COMPILED_GENERATOR.as_str(),
            compose_compiled_generator(ftml_git_commit, DEEPWELL_RENDERER_EPOCH),
        );
        assert!(COMPILED_GENERATOR.contains(ftml_git_commit));

        let version_only_generator = format!(
            "{} v{}; deepwell-render/v{DEEPWELL_RENDERER_EPOCH}",
            ftml::info::PKG_NAME,
            ftml::info::PKG_VERSION,
        );
        assert!(compiled_generator_is_current(&COMPILED_GENERATOR));
        assert!(!compiled_generator_is_current(&version_only_generator));
        assert!(!compiled_generator_is_current(
            "fixture-ftml; deepwell-render/v9"
        ));
    }
}
