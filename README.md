<div align="center">

# OpenGP150

Open-source bare-metal firmware, real-time guitar DSP engine, NAM A2-Lite / Whitebox / UPOLS IR processor, and cross-platform controller suite for the **GP-150** (NXP i.MX RT1062 Cortex-M7F).

[![Release](https://img.shields.io/badge/Release-v0.6.2--hotfix.4-orange.svg?style=flat-square)](https://github.com/GalangKangin/OpenGP150/releases)
[![License: GPL v3](https://img.shields.io/badge/License-GPLv3-blue.svg?style=flat-square)](LICENSE)
[![Live Web Simulator](https://img.shields.io/badge/Live_Sim-Rust_WASM-2ea44f.svg?style=flat-square)](https://galangkangin.github.io/OpenGP150/)
![Platforms](https://img.shields.io/badge/Suite-macOS%20%C2%B7%20Windows%20%C2%B7%20Linux%20Qt6%20%C2%B7%20Android-4c566a.svg?style=flat-square)

**Status:** Release `0.6.2-hotfix.4` (`Build #2026123002`) · **License:** GNU General Public License v3.0 (`GPL-3.0-only`) <!-- x-release-please-version -->

[Website & Live Web Sim](https://galangkangin.github.io/OpenGP150/) · [Releases](https://github.com/GalangKangin/OpenGP150/releases) · [Hardware Safety](docs/HARDWARE_SAFETY.md) · [Changelog](CHANGELOG.md) · [Custom FX SDK](docs/CUSTOM_FX_SDK.md) · [External USB Host](docs/EXTERNAL_HOST.md)

</div>

---

| ![Home Rig View](docs/images/lcd_home.png) | ![Full-Screen Stomp Deck](docs/images/lcd_stomp.png) | ![2×3 Global Settings](docs/images/lcd_global.png) |
| :---: | :---: | :---: |
| **Home Rig View** | **Full-Screen Stomp Deck** | **2×3 Global Settings** |

<div align="center">

Try the real compiled `opengp150-core` firmware UI & DSP engine directly in your browser (Rust-to-WASM, zero mockups): **[OpenGP150 Live Web Simulator](https://galangkangin.github.io/OpenGP150/)**

</div>

> **Hardware Safety:** Read [docs/HARDWARE_SAFETY.md](docs/HARDWARE_SAFETY.md) before flashing physical hardware.  
> Always run `opengp150 --verify-fw <bin>` and confirm `SAFE FOR PHYSICAL GP-150 HARDWARE` prior to flashing.

> **Disclaimer:** OpenGP150 is an independent open-source project and is not affiliated with, endorsed by, or associated with Valeton or any third-party hardware, amplifier, or effects brand.

---

<details>
<summary><strong>✨ Key Features & DSP Engine</strong></summary>

- **12-Block Real-Time Stereo DSP Engine (`48 kHz`, `64`-sample block):**
  - 1:1 analog/studio circuit topologies across Overdrive/Distortion/Fuzz (`720.5 Hz` non-inverting soft-clipper & `+20 dB` boost taper, ganged clean-blend, reverse-filter slew-limited distortion, passive/active tone stacks), 2-stage Opto/VCA/FET dynamics, inductor Wah, **`Poly Drop`** polyphonic down-tuning pitch shifter (`-1..-12 st` & `Oct+Dry`), BBD Chorus/Flanger/Delay, Spring/FDN Reverb, `<1 ms` Noise Gate, **`AMP MIX`** (Dual Amp / Dual NAM A+B), **`5-Band Parametric EQ`**, **`Stereo Delay`**, **4 Gapless Scenes (`S1..S4`) with SDRAM NAM pre-staging**, and a **`3-Minute` (`180 s`) SEMC SDRAM Hardware Looper** (`Pre-FX | Post-FX`).
  - Hardware-safe **`AUTO` (`528–792 MHz`)** + session **`EXTREME` (`864 MHz @ 1.400 V`)** DVFS with `TEMPMON` thermal/battery safety guard, glitch-free Bluetooth A2DP stereo alignment (`BtStereoAligner`), debounced `Norm 1.0` / `Fine 0.1` encoder stepping (`EncoderFilter`), and stock-matched `Main Out` (`Stereo | Mono Sum (L+R) | Left Only`) headroom.
- **Lossless DTCM-Accelerated `NAM A2-Lite`:** ARMv7E-M tap-outer single-stream kernel (`a2lite_conv_lrelu_head_tap_outer`) with zero-wait `792 MHz` DTCM weight mirror (`7,488 B`) cutting NAM compute by **`-18.3%`** (`283,964 cyc`) at exact **`<= 1e-5` `f32` parity**.
- **Studio-Level USB Capture & Clickless DFU Cutoff (`v0.6.0-hotfix.4`):** USB recording stays at full studio level (`usb_rec_vol = 80` unity, `100 = +6 dB`) completely decoupled from the physical Master Volume pot, and entering DFU / bootloader cleanly fades and mutes audio before switching with an unmistakable `"ENTERING DFU MODE / AUDIO MUTED - SAFE TO FLASH"` confirmation screen.
- **Stage & Expression Upgrades (`v0.6.0-hotfix.4`):** Repeat-friendly `EXP 1-A <-> EXP 1-B` toe-switch with configurable **`EXP 1-B Target`** and sensitivity, prominent **`L+R / L ONLY / R ONLY`** routing pill on the `Simplified` rotary block-edit LCD, 2-page **Precision Tuner** quick knobs (`INPUT`, `REF HZ 430–450`, `OFFSET ±50¢`, `OUTPUT`, `DROP 0–4`, `IN GAIN`), fixed **Gain Calibration** apply/post-trim `CLIP`, and **`Master` tube warmth + clean `Output` dB trim** across all 8 Whitebox amps.
- **Whitebox Schematic Amps & Dual-Mic Cab (`OWBX` v1 / `.amp`):**
  - **8 built-in schematic amp models** across 6 classic topologies: `CaliDoubleClean`, `BritChime30`, `BritStack800`, `CitrusRoar120`, `SoloLead100`, plus 3 channels of `DualTread` (`Ch1`, `Ch2`, `Ch3`), with selectable reactive cabinet impedance loads. Supports user-editable `.amp` netlists — see [examples/Citrus_Roar120_Whitebox.amp](examples/Citrus_Roar120_Whitebox.amp) and [examples/README.md](examples/README.md).
  - **`Matched Cab`** plus 7 enclosure voicings (`4x12 Brit V-Cone`, `4x12 Green Cone`, `4x12 Oversized`, `4x12 Citrus Heavy`, `2x12 Cali Silver`, `2x12 Cobalt Bell`, `1x12 Tweed Pine`), dual blendable studio mics (`Dyn 57`, `Rib 121`, `Cond 87`, `Dyn 421`) with `Position`, `Distance`, `45° Off-Axis`, & `180° Phase`, **`Mono | Stereo`** cab mode, and stereo **Room Mic** depth.
- **Gateway v1.1 / v0.6.1 `.nam` & UPOLS FFT IR:** Full `.nam`/`.namb` (`0.5.x..0.7.0`) `WaveNet` and `SlimmableContainer` (`8-ch` A2-Lite & `3-ch` A2-Nano) import (`OPNM` wire format), **`Sequential` full-rig unpacking**, and mono/stereo **`Linear` `.nam`** & `.wav` IR resampling/UPOLS FFT convolution (up to 2048 taps).
- **USB FX Loop (High Speed, `48 kHz`):** Insert a stereo USB host between any two effects to run an external amp model or DSP. See [USB FX Loop & TRRS Headset Mic Setup](#usb-fx-loop-setup).
- **TRRS Headset Mic Input (`SAI1_RX_DATA02`):** Built-in 80 Hz DC-blocking HPF, click-free 8 ms volume ramp, and soft-clip protection with **`TRRS Mic`** On/Off, **`Mic Vol`** (`0–100%`), and 3 routing modes (**`Phone / Camera`** stock OTG default, **`Monitor Live`**, and **`USB Ch 3–4 Only`**). See [TRRS Headset Mic Setup](#trrs-headset-mic-setup).
- **Live Stage Suite (Phase 2A–2D):** **Setlist & Song Mode** (8 setlists × 32 songs in QSPI tail + SDRAM), **5-second "Strum Hard" Gain Calibration**, **USB Re-Amp routing**, **4-target EXP Morph + Auto-Engage**, **portable `.ogp` preset bundles**, **Delay/Reverb Spillover**, **Micro-Pitch & Acoustic Sim**, **CC0/CC-BY Acoustic Drum Machine** (including `5/4` & `7/8` grooves), and **Full Factory Reset** (`global | patches | all`, 2-step LCD arm/confirm, zero downgrade).
- **Custom LCD GUI Maker (`Rig View` / `Simplified` / `Custom`):** Switch default startup view under `SYSTEM`, preserve the classic **`Rig View`**, run the clean 3-parameter dock **`Simplified`** view, or design custom layouts (`15` widget kinds, 4 factory templates) synced directly to the GP-150 LCD.
- **Custom C/C++ Effect Plugin Hook (`.ogfx`):** Load up to **8 persistent user-authored C/C++ DSP plugins** (`32 KiB` PIC Thumb-2 code/rodata + `32 KiB` zero-init SDRAM state each, QSPI `0x00FA_C000..0x00FE_C000`) with Cortex-M7F D/I-cache flush, `550k`-cycle × `3` watchdog auto-bypass, `NaN`/Inf output clamp, and live category classification (`PRE | WAH | DST | AMP | NR | CAB | EQ | MOD | DLY | RVB | VOL | OTHER`). See [docs/CUSTOM_FX_SDK.md](docs/CUSTOM_FX_SDK.md).
- **On-Pedal Ergonomics & 1:1 Hardware Emulator:** `Hold FS B >= 500 ms` cycles **`PRESET -> STOMP -> SCENE`** (`+ SETLIST`), `Hold FS A >= 500 ms` enters **`Tap Tempo`**, `Tap A+B` opens Tuner (**`[A] MUTE/BYP  [B] EXIT`**), full-screen **2×4 Stomp Deck**, **Setlist Deck**, **Gain Calibration**, on-pedal **`CAB -> IR Res (512 | 1024 | 2048)`**, and `opengp150 --emulator` for hardware-free testing and PNG/sequence capture.
- **Unified Multi-Action MIDI Engine, `Factory CC Map` & Visual Stomp GUI:** Simultaneous `USB-MIDI`, RFC 7612 **MMA `BLE MIDI`**, and **`TRS MIDI`** (`LPUART1` on `EXP/FS` jack mode `2`), BT MIDI Controller Bridge, default `Factory CC Map` (`CC#48..59`, `CC#61` Tuner, `CC#75` Tap Tempo, Looper & Drum), Multi-Block Toggle, Exclusive A/B Swap, Scenes, Looper, 1-click `4-Switch MIDI (A-D)` template, and **Visual | List** GUI with `MIDI Learn`.
- **Safe Single-Region `HTFW` Packaging, Mode 2 & Android USB-C OTG Flashing:** LZO1X-1 compressed, CRC-16/MODBUS signed `HTFW` v1 packages writing only Region `0x62` (`0x0003_8000`) while leaving the stock bootloader and FCB Sector 0 intact. Supports Desktop CLI/Suite and **Android USB-C OTG / BLE OTA** firmware updates plus the built-in Virtual testbed.

</details>

<details>
<summary><strong>🖥️ Visual LCD Screen Guide (All 11 Emulator Screens) & 1:1 Emulator</strong></summary>

Test all firmware screens, Stomp Deck, Tuner Mute/Bypass, Setlist Deck, Gain Calibration, `Poly Drop`, `Factory CC Map`, and capture crisp documentation screenshots with zero physical hardware attached:

```bash
# Interactive 1:1 emulator window (1x / 2x / 3x scaling + Strum Input + K1-K3 + PARA + Frame Recorder)
opengp150 --emulator

# Headless crisp 640x480 Stomp Deck PNG capture
opengp150 --emulator --headless-screenshot ./stomp_deck.png

# Headless capture of any guide screen:
# home | stomp | params | chain | global | setlist | rhythm | looper | tuner | autotrim
opengp150 --emu-snapshot setlist ./lcd_setlist.png
```

- **Shortcuts:** `A` = `FS A`, `B` = `FS B` (hold `≥ 500 ms` works!), `Space` = `FS A+B` (Tuner), `←` / `→` = `PARA` encoder, `Enter` = `PARA` click, `Esc` = `BACK`.
- Click **`Save PNG`** for a single frame or **`Record`** to capture a 15 FPS PNG sequence for guides/GIFs.

| Screen | Purpose & Controls |
| :---: | :--- |
| ![Home Screen](docs/images/lcd_home.png) | **Home Rig View:** Active preset, scene (`S1–S4`), signal chain strip, CPU/battery bar, live input meter, and `K1–K3` quick-adjust knobs. Push `PARA` to edit block parameters; press `BACK` to open Stomp Deck. |
| ![Stomp Deck](docs/images/lcd_stomp.png) | **Full-Screen Stomp Deck:** High-contrast 2×4 pedalboard grid for stage use. Bright borders & glowing LEDs show active stomps (`FS A`, `FS B`, `M3–M8`). Push `PARA` for help overlay; hold `FS A+B` to cycle FS modes. |
| ![Block Params](docs/images/lcd_params.png) | **Block Parameters (CAB Showcase):** Scroll with `PARA`, push to edit (`Norm 1.0` / `Fine 0.1`), or adjust `IR Res` (`512 \| 1024 \| 2048`), `Out Mode` (`Mono \| Stereo`), and Dual Studio Mics live on the pedal. |
| ![Chain Editor](docs/images/lcd_chain.png) | **Signal Chain Editor:** Browse the 12-slot chain with `PARA`. Push `PARA` to grab the highlighted block and turn `PARA` left/right to reorder routing live. |
| ![Global Settings](docs/images/lcd_global.png) | **Global Settings & Factory Reset:** Browse all 32 settings organized into a 2×3 category tile grid (`AUDIO`, `CALIB`, `MIDI/EXP`, `ENGINE`, `LOOPER`, `SYSTEM` — including `USB Mode`, `TRRS Mic`, **`Gain Calib`**, and 2-step armed **`FactoryRst`**). |
| ![Setlist Deck](docs/images/lcd_setlist.png) | **Setlist & Song Mode:** Displays active setlist, song position, BPM, target preset/scene pills, and next-song preview. Tap `FS A` / `FS B` for Prev/Next song; hold `FS B` to switch FS mode. |
| ![Rhythm / Drum](docs/images/lcd_rhythm.png) | **Acoustic Drum Machine:** Toggle playback, select styles including **`Odd 5/4`** and **`Prog 7/8`**, adjust BPM/division/level, and enable tempo sync (`K1–K3` map directly to Style/BPM/Level). |
| ![3-Min Looper](docs/images/lcd_looper.png) | **3-Minute SDRAM Looper:** `FS A` cycles Rec/Play/Overdub, `FS B` stops (hold `FS B` to clear), and `PARA` push undoes the last overdub (`Pre-FX \| Post-FX` routing). |
| ![Chromatic Tuner](docs/images/lcd_tuner.png) | **Chromatic Tuner:** Shows note, octave, cents needle, and bold `MUTED` / `BYPASS` badge. Tap `FS A` to toggle Mute vs Bypass; tap `FS B` to exit. |
| ![Gain Calibration](docs/images/lcd_autotrim.png) | **Gain Calibration:** 5-second "Strum Hard" calibration measuring live raw guitar ADC peak on a dB-scaled meter against the `-6 dBFS` target marker. Push `PARA` to apply recommended gain, or `BACK` to cancel. |
| ![USB FX Loop](docs/images/lcd_usbloop.png) | **USB FX Loop Status:** Shows High-Speed `48 kHz` insert send/return state, playback underruns, and dropped frame counters for external USB host DSP routing. |

</details>

<details>
<summary><strong>🎛️ User Guide — Footswitches, Scenes, Poly Drop, MIDI CC Map & Custom FX</strong></summary>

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

### 7. Firmware Flashing (Desktop & Android USB-C OTG / BLE OTA)
- **Desktop CLI:** `opengp150 --verify-fw OpenGP150-FW-<ver>.bin` (confirm `SAFE FOR PHYSICAL GP-150 HARDWARE`), then `opengp150 --flash-fw OpenGP150-FW-<ver>.bin`.
- **Android Companion:** Open **`Setup → Firmware Update`**, pick **`USB-C OTG (Fast)`** (supports App Mode and Mode 2 Bootloader) or **`BLE OTA`**, then download the latest GitHub Release or pick a local `.bin` file.

### 8. Custom C/C++ Effect Plugins (`.ogfx` SDK & Live Classification)
Write your own DSP effects in C or C++ using `sdk/opengp150_fx.h`, pack them into CRC-protected `.ogfx` plugins, classify them as `pre | wah | dst | amp | nr | cab | eq | mod | dly | rvb | vol | other`, and upload over USB-C or BLE-MIDI across CLI, Desktop Suite, Linux Qt6, and Android:

```bash
cd opengp150
# Compile both reference plugins (C++ Warm Fuzz [DST] & C Stereo Tremolo [MOD])
./examples/custom_fx/build_examples.sh

# Inspect header, CRCs & parameters
./target/release/opengp150 --inspect-fx examples/custom_fx/warm_fuzz_dst.ogfx

# Upload to slot 0, classify as DST, and assign to rig chain slot 3
./target/release/opengp150 --upload-fx examples/custom_fx/warm_fuzz_dst.ogfx --slot 0 --category dst --assign 3

# List installed plugins or re-classify live without re-uploading
./target/release/opengp150 --list-fx
./target/release/opengp150 --classify-fx 0 mod
```

Full ABI reference, compiler flags (`clang`/`rust-lld` or `arm-none-eabi-gcc`), UI walkthroughs, and watchdog troubleshooting: **[docs/CUSTOM_FX_SDK.md](docs/CUSTOM_FX_SDK.md)**.

</details>

<a id="usb-fx-loop-setup"></a><a id="trrs-headset-mic-setup"></a>
<details>
<summary><strong>🔌 USB FX Loop & TRRS Headset Mic Setup</strong></summary>

### USB FX Loop Setup

1. On the pedal, open **Global → Audio → USB Mode** and select **FX Loop**. Insert one **USB FX Loop** block after your pre-effects and before the cab and post-effects. Turn off any internal amp block that the host will replace.
2. On the connected USB host, open the GP-150 at **48 kHz over High-Speed USB**. Route only inputs **1–2** through your DSP graph and back to outputs **1–2**. Start with stereo pass-through at low output volume. For a GP-150 cab block, use an amp-only capture or disable the host's cab. For a mono plugin, explicitly configure the desired stereo return on the host.
3. If recording, capture **5–6** on that same host, with monitoring disabled for those tracks. Never route the wet recording pair back to outputs **1–2**: that creates a feedback loop. Stop the host routing before switching the pedal back to Normal, Dry, or Reamp.

In the Android Suite, select **Setup → Audio → USB Mode → FX Loop**. In **Rig**, select the slot you want to replace, open its effect menu, and choose **Load USB FX Loop**. These options appear when the connected GP-150 reports support. Use BLE MIDI to edit from Android while a separate USB host handles the audio. Android checks the pedal's USB mode after a change. If settings cannot be confirmed, use **Setup → Retry** before editing them again.

| Host channels | FX Loop mode |
| :--- | :--- |
| Inputs 1–2 | Insert send; silent if the block is bypassed, suspended, or absent |
| Inputs 3–4 | Dry guitar DI |
| Inputs 5–6 | Post-cab/post-FX guitar, before the USB/BT/drum monitor mix |
| Outputs 1–2 | Insert return only; no direct USB monitor path |
| Outputs 3–4 | Ignored in FX Loop mode |

The block's LCD page shows return status, playback underruns, and dropped playback frames. An enabled block mutes the guitar if the host stops sending usable audio frames; bypass it for local audio. A host streaming digital silence is still connected. The pedal's USB Rec setting scales DI and wet recording, not the send. The USB host mixer can still attenuate or mute the send and return.

For headless model browsing and parameter control, see the [external DSP host guide](docs/EXTERNAL_HOST.md). The USB descriptors are unchanged, and recording shares the same connected host. Round-trip latency depends on the host, audio buffers, and model. Switch to **Normal** and remove the loop block from presets before downgrading firmware: older versions do not recognize the block or mode.

### TRRS Headset Mic Setup

Plug a 4-pole **TRRS headset** into the GP-150 headphone jack and enable **`TRRS Mic`** in **Global → Audio** (GP-150 LCD), **Global Settings → Audio → TRRS MIC INPUT** (Desktop Suite), or **Setup → Audio → TRRS MIC INPUT** (Android Suite). Turning **`TRRS Mic`** ON automatically switches **`HP Out Mode`** to **`TRRS`** so the jack switch and headset mic stream engage immediately.

| **`Mic Out` Mode** | Live Headphones / Main Out | USB Capture Ch 1–2 | USB Capture Ch 3–4 | USB Capture Ch 5–6 |
| :--- | :--- | :--- | :--- | :--- |
| **`Phone / Camera`** *(default)* | No mic (zero feedback) | Guitar + Mic *(Loop Send untouched in FX Loop)* | Dry Guitar DI | Loopback / Wet + Mic |
| **`Monitor Live`** | Guitar + Mic *(follows MASTER)* | Guitar + Mic *(Loop Send untouched in FX Loop)* | Dry Guitar DI | Loopback / Wet + Mic |
| **`USB Ch 3–4 Only`** | No mic (zero feedback) | Guitar only *(or Loop Send)* | **TRRS Mic (isolated)** | Loopback / Wet only |

</details>

<details>
<summary><strong>⚡ Latency & Live Hardware Performance Benchmarks</strong></summary>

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
| `Pitch Bend WSOLA` Pitch Shifter (`+1 Oct`) | `723` samples (`15.062 ms`) | — | WSOLA pitch-tracking lookahead window when active (`0` when bypassed) |

### Measured Live GP-150 Hardware Compute & Optimization Progression (`P001`)

Measured on a physical USB-C GP-150 (`792 MHz` Cortex-M7F, `1,056,000` cycles = `1.333 ms` block budget, `2/20` IRs & `5/20` NAMs loaded):

| Release / Stage | `cpu_pct` | `isr_cyc` (avg / peak) | `nam_cyc` | Overruns (`rec`) | Key Optimization |
| :--- | :---: | :---: | :---: | :---: | :--- |
| Phase 0 Baseline | `74.0%` | — | — | `0` | Pre-optimization reference |
| `v0.5.3` | `66.0%` | — | — | `0` | Fast Padé `tanh`, zero-bounds loops, `.itcm` DSP |
| `v0.5.3-hotfix.1` | `64.5%` | `687,899` (`65.1%`) / — | `347,555` (`32.9%`) | `0` (`rec=0`) | `tiles8` kernels, `40 KiB` ITCM reclaimed |
| **`v0.5.3-hotfix.2` / `.3`** | **`58.5%`** | **`621,850` (`58.9%`) / `672,614` (`63.7%`)** | **`283,964` (`26.9%`)** | **`0` (`rec=0`)** | Tap-outer A2-Lite kernel + zero-wait DTCM weight mirror (`-18.3%` NAM) |

Per-block breakdown (`v0.5.3-hotfix.2`, `Build #2026122501`, `crc16=0x333A`, `fpscr_fz=true`): `NAM=283,964`, `Whitebox=124,547`, `CAB=92,504`, `RVB=48,851`, `EQ=10,793`, `Other=23,959` cycles.  
USB-MIDI SysEx Control RTT (`25` polls): `1.73 ms` min · `2.66 ms` median · `3.11 ms` p95 · `3.20 ms` max.

### Reproducing Latency Tests

```bash
cd opengp150
# Deterministic host DSP impulse latency test (runs in CI & offline)
cargo test -p opengp150 --release --test gp150_tests dsp_algorithmic_latency_all_stages -- --exact --nocapture

# Live physical GP-150 DSP compute & USB-MIDI RTT benchmark (pedal connected over USB-C)
cargo test -p opengp150 --release --features hw-tests --test gp150_tests live_hw_midi_and_dsp_latency_benchmark -- --exact --nocapture --test-threads=1
```

</details>

<details>
<summary><strong>📦 Release Downloads & Platform Installation (FW, macOS, Windows, Linux Qt6, Android)</strong></summary>

Download prebuilt binaries from [GitHub Releases](https://github.com/GalangKangin/OpenGP150/releases). Each tagged release publishes five platform assets alongside a unified `SHA256SUMS.txt`:

| Asset | Platform | Notes |
| :--- | :--- | :--- |
| `OpenGP150-FW-<ver>.bin` | GP-150 | Verified `HTFW` v1 firmware package; always verify with `--verify-fw` before flashing. |
| `OpenGP150-Suite-<ver>-macos-arm64.zip` | macOS (Apple Silicon) | Contains ad-hoc signed `GP-150 Custom Suite.app` (`gp150-suite`, `opengp150`, `gp150`). |
| `OpenGP150-Suite-<ver>-windows-x64.zip` | Windows 10/11 (x64) | Contains windowless GUI (`gp150-suite.exe`), CLI (`opengp150.exe`), `README_WINDOWS.txt`, and `Citrus_Roar120_Whitebox.amp`. |
| `OpenGP150-Suite-<ver>-linux-x64-qt.tar.gz` | Linux (x64, Qt6) | Contains native Qt6 wrapper (`opengp150-qt`), `opengp150` CLI, `gp150-suite`, `.desktop`, `99-opengp150.rules`, and `install-linux.sh`. |
| `OpenGP150-Suite-<ver>-android.apk` | Android 8.0+ (API 26+) | Native companion APK with USB-C OTG + BLE MIDI + Demo simulator. |

1. **Verify download checksums:**
   - macOS/Linux: `shasum -a 256 -c SHA256SUMS.txt` (or `sha256sum -c SHA256SUMS.txt`)
   - Windows (PowerShell): `Get-FileHash OpenGP150-* -Algorithm SHA256` against `SHA256SUMS.txt`
2. **Firmware (`OpenGP150-FW-<ver>.bin`):** Run `opengp150 --verify-fw OpenGP150-FW-<ver>.bin` and confirm `SAFE FOR PHYSICAL GP-150 HARDWARE` before flashing with `opengp150 --flash-fw OpenGP150-FW-<ver>.bin`.
3. **macOS:** Extract `OpenGP150-Suite-<ver>-macos-arm64.zip`. If macOS Gatekeeper warns on an ad-hoc signed download, run `xattr -dr com.apple.quarantine "GP-150 Custom Suite.app"` before launching.
4. **Windows:** Extract `OpenGP150-Suite-<ver>-windows-x64.zip` and double-click **`gp150-suite.exe`** (or run **`opengp150.exe`** from PowerShell/Terminal). OpenGP150 uses Windows class-compliant inbox drivers (`winmm.dll` USB-MIDI and `usbaudio2.sys` USB Audio Class 2.0) — **do not** install Zadig/WinUSB drivers and no external `.dll` files are required (see [docs/README_WINDOWS.txt](docs/README_WINDOWS.txt)).
5. **Linux (Qt6 Suite):** Extract `OpenGP150-Suite-<ver>-linux-x64-qt.tar.gz`, then run `sudo ./install-linux.sh` to install `opengp150-qt`, `opengp150`, `gp150-suite`, desktop entry, and `udev` rules (`84ef:0186`, `84ef:0187`, `1fc9:0135` for non-root USB-C access). See [linux-qt/README.md](linux-qt/README.md) to build from source (`cmake`, `g++`, `qt6-base-dev`).
6. **Android:** Install `OpenGP150-Suite-<ver>-android.apk` and connect the GP-150 via a USB-C OTG cable (USB Bulk EP3) or Bluetooth LE MIDI (or test offline with Demo mode).

</details>

<details>
<summary><strong>🛠️ Workspace Architecture & Building from Source</strong></summary>

### Workspace Architecture

| Crate | Target | Role |
| :--- | :--- | :--- |
| **`crates/opengp150-core`** | `#![no_std]` | Shared firmware core: CRC-8 (`0x31`), `DataXfer` (`0xEFFE`) SPI1 framing, 12-slot stereo DSP engine (`48 kHz`, `64`-sample blocks), Official NAM A2-Lite WaveNet engine, UPOLS FFT cabinet IR engine, 8 built-in whitebox schematic amp models + custom `OWBX` v1 `.amp` loader, nibble-encoded USB-MIDI SysEx (`0x33011`..`0x330FF`), CH641 PMU / Jieli BT protocol, UAC2 USB audio, and FCB/FLASH layout definitions. |
| **`crates/opengp150-fw`** | `thumbv7em-none-eabihf` | Bare-metal Cortex-M7F firmware targeting the GP-150 memory map (`ITCM @ 0x00000000`, `DTCM @ 0x20000000`, `OCRAM @ 0x20200000`, `XIP/SDRAM @ 0x80000000`) and peripherals (`FlexSPI1`, `SAI1` + `eDMA`, `LPSPI1` BT/PMU, `LPSPI4` TFT LCD, `USB1`, `IOMUXC`, `ADC`/`PWM`). |
| **`crates/opengp150-recover`** | `thumbv7em-none-eabihf` | OCRAM recovery & RAM flash-loader payloads loaded via NXP ROM Serial Downloader Protocol (`SDP`, VID `0x1FC9` / PID `0x0135`) for Sector 0 FCB recovery and SPI NOR status diagnostics. |
| **`opengp150`** (`src/`) | Host (`macOS` / `Linux` / `Windows`) | Desktop controller GUI (`gp150-suite`, `eframe`/`egui`), console CLI (`opengp150`), LZO1X-1 compressor, `HTFW` v1 `.bin` builder/verifier (`--pack-fw` / `--verify-fw`), Mode 2 firmware flasher (`--flash-fw`), SDP recovery tools, `.wav` IR & `.nam` A2-Lite preparer, and `OpenGP150-FW (Virtual)` host testbed. |
| **`android/`** | Android (`minSdk 26`, `targetSdk 35`) | Native Kotlin + Jetpack Compose companion app (`OpenGP150 Companion`) supporting USB-C OTG Bulk EP3, **USB-C OTG Firmware Updater**, Bluetooth LE MIDI, **BT MIDI Controller Bridge**, Demo simulator, Rig Editor, **Visual MIDI & Stomp Deck**, MIDI CC Mapper & Learn, NAM/IR Vault, Factory Reset, and Tuner/Global Settings. |
| **`linux-qt/`** | Linux (`x64`, `Qt6 Widgets`) | Native C++17 + Qt6 GUI wrapper (`opengp150-qt`) styled in dark Studio Graphite, exposing Diagnostics, Scenes/Looper/MIDI, **Custom C/C++ FX (`.ogfx`)**, verify-gated Firmware Updater, 10-screen Emulator & Guide Capture previews, Factory Reset, and XDG/udev packaging (`84ef:0186`, `84ef:0187`, `1fc9:0135`). |
| **`crates/opengp150-wasm`** | `wasm32-unknown-unknown` | Standalone zero-dependency Rust-to-WASM firmware UI & DSP simulator (`docs/wasm/opengp150_fw_sim.wasm`) powering the live interactive `320×240` TFT simulator on `docs/index.html` using the real `opengp150-core` `FwNode`, `DspEngine`, and `lcd_ui` renderer. |
| **`sdk/` & `examples/custom_fx/`** | C / C++ (`thumbv7em-none-eabihf`) | OpenGP150 **`.ogfx` Custom Effect Plugin SDK** (`opengp150_fx.h`, `opengp150_fx.ld`, `Makefile`, `CMakeLists.txt`) + compilable C/C++ examples (`warm_fuzz_dst.cpp` as `DST`, `stereo_tremolo_mod.c` as `MOD`). |

### Prerequisites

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

### Build & Test Linux Qt6 Suite Wrapper

```bash
sudo apt-get install -y cmake g++ qt6-base-dev
cd opengp150/linux-qt
cmake -B build -DCMAKE_BUILD_TYPE=Release
cmake --build build -j
QT_QPA_PLATFORM=offscreen ./build/opengp150-qt --version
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
./target/release/opengp150 --pack-fw target/thumbv7em-none-eabihf/release/opengp150-fw "../OpenGP150-FW-0.6.2-hotfix.4.bin"

# Verify hardware safety preflight (must report: SAFE FOR PHYSICAL GP-150 HARDWARE)
./target/release/opengp150 --verify-fw "../OpenGP150-FW-0.6.2-hotfix.4.bin"

# Optional: inspect unpacked HTFW regions or dry-run in virtual engine
./target/release/opengp150 --inspect-fw "../OpenGP150-FW-0.6.2-hotfix.4.bin"
./target/release/opengp150 --flash-fw "../OpenGP150-FW-0.6.2-hotfix.4.bin" --virtual

# Flash live to connected GP-150 via USB-MIDI (only after --verify-fw passes)
./target/release/opengp150 --flash-fw "../OpenGP150-FW-0.6.2-hotfix.4.bin"

# Launch the OpenGP150 Suite GUI (windowless desktop binary on Windows/macOS, or opengp150)
./target/release/gp150-suite
```

</details>

<details>
<summary><strong>💻 Full CLI Reference</strong></summary>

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
| `opengp150 --scene <1..4>` | Switch active preset scene (`S1..S4`) |
| `opengp150 --looper <op>` | Control 3-min SDRAM looper (`status\|rec\|stop\|undo\|clear\|pre\|post`) |
| `opengp150 --factory-reset <scope>` | Full factory reset (`global\|patches\|all`, zero downgrade) |
| `opengp150 --pack-fx <elf> <out.ogfx> ...` | Pack ARM Thumb-2 PIC ELF into CRC-protected `.ogfx` plugin (`--name`, `--category`, `--param`, `--stereo`, `--state-bytes`) |
| `opengp150 --inspect-fx <file.ogfx>` | Validate & inspect `.ogfx` header, CRC-32, offsets, and parameters |
| `opengp150 --upload-fx <file.ogfx> [...]` | Upload `.ogfx` plugin to GP-150 (`--slot 0..7`, `--category <cat>`, `--assign 1..12`, `--virtual`) |
| `opengp150 --list-fx [--virtual]` | List all 8 Custom C/C++ FX slots, categories, sizes & fault flags |
| `opengp150 --classify-fx <0..7> <cat>` | Re-classify installed FX (`pre\|wah\|dst\|amp\|nr\|cab\|eq\|mod\|dly\|rvb\|vol\|other`) |
| `opengp150 --assign-fx <0..7> <1..12>` | Assign an installed Custom FX slot to a rig chain slot (`1..12`) |
| `opengp150 --delete-fx <0..7>` | Clear a Custom C/C++ FX slot from GP-150 |
| `opengp150 --emulator` | Launch interactive 1:1 GP-150 hardware emulator |
| `opengp150 --emu-snapshot <scr> <png>` | Render LCD screen (`home\|stomp\|params\|chain\|global\|setlist\|rhythm\|looper\|tuner\|autotrim`) to PNG |
| `opengp150 --switch-stress [N]` | Stress-test `N` rapid NAM <-> non-NAM preset switches |
| `opengp150 --bt <on\|off>` | Enable or disable Bluetooth module |
| `opengp150 --inspect-whitebox <amp\|file.amp>` | Inspect built-in amp or `.amp` netlist |
| `opengp150 --pack-fw <elf> <out.bin>` | Package ARM ELF into `HTFW` `.bin` |
| `opengp150 --inspect-fw <bin> [dir]` | Verify `HTFW` CRC-16 and optionally unpack regions |
| `opengp150 --verify-fw <bin>` | Run hardware preflight & partition checks (`exit 0` if safe) |
| `opengp150 --flash-fw <bin> [--virtual]` | Flash `.bin` over Mode 2 USB-MIDI SysEx (`--virtual` dry-run) |
| `opengp150 --recover-fcb [elf\|bin]` | Recover Sector 0 FCB via NXP ROM SDP (`0x1FC9:0x0135`) |
| `opengp150 --sdp-flash-inspect [elf\|bin]` | Inspect SPI NOR JEDEC & SR1–SR3 via SDP RAM flashloader |

</details>

<details>
<summary><strong>🙏 Credits & Open-Source Acknowledgments</strong></summary>

- **Neural Amp Modeling:** Compatible with **NeuralAmpModelerCore** ([sdatkinson/NeuralAmpModelerCore](https://github.com/sdatkinson/NeuralAmpModelerCore), MIT License) and **Neural Amp Modeler** ([sdatkinson/neural-amp-modeler](https://github.com/sdatkinson/neural-amp-modeler), MIT License) for `.nam` WaveNet, LSTM, Linear, `SlimmableContainer`, and `Sequential` architectures.
- **NAM A2 Engine Optimizations:** Cortex-M7F `T=6`/`T=12` A2-Lite ITCM kernels, `.namb` binary container parsing, and A2-Lite/A2-Full reference verification informed by **NAM A2 Engine** ([tone-3000/nam-a2-engine](https://github.com/tone-3000/nam-a2-engine), MIT License, Tone 3000 & contributors).
- **Audio Samples:** Built-in acoustic drum kit samples are sourced from **Virtuosity Drums** ([Versilian Studios](https://vis.versilstudios.com) & Austin McMahon, auxiliary percussion by VSCO 2 / Karoryfer, **CC0 1.0 Universal**) and **Salamander Drumkit** (Alexander Holm / Rytmenpinne, kick sample, **CC-BY 3.0**).
- **Desktop, Linux Qt6 & Android Libraries:** Powered by `eframe`/`egui`, `wgpu`, `midir`, `btleplug`, `rfd`, `serde`, `tokio`, `ureq`, **Qt6 Widgets** (`LGPL-3.0 / GPL-3.0`), Kotlin, and AndroidX Jetpack Compose. See [CREDITS.md](CREDITS.md) for full details and licenses.

</details>

---

[Hardware Safety](docs/HARDWARE_SAFETY.md) · [Contributing](CONTRIBUTING.md) · [Credits](CREDITS.md) · [Changelog](CHANGELOG.md) · Licensed under **GNU General Public License v3.0 only** (`GPL-3.0-only`) — see [LICENSE](LICENSE).
