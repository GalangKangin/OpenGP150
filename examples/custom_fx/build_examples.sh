#!/usr/bin/env bash
set -euo pipefail

DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "${DIR}/../.." && pwd)"
SDK="${ROOT}/sdk"
CLI="${OPENGP150:-${ROOT}/target/release/opengp150}"

LLD="$(command -v ld.lld 2>/dev/null || find "$(rustc --print sysroot 2>/dev/null)" -name rust-lld 2>/dev/null | head -n 1)"
if [[ -z "${LLD}" ]]; then
  echo "ERROR: ld.lld / rust-lld not found. Install lld or run via arm-none-eabi-gcc."
  exit 1
fi

COMMON=(
  --target=thumbv7em-none-eabihf -mcpu=cortex-m7 -mfpu=fpv5-d16 -mfloat-abi=hard
  -O2 -fPIC -ffreestanding -fno-builtin -fno-stack-protector
  -fno-asynchronous-unwind-tables "-I${SDK}"
)

echo "Building Warm Fuzz (C++, DST)..."
clang++ "${COMMON[@]}" -std=c++17 -fno-exceptions -fno-rtti \
  -c "${DIR}/warm_fuzz_dst.cpp" -o "${DIR}/warm_fuzz_dst.o"
"${LLD}" -flavor gnu -T "${SDK}/opengp150_fx.ld" --no-gc-sections \
  -o "${DIR}/warm_fuzz_dst.elf" "${DIR}/warm_fuzz_dst.o"
"${CLI}" --pack-fx "${DIR}/warm_fuzz_dst.elf" "${DIR}/warm_fuzz_dst.ogfx" \
  --name "Warm Fuzz" --author "OpenGP150" --category dst --state-bytes 64 --stereo \
  --param Drive:0:100:65 --param Fuzz:0:100:55 --param Tone:0:100:55 \
  --param Bias:0:100:50 --param Level:0:100:50

echo "Building Stereo Tremolo (C, MOD)..."
clang "${COMMON[@]}" -std=c11 \
  -c "${DIR}/stereo_tremolo_mod.c" -o "${DIR}/stereo_tremolo_mod.o"
"${LLD}" -flavor gnu -T "${SDK}/opengp150_fx.ld" --no-gc-sections \
  -o "${DIR}/stereo_tremolo_mod.elf" "${DIR}/stereo_tremolo_mod.o"
"${CLI}" --pack-fx "${DIR}/stereo_tremolo_mod.elf" "${DIR}/stereo_tremolo_mod.ogfx" \
  --name "Stereo Tremolo" --author "OpenGP150" --category mod --state-bytes 16 --stereo \
  --param Rate:0:100:42 --param Depth:0:100:65 --param Stereo:0:100:75 \
  --param Shape:0:100:35 --param Level:0:100:50

echo "Done:"
"${CLI}" --inspect-fx "${DIR}/warm_fuzz_dst.ogfx"
"${CLI}" --inspect-fx "${DIR}/stereo_tremolo_mod.ogfx"
