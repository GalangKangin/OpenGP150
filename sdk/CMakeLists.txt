cmake_minimum_required(VERSION 3.16)
project(opengp150_fx_example LANGUAGES C CXX)

# Example CMake helper for building an OpenGP150 `.ogfx` plugin with clang/clang++ and ld.lld/rust-lld.
# Configure with:
#   cmake -B build -DFX_SRC=path/to/plugin.cpp -DFX_NAME="My FX" -DFX_CAT=dst

set(FX_SRC "" CACHE FILEPATH "Plugin .c or .cpp source file")
set(FX_OUT "${CMAKE_BINARY_DIR}/plugin.ogfx" CACHE FILEPATH "Output .ogfx path")
set(FX_NAME "Custom FX" CACHE STRING "Display name (max 24 chars)")
set(FX_AUTHOR "User" CACHE STRING "Author (max 16 chars)")
set(FX_CAT "other" CACHE STRING "Category: pre|wah|dst|amp|nr|cab|eq|mod|dly|rvb|vol|other")
set(FX_STATE_BYTES "256" CACHE STRING "Mutable state size in bytes (max 32768)")
set(OPENGP150_CLI "${CMAKE_CURRENT_SOURCE_DIR}/../target/release/opengp150" CACHE FILEPATH "Path to opengp150 CLI")

if(FX_SRC STREQUAL "")
    message(FATAL_ERROR "Set -DFX_SRC=/path/to/my_effect.c|.cpp")
endif()

find_program(CLANG_BIN clang REQUIRED)
find_program(CLANGXX_BIN clang++ REQUIRED)
find_program(LLD_BIN NAMES ld.lld rust-lld REQUIRED)

set(FX_OBJ "${CMAKE_BINARY_DIR}/plugin.o")
set(FX_ELF "${CMAKE_BINARY_DIR}/plugin.elf")

get_filename_component(FX_EXT "${FX_SRC}" EXT)
set(COMMON_FLAGS --target=thumbv7em-none-eabihf -mcpu=cortex-m7 -mfpu=fpv5-d16 -mfloat-abi=hard
                 -O2 -fPIC -ffreestanding -fno-builtin -fno-stack-protector
                 -fno-asynchronous-unwind-tables -I${CMAKE_CURRENT_SOURCE_DIR})

if(FX_EXT STREQUAL ".cpp")
    set(COMPILE_CMD ${CLANGXX_BIN} ${COMMON_FLAGS} -std=c++17 -fno-exceptions -fno-rtti -c "${FX_SRC}" -o "${FX_OBJ}")
else()
    set(COMPILE_CMD ${CLANG_BIN} ${COMMON_FLAGS} -std=c11 -c "${FX_SRC}" -o "${FX_OBJ}")
endif()

add_custom_command(
    OUTPUT "${FX_OUT}"
    COMMAND ${COMPILE_CMD}
    COMMAND "${LLD_BIN}" -flavor gnu -T "${CMAKE_CURRENT_SOURCE_DIR}/opengp150_fx.ld" --no-gc-sections -o "${FX_ELF}" "${FX_OBJ}"
    COMMAND "${OPENGP150_CLI}" --pack-fx "${FX_ELF}" "${FX_OUT}"
            --name "${FX_NAME}" --author "${FX_AUTHOR}" --category "${FX_CAT}"
            --state-bytes "${FX_STATE_BYTES}" --stereo
    DEPENDS "${FX_SRC}" "${CMAKE_CURRENT_SOURCE_DIR}/opengp150_fx.h" "${CMAKE_CURRENT_SOURCE_DIR}/opengp150_fx.ld"
    VERBATIM
)

add_custom_target(ogfx ALL DEPENDS "${FX_OUT}")
