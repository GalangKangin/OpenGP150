## Summary
Describe the changes in this pull request.

## Hardware Safety & License Checklist
- [ ] All modified/new source files include `// SPDX-License-Identifier: GPL-3.0-only`
- [ ] Reviewed against [docs/HARDWARE_SAFETY.md](docs/HARDWARE_SAFETY.md):
  - [ ] No SPI NOR status register writes (`0x01`, `0x31`, `0x11`)
  - [ ] `IOMUXC_GPR1[19]` remains `0`
  - [ ] `.ocram_dma <= 16384 B` and DTCM `.data + .bss <= 16384 B`
  - [ ] `reset_init` stays in `.itcm` (`0x0000_0000`) and `.ocram_bss` non-zero defaults are initialized in `firmware_main()`
- [ ] No proprietary binaries, personal `.nam`/`.wav` captures, or hardcoded local paths included
- [ ] `cargo test -p opengp150-core -p opengp150 --release` passes
- [ ] `opengp150 --verify-fw <bin>` reports `SAFE FOR PHYSICAL GP-150 HARDWARE`
