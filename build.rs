// SPDX-License-Identifier: GPL-3.0-only
// Build script for embedding Windows application metadata/resources on Windows targets.

fn main() {
    println!("cargo:rerun-if-changed=assets/AppIcon.ico");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        #[cfg(target_os = "windows")]
        {
            let mut res = winresource::WindowsResource::new();
            res.set("ProductName", "OpenGP150 Suite");
            res.set(
                "FileDescription",
                "OpenGP150 Controller & Firmware Suite for Valeton GP-150",
            );
            res.set("LegalCopyright", "GPL-3.0-only");
            if std::path::Path::new("assets/AppIcon.ico").exists() {
                res.set_icon("assets/AppIcon.ico");
            }
            if let Err(err) = res.compile() {
                println!("cargo:warning=winresource skipped: {err}");
            }
        }
    }
}
