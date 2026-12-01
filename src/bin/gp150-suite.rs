// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150 Suite desktop GUI entrypoint (`windows_subsystem = "windows"` on Windows).

#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

fn main() {
    if let Err(e) = opengp150::ui::launch_suite_gui() {
        eprintln!("Failed to start OpenGP150 UI: {e}");
        std::process::exit(1);
    }
}
