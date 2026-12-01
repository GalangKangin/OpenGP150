// SPDX-License-Identifier: GPL-3.0-only

fn main() {
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let target = std::env::var("TARGET").unwrap_or_default();
    if target.starts_with("thumbv7em") {
        println!("cargo:rustc-link-search={manifest_dir}");
        println!("cargo:rustc-link-arg=-Trecover.x");
    }
    println!("cargo:rerun-if-changed=recover.x");
}
