# OpenGP150 Examples

## `Citrus_Roar120_Whitebox.amp`

Clean-room whitebox circuit netlist tuned for the GP-150 whitebox modeling engine (`crates/opengp150-core/src/whitebox.rs`), representing a classic British `Citrus Roar 120` 4-stage `12AX7` + `EL34` crunch circuit.

Inspect or test it with the host CLI:

```bash
cargo run --release -- --inspect-whitebox examples/Citrus_Roar120_Whitebox.amp
```

### `.amp` Format Sections

- `[amp]`: `name`, `enabled`, `topology` (`triode_12ax7`, `jfet_class_a`, `silicon_asym`, `germanium_fuzz`, `cmos_od`)
- `[preamp]`: `pre_hpf` (Hz), `bright` (dB), `drive` (dB), `bias_asym`, `hardness`, `miller_lpf` (Hz)
- `[power]`: `psu_sag`, `tx_sat`
- `[tonestack]`: `bass`, `mid`, `treble`, `presence` (%)
- `[output]`: `mix` (%), `level` (dB)

## `diag_bl.rs`

Utility example to inspect an `HTFW` `.bin` firmware package from the command line:

```bash
cargo run --example diag_bl -- ../OpenGP150-FW-0.3.0-alpha-hotfix.1.bin
```
