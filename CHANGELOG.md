# Changelog

All notable changes to **OpenGP150** are documented in this file.

## [0.5.0-alpha](https://github.com/GalangKangin/OpenGP150/compare/v0.4.1-alpha-hotfix.3...v0.5.0-alpha) (2026-12-08)

### Features

* **dsp,ui,android:** add `Mono | Stereo` (`Out Mode`, `param_idx = 15`) toggle and Mono DSP fast paths for Modulation (`MOD`) and Reverb (`RVB`) across Firmware DSP, LCD, Desktop Suite, and Android Suite
* **dsp:** optimize lossless Preset 1 (`P001`) Cortex-M7F DSP pipeline (ITCM hot placement, 4-way FPU accumulator reductions, and cache locality)

### Bug Fixes

* **dsp,whammy:** replace Red Bend Pitch Whammy pitch shifter with pre-shift anti-aliased WSOLA (`wsola_find_phase_match` + `run_whammy_stereo`)
* **controls:** stage `EXP PEDAL` menu changes in `ExpMenuDraft` until applied so scrolling target parameters no longer overwrites intermediate parameters
* **fw:** remove unused legacy flash wrapper functions in `flexspi.rs` for a 0-warning `opengp150-fw` build

## [0.4.1-alpha](https://github.com/GalangKangin/OpenGP150/compare/v0.4.0-alpha...v0.4.1-alpha) (2026-12-06)


### Bug Fixes

* **ota,ble,windows:** release v0.4.0-alpha-hotfix.1 ([af906f8](https://github.com/GalangKangin/OpenGP150/commit/af906f8a9f25f4374e718e8d62aa8add3eabeddf))

## [0.4.0-alpha-hotfix.1](https://github.com/GalangKangin/OpenGP150/compare/v0.4.0-alpha...v0.4.0-alpha-hotfix.1) (2026-12-06)

### Bug Fixes
* **ble,ota,fw:** fix BLE asset uploads hanging at `92% (uploading to flash)` by introducing a shared windowed, offset-ACKed, resumable bulk transfer engine (`CMD_CUSTOM_BULK_XFER` `0x330E6`) with yielded sector-by-sector SPI NOR commits, `FLASH_PROGRESS` keepalives, `GET_TRANSFER_STATUS` fallback polling, and audio mute + telemetry pause during active transfers
* **ota,fw:** implement zero-brick two-phase staged OTA firmware updates (`SDRAM_BSS` 1.5 MiB staging + on-device full CRC-32 & Cortex-M7 vector validation before touching active SPI NOR + ITCM-resident sector-by-sector flasher with 3x readback verify + automatic post-reboot reconnect) across Firmware, Desktop Suite, and Android Suite
* **ota,fw:** extend `CustomFwInfo` (`0x330F0`, 64-byte backward-compatible reply) to report the full pre-release SemVer string (e.g. `0.4.0-alpha-hotfix.1`), add strict SemVer 2.0 comparison (`-alpha < -beta < -rc < stable`), query `/releases?per_page=15` (including alpha pre-releases, ignoring drafts), and enforce the 6-state OTA UI (`Already on latest firmware` hides the Update button; Update button appears ONLY when outdated)
* **ota,safety:** enforce mandatory host-side `--verify-fw` safety validation (`HtfwValidator` in Android, `FirmwarePackage::preflight()` on Desktop) before sending byte 0, and device + host `< 25%` unplugged battery guards (`ERR_LOW_BATTERY`)
* **windows:** fix Windows `winit` 0.30 second-`EventLoop` panic during `Wgpu -> Glow` OpenGL fallback by cleanly relaunching with `OPENGP150_RENDERER=glow` when DX12/Wgpu initialization fails

## [0.3.0-alpha-hotfix.4](https://github.com/GalangKangin/OpenGP150/compare/v0.3.0-alpha-hotfix.3...v0.3.0-alpha-hotfix.4) (2026-12-04)


### Features

* upload/OTA progress UI on desktop+Android, fix EXP pedal marking preset unsaved ([338d279](https://github.com/GalangKangin/OpenGP150/commit/338d27935abf480d147b567ce51d5bd93c998a98))


### Miscellaneous

* release 0.3.0-alpha-hotfix.4 ([f1ec0e5](https://github.com/GalangKangin/OpenGP150/commit/f1ec0e5b41ed8ed99e80ee8778daf8ad1f7fbbb5))

## [0.3.0-alpha](https://github.com/GalangKangin/OpenGP150/compare/v0.2.0-alpha...v0.3.0-alpha) (2026-12-02)


### Features

* **dsp,cab:** add whitebox matched cab, studio mics, and stereo room mic simulation ([999ca28](https://github.com/GalangKangin/OpenGP150/commit/999ca28cc56fa00e6d335779f72249b6a98faf2e))


### Bug Fixes

* **ci:** pass --repo to gh release upload without git checkout ([ea581a6](https://github.com/GalangKangin/OpenGP150/commit/ea581a6a546bc44c08fa301cb1f759780b9a0624))
* **suite,android:** fix launch deadlock, custom OpenGP150 icons/branding, and add BLE connect UI ([402064e](https://github.com/GalangKangin/OpenGP150/commit/402064e5858440c3fa89218d4f73087e79b1b033))
* **ui:** always embed HD AppIcon.png so eframe never shows default E icon ([0aba97d](https://github.com/GalangKangin/OpenGP150/commit/0aba97d660c259c171cc85b48ca714a1cb4348fd))


### Performance Improvements

* **dsp,fw:** zero-drift Cortex-M7F optimization pass & pre-launch verification ([e859230](https://github.com/GalangKangin/OpenGP150/commit/e859230e27616c82da95c74c4c78c88a6c7d0522))

## [0.2.0-alpha](https://github.com/GalangKangin/OpenGP150/compare/v0.1.0-alpha...v0.2.0-alpha) (2026-12-01)


### Features

* add wireless Bluetooth Suite (NAM/IR upload), full MIDI control, and trademark-free gear catalog ([e5012da](https://github.com/GalangKangin/OpenGP150/commit/e5012da4378f93c7b899f453087a2ec87e5c67e5))


### Bug Fixes

* **fw:** derive firmware version constants dynamically from Cargo package version ([eb184ec](https://github.com/GalangKangin/OpenGP150/commit/eb184ec478d447f3e35f57a84cc0eb1d59b19ec7))

## [0.1.0-alpha] - 2026-11-30

### Licensing & Repository Preparation
- Relicensed the entire workspace (`opengp150`, `opengp150-core`, `opengp150-fw`, `opengp150-recover`) to **GNU General Public License v3.0 (`GPL-3.0-only`)**.
- Bumped firmware (`FW_VERSION = [0, 1, 0]`, `FW_VERSION_STR = "0.1.0-alpha"`, `FW_VERSION_BYTES = b"v0.1.0a"`) and macOS `GP-150 Custom Suite.app` version to `0.1.0-alpha`.
- Added self-contained synthetic fixtures in `tests/gp150_tests.rs` so the test suite passes without proprietary stock firmware images or external weight files.
- Included clean-room `examples/Citrus_Roar120_Whitebox.amp` example netlist and documentation (`docs/HARDWARE_SAFETY.md`, `CONTRIBUTING.md`, GitHub Actions CI & release workflows).

### Firmware, DSP & Suite Highlights
- Bare-metal Cortex-M7F (`thumbv7em-none-eabihf`) firmware for GP-150 with safe Region `0x62` packaging (`HTFW` v1 / Mode 2 SysEx flashing).
- 12-slot stereo DSP engine (`48 kHz`, `64`-sample blocks) supporting Official NAM A2-Lite WaveNet models, UPOLS FFT cabinet IRs (up to 2048 taps), and 8 built-in + custom `OWBX` v1 whitebox schematic amp models.
- Desktop Suite (`eframe`/`egui`) and CLI supporting live USB-MIDI hardware control, virtual firmware simulation (`--virtual`), `HTFW` preflight safety checks (`--verify-fw`), and NXP ROM SDP Sector 0 recovery tools.
