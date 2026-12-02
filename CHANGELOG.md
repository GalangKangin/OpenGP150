# Changelog

All notable changes to **OpenGP150** are documented in this file.

## [0.2.2-alpha](https://github.com/GalangKangin/OpenGP150/compare/v0.2.1-alpha...v0.2.2-alpha) (2026-12-02)


### Bug Fixes

* **suite,android:** fix launch deadlock, custom OpenGP150 icons/branding, and add BLE connect UI ([402064e](https://github.com/GalangKangin/OpenGP150/commit/402064e5858440c3fa89218d4f73087e79b1b033))

## [0.2.1-alpha](https://github.com/GalangKangin/OpenGP150/compare/v0.2.0-alpha...v0.2.1-alpha) (2026-12-01)


### Bug Fixes

* **ci:** pass --repo to gh release upload without git checkout ([ea581a6](https://github.com/GalangKangin/OpenGP150/commit/ea581a6a546bc44c08fa301cb1f759780b9a0624))

## [0.2.0-alpha](https://github.com/GalangKangin/OpenGP150/compare/v0.1.0-alpha...v0.2.0-alpha) (2026-12-01)


### Features

* add wireless Bluetooth Suite (NAM/IR upload), full MIDI control, and trademark-free gear catalog ([e5012da](https://github.com/GalangKangin/OpenGP150/commit/e5012da4378f93c7b899f453087a2ec87e5c67e5))


### Bug Fixes

* **ci:** fix release-please Rust workspace dependency parsing ([655bdf4](https://github.com/GalangKangin/OpenGP150/commit/655bdf4f16bc06d9eba2d588108c444d5e9ff9d0))
* **fw:** derive firmware version constants dynamically from Cargo package version ([eb184ec](https://github.com/GalangKangin/OpenGP150/commit/eb184ec478d447f3e35f57a84cc0eb1d59b19ec7))

## [0.1.0-alpha] - 2026-11-30

### Licensing & Repository Preparation
- Relicensed the entire workspace (`opengp150`, `opengp150-core`, `opengp150-fw`, `opengp150-recover`) to **GNU General Public License v3.0 (`GPL-3.0-only`)**.
- Bumped firmware (`FW_VERSION = [0, 1, 0]`, `FW_VERSION_STR = "0.1.0-alpha"`, `FW_VERSION_BYTES = b"v0.1.0a"`) and macOS `GP-150 Custom Suite.app` version to `0.1.0-alpha`.
- Added self-contained synthetic fixtures in `tests/gp150_tests.rs` so the test suite passes without proprietary stock firmware images or external weight files.
- Included clean-room `examples/Orange_OR120_Whitebox.amp` example netlist and documentation (`docs/HARDWARE_SAFETY.md`, `CONTRIBUTING.md`, GitHub Actions CI & release workflows).

### Firmware, DSP & Suite Highlights
- Bare-metal Cortex-M7F (`thumbv7em-none-eabihf`) firmware for Valeton GP-150 with safe Region `0x62` packaging (`HTFW` v1 / Mode 2 SysEx flashing).
- 12-slot stereo DSP engine (`48 kHz`, `64`-sample blocks) supporting Official NAM A2-Lite WaveNet models, UPOLS FFT cabinet IRs (up to 2048 taps), and 8 built-in + custom `OWBX` v1 whitebox schematic amp models.
- Desktop Suite (`eframe`/`egui`) and CLI supporting live USB-MIDI hardware control, virtual firmware simulation (`--virtual`), `HTFW` preflight safety checks (`--verify-fw`), and NXP ROM SDP Sector 0 recovery tools.
