// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150 Suite desktop GUI entrypoint (`windows_subsystem = "windows"` on Windows)
// with persistent startup/crash logging and native error dialog fallback on Windows.

#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;

fn log_file_path() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let dir = PathBuf::from(local).join("OpenGP150");
            let _ = std::fs::create_dir_all(&dir);
            return dir.join("suite.log");
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(home) = std::env::var("HOME") {
            let dir = PathBuf::from(home).join(".config").join("opengp150");
            let _ = std::fs::create_dir_all(&dir);
            return dir.join("suite.log");
        }
    }
    std::env::temp_dir().join("opengp150-suite.log")
}

fn append_log(line: &str) {
    let path = log_file_path();
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{line}");
    }
}

#[cfg(target_os = "windows")]
fn show_windows_error_box(title: &str, body: &str) {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(hwnd: *mut core::ffi::c_void, text: *const u16, caption: *const u16, utype: u32) -> i32;
    }

    let to_wide = |s: &str| -> Vec<u16> { OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect() };
    let t = to_wide(title);
    let b = to_wide(body);
    const MB_OK_ICONERROR: u32 = 0x0000_0010;
    unsafe {
        let _ = MessageBoxW(core::ptr::null_mut(), b.as_ptr(), t.as_ptr(), MB_OK_ICONERROR);
    }
}

fn report_fatal(msg: &str) {
    let path = log_file_path();
    append_log(&format!("[FATAL] {msg}"));
    eprintln!("Failed to start OpenGP150 UI: {msg}\nLog: {}", path.display());
    #[cfg(target_os = "windows")]
    {
        let full = format!(
            "OpenGP150 Suite could not start:\n\n{msg}\n\nDiagnostic log written to:\n{}",
            path.display()
        );
        show_windows_error_box("OpenGP150 Suite Error", &full);
    }
}

fn main() {
    #[cfg(target_os = "windows")]
    let log_path = log_file_path();
    append_log(&format!(
        "=== OpenGP150 Suite v{} starting (os={}, arch={}) ===",
        opengp150_core::FW_VERSION_STR,
        std::env::consts::OS,
        std::env::consts::ARCH
    ));

    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let msg = format!("Unhandled panic: {info}");
        append_log(&format!("[PANIC] {msg}"));
        #[cfg(target_os = "windows")]
        {
            let body = format!(
                "OpenGP150 Suite encountered an unexpected error:\n\n{msg}\n\nDiagnostic log:\n{}",
                log_path.display()
            );
            show_windows_error_box("OpenGP150 Suite Crash Report", &body);
        }
        prev_hook(info);
    }));

    if std::env::args().any(|a| a == "--emulator") {
        let res = if let Some(out) = std::env::args()
            .skip_while(|a| a != "--headless-screenshot")
            .nth(1)
        {
            opengp150::emulator::run_headless_screenshot(&out)
        } else {
            opengp150::emulator::run_emulator_gui()
        };
        if let Err(e) = res {
            report_fatal(&e);
            std::process::exit(1);
        }
        return;
    }

    if let Err(e) = opengp150::ui::launch_suite_gui() {
        #[cfg(target_os = "windows")]
        if e.starts_with("WGPU_INIT_FAILED:")
            && std::env::var_os("OPENGP150_RENDERER").is_none()
            && std::env::var_os("OPENGP150_RENDERER_FALLBACK").is_none()
            && let Ok(exe) = std::env::current_exe()
        {
            append_log(&format!("[WARN] {e}; relaunching cleanly with OpenGL (glow) fallback..."));
            if let Ok(status) = std::process::Command::new(exe)
                .args(std::env::args_os().skip(1))
                .env("OPENGP150_RENDERER", "glow")
                .env("OPENGP150_RENDERER_FALLBACK", "1")
                .status()
            {
                std::process::exit(status.code().unwrap_or(0));
            }
        }
        report_fatal(&e);
        std::process::exit(1);
    }
    append_log("=== OpenGP150 Suite exited cleanly ===");
}
