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
  - 1:1 analog/studio circuit topologies across Overdrive/Distortion/Fuzz (`720.5 Hz` non-inverting soft-clipper & `+20 dB` boost taper, ganged clean-blend, reverse-filter slew-limited distortion, passive/active tone stacks), 2-stage Opto/VCA/FET dynamics, inductor Wah, **`Poly Drop`** polyphonic down-tuning pitch shifter (`-1..-12 st` & `Oct+Dry`), BBD Chorus/Flanger/Delay, Spring/FDN Reverb, `<1 ms` Noise Gate, **`AMP MIX`** (Dual Amp / Dual NAM A+B), **`5-Band Parametric EQ`**, **`Stereo Delay`**, **4 Gapless Scenes (`S1..S4`) with SDRAM NAM pre-staging**, and a **`3-Minute` (`180 s`) SEMC SDRAM Hardware Looper** (`Pre-FX | Post-FX`).
  - Hardware-safe **`AUTO` (`528–792 MHz`)** + session **`EXTREME` (`864 MHz @ 1.400 V`)** DVFS with `TEMPMON` thermal/battery safety guard, glitch-free Bluetooth A2DP stereo alignment (`BtStereoAligner`), debounced `Norm 1.0` / `Fine 0.1` encoder stepping (`EncoderFilter`), and stock-matched `Main Out` (`Stereo | Mono Sum (L+R) | Left Only`) headroom.
- **USB FX Loop (High Speed, 48 kHz):** Insert a stereo USB host between any two effects to run an external amp model or DSP.
  See [USB FX Loop setup](#usb-fx-loop-setup) for routing and recording.
- **On-Pedal Ergonomics, Tuner Mute/Bypass, Stomp Deck & Hardware Emulator:**
  - `Hold FS B >= 500 ms` cycles **`PRESET -> STOMP -> SCENE`**, `Hold FS A >= 500 ms` enters **`Tap Tempo`** (`2.5 s` timeout, BPM-flashing LED), `Tap A+B` opens Tuner (**`[A] MUTE/BYP  [B] EXIT`** with bold `MUTED`/`BYPASS` badge), and `Hold A+B >= 600 ms` opens the 3-Min Looper (Home) or cycles all 4 FS modes (Stomp Deck).
  - Full-screen high-contrast **2×4 Stomp Deck LCD View** + on-pedal **`CAB -> IR Res (512 | 1024 | 2048)`** selector.
  - Self-contained **Desktop Hardware Emulator** (`opengp150 --emulator` & `--headless-screenshot <png>`) rendering the exact firmware LCD with virtual `FS A`/`FS B`/`A+B`, `PARA`, `EXP`, `MIDI Test`, PNG screenshots, and frame-sequence recording.
- **Unified Multi-Action MIDI Engine, `Factory CC Map` & Visual Stomp GUI:**
  - Simultaneous `USB-MIDI`, RFC 7612 **MMA `BLE MIDI`**, and **`TRS MIDI`** (`LPUART1` on `EXP/FS` jack mode `2`), plus a Desktop & Android **BT MIDI Controller Bridge** for wireless BLE MIDI pedals.
  - Toggle **`MIDI CC Profile: Factory CC Map | Custom`** (default `Factory CC Map` matching the factory `CC#48..59`, `CC#61` Tuner, `CC#75` Tap Tempo, Looper & Drum table), with custom stomps and `MIDI Learn` layering cleanly on top.
  - Multi-action switch & MIDI CC assignments: **Multi-Block Toggle** (e.g. `DLY + RVB`), **Exclusive A/B Block Swap** (`AMP ↔ NAM` with click-free `5 ms` crossfade), **Tuner Toggle**, 4-tap running-average **Tap Tempo** (`2.5 s` timeout), **Scenes (`S1..S4`, `Scene+`, `Scene-`)**, **Looper (`Rec/Play`, `Stop`, `Undo/Clear`, `Level`)**, **`Toggle on Press | Follow CC | Momentary`** trigger modes, 1-click **`4-Switch MIDI (A-D)`** quick setup template, and **Visual | List** GUI mode with a 2x6 FX Icon Grid + one-tap **`MIDI Learn`**.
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

## USB FX Loop setup

1. On the pedal, open **Global → USB Mode** and select **FX Loop**. Insert one **USB FX Loop** block after your pre-effects and before the
   cab and post-effects. Turn off any internal amp block that the host will replace.
2. On the connected USB host, open the GP-150 at **48 kHz over High-Speed USB**. Route only inputs **1–2** through your DSP graph and back
   to outputs **1–2**. Start with stereo pass-through at low output volume. For a GP-150 cab block, use an amp-only capture or disable
   the host's cab. For a mono plugin, explicitly configure the desired stereo return on the host.
3. If recording, capture **5–6** on that same host, with monitoring disabled for those tracks. Never route the wet recording pair back to
   outputs **1–2**: that creates a feedback loop. Stop the host routing before switching the pedal back to Normal, Dry, or Reamp.

In the Android Suite, select **Setup → Global MIDI & Hardware I/O → USB Audio Mode → FX Loop**. In **Rig**, select the slot you want
to replace, open its effect menu, and choose **Load USB FX Loop**. These options appear when the connected GP-150 reports support. Use
BLE MIDI to edit from Android while a separate USB host handles the audio.
Android checks the pedal's USB mode after a change. If settings cannot be confirmed, use **Setup → Retry** before editing them again.

| Host channels | FX Loop mode |
| --- | --- |
| Inputs 1–2 | Insert send; silent if the block is bypassed, suspended, or absent |
| Inputs 3–4 | Dry guitar DI |
| Inputs 5–6 | Post-cab/post-FX guitar, before the USB/BT/drum monitor mix |
| Outputs 1–2 | Insert return only; no direct USB monitor path |
| Outputs 3–4 | Ignored in FX Loop mode |

The block's LCD page shows return status, playback underruns, and dropped playback frames. An enabled block mutes the guitar if the host
stops sending usable audio frames; bypass it for local audio. A host streaming digital silence is still connected. The pedal's USB Rec
setting scales DI and wet recording, not the send. The USB host mixer can still attenuate or mute the send and return.

For headless model browsing and parameter control, see the [external DSP host guide](docs/EXTERNAL_HOST.md). The USB descriptors
are unchanged, and recording shares the same connected host. Round-trip latency depends on the host, audio buffers, and model.
Switch to **Normal** and remove the loop block from presets before downgrading firmware: older versions do not recognize the block or mode.

---

## User Guide & Feature Instructions

### 1. On-Pedal Footswitch & Quick-Hold Controls
| Gesture | Action |
| :--- | :--- |
| **Hold `FS B` (`≥ 500 ms`)** | Cycles quick mode: **`PRESET` → `STOMP` → `SCENE` → `PRESET`** (displays a 1-second mode banner & flashes `FS B` LED) |
| **Hold `FS A` (`≥ 500 ms`)** | Enters **`Tap Tempo`** mode (`FS A` LED blinks on beat); tap `FS A` repeatedly to set BPM. Auto-exits after `2.5 s` of inactivity |
| **Tap `FS A + FS B`** | Opens / closes **Chromatic Tuner** |
| **Inside Tuner: `FS A`** | Toggles output between **`MUTED`** (silent tuning) and **`BYPASS`** (clean dry passthrough) |
| **Inside Tuner: `FS B`** | Exits Tuner back to your rig |
| **Hold `FS A + FS B` (`≥ 600 ms`)** | On Home/Looper: opens/closes **3-Min Looper** · On Stomp Deck: cycles all 4 modes (`Patch / Stomp / Scenes / Hybrid`) |

### 2. Full-Screen High-Contrast Stomp Deck
Switch to **`STOMP`** mode (`Hold FS B` or `Global → FS Mode → Stomp`) for a stage-readable full-screen **2×4 pedalboard grid**:
- Slim `18 px` top bar shows **Preset ID/Name**, active **Scene pill (`S1..S4`)**, **`BPM`**, **Battery `%`**, and pulsing **`TAP!`** badge during Tap Tempo.
- Large tiles (`FS A`, `FS B`, `M3..M8`) show bright category-colored borders and glowing LED dots when **ON**, dimmed dark-slate styling when **OFF**, and trigger/CC badges at the bottom.
- Press **`EDIT`** on the Stomp Deck to open the quick-reference guide popup.

### 3. Gapless 4 Scenes (`S1–S4`) & Instant SDRAM NAM Switching
- Every preset stores **4 scenes (`S1`, `S2`, `S3`, `S4`)** switched atomically at the next 64-sample audio block (`≤ 1.33 ms`) with a click-free `3 ms` crossfade and preserved Delay/Reverb tails.
- Assign a different **NAM capture slot** to each scene (`S1` Clean NAM, `S2` Crunch NAM, `S3` High-Gain NAM, `S4` Lead NAM) in the Desktop Suite **SCENES** bar. All distinct scene NAM captures are pre-staged and pre-warmed in SEMC SDRAM on preset load for instant, zero-dropout switching.

### 4. `Poly Drop` Polyphonic Drop-Tune Pitch Shifter
Select **`PRE → Model → Poly Drop`** (`PDROP`) on the pedal, Desktop Suite, or Android Suite for low-latency chord-preserving down-tuning:
- **`Drop`:** `-1 st` down to `-12 st` (1-semitone steps), plus **`Oct+Dry`** sub-octave blend.
- **`Mix`:** `0–100%` (defaults to `100%` for full drop tuning).
- **`Tracking`:** **`Fast`** (`22 ms`, tight riffing & palm mutes) or **`Smooth`** (`32 ms`, ringing chords).
- **`Level`:** `0–100%` (`50%` = exact `0 dB` unity).

### 5. On-Pedal Cab IR Resolution & Main Out Mode
- **`CAB → IR Res`:** Toggle UPOLS FFT cabinet IR partition resolution directly on the GP-150 LCD (`512 | 1024 | 2048` taps) to trade tail length vs. CPU headroom without a laptop or phone.
- **`Global → Main Out`:** Choose **`Stereo`**, **`Mono Sum (L+R)`** (headroom-safe `0.5 × (L + R)` with zero `+6 dB` clipping for single-cable `L/Mono` rigs), or **`Left Only`**.

### 6. Stock MIDI CC Compatibility (`Factory CC Map | Custom`)
Toggle **`Global → CC Profile`** between **`Factory CC Map`** (default, works out of the box across **`TRS`**, **`USB`**, and **`BT MIDI`**) and **`Custom`** (ignores unmapped factory CCs). Custom Stomp assignments and `MIDI Learn` entries always take priority over the factory map.

| CC# | Action (`Factory CC Map`) | Value |
| :--- | :--- | :--- |
| `CC#7` | Master Output Volume | `0..127` → `0..100%` |
| `CC#11` / `CC#12` | Expression Pedal 1 / 2 | `0..127` → `0..100%` |
| `CC#24` / `CC#25` | Preset Previous / Next | `≥ 64` |
| `CC#28` | Global Bypass | `< 64` Active, `≥ 64` Bypass |
| `CC#48` | **`NR`** Bypass (slot 5) | `< 64` Off, `≥ 64` On |
| `CC#49`..`CC#53` | **`PRE`**, **`WAH`**, **`DST`**, **`NAM`**, **`AMP`** Bypass | `< 64` Off, `≥ 64` On |
| `CC#54`..`CC#59` | **`CAB`**, **`EQ`**, **`MOD`**, **`DLY`**, **`RVB`**, **`VOL`** Bypass | `< 64` Off, `≥ 64` On |
| `CC#60` / `CC#62` | Looper Rec / Play / Overdub | `≥ 64` |
| `CC#61` | **Tuner Toggle** | `≥ 64` |
| `CC#63` / `CC#66` / `CC#67` | Looper Level | `0..127` → `0..100%` |
| `CC#64` | Looper Play (`≥ 64`) / Stop (`< 64`) | `0..127` |
| `CC#65` | Looper Clear | `≥ 64` |
| `CC#68` | Looper Routing | `< 64` Post-FX, `≥ 64` Pre-FX |
| `CC#69` | **Scene Select (`S1..S4`)** | `0=S1, 1=S2, 2=S3, 3=S4` |
| `CC#73` / `CC#74` | Global BPM | `40..127` (clamped `40..300`) |
| `CC#75` | **Tap Tempo** | `≥ 64` |
| `CC#93` / `CC#95` / `CC#96` | Drum Play/Stop / Style / Volume | `0..127` |

### 7. Desktop GP-150 Hardware Emulator
Test presets, Stomp Deck, Tuner Mute/Bypass, `Poly Drop`, `Factory CC Map`, and capture crisp documentation screenshots with zero physical hardware attached:
```bash
# Interactive emulator window (1x / 2x / 3x crisp pixel scaling + MIDI Test + Frame Recorder)
opengp150 --emulator

# Headless crisp 640x480 Stomp Deck PNG capture (for docs/CI)
opengp150 --emulator --headless-screenshot ./stomp_deck.png
```
- **Shortcuts:** `A` = `FS A`, `B` = `FS B` (hold `≥ 500 ms` works!), `Space` = `FS A+B` (Tuner), `←` / `→` = `PARA` encoder, `Enter` = `PARA` click, `Esc` = `HOME` / Back.
- Click **`Save Screenshot (PNG)`** for a single frame or **`Record Frames`** to capture a 15 FPS PNG sequence for guides/GIFs.

### 8. Firmware Flashing (Desktop & Android USB-C OTG / BLE OTA)
- **Desktop CLI:** `opengp150 --verify-fw OpenGP150-FW-<ver>.bin` (confirm `SAFE FOR PHYSICAL GP-150 HARDWARE`), then `opengp150 --flash-fw OpenGP150-FW-<ver>.bin`.
- **Android Companion:** Open **`Setup → Firmware Update`**, pick **`USB-C OTG (Fast)`** (supports App Mode and Mode 2 Bootloader) or **`BLE OTA`**, then download the latest GitHub Release or pick a local `.bin` file.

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
