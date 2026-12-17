# OpenGP150 Hardware Safety Guide (Valeton GP-150 / NXP i.MX RT1062)

Before compiling, modifying, or flashing custom firmware onto a physical **Valeton GP-150**, read and uphold every invariant below. Always run the preflight check first:

```bash
./target/release/opengp150 --verify-fw OpenGP150-FW-0.5.1.bin
```

Only proceed to `--flash-fw` when the verdict prints `SAFE FOR PHYSICAL GP-150 HARDWARE`.

## Mandatory Hardware & Flash Safety Rules

1. **Never write SPI NOR status registers (`0x01`, `0x31`, `0x11`).**
   - Stock Valeton hardware depends on the SPI NOR status/protection bits (`SR1`/`SR2`/`SR3`) programmed at the factory.
   - `crates/opengp150-fw/src/flexspi.rs` (`GP150_FLEXSPI_LUT`) leaves `Seq 5` (Write SR2 `0x31`) and `Seq 7` (Chip Erase `0x60`) blank (`0`) so runtime firmware cannot alter flash status/protection registers or bulk-erase the chip.
   - Never add status-register write commands (`0x01`, `0x31`, `0x11`) into FlexSPI LUT sequences or runtime flash paths.

2. **Keep `IOMUXC_GPR1[19] = 0`.**
   - In `crates/opengp150-fw/src/clocks.rs`, `IOMUXC_GPR1` (`0x400A_C004`) is masked with `v & 0xFFF1_F000`, keeping bit 19 (`0x0008_0000`, `SAI1_MCLK_DIR` / ENET/SAI clock direction mux) cleared to `0` to match the GP-150 codec clocking topology and avoid bus/clock faults.

3. **Respect FlexRAM DTCM and OCRAM non-cacheable DMA limits (`<= 16 KiB` each).**
   - Linker script `crates/opengp150-fw/link.x` enforces both compile-time `ASSERT`s:
     - **DTCM `.data + .bss <= 16 KiB` (`16384 B`)**: Out of 32 KiB total DTCM (`0x2000_0000..0x2000_8000`), at least 16 KiB must remain free for stack headroom (`_stack_start = 0x2000_8000`).
     - **Non-cacheable `.ocram_dma <= 16 KiB` (`16384 B`)**: Sits inside MPU Region 6 at `0x2020_0000` for eDMA/USB/SPI DMA descriptors and rings.
   - Place large per-slot DSP, reverb, delay, NAM, or cabinet IR buffers in `.ocram_bss` (`0x2020_4000+`, cacheable OCRAM2) or `.sdram_bss` (`0x8040_0000+`, SDRAM), **never** in DTCM or `.ocram_dma`.

4. **Zero-fill semantics of `.ocram_bss`, `.ocram_dma`, and `.sdram_bss`.**
   - In `crates/opengp150-fw/src/main.rs`, `reset_init()` explicitly zeroes `.bss`, `.ocram_dma`, `.ocram_bss`, and `.sdram_bss` at boot before entering `firmware_main()`.
   - Any `static` placed in `#[unsafe(link_section = ".ocram_bss")]` (or `.sdram_bss`) starts all-zeros at boot; any non-zero defaults **must** be initialized explicitly inside `firmware_main()`.

5. **`reset_init` must stay in `.itcm` (`0x0000_0000`).**
   - `reset_init` (`#[unsafe(link_section = ".text.Reset_Handler")]`, placed in `.itcm` by `link.x`) reloads Region `0x62` SDRAM (`0x8000_0000`) from SPI NOR via `flexspi::reload_sdram_app_from_nor()` **before** copying `.data` (`__sidata`) or calling `firmware_main()`.
   - Moving `reset_init` or its FlexSPI reload path out of ITCM into XIP/SDRAM will fault on cold boot before SDRAM is populated.

6. **Session-only `EXTREME` (`864 MHz @ 1.400 V`) overclock policy.**
   - Persisted flash globals and cold-boot restore (`persist_globals` / `restore_from_nor_flash`) clamp `cpu_mode >= 5` down to `4` (`TURBO`, `792 MHz`) so cold boots never restore `EXTREME` blindly without voltage ramp validation.
   - Live runtime telemetry enforces `TEMPMON` die-temperature throttling (`>= 85°C` steps `EXTREME -> TURBO`) and unplugged low-battery protection (`< 3500 mV` steps `EXTREME -> AUTO`), preventing thermal runaway or brownout bootloops.

## Partition Preservation & Recovery

- `OpenGP150-FW-*.bin` packages only Region `0x62` (`App` starting at `0x0003_8000`), leaving the stock bootloader (`0x000000..0x038000`), FCB Sector 0, and stock partitions untouched when flashed via Mode 2 (`--flash-fw`).
- If Sector 0 FCB or flash protection recovery is ever required over NXP ROM Serial Downloader Protocol (`SE Blank RT Family`, VID `0x1FC9` / PID `0x0135`), inspect `src/sdp.rs` and the embedded bare-metal recovery tools under `crates/opengp150-recover/` (`--recover-fcb`, `--sdp-flash-inspect`).
