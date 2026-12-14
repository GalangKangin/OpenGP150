# Audio Sample Credits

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
