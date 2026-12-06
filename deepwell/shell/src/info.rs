/*
 * info.rs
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

mod build {
    include!(concat!(env!("OUT_DIR"), "/built.rs"));
}

use std::sync::LazyLock;
use time::OffsetDateTime;
use time::format_description::well_known::{Rfc2822, Rfc3339};

/// The full `cargo --version` line of the cargo that built this
/// binary, captured by build.rs (WJ-1279).
pub const CARGO_VERSION: &str = env!("DEEPWELL_CARGO_VERSION");

pub use self::build::{
    BUILT_TIME_UTC as BUILT_TIME_UTC_STR, CFG_ENDIAN, NUM_JOBS, PKG_AUTHORS,
    PKG_DESCRIPTION, PKG_LICENSE, PKG_NAME, PKG_REPOSITORY, PKG_VERSION, RUSTC_VERSION,
    TARGET,
};

fn deployment_build_time_file(path: &std::path::Path) -> Option<OffsetDateTime> {
    let built = std::fs::read_to_string(path).ok()?;
    OffsetDateTime::parse(built.trim(), &Rfc3339).ok()
}

pub static BUILT_TIME_UTC: LazyLock<OffsetDateTime> = LazyLock::new(|| {
    if let Some(built) =
        deployment_build_time_file(std::path::Path::new("/etc/wikijump-build-time"))
    {
        return built;
    }

    OffsetDateTime::parse(BUILT_TIME_UTC_STR, &Rfc2822)
        .expect("Unable to parse built time string")
});

pub static BUILT_TIME_UTC_FORMATTED: LazyLock<String> = LazyLock::new(|| {
    BUILT_TIME_UTC
        .format(&Rfc2822)
        .expect("Unable to format built time")
});

fn deployment_build_jobs_file(path: &std::path::Path) -> Option<u32> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

pub static BUILD_JOBS: LazyLock<u32> = LazyLock::new(|| {
    deployment_build_jobs_file(std::path::Path::new("/etc/wikijump-build-jobs"))
        .unwrap_or(NUM_JOBS)
});

pub static VERSION_INFO: LazyLock<String> = LazyLock::new(|| {
    let mut version = format!("v{PKG_VERSION}");

    if let Some(commit_hash) = GIT_COMMIT_HASH_SHORT.as_deref() {
        str_write!(&mut version, " [{commit_hash}]");
    }

    version
});

pub static COMPILE_INFO: LazyLock<String> = LazyLock::new(|| {
    let mut info = str!("Compile info:\n");
    str_writeln!(&mut info, "* on {}", *BUILT_TIME_UTC_FORMATTED);
    str_writeln!(&mut info, "* by {RUSTC_VERSION}");
    str_writeln!(&mut info, "* for {TARGET}");
    str_writeln!(&mut info, "* across {} threads", *BUILD_JOBS);
    info
});

pub static VERSION: LazyLock<String> =
    LazyLock::new(|| format!("{PKG_NAME} {}", *VERSION_INFO));

pub static FULL_VERSION: LazyLock<String> =
    LazyLock::new(|| format!("{}\n\n{}", *VERSION, *COMPILE_INFO));

fn deployment_git_commit_file(path: &std::path::Path) -> Option<String> {
    let commit = std::fs::read_to_string(path).ok()?;
    let commit = commit.trim();
    if commit.is_empty() {
        None
    } else {
        Some(commit.to_owned())
    }
}

/// The git commit this deployment was built from. Production images carry it
/// in `/etc/wikijump-git-commit` because Docker build contexts exclude the .git
/// directory; build.rs reads it from the `git` executable otherwise (WJ-1279).
pub static GIT_COMMIT: LazyLock<Option<String>> = LazyLock::new(|| {
    if let Some(commit) =
        deployment_git_commit_file(std::path::Path::new("/etc/wikijump-git-commit"))
    {
        return Some(commit);
    }

    let commit = env!("DEEPWELL_GIT_COMMIT");
    if commit.is_empty() {
        None
    } else {
        Some(commit.to_owned())
    }
});

/// The FTML commit this binary pins, read from Cargo.lock by build.rs.
pub const FTML_COMMIT: &str = env!("DEEPWELL_FTML_COMMIT");

pub static GIT_COMMIT_HASH_SHORT: LazyLock<Option<String>> = LazyLock::new(|| {
    GIT_COMMIT
        .as_deref()
        .map(|commit| commit.chars().take(8).collect())
});

pub static HOSTNAME: LazyLock<String> = LazyLock::new(|| {
    // According to the gethostname(3p) man page,
    // there don't seem to be any errors possible.
    //
    // However it is possible that converting from
    // OsStr can fail.
    hostname::get()
        .expect("Unable to get hostname")
        .into_string()
        .expect("Unable to convert to UTF-8 string")
});

#[test]
fn info() {
    assert!(VERSION.starts_with(PKG_NAME));
    assert!(VERSION.ends_with(&*VERSION_INFO));

    if let Some(hash) = GIT_COMMIT_HASH_SHORT.as_deref() {
        assert_eq!(hash.len(), 8);
    }
}

#[test]
fn deployment_commit_file() {
    let path = std::env::temp_dir()
        .join(format!("deepwell-deployment-commit-{}", std::process::id(),));
    std::fs::write(&path, b"0123456789abcdef\n").expect("write commit fixture");
    assert_eq!(
        deployment_git_commit_file(&path),
        Some("0123456789abcdef".to_owned()),
    );
    std::fs::remove_file(&path).expect("remove commit fixture");
    assert_eq!(deployment_git_commit_file(&path), None);
}

#[test]
fn deployment_build_time_file_reads_fixture() {
    let path = std::env::temp_dir().join(format!(
        "deepwell-deployment-build-time-{}",
        std::process::id(),
    ));
    std::fs::write(&path, b"1970-01-01T00:00:00Z\n").expect("write build-time fixture");
    assert_eq!(
        deployment_build_time_file(&path),
        Some(OffsetDateTime::UNIX_EPOCH),
    );
    std::fs::remove_file(&path).expect("remove build-time fixture");
    assert_eq!(deployment_build_time_file(&path), None);
}

#[test]
fn deployment_build_jobs_file_reads_fixture() {
    let path = std::env::temp_dir().join(format!(
        "deepwell-deployment-build-jobs-{}",
        std::process::id(),
    ));
    std::fs::write(&path, b"16\n").expect("write build-jobs fixture");
    assert_eq!(deployment_build_jobs_file(&path), Some(16));
    std::fs::remove_file(&path).expect("remove build-jobs fixture");
    assert_eq!(deployment_build_jobs_file(&path), None);
}
