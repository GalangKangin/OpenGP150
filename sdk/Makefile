# SPDX-License-Identifier: GPL-3.0-only
# Build a single OpenGP150 C/C++ `.ogfx` plugin using clang/clang++ + ld.lld (or arm-none-eabi-gcc/g++).
#
# Example:
#   make SRC=my_fuzz.cpp OUT=my_fuzz.ogfx NAME="My Fuzz" CAT=dst \
#        PARAMS='--param Drive:0:100:65 --param Tone:0:100:55 --param Level:0:100:50'

SRC        ?=
OUT        ?= plugin.ogfx
NAME       ?= Custom FX
AUTHOR     ?= User
CAT        ?= other
STATE      ?= 256
STEREO     ?= --stereo
PARAMS     ?=
OPENGP150  ?= ../target/release/opengp150
SDK_DIR    := $(dir $(abspath $(lastword $(MAKEFILE_LIST))))
LD_SCRIPT  := $(SDK_DIR)opengp150_fx.ld

CLANG      ?= clang
CLANGXX    ?= clang++
LLD        ?= $(shell command -v ld.lld 2>/dev/null || find "$$(rustc --print sysroot 2>/dev/null)" -name rust-lld 2>/dev/null | head -n 1)

EXT        := $(suffix $(SRC))
ELF        := $(OUT:.ogfx=.elf)
OBJ        := $(OUT:.ogfx=.o)

COMMON_FLAGS := --target=thumbv7em-none-eabihf -mcpu=cortex-m7 -mfpu=fpv5-d16 -mfloat-abi=hard \
                -O2 -fPIC -ffreestanding -fno-builtin -fno-stack-protector \
                -fno-asynchronous-unwind-tables -I$(SDK_DIR)

all: $(OUT)

$(OBJ): $(SRC)
	@test -n "$(SRC)" || (echo "Usage: make SRC=file.c|file.cpp OUT=plugin.ogfx NAME='My FX' CAT=dst"; exit 1)
ifeq ($(EXT),.cpp)
	$(CLANGXX) $(COMMON_FLAGS) -std=c++17 -fno-exceptions -fno-rtti -c $< -o $@
else
	$(CLANG) $(COMMON_FLAGS) -std=c11 -c $< -o $@
endif

$(ELF): $(OBJ)
	@test -n "$(LLD)" || (echo "ld.lld / rust-lld not found; install lld or arm-none-eabi-gcc"; exit 1)
	"$(LLD)" -flavor gnu -T $(LD_SCRIPT) --emit-relocs --no-gc-sections -o $@ $<

$(OUT): $(ELF)
	$(OPENGP150) --pack-fx $(ELF) $(OUT) \
		--name "$(NAME)" --author "$(AUTHOR)" --category "$(CAT)" \
		--state-bytes $(STATE) $(STEREO) $(PARAMS)

clean:
	rm -f $(OBJ) $(ELF) $(OUT)

.PHONY: all clean
