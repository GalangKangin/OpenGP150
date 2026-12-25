/* SPDX-License-Identifier: GPL-3.0-only */
/* OpenGP150 Custom Effect Plugin SDK — Single-header C/C++ ABI v1 (`.ogfx`)
 *
 * Rules for bare-metal Cortex-M7F `.ogfx` plugins:
 *   1. Store ALL mutable state inside the `void* state` buffer (up to 32,768 B).
 *      Do NOT declare mutable global or `static` variables (enforced by linker script).
 *   2. Use `host->sinf_fn`, `host->tanhf_fn`, etc. instead of linking libm.
 *   3. No heap allocation (`malloc`/`new`), no exceptions, no RTTI, no syscalls.
 *   4. Keep execution fast (< 550,000 cycles per 64-sample block @ 792 MHz; 3 slow blocks auto-bypass).
 */

#ifndef OPENGP150_FX_H
#define OPENGP150_FX_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define OGFX_ABI_VERSION     1u
#define OGFX_MAX_CODE_BYTES  32512u
#define OGFX_MAX_STATE_BYTES 32768u
#define OGFX_MAX_PARAMS      8u

/* Entry-point attribute placing `ogfx_process` / `ogfx_init` / `ogfx_reset` cleanly in `.text.ogfx_entry`. */
#define OGFX_EXPORT __attribute__((visibility("default"), used))
#define OGFX_ENTRY  __attribute__((section(".text.ogfx_entry"), visibility("default"), used))

/* User-selectable effect classifications (must match OpenGP150 firmware). */
typedef enum OgfxCategory {
    OGFX_CAT_PRE   = 0,  /* Pre / Dynamics / Pitch / Acoustic */
    OGFX_CAT_WAH   = 1,  /* Wah / Filter */
    OGFX_CAT_DST   = 2,  /* Overdrive / Distortion / Fuzz */
    OGFX_CAT_AMP   = 4,  /* Amp / Preamp */
    OGFX_CAT_NR    = 5,  /* Noise Gate / Expander */
    OGFX_CAT_CAB   = 6,  /* Cabinet / Filter */
    OGFX_CAT_EQ    = 7,  /* EQ / Tone Shaper */
    OGFX_CAT_MOD   = 8,  /* Modulation (Chorus / Tremolo / Phaser / etc.) */
    OGFX_CAT_DLY   = 9,  /* Delay / Echo */
    OGFX_CAT_RVB   = 10, /* Reverb / Ambience */
    OGFX_CAT_VOL   = 11, /* Volume / Utility */
    OGFX_CAT_OTHER = 13  /* Other / Experimental */
} OgfxCategory;

/* Host math table provided by OpenGP150 firmware (no libm linkage needed). */
typedef struct OgfxHostApi {
    uint32_t api_version;
    float    sample_rate;
    uint32_t block_size;
    float (*sinf_fn)(float);
    float (*cosf_fn)(float);
    float (*tanhf_fn)(float);
    float (*expf_fn)(float);
    float (*logf_fn)(float);
    float (*powf_fn)(float, float);
    float (*sqrtf_fn)(float);
    float (*fabsf_fn)(float);
} OgfxHostApi;

/* Per-block context passed to `ogfx_process`. */
typedef struct OgfxContext {
    float    sample_rate;
    uint32_t block_size;
    uint8_t  route;      /* 0 = Stereo, 1 = Left Only, 2 = Right Only */
    uint8_t  _pad[3];
    float    tempo_bpm;
} OgfxContext;

/* Inline DSP helpers (zero libc dependency). */
static inline float ogfx_clamp(float x, float lo, float hi) {
    return (x < lo) ? lo : ((x > hi) ? hi : x);
}

static inline float ogfx_lerp(float a, float b, float t) {
    return a + (b - a) * t;
}

static inline float ogfx_db_to_lin(float db, const OgfxHostApi* host) {
    return host->expf_fn(db * 0.115129255f); /* ln(10)/20 */
}

/* Required & optional plugin callbacks.
 *   - `ogfx_process` is REQUIRED.
 *   - `ogfx_init` and `ogfx_reset` are OPTIONAL.
 */
void ogfx_init(void* state, uint32_t state_bytes, const OgfxHostApi* host);
void ogfx_reset(void* state, uint32_t state_bytes);
void ogfx_process(
    void* state,
    float* left,
    float* right,
    uint32_t n,
    const float* params,
    const OgfxContext* ctx,
    const OgfxHostApi* host
);

#ifdef __cplusplus
}
#endif

#endif /* OPENGP150_FX_H */
