# Contributing to OpenGP150

Thank you for helping improve **OpenGP150**! Every contribution must preserve hardware safety and remain strictly clean-room and GPL-3.0 compatible.

## Licensing & Legal Requirements

1. **License:** All code in this repository is licensed under **`GPL-3.0-only`**. Every `.rs` source file and linker script must begin with:
   ```rust
   // SPDX-License-Identifier: GPL-3.0-only
   ```
2. **Clean-room policy:** Do **not** submit proprietary vendor firmware binaries, disassembled/decompiled vendor code, proprietary IR/NAM captures, or third-party licensed material incompatible with `GPL-3.0-only`.
3. **No personal paths or binaries:** Never commit `/target/`, `*.app`, `*.exe`, `*.apk`, `*.aab`, `*.jks`, `*.keystore`, user-home paths, personal `.nam`/`.wav` files, or `.DS_Store`.

## Hardware Safety Requirements (Bare-Metal Firmware)

Any PR touching `crates/opengp150-fw/`, `crates/opengp150-recover/`, or `src/firmware.rs` **must** obey all rules in [docs/HARDWARE_SAFETY.md](docs/HARDWARE_SAFETY.md):

- Never add SPI NOR status-register writes (`0x01`, `0x31`, `0x11`) to FlexSPI LUT sequences or runtime drivers.
- Keep `IOMUXC_GPR1[19] = 0`.
- Keep `.ocram_dma <= 16384 B` and DTCM `.data + .bss <= 16384 B`.
- Keep `reset_init` in `.itcm` (`0x0000_0000`), and explicitly initialize any non-zero defaults for buffers stored in `.ocram_bss` or `.sdram_bss` inside `firmware_main()`.
- Never hardcode paths to external proprietary files in `tests/`. Use synthetic clean-room fixtures or optional environment variables (such as `OPENGP150_T3K_DIR`).

## Local Verification Checklist

Before opening a pull request, run:

```bash
cd opengp150
cargo clippy -p opengp150-core -p opengp150 --all-targets
cargo test -p opengp150-core -p opengp150 --release
# Optional live hardware verification (with physical GP-150 connected over USB-C):
cargo test -p opengp150 --release --features hw-tests -- --test-threads=1
cargo build --release -p opengp150-fw -p opengp150-recover --target thumbv7em-none-eabihf
cargo build --release -p opengp150
./target/release/opengp150 --pack-fw target/thumbv7em-none-eabihf/release/opengp150-fw /tmp/opengp150-check.bin
./target/release/opengp150 --verify-fw /tmp/opengp150-check.bin
./target/release/opengp150 --flash-fw /tmp/opengp150-check.bin --virtual

cd android && ./gradlew test assembleDebug
```

## Multi-Platform CI, Releases & Optional Android Signing Secrets

Every push to `main`, pull request, and `v*` tag runs [`.github/workflows/build-release.yml`](.github/workflows/build-release.yml) across four parallel build jobs (`build-firmware`, `build-macos`, `build-windows`, `build-android`), plus `release-please` on `main` and `publish-release` (producing unified `SHA256SUMS.txt`). Use Conventional Commit prefixes (`feat:`, `fix:`, `chore:`) so merged PRs automatically feed `CHANGELOG.md` and the next Release PR.

For signed release Android APKs in CI, configure these optional GitHub repository secrets:

- `ANDROID_KEYSTORE_BASE64`: Base64-encoded JKS/PKCS12 keystore
- `ANDROID_KEYSTORE_PASSWORD`: Keystore password
- `ANDROID_KEY_ALIAS`: Signing key alias
- `ANDROID_KEY_PASSWORD`: Signing key password

When these secrets are absent (such as on forks or pull requests), `build-android` automatically runs `./gradlew test` and falls back to `assembleDebug`.
