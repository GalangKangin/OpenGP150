# OpenGP150 Custom C/C++ Effect Plugin SDK (`.ogfx`)

OpenGP150 `v0.5.3-hotfix.4+` includes a real-time C/C++ plugin hook that lets you write, compile, classify, upload, and run your own custom guitar effects directly on the GP-150's NXP i.MX RT1062 Cortex-M7F hardware — without recompiling the main firmware.

---

## Architecture & Hardware Safety Limits

| Property | Limit / Location | Notes |
| :--- | :--- | :--- |
| Persistent Plugin Slots | `8` slots (`0..7`, shown as `#1..#8`) | Stored in QSPI NOR flash `0x00FA_C000..0x00FE_C000` (`8 × 32 KiB`) |
| Max `.ogfx` Package Size | `32,768 B` (`32 KiB`) | `256 B` CRC-32 header + up to `32,512 B` Thumb-2 PIC code/rodata |
| Per-Slot State Buffer | Up to `32,768 B` (`32 KiB`) | Zero-initialized in SEMC SDRAM; passed as `void* state` |
| Parameters | Up to `8` (`0..7`) | Name (up to 10 ASCII chars), `min`, `max`, `default` (`f32`) |
| Audio Format | `48 kHz`, `64`-sample blocks | Mono or Stereo (`OGFX_FLAG_STEREO`), hard-float (`fpv5-d16`) |
| Cache Coherency | D-Cache clean + I-Cache invalidate | Executed automatically on load before jumping to SDRAM code |
| Real-Time Watchdog | `550,000` cycles × `3` consecutive strikes | Auto-bypasses a runaway slot and flags `OGFX_STATUS_FLAG_FAULTED` |
| Output Guard | `NaN` / `±Inf` zeroed, clamped to `±16.0` | Protects DAC and downstream amps/reverbs |

### Plugin Code Rules (Position-Independent Bare-Metal)

Because `.ogfx` plugins are loaded into arbitrary SDRAM slot addresses at runtime:
- **No mutable global or static variables** (`.data` and `.bss` must be empty). Put all filter delays, LFO phases, and state inside your `state` struct (`void* state` passed to every callback).
- **No GOT / absolute data pointers** (`R_ARM_ABS32`, `R_ARM_GOT_BREL`, etc. are rejected by `--pack-fx`).
- **Use `OgfxHostApi`** (`host->sinf_fn`, `cosf_fn`, `tanhf_fn`, `expf_fn`, `logf_fn`, `powf_fn`, `sqrtf_fn`, `fabsf_fn`) instead of linking `libm` / `libc`.
- **No heap allocation** (`malloc`/`new`) and **no C++ exceptions or RTTI** (`-fno-exceptions -fno-rtti`).

---

## Effect Classification Categories

You can classify any `.ogfx` plugin at pack time, at upload time, **or live on the GP-150** without reflashing. Classification controls the signal-chain badge, LED color, UI grouping, and MIDI CC behavior:

| Category Flag | Wire Code | Short Badge | Typical Use |
| :--- | :---: | :---: | :--- |
| `pre` | `0` | `PRE` | Compressors, boosters, octavers, acoustic sims |
| `wah` | `1` | `WAH` | Wahs, envelope filters, resonant sweeps |
| `dst` | `2` | `DST` | Overdrive, distortion, fuzz, wave-shapers |
| `amp` | `4` | `AMP` | Preamps, tone-stack / tube saturation stages |
| `nr` | `5` | `NR` | Noise gates, expanders |
| `cab` | `6` | `CAB` | Speaker filters, mic voicings |
| `eq` | `7` | `EQ` | Parametric/graphic/tilt equalizers |
| `mod` | `8` | `MOD` | Chorus, tremolo, phaser, flanger, vibrato, rotary |
| `dly` | `9` | `DLY` | Echo, slapback, modulated delay |
| `rvb` | `10` | `RVB` | Reverb, ambience, resonant tanks |
| `vol` | `11` | `VOL` | Volume, panning, stereo width tools |
| `other` | `13` | `OTHR` | Bit-crushers, synths, utilities, experimental |

---

## 1. Write a C or C++ Effect (`sdk/opengp150_fx.h`)

Every plugin exports three `extern "C"` functions using `OGFX_ENTRY` (`ogfx_init` and `ogfx_reset` are optional; `ogfx_process` is required):

```c
#include "opengp150_fx.h"

typedef struct {
    float phase;
} MyTremState;

OGFX_ENTRY void ogfx_init(void* state, uint32_t state_bytes, const OgfxHostApi* host) {
    (void)host;
    if (state_bytes < sizeof(MyTremState)) return;
    ((MyTremState*)state)->phase = 0.0f;
}

OGFX_ENTRY void ogfx_reset(void* state, uint32_t state_bytes) {
    ogfx_init(state, state_bytes, 0);
}

OGFX_ENTRY void ogfx_process(
    void* state,
    float* left,
    float* right,
    uint32_t n,
    const float* params,
    const OgfxContext* ctx,
    const OgfxHostApi* host
) {
    if (!state || !left || !right || !params || !ctx || !host) return;
    MyTremState* s = (MyTremState*)state;
    const float rate_hz = params[0]; // 0.5..12 Hz
    const float depth   = params[1] * 0.01f;
    const float sr      = (ctx->sample_rate > 1000.0f) ? ctx->sample_rate : 48000.0f;
    const float inc     = 6.2831853f * rate_hz / sr;

    for (uint32_t i = 0; i < n; ++i) {
        float lfo = 0.5f + 0.5f * host->sinf_fn(s->phase);
        float gain = 1.0f - depth * lfo;
        left[i] *= gain;
        right[i] *= gain;
        s->phase += inc;
        if (s->phase >= 6.2831853f) s->phase -= 6.2831853f;
    }
}
```

### Included Reference Examples

- **`examples/custom_fx/warm_fuzz_dst.cpp`** (C++, classified as **`DST`**) — Asymmetric soft-clipping fuzz with tone tilt and dry/wet mix.
- **`examples/custom_fx/stereo_tremolo_mod.c`** (C, classified as **`MOD`**) — Stereo sine/triangle tremolo with phase spread between Left and Right channels.

---

## 2. Compile to Position-Independent ARM Thumb-2 ELF

Use either **Clang + `lld` / `rust-lld`** or **`arm-none-eabi-gcc` / `g++`** with `sdk/opengp150_fx.ld`:

### Quick Start: Build Both Examples
```bash
cd opengp150
./examples/custom_fx/build_examples.sh
```

### Manual Build (`clang` / `clang++` + `rust-lld`)
```bash
clang++ --target=thumbv7em-none-eabihf -mcpu=cortex-m7 -mfpu=fpv5-d16 -mfloat-abi=hard \
  -O2 -fPIC -ffreestanding -fno-exceptions -fno-rtti -fno-common -fno-jump-tables \
  -I sdk -c examples/custom_fx/warm_fuzz_dst.cpp -o /tmp/warm_fuzz_dst.o

rust-lld -flavor gnu -T sdk/opengp150_fx.ld --no-dynamic-linker -static \
  -o /tmp/warm_fuzz_dst.elf /tmp/warm_fuzz_dst.o
```

You can also use the provided **`sdk/Makefile`** or **`sdk/CMakeLists.txt`** for larger multi-file plugins.

---

## 3. Pack & Inspect `.ogfx` Package

```bash
# Pack ELF -> CRC-protected .ogfx with category and parameters
./target/release/opengp150 --pack-fx /tmp/warm_fuzz_dst.elf /tmp/warm_fuzz_dst.ogfx \
  --name "Warm Fuzz" \
  --author "You" \
  --category dst \
  --state-bytes 64 \
  --param "Drive:0:100:60" \
  --param "Tone:0:100:55" \
  --param "Level:0:100:50"

# Verify header magic, ABI version, CRCs, offsets, and parameters
./target/release/opengp150 --inspect-fx /tmp/warm_fuzz_dst.ogfx
```

---

## 4. Upload, Classify, Assign & Manage Plugins

### CLI (`opengp150`)
```bash
# Upload (optionally override category and immediately assign to rig chain slot 1..12)
opengp150 --upload-fx /tmp/warm_fuzz_dst.ogfx --slot 0 --category dst --assign 3

# Add --ble anywhere to run wirelessly over BLE-MIDI:
opengp150 --ble --list-fx

# List all 8 slots, categories, sizes, and watchdog fault state
opengp150 --list-fx

# Re-classify an installed plugin live without re-uploading
opengp150 --classify-fx 0 mod
opengp150 --classify-fx 0 other

# Assign slot 0 to chain slot 3 (1-indexed: 1..12)
opengp150 --assign-fx 0 3

# Delete slot 0
opengp150 --delete-fx 0
```

### Desktop Suite (macOS / Windows)
1. Open the **Library** tab and scroll to **Custom C/C++ FX (`.ogfx`)**.
2. Pick a target **Slot (`1..8`)**, choose a **Category** (`PRE`..`OTHR`), and click **Upload `.ogfx...`**.
3. Use each slot row's **Category** dropdown to re-classify live, **Assign** (`Chain 1..12`) to place it in your rig, or **Delete** to clear the slot.

### Linux Qt6 Suite (`opengp150-qt`)
1. Open the **Presets, Looper & MIDI** tab -> **Custom C/C++ FX Plugins (`.ogfx`)**.
2. Browse for your `.ogfx` file, pick **Slot (`0..7`)**, **Category**, and **Chain (`1..12`)**.
3. Click **Upload `.ogfx`**, **List FX**, **Re-Classify**, **Assign**, or **Delete**.

### Android Companion (`USB-C OTG` or `BLE-MIDI`)
1. Open the **Vault** tab and scroll to **CUSTOM C/C++ FX (`.OGFX · 8 SLOTS`)**.
2. Tap **Load `.ogfx`** on any slot (`FX #1..#8`) to upload from phone storage.
3. Tap **Class** to re-classify (`PRE..OTHR`), **Assign** to insert into chain slot `1..12`, or **Del** to clear.

---

## Troubleshooting

- **Packer rejects `.data` / `.bss`:** Move mutable state into your `state` struct and make lookup tables `static const`.
- **Packer rejects relocation (`R_ARM_ABS32` / `R_ARM_GOT_BREL`):** Compile with `-fPIC -fno-common -fno-jump-tables` and avoid global pointer tables or switch statements that emit jump tables.
- **`[WATCHDOG FAULTED]` in `--list-fx`:** The plugin exceeded `550,000` cycles (`~52%` of the `1.333 ms` audio block) for 3 consecutive blocks and was safely auto-bypassed. Reduce inner-loop math or use `host->tanhf_fn` / `sinf_fn`. Re-upload or switch presets after optimizing to clear the fault flag.
- **No sound when assigned:** Confirm the plugin is assigned to an active (non-bypassed) chain slot and that its `ogfx_process` writes to `left[i]` (and `right[i]` when `--stereo` is set).
