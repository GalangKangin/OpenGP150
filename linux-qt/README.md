# OpenGP150 Linux Qt6 Suite (`opengp150-qt`)

Native **C++17 + Qt6 Widgets** desktop wrapper for OpenGP150 on Linux, styled in OpenGP150's dark **Studio Graphite** theme. It wraps `opengp150` (CLI, diagnostics, verify-gated firmware updater, factory reset, and 1:1 hardware emulator) and optionally launches `gp150-suite` (full real-time rig editor).

## Dependencies (Debian / Ubuntu)

```bash
sudo apt-get update
sudo apt-get install -y cmake g++ qt6-base-dev
```

## Build from Source

```bash
cd linux-qt
cmake -B build -DCMAKE_BUILD_TYPE=Release
cmake --build build -j
QT_QPA_PLATFORM=offscreen ./build/opengp150-qt --version
```

## Install (Bundle or Local Build)

From an extracted `OpenGP150-Suite-<ver>-linux-x64-qt.tar.gz` archive:

```bash
sudo ./install-linux.sh
```

This installs `opengp150-qt`, `opengp150`, `gp150-suite` (when present), the desktop entry (`opengp150-qt.desktop`), and udev rules (`99-opengp150.rules`) granting non-root USB-C access for VID/PIDs `84ef:0186` (App Mode), `84ef:0187` (Mode 2 Bootloader), and `1fc9:0135` (NXP ROM SDP).

## Tabs

1. **Overview & Diagnostics:** USB-MIDI & BLE-MIDI scan, preset probe, audio/DSP, SPI NOR flash, MIDI/stomp diag, and NAM switch stress test.
2. **Presets, Looper & MIDI:** Scene switching (`S1–S4`), 3-minute SDRAM looper transport, CPU mode (`0..5`), EXT jack mode (`Dual FS` / `Ext EXP` / `TRS MIDI`), Bluetooth toggle, and raw MIDI hex sender.
3. **Firmware Updater:** Always runs `opengp150 --verify-fw <bin>` first and blocks flashing unless `SAFE FOR PHYSICAL GP-150 HARDWARE` is confirmed. Supports `--virtual` dry-run.
4. **Emulator & Guide Captures:** Preview and save crisp PNG captures of all 10 1:1 LCD screens (`home`, `stomp`, `params`, `chain`, `global`, `setlist`, `rhythm`, `looper`, `tuner`, `autotrim`), or launch the interactive emulator window.
5. **System & Factory Reset:** Confirmation-gated Global, Presets/Patches, and Full Factory Reset actions.
6. **Console Log:** Live stdout/stderr stream and exit codes for every invoked command.
