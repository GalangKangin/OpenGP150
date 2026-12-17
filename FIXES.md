# FIXES.md — OpenGP150 Windows 11 fixes (v2, tested in a clean Win11 LTSC VM)

## Root causes found by testing the Windows build
1. **Missing VCRUNTIME140.dll** — release EXEs imported the dynamic MSVC CRT, so a clean
   Windows 11 install (no VC++ 2015-2022 redistributable) died with 0xC0000135.
2. **The wgpu renderer had no Windows backend compiled in** — eframe 0.31 / egui-wgpu 0.31
   depend on `wgpu 24` with `default-features = false` and enable only `metal`, `webgpu`,
   `wgsl`. `dx12` is a wgpu feature; without it wgpu-hal's DX12 backend is not compiled, so
   on Windows `enumerate_adapters()` returned 0 adapters and `request_adapter` always failed
   ("no suitable adapter found") regardless of the GPU. The Suite therefore *always* fell
   back to OpenGL (glow). That is why it works on typical Windows 10 machines (vendor
   OpenGL ICD) and fails on Windows 11 / VMs with only the Microsoft Basic Display Adapter
   ("egui_glow requires opengl 2.0+"). This was the actual "works on Win10, broken on Win11".

## Changes (working tree)
- `Cargo.toml`: `[target.'cfg(windows)'.dependencies] wgpu = { version = "24",
  default-features = false, features = ["dx12"] }` (comment included). Re-enables the DX12
  backend in the Windows build.
- `Cargo.lock`: regenerated part — gpu-allocator 0.27 now resolves `windows 0.58` instead of
  0.56 (midir 0.10 pins windows 0.56, which made wgpu-hal's dx12 code fail to compile with
  E0277/E0308 in `wgpu-hal/src/dx12/suballocation.rs`). `cargo update -p gpu-allocator --recursive`.
- `.cargo/config.toml`: `[target.x86_64-pc-windows-msvc] rustflags =
  ["-C","target-feature=+crt-static"]` → static CRT, no VCRUNTIME140.dll.
- `src/ui.rs`:
  - new (windows-only) `wgpu_options_with_software_fallback()`: custom
    `native_adapter_selector` ranking Discrete > Integrated > Virtual > CPU (WARP) so the
    Suite starts on the DX12 WARP software adapter when no GPU driver exists.
  - `launch_suite_gui()`: uses those wgpu options on the wgpu path (glow fallback unchanged).
  - default window 1080x680 (min 1000x660) so it fits 1366x768 / 1280x800 laptops.
  - `sidebar_auto_checked`: sidebar starts collapsed when the window is < 1160 px wide
    (top-bar toggle still works).
  - knob value pill: visible border + `pal.canvas` fill, 64px min width (was invisible/58px).
  - helper gated with `#[cfg(target_os = "windows")]` (eframe's wgpu feature is windows-only
    in this Cargo.toml, so Linux builds failed without the gate — caught by qwen review).

## Verified
- `cargo check -p opengp150` (Linux host) OK.
- `cargo xwin build --release -p opengp150 --target x86_64-pc-windows-msvc` OK (1m21s).
- New EXE import table has no VCRUNTIME140.dll (only system DLLs).
- VM: Windows 11 Enterprise LTSC 26100, Microsoft Basic Display Adapter, test dir with NO
  Mesa/opengl32.dll → Suite starts, renders the Rig UI via DX12 WARP (screenshot saved).
- (reverted) knob drag sensitivity 150 → 400 px was tried; upstream integration test
  `rotary_knob_drag_accumulator_and_input_parser` (tests/gp150_tests.rs:14137) guards the
  hotfix.2 high-Hz drag feel (250 × 0.5 px frames must reach > 0.80), so CI failed. Coarse
  sensitivity is back at 150 and `cargo test -p opengp150 --test gp150_tests` passes.
  Lesson: run `cargo test` before pushing, not just `cargo build`.

## Still open / ideas
- Other tabs (Vault / Inspector / MIDI Mapper) not re-checked at narrow widths.
- WARP is CPU rendering (expect low FPS on GPU-less machines); only the first frame was
  exercised, not long sessions.
- CI: add a check that the Windows job logs `+crt-static` and that `dx12` stays enabled
  (e.g. `cargo tree -e features -p opengp150 --target ... | grep dx12`).
