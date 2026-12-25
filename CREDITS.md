# Credits & Open-Source Acknowledgments

OpenGP150 builds on the work of the open-source audio, embedded Rust, and Android communities. We gratefully acknowledge every upstream project and creator below.

## Neural Amp Modeling & DSP Engines

1. **NeuralAmpModelerCore** ([sdatkinson/NeuralAmpModelerCore](https://github.com/sdatkinson/NeuralAmpModelerCore))
   - **Author:** **Steven Atkinson** and contributors
   - **License:** MIT License
   - **Usage in OpenGP150:** Reference `.nam` model schema (`WaveNet`, `LSTM`, `Linear`, `SlimmableContainer`, and `Sequential`), metadata calibration semantics (`input_level_dbu`, `output_level_dbu`, `loudness`), and `SequentialModel` validation / constant-input prewarm / trailing `Linear` cab convolution parity.

2. **NAM A2 Engine** ([tone-3000/nam-a2-engine](https://github.com/tone-3000/nam-a2-engine))
   - **Author:** **Tone 3000** and contributors
   - **License:** MIT License
   - **Usage in OpenGP150:** Cortex-M7F register-tiled `T=6` / `T=12` A2-Lite ITCM kernel design, `.namb` binary container specification (`BMAN` v1 + IEEE CRC32), A2-Lite (`3 ch x 23 L`) / A2-Full (`8 ch x 23 L`) reference C architecture, and official golden verification vectors (`a2lite.namb`, `a2full.namb`).

3. **Neural Amp Modeler** ([sdatkinson/neural-amp-modeler](https://github.com/sdatkinson/neural-amp-modeler))
   - **Author:** **Steven Atkinson**
   - **License:** MIT License
   - **Usage in OpenGP150:** Upstream open-source neural amp capture ecosystem compatible with OpenGP150's Desktop, Android, and hardware `.nam` / `.opnm` pipeline.

## Rust Desktop Suite & CLI Dependencies

The bare-metal firmware crates (`opengp150-core`, `opengp150-fw`, `opengp150-recover`) are clean-room `#![no_std]` Rust with zero external crates. The host Desktop Suite & CLI binary use the following open-source crates:

| Crate | Purpose | License |
| :--- | :--- | :--- |
| [`eframe` / `egui`](https://github.com/emilk/egui) | Cross-platform GPU GUI framework | MIT / Apache-2.0 |
| [`wgpu`](https://github.com/gfx-rs/wgpu) | DirectX 12 / Metal / Vulkan graphics backend | MIT / Apache-2.0 |
| [`midir`](https://github.com/Boddlnagg/midir) | Cross-platform USB-MIDI transport | MIT |
| [`btleplug`](https://github.com/deviceplug/btleplug) | Bluetooth Low Energy GATT client | MIT / Apache-2.0 / BSD-3-Clause |
| [`rfd`](https://github.com/PolyMeilex/rfd) | Native file open/save dialogs | MIT |
| [`serde` / `serde_json`](https://github.com/serde-rs/serde) | JSON parsing for `.nam` models & GitHub Releases OTA | MIT / Apache-2.0 |
| [`tokio` / `futures`](https://github.com/tokio-rs/tokio) | Async runtime for BLE / OTA tasks | MIT / Apache-2.0 |
| [`ureq`](https://github.com/algesten/ureq) | HTTPS client for GitHub Release OTA checks & downloads | MIT / Apache-2.0 |
| [`uuid`](https://github.com/uuid-rs/uuid) | BLE GATT service/characteristic UUIDs | MIT / Apache-2.0 |
| [`winresource`](https://github.com/mxre/winresource) | Windows application icon & version manifest | MIT |

## Linux Qt6 Suite Wrapper Dependencies

| Library | Purpose | License |
| :--- | :--- | :--- |
| [Qt 6 Widgets](https://www.qt.io/) | Native Linux desktop GUI wrapper (`opengp150-qt`) | LGPL-3.0 / GPL-3.0 |

## Android Companion Suite Dependencies

| Library | Purpose | License |
| :--- | :--- | :--- |
| Kotlin & `kotlinx.coroutines` | Language & async BLE/USB coroutines | Apache-2.0 |
| AndroidX & Jetpack Compose / Material 3 | Companion UI (`core-ktx`, `lifecycle-*`, `activity-compose`, `compose-bom`) | Apache-2.0 |
| JUnit 4 | JVM unit test framework | EPL-1.0 |

## Built-In Acoustic Drum Kit (`drum_kit_cc0.ulaw`)

OpenGP150's built-in drum machine uses real acoustic drum recordings from open-licensed libraries:

1. **Virtuosity Drums** (`SNARE`, `RIMSHOT`, `HH_CLOSED`, `HH_OPEN`, `RIDE`, `CRASH`, `TOM_HI`, `TOM_LO`, `CLAVE`, `COWBELL`):
   - **Repository:** [sfzinstruments/virtuosity_drums](https://github.com/sfzinstruments/virtuosity_drums)
   - **License:** CC0 1.0 Universal (Public Domain Dedication)
   - **Producer / Publisher:** [Versilian Studios](https://vis.versilstudios.com)
   - **Venue & Performance:** Recorded at Virtuosity Musical Instruments (Boston, MA), performed by **Austin McMahon**
   - **Auxiliary Percussion (Claves & Cowbell):** Versilian Studios Community Orchestra / VSCO 2 & Karoryfer (`CC0 1.0`)
2. **Salamander Drumkit** (`KICK` — `kick2_OH_FF_1.flac`):
   - **Repository:** [studiorack/salamander-drumkit](https://github.com/studiorack/salamander-drumkit)
   - **License:** Creative Commons Attribution 3.0 Unported (`CC-BY 3.0`)
   - **Author:** **Alexander Holm** (`Rytmenpinne`)

### Embedded Samples (`48 kHz`, mono, ITU-T G.711 µ-law)

| Sample Slot | Source File(s) | License |
| :--- | :--- | :--- |
| `SAMPLE_KICK` | `studiorack/salamander-drumkit`: `Samples/kick2_OH_FF_1.flac` (shaped for tight punch & beater attack) | CC-BY 3.0 |
| `SAMPLE_SNARE` | `sfzinstruments/virtuosity_drums`: `Samples/snaremic/snare/snaremic_snare_center_vl14.flac` + `oh/snare/oh_snare_center_vl14.flac` | CC0 1.0 |
| `SAMPLE_RIMSHOT` | `sfzinstruments/virtuosity_drums`: `Samples/snaremic/snare/snaremic_snare_rimshot_vl9.flac` + `oh/snare/oh_snare_rimshot_vl9.flac` | CC0 1.0 |
| `SAMPLE_HH_CLOSED` | `sfzinstruments/virtuosity_drums`: `Samples/oh/hh/oh_hh_closed_vl4_rr1.flac` | CC0 1.0 |
| `SAMPLE_HH_OPEN` | `sfzinstruments/virtuosity_drums`: `Samples/oh/hh/oh_hh_open_vl3_rr1.flac` | CC0 1.0 |
| `SAMPLE_RIDE` | `sfzinstruments/virtuosity_drums`: `Samples/oh/ride/oh_ride_ride_vl3_rr1.flac` | CC0 1.0 |
| `SAMPLE_CRASH` | `sfzinstruments/virtuosity_drums`: `Samples/oh/crash/oh_crash_crash_vl3_rr1.flac` | CC0 1.0 |
| `SAMPLE_TOM_HI` | `sfzinstruments/virtuosity_drums`: `Samples/oh/htom/oh_htom_center_vl14.flac` | CC0 1.0 |
| `SAMPLE_TOM_LO` | `sfzinstruments/virtuosity_drums`: `Samples/oh/ltom/oh_ltom_center_vl14.flac` | CC0 1.0 |
| `SAMPLE_CLAVE` | `sfzinstruments/virtuosity_drums`: `Samples/perc/close/claves/Claves1_Hit_v3_rr1_Close.wav` | CC0 1.0 |
| `SAMPLE_COWBELL` | `sfzinstruments/virtuosity_drums`: `Samples/perc/close/cowbell/Cowbell1_Normal_v2_rr1_Close.wav` | CC0 1.0 |

Generated reproducibly via [`scripts/build_drum_pack.py`](scripts/build_drum_pack.py).
