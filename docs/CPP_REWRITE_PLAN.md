# OpenGP150 C/C++20 Rewrite Preparation Plan

> [!IMPORTANT]
> This document is a **planning and architecture blueprint only**. Do not create `opengp150-cpp/` or rewrite Rust firmware into C/C++ until the current Rust `v0.5.3` baseline is signed off on hardware.

## 1. Goals & Constraints

- **Target MCU:** NXP i.MX RT1062 (ARM Cortex-M7F @ `528–864 MHz`, `D-Cache`/`I-Cache`, FPU `FPv5-D16`, `FPSCR.FZ = 1`, `FPSCR.DN = 1`).
- **Audio Contract:** `48 kHz` / `44.1 kHz`, 24-bit `SAI1` RX/TX DMA, 64-sample block (`1.333 ms` budget = `1,056,000 cyc @ 792 MHz`), `0 / 0` overruns.
- **Lossless Accuracy Bar:** `NamA2LiteEngine` MUST stay at lossless `f32` parity (`<= 1e-5` max error vs. reference `NeuralAmpModelerCore` v0.6.1). Zero weight quantization shortcuts.
- **Zero-Regression Safety:** Preserve all verified hardware invariants, QSPI flash partition bounds, SEMC SDRAM allocations, wire protocols, and trademark-neutral naming.

---

## 2. Proposed CMake / Ninja / CMSIS-DSP Layout

```text
opengp150-cpp/
  CMakeLists.txt
  cmake/arm-none-eabi-rt1062.cmake
  linker/rt1062_gp150.ld
  third_party/
    CMSIS-DSP/                  # arm_rfft_fast_f32, arm_dot_prod_f32
  src/
    core/                       # Pure platform-independent C++20 (host-testable)
      fx_module.hpp             # Abstract / CRTP FxModule interface
      dsp_engine.cpp
      nam_a2_lite.cpp           # Lossless f32 WaveNet + SlimmableContainer + Sequential
      upols_cab.cpp             # 512 / 1024 / 2048 tap UPOLS FFT IR
      whitebox.cpp              # Schematic preamp/power/sag/tonestack blocks
      acoustic_sim.cpp          # 5-biquad body resonance bank + piezo mode
      micro_doubler.cpp         # Dual-grain Hann crossfade +/-cents stereo doubler
      poly_drop.cpp             # WSOLA polyphonic drop-tune shifter
      spillover.cpp             # Isolated tail capture & drain ring (-90 dBFS auto-stop)
      drums.cpp                 # 16-groove acoustic drum machine (4/4, 3/4, 6/8, 5/4, 7/8)
      looper.cpp                # 180 s SDRAM looper + bar-quantized sync
      setlist.hpp               # 8 setlists x 32 songs (OGS1 + CRC32)
      ogp_bundle.hpp            # OGP1: base64url + CRC32 share codec
      midi_router.cpp           # Unified TRS + USB + MMA BLE MIDI router
      fw_node.cpp               # Protocol handler & state machine
    fw/                         # Bare-metal i.MX RT1062 HAL
      startup.cpp               # Vector table, FlexRAM config, .itcm/.sdram_bss init
      clocks_pmu.cpp            # DCDC_REG3 ramp, PLL1 OPP modes, TEMPMON guard
      sai_codec.cpp             # SAI1 eDMA + ES7243/ES8156 I2C
      flexspi_nor.cpp           # Read-only status safe XIP flash driver
      usb1_uac2_midi.cpp        # USB-C composite UAC2 + MIDI + SysEx + 0x00070 trigger
      controls_uart.cpp         # Companion MCU UART + FS A/B + EXP1/EXP2 ADC
      lpspi_lcd.cpp             # ST7789V 320x240 non-blocking DMA bursts
  tests/
    golden_parity_tests.cpp     # Differential checks against Rust v0.5.3 golden vectors
```

Build invocation:
```bash
cmake -B build-rt1062 -G Ninja -DCMAKE_TOOLCHAIN_FILE=cmake/arm-none-eabi-rt1062.cmake -DCMAKE_BUILD_TYPE=Release
ninja -C build-rt1062
```
Compiler flags: `-std=c++20 -mcpu=cortex-m7 -mfpu=fpv5-d16 -mfloat-abi=hard -O3 -fno-exceptions -fno-rtti -ffp-contract=fast -Wall -Wextra`.

---

## 3. Verified Memory Maps (Zero-Overlap Contract)

### A. On-Chip & External RAM (Verified from `opengp150-fw` v0.5.3-hotfix.2 ELF)

| Region | Base Address | Used | Limit | Free | Contents |
| :--- | :--- | ---: | ---: | ---: | :--- |
| `.vector_table + .itcm` | `0x0000_0000` | `185,688 B` | `229,376 B` | `43,688 B` | ISR vectors, hottest DSP kernels (`UPOLS FFT`, `DST`, `Whitebox`, `NAM A2-Lite tap-outer`) |
| `DTCM (.data + .bss)` | `0x2000_0000` | `8,044 B` | `16,384 B` | `8,340 B` | IRQ counters/pointers + 0-wait `DTCM_A2_MIRROR` active A2-Lite weights (`7,488 B`) |
| `.ocram_dma` | `0x2020_0000` | `14,816 B` | `16,384 B` | `1,568 B` | 32-byte-aligned non-cacheable `SAI1`/USB/SPI DMA descriptors & rings |
| `.ocram_bss` | `0x2020_39E0` | `506,752 B` | `507,904 B` | `1,152 B` | Active DSP scratch, FFT workbuffers, `DspEngine` core state (`+nam_ts_cache`) |
| `.sdram_bss` | `0x8040_0000` | `27,576,704 B` | `29,360,128 B` | `1,783,424 B` | 3-Min Looper (`~16.5 MiB`), 4-Scene NAM Cache, `FxLineMemory` (`MicroDoublerBuf` `32 KiB`, `SpilloverBuf` `128 KiB`, `AcousticSimState`), `SetlistBank` (`5.3 KiB`) |

> [!CAUTION]
> **Explicit Runtime Init:** Every `.ocram_bss` and `.sdram_bss` static with non-zero defaults MUST be initialized explicitly inside `firmware_main()` before enabling audio DMA or interrupts.

### B. QSPI Flash Partition Map (16 MiB Total)

| Partition | Start | End | Size | Notes |
| :--- | :--- | :--- | ---: | :--- |
| Bootloader + FCB | `0x0000_0000` | `0x0003_8000` | `224 KiB` | Vendor-compatible FCB + ROM boot header |
| Application XIP | `0x0003_8000` | `0x00F0_0000` | `~14.78 MiB` | Firmware `.text` / `.rodata` + CC0 drum samples |
| Global Settings | `0x00F0_0000` | `0x00F0_1000` | `4 KiB` | `GlobalSettings` (`80 B`) + CRC |
| Presets `P001..P099` | `0x00F0_1000` | `0x00F6_5000` | `400 KiB` | Preset slots + scenes + control/MIDI maps |
| Cab IR Slots `1..8` | `0x00F6_8000` | `0x00F7_0000` | `32 KiB` | User IR storage |
| NAM Slots `1..10` | `0x00F7_0000` | `0x00F9_0000` | `128 KiB` | Primary user NAM captures |
| Cab IR Slots `9..10` | `0x00F9_0000` | `0x00F9_4000` | `16 KiB` | Extended user IR slots |
| NAM Slots `11..15` | `0x00F9_4000` | `0x00FA_3000` | `60 KiB` | Expanded `+5` NAM capture slots |
| Setlist Bank (`OGS1`) | `0x00FA_4000` | `0x00FA_C000` | `32 KiB` | `8 x 4 KiB` sectors, magic `OGS1` + CRC32 |
| Free Contiguous Tail | `0x00FA_C000` | `0x0100_0000` | `336 KiB` | Reserved for future expansion |

---

## 4. Hardware Safety Invariants

1. **SPI NOR Safety:**
   - **FORBIDDEN** opcodes: `0x01` (WRSR), `0x31` (WRSR2), `0x11` (WRSR3). Never write flash status registers.
   - Keep `IOMUXC_GPR1[19] = 0` at all times.
2. **Clocking & OPP Scaling (`ECO | AUTO | TURBO | EXTREME`):**
   - On step-up: ramp `DCDC_REG3` **before** increasing `PLL1`. On step-down: lower `PLL1` **before** dropping `DCDC_REG3`.
   - Maintain `IPG <= 150 MHz` and `SEMC <= 166 MHz`.
   - Leave `FlexSPI` and `SAI1` clocks undisturbed during dynamic CPU frequency transitions.
   - Enforce `TEMPMON > 85°C` thermal step-down and low-battery guard.
3. **Codec I2C Registers & Audio Headroom (ES7243/ES7243E + ES8156):**
   - **ES8156 DAC (`0x10` / fallback `0x12`):**
     - `reg 0x12 = 0x00` — **automute OFF** (POR default `0x04` gates quiet sustain!).
     - `reg 0x13 = 0x10` — unmute DAC output matching stock baseline.
   - **ES7243 / ES7243E ADC:**
     - Hardware ALC and hardware noise gate (`NGAT`) MUST remain **disabled**.
     - Discrete PGA trim (`set_adc_pga_trim`): `reg 0x08` maps `-20..=+12 dB` in `3 dB` steps around baseline (`0x10` / `0x11`).
   - Exact 24-bit scaling: `1.0 / 8_388_608.0` (`±0.1 dB` unity on bypassed chain).
   - Main Out Mode: `Stereo`, `Mono Sum` (`0.5 * (L + R)`), `Left Only`.

---

## 5. Frozen Wire Protocol & Binary Header

Do NOT break existing command IDs or header offsets; only add backward-compatible extensions:

- **Firmware `.bin` Header:** `OGPB` header carrying `FW_BUILD_ID` (monotonic integer from `BUILD_ID`) and `FW_GIT_HASH` (8-char short SHA), validated pre-flash.
- **USB Bootloader Framing:** `0x00070` (Mode 2 header), `0x00020` (spec), `0x00030` (block), `0x00040` (close), `0x00050` (verify), `0x00060` (finish).
- **Custom Command IDs (`0x330E3..0x330FF`):**
  - `0x330E3`: `CMD_CUSTOM_SETLIST` (subcommands `0x00` read 8-song chunk, `0x01` write meta/song, `0x02` select song, `0x03` persist to flash).
  - `0x330E4`: `CMD_CUSTOM_LOOPER` (status, action, config).
  - `0x330E5`: `CMD_CUSTOM_SCENES` (`S1..S4`).
  - `0x330E6..0x330EA`: Bulk xfer, preset names, MIDI stomp, MIDI CC map, slot names.
  - `0x330ED` / `0x330EF` / `0x330F0` / `0x330F1`: BT diag, MIDI diag, FW info, telemetry.
  - `0x330F3`: `CMD_CUSTOM_GLOBAL` — `GlobalSettings::WIRE_LEN = 80 B` (bytes `70..76` carry `reamp_dry_monitor`, `preset_spillover`, `exp1/exp2_auto_engage_mode`, `drum_phones_only`, `looper_bar_sync`, `exp_disengage_delay_10ms`, `exp_auto_deadzone`, `active_setlist_idx`, `active_song_idx`, `setlist_in_cycle`, `drum_tone`).
  - `0x330F4`: `CMD_CUSTOM_TUNER`.
  - `0x330F5`: `CMD_CUSTOM_DRUM` — `DrumState::WIRE_LEN = 8 B` (`enabled`, `bpm u16 LE`, `style 0..15`, `volume`, `sync`, `subdivision`).
  - `0x330F6`: `CMD_CUSTOM_CTRL_MAP` — `PresetControlMap::WIRE_LEN = 84 B` (legacy `28 B` decode supported; bytes `28..84` hold 4× `7 B` `ExpMorphTarget` for `EXP 1-A` and `EXP 1-B`).
  - `0x330F9`: `CMD_CUSTOM_AUDIO_CFG` (`44.1 / 48.0 kHz`, `512 / 1024 / 2048` IR taps).
  - `0x330FB`: `CMD_CUSTOM_SLOT_ROUTES`.
- **Portable Preset Bundles:** `OGP1:` prefix + unpadded `base64url` payload (`version u8`, `scene_led_colors[4]`, `preset[1128]`, `ctrl_map[84]`, `midi_cfg`, `scenes[580]`, trailing IEEE `CRC32 u32 LE`).

---

## 6. Pure C++20 `FxModule` Interface

Every FX block is isolated per slot with zero hidden global state:

```cpp
struct FxContext {
    float sample_rate;
    uint32_t block_size; // 64 samples
    uint8_t route;       // 0=Stereo, 1=Left, 2=Right
};

class FxModule {
public:
    virtual ~FxModule() = default;
    virtual void init(void* external_buf, size_t buf_bytes) noexcept = 0;
    virtual void reset() noexcept = 0;
    virtual void set_param(uint8_t idx, float value) noexcept = 0;
    virtual void process_block(float* left, float* right,
                               const float* params,
                               const FxContext& ctx) noexcept = 0;
};
```

- **Zero heap allocation** inside `process_block`.
- **Fixed 64-sample loops** with `[[likely]]` bypass early return when crossfade settled.
- **Dirty-key coefficient caching** for biquads/SVFs/tone stacks (see `acoustic_sim.rs` and `whitebox.rs`).
- **Large buffers** (e.g. `MicroDoublerBuf` `32 KiB`, `SpilloverBuf` `128 KiB`, `PolyDrop` ring) passed explicitly via `init(external_buf, buf_bytes)` pointing into `.sdram_bss`.

---

## 7. Golden Differential Test Vectors (Migration Gate)

Every C++20 port stage must pass automated host tests against Rust `v0.5.3` outputs before flashing:

| Subsystem | Test Vector & Tolerance |
| :--- | :--- |
| `NamA2LiteEngine` | WaveNet `A2-Lite (8-ch)` & `A2-Nano (3-ch)` + `SlimmableContainer` + `Sequential`: max abs error `<= 1e-5` vs reference `f32` |
| Dual NAM Series | Two isolated instances (`nam_b(nam_a(x))`): max abs error `<= 1e-5` vs sequential run |
| `UPOLS FFT IR` | `512`, `1024`, and `2048` tap Impulse Responses vs direct FIR: max abs error `<= 1e-5` |
| Sustain & Headroom | Decaying sine `-20 dBFS -> -75 dBFS` through bypass + active chain (`NR` off): zero cutoff, `0.0 dB ± 0.1 dB` bypass unity |
| `NR` Noise Gate | `3.5 dB` dB-domain hysteresis + `NaN`/transient recovery |
| `Acoustic Sim` | Body modes `0..3`, piezo/magnetic input toggle, unity level `50` |
| `Micro Doubler` | Stereo detune widening (`L=+cents`, `R=-cents`), mono-sum coherence, `Out Mode` Stereo/Mono toggle |
| `Spillover` | `5 ms` click-free ramp-in, smooth darkening decay, auto-stop `< -90 dBFS` |
| `DrumEngine` | All 16 grooves (`4/4, 3/4, 6/8, 5/4, 7/8`), finite output, bar downbeat accuracy for Looper sync |
| Wire Framing | Byte-exact roundtrip for `GlobalSettings (80 B)`, `PresetControlMap (84 B)`, `DrumState (8 B)`, `OGS1`, `OGP1:` |

---

## 8. Recommended Migration Order

1. Port `core/wire` structs + CRC32 + `OGP1:` / `OGS1` codecs with host unit tests.
2. Port `NamA2LiteEngine` + `UPOLS FFT IR` and verify `<= 1e-5` parity.
3. Port `Whitebox` + `Acoustic Sim` + `Micro Doubler` + `Poly Drop` + `Spillover` + `Drums` + `Looper`.
4. Port RT1062 HAL (`clocks_pmu`, `sai_codec`, `flexspi_nor`, `usb1`, `controls_uart`, `lpspi_lcd`).
5. Validate `P001` `DWT->CYCCNT` stays strictly below `70%` (`< 739,200 cyc @ 792 MHz`) with `0 / 0` overruns.
