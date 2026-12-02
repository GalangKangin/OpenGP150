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
                "OpenGP150 Controller & Firmware Suite for GP-150",
            );
            res.set("LegalCopyright", "GPL-3.0-only");
            res.set_manifest(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0" xmlns:asmv3="urn:schemas-microsoft-com:asm.v3">
  <assemblyIdentity version="1.0.0.0" processorArchitecture="*" name="OpenGP150.Suite" type="win32"/>
  <description>OpenGP150 Controller &amp; Firmware Suite</description>
  <asmv3:application>
    <asmv3:windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2, PerMonitor</dpiAwareness>
    </asmv3:windowsSettings>
  </asmv3:application>
</assembly>"#,
            );
            if std::path::Path::new("assets/AppIcon.ico").exists() {
                res.set_icon("assets/AppIcon.ico");
            }
            if let Err(err) = res.compile() {
                println!("cargo:warning=winresource skipped: {err}");
            }
        }
    }
}
