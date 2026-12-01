# OpenGP150

**Status:** Alpha `0.1.0` (`v0.1.0-alpha`) · **License:** GNU General Public License v3.0 (`GPL-3.0-only`)

Open-source (**GPL-3.0-only**), clean-room bare-metal firmware, real-time guitar DSP engine, desktop controller suite, IR/NAM librarian, whitebox circuit modeler, and `HTFW` package builder/verifier for the **Valeton GP-150** multi-effects processor (NXP i.MX RT1062 Cortex-M7F @ 600 MHz).

> **Read [docs/HARDWARE_SAFETY.md](docs/HARDWARE_SAFETY.md) before flashing physical hardware.**  
> Always validate images with `opengp150 --verify-fw <bin>` and confirm `SAFE FOR PHYSICAL GP-150 HARDWARE` prior to flashing.

---

## Workspace Architecture

| Crate | Target | Role |
| :--- | :--- | :--- |
| **`crates/opengp150-core`** | `#![no_std]` | Shared firmware core: CRC-8 (`0x31`), `DataXfer` (`0xEFFE`) SPI1 framing, 12-slot stereo DSP engine (`48 kHz`, `64`-sample blocks), Official NAM A2-Lite WaveNet engine, UPOLS FFT cabinet IR engine, 8 built-in whitebox schematic amp models + custom `OWBX` v1 `.amp` loader, nibble-encoded USB-MIDI SysEx (`0x33011`..`0x330FF`), CH641 PMU / Jieli BT protocol, UAC2 USB audio, and FCB/FLASH layout definitions. |
| **`crates/opengp150-fw`** | `thumbv7em-none-eabihf` | Bare-metal Cortex-M7F firmware targeting the GP-150 memory map (`ITCM @ 0x00000000`, `DTCM @ 0x20000000`, `OCRAM @ 0x20200000`, `XIP/SDRAM @ 0x80000000`) and peripherals (`FlexSPI1`, `SAI1` + `eDMA`, `LPSPI1` BT/PMU, `LPSPI4` TFT LCD, `USB1`, `IOMUXC`, `ADC`/`PWM`). |
| **`crates/opengp150-recover`** | `thumbv7em-none-eabihf` | OCRAM recovery & RAM flash-loader payloads loaded via NXP ROM Serial Downloader Protocol (`SDP`, VID `0x1FC9` / PID `0x0135`) for Sector 0 FCB recovery and SPI NOR status diagnostics. |
| **`opengp150`** (`src/`) | Host (`macOS` / `Linux` / `Windows`) | Desktop controller GUI (`eframe`/`egui`), CLI tools, LZO1X-1 compressor, `HTFW` v1 `.bin` builder/verifier (`--pack-fw` / `--verify-fw`), Mode 2 firmware flasher (`--flash-fw`), SDP recovery tools, `.wav` IR & `.nam` A2-Lite preparer, and `OpenGP150-FW (Virtual)` host testbed. |

---

## Key Features

- **12-Block Real-Time Stereo DSP Engine (`48 kHz`, `64`-sample block):**
  - Clean-room effect chain with stereo L/R routing (`routes` per slot), glitch-free preset crossfading, standardized `-18 dBFS` RMS gain staging, tuner, drum machine, and expression pedal mapping.
- **Whitebox Schematic Circuit Modeling (`OWBX` v1 / `.amp`):**
  - **8 built-in schematic amp models** across 6 classic amps: `FenderTwinAB763`, `VoxAc30TopBoost`, `MarshallJcm800_2203`, `OrangeOr120`, `SoldanoSlo100Lead`, plus 3 channels of `MesaDualRec` (`Ch1`, `Ch2`, `Ch3`), with selectable reactive cabinet impedance loads.
  - Supports user-editable Amplex-style `.amp` netlists — see [examples/Orange_OR120_Whitebox.amp](examples/Orange_OR120_Whitebox.amp) and [examples/README.md](examples/README.md).
- **Neural Amp Modeler (NAM) & Impulse Response (CAB IR) Support:**
  - Exact Official NAM Architecture 2 (`A2-Lite`, 23 layers x 3 channels) `.nam`/`.namb` and `SlimmableContainer` import (`OPNM` wire format) alongside `.wav` IR resampling/UPOLS FFT convolution (up to 2048 taps).
- **USB-MIDI Controller & Virtual Firmware Engine:**
  - Connects to a physical GP-150 over USB-MIDI (`midir`) or runs against `OpenGP150-FW (Virtual)` with zero hardware attached.
  - Supports standard Valeton preset/FX/IR/NAM commands plus `OpenGP150` custom diagnostics (`0x330EA..0x330FF`).
- **Safe Single-Region `HTFW` Packaging & Mode 2 Flashing:**
  - Packages `thumbv7em-none-eabihf` ELF images into LZO1X-1 compressed, CRC-16/MODBUS signed `HTFW` v1 packages (`OpenGP150-FW-0.1.0-alpha.bin`), writing only the Region `0x62` app slice (`0x0003_8000`) while leaving the stock bootloader and FCB Sector 0 intact.

---

## Prerequisites & Building from Source

Install Rust (`rustup`) with the Cortex-M7F hard-float embedded target:

```bash
rustup target add thumbv7em-none-eabihf
```

### Build & Run Tests

```bash
cd opengp150

# Run unit & integration tests on host (hardware-only tests are marked #[ignore])
cargo test -p opengp150-core -p opengp150 --release

# Build bare-metal ARM Cortex-M7F firmware ELF and recovery payloads
cargo build --release -p opengp150-fw -p opengp150-recover --target thumbv7em-none-eabihf

# Build host CLI & Suite GUI
cargo build --release -p opengp150
```

### Package, Verify, and Launch

```bash
# Package ARM ELF -> custom HTFW .bin
./target/release/opengp150 --pack-fw target/thumbv7em-none-eabihf/release/opengp150-fw "../OpenGP150-FW-0.1.0-alpha.bin"

# Verify hardware safety preflight (must report: SAFE FOR PHYSICAL GP-150 HARDWARE)
./target/release/opengp150 --verify-fw "../OpenGP150-FW-0.1.0-alpha.bin"

# Optional: inspect unpacked HTFW regions or dry-run in virtual engine
./target/release/opengp150 --inspect-fw "../OpenGP150-FW-0.1.0-alpha.bin"
./target/release/opengp150 --flash-fw "../OpenGP150-FW-0.1.0-alpha.bin" --virtual

# Flash live to connected GP-150 via USB-MIDI (only after --verify-fw passes)
./target/release/opengp150 --flash-fw "../OpenGP150-FW-0.1.0-alpha.bin"

# Launch the OpenGP150 Suite GUI
./target/release/opengp150
```

---

## CLI Reference

| Command | Description |
| :--- | :--- |
| `opengp150` | Launch the desktop Suite GUI |
| `opengp150 --ports` | List paired USB-MIDI ports |
| `opengp150 --probe [1..99]` | Read preset & IR/NAM library slots from GP-150 |
| `opengp150 --flash-diag` | Query live SPI NOR JEDEC / SR1–SR3 / FlexSPI1 diagnostics |
| `opengp150 --audio-diag` | Query live `SAI1`/eDMA/codec & NAM runtime telemetry |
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

## License

Licensed under the **GNU General Public License v3.0 only** (`GPL-3.0-only`). See [LICENSE](LICENSE).
