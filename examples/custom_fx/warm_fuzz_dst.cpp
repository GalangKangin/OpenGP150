// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150 Example C++ Custom Effect Plugin — Warm Asymmetric Fuzz (`DST`)
//
// Parameters:
//   0: Drive (0..100, default 65)
//   1: Fuzz  (0..100, default 55)
//   2: Tone  (0..100, default 55)
//   3: Bias  (0..100, default 50)
//   4: Level (0..100, default 50)

#include "opengp150_fx.h"

namespace {

struct WarmFuzzState {
    float lp_l;
    float lp_r;
    float dc_x_l;
    float dc_y_l;
    float dc_x_r;
    float dc_y_r;
};

static inline float process_sample(
    float x,
    float& lp,
    float& dc_x,
    float& dc_y,
    float drive,
    float fuzz,
    float tone_a,
    float bias,
    float level,
    const OgfxHostApi* host
) {
    // 10 Hz DC blocker keeps asymmetric clipping centered.
    const float y_dc = x - dc_x + 0.9987f * dc_y;
    dc_x = x;
    dc_y = y_dc;

    // Asymmetric soft/hard fuzz stage.
    const float driven = y_dc * drive + bias;
    const float soft = host->tanhf_fn(driven);
    const float hard = ogfx_clamp(driven, -0.85f, 0.72f);
    const float sat = ogfx_lerp(soft, hard, fuzz) - host->tanhf_fn(bias);

    // 1-pole low-pass tone control.
    lp += tone_a * (sat - lp);
    return lp * level;
}

} // namespace

extern "C" {

OGFX_ENTRY void ogfx_init(void* state, uint32_t state_bytes, const OgfxHostApi* host) {
    (void)host;
    if (state_bytes < sizeof(WarmFuzzState)) return;
    auto* st = static_cast<WarmFuzzState*>(state);
    st->lp_l = 0.0f;
    st->lp_r = 0.0f;
    st->dc_x_l = 0.0f;
    st->dc_y_l = 0.0f;
    st->dc_x_r = 0.0f;
    st->dc_y_r = 0.0f;
}

OGFX_ENTRY void ogfx_reset(void* state, uint32_t state_bytes) {
    ogfx_init(state, state_bytes, nullptr);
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
    (void)ctx;
    if (!state || !left || !right || !params || !host) return;
    auto* st = static_cast<WarmFuzzState*>(state);

    const float drive = 1.0f + ogfx_clamp(params[0], 0.0f, 100.0f) * 0.24f;
    const float fuzz  = ogfx_clamp(params[1], 0.0f, 100.0f) * 0.01f;
    const float tone  = ogfx_clamp(params[2], 0.0f, 100.0f) * 0.01f;
    const float bias  = (ogfx_clamp(params[3], 0.0f, 100.0f) - 50.0f) * 0.008f;
    const float level = ogfx_clamp(params[4], 0.0f, 100.0f) * 0.018f;
    const float tone_a = 0.06f + tone * 0.78f;

    for (uint32_t i = 0; i < n; ++i) {
        left[i]  = process_sample(left[i],  st->lp_l, st->dc_x_l, st->dc_y_l, drive, fuzz, tone_a, bias, level, host);
        right[i] = process_sample(right[i], st->lp_r, st->dc_x_r, st->dc_y_r, drive, fuzz, tone_a, bias, level, host);
    }
}

} // extern "C"
