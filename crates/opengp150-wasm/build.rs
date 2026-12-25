// SPDX-License-Identifier: GPL-3.0-only
// Ensure wasm32 builds always link with a 4 MiB stack even when invoked from repo root via `--manifest-path`.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32") {
        println!("cargo:rustc-link-arg=-zstack-size=4194304");
    }
}
