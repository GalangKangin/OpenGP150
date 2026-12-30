# OpenGP150 Quick Start & Tone Reference

Welcome to **OpenGP150** — an open-source, community-built DSP firmware and control suite (GPL-3.0).  
*Independent open-source project; not affiliated with any third-party hardware brand.*

---

## 5-Minute Quick Start

### 1. Hardware Controls & Navigation
- **PARA Knob (Turn / Press):** Turn to select blocks or adjust highlighted values. Press to enter full paged parameters or confirm.
- **BACK Button:** Step up one screen level cleanly (always acts as a safe escape hatch).
- **EDIT Button:** Switch between play view and the 2x6 signal chain editor.
- **FS A / FS B:** Execute active mode actions (Preset, Stomp, Scene, Hybrid, or Setlist).
- **FS A+B Hold:** Opens **Looper** directly from any mode by default, or cycles through enabled modes (`System -> Control -> FS A+B Hold`).
- **Enabled Modes & Hybrid Layout:** Customize which modes cycle on `Hold FS B` / `FS A+B`, and pick your preferred Hybrid layout:
  - **Classic:** `Tap A = Preset +` | `Tap B = Scene +` | `Hold A = Tap Tempo` | `Hold B = Cycle Modes`
  - **Preset-First:** `Tap A = Preset +` | `Hold A = Preset -` | `Tap B = Stomp/Scene` | `Hold B = Tap Tempo`
  - **Scene + Preset:** `Tap A = Scene -` | `Tap B = Scene +` | `Hold A = Preset -` | `Hold B = Preset +`

### 2. LCD View Modes (`Simplified | Original | Custom`)
- **Simplified:** High-contrast live view. In Stomp Mode, pressing `EDIT`/`PARA` opens the unified **Simplified Stomp Edit** screen with the 2x6 chain and 3 inline rotary quick knobs.
- **Original:** Classic 12-block signal chain with bottom knob strip.
- **Custom:** Design your own 320x240 screen in **Custom LCD GUI Maker** and remap `EDIT`, `PARA Press`, `BACK`, and `GLOBAL` buttons (`OGL3`).

### 3. 3-Step Expression Pedal (`EXP1`) Calibration
1. Open **System -> Global & EXP** (or **EXP / FS Assign**).
2. Rock `EXP1` fully **heel-down** and press capture.
3. Rock fully **toe-down**, press capture, and confirm toe-switch sensitivity (`EXP 1-A <-> EXP 1-B`) and optional auto-engage for Wah or **EXP Pitch**.

### 4. Loading Neural Models (`NAM A2-Lite`) & Cabinet IRs
1. Open **NAM / IR Vault** (or click **Import** directly inside any `NAM` or `CAB` block).
2. Select slot `1..20` and load a WaveNet A2-Lite `.nam` file or `.wav` cabinet IR.
3. Select **44.1 kHz** or **48.0 kHz** IR precision and global **512 / 1024 / 2048** tap resolution.

### 5. Safe Firmware Updates (macOS / Windows / Linux / Android)
- Connect via USB cable (or BLE on mobile) and open **System -> Firmware (.bin)**.
- OpenGP150 validates headers, CRC-32 checksums, and hardware safety checks before writing flash.
- Every 4 KB sector is verified atomically. Wait until the pedal auto-reboots. Your `P001` bank, IRs, and NAM slots remain preserved.

---

## Amp & FX Character Reference

### Built-In Whitebox Amps (16 Models)

| Category | ID | Model | Circuit Topology | Character & Best For |
| --- | --- | --- | --- | --- |
| Clean | `DBLCAL` | Twin Cali Clean | Dual-6L6 high-headroom clean, passive mid-scoop | Glassy top end, scooped mids, punchy lows. Studio cleans, funk, pedal platform. |
| Clean | `CLNPOP` | Clean Pop | Solid-headroom studio preamp, neutral tilt EQ | Clear transients, wide stereo imaging. Direct DI, pop rhythm, heavy FX stacks. |
| Clean | `BOUTQ` | Boutique Clean | Cathode-follower clean, airy tone recovery | Chimey highs, articulate lows, dynamic bloom. Neo-soul, indie chords, fingerstyle. |
| Clean | `DOM30` | Brit Dom 30 | EL84 cathode-biased push-pull (`Norm` / `TopBst`) | Bell-like chime, sweet edge-of-breakup. Jangly rhythm, indie rock, expressive lead. |
| Clean | `TWD59` | Tweed 59 | 4x10 cathode-follower passive TMB, tube/diode rect | Warm midrange, loose bloom, tactile sag. Roots, blues, vintage country grit. |
| Crunch | `STK800` | Brit Stack 800 | 3-stage cascaded preamp, EL34 push-pull | Focused upper-mid bite, percussive bark. Classic rock riffs, boosted leads. |
| Crunch | `ROAR120` | Citrus Roar 120 | Thick cathode-coupled preamp, warm plate sag | Woolly low-mids, syrupy harmonic growl. Alt-rock, fuzzy chords, warm sustain. |
| Crunch | `PLX68` | Brit Plex 68 | Non-master 4-input jumper/bright/norm to EL34 | Open roar, woody bloom, cleans up on guitar volume. Blues-rock, arena chords. |
| Crunch | `BTQODS` | Boutique ODS | Mid-focused TMB with switchable smooth OD stages | Vocal mid sustain, soft-knee compression. Fusion lead, blues legato, soloing. |
| High Gain | `SLT515` | High Gain 515 | 5-stage cascade, cold-clipper & tight NFB | Aggressive mid cut, fast palm-mute tracking. Modern metal, tight drop-tuned rhythm. |
| High Gain | `RECTO` | Modern Recto | Dual-rectifier high-gain preamp, deep bass scoop | Massive low-end, sizzling upper harmonics. Heavy rock, wide doubled guitars. |
| High Gain | `TRDCH3` | Dual Tread Ch3 | Modern lead voicing, high-headroom 6L6 power stage | Thick saturated lows with crisp pick attack. Heavy lead, drop-C, progressive riffs. |
| High Gain | `USHI65` | US High 65 | Tight low-cut 5-stage triode, 39k cold clipper | Laser-tight bass, surgical articulation. Technical metal, fast alternate picking. |
| Bass | `BASS15` | Studio Bass 15 | Baxandall/James EQ, Mid Shift, `Ultra-Lo`/`Ultra-Hi` | Round tube warmth, even low-B definition. Studio tracking, R&B, classic rock bass. |
| Bass | `BS300` | Tube Bass 300 | 300W 6550/KT88 tube head, Baxandall + Mid Shift | Authoritative punch, musical drive. Live rock bass, picked punk/metal tone. |
| Acoustic | `ACPRE` | Acoustic Studio Pre | Body resonance EQ, anti-feedback notch, optical comp | Natural airy shimmer, controlled piezo transients. Acoustic-electric direct to PA. |

### Pitch FX (`PRE` Category, Models 6–8)
- **Pitch Shift (`PITCH`):** Dual-window Hann/WSOLA shifter running in SDRAM (`-24..+24 st`, `Fine Detune`, `Mono/Poly` tracking, `Mix`, `Tone`, `Level`). Great for drop tuning, octave bass/organ layers, and stereo detune.
- **Smart Harm (`SMHARM`):** 4x-decimated YIN pitch tracker + diatonic scale quantizer (`Key: C..B`, `Scale: Major / Minor / Dorian / Mixo / HMin / Penta`, `Interval: -Oct..+Oct`). Ideal for twin-guitar harmonized leads.
- **EXP Pitch (`EXPPCH`):** Smooth exponentially interpolated ratio sweep controllable by `EXP1`, with 1-click range presets (`0->+12`, `0->+24`, `0->-12`, `0->-24`, `0->+7`).

### Drives, Modulation & Time FX
- **Drives:** Mid-hump soft-clip overdrive (tightening amps/blues boost), asymmetric OD/clean treble boost (dynamic grit/solo lift), and warm transistor fuzz.
- **Modulation:** Stereo Chorus, Optical/Bias Tremolo, and vintage Phaser for shimmer, width, and swirl.
- **Delay & Reverb:** Clock-synced Digital/Analog Delays and multi-tap Tight Room / Plate / Hall Reverbs for natural cab space through ambient washes.
