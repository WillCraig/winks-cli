//! Build script: computes the app version from git (AGENTS.md "Versioning
//! (hard rule)") and stamps the agent skill with it.
//!
//! PATCH(c) = starting_patch + count(c) - count(baseline), where count is
//! the first-parent commit count. HEAD on the first-parent chain of
//! origin/main uses its own count; a side branch (or PR merge ref) uses the
//! landing version (merge-base count + 1). When git history or the default
//! branch ref is missing (zip download, shallow clone), the build falls back
//! to `MAJOR.MINOR.0+unknown` so the crate still compiles; the strict Bun
//! check (scripts/version.ts --check) fails loudly there instead. The Bun
//! module mirrors this logic and CI cross-checks the built binary.

#![forbid(unsafe_code)]

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Baseline {
    major_minor: String,
    commit: String,
    starting_patch: u32,
}

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let cargo_toml = fs::read_to_string(manifest.join("Cargo.toml"))
        .expect("build.rs: Cargo.toml must be readable");
    let baseline = parse_baseline(&cargo_toml).expect(
        "build.rs: Cargo.toml must declare version = \"MAJOR.MINOR.PATCH\" and [package.metadata.version-baseline] with commit and starting-patch",
    );
    let version = resolve_version(&manifest, &baseline)
        .unwrap_or_else(|| format!("{}.0+unknown", baseline.major_minor));

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    fs::write(
        out_dir.join("version.rs"),
        format!("pub const VERSION: &str = \"{version}\";\n"),
    )
    .expect("build.rs: write version.rs");

    let skill = fs::read_to_string(manifest.join("skills/winks/SKILL.md"))
        .expect("build.rs: SKILL.md must be readable");
    assert!(
        skill.contains("{{VERSION}}"),
        "build.rs: SKILL.md must contain the {{VERSION}} marker"
    );
    fs::write(
        out_dir.join("skill.md"),
        skill.replace("{{VERSION}}", &version),
    )
    .expect("build.rs: write skill.md");

    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=skills/winks/SKILL.md");
    watch_git_refs(&manifest);
}

/// Minimal TOML reader for the three checked-in fields (no new build deps).
fn parse_baseline(text: &str) -> Option<Baseline> {
    let mut table = "";
    let mut version: Option<String> = None;
    let mut commit: Option<String> = None;
    let mut starting_patch: Option<u32> = None;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            table = line.trim_end_matches(']');
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.split('#').next().unwrap_or("").trim();
        let string = || {
            value
                .strip_prefix('"')
                .and_then(|rest| rest.strip_suffix('"'))
                .map(ToString::to_string)
        };
        match (table, key) {
            ("[package", "version") => version = string(),
            ("[package.metadata.version-baseline", "commit") => commit = string(),
            ("[package.metadata.version-baseline", "starting-patch") => {
                starting_patch = value.parse().ok();
            }
            _ => {}
        }
    }
    let version = version?;
    let mut parts = version.split('.');
    let (Some(major), Some(minor), Some(patch)) = (parts.next(), parts.next(), parts.next()) else {
        return None;
    };
    if parts.next().is_some() {
        return None;
    }
    let numeric = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit());
    if !numeric(major) || !numeric(minor) || !numeric(patch) {
        return None;
    }
    Some(Baseline {
        major_minor: format!("{major}.{minor}"),
        commit: commit?,
        starting_patch: starting_patch?,
    })
}

fn resolve_version(manifest: &Path, baseline: &Baseline) -> Option<String> {
    if git(manifest, &["rev-parse", "--is-shallow-repository"]).as_deref() == Some("true") {
        return None;
    }
    let main_ref = ["origin/main", "main"]
        .into_iter()
        .find(|candidate| git(manifest, &["rev-parse", "--verify", candidate]).is_some())?;
    let head = git(manifest, &["rev-parse", "HEAD"])?;
    let chain = git(manifest, &["rev-list", "--first-parent", main_ref])?;
    let count_b = count(manifest, &baseline.commit)? as i64;
    let count_c = if chain.lines().any(|line| line.trim() == head) {
        count(manifest, &head)? as i64
    } else {
        let base = git(manifest, &["merge-base", &head, main_ref])?;
        count(manifest, &base)? as i64 + 1
    };
    let patch = baseline.starting_patch as i64 + count_c - count_b;
    if patch < 0 {
        return None;
    }
    Some(format!("{}.{patch}", baseline.major_minor))
}

fn git(manifest: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(manifest)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8(output.stdout).ok()?.trim().to_string())
}

fn count(manifest: &Path, commit: &str) -> Option<u64> {
    git(manifest, &["rev-list", "--first-parent", "--count", commit])
        .and_then(|text| text.parse().ok())
}

/// Rerun when HEAD moves so the version does not go stale after a commit.
fn watch_git_refs(manifest: &Path) {
    let Some(git_dir) = git(manifest, &["rev-parse", "--absolute-git-dir"]) else {
        return;
    };
    let git_dir = PathBuf::from(git_dir);
    println!("cargo:rerun-if-changed={}", git_dir.join("HEAD").display());
    // Shared refs (heads, remote-tracking branches, packed-refs) live in the
    // common dir; a fetch updates refs/remotes/origin/main without touching
    // the checked-out branch, which must still refresh the version.
    let common_dir = git(manifest, &["rev-parse", "--git-common-dir"])
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or(git_dir);
    for name in ["packed-refs", "refs/heads/main", "refs/remotes/origin/main"] {
        println!("cargo:rerun-if-changed={}", common_dir.join(name).display());
    }
    if let Some(symbolic) = git(manifest, &["symbolic-ref", "-q", "HEAD"]) {
        println!(
            "cargo:rerun-if-changed={}",
            common_dir.join(symbolic).display()
        );
    }
}
