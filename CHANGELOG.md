# Changelog

All notable changes to **OpenGP150** are documented in this file.

## [0.6.2-hotfix.4](https://github.com/GalangKangin/OpenGP150/compare/v0.6.2-hotfix.3...v0.6.2-hotfix.4) (2026-12-30)

### Features & Fixes

* **audio,adc,core,fw,ui,android,wasm:** add selectable **ADC Input Mode** (`Dual ADC (Auto)`, `Left ADC Only (0 dB)`, `Right ADC Only (+20 dB)` compensated by `1 / 10.01`, both DC blockers continuously updated for click-free switching) in `GlobalSettings` (`WIRE_LEN: 90 -> 91`, byte `90`) across firmware DMA ISR, LCD `AUDIO` (`GLOBAL_MENU_ITEMS = 42`), Desktop Suite, Android Suite, Emulator, and Web WASM
* **usb,fx-loop,core,fw,ui,android,wasm:** add per-preset **USB FX Loop Send/Return Levels** (`-30..+12 dB`, default `0.0 dB` with legacy `50.0` out-of-range unity guard) plus independent real-time Send/Return bar meters and `1.5 s` peak-hold `CLIP` indicators (`>= -0.5 dBFS`) in `CustomTelemetry` (`WIRE_LEN: 40 -> 44`) across DSP engine, LCD (`K1:Host / K2:Send / K3:Return`, enlarged `14 px` `CLIP` pills eliminating 1 px overflow), Desktop Suite, Android Suite, Emulator, and Web WASM
* **lcd,stomp,simplified,core,fw,emu:** restore the classic full `2×6` Rig View edit screen when entering Edit from Stomp/FSSD in Simplified mode, and add clear color-coded `L` (cyan) / `R` (amber) / `L+R` routing indicators across Simplified Home (left selected-block card + bottom 12-block strip) and Block Edit (top banner for all blocks including `AMP` + color-coded rotary sub-bar with right-aligned AMP category tag)
* **fw,dvfs,fault,cli,ui:** fix post-flash warm-boot `FAULT VEC=3` (`NOCP`) by adding a 1-shot clean internal `WDOG1` SoC reset after Mode 2 USB bootloader jumps, raising `720/792 MHz` `DCDC_REG3` targets (`0x13→0x14` `1.300 V`, `0x15→0x16` `1.350 V`) with longer upward rail settling & post-PLL1 L1 I-Cache invalidation, wrapping `set_arm_clock_fast` in `with_irq_off()`, mirroring `adc_input_mode` atomically to remove the `dma_isr_muted_loading` `FW_NODE` borrow, enabling `SNVS_HPCOMR[NPSWA_EN]` + OCRAM `0x2027_FF90` boot-stage mirroring, and adding **persistent 64-byte CRC-protected crash dumps** (`0x2027_FF00` -> QSPI `0x00FF_E000`) with **auto-self-restart** (3-fault boot-loop DFU guard), CLI `--fault-diag` (with ELF symbol decoding) / `--clear-fault` / `--reboot`, auto-printed `LastFault:` in `--probe` and `--audio-diag`, and Desktop Suite `Reboot Pedal` / `Read Fault Log` / `Clear Fault`
* **ci,windows,clippy:** fix GitHub Actions **Firmware `clippy`** (`core::f32::consts::TAU * core::f32::consts::LOG2_E` in `dsp.rs`) and **Windows Suite** (`community_update_tests` synthetic DI `hf_rat` spread assertion), and update Android unit tests for `91 B` `GlobalSettings` and 2-param `USB FX Loop`

## [0.6.2-hotfix.3](https://github.com/GalangKangin/OpenGP150/compare/v0.6.2-hotfix.2...v0.6.2-hotfix.3) (2026-12-30)

### Features & Improvements

* **amp,whitebox,core,ui,android:** retune `DBLCAL` (`Twin Cali Clean`) for classic dual-6L6 headroom sparkle and expand the built-in Whitebox schematic amp library from `8` to `16` gain-matched real-circuit models (`DOM30`, `TWD59`, `PLX68`, `USHI65`, `BTQODS`, `BASS15`, `BS300`, `ACPRE`) grouped by category (`Clean`, `Crunch`, `High-Gain`, `Bass`, `Acoustic`) across pedal LCD, Desktop Suite, and Android Suite; pack `active_schematic_id` high bits into `OWBX` `out[6]` bits `1..=3` keeping `80 B` v1 flash compatibility; real-DI audited across all 16 amps (`median = -24.71 dBFS`, `spread = 12.17 dB`, `0` NaN/Inf, `DC <= 0.00007`, `ACPRE` `-56.09 -> -30.39 dBFS`, `DBLCAL` Bright taper & `PLX68`/`USHI65`/`BTQODS` gain-sweep compression verified, `0 B` DTCM/OCRAM growth)
* **dsp,pitch,core,ui,android:** add 3 zero-alloc M7F-safe Pitch FX models in `PRE` (`6=PITCH` Pitch Shift `±24 st`, `7=SMHARM` Intelligent Diatonic Harmonizer with 4×-decimated YIN pitch tracker, `8=EXPPCH` smooth click-free EXP Pitch Bender wired to `EXP` target `7`, default `Preset=0 Custom`) with ring buffers placed strictly in `.sdram_bss` (`0 B` DTCM / `0 B` `.ocram_bss` growth)
* **lcd,stomp,fw,emu:** add unified **Simplified Stomp Edit** screen (`2×6` 12-block chain + 3 inline smooth AA circular rotary Quick Knobs dynamically bound to the highlighted block; `PARA` turn switches block, `K1–K3` edit live, `PARA` press opens paged `BlockParams`, `BACK` returns cleanly to `StompGig`), widen Simplified Stomp preset title display, and add a `2 px` vertical scrollbar to overflowing `Global` sub-pages
* **fs,hybrid,core,fw,ui,android:** add customizable **Footswitch Mode Filter** (`enabled_fs_modes` 5-bit mask with `>= 1` guard) and **3 Hybrid Mode Sub-Layouts** (`Classic`, `Preset-First`, `Scene + Preset`) in `GlobalSettings` (`WIRE_LEN: 88 -> 90`, backward-compatible decode of `<= 88 B` records, legacy `0x07` cycle preserved on `FootswitchCtrl::update()` / `update_with_hold_mode()`) across LCD `MIDI/EXP` (`GLOBAL_MENU_ITEMS = 41`), Desktop Suite, and Android Suite
* **ble,ota,otg,desktop,android:** harden Windows `btleplug` BLE transport (explicit timeouts on all async operations, `WithoutResponse -> WithResponse` fallback, safe default chunks `96 B` Windows / `120 B` elsewhere, conservative inter-packet pacing, disconnect EOF reporting), add adaptive BLE OTA chunking/windowing/exponential backoff/abort/resume (`80 -> 64 B`, window `2 -> 1`, up to `12` retries) across Desktop & Android Suites, and add fast-fail TX error checks (`bulkTransfer < 0`) in Android USB-OTG transport
* **docs,guide,ui,android:** add built-in opaque theme-aware **Quick Guide** (`5-Minute Quick Start` + live-searchable categorized `Amp & FX Character Reference`, 100% trademark-free) across Desktop & Android Suites plus `docs/QUICK_START.md`

## [0.6.2-hotfix.2](https://github.com/GalangKangin/OpenGP150/compare/v0.6.2-hotfix.1...v0.6.2-hotfix.2) (2026-12-29)

### Fixes & Improvements

* **ui,desktop,crash-fix:** fix instant click-and-drag rotary knob freeze/deadlock (`ui.input(|i| i.time)` was called inside `ui.ctx().data_mut(...)` acquiring a nested non-reentrant `parking_lot::RwLock`), remove duplicate inner `fx_params_scroll` & overlapping card context-menu steal rects, and harden `param_to_norm` / `norm_to_param` / `KnobMath` / `snap_knob_param` / `accumulate_knob_drag_norm` against zero-span, inverted, and non-finite bounds across Rust core, Desktop Suite, and Android Suite
* **ui,desktop,android,overhaul:** cohesive flagship hardware-studio UI overhaul across macOS, Windows, Linux (`egui`), and Android (Jetpack Compose) — calm 4-step neutral surface hierarchy with **one unified interactive accent** (`pal.accent` / `LocalStudioColors.current.accent`) across underline tabs, `S1–S4`, `ON/Bypass`, `L+R/L/R`, `Mic A/B`, `Axis`, `Phase`, and rotary knobs; strict 3-size `Inter` typography (`15/13/12px`, zero `< 12px` micro-text, sentence-case headings); plain typographic metadata (no bordered pill clutter); full horizontal Signal Chain scroll (`ScrollBarVisibility::VisibleWhenNeeded`) with corrected `IN..OUT` bounds math; `compute_param_grid_layout` scrollbar margin reserve; untruncated `ComboBox` auto-fallback eliminating `Dyn ...` clipping; balanced 2-zone **CAB** editor (`Mic A` + `Mic B + Room` side-by-side on wide screens, `pal.text` composite curve legible on `Daylight Studio`); and split rotary knobs vs `Switches & options` rail
* **lcd,block-edit,fw,emu,wasm:** keep `PARA` fast and predictable in **`Simplified` rotary `BLOCK EDIT`** (per community feedback) — turning **`PARA`** switches the block's **Model** (`NAM Slot` on `NAM`, `IR Slot` on `CAB`, `Src A` on `AMP MIX`) directly from any page without jumping between `K1–K3`, and pressing **`PARA`** advances cleanly to the next parameter page (`P1 → P2 → … → P1`) while `K1–K3` edit the 3 visible knobs directly
* **exp,cal,core,fw,ui,android:** add dedicated **EXP1 Hard-Press Calibration** to prevent accidental `EXP 1-A <-> EXP 1-B` switching at 100% toe — upgrade `EXP1 Cal` to a **3-step wizard** (`1/3 Heel`, `2/3 Normal Toe`, `3/3 Hard Press` with live overshoot readout & `BACK: Skip`), add **`Toe Cal`** (`EXP_MENU_ITEMS = 17`) for one-step recalibration on the pedal, tighten calibrated `ExpToeDetector` scaling (`35–90%` → `45–95%`), fix `ExpMenuDraft::commit_into` preserving `exp1_toe_cal_raw`, fix stale WASM `EXP` menu calibration indices (`5/9 → 6/10`), and add `Hard-Press Cal` / `Capture Live` / `Auto` controls in Desktop & Android Suites (zero wire-format break — `exp1_toe_cal_raw` stays at bytes `65..67`)

## [0.6.2-hotfix.1](https://github.com/GalangKangin/OpenGP150/compare/v0.6.2...v0.6.2-hotfix.1) (2026-12-29)

### Fixes & Improvements

* **fonts,lcd,ui,core:** bundle SIL OFL 1.1 **Inter** (`Regular`, `Medium`, `SemiBold`) across both Desktop Suite and on-device LCD — add `scripts/gen_lcd_fonts.py` emitting 3 smooth 4-bit anti-aliased proportional font tiers (`FONT_AA_SMALL` `9.5px`, `FONT_AA_MEDIUM` `13px`, `FONT_AA_LARGE` `19px`, tabular digits, **`12.1 KiB` total flash `.rodata`**, **`0 B` DTCM/OCRAM/ITCM**), replacing blocky `5×7` bitmap scaling with coalesced AA span blending across all LCD screens and fixing proportional text centering
* **fs,looper,fw,core,ui,android:** fix **`FS A+B` Hold** trapping users in Looper — add `GlobalSettings.fs_ab_hold_mode` (`WIRE_LEN: 87 → 88`, byte `87`, backward-compatible decode; item `34` `A+B Hold` in `SYSTEM` across LCD, Desktop, and Android): **`Direct Looper`** [default] enters Looper from any mode and exits back to the exact originating screen (`Stomp`/`Scene`/`Preset`/`Setlist`/`Custom`), while **`Cycle Modes`** wraps cleanly `Stomp → Scene → Preset → Looper → Stomp` with `MODE: LOOPER` toast
* **custom,views,core,fw,ui,android,emu:** rename **`Rig View` → `Original`** and reorder view selector to **`Simplified` | `Original` | `Custom`** everywhere (keeping numeric IDs `0/1/2` unchanged); fix `Simplified → EDIT` opening `FX Grid` / quick-knob edit instead of legacy `Original`; upgrade `CustomLcdLayout` to **`OGL3` (`256 B`, backward-compatible decode of `OGL2` `252 B` & `OGL1` `223 B`)** adding per-layout **Hardware Button Mapping** (`btn_map: [EDIT, PARA_PRESS, BACK, GLOBAL]` at bytes `250..254`, `CustomBtnAction` `0..=9`) with safe `BACK` escape guarantees, wired across Firmware, Emulator, Desktop **`Custom LCD GUI Maker`**, and Android Suite
* **audio,meter,core,fw:** fix Drum Machine output driving the guitar output meter & clip LED — move `record_final_output_peak` and `pre_clip` evaluation strictly before summing the Drum/aux bus across both `fw_node.rs` and `fw/src/main.rs` (`dma_isr_mix_and_output`)
* **ui,desktop,usb:** fix top-right `GP-150` dropdown freeze & theme trap by replacing `ui.menu_button` + nested `ComboBox`es with an opaque anchored `egui::Area` popover (click-outside / `Esc` close, inline 5-theme swatches immediately committing & persisting), move `Scan USB` / `Disconnect` / `Scan BLE` / `IR Precision` switches off-thread, and add a `1.8s` background USB presence poller with live badge updates and optional auto-reconnect
* **ui,desktop,polish:** fix **dual-amp parallel split** label overlap (`228 px` canvas), replace **Global EQ** `Band 1–4` zero-width slider thumbs with 3 aligned matte rotary knobs (`Freq`, `Gain`, `Q`), add **WCAG AA (`>= 4.5:1`)** contrast computation on colored **Stomp Deck** tiles across all 5 themes, merge the Rig utility rows into one clean command bar (connected `S1–S4`, collapsible Looper drawer, global `MIDI Learn` toggle), replace remaining missing-glyph icons (`●`/`▾`/`▴`/`→`) with vector shapes, and ship **`MIDI Mapper: Easy Setup | Advanced`** (`Easy Setup` default with 7 quick templates, 3-step live capture flow, and readable active mapping cards; aligned 12-row `Advanced` matrix with per-row `Test`)
* **android,tests:** sync `fs_ab_hold_mode`, `OGL3` `CustomLcdLayout.btn_map`, and `Simplified | Original | Custom` selector order with unit tests (`ProtocolTest.kt`, `OgpBundleTest.kt`); fix `Setlist` `BACK` return in Firmware/Emulator (`qol_lcd_tests.rs`, `qol_ui_tests.rs`)

## [0.6.2](https://github.com/GalangKangin/OpenGP150/compare/v0.6.1...v0.6.2) (2026-12-29)

### Fixes & Improvements

* **lcd,custom,fw,core:** eliminate **`Custom` View** full-screen redraw lag via per-widget FNV-1a state hashing and Z-order overlap dirty propagation in `render_custom_lcd_page_cached` (`UiRenderCache` stored in `.sdram_bss`, `0 B` DTCM/OCRAM overhead), add horizontal scanline run-length coalescing + circular radius early-skip in `draw_rotary_dial_sdf` (bit-for-bit identical output with 4–6× fewer fill calls), and add `CustomLcdLayout::sanitize()` clamping bounds to `320×240`, hiding invalid/zero-size widgets, and capping visible `RotaryKnob` count at `6`
* **lpspi,usb,fw:** fix switch lag & USB `Offline` starvation in `Custom` View by slicing `LPSPI4` flushes to at most `2` consecutive dirty bands (`<= 60` rows) per main-loop tick via `.sdram_bss` `LCD_PENDING_BANDS`, capping TE VSync waits from `18 ms` to `8 ms`, interleaving USB-MIDI RX and footswitch scans between slices, and rate-capping passive `CustomMain` refreshes to `>= 90 ms`
* **ui,usb,desktop:** make Desktop Suite USB connect & full hydration non-blocking on a background thread (`usb_connect_rx`, zero UI-thread freezes on startup or `USB` click), increase USB telemetry tolerance (`450 ms` timeout, `3` consecutive errors before fallback), and hash-cache `render_custom_lcd_preview_texture()` so the `Custom LCD GUI Maker` preview only re-renders on actual changes
* **tests:** add `tests/custom_view_perf_tests.rs` verifying zero redraws when unchanged, minimal meter-only dirty area, `Custom` vs `Simplified` render-time budget, corrupt/excess-knob layout sanitization, Z-order overlap & toast dismissal recovery, and prompt USB/switch responsiveness under dense multi-knob `Custom` layouts
* **docs,wasm:** sync README, website, Linux Qt manifests, and Web WASM simulator to `v0.6.2` (`Build #2026122903`)

## [0.6.1](https://github.com/GalangKangin/OpenGP150/compare/v0.6.0-hotfix.4...v0.6.1) (2026-12-29)

### Fixes & Improvements

* **boot,diag,fw:** harden post-flash warm-boot recovery and add `SNVS_LPGPR` **`BootDiag`** breadcrumbs — clear `SCB_VTOR`, `BASEPRI`, `FAULTMASK`, and pending NVIC interrupts in `Reset_Handler`, power down and gate `USBPHY1` before `PLL_USB1` lock, match QE `FLSHA1CR2` on FlexSPI1 reset, and surface `BootDiag:` markers in `opengp150 --audio-diag`
* **lcd,fw,emu:** 29-screen hardware LCD & emulator QoL audit (`tests/qol_lcd_tests.rs`):
  * Replace square rotary-knob box outlines with 2-pass circular scanline knobs (`r=15`/`r=14` in flash `.rodata`), move Looper `180s MN/ST` badge out of the timer path, open clean spacing before `DR:---` on the Classic FX Grid footer, fix `EDIT:On/Off` / `BACK:Home` / `BACK:Exit` hardware hints, vertically stack narrow Custom LCD `ActiveModel` cards, and center the Precision Tuner `MUTED`/`THRU`/`BYPASS` badge with clean `0c` offset formatting.
  * Fix `SW_BACK` double-pop skipping intermediate `Home`, preserve `StompGig`/`CustomMain`/`SetlistDeck` return pages across `SW_SAVE`, `SetlistDeck`, `AutoTrimWizard`, `EDIT`, and `DRUM`, and align 1:1 `--emulator` `K1–K3` bindings across `BlockParams`, `GlobalMenu`, `Looper`, `GlobalEqMenu`, `ExpMenu`, and `AutoTrimWizard`.
* **dsp,audio,core:** 48-scenario offline real-DI audio audit & deep parser hardening (`tests/qol_dsp_tests.rs`):
  * Tighten 8-amp built-in Whitebox real-DI level spread from `16.01 dB` to `12.67 dB` (`P002 Clean` `+2.55 dB`, preserving `-18 dBFS ± 2 dB` matched-gain calibration at `Gain=50, Master=50` and keeping `P001 Punky` unchanged with green DSP load) and fix `SHIMMR` reverb tail collapse so decays bloom monotonically with zero runaway feedback.
  * Eliminate panic/overflow sites across `ExpMorphTarget`, `SongEntry`, `StompTarget`, `UserFxSlotSummary`, `MicroDoublerState`, `AcousticSimState`, `BulkTransferEngine`, `NamA2LiteEngine`, and `FwNode` (malformed `.nam`/`.wav`/`.ogp`/`.amp`, corrupt `0xFF` flash chain orders, non-finite params, and orphan SysEx chunks).
* **ui,desktop:** Desktop Suite multi-viewport/multi-theme QoL & persistence audit (`tests/qol_ui_tests.rs`, `--desktop-qa-shots`):
  * Fix Whitebox signal-flow & Card F stage-card stacking, replace missing-glyph chevrons with painted vector triangles, move `OGP1` Share Code into a centered modal, wrap `Vault` & `Module Deck` in scroll areas, add the **`Daylight Studio`** light theme, and remove remaining hardcoded RGB color leaks.
  * Add double-click reset-to-default on knobs & Whitebox sliders, guarded keyboard shortcuts (`1–4` scenes, `[`/`]` preset step, `Esc` close modals), floating auto-fading toasts, unsaved `*` title indicator, offline Vault / empty Setlist states, active-drag stale-poll guard (`should_defer_remote_poll`), and full `DesktopPrefs` persistence (`ui_prefs.json`).
* **android:** Android Suite breakpoint, QoL, stability & persistence audit (`QolAuditTest.kt`):
  * Remove remaining hardcoded hex / Material purple colors in `StudioEqVisualizer`, raise all `< 44 dp` controls to `>= 44 dp`, add Portrait horizontal scroll on `SCENES` + ellipsis on long labels, add double-tap/long-press reset on knobs & Whitebox sliders, add non-blocking snackbar toasts and empty Setlist / Offline Demo Vault cards.
  * Add 8-key `StudioPersistedState` persistence across restarts, scoped `StalePollGuard` cooldown, clean transport/job shutdown on `ViewModel.onCleared()`, and malformed-input hardening in `AssetPrep` (incl. 15-slot NAM import clamp), `MiniJson`, `OgpBundle`, and `WhiteboxModels`.
* **ui,knobs,lcd,desktop,android:** redesign rotary quick-knob controls & selectors across GP-150 LCD/emulator, Desktop Suite, and Android Suite — smooth anti-aliased `270°` (`7:30`–`4:30`) circular dials with rounded arc caps, matte high-contrast palette with a single deliberate active accent, contrast-only active focus (removing red/square selection boxes and inner square bezels), plain typographic `Route:` status text, smooth anti-aliased round page dots aligned with `< P1/4 >`, strict 3-size tabular numeric hierarchy, connected segmented controls for discrete choices, and reduced-motion-aware `cubic-bezier(0.22, 1, 0.36, 1)` transitions (pure integer SDF `.rodata` LUTs on LCD with `0 B` DTCM/OCRAM overhead)
* **ci,release:** automate GitHub Release notes in `.github/workflows/build-release.yml` (`publish-release`) by extracting the exact matching tag section from `CHANGELOG.md` alongside `build_id` & `commit` metadata, falling back gracefully to GitHub auto-generated notes only if absent

## [0.6.0-hotfix.4](https://github.com/GalangKangin/OpenGP150/compare/v0.6.0-hotfix.3...v0.6.0-hotfix.4) (2026-12-29)

### Fixes & Improvements

* **boot,lcd,fw:** permanently fix post-flash warm-boot black screen & USB hang — replace blind mid-boot `SYSRESETREQ` inside `sanitize_dirty_bootloader_jump()` with clean in-place USB1/USBPHY1 detach + reset + early watchdog disable, hand FlexSPI1 to Boot ROM on `WIP=0` + Seq 0 (`0x03`), initialize ST7789V at datasheet-compliant `12 MHz` (`130 ms` warm recovery) before stepping to reliable `33 MHz` runtime bursts, and explicitly un-gate FlexPWM2 (`CCM_CCGR4[CG9]`) before backlight setup
* **usb,audio,fw:** fix quiet (`~-30 dBFS`) USB audio capture by decoupling the physical Master Volume pot (`output_vol`) from the DSP wet bus (`DspEngine::skip_output_vol_in_dsp = true` in firmware) so analog outputs scale smoothly with the Master knob while USB capture (`Ch 1-2` wet & `Ch 5-6` loopback) stays at full studio level even when headphone/main volume is turned down; raise `usb_rec_vol` taper to `80 = 0 dB` unity and `100 = +6 dB` boost for quiet clean tones
* **dfu,audio,lcd,fw:** add clickless audio cut-off before DFU / bootloader and post-flash resets (smooth zero-block fade, zeroed `DMA_TX_BUF`, ES8156 DAC soft mute + `-95.5 dB` + stopped SAI1 eDMA/I2S clocks) alongside a clear `"ENTERING DFU MODE / AUDIO MUTED - SAFE TO FLASH"` LCD confirmation screen
* **legal,cleanup:** remove remaining third-party trademark mentions across source code, docs, tests, and USB manufacturer string (`OpenGP150`), and expand the Trademark Leak Guard test across Core, Firmware, Desktop, Android, README, CHANGELOG, and website
* **exp,core,fw,lcd,ui,android:** fix `EXP 1-A <-> EXP 1-B` toe-switch getting stuck latched after pressing hard once (positive release hysteresis so relaxing back to resting `100%` unlatches reliably without rocking back to `0%`, 12-bit rail clamp, `35 ms` debounce, `350 ms` cooldown, and sensitivity scaling even with calibrated toe raw ADC). Add configurable **`EXP 1-B Target`** (`out[21]` upper nibble, `WIRE_LEN = 87` unchanged, legacy `0` decodes to `Wah Pos`), auto-engage/bypass for direct `EXP 1-B` effect targets, and **`EXP 1-B Target` + Toe-Press Sensitivity** controls across hardware LCD (`EXP_MENU_ITEMS = 16`), Desktop Suite, and Android Suite
* **lcd,simplified:** show a prominent color-coded routing pill (`ROUTE: L+R`, `ROUTE: L ONLY`, or `ROUTE: R ONLY`) directly below the EFX name on the `Simplified` rotary block-parameter screen (`UiPage::BlockParams`) and color-code the header route badge
* **whitebox,core,android:** upgrade all 8 built-in Whitebox schematic amps with studio-style **`Master`** power-amp tube warmth (phase-inverter & power-tube saturation, dynamic Miller/OT HF rounding, subtle reactive low-end bloom, and loudness auto-compensation) plus a separate clean post-amp **`Output`** dB trim (`p[11]`, `-18.0..+12.0 dB`, default `0.0 dB` preserving legacy preset levels) across Core, Firmware, Desktop, and Android
* **cab,punky,core,fw:** rebuild built-in dual-mic cab physics with cascaded 4th-order cone low-pass (`24 dB/oct`), re-voiced 4×12 body/mid warmth, dynamic `<200 Hz` cone excursion, pure-FIR baffle micro-reflections in `.sdram_bss`, and physical Mic A/B distance propagation delay; refine the `Punky` welcoming preset (`P001` for new users only / `P006` on live hardware) to a balanced dual-amp 57+121 pop-punk tone
* **tuner,cal,fw,lcd,emu:** add 2-page Precision Tuner quick knobs (`P1`: `INPUT`, `REF HZ 430–450`, `OFFSET -50..+50¢`; `P2`: `OUTPUT`, `DROP 0–4`, `IN GAIN`) with USB tuner input support and live footer dots; fix `Gain Calibration` (`AutoTrimWizard`) apply button and move `CLIP` indicator to post-trim/ADC-rail monitoring
* **suite,macos:** update local `GP-150 Custom Suite.app` metadata (`CFBundleShortVersionString = 0.6.0-hotfix.4`, `CFBundleVersion = 2026122901`), sync all 3 bundled binaries, and re-verify ad-hoc codesign

## [0.6.0-hotfix.3](https://github.com/GalangKangin/OpenGP150/compare/v0.6.0-hotfix.2...v0.6.0-hotfix.3) (2026-12-28)

### Fixes & Improvements

* **lcd,fw,emu,wasm:** fix `FSSD` (`UiPage::StompGig`) ↔ **Home Rig View** (`UiPage::Home`) navigation via shared `LcdNavState` helpers (`new_for_boot`, `sync_main_page`, `enter_home_from`, `back_from_home`) — pressing **PARA** on FSSD enters Home Rig View/config, pressing **BACK** from Home returns cleanly to FSSD (nested sub-menus step out `sub-menu → Home → FSSD`), pressing **BACK** while already on FSSD stays on FSSD instead of jumping to Home, turning **PARA** in FSSD continues switching presets directly, and exiting **Tuner** restores FSSD; mirrored identically across Firmware (`fw/src/main.rs`), Desktop Emulator (`src/emulator.rs`), and Web WASM Simulator (`crates/opengp150-wasm`)
* **ui,lcd-maker:** fix **Custom LCD GUI Maker (320×240)** viewport clipping, empty center gap, and vertical label collapse on Desktop (`src/ui.rs`) by clamping the window to the active viewport with fixed preview width + scrollable right editor pane, and deduplicate overlapping entries in the `Versions:` tab bar
* **nam,core,fw,ui,android,wasm:** fix 15-NAM slot indexing (`1..=15` ↔ `0..14` bank) across Core, Firmware, Desktop, Android, and Web WASM — eliminate slot 0/1 duplication, off-by-one dropdown shifts, hardcoded `17.0` (`10`-NAM) `AMP MIX` cap (raised to `7 + NAM_BANK = 22`), and legacy `NAM: Base` resurrection; audit `nam.rs` against upstream `NeuralAmpModelerCore` v0.6.1 and fix `output_level_dbu` gain calibration when `loudness` is absent (preserving lossless `f32` parity `<= 1e-5`)
* **ir,audio,fw,ui,android:** keep global Cab IR length (`512 | 1024 | 2048`, `GlobalSettings.ir_taps_pref`) authoritative across bank/preset/scene switches (with flash auto-save on panel IR resolution edits) and bind Engine Telemetry's `44.1 / 48.0 kHz` toggle to the shared context-menu handler on Desktop and Android
* **scenes,proto,fw,ui,android:** fix BLE/USB Scene Mode (`S1–S4`) desync for chain-tile bypass states and open parameter controls — emit the union of all `(slot, param)` keys overridden across `S1..S4` with effective values in `SceneSyncEvent` v1 (`SCENE_MAX_OVERRIDES = 32`, `flags & 0x04` `overrides_truncated`), add `CMD_CUSTOM_SCENE_SYNC` (`sub = 0`) fallback polling, and apply remote scene updates immediately on Desktop and Android with zero TX echo write-back
* **tuner,dsp,fw:** expand tuner pitch-detection ring to `4,096` samples in `.sdram_bss` (`TUNER_DEC4_LEN = 1024`, freeing `4 KiB` of `.ocram_bss`) with DC-removed McLeod Pitch Method down to `~27.3 Hz`, accurately detecting drop-tuned guitar/bass fundamentals (`A#1 = 58.27 Hz`, `B0 = 30.87 Hz`) with zero sub-70 Hz pre-tuner HPF
* **lcd,ui,android:** default new users to **`Simplified`** Rig View (`STARTUP_VIEW_SIMPLIFIED = 1`, preserving legacy `< 81 B` saved configs at `0`) and add crisp native `1 px` FX category/action icons to Stomp Mode tiles across GP-150 LCD, Desktop Suite, and Android Suite

## [0.6.0-hotfix.2](https://github.com/GalangKangin/OpenGP150/compare/v0.6.0-hotfix.1...v0.6.0-hotfix.2) (2026-12-26)

### Fixes & Improvements

* **fw,p-vol:** fix `P-VOL` (`output_vol`) snapping back to `0` when adjusted digitally in `Simplified` or `Custom` LCD views while the physical Master pot sits at its zero end-stop — track `last_seen_output_vol` in `firmware_main()` so digital changes reset `master_moved` and latch the current pot reading, gate the physical pot end-stop snap behind `pot_delta >= 6`, and update `OUT_TRIM_BITS` / `last_seen_output_vol` when the physical pot moves
* **lcd,ui:** clean up **`Simplified`** Rig View (`UiPage::Home` + `startup_view = 1`) — replace body stereo meter, `CLIP`/`LIVE`, `E1A`, `VOL`, and footer clutter with the slim `y = 0..4` top-edge split gain meter, header at `y = 4..28`, spacious `2×6` signal chain (`44×40` tiles), model/scene banner, and the **3-parameter high-contrast filled bar quick-knob dock** (`y = 177..239`); classic **`Rig View` (`0`)** remains untouched and the Tuner overlay continues to render normally
* **tests:** add Simplified Rig View rendering assertion covering the top-edge meter and 3-column bar dock in `tests/lcd_nav_tests.rs`

## [0.6.0-hotfix.1](https://github.com/GalangKangin/OpenGP150/compare/v0.6.0...v0.6.0-hotfix.1) (2026-12-26)

### Fixes & Improvements

* **scenes,proto,ui,android:** fix Scene Mode (`S1–S4`) effect enable/bypass desync in Desktop and Android Suites — overlay live `self.dsp.slots[s]` (`enabled`, `effect_id`) and active scene overrides in `CMD_PRESET_READ` without mutating base presets, extend `CustomTelemetry` (`38 → 40 B`, backward-compatible decode `>= 36 B`) with `active_scene` and `scene_valid`, add unsolicited single-frame `CMD_CUSTOM_SCENE_SYNC` (`0x330E1`, `SceneSyncEvent`) pushed over USB and BLE on every scene change, and apply updates reactively in Desktop (`src/link.rs`, `src/ui.rs`) and Android (`UsbMidiTransport`, `BleMidiTransport`, `MainViewModel`) with strict remote-origin echo guards
* **lcd,fw,emu,wasm:** stage-focused **`Simplified` (`FSSD`)** LCD UX upgrade while keeping the classic **`Rig View`** verbatim — **`Rig View` (default, `0`)** preserves the original Home Rig screen (classic header, body stereo meter with `CLIP`/`LIVE` badge, EXP/VOL readout, `y = 219` status footer, and classic `y = 197` 3-parameter cyan text row now driven by customizable `Rig K1–K3`); **`Simplified` (`1`)** adds the full-screen stage Stomp Deck with a slim `4 px` split top-edge live Input/Output gain meter (`y = 0..4`) with decaying peak-hold dots, thick high-contrast 3-column filled bar quick-knob dock (`#1E232B` card, `10 px` cyan/amber bars, bold white values), explicit `return_screen` / `tuner_return` routing (`FSSD/Home → Tuner → Exit` restores exact originating screen), and dedicated `PARA` preset browsing without moving Home Rig's cursor
* **global,ui,android,lcd:** move **`Default View`** under **`SYSTEM`** (`Device & Firmware`) across GP-150 LCD, Desktop Suite, and Android Suite with classic **`Rig View` as default (`0`)**, **`Simplified` (`1`)**, and **`Custom` (`2`)**; extend `GlobalSettings` (`WIRE_LEN: 81 → 87`, backward-compatible decode `>= 21 B`) with customizable 3 quick knobs (`K1–K3`) covering global targets, follow-selected-block live names, and **direct per-slot parameter bindings (`20..=235` = all 12 slots × 18 params)** across all 3 views via a categorized click-to-pick **Parameter Picker** in Desktop and Android Suites
* **lcd-maker,proto,fw,ui,android:** add an interactive **Custom LCD GUI Maker** (`CMD_CUSTOM_LCD_LAYOUT = 0x330E0`, `CustomLcdLayout` `223 B` `OGL1`+CRC16 persisted atomically at `FLASH_SAVE_BASE + 256` with zero extra flash sectors) with 15 widget kinds (`TopMeter`, `BodyMeter`, `PresetTitle`, `StatusIcons`, `ScenePills`, `SignalChain`, `StompTiles`, `QuickKnobDock`, `SingleParam`, `BpmBadge`, `ExpVolBadge`, `ActiveModel`, `FooterHints`, `TunerStrip`, `CustomText`), 4 one-click **Factory Templates** (`Classic Rig`, `Simplified Stage`, `Big Stage`, `Tone Dashboard`), drag/resize `4 px` snap editing, live pixel-exact `render_ui_frame` Desktop preview, Compose `Canvas` Android preview, and firmware `UiPage::CustomMain` rendering (`--emu-snapshot custom`)
* **lcd,knobs,fw:** fix `Rig K1–K3` / `Simp K1–K3` clamping direct slot+param IDs (`20..=235`) to `Blk P6` and replace flat `SYSTEM` knob rows with a dedicated **`Quick Knobs >`** sub-menu (`UiPage::QuickKnobMenu`, `Rig / Simp / Cust K1–K3` + `Reset Rig / Simp / Cust`), operable via `PARA` spin/press and `K1–K3`, cycling only active preset targets and displaying real `CAT:Param` labels (`--emu-snapshot quickknobs`)
* **lcd,fw,pwm:** fix ST7789V / FlexPWM2 warm-boot post-flash black screen (`LPSPI4` at `44 MHz`, `SWRESET` `0x01` + `125 ms`, `SLPOUT` `0x11` + `125 ms`, clearing residual `SWCOUT` / `DTSRCSEL` / `DISMAP` / `OCTRL` / `FSTS` registers before enabling backlight PWM) and clear stale `SCB_SHCSR.SVCALLPENDED` / fault-pending bits (`0xF << 12`) on warm bootloader jumps to prevent `FAULT VEC=011`
* **lcd,icons:** replace stretched `16×12` 2× bitmaps on the 2×3 Global Settings tile grid with crisp, native-pixel `1 px`-stroke geometric icons stored in flash `.rodata`

## [0.6.0](https://github.com/GalangKangin/OpenGP150/compare/v0.5.3-hotfix.5...v0.6.0) (2026-12-25)

### Highlights

* **usb,dsp,fw,ui,android,scripts:** add **External USB FX Loop Co-Host** (`USB_MODE_FX_LOOP = 3`, `CAT_USB_FX_LOOP = 13`, `0xE40D_0001`, `CustomFwInfo::USB_FX_LOOP = 1 << 1`):
  * Routes stereo insert send/return between any two DSP slots at `48 kHz` High-Speed UAC2 (`Ch 1–2` send / `Ch 3–4` dry DI / `Ch 5–6` post-FX wet capture; `Out 1–2` return) with 8-block settling, smooth mute/crossfade transitions, underrun/drop counters, and single-slot capability guards across Firmware, Desktop Suite, Android Suite, LCD, and Emulator.
  * Adds USB-MIDI SysEx external DSP host protocol (`opengp150_core::ext_host`, `OGH` v1 `STATUS`/`ENTRY`/`LOAD`/`SET`) with dedicated on-pedal LCD browsing/parameter panel, headless Linux/Pi `mod-host` bridge (`scripts/opengp150_ext_host.py`), unit tests, and [docs/EXTERNAL_HOST.md](docs/EXTERNAL_HOST.md).
* **trrs,dsp,fw,ui,android,lcd:** implement **TRRS Headset Mic Input** (`SAI1_RX_DATA02` stereo/dual-mono mic digitized by JieLi `U12` via `RMT_SYS 0x001D = 1`, hardware-verified bit-for-bit against stock `V1.1.1`):
  * Adds backward-compatible `GlobalSettings` trailing bytes `77..79` (`WIRE_LEN = 80` unchanged): `trrs_mic_enabled`, `trrs_mic_vol` (`0..=100%`, default `80%`, `vol + 1` encoding preserving legacy flash `0 -> 80%`), and `trrs_mic_route` (`0 = Phone / Camera`, `1 = Monitor Live`, `2 = USB Ch 3–4 Only`).
  * Adds `no_std`, ITCM-resident `TrrsMicProcessor` (1-pole ~80 Hz DC-blocking HPF, click-free 8 ms per-sample volume ramp, C1 soft-clip ceiling `< 0.98`, zero bleed when disabled) and `trrs_mic_routing` guaranteeing `USB_MODE_FX_LOOP` Ch 1–2 loop send is never polluted.
  * Wires `TRRS Mic`, `Mic Vol`, and `Mic Out` across the GP-150 2×3 LCD Global Menu (`AUDIO` block, `32` items total), Emulator, Desktop Suite (`Audio` card), and Android Suite (`AudioSettingsBlock`) with automatic `HP Mode = TRRS` sync.
* **web,wasm:** replace the static JS preview on the OpenGP150 website (`docs/index.html`) with a **Live Interactive Rust-to-WASM Firmware Simulator** (`crates/opengp150-wasm` -> `docs/wasm/opengp150_fw_sim.wasm`, `< 500 KiB`, zero npm/wasm-bindgen) running the real `opengp150-core` `FwNode`, `DspEngine`, and `lcd_ui::render_ui_frame` pixel-for-pixel in the browser with 11 real screens and live guitar strum DSP metering.

## [0.5.3-hotfix.5](https://github.com/GalangKangin/OpenGP150/compare/v0.5.3-hotfix.4...v0.5.3-hotfix.5) (2026-12-25)

### Fixes & Improvements

* **whitebox,cab,dsp:** rebalance all 8 built-in schematic amp models, `ReactiveLoadState`, `cab_spec()`, and `MicBranchFilter` proximity to eliminate stacked sub-100 Hz boominess (`+15..+20 dB` -> balanced IRL enclosure/impedance response); tighten `Brit Stack 800` (remove nonexistent Depth, rebalance `470k||470pF` peaker + TMB) and `Dual Tread Ch2/Ch3` (interstage bass tightening + lower modern thump); update custom `.amp` whitebox peak meters and support `AMP MIX` (`cat == 12`) in `CAB = Matched` resolution
* **presets,scenes:** refine `Punky` factory opening preset (`P001` seeded ONLY for new users on blank flash or explicit factory reset — never replaces an existing user's saved `P001`) with `Dyn 57` + `Rib 121` dual-mic blend, tighter cab/EQ lows, and properly synced `S1..S4` scenes
* **calibration,codec,ui,android:** rename `Auto Trim` -> **`Gain Calibration`** and fix broken raw guitar ADC input metering across GP-150 LCD, Desktop Suite, Android Suite, and Emulator: stop runtime `set_adc_pga_trim()` calls that caused double attenuation and wrote `ES7243E` `0x08` (LRCK divider!), track full-range dual-gain `raw_adc_block_peak` with hold-until-read UI/host latches, slow `input_peak` decay, animate the LCD wizard smoothly at ~16 fps with a dB-scaled `-60..0 dBFS` meter, poll `CMD_CUSTOM_EXT_DIAG` (`0x330EB`) directly on Desktop (`50 ms`) and Android (`100 ms`), and use idempotent absolute `recommend_gain_calibration_db()` targeting `-6 dBFS`
* **docs,ci:** add zero-dependency `scripts/sync_docs.py` (version/Build ID sync + 10-screen emulator screenshot regen + CI consistency check wired into `.github/workflows/build-release.yml`) and sync `README.md`, `docs/index.html`, `linux-qt/`, and `android/` manifests
* **lcd,fw:** replace direct-to-GRAM pixel draws with a composited `320×240` SDRAM shadow framebuffer (`LCD_FB`), 8-band dirty-rect tracking with span coalescing, bounded ST7789V TE VSync (`wait_te_vsync_bounded`), fast 16-bit TX-only FIFO bursting (`LPSPI_TCR_RXMSK = 1 << 19`, `TXWATER = 8`) with timeout bailout, and incremental Gain Calibration redraws (`render_auto_trim_wizard_incremental`) to eliminate flicker/tearing and speed up LCD updates under DSP load
* **ui,android,lcd,emu:** refactor Global Settings into the 6-block canonical architecture across Desktop (`src/ui.rs`), Android (`SettingsBlocks.kt` / `Screens.kt`), GP-150 LCD (`lcd_ui.rs` / `fw/src/main.rs` 2×3 category tile grid), and Emulator (`src/emulator.rs`) with sticky filter pills, responsive 1/2-column grids, dynamic theme tokens only, and zero dropped settings
* **lcd,fw:** fix boot splash horizontal black lines in `crates/opengp150-fw/src/lpspi.rs` by clearing `TXMSK|RXMSK|CONTC|CONT` (`0xF << 18`) in `lpspi_set_frame_bits()`, flushing TX/RX FIFOs cleanly on burst exit, and compositing `lcd_draw_boot_splash_init()` via `LCD_FB`

## [0.5.3-hotfix.1 – 0.5.3-hotfix.4](https://github.com/GalangKangin/OpenGP150/compare/v0.5.2-hotfix.1...v0.5.3-hotfix.4) (2026-12-25)

### Highlights

* **nam,dsp,fw:** DTCM-mirrored tap-outer `NAM A2-Lite` kernel (`-18.3%` NAM cycles, `<= 1e-5` `f32` parity), `tiles8` kernels reclaiming `40 KiB` ITCM, and `P001` CPU reduced from `64.5%` to `58.5%`
* **sdk,fx:** C/C++ `.ogfx` Custom Effect Plugin SDK (8 persistent slots, watchdog auto-bypass, D/I-cache flush, live 12-category classification)
* **linux,emu:** native `linux-qt` (Qt6 Widgets) suite, 1:1 Desktop Hardware Emulator (`--emulator` / `--emu-snapshot`), and 2-step armed Full Factory Reset
* **fw,ci:** fixed warm-boot & cold-boot HardFaults (`hal.rs`, `clocks.rs`, `flexspi.rs`, `main.rs`) and removed Release Please in favor of direct `v*` tag releases

## [0.5.2-hotfix.1](https://github.com/GalangKangin/OpenGP150/compare/v0.5.2...v0.5.2-hotfix.1) (2026-12-18)

### Features & Fixes

* **midi,bt,fw:** unify multi-action MIDI CC & footswitch engine across `TRS`, `USB`, and RFC 7612 `BLE MIDI` (`BleMidiParser` running status + multi-event + SysEx support), add `MultiBlockBypass` (`block_mask: u16`), exclusive `SlotABSwap` (`5 ms` click-free crossfade), `Tuner Toggle`, 4-tap running-average `Tap Tempo` (`2.5 s` timeout), `Scenes`, `Looper` control, `Toggle on Press | Follow CC | Momentary` trigger modes, external TRS `FS1/FS2` stomp routing, and 1-click **`4-Switch MIDI (A-D)`** quick template; add low-latency Desktop & Android **BT MIDI Controller Bridge** for wireless foot controllers
* **ui,android:** add **`Visual | List`** GUI mode to Stomp / MIDI settings on Desktop and Android (`FS A/B` + `SW A..D` + `M7..M12` strip, live incoming MIDI dot, one-tap `MIDI Learn`, tappable **2x6 FX Module Icon Grid** with cyan check badges, `A/B Swap`, `System` tiles, `Param CC`, and adaptive landscape/tablet split)
* **android,ota:** add direct **Android USB-C OTG Firmware Updater** supporting App Mode bulk transfer, Mode 2 USB Bootloader (`0x0187`), full `HtfwValidator` pre-flash verification (`--verify-fw` parity), `FLAG_KEEP_SCREEN_ON`, confirmation dialogs, GitHub Release downloads, and local `.bin` file selection alongside BLE OTA
* **tests,docs:** add automated BLE MIDI, multi-block toggle, A/B swap, Tuner, Tap Tempo, Kotlin HTFW verifier / Mode 2 framing, algorithmic DSP latency, and live hardware compute/USB-MIDI RTT benchmarks documented in `README.md`

## [0.5.2](https://github.com/GalangKangin/OpenGP150/compare/v0.5.1-hotfix.3...v0.5.2) (2026-12-18)

### Features & Performance

* **nam,dsp,fw:** integrate `tone-3000/nam-a2-engine` Cortex-M7F optimizations (`T=6` / `T=12` register-tiled kernels in ITCM and `O(1)` closed-form `prewarm_a2_lite_constant` / `prewarm_a2_lite_instant` replacing 6,347-sample silence prewarm)
* **nam,model,android:** full parity with original NAM A2 Desktop and `sdatkinson/NeuralAmpModelerCore` `Sequential` models — `SlimmableContainer` `max_value <= 0.5` & per-key metadata inheritance, `Norm OFF` unity / `±24 dB` calibration, `AMP MIX` Branch B single-gain fix, Desktop `A2FullEngine` (`8ch x 23L`, `12,146` weights) `.nam`/`.namb` distillation, Android `.namb` A2-Lite loader, nested `Sequential` flattening, validation (non-empty `weights`, sample-rate & channel-link checks), metadata isolation from `Linear` cabs, `f64` convolution of trailing consecutive `Linear` cab stages, and multi-stage `Sequential` distillation
* **fw:** add a dedicated `5/5 VERSION & FW INFO` page to the on-device GP-150 LCD Help Guide

### Bug Fixes

* **ota,ui,android:** recognize post-release `-hotfix.N` tags as newer than their base release (`0.5.1-hotfix.N > 0.5.1`) and automatically check GitHub Releases on Desktop and Android Suite startup, surfacing both Firmware and Suite updates even when GP-150 is offline

## [0.5.1-hotfix.3](https://github.com/GalangKangin/OpenGP150/compare/v0.5.1-hotfix.2...v0.5.1-hotfix.3) (2026-12-17)

### Bug Fixes

* **windows,ui:** fix Windows 11 startup by enabling the wgpu `dx12` backend (eframe/egui-wgpu pulled wgpu with default features off, so the Windows build had no wgpu backend at all and always fell back to OpenGL, failing on clean Windows 11 / Microsoft Basic Display Adapter with `egui_glow requires opengl 2.0+`), pick a DX12 adapter by preference (Discrete > Integrated > Virtual > CPU/WARP) so software rendering works without a GPU driver, link the MSVC CRT statically (no `VCRUNTIME140.dll`, fixes `0xC0000135`), and default to a 1080x680 window with auto-collapsed sidebar and a visible knob value field

## [0.5.1-hotfix.2](https://github.com/GalangKangin/OpenGP150/compare/v0.5.1-hotfix.1...v0.5.1-hotfix.2) (2026-12-15)

### Bug Fixes

* **exp,controls,fw,ui,android:** fix External EXP pedal (`EXP2`) Wah/PitchBend activation by pressing the pedal (`exp2_auto_engage` default `5%` encoded in `GlobalSettings` spare byte `63`, auto-promoting `exp_source` to `Both` when selecting `Ext EXP`, heel/toe endpoint snap at `0%`/`100%`, Volume block auto-bypass guard, reverse-polarity TRS calibration fix, and LCD/Desktop/Android `EXP2` controls)
* **ui,android:** fix Windows rotary dial drag stalling (continuous unsnapped drag accumulator supporting vertical + horizontal movement), clean mouse wheel stepping without scrolling parent panels, double-click / click-value inline numeric entry (with unit parsing such as `dB`, `k`/`kHz`, `s`->`ms`, `%`), and right-click / `Alt+Click` reset across Desktop and Android

## [0.5.1-hotfix.1](https://github.com/GalangKangin/OpenGP150/compare/v0.5.1...v0.5.1-hotfix.1) (2026-12-14)

### Features

* **drums:** real CC0 drum kit (see `CREDITS.md`) with punchy clicky kick, lock-free ISR drum engine, drums follow `MASTER`, `Hold DRUM` opens Drum Menu (style / metronome-only / global BPM), skate-punk style (1/8 hats, kick-snare-kick-kick-snare), and `1/4, 1/8, 1/2, 1/8T, 1/16` subdivisions (Delay `Sync` gains `1/2`)

### Bug Fixes

* **nam:** add bit-exact-below-threshold out-of-distribution input guard on NAM / AMP MIX / CAB NAM so very loud plucks no longer collapse into raw low-end bleed; soft-limit Green Skreamer/Yellow OD output rail
* **controls:** fix stuck PARA encoder
* **tempo:** isolate drum/global BPM from time-based effects (no more delay drift after leaving the drum screen), stable tempo across preset switches (no skipped beats)
* **fw:** warm-reboot black-screen / USB fixes

## [0.5.1](https://github.com/GalangKangin/OpenGP150/compare/v0.5.0-alpha...v0.5.1) (2026-12-14)

### Features

* **dsp:** upgrade all `DST`, `COMP`, `WAH`, `MOD`, `DLY`, `RVB`, and `NR` effect engines to 1:1 hardware circuit topologies (`720.5 Hz` non-inverting soft-clipper + active gyrator tone & `+20 dB` clean boost taper on Green Skreamer 9/808, ganged clean-blend on Golden Mythos `+22 dB`, reverse `Filter` + slew-limited Alley Rodent, `+18/+24 dB` true boost headroom, 2-stage Opto release, inductor Wah Q narrowing, BBD chorus/delay progressive damping, 2-stage Spring drip, and `<1 ms` Noise Gate)
* **dsp,ui,android,fw:** add **Gapless Gigging Scenes (`S1..S4`)** with `5 ms` crossfade, MIDI `CC#69`, `OGS1` flash persistence, and `Scenes`/`Hybrid` footswitch modes
* **looper,sdram,ui,android:** implement **3-Minute (`180 s`) Hardware Looper** in external SEMC SDRAM (`8,640,000` `i16` TPDF-dithered samples, `45 s` undo, `5 ms` seam splice, `Pre-FX | Post-FX` routing, MIDI `CC#60..63`, LCD/Desktop/Android UI)
* **nam,cab:** upgrade `NamA2LiteEngine` & `CAB`/IR loader to full Gateway v1.1 (`v0.6.1`) compatibility (`0.5.x..0.7.0`, `SlimmableContainer` 8-ch/3-ch, `#300` prewarm, `#301`/`#315` validation, `.nam` Linear/Stereo IRs & `Sequential` rigs)
* **clocks,pmu:** add Global **`EXTREME` (`864 MHz`)** session-safe CPU mode (`DCDC_REG3 = 1.400 V` stepped ramp + `TEMPMON` `>=85°C`/`>=90°C` & unplugged `<3500 mV` safety guard)
* **controls,ui,android:** context-aware `FS A + FS B` hold (`Main` -> 3-Min Looper, `Stomp Deck` -> cycle FS Mode), `Stomp Deck` `EDIT` quick-help popup, and paginated 4-page `Global -> Help Guide` on the GP-150 LCD
* **midi,ui,android:** allow assigning Scenes (`S1..S4`, `Scene+`, `Scene-`), Looper (`Rec/Play`, `Stop`, `Level`), Global params (`0xFB`), and all 18 block parameters (`0..=17`) across Stomp targets & MIDI CC maps with 1-click MIDI Learn Scene

### Bug Fixes

* **pmu,fw:** fix hardware `GPIO1[11]` charger status polarity (`1 = charging, 0 = done`) matched to stock `V1.1.1`, add `2.5 s` clock-step load-sag hold, gate active charging cleanly on PMU charge path, and raise `LPUART1`/`LPUART5` NVIC priority `(1, 0)` to eliminate 4-byte RX FIFO overruns on CH641 PMU & TRS MIDI under heavy DSP load
* **hal,fw:** explicitly disable unused bootloader MPU regions `9..15` during `system_init()` for clean warm reboots
* **bt,sai,clocks:** fix Bluetooth A2DP stereo slip/polarity imaging (`BtStereoAligner`), move `DCDC_REG3` DVFS ramping outside `with_irq_off` (`< 30 µs`), lower `SAI_TCR1`/`RCR1` watermarks (`16 -> 4`), stream BT audio through muted preset/FX switches, and throttle idle `lpspi1_service` polls
* **controls,core:** fix `Norm 1.0` jumping 2 steps from off-grid decimals (`floor_f32`/`ceil_f32`), remove `* 2` Looper knob multiplier (`1%` steps), clamp menu cursors to single steps, and debounce encoders (`FILT = 0x07FF` + `EncoderFilter`)
* **tests:** gate physical USB-C hardware benchmarks behind `--features hw-tests` so default `cargo test --release` passes cleanly with `0 ignored`

## [0.5.0-alpha](https://github.com/GalangKangin/OpenGP150/compare/v0.4.1-alpha-hotfix.3...v0.5.0-alpha) (2026-12-08)

### Features

* **dsp,ui,android:** add `Mono | Stereo` (`Out Mode`, `param_idx = 15`) toggle and Mono DSP fast paths for Modulation (`MOD`) and Reverb (`RVB`) across Firmware DSP, LCD, Desktop Suite, and Android Suite
* **dsp:** optimize lossless Preset 1 (`P001`) Cortex-M7F DSP pipeline (ITCM hot placement, 4-way FPU accumulator reductions, and cache locality)

### Bug Fixes

* **dsp,pitch_bend:** replace Red Bend Pitch Shift pitch shifter with pre-shift anti-aliased WSOLA (`wsola_find_phase_match` + `run_pitch_bend_stereo`)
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
