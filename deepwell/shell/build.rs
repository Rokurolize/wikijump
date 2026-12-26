fn main() {
    built::write_built_file().expect("Failed to write build information");

    // The `built` crate records the rustc version but not the cargo
    // version. Capture it so the platform information (WJ-1279) can
    // report the full toolchain that produced this binary.
    println!("cargo:rustc-env=DEEPWELL_CARGO_VERSION={}", cargo_version());

    let commit = git_commit();
    println!("cargo:rustc-env=DEEPWELL_GIT_COMMIT={commit}");
    println!("cargo:rerun-if-env-changed=WIKIJUMP_GIT_COMMIT");

    println!("cargo:rustc-env=DEEPWELL_FTML_COMMIT={}", ftml_commit());
    println!("cargo:rerun-if-changed=../Cargo.lock");

    println!("cargo:rerun-if-changed=../migrations");
}

fn ftml_commit() -> String {
    let lockfile =
        std::fs::read_to_string("../Cargo.lock").expect("Cargo.lock is readable");
    lockfile
        .lines()
        .skip_while(|line| *line != "name = \"ftml\"")
        .find_map(|line| line.strip_prefix("source = \"git+")?.strip_suffix('"'))
        .and_then(|source| source.split_once('#'))
        .map(|(_, commit)| commit.to_owned())
        .expect("Cargo.lock pins FTML to a git commit")
}

fn cargo_version() -> String {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());

    match std::process::Command::new(cargo).arg("--version").output() {
        Ok(output) if output.status.success() => {
            String::from_utf8_lossy(&output.stdout).trim().to_owned()
        }
        _ => "unknown".to_owned(),
    }
}

fn git_commit() -> String {
    if let Ok(commit) = std::env::var("WIKIJUMP_GIT_COMMIT")
        && !commit.is_empty()
    {
        return commit;
    }

    let git = std::env::var("GIT").unwrap_or_else(|_| "git".to_owned());

    match std::process::Command::new(git)
        .args(["rev-parse", "HEAD"])
        .output()
    {
        Ok(output) if output.status.success() => {
            String::from_utf8_lossy(&output.stdout).trim().to_owned()
        }
        _ => String::new(),
    }
}
