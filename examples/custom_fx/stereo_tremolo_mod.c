/* SPDX-License-Identifier: GPL-3.0-only */
/* OpenGP150 Example C Custom Effect Plugin — Stereo Harmonic Tremolo (`MOD`)
 *
 * Parameters:
 *   0: Rate   (0..100, default 42)
 *   1: Depth  (0..100, default 65)
 *   2: Stereo (0..100, default 75)
 *   3: Shape  (0..100, default 35)
 *   4: Level  (0..100, default 50)
 */

#include "opengp150_fx.h"

typedef struct StereoTremState {
    float phase;
} StereoTremState;

static inline float shape_lfo(float s, float shape) {
    /* Blend sine (0..1) toward soft square for choppy rhythmic chops. */
    float soft = 0.5f + 0.5f * s;
    float chop = (s >= 0.0f) ? 1.0f : 0.0f;
    return ogfx_lerp(soft, chop, shape);
}

OGFX_ENTRY void ogfx_init(void* state, uint32_t state_bytes, const OgfxHostApi* host) {
    (void)host;
    if (state_bytes < sizeof(StereoTremState)) return;
    ((StereoTremState*)state)->phase = 0.0f;
}

OGFX_ENTRY void ogfx_reset(void* state, uint32_t state_bytes) {
    ogfx_init(state, state_bytes, 0);
}

OGFX_ENTRY void ogfx_process(
    void* state,
    float* left,
    float* right,
    uint32_t n,
    const float* params,
    const OgfxContext* ctx,
    const OgfxHostApi* host
) {
    if (!state || !left || !right || !params || !ctx || !host) return;
    StereoTremState* st = (StereoTremState*)state;

    const float sr = (ctx->sample_rate > 1000.0f) ? ctx->sample_rate : 48000.0f;
    const float rate_hz = 0.35f + ogfx_clamp(params[0], 0.0f, 100.0f) * 0.115f;
    const float depth   = ogfx_clamp(params[1], 0.0f, 100.0f) * 0.01f;
    const float spread  = ogfx_clamp(params[2], 0.0f, 100.0f) * 0.0314159265f; /* 0..PI */
    const float shape   = ogfx_clamp(params[3], 0.0f, 100.0f) * 0.0085f;
    const float level   = ogfx_clamp(params[4], 0.0f, 100.0f) * 0.02f;
    const float two_pi  = 6.2831853f;
    const float inc     = two_pi * rate_hz / sr;

    float p = st->phase;
    for (uint32_t i = 0; i < n; ++i) {
        const float lfo_l = shape_lfo(host->sinf_fn(p), shape);
        const float lfo_r = shape_lfo(host->sinf_fn(p + spread), shape);
        left[i]  *= (1.0f - depth * (1.0f - lfo_l)) * level;
        right[i] *= (1.0f - depth * (1.0f - lfo_r)) * level;
        p += inc;
        if (p >= two_pi) p -= two_pi;
    }
    st->phase = p;
}
