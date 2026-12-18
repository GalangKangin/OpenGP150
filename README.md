# OpenGP150

[![Release](https://img.shields.io/badge/Release-v0.5.2-orange.svg?style=flat-square)](https://github.com/GalangKangin/OpenGP150/releases)
[![License: GPL v3](https://img.shields.io/badge/License-GPLv3-blue.svg?style=flat-square)](LICENSE)

**Status:** Release `0.5.2` · **License:** GNU General Public License v3.0 (`GPL-3.0-only`) <!-- x-release-please-version -->

Open-source (**GPL-3.0-only**), clean-room bare-metal firmware, real-time guitar DSP engine, desktop controller suite, IR/NAM librarian, whitebox circuit modeler, and `HTFW` package builder/verifier for the **Valeton GP-150** multi-effects processor (NXP i.MX RT1062 Cortex-M7F @ `528–792 MHz` `AUTO` DVFS & `864 MHz` `EXTREME` mode).

> **Read [docs/HARDWARE_SAFETY.md](docs/HARDWARE_SAFETY.md) before flashing physical hardware.**  
> Always validate images with `opengp150 --verify-fw <bin>` and confirm `SAFE FOR PHYSICAL GP-150 HARDWARE` prior to flashing.

---

## Workspace Architecture

| Crate | Target | Role |
| :--- | :--- | :--- |
| **`crates/opengp150-core`** | `#![no_std]` | Shared firmware core: CRC-8 (`0x31`), `DataXfer` (`0xEFFE`) SPI1 framing, 12-slot stereo DSP engine (`48 kHz`, `64`-sample blocks), Official NAM A2-Lite WaveNet engine, UPOLS FFT cabinet IR engine, 8 built-in whitebox schematic amp models + custom `OWBX` v1 `.amp` loader, nibble-encoded USB-MIDI SysEx (`0x33011`..`0x330FF`), CH641 PMU / Jieli BT protocol, UAC2 USB audio, and FCB/FLASH layout definitions. |
| **`crates/opengp150-fw`** | `thumbv7em-none-eabihf` | Bare-metal Cortex-M7F firmware targeting the GP-150 memory map (`ITCM @ 0x00000000`, `DTCM @ 0x20000000`, `OCRAM @ 0x20200000`, `XIP/SDRAM @ 0x80000000`) and peripherals (`FlexSPI1`, `SAI1` + `eDMA`, `LPSPI1` BT/PMU, `LPSPI4` TFT LCD, `USB1`, `IOMUXC`, `ADC`/`PWM`). |
| **`crates/opengp150-recover`** | `thumbv7em-none-eabihf` | OCRAM recovery & RAM flash-loader payloads loaded via NXP ROM Serial Downloader Protocol (`SDP`, VID `0x1FC9` / PID `0x0135`) for Sector 0 FCB recovery and SPI NOR status diagnostics. |
| **`opengp150`** (`src/`) | Host (`macOS` / `Linux` / `Windows`) | Desktop controller GUI (`gp150-suite`, `eframe`/`egui`), console CLI (`opengp150`), LZO1X-1 compressor, `HTFW` v1 `.bin` builder/verifier (`--pack-fw` / `--verify-fw`), Mode 2 firmware flasher (`--flash-fw`), SDP recovery tools, `.wav` IR & `.nam` A2-Lite preparer, and `OpenGP150-FW (Virtual)` host testbed. |
| **`android/`** | Android (`minSdk 26`, `targetSdk 35`) | Native Kotlin + Jetpack Compose companion app (`OpenGP150 Companion`) supporting USB-C OTG Bulk EP3, **USB-C OTG Firmware Updater**, Bluetooth LE MIDI, **BT MIDI Controller Bridge**, Demo simulator, Rig Editor, **Visual MIDI & Stomp Deck**, MIDI CC Mapper & Learn, NAM/IR Vault, and Tuner/Global Settings. |

---

## Key Features

- **12-Block Real-Time Stereo DSP Engine (`48 kHz`, `64`-sample block):**
  - 1:1 analog/studio circuit topologies across Overdrive/Distortion/Fuzz (`720.5 Hz` non-inverting soft-clipper & `+20 dB` boost taper, ganged clean-blend, reverse-filter slew-limited distortion, passive/active tone stacks), 2-stage Opto/VCA/FET dynamics, inductor Wah, BBD Chorus/Flanger/Delay, Spring/FDN Reverb, `<1 ms` Noise Gate, **`AMP MIX`** (Dual Amp / Dual NAM A+B), **`5-Band Parametric EQ`**, **`Stereo Delay`**, **Gapless Gigging Scenes (`S1..S4`)**, and a **`3-Minute` (`180 s`) SEMC SDRAM Hardware Looper** (`Pre-FX | Post-FX`).
  - Hardware-safe **`AUTO` (`528–792 MHz`)** + session **`EXTREME` (`864 MHz @ 1.400 V`)** DVFS with `TEMPMON` thermal/battery safety guard, glitch-free Bluetooth A2DP stereo alignment (`BtStereoAligner`), and debounced `Norm 1.0` / `Fine 0.1` encoder stepping (`EncoderFilter`).
- **Unified Multi-Action MIDI Engine, Visual Stomp GUI, Footswitches & Help Guide:**
  - Simultaneous `USB-MIDI`, RFC 7612 **MMA `BLE MIDI`**, and **`TRS MIDI`** (`LPUART1` on `EXP/FS` jack mode `2`), plus a Desktop & Android **BT MIDI Controller Bridge** for wireless BLE MIDI pedals.
  - Multi-action switch & MIDI CC assignments: **Multi-Block Toggle** (e.g. `DLY + RVB`), **Exclusive A/B Block Swap** (`AMP ↔ NAM` with click-free `5 ms` crossfade), **Tuner Toggle**, 4-tap running-average **Tap Tempo** (`2.5 s` timeout), **Scenes (`S1..S4`, `Scene+`, `Scene-`)**, **Looper (`Rec/Play`, `Stop`, `Undo/Clear`, `Level`)**, **`Toggle on Press | Follow CC | Momentary`** trigger modes, 1-click **`4-Switch MIDI (A-D)`** quick setup template, and **Visual | List** GUI mode with a 2x6 FX Icon Grid + one-tap **`MIDI Learn`**.
  - Context-aware `FS A + FS B` hold (`Main` -> 3-Min Looper, `Stomp Deck` -> cycle `Patch/Stomp/Scenes/Hybrid`), Stomp Deck `EDIT` quick-help popup, and 5-page **`Global -> Help Guide`** manual on the GP-150 LCD.
- **Whitebox Schematic Circuit Modeling (`OWBX` v1 / `.amp`):**
  - **8 built-in schematic amp models** across 6 classic topologies: `CaliDoubleClean`, `BritChime30`, `BritStack800`, `CitrusRoar120`, `SoloLead100`, plus 3 channels of `DualTread` (`Ch1`, `Ch2`, `Ch3`), with selectable reactive cabinet impedance loads.
  - Supports user-editable whitebox `.amp` circuit netlists — see [examples/Citrus_Roar120_Whitebox.amp](examples/Citrus_Roar120_Whitebox.amp) and [examples/README.md](examples/README.md).
- **Whitebox Cab Simulation, Dual Studio Mics & Room Mic (`IR Slot = 0`) + `Mono | Stereo` Mode:**
  - Includes **`Matched Cab`** (automatically tracks the active built-in AMP + `Cab Load`) alongside 7 physical enclosure voicings (`4x12 Brit V-Cone`, `4x12 Green Cone`, `4x12 Oversized`, `4x12 Citrus Heavy`, `2x12 Cali Silver`, `2x12 Cobalt Bell`, `1x12 Tweed Pine`), dual blendable studio close-mic characters (`Dyn 57`, `Rib 121`, `Cond 87`, `Dyn 421`) with continuous `Position`, `Distance`, `45° Off-Axis`, & `180° Phase` modeling, **`Mono | Stereo`** cab processing toggle (active for both Whitebox Cab and User IRs), and stereo **Room Mic** depth across built-in Whitebox Cabs.
- **Neural Amp Modeler (NAM) & Impulse Response (CAB IR) Support (Gateway v1.1 / v0.6.1 Parity):**
  - Full `.nam`/`.namb` (`0.5.x..0.7.0`) `WaveNet` and `SlimmableContainer` (`8-ch` A2-Lite & `3-ch` A2-Nano) import (`OPNM` wire format), **`Sequential` full-rig unpacking**, and mono/stereo **`Linear` `.nam`** & `.wav` IR resampling/UPOLS FFT convolution (up to 2048 taps).
- **Multi-Platform Controller Suite (USB + Wireless BLE-MIDI) & Virtual Firmware Engine:**
  - Connects to a physical GP-150 over USB-MIDI / USB OTG or wirelessly via **Bluetooth LE MIDI (`GP-150 BLE`)** for wireless preset editing, MIDI control, and NAM/IR uploads — or runs against the built-in Virtual simulator with zero hardware attached.
  - Supports standard Valeton preset/FX/IR/NAM commands plus `OpenGP150` custom diagnostics (`0x330EA..0x330FF`).
- **Safe Single-Region `HTFW` Packaging, Mode 2 & Android USB-C OTG Flashing:**
  - Packages `thumbv7em-none-eabihf` ELF images into LZO1X-1 compressed, CRC-16/MODBUS signed `HTFW` v1 packages (`OpenGP150-FW-<version>.bin`), writing only the Region `0x62` app slice (`0x0003_8000`) while leaving the stock bootloader and FCB Sector 0 intact.
  - Flash directly from Desktop CLI/Suite OR the **Android USB-C OTG Firmware Updater** (supports App Mode bulk transfer, Mode 2 USB Bootloader `0x0187`, GitHub Release downloads, local `.bin` picker, and full pre-flash safety verification).

---

## Latency & Performance Tests

### Hardware Audio Path Budget (`48 kHz`, `64`-Sample eDMA)

| Pipeline Stage | Latency | Notes |
| :--- | :--- | :--- |
| Ping-pong `eDMA` RX + TX buffers | `2.667 ms` | `2 × 64` frames @ `48,000 Hz` |
| `SAI1` FIFO watermarks (`TCR1=4` / `RCR1=4`) | `~0.083 ms` | Minimal TX/RX DMA phase skew |
| ES7243E ADC + ES8156 DAC converter delay | `~0.8–1.2 ms` | Codec digital decimation/interpolation filter group delay (datasheet typical) |
| **Analog-to-Analog Round-Trip (zero-delay chain)** | **`~3.5–4.0 ms`** | Bypass, EQ, NAM A2-Lite, and UPOLS IRs add `0` extra frame buffering |

### Measured Algorithmic DSP Latency (`dsp_algorithmic_latency_all_stages`)

Unit-impulse measurement across 48 blocks (`48 kHz`) in `DspEngine`:

| Effect / Stage | Onset | Peak Impulse | Notes |
| :--- | :--- | :--- | :--- |
| Bypass / Dry Passthrough | `0` samples (`0.000 ms`) | `0` samples (`0.000 ms`) | Exact sample-accurate passthrough |
| `UPOLS` `2048`-tap FFT Cabinet IR | `0` samples (`0.000 ms`) | `0` samples (`0.000 ms`) | Uniformly partitioned zero-delay FFT convolution |
| `NAM A2-Lite` (`3ch × 23L` WaveNet) | `0` samples (`0.000 ms`) | `14` samples (`0.292 ms`) | Causal sample-by-sample dilated convolution (zero block buffering) |
| Oversampled Analog (`Green Skreamer 9` + `Citrus Roar 120` + `5-Band PEQ`) | `8` samples (`0.167 ms`) | `18` samples (`0.375 ms`) | Oversampling anti-aliasing filter group delay |
| `Whammy WSOLA` Pitch Shifter (`+1 Oct`) | `723` samples (`15.062 ms`) | — | WSOLA pitch-tracking lookahead window when active (`0` when bypassed) |

### Measured Live GP-150 Hardware Compute & Control RTT (`live_hw_midi_and_dsp_latency_benchmark`)

Measured on a physical USB-C GP-150 (`OpenGP150-FW v0.5.2`, `792 MHz` Cortex-M7F, `1.333 ms` block budget) running a dual-chain patch (`Green Skreamer 9` + `NAM A2-Lite` [L] + `Citrus Roar 120` [R] + `Whitebox Dual-Mic Cab` + `5-Band PEQ` + `Tight Room Reverb`):

| Metric | Measured Result | Notes |
| :--- | :--- | :--- |
| `NAM A2-Lite` (`T=6`/`T=12` ITCM) | `0.445 ms` (`352,416` cycles) | **`33.4%`** of `1.333 ms` block budget; `O(1)` instant prewarm |
| `Whitebox Dual-Mic Cab` | `0.129 ms` (`101,842` cycles) | **`9.6%`** of `1.333 ms` block budget |
| Full Patch Audio ISR (avg / peak) | `0.939 ms` (`70.5%`) / `1.055 ms` (`79.1%`) | **`overrun_skips = 0`**, `rec = 0` (zero audio dropouts) |
| USB-MIDI SysEx Control RTT (`25` polls) | `1.73 ms` min · `2.66 ms` median · `3.11 ms` p95 · `3.20 ms` max | Includes USB-MIDI framing + host/device round-trip |

### Reproducing Latency Tests

```bash
cd opengp150
# Deterministic host DSP impulse latency test (runs in CI & offline)
cargo test -p opengp150 --release --test gp150_tests dsp_algorithmic_latency_all_stages -- --exact --nocapture

# Live physical GP-150 DSP compute & USB-MIDI RTT benchmark (pedal connected over USB-C)
cargo test -p opengp150 --release --features hw-tests --test gp150_tests live_hw_midi_and_dsp_latency_benchmark -- --exact --nocapture --test-threads=1
```

---

## Release Downloads & Verification

Download prebuilt binaries from [GitHub Releases](https://github.com/GalangKangin/OpenGP150/releases). Each tagged release publishes four assets alongside a unified `SHA256SUMS.txt`:

| Asset | Platform | Notes |
| :--- | :--- | :--- |
| `OpenGP150-FW-<ver>.bin` | Valeton GP-150 | Verified `HTFW` v1 firmware package; always verify with `--verify-fw` before flashing. |
| `OpenGP150-Suite-<ver>-macos-arm64.zip` | macOS (Apple Silicon) | Contains ad-hoc signed `GP-150 Custom Suite.app` (`gp150-suite`, `opengp150`, `gp150`). |
| `OpenGP150-Suite-<ver>-windows-x64.zip` | Windows 10/11 (x64) | Contains windowless GUI (`gp150-suite.exe`), CLI (`opengp150.exe`), `README_WINDOWS.txt`, and `Citrus_Roar120_Whitebox.amp`. |
| `OpenGP150-Suite-<ver>-android.apk` | Android 8.0+ (API 26+) | Native companion APK with USB-C OTG + BLE MIDI + Demo simulator. |

1. **Verify download checksums:**
   - macOS/Linux: `shasum -a 256 -c SHA256SUMS.txt` (or `sha256sum -c SHA256SUMS.txt`)
   - Windows (PowerShell): `Get-FileHash OpenGP150-* -Algorithm SHA256` against `SHA256SUMS.txt`
2. **Firmware (`OpenGP150-FW-<ver>.bin`):** Run `opengp150 --verify-fw OpenGP150-FW-<ver>.bin` and confirm `SAFE FOR PHYSICAL GP-150 HARDWARE` before flashing with `opengp150 --flash-fw OpenGP150-FW-<ver>.bin`.
3. **macOS:** Extract `OpenGP150-Suite-<ver>-macos-arm64.zip`. If macOS Gatekeeper warns on an ad-hoc signed download, run `xattr -dr com.apple.quarantine "GP-150 Custom Suite.app"` before launching.
4. **Windows:** Extract `OpenGP150-Suite-<ver>-windows-x64.zip` and double-click **`gp150-suite.exe`** (or run **`opengp150.exe`** from PowerShell/Terminal). OpenGP150 uses Windows class-compliant inbox drivers (`winmm.dll` USB-MIDI and `usbaudio2.sys` USB Audio Class 2.0) — **do not** install Zadig/WinUSB drivers and no external `.dll` files are required (see [docs/README_WINDOWS.txt](docs/README_WINDOWS.txt)).
5. **Android:** Install `OpenGP150-Suite-<ver>-android.apk` and connect the GP-150 via a USB-C OTG cable (USB Bulk EP3) or Bluetooth LE MIDI (or test offline with Demo mode).

---

## Prerequisites & Building from Source

Install Rust (`rustup`) with the Cortex-M7F hard-float embedded target:

```bash
rustup target add thumbv7em-none-eabihf
```

### Build & Run Tests

```bash
cd opengp150

# Run unit & integration tests on host (0 ignored; physical USB-C hardware tests opt-in via --features hw-tests)
cargo test -p opengp150-core -p opengp150 --release
# Optional live hardware suite (with GP-150 connected over USB-C):
cargo test -p opengp150 --release --features hw-tests -- --test-threads=1

# Build bare-metal ARM Cortex-M7F firmware ELF and recovery payloads
cargo build --release -p opengp150-fw -p opengp150-recover --target thumbv7em-none-eabihf

# Build host CLI & Suite GUI
cargo build --release -p opengp150
```

### Build & Test Android Companion App

```bash
cd opengp150/android
./gradlew test assembleDebug
# Debug APK output: app/build/outputs/apk/debug/app-debug.apk
```

### Package, Verify, and Launch

```bash
# Package ARM ELF -> custom HTFW .bin
./target/release/opengp150 --pack-fw target/thumbv7em-none-eabihf/release/opengp150-fw "../OpenGP150-FW-0.5.2.bin"

# Verify hardware safety preflight (must report: SAFE FOR PHYSICAL GP-150 HARDWARE)
./target/release/opengp150 --verify-fw "../OpenGP150-FW-0.5.2.bin"

# Optional: inspect unpacked HTFW regions or dry-run in virtual engine
./target/release/opengp150 --inspect-fw "../OpenGP150-FW-0.5.2.bin"
./target/release/opengp150 --flash-fw "../OpenGP150-FW-0.5.2.bin" --virtual

# Flash live to connected GP-150 via USB-MIDI (only after --verify-fw passes)
./target/release/opengp150 --flash-fw "../OpenGP150-FW-0.5.2.bin"

# Launch the OpenGP150 Suite GUI (windowless desktop binary on Windows/macOS, or opengp150)
./target/release/gp150-suite
```

---

## CLI Reference

| Command | Description |
| :--- | :--- |
| `opengp150` / `gp150-suite` | Launch the desktop Suite GUI (`gp150-suite.exe` is windowless on Windows) |
| `opengp150 --ports` | List paired USB-MIDI ports |
| `opengp150 --scan-ble` | Scan for nearby BLE-MIDI devices (e.g. `GP-150 BLE`) |
| `opengp150 --ble <cmd...>` | Run any control/query/upload command wirelessly over BLE-MIDI (`GP-150 BLE`) |
| `opengp150 --probe [1..99]` | Read preset & IR/NAM library slots from GP-150 |
| `opengp150 --flash-diag` | Query live SPI NOR JEDEC / SR1–SR3 / FlexSPI1 diagnostics |
| `opengp150 --audio-diag` | Query live `SAI1`/eDMA/codec, NAM & `MidiDiag` telemetry |
| `opengp150 --midi-diag` | Read live USB/BLE/TRS MIDI & Stomp diagnostics |
| `opengp150 --send-midi <hex...>` | Send raw USB-MIDI bytes (e.g. `"C0 01"` or `"B0 14 7F"`) |
| `opengp150 --ext-jack <0\|1\|2>` | Set EXP/FS jack mode (`0=DualFS`, `1=ExtEXP`, `2=TRSMidi`) |
| `opengp150 --cpu-mode <0..5>` | Set CPU mode (`0=Auto`, `1=Eco`, `2=Stock`, `3=Boost`, `4=Turbo`, `5=Extreme 864 MHz`) |
| `opengp150 --switch-stress [N]` | Stress-test `N` rapid NAM <-> non-NAM preset switches |
| `opengp150 --bt <on\|off>` | Enable or disable Bluetooth module |
| `opengp150 --inspect-whitebox <amp\|file.amp>` | Inspect built-in amp or `.amp` netlist |
| `opengp150 --pack-fw <elf> <out.bin>` | Package ARM ELF into `HTFW` `.bin` |
| `opengp150 --inspect-fw <bin> [dir]` | Verify `HTFW` CRC-16 and optionally unpack regions |
| `opengp150 --verify-fw <bin>` | Run hardware preflight & partition checks (`exit 0` if safe) |
| `opengp150 --flash-fw <bin> [--virtual]` | Flash `.bin` over Mode 2 USB-MIDI SysEx (`--virtual` dry-run) |
| `opengp150 --recover-fcb [elf\|bin]` | Recover Sector 0 FCB via NXP ROM SDP (`0x1FC9:0x0135`) |
| `opengp150 --sdp-flash-inspect [elf\|bin]` | Inspect SPI NOR JEDEC & SR1–SR3 via SDP RAM flashloader |

---

## Hardware Safety & Contributing

- **Safety invariants:** See [docs/HARDWARE_SAFETY.md](docs/HARDWARE_SAFETY.md) (SPI NOR status register rules, `IOMUXC_GPR1[19]`, DTCM/OCRAM DMA 16 KiB caps, `.ocram_bss` zero-init, and `.itcm` `reset_init`).
- **Contributing guidelines:** See [CONTRIBUTING.md](CONTRIBUTING.md). Do not submit proprietary firmware dumps, personal `.nam`/`.wav` captures, or binary build outputs.

---

## Credits & Open-Source Acknowledgments

- **Neural Amp Modeling:** Compatible with **NeuralAmpModelerCore** ([sdatkinson/NeuralAmpModelerCore](https://github.com/sdatkinson/NeuralAmpModelerCore), MIT License) and **Neural Amp Modeler** ([sdatkinson/neural-amp-modeler](https://github.com/sdatkinson/neural-amp-modeler), MIT License) for `.nam` WaveNet, LSTM, Linear, `SlimmableContainer`, and `Sequential` architectures.
- **NAM A2 Engine Optimizations:** Cortex-M7F `T=6`/`T=12` A2-Lite ITCM kernels, `.namb` binary container parsing, and A2-Lite/A2-Full reference verification informed by **NAM A2 Engine** ([tone-3000/nam-a2-engine](https://github.com/tone-3000/nam-a2-engine), MIT License, Tone 3000 & contributors).
- **Audio Samples:** Built-in acoustic drum kit samples are sourced from **Virtuosity Drums** ([Versilian Studios](https://vis.versilstudios.com) & Austin McMahon, auxiliary percussion by VSCO 2 / Karoryfer, **CC0 1.0 Universal**) and **Salamander Drumkit** (Alexander Holm / Rytmenpinne, kick sample, **CC-BY 3.0**).
- **Desktop & Android Libraries:** Powered by `eframe`/`egui`, `wgpu`, `midir`, `btleplug`, `rfd`, `serde`, `tokio`, `ureq`, Kotlin, and AndroidX Jetpack Compose. See [CREDITS.md](CREDITS.md) for full details and licenses.

---

## License

Licensed under the **GNU General Public License v3.0 only** (`GPL-3.0-only`). See [LICENSE](LICENSE).
