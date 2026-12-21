// SPDX-License-Identifier: GPL-3.0-only
// Resolves immutable firmware build identity (monotonic build ID, short git hash, full version).

use std::fs;
use std::path::Path;
use std::process::Command;

fn git_stdout(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8(out.stdout).ok()?.trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

fn main() {
    println!("cargo:rerun-if-changed=../../BUILD_ID");
    println!("cargo:rerun-if-changed=../../.git/HEAD");
    println!("cargo:rerun-if-env-changed=OPENGP150_BUILD_ID");
    println!("cargo:rerun-if-env-changed=OPENGP150_GIT_HASH");
    println!("cargo:rerun-if-env-changed=OPENGP150_RELEASE_VERSION");

    let build_id: u32 = std::env::var("OPENGP150_BUILD_ID")
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
        .or_else(|| {
            let p = Path::new("../../BUILD_ID");
            fs::read_to_string(p)
                .ok()
                .and_then(|s| s.trim().parse::<u32>().ok())
        })
        .unwrap_or(2026121902);

    let git_hash = std::env::var("OPENGP150_GIT_HASH")
        .ok()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .or_else(|| git_stdout(&["rev-parse", "--short=8", "HEAD"]).map(|s| s.to_ascii_lowercase()))
        .unwrap_or_else(|| "00000000".to_string());
    let git_hash_8: String = git_hash.chars().take(8).collect();

    let pkg_ver = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.5.2".to_string());
    let full_ver = std::env::var("OPENGP150_RELEASE_VERSION")
        .ok()
        .map(|s| s.trim().trim_start_matches(['v', 'V']).to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            git_stdout(&["describe", "--tags", "--exact-match"])
                .map(|s| s.trim_start_matches(['v', 'V']).to_string())
        })
        .unwrap_or(pkg_ver);

    println!("cargo:rustc-env=OPENGP150_RESOLVED_BUILD_ID={build_id}");
    println!("cargo:rustc-env=OPENGP150_RESOLVED_GIT_HASH={git_hash_8}");
    println!("cargo:rustc-env=OPENGP150_RESOLVED_FULL_VERSION={full_ver}");
}
