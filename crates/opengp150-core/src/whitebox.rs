// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-Core — Clean-room Whitebox Circuit Modeling Engine (Component-level physical sub-stage DSP).
//
// Combines modular, schematic-parameterized circuit primitives (`RcFilterStage`, `Triode12AX7Stage`,
// `CathodeFollowerStage`, `PassiveToneStack`, `PowerAmpStage`) shared between:
//   1) The 8 built-in schematic amp models (`DBLCAL`, `CHIM30`, `STK800`, `CT120`, `SOL100`, `TRDCH1..3`)
//   2) User-editable `.amp` / `OWBX` v1 custom circuits (`WhiteboxSpec`)
//   3) The static/dynamic Whitebox Circuit Inspector (CLI `--inspect-whitebox` & Suite UI)

use crate::simd_arm::fma_f32;
use crate::{SAMPLE_RATE, decode_cstr};

pub const OWBX_MAGIC: [u8; 4] = *b"OWBX";
pub const OWBX_VERSION: u8 = 1;
pub const OWBX_WIRE_LEN: usize = 80;
pub const BUILTIN_AMP_COUNT: usize = 16;

/// Neutral UI grouping category for built-in schematic whitebox amp models.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AmpCategory {
    Clean = 0,
    Crunch = 1,
    HighGain = 2,
    Bass = 3,
    Acoustic = 4,
}

/// Returns the descriptive [`AmpCategory`] for built-in amp index `0..=15`.
#[inline]
pub const fn amp_category(model: usize) -> AmpCategory {
    match model {
        0 | 1 | 5 | 8 | 9 => AmpCategory::Clean,
        2 | 3 | 10 | 12 => AmpCategory::Crunch,
        4 | 6 | 7 | 11 => AmpCategory::HighGain,
        13 | 14 => AmpCategory::Bass,
        15 => AmpCategory::Acoustic,
        _ => AmpCategory::Clean,
    }
}

/// Returns the clean UI label for an [`AmpCategory`].
#[inline]
pub const fn amp_category_label(cat: AmpCategory) -> &'static str {
    match cat {
        AmpCategory::Clean => "Clean",
        AmpCategory::Crunch => "Crunch",
        AmpCategory::HighGain => "High Gain",
        AmpCategory::Bass => "Bass",
        AmpCategory::Acoustic => "Acoustic",
    }
}

/// Reorderable custom Whitebox stage identifiers (`0..=3`).
pub const WB_STAGE_PRE: u8 = 0;
pub const WB_STAGE_PREAMP: u8 = 1;
pub const WB_STAGE_TONESTACK: u8 = 2;
pub const WB_STAGE_POWER: u8 = 3;

/// Named routing codes packed in `OWBX` `byte[7]` bits `0..=4` (`0..=24`).
pub const ROUTING_CODE_CLASSIC: u8 = 0;
pub const ROUTING_CODE_LEGACY_POST_EQ: u8 = 1;
pub const ROUTING_CODE_PRE_STACK: u8 = 2;
pub const ROUTING_CODE_POST_PREAMP_EQ: u8 = 6;
pub const ROUTING_CODE_MID_STACK: u8 = 24;

/// Exact 24-entry lexicographic (Lehmer) permutation table for `routing_order: [u8; 4]`.
/// Shared bit-for-bit across Rust core, Desktop Suite, and Android Suite.
pub const ROUTING_PERMS_4: [[u8; 4]; 24] = [
    [0, 1, 2, 3], //  0: Classic         (pre, preamp, tonestack, power)
    [0, 1, 3, 2], //  1: LegacyPostEq    (pre, preamp, power, tonestack)
    [0, 2, 1, 3], //  2: PreStack        (pre, tonestack, preamp, power)
    [0, 2, 3, 1], //  3
    [0, 3, 1, 2], //  4
    [0, 3, 2, 1], //  5
    [1, 0, 2, 3], //  6: PostPreampEq    (preamp, pre, tonestack, power)
    [1, 0, 3, 2], //  7
    [1, 2, 0, 3], //  8
    [1, 2, 3, 0], //  9
    [1, 3, 0, 2], // 10
    [1, 3, 2, 0], // 11
    [2, 0, 1, 3], // 12
    [2, 0, 3, 1], // 13
    [2, 1, 0, 3], // 14
    [2, 1, 3, 0], // 15
    [2, 3, 0, 1], // 16
    [2, 3, 1, 0], // 17
    [3, 0, 1, 2], // 18
    [3, 0, 2, 1], // 19
    [3, 1, 0, 2], // 20
    [3, 1, 2, 0], // 21
    [3, 2, 0, 1], // 22
    [3, 2, 1, 0], // 23
];

/// High-level routing topology preset for custom `WhiteboxSpec`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhiteboxRoutingPreset {
    Classic = 0,
    MidStack = 1,
    PostPreampEq = 2,
    PreStack = 3,
    Custom = 4,
}

impl WhiteboxRoutingPreset {
    pub const fn token(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::MidStack => "mid_stack",
            Self::PostPreampEq => "post_preamp_eq",
            Self::PreStack => "pre_stack",
            Self::Custom => "custom",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Classic => "Classic",
            Self::MidStack => "Mid-Stack",
            Self::PostPreampEq => "Gain -> EQ",
            Self::PreStack => "EQ -> Gain",
            Self::Custom => "Custom",
        }
    }

    pub fn from_token(s: &str) -> Option<Self> {
        let t = s.trim();
        if t.eq_ignore_ascii_case("classic") {
            Some(Self::Classic)
        } else if t.eq_ignore_ascii_case("mid_stack") || t.eq_ignore_ascii_case("midstack") {
            Some(Self::MidStack)
        } else if t.eq_ignore_ascii_case("post_preamp_eq") || t.eq_ignore_ascii_case("postpreampeq") {
            Some(Self::PostPreampEq)
        } else if t.eq_ignore_ascii_case("pre_stack") || t.eq_ignore_ascii_case("prestack") {
            Some(Self::PreStack)
        } else if t.eq_ignore_ascii_case("custom") {
            Some(Self::Custom)
        } else {
            None
        }
    }
}

/// Maps any valid permutation of `[0, 1, 2, 3]` to its exact `0..=23` index in `ROUTING_PERMS_4`
/// (invalid/duplicate arrays normalize to `0` = `Classic`).
pub const fn whitebox_perm_index(order: [u8; 4]) -> u8 {
    let mut i = 0usize;
    while i < 24 {
        let p = ROUTING_PERMS_4[i];
        if p[0] == order[0] && p[1] == order[1] && p[2] == order[2] && p[3] == order[3] {
            return i as u8;
        }
        i += 1;
    }
    0
}

/// Decodes `routing_code` (`0..=24`) into `(routing_order, mid_stack_split)`.
pub const fn whitebox_order_from_code(code: u8) -> ([u8; 4], bool) {
    if code == ROUTING_CODE_MID_STACK {
        (ROUTING_PERMS_4[0], true)
    } else if (code as usize) < 24 {
        (ROUTING_PERMS_4[code as usize], false)
    } else {
        (ROUTING_PERMS_4[0], false)
    }
}

pub const fn whitebox_stage_token(stage: u8) -> &'static str {
    match stage {
        WB_STAGE_PRE => "pre",
        WB_STAGE_PREAMP => "preamp",
        WB_STAGE_TONESTACK => "tonestack",
        _ => "power",
    }
}

pub fn whitebox_stage_from_token(tok: &str) -> Option<u8> {
    let t = tok.trim();
    if t.eq_ignore_ascii_case("pre") || t.eq_ignore_ascii_case("input") {
        Some(WB_STAGE_PRE)
    } else if t.eq_ignore_ascii_case("preamp") || t.eq_ignore_ascii_case("gain") {
        Some(WB_STAGE_PREAMP)
    } else if t.eq_ignore_ascii_case("tonestack") || t.eq_ignore_ascii_case("eq") {
        Some(WB_STAGE_TONESTACK)
    } else if t.eq_ignore_ascii_case("power") || t.eq_ignore_ascii_case("tx") {
        Some(WB_STAGE_POWER)
    } else {
        None
    }
}

pub const fn whitebox_schematic_token(id: u8) -> &'static str {
    match id {
        0 => "dblcal",
        1 => "chim30",
        2 => "stk800",
        3 => "ct120",
        4 => "sol100",
        5 => "trdch1",
        6 => "trdch2",
        7 => "trdch3",
        8 => "dom30",
        9 => "twd59",
        10 => "plx68",
        11 => "ushi65",
        12 => "btqods",
        13 => "bass15",
        14 => "bs300",
        _ => "acpre",
    }
}

pub fn whitebox_schematic_from_token(tok: &str) -> Option<u8> {
    parse_builtin_amp_name(tok).map(|a| a as u8)
}
/// GP-150 physical ES7243E + ES8156 0 dBFS peak headroom (`~+12 dBu`).
pub const GP150_FULLSCALE_VPK: f32 = 4.35;
/// Standardized nominal digital operating level (`-18 dBFS` RMS across amps, NAM & FX).
pub const NOMINAL_RMS_DBFS: f32 = -18.0;

const TAU: f32 = 2.0 * core::f32::consts::PI;

/// Physical nonlinear stage topology for custom `OWBX` whitebox circuit modeling.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhiteboxTopology {
    Triode12AX7 = 0,
    JfetClassA = 1,
    SiliconAsymClip = 2,
    GermaniumFuzz = 3,
    CmosOverdrive = 4,
}

impl WhiteboxTopology {
    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Triode12AX7,
            1 => Self::JfetClassA,
            2 => Self::SiliconAsymClip,
            3 => Self::GermaniumFuzz,
            _ => Self::CmosOverdrive,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Triode12AX7 => "Triode 12AX7 (Asym Tube)",
            Self::JfetClassA => "JFET Class-A (Warm Mu)",
            Self::SiliconAsymClip => "Silicon / LED Asym Clip",
            Self::GermaniumFuzz => "Germanium Starved Fuzz",
            Self::CmosOverdrive => "CMOS Cascaded Overdrive",
        }
    }
}

/// Selectable reactive speaker-cab impedance load coupled to the power-amp output transformer.
///
/// `0 = Auto-Matched` automatically selects each amp's matched cabinet impedance curve
/// (`DblCal/Chim30/TrdCh1 -> 2x12 Open-Back`, `Stk800/Ct120 -> 4x12 Green Cone`, `Sol100 -> 4x12 Brit V-Cone`,
/// `TrdCh2/TrdCh3 -> 4x12 Oversized`).
#[allow(non_camel_case_types)]
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReactiveCabLoad {
    Matched = 0,
    BritVCone_4x12 = 1,
    GreenCone_4x12 = 2,
    Oversized_4x12 = 3,
    OpenBack_2x12 = 4,
    FlatResistive = 5,
}

impl ReactiveCabLoad {
    #[inline]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::BritVCone_4x12,
            2 => Self::GreenCone_4x12,
            3 => Self::Oversized_4x12,
            4 => Self::OpenBack_2x12,
            5 => Self::FlatResistive,
            _ => Self::Matched,
        }
    }

    #[inline]
    pub const fn resolve_for_amp(self, amp: BuiltinAmpId) -> Self {
        match self {
            Self::Matched => match amp {
                BuiltinAmpId::CaliDoubleClean
                | BuiltinAmpId::BritChime30
                | BuiltinAmpId::DualTreadCh1
                | BuiltinAmpId::BritDom30
                | BuiltinAmpId::Tweed59
                | BuiltinAmpId::BoutiqueOds => Self::OpenBack_2x12,
                BuiltinAmpId::BritStack800
                | BuiltinAmpId::CitrusRoar120
                | BuiltinAmpId::BritPlex68 => Self::GreenCone_4x12,
                BuiltinAmpId::SoloLead100 => Self::BritVCone_4x12,
                BuiltinAmpId::DualTreadCh2
                | BuiltinAmpId::DualTreadCh3
                | BuiltinAmpId::UsHigh65 => Self::Oversized_4x12,
                BuiltinAmpId::StudioBass15
                | BuiltinAmpId::TubeBass300
                | BuiltinAmpId::AcousticStudioPre => Self::FlatResistive,
            },
            other => other,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Matched => "Matched Cab",
            Self::BritVCone_4x12 => "4x12 Brit V-Cone",
            Self::GreenCone_4x12 => "4x12 Green Cone",
            Self::Oversized_4x12 => "4x12 Oversized",
            Self::OpenBack_2x12 => "2x12 Open-Back",
            Self::FlatResistive => "Flat Resistive",
        }
    }
}

/// Resolves AMP `Cab Match` toggle (`>= 0.5` = `Matched`, `< 0.5` = `FlatResistive`).
#[inline]
pub fn cab_load_for_match_param(amp: BuiltinAmpId, p_val: f32) -> ReactiveCabLoad {
    if !p_val.is_finite() || p_val >= 0.5 {
        ReactiveCabLoad::Matched.resolve_for_amp(amp)
    } else {
        ReactiveCabLoad::FlatResistive
    }
}

/// Exact `no_std` IEEE-754 single-precision `sqrt` (single hardware `VSQRT.F32` on Cortex-M7F).
#[inline(always)]
unsafe fn sqrt_pos_f32(x: f32) -> f32 {
    #[cfg(target_arch = "arm")]
    unsafe {
        let out: f32;
        core::arch::asm!(
            "vsqrt.f32 {out}, {inp}",
            inp = in(sreg) x,
            out = lateout(sreg) out,
            options(pure, nomem, nostack),
        );
        out
    }
    #[cfg(not(target_arch = "arm"))]
    {
        let mut y = f32::from_bits(0x1FBD_1DF5 + (x.to_bits() >> 1));
        y = 0.5 * (y + x / y);
        y = 0.5 * (y + x / y);
        y = 0.5 * (y + x / y);
        y
    }
}

#[inline(always)]
pub fn fast_sqrt_wb(x: f32) -> f32 {
    if x <= 0.0 || !x.is_finite() {
        return 0.0;
    }
    unsafe { sqrt_pos_f32(x) }
}

/// Fast `no_std` `(sin(w), cos(w))` accurate to `< 1e-4` for `w in [0, pi]`.
#[inline]
pub(crate) fn fast_sin_cos_rad(w: f32) -> (f32, f32) {
    let pi = core::f32::consts::PI;
    let half_pi = core::f32::consts::FRAC_PI_2;
    let w = w.clamp(0.0, pi);
    let (x, cos_sign) = if w <= half_pi { (w, 1.0f32) } else { (pi - w, -1.0f32) };
    let x2 = x * x;
    let s = x * (1.0 - x2 * (0.166_666_67 - x2 * (0.008_333_334 - x2 * 0.000_198_412_7)));
    let c = (1.0 - x2 * (0.5 - x2 * (0.041_666_668 - x2 * 0.001_388_889))) * cos_sign;
    (s, c)
}

/// C2-continuous asymmetric antiderivative `F1(u)` of `f(u) = u / sqrt(1 + (u/cap)^2)`:
/// `F1(u) = (sqrt(1 + (u/cap)^2) - 1) * cap^2`, with `f(0)=0, f'(0)=1, F1(0)=0`.
/// 1st-order ADAA asymmetric triode/tube waveshaper using precomputed cap reciprocals and squares
/// (`1x VSQRT.F32` per sample, zero cap-reciprocal `VDIV.F32`).
#[inline(always)]
pub fn adaa1_asym_precomp(
    u: f32,
    inv_pos: f32,
    pos2: f32,
    inv_neg: f32,
    neg2: f32,
    prev_u: &mut f32,
    prev_f1: &mut f32,
) -> f32 {
    let uc = if u.is_finite() { u.clamp(-40.0, 40.0) } else { 0.0 };
    if uc.abs() < 1.0e-6 && prev_u.abs() < 1.0e-6 {
        let m = 0.5 * (uc + *prev_u);
        *prev_u = uc;
        *prev_f1 = 0.0;
        return m;
    }
    let (inv_cap, cap2) = if uc >= 0.0 { (inv_pos, pos2) } else { (inv_neg, neg2) };
    let r = uc * inv_cap;
    let r2 = r * r;
    let du = uc - *prev_u;
    let (f1, y) = if r2 < 0.01 {
        let f1_t = 0.5 * r2 * fma_f32(-0.25, r2, 1.0) * cap2;
        let y_t = if du.abs() > 1.0e-4 {
            (f1_t - *prev_f1) / du
        } else {
            let m = 0.5 * (uc + *prev_u);
            let m_inv_cap = if m >= 0.0 { inv_pos } else { inv_neg };
            let rm = m * m_inv_cap;
            m * fma_f32(-0.5, rm * rm, 1.0)
        };
        (f1_t, y_t)
    } else {
        let sq = unsafe { sqrt_pos_f32(r2 + 1.0) };
        let f1_t = (sq - 1.0) * cap2;
        let y_t = if du.abs() > 1.0e-4 {
            (f1_t - *prev_f1) / du
        } else {
            (0.5 * (uc + *prev_u)) / sq
        };
        (f1_t, y_t)
    };
    *prev_u = uc;
    *prev_f1 = f1;
    y
}

/// Fast 1st-order ADAA asymmetric waveshaper for pre-sanitized finite block audio (zero per-stage `is_finite`).
#[inline(always)]
fn adaa1_asym_precomp_finite(
    u: f32,
    inv_pos: f32,
    pos2: f32,
    inv_neg: f32,
    neg2: f32,
    prev_u: &mut f32,
    prev_f1: &mut f32,
) -> f32 {
    let uc = u.clamp(-40.0, 40.0);
    let pu = *prev_u;
    if uc.abs() < 1.0e-6 && pu.abs() < 1.0e-6 {
        *prev_u = uc;
        *prev_f1 = 0.0;
        return 0.5 * (uc + pu);
    }
    let (inv_cap, cap2) = if uc >= 0.0 { (inv_pos, pos2) } else { (inv_neg, neg2) };
    let r = uc * inv_cap;
    let r2 = r * r;
    let du = uc - pu;
    let (f1, y) = if r2 < 0.01 {
        let f1_t = 0.5 * r2 * fma_f32(-0.25, r2, 1.0) * cap2;
        let y_t = if du.abs() > 1.0e-4 {
            (f1_t - *prev_f1) / du
        } else {
            let m = 0.5 * (uc + pu);
            let rm = m * if m >= 0.0 { inv_pos } else { inv_neg };
            m * fma_f32(-0.5, rm * rm, 1.0)
        };
        (f1_t, y_t)
    } else {
        let sq = unsafe { sqrt_pos_f32(r2 + 1.0) };
        let f1_t = (sq - 1.0) * cap2;
        let y_t = if du.abs() > 1.0e-4 {
            (f1_t - *prev_f1) / du
        } else {
            (0.5 * (uc + pu)) / sq
        };
        (f1_t, y_t)
    };
    *prev_u = uc;
    *prev_f1 = f1;
    y
}

/// 1st-order ADAA asymmetric triode/tube waveshaper (`1x VSQRT.F32` per sample, zero hard clamp corners).
#[inline(always)]
pub fn adaa1_asym(u: f32, pos_cap: f32, neg_cap: f32, prev_u: &mut f32, prev_f1: &mut f32) -> f32 {
    let uc = if u.is_finite() { u.clamp(-40.0, 40.0) } else { 0.0 };
    if uc.abs() < 1.0e-6 && prev_u.abs() < 1.0e-6 {
        let m = 0.5 * (uc + *prev_u);
        *prev_u = uc;
        *prev_f1 = 0.0;
        return m;
    }
    let cap = if uc >= 0.0 { pos_cap } else { neg_cap };
    let inv_cap = 1.0 / cap;
    let cap2 = cap * cap;
    let r = uc * inv_cap;
    let r2 = r * r;
    let du = uc - *prev_u;
    let (f1, y) = if r2 < 0.01 {
        let f1_t = 0.5 * r2 * fma_f32(-0.25, r2, 1.0) * cap2;
        let y_t = if du.abs() > 1.0e-4 {
            (f1_t - *prev_f1) / du
        } else {
            let m = 0.5 * (uc + *prev_u);
            let m_inv_cap = if (m >= 0.0) == (uc >= 0.0) {
                inv_cap
            } else {
                1.0 / if m >= 0.0 { pos_cap } else { neg_cap }
            };
            let rm = m * m_inv_cap;
            m * fma_f32(-0.5, rm * rm, 1.0)
        };
        (f1_t, y_t)
    } else {
        let sq = unsafe { sqrt_pos_f32(r2 + 1.0) };
        let f1_t = (sq - 1.0) * cap2;
        let y_t = if du.abs() > 1.0e-4 {
            (f1_t - *prev_f1) / du
        } else {
            (0.5 * (uc + *prev_u)) / sq
        };
        (f1_t, y_t)
    };
    *prev_u = uc;
    *prev_f1 = f1;
    y
}

/// 1st-order ADAA symmetric soft saturator (`f(u) = u / sqrt(1 + u^2)`).
#[inline(always)]
pub fn adaa1_softclip(u: f32, prev_u: &mut f32, prev_f1: &mut f32) -> f32 {
    let uc = if u.is_finite() { u.clamp(-40.0, 40.0) } else { 0.0 };
    if uc.abs() < 1.0e-6 && prev_u.abs() < 1.0e-6 {
        let m = 0.5 * (uc + *prev_u);
        *prev_u = uc;
        *prev_f1 = 0.0;
        return m;
    }
    let u2 = uc * uc;
    let du = uc - *prev_u;
    let (f1, y) = if u2 < 0.01 {
        let f1_t = 0.5 * u2 * fma_f32(-0.25, u2, 1.0);
        let y_t = if du.abs() > 1.0e-4 {
            (f1_t - *prev_f1) / du
        } else {
            let m = 0.5 * (uc + *prev_u);
            m * fma_f32(-0.5, m * m, 1.0)
        };
        (f1_t, y_t)
    } else {
        let sq = unsafe { sqrt_pos_f32(u2 + 1.0) };
        let f1_t = sq - 1.0;
        let y_t = if du.abs() > 1.0e-4 {
            (f1_t - *prev_f1) / du
        } else {
            (0.5 * (uc + *prev_u)) / sq
        };
        (f1_t, y_t)
    };
    *prev_u = uc;
    *prev_f1 = f1;
    y
}

/// Linear-phase 15-tap symmetric halfband FIR 2x oversampler (skips zero odd taps, zero IIR dependency).
#[derive(Debug, Clone, Copy)]
pub struct Halfband2xState {
    up: [f32; 7],
    dn_e: [f32; 4],
    dn_o: [f32; 7],
}

impl Halfband2xState {
    // Kaiser beta=5.2 halfband symmetric coefficients normalized to C0+C1+C2+C3 = 0.5 (unity DC).
    const C0: f32 = -0.002_810_0;
    const C1: f32 = 0.032_340_0;
    const C2: f32 = -0.135_890_0;
    const C3: f32 = 0.606_360_0;

    pub const fn zeroed() -> Self {
        Self {
            up: [0.0; 7],
            dn_e: [0.0; 4],
            dn_o: [0.0; 7],
        }
    }

    /// Polyphase 2x upsample: 1 base-rate sample -> `(even, odd)` at `2 * fs` in chronological order.
    #[inline(always)]
    pub fn upsample(&mut self, x: f32) -> (f32, f32) {
        let y_odd = fma_f32(
            Self::C3,
            self.up[2] + self.up[3],
            fma_f32(
                Self::C2,
                self.up[1] + self.up[4],
                fma_f32(Self::C1, self.up[0] + self.up[5], Self::C0 * (x + self.up[6])),
            ),
        );
        let y_even = self.up[2];
        self.up[6] = self.up[5];
        self.up[5] = self.up[4];
        self.up[4] = self.up[3];
        self.up[3] = self.up[2];
        self.up[2] = self.up[1];
        self.up[1] = self.up[0];
        self.up[0] = x;
        (y_odd, y_even)
    }

    /// Polyphase 2x downsample: `(y_odd, y_even)` at `2 * fs` -> 1 bandlimited sample at `fs`.
    #[inline(always)]
    pub fn downsample(&mut self, y_odd: f32, y_even: f32) -> f32 {
        let fir_odd = fma_f32(
            Self::C3,
            self.dn_o[2] + self.dn_o[3],
            fma_f32(
                Self::C2,
                self.dn_o[1] + self.dn_o[4],
                fma_f32(Self::C1, self.dn_o[0] + self.dn_o[5], Self::C0 * (y_odd + self.dn_o[6])),
            ),
        );
        let d_even = self.dn_e[3];
        self.dn_e[3] = self.dn_e[2];
        self.dn_e[2] = self.dn_e[1];
        self.dn_e[1] = self.dn_e[0];
        self.dn_e[0] = y_even;
        self.dn_o[6] = self.dn_o[5];
        self.dn_o[5] = self.dn_o[4];
        self.dn_o[4] = self.dn_o[3];
        self.dn_o[3] = self.dn_o[2];
        self.dn_o[2] = self.dn_o[1];
        self.dn_o[1] = self.dn_o[0];
        self.dn_o[0] = y_odd;
        0.5 * (d_even + fir_odd)
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    #[inline(never)]
    pub fn upsample_block(&mut self, src: &[f32], dst: &mut [f32; 128]) {
        let n = src.len().min(64);
        for i in 0..n {
            let (e, o) = self.upsample(src[i]);
            dst[i * 2] = e;
            dst[i * 2 + 1] = o;
        }
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    #[inline(never)]
    pub fn downsample_block(&mut self, src: &[f32; 128], dst: &mut [f32]) {
        let n = dst.len().min(64);
        for i in 0..n {
            dst[i] = self.downsample(src[i * 2], src[i * 2 + 1]);
        }
    }
}

/// Direct Form II Transposed biquad used for authentic reactive speaker impedance curves.
#[derive(Debug, Clone, Copy)]
pub struct WbBiquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl WbBiquad {
    pub const fn identity() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    pub fn clear(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    /// Evaluates complex frequency response `(re, im)` at normalized angular frequency `(cos w, sin w, cos 2w, sin 2w)`.
    #[inline]
    pub fn eval_complex(&self, c1: f32, s1: f32, c2: f32, s2: f32) -> (f32, f32) {
        let nr = self.b0 + self.b1 * c1 + self.b2 * c2;
        let ni = -(self.b1 * s1 + self.b2 * s2);
        let dr = 1.0 + self.a1 * c1 + self.a2 * c2;
        let di = -(self.a1 * s1 + self.a2 * s2);
        let den = (dr * dr + di * di).max(1e-12);
        ((nr * dr + ni * di) / den, (ni * dr - nr * di) / den)
    }

    pub fn set_peaking(&mut self, fc: f32, fs: f32, q: f32, gain_db: f32) {
        if gain_db.abs() < 0.05 {
            self.b0 = 1.0;
            self.b1 = 0.0;
            self.b2 = 0.0;
            self.a1 = 0.0;
            self.a2 = 0.0;
            return;
        }
        let a = approx_db_to_lin(gain_db * 0.5); // 10^(dB/40)
        let w0 = (TAU * fc / fs.max(8000.0)).clamp(0.002, 3.05);
        let (sin_w, cos_w) = fast_sin_cos_rad(w0);
        let alpha = sin_w / (2.0 * q.max(0.25));
        let inv_a0 = 1.0 / (1.0 + alpha / a);
        self.b0 = (1.0 + alpha * a) * inv_a0;
        self.b1 = (-2.0 * cos_w) * inv_a0;
        self.b2 = (1.0 - alpha * a) * inv_a0;
        self.a1 = (-2.0 * cos_w) * inv_a0;
        self.a2 = (1.0 - alpha / a) * inv_a0;
    }

    pub fn set_high_shelf(&mut self, fc: f32, fs: f32, slope: f32, gain_db: f32) {
        if gain_db.abs() < 0.05 {
            self.b0 = 1.0;
            self.b1 = 0.0;
            self.b2 = 0.0;
            self.a1 = 0.0;
            self.a2 = 0.0;
            return;
        }
        let a = approx_db_to_lin(gain_db * 0.5); // 10^(dB/40)
        let w0 = (TAU * fc / fs.max(8000.0)).clamp(0.01, 2.95);
        let (sin_w, cos_w) = fast_sin_cos_rad(w0);
        let alpha = (sin_w * 0.5) * fast_sqrt_wb((a + 1.0 / a) * (1.0 / slope.max(0.3) - 1.0) + 2.0);
        let two_sqrt_a_alpha = 2.0 * fast_sqrt_wb(a) * alpha;
        let a0 = (a + 1.0) - (a - 1.0) * cos_w + two_sqrt_a_alpha;
        let inv_a0 = 1.0 / a0.max(1e-6);
        self.b0 = a * ((a + 1.0) + (a - 1.0) * cos_w + two_sqrt_a_alpha) * inv_a0;
        self.b1 = -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w) * inv_a0;
        self.b2 = a * ((a + 1.0) + (a - 1.0) * cos_w - two_sqrt_a_alpha) * inv_a0;
        self.a1 = 2.0 * ((a - 1.0) - (a + 1.0) * cos_w) * inv_a0;
        self.a2 = ((a + 1.0) - (a - 1.0) * cos_w - two_sqrt_a_alpha) * inv_a0;
    }

    pub fn set_low_shelf(&mut self, fc: f32, fs: f32, slope: f32, gain_db: f32) {
        if gain_db.abs() < 0.05 {
            self.b0 = 1.0;
            self.b1 = 0.0;
            self.b2 = 0.0;
            self.a1 = 0.0;
            self.a2 = 0.0;
            return;
        }
        let a = approx_db_to_lin(gain_db * 0.5); // 10^(dB/40)
        let w0 = (TAU * fc / fs.max(8000.0)).clamp(0.002, 2.95);
        let (sin_w, cos_w) = fast_sin_cos_rad(w0);
        let alpha =
            (sin_w * 0.5) * fast_sqrt_wb((a + 1.0 / a) * (1.0 / slope.max(0.3) - 1.0) + 2.0);
        let two_sqrt_a_alpha = 2.0 * fast_sqrt_wb(a) * alpha;
        let a0 = (a + 1.0) + (a - 1.0) * cos_w + two_sqrt_a_alpha;
        let inv_a0 = 1.0 / a0.max(1e-6);
        self.b0 = a * ((a + 1.0) - (a - 1.0) * cos_w + two_sqrt_a_alpha) * inv_a0;
        self.b1 = 2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w) * inv_a0;
        self.b2 = a * ((a + 1.0) - (a - 1.0) * cos_w - two_sqrt_a_alpha) * inv_a0;
        self.a1 = -2.0 * ((a - 1.0) + (a + 1.0) * cos_w) * inv_a0;
        self.a2 = ((a + 1.0) + (a - 1.0) * cos_w - two_sqrt_a_alpha) * inv_a0;
    }

    pub fn set_low_pass(&mut self, fc: f32, fs: f32, q: f32) {
        let w0 = (TAU * fc / fs.max(8000.0)).clamp(0.005, 3.05);
        let (sin_w, cos_w) = fast_sin_cos_rad(w0);
        let alpha = sin_w / (2.0 * q.max(0.25));
        let inv_a0 = 1.0 / (1.0 + alpha);
        let omc = 1.0 - cos_w;
        self.b0 = (0.5 * omc) * inv_a0;
        self.b1 = omc * inv_a0;
        self.b2 = self.b0;
        self.a1 = (-2.0 * cos_w) * inv_a0;
        self.a2 = (1.0 - alpha) * inv_a0;
    }

    pub fn set_high_pass(&mut self, fc: f32, fs: f32, q: f32) {
        let w0 = (TAU * fc / fs.max(8000.0)).clamp(0.002, 2.95);
        let (sin_w, cos_w) = fast_sin_cos_rad(w0);
        let alpha = sin_w / (2.0 * q.max(0.25));
        let inv_a0 = 1.0 / (1.0 + alpha);
        let opc = 1.0 + cos_w;
        self.b0 = (0.5 * opc) * inv_a0;
        self.b1 = -opc * inv_a0;
        self.b2 = self.b0;
        self.a1 = (-2.0 * cos_w) * inv_a0;
        self.a2 = (1.0 - alpha) * inv_a0;
    }

    #[inline(always)]
    pub fn process(&mut self, x: f32) -> f32 {
        let y = fma_f32(self.b0, x, self.z1);
        self.z1 = flush_subnormal(fma_f32(self.b1, x, fma_f32(-self.a1, y, self.z2)));
        self.z2 = flush_subnormal(fma_f32(self.b2, x, -self.a2 * y));
        y
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    #[inline(never)]
    pub fn process_block(&mut self, buf: &mut [f32]) {
        let b0 = self.b0;
        let b1 = self.b1;
        let b2 = self.b2;
        let a1 = self.a1;
        let a2 = self.a2;
        if b0 == 1.0 && b1 == 0.0 && b2 == 0.0 && a1 == 0.0 && a2 == 0.0 {
            return;
        }
        let mut z1 = self.z1;
        let mut z2 = self.z2;
        let neg_a1 = -a1;
        let neg_a2 = -a2;
        for s in buf.iter_mut() {
            let x = *s;
            let y = fma_f32(b0, x, z1);
            z1 = flush_subnormal(fma_f32(b1, x, fma_f32(neg_a1, y, z2)));
            z2 = flush_subnormal(fma_f32(b2, x, neg_a2 * y));
            *s = y;
        }
        self.z1 = z1;
        self.z2 = z2;
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    #[inline(never)]
    pub fn process_block_3(
        bq0: &mut WbBiquad,
        bq1: &mut WbBiquad,
        bq2: &mut WbBiquad,
        buf: &mut [f32],
    ) {
        let (b00, b01, b02, na01, na02) = (bq0.b0, bq0.b1, bq0.b2, -bq0.a1, -bq0.a2);
        let (b10, b11, b12, na11, na12) = (bq1.b0, bq1.b1, bq1.b2, -bq1.a1, -bq1.a2);
        let (b20, b21, b22, na21, na22) = (bq2.b0, bq2.b1, bq2.b2, -bq2.a1, -bq2.a2);
        let id0 = b00 == 1.0 && b01 == 0.0 && b02 == 0.0 && na01 == 0.0 && na02 == 0.0;
        let id1 = b10 == 1.0 && b11 == 0.0 && b12 == 0.0 && na11 == 0.0 && na12 == 0.0;
        let id2 = b20 == 1.0 && b21 == 0.0 && b22 == 0.0 && na21 == 0.0 && na22 == 0.0;
        if id0 && id1 && id2 {
            return;
        }
        let (mut z01, mut z02) = (bq0.z1, bq0.z2);
        let (mut z11, mut z12) = (bq1.z1, bq1.z2);
        let (mut z21, mut z22) = (bq2.z1, bq2.z2);
        for s in buf.iter_mut() {
            let x0 = *s;
            let y0 = fma_f32(b00, x0, z01);
            z01 = flush_subnormal(fma_f32(b01, x0, fma_f32(na01, y0, z02)));
            z02 = flush_subnormal(fma_f32(b02, x0, na02 * y0));
            let y1 = fma_f32(b10, y0, z11);
            z11 = flush_subnormal(fma_f32(b11, y0, fma_f32(na11, y1, z12)));
            z12 = flush_subnormal(fma_f32(b12, y0, na12 * y1));
            let y2 = fma_f32(b20, y1, z21);
            z21 = flush_subnormal(fma_f32(b21, y1, fma_f32(na21, y2, z22)));
            z22 = flush_subnormal(fma_f32(b22, y1, na22 * y2));
            *s = y2;
        }
        bq0.z1 = z01;
        bq0.z2 = z02;
        bq1.z1 = z11;
        bq1.z2 = z12;
        bq2.z1 = z21;
        bq2.z2 = z22;
    }
}

/// 3-band reactive speaker impedance load filter (LF cone resonance + midrange dip + voice-coil HF inductance).
#[derive(Debug, Clone, Copy)]
pub struct ReactiveLoadState {
    lf_res: WbBiquad,
    mid_dip: WbBiquad,
    hf_ind: WbBiquad,
    cached_key: u32,
}

impl ReactiveLoadState {
    pub const fn zeroed() -> Self {
        Self {
            lf_res: WbBiquad::identity(),
            mid_dip: WbBiquad::identity(),
            hf_ind: WbBiquad::identity(),
            cached_key: 0xFFFF_FFFF,
        }
    }

    pub fn clear(&mut self) {
        self.lf_res.clear();
        self.mid_dip.clear();
        self.hf_ind.clear();
        self.cached_key = 0xFFFF_FFFF;
    }

    /// Updates reactive load coefficients (cached; only recomputes when load/NFB/Presence changes).
    /// `nfb_damping` in `0.0` (0 dB NFB: Chim30, Trd3 Modern) .. `1.0` (tight NFB: DblCal, Trd Vintage).
    pub fn configure(&mut self, load: ReactiveCabLoad, nfb_damping: f32, pres_norm: f32, fs: f32) {
        let nfb_q = (nfb_damping.clamp(0.0, 1.0) * 32.0 + 0.5) as u32;
        let pres_q = ((pres_norm.clamp(-0.5, 0.5) + 0.5) * 32.0 + 0.5) as u32;
        let fs_q = if fs < 46_000.0 { 0u32 } else { 1u32 };
        let key = ((load as u32) << 16) | (nfb_q << 8) | (pres_q << 1) | fs_q;
        if self.cached_key == key {
            return;
        }
        self.cached_key = key;
        if load == ReactiveCabLoad::FlatResistive {
            self.lf_res.set_peaking(100.0, fs, 2.0, 0.0);
            self.mid_dip.set_peaking(350.0, fs, 1.0, 0.0);
            self.hf_ind.set_high_shelf(2400.0, fs, 0.7, 0.0);
            return;
        }
        // Real tube power amp output Z interacts inversely with global NFB loop gain.
        let lf_coupling = (1.0 - 0.42 * nfb_damping.clamp(0.0, 1.0)).clamp(0.52, 1.0);
        let hf_coupling = (1.0 - 0.25 * nfb_damping.clamp(0.0, 1.0) + 0.42 * pres_norm.clamp(-0.5, 0.5))
            .clamp(0.55, 1.35);
        let (f_res, g_res, q_res, f_dip, g_dip, q_dip, f_hf, g_hf) = match load {
            ReactiveCabLoad::BritVCone_4x12 => (104.0, 4.4, 2.30, 360.0, -1.8, 1.10, 2400.0, 1.6),
            ReactiveCabLoad::GreenCone_4x12 => (98.0, 4.0, 2.15, 330.0, -1.6, 1.05, 2650.0, 1.8),
            ReactiveCabLoad::Oversized_4x12 => (90.0, 4.6, 2.35, 310.0, -2.0, 1.15, 2300.0, 1.8),
            ReactiveCabLoad::OpenBack_2x12 => (94.0, 3.6, 1.75, 410.0, -1.4, 1.00, 2900.0, 1.8),
            ReactiveCabLoad::Matched | ReactiveCabLoad::FlatResistive => {
                (100.0, 4.0, 2.1, 350.0, -1.6, 1.0, 2500.0, 1.8)
            }
        };
        self.lf_res.set_peaking(f_res, fs, q_res, g_res * lf_coupling);
        self.mid_dip
            .set_peaking(f_dip, fs, q_dip, g_dip * (0.55 + 0.45 * lf_coupling));
        self.hf_ind.set_high_shelf(f_hf, fs, 0.68, g_hf * hf_coupling);
    }

    #[inline(always)]
    pub fn process(&mut self, x: f32) -> f32 {
        let y0 = self.lf_res.process(x);
        let y1 = self.mid_dip.process(y0);
        self.hf_ind.process(y1)
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    #[inline(never)]
    pub fn process_block(&mut self, buf: &mut [f32]) {
        WbBiquad::process_block_3(&mut self.lf_res, &mut self.mid_dip, &mut self.hf_ind, buf);
    }
}

/// Built-in schematic amp model IDs matching `MODELS[4]` (`0..=15`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuiltinAmpId {
    CaliDoubleClean = 0,
    BritChime30 = 1,
    BritStack800 = 2,
    CitrusRoar120 = 3,
    SoloLead100 = 4,
    DualTreadCh1 = 5,
    DualTreadCh2 = 6,
    DualTreadCh3 = 7,
    BritDom30 = 8,
    Tweed59 = 9,
    BritPlex68 = 10,
    UsHigh65 = 11,
    BoutiqueOds = 12,
    StudioBass15 = 13,
    TubeBass300 = 14,
    AcousticStudioPre = 15,
}

impl BuiltinAmpId {
    #[inline]
    pub const fn from_usize(v: usize) -> Self {
        match v {
            0 => Self::CaliDoubleClean,
            1 => Self::BritChime30,
            2 => Self::BritStack800,
            3 => Self::CitrusRoar120,
            4 => Self::SoloLead100,
            5 => Self::DualTreadCh1,
            6 => Self::DualTreadCh2,
            7 => Self::DualTreadCh3,
            8 => Self::BritDom30,
            9 => Self::Tweed59,
            10 => Self::BritPlex68,
            11 => Self::UsHigh65,
            12 => Self::BoutiqueOds,
            13 => Self::StudioBass15,
            14 => Self::TubeBass300,
            _ => Self::AcousticStudioPre,
        }
    }

    #[inline]
    pub const fn category(self) -> AmpCategory {
        amp_category(self as usize)
    }
}

/// Parses a built-in schematic amp identifier or short alias (`dblcal`, `chim30`, `stk800`, `ct120`, `sol100`, `trdch1..3`, `0..7`).
pub fn parse_builtin_amp_name(s: &str) -> Option<BuiltinAmpId> {
    let trimmed = s.trim();
    if trimmed.eq_ignore_ascii_case("0")
        || trimmed.eq_ignore_ascii_case("dblcal")
        || trimmed.eq_ignore_ascii_case("calidouble")
        || trimmed.eq_ignore_ascii_case("double")
        || trimmed.eq_ignore_ascii_case("cali_double")
    {
        Some(BuiltinAmpId::CaliDoubleClean)
    } else if trimmed.eq_ignore_ascii_case("1")
        || trimmed.eq_ignore_ascii_case("chim30")
        || trimmed.eq_ignore_ascii_case("chime30")
        || trimmed.eq_ignore_ascii_case("brit30")
    {
        Some(BuiltinAmpId::BritChime30)
    } else if trimmed.eq_ignore_ascii_case("2")
        || trimmed.eq_ignore_ascii_case("stk800")
        || trimmed.eq_ignore_ascii_case("stack800")
        || trimmed.eq_ignore_ascii_case("brit800")
    {
        Some(BuiltinAmpId::BritStack800)
    } else if trimmed.eq_ignore_ascii_case("3")
        || trimmed.eq_ignore_ascii_case("ct120")
        || trimmed.eq_ignore_ascii_case("citrus120")
        || trimmed.eq_ignore_ascii_case("citrus")
    {
        Some(BuiltinAmpId::CitrusRoar120)
    } else if trimmed.eq_ignore_ascii_case("4")
        || trimmed.eq_ignore_ascii_case("sol100")
        || trimmed.eq_ignore_ascii_case("solo100")
        || trimmed.eq_ignore_ascii_case("sololead")
    {
        Some(BuiltinAmpId::SoloLead100)
    } else if trimmed.eq_ignore_ascii_case("5")
        || trimmed.eq_ignore_ascii_case("trdch1")
        || trimmed.eq_ignore_ascii_case("tread1")
        || trimmed.eq_ignore_ascii_case("dualtread1")
    {
        Some(BuiltinAmpId::DualTreadCh1)
    } else if trimmed.eq_ignore_ascii_case("6")
        || trimmed.eq_ignore_ascii_case("trdch2")
        || trimmed.eq_ignore_ascii_case("tread2")
        || trimmed.eq_ignore_ascii_case("amber_tread")
        || trimmed.eq_ignore_ascii_case("dualtread2")
    {
        Some(BuiltinAmpId::DualTreadCh2)
    } else if trimmed.eq_ignore_ascii_case("7")
        || trimmed.eq_ignore_ascii_case("tread")
        || trimmed.eq_ignore_ascii_case("trdch3")
        || trimmed.eq_ignore_ascii_case("tread3")
        || trimmed.eq_ignore_ascii_case("dualtread")
        || trimmed.eq_ignore_ascii_case("dualtread3")
    {
        Some(BuiltinAmpId::DualTreadCh3)
    } else if trimmed.eq_ignore_ascii_case("8")
        || trimmed.eq_ignore_ascii_case("dom30")
        || trimmed.eq_ignore_ascii_case("britdom30")
    {
        Some(BuiltinAmpId::BritDom30)
    } else if trimmed.eq_ignore_ascii_case("9")
        || trimmed.eq_ignore_ascii_case("twd59")
        || trimmed.eq_ignore_ascii_case("tweed59")
        || trimmed.eq_ignore_ascii_case("tweed")
    {
        Some(BuiltinAmpId::Tweed59)
    } else if trimmed.eq_ignore_ascii_case("10")
        || trimmed.eq_ignore_ascii_case("plx68")
        || trimmed.eq_ignore_ascii_case("plex68")
        || trimmed.eq_ignore_ascii_case("britplex")
    {
        Some(BuiltinAmpId::BritPlex68)
    } else if trimmed.eq_ignore_ascii_case("11")
        || trimmed.eq_ignore_ascii_case("ushi65")
        || trimmed.eq_ignore_ascii_case("high65")
    {
        Some(BuiltinAmpId::UsHigh65)
    } else if trimmed.eq_ignore_ascii_case("12")
        || trimmed.eq_ignore_ascii_case("btqods")
        || trimmed.eq_ignore_ascii_case("ods")
        || trimmed.eq_ignore_ascii_case("boutiqueods")
    {
        Some(BuiltinAmpId::BoutiqueOds)
    } else if trimmed.eq_ignore_ascii_case("13")
        || trimmed.eq_ignore_ascii_case("bass15")
        || trimmed.eq_ignore_ascii_case("studiobass15")
    {
        Some(BuiltinAmpId::StudioBass15)
    } else if trimmed.eq_ignore_ascii_case("14")
        || trimmed.eq_ignore_ascii_case("bs300")
        || trimmed.eq_ignore_ascii_case("tubebass300")
    {
        Some(BuiltinAmpId::TubeBass300)
    } else if trimmed.eq_ignore_ascii_case("15")
        || trimmed.eq_ignore_ascii_case("acpre")
        || trimmed.eq_ignore_ascii_case("acousticpre")
        || trimmed.eq_ignore_ascii_case("acoustic")
    {
        Some(BuiltinAmpId::AcousticStudioPre)
    } else {
        None
    }
}

/// Portable whitebox analog circuit description (`OWBX` wire format = 80 bytes).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WhiteboxSpec {
    pub enabled: bool,
    pub topology: u8,
    pub name: [u8; 16],
    pub pre_hpf_hz: f32,
    pub bright_db: f32,
    pub drive_db: f32,
    pub bias_asym: f32,
    pub hardness: f32,
    pub miller_lpf_hz: f32,
    pub psu_sag: f32,
    pub tx_sat: f32,
    pub bass: f32,
    pub mid: f32,
    pub treble: f32,
    pub presence: f32,
    pub mix: f32,
    pub level_db: f32,
    /// Reorderable 4-stage execution order (`0=pre, 1=preamp, 2=tonestack, 3=power`).
    pub routing_order: [u8; 4],
    /// When `true` (`routing_code == 24`), splits Preamp around ToneStack (`Pre -> Stage1 -> ToneStack -> Stage2 -> Power`).
    pub mid_stack_split: bool,
    /// Active built-in schematic amp index (`0=DBLCAL..7=TRDCH3`), packed into `OWBX` `byte[7]` bits `5..=7`.
    pub active_schematic_id: u8,
}

impl Default for WhiteboxSpec {
    fn default() -> Self {
        Self::preset(0)
    }
}

impl WhiteboxSpec {
    pub const fn zeroed() -> Self {
        Self {
            enabled: false,
            topology: 0,
            name: [0; 16],
            pre_hpf_hz: 0.0,
            bright_db: 0.0,
            drive_db: 0.0,
            bias_asym: 0.0,
            hardness: 0.0,
            miller_lpf_hz: 0.0,
            psu_sag: 0.0,
            tx_sat: 0.0,
            bass: 0.0,
            mid: 0.0,
            treble: 0.0,
            presence: 0.0,
            mix: 0.0,
            level_db: 0.0,
            routing_order: ROUTING_PERMS_4[0],
            mid_stack_split: false,
            active_schematic_id: 0,
        }
    }

    pub const fn routing_code(&self) -> u8 {
        if self.mid_stack_split {
            ROUTING_CODE_MID_STACK
        } else {
            whitebox_perm_index(self.routing_order)
        }
    }

    pub fn apply_routing_code(&mut self, code: u8) {
        let (order, split) = whitebox_order_from_code(code);
        self.routing_order = order;
        self.mid_stack_split = split;
    }

    pub const fn routing_preset(&self) -> WhiteboxRoutingPreset {
        if self.mid_stack_split {
            return WhiteboxRoutingPreset::MidStack;
        }
        match whitebox_perm_index(self.routing_order) {
            ROUTING_CODE_CLASSIC => WhiteboxRoutingPreset::Classic,
            ROUTING_CODE_POST_PREAMP_EQ => WhiteboxRoutingPreset::PostPreampEq,
            ROUTING_CODE_PRE_STACK => WhiteboxRoutingPreset::PreStack,
            _ => WhiteboxRoutingPreset::Custom,
        }
    }

    pub fn set_routing_preset(&mut self, preset: WhiteboxRoutingPreset) {
        match preset {
            WhiteboxRoutingPreset::Classic => self.apply_routing_code(ROUTING_CODE_CLASSIC),
            WhiteboxRoutingPreset::MidStack => self.apply_routing_code(ROUTING_CODE_MID_STACK),
            WhiteboxRoutingPreset::PostPreampEq => {
                self.apply_routing_code(ROUTING_CODE_POST_PREAMP_EQ)
            }
            WhiteboxRoutingPreset::PreStack => self.apply_routing_code(ROUTING_CODE_PRE_STACK),
            WhiteboxRoutingPreset::Custom => {
                self.mid_stack_split = false;
            }
        }
    }

    pub fn swap_routing_stages(&mut self, idx_a: usize, idx_b: usize) -> bool {
        if idx_a >= 4 || idx_b >= 4 || idx_a == idx_b {
            return false;
        }
        self.mid_stack_split = false;
        self.routing_order.swap(idx_a, idx_b);
        true
    }

    pub fn name_str(&self) -> &str {
        decode_cstr(&self.name)
    }

    pub fn set_name(&mut self, s: &str) {
        self.name.fill(0);
        let b = s.as_bytes();
        let n = b.len().min(15);
        self.name[..n].copy_from_slice(&b[..n]);
    }

    /// Returns a custom `WhiteboxSpec` seeded from any built-in schematic amp (`0..=4`)
    /// or the classic custom presets (kept 100% compatible with existing `OWBX` v1 callers).
    pub fn preset(id: u8) -> Self {
        let mut s = Self::zeroed();
        match id % 5 {
            0 => {
                s.set_name("Brit Gold 50");
                s.topology = WhiteboxTopology::Triode12AX7 as u8;
                s.pre_hpf_hz = 85.0;
                s.bright_db = 4.5;
                s.drive_db = 24.0;
                s.bias_asym = 0.22;
                s.hardness = 1.4;
                s.miller_lpf_hz = 7200.0;
                s.psu_sag = 0.42;
                s.tx_sat = 0.35;
                s.bass = 55.0;
                s.mid = 60.0;
                s.treble = 62.0;
                s.presence = 58.0;
                s.mix = 100.0;
                s.level_db = 0.0;
            }
            1 => {
                s.set_name("Vintage 5E3 Sag");
                s.topology = WhiteboxTopology::Triode12AX7 as u8;
                s.pre_hpf_hz = 65.0;
                s.bright_db = 2.0;
                s.drive_db = 19.0;
                s.bias_asym = 0.38;
                s.hardness = 1.1;
                s.miller_lpf_hz = 5200.0;
                s.psu_sag = 0.78;
                s.tx_sat = 0.55;
                s.bass = 58.0;
                s.mid = 54.0;
                s.treble = 52.0;
                s.presence = 45.0;
                s.mix = 100.0;
                s.level_db = 0.0;
            }
            2 => {
                s.set_name("Modern 4Stage");
                s.topology = WhiteboxTopology::JfetClassA as u8;
                s.pre_hpf_hz = 150.0;
                s.bright_db = 6.0;
                s.drive_db = 38.0;
                s.bias_asym = 0.14;
                s.hardness = 2.1;
                s.miller_lpf_hz = 6400.0;
                s.psu_sag = 0.20;
                s.tx_sat = 0.25;
                s.bass = 52.0;
                s.mid = 48.0;
                s.treble = 66.0;
                s.presence = 68.0;
                s.mix = 100.0;
                s.level_db = -2.0;
            }
            3 => {
                s.set_name("SD-Asym Drive");
                s.topology = WhiteboxTopology::SiliconAsymClip as u8;
                s.pre_hpf_hz = 280.0;
                s.bright_db = 3.0;
                s.drive_db = 26.0;
                s.bias_asym = 0.45;
                s.hardness = 2.6;
                s.miller_lpf_hz = 4800.0;
                s.psu_sag = 0.08;
                s.tx_sat = 0.15;
                s.bass = 50.0;
                s.mid = 64.0;
                s.treble = 58.0;
                s.presence = 52.0;
                s.mix = 88.0;
                s.level_db = 1.5;
            }
            _ => {
                s.set_name("Ge Vintage Fuzz");
                s.topology = WhiteboxTopology::GermaniumFuzz as u8;
                s.pre_hpf_hz = 45.0;
                s.bright_db = -2.0;
                s.drive_db = 34.0;
                s.bias_asym = -0.48;
                s.hardness = 1.8;
                s.miller_lpf_hz = 3900.0;
                s.psu_sag = 0.65;
                s.tx_sat = 0.48;
                s.bass = 64.0;
                s.mid = 45.0;
                s.treble = 50.0;
                s.presence = 40.0;
                s.mix = 100.0;
                s.level_db = 0.0;
            }
        }
        s
    }

    /// Generates an editable `WhiteboxSpec` seed representing the given built-in schematic amp (`0..=7`).
    pub fn from_builtin(amp: BuiltinAmpId) -> Self {
        let mut s = Self::zeroed();
        s.active_schematic_id = amp as u8;
        match amp {
            BuiltinAmpId::CaliDoubleClean => {
                s.set_name("Cali Double");
                s.set_routing_preset(WhiteboxRoutingPreset::PreStack);
                s.topology = WhiteboxTopology::Triode12AX7 as u8;
                s.pre_hpf_hz = 35.0;
                s.bright_db = 3.5;
                s.drive_db = 10.0;
                s.bias_asym = 0.12;
                s.hardness = 0.9;
                s.miller_lpf_hz = 11500.0;
                s.psu_sag = 0.12;
                s.tx_sat = 0.14;
                s.bass = 52.0;
                s.mid = 44.0;
                s.treble = 58.0;
                s.presence = 54.0;
                s.mix = 100.0;
                s.level_db = 0.0;
            }
            BuiltinAmpId::BritChime30 => {
                s.set_name("Brit Chime 30");
                s.topology = WhiteboxTopology::Triode12AX7 as u8;
                s.pre_hpf_hz = 95.0;
                s.bright_db = 5.5;
                s.drive_db = 20.0;
                s.bias_asym = 0.28;
                s.hardness = 1.25;
                s.miller_lpf_hz = 8200.0;
                s.psu_sag = 0.56;
                s.tx_sat = 0.42;
                s.bass = 50.0;
                s.mid = 56.0;
                s.treble = 64.0;
                s.presence = 55.0;
                s.mix = 100.0;
                s.level_db = 0.0;
            }
            BuiltinAmpId::BritStack800 => {
                s.set_name("Brit Stack 800");
                s.topology = WhiteboxTopology::Triode12AX7 as u8;
                s.pre_hpf_hz = 110.0;
                s.bright_db = 4.2;
                s.drive_db = 32.0;
                s.bias_asym = 0.42;
                s.hardness = 1.65;
                s.miller_lpf_hz = 6200.0;
                s.psu_sag = 0.34;
                s.tx_sat = 0.38;
                s.bass = 54.0;
                s.mid = 66.0;
                s.treble = 62.0;
                s.presence = 60.0;
                s.mix = 100.0;
                s.level_db = -1.5;
            }
            BuiltinAmpId::CitrusRoar120 => {
                s.set_name("Citrus Roar 120");
                s.set_routing_preset(WhiteboxRoutingPreset::MidStack);
                s.topology = WhiteboxTopology::Triode12AX7 as u8;
                s.pre_hpf_hz = 58.0;
                s.bright_db = 1.5;
                s.drive_db = 31.0;
                s.bias_asym = 0.34;
                s.hardness = 1.35;
                s.miller_lpf_hz = 4900.0;
                s.psu_sag = 0.54;
                s.tx_sat = 0.46;
                s.bass = 64.0;
                s.mid = 70.0;
                s.treble = 54.0;
                s.presence = 48.0;
                s.mix = 100.0;
                s.level_db = -1.0;
            }
            BuiltinAmpId::SoloLead100 => {
                s.set_name("Solo Lead 100");
                s.topology = WhiteboxTopology::Triode12AX7 as u8;
                s.pre_hpf_hz = 140.0;
                s.bright_db = 3.2;
                s.drive_db = 40.0;
                s.bias_asym = 0.52;
                s.hardness = 1.95;
                s.miller_lpf_hz = 5400.0;
                s.psu_sag = 0.24;
                s.tx_sat = 0.30;
                s.bass = 52.0;
                s.mid = 58.0;
                s.treble = 60.0;
                s.presence = 62.0;
                s.mix = 100.0;
                s.level_db = -2.5;
            }
            BuiltinAmpId::DualTreadCh1 => {
                s.set_name("Tread Ch1 Cln");
                s.set_routing_preset(WhiteboxRoutingPreset::PreStack);
                s.topology = WhiteboxTopology::Triode12AX7 as u8;
                s.pre_hpf_hz = 38.0;
                s.bright_db = 3.0;
                s.drive_db = 12.0;
                s.bias_asym = 0.14;
                s.hardness = 0.95;
                s.miller_lpf_hz = 12_500.0;
                s.psu_sag = 0.18;
                s.tx_sat = 0.18;
                s.bass = 54.0;
                s.mid = 46.0;
                s.treble = 58.0;
                s.presence = 54.0;
                s.mix = 100.0;
                s.level_db = 0.0;
            }
            BuiltinAmpId::DualTreadCh2 => {
                s.set_name("Tread Ch2 Amb");
                s.topology = WhiteboxTopology::Triode12AX7 as u8;
                s.pre_hpf_hz = 72.0;
                s.bright_db = 2.4;
                s.drive_db = 42.0;
                s.bias_asym = 0.48;
                s.hardness = 1.95;
                s.miller_lpf_hz = 4800.0;
                s.psu_sag = 0.40;
                s.tx_sat = 0.28;
                s.bass = 58.0;
                s.mid = 52.0;
                s.treble = 62.0;
                s.presence = 52.0;
                s.mix = 100.0;
                s.level_db = -2.5;
            }
            BuiltinAmpId::DualTreadCh3 => {
                s.set_name("Tread Ch3 Red");
                s.topology = WhiteboxTopology::Triode12AX7 as u8;
                s.pre_hpf_hz = 154.0;
                s.bright_db = 4.2;
                s.drive_db = 44.0;
                s.bias_asym = 0.50;
                s.hardness = 2.15;
                s.miller_lpf_hz = 5600.0;
                s.psu_sag = 0.18;
                s.tx_sat = 0.24;
                s.bass = 54.0;
                s.mid = 48.0;
                s.treble = 64.0;
                s.presence = 58.0;
                s.mix = 100.0;
                s.level_db = -2.5;
            }
            BuiltinAmpId::BritDom30 => {
                s.set_name("Brit Dom 30");
                s.topology = WhiteboxTopology::Triode12AX7 as u8;
                s.pre_hpf_hz = 90.0;
                s.bright_db = 4.8;
                s.drive_db = 16.0;
                s.bias_asym = 0.22;
                s.hardness = 1.05;
                s.miller_lpf_hz = 10_500.0;
                s.psu_sag = 0.42;
                s.tx_sat = 0.34;
                s.bass = 48.0;
                s.mid = 54.0;
                s.treble = 62.0;
                s.presence = 52.0;
                s.mix = 100.0;
                s.level_db = 0.0;
            }
            BuiltinAmpId::Tweed59 => {
                s.set_name("Tweed 59");
                s.topology = WhiteboxTopology::Triode12AX7 as u8;
                s.pre_hpf_hz = 48.0;
                s.bright_db = 2.8;
                s.drive_db = 18.0;
                s.bias_asym = 0.26;
                s.hardness = 1.10;
                s.miller_lpf_hz = 9200.0;
                s.psu_sag = 0.62;
                s.tx_sat = 0.44;
                s.bass = 50.0;
                s.mid = 62.0;
                s.treble = 56.0;
                s.presence = 50.0;
                s.mix = 100.0;
                s.level_db = 0.0;
            }
            BuiltinAmpId::BritPlex68 => {
                s.set_name("Brit Plex 68");
                s.topology = WhiteboxTopology::Triode12AX7 as u8;
                s.pre_hpf_hz = 86.0;
                s.bright_db = 5.0;
                s.drive_db = 28.0;
                s.bias_asym = 0.38;
                s.hardness = 1.48;
                s.miller_lpf_hz = 7400.0;
                s.psu_sag = 0.42;
                s.tx_sat = 0.40;
                s.bass = 52.0;
                s.mid = 64.0;
                s.treble = 60.0;
                s.presence = 58.0;
                s.mix = 100.0;
                s.level_db = -1.0;
            }
            BuiltinAmpId::UsHigh65 => {
                s.set_name("US High 65");
                s.topology = WhiteboxTopology::Triode12AX7 as u8;
                s.pre_hpf_hz = 165.0;
                s.bright_db = 3.8;
                s.drive_db = 44.0;
                s.bias_asym = 0.50;
                s.hardness = 2.10;
                s.miller_lpf_hz = 5200.0;
                s.psu_sag = 0.16;
                s.tx_sat = 0.22;
                s.bass = 56.0;
                s.mid = 50.0;
                s.treble = 62.0;
                s.presence = 60.0;
                s.mix = 100.0;
                s.level_db = -2.5;
            }
            BuiltinAmpId::BoutiqueOds => {
                s.set_name("Boutique ODS");
                s.set_routing_preset(WhiteboxRoutingPreset::PreStack);
                s.topology = WhiteboxTopology::Triode12AX7 as u8;
                s.pre_hpf_hz = 62.0;
                s.bright_db = 2.6;
                s.drive_db = 26.0;
                s.bias_asym = 0.24;
                s.hardness = 1.18;
                s.miller_lpf_hz = 7800.0;
                s.psu_sag = 0.26;
                s.tx_sat = 0.24;
                s.bass = 54.0;
                s.mid = 68.0;
                s.treble = 56.0;
                s.presence = 50.0;
                s.mix = 100.0;
                s.level_db = -0.5;
            }
            BuiltinAmpId::StudioBass15 => {
                s.set_name("Studio Bass 15");
                s.set_routing_preset(WhiteboxRoutingPreset::MidStack);
                s.topology = WhiteboxTopology::Triode12AX7 as u8;
                s.pre_hpf_hz = 24.0;
                s.bright_db = 1.2;
                s.drive_db = 14.0;
                s.bias_asym = 0.18;
                s.hardness = 0.85;
                s.miller_lpf_hz = 9500.0;
                s.psu_sag = 0.22;
                s.tx_sat = 0.30;
                s.bass = 58.0;
                s.mid = 52.0;
                s.treble = 50.0;
                s.presence = 48.0;
                s.mix = 100.0;
                s.level_db = 0.0;
            }
            BuiltinAmpId::TubeBass300 => {
                s.set_name("Tube Bass 300");
                s.set_routing_preset(WhiteboxRoutingPreset::MidStack);
                s.topology = WhiteboxTopology::Triode12AX7 as u8;
                s.pre_hpf_hz = 22.0;
                s.bright_db = 1.8;
                s.drive_db = 18.0;
                s.bias_asym = 0.20;
                s.hardness = 0.95;
                s.miller_lpf_hz = 10_200.0;
                s.psu_sag = 0.14;
                s.tx_sat = 0.34;
                s.bass = 60.0;
                s.mid = 54.0;
                s.treble = 52.0;
                s.presence = 52.0;
                s.mix = 100.0;
                s.level_db = 0.0;
            }
            BuiltinAmpId::AcousticStudioPre => {
                s.set_name("Acoustic Pre");
                s.set_routing_preset(WhiteboxRoutingPreset::PreStack);
                s.topology = WhiteboxTopology::JfetClassA as u8;
                s.pre_hpf_hz = 28.0;
                s.bright_db = 2.0;
                s.drive_db = 4.0;
                s.bias_asym = 0.0;
                s.hardness = 0.4;
                s.miller_lpf_hz = 18_000.0;
                s.psu_sag = 0.0;
                s.tx_sat = 0.0;
                s.bass = 50.0;
                s.mid = 50.0;
                s.treble = 54.0;
                s.presence = 0.0;
                s.mix = 100.0;
                s.level_db = 0.0;
            }
        }
        s
    }

    pub fn clamped(mut self) -> Self {
        self.topology = self.topology.min(4);
        self.pre_hpf_hz = clamp_f(self.pre_hpf_hz, 20.0, 1200.0, 85.0);
        self.bright_db = clamp_f(self.bright_db, -6.0, 12.0, 3.0);
        self.drive_db = clamp_f(self.drive_db, 0.0, 48.0, 22.0);
        self.bias_asym = clamp_f(self.bias_asym, -1.0, 1.0, 0.2);
        self.hardness = clamp_f(self.hardness, 0.2, 4.0, 1.4);
        self.miller_lpf_hz = clamp_f(self.miller_lpf_hz, 1200.0, 18000.0, 6800.0);
        self.psu_sag = clamp_f(self.psu_sag, 0.0, 1.0, 0.35);
        self.tx_sat = clamp_f(self.tx_sat, 0.0, 1.0, 0.25);
        self.bass = clamp_f(self.bass, 0.0, 100.0, 50.0);
        self.mid = clamp_f(self.mid, 0.0, 100.0, 50.0);
        self.treble = clamp_f(self.treble, 0.0, 100.0, 50.0);
        self.presence = clamp_f(self.presence, 0.0, 100.0, 50.0);
        self.mix = clamp_f(self.mix, 0.0, 100.0, 100.0);
        self.level_db = clamp_f(self.level_db, -24.0, 18.0, 0.0);
        let (norm_order, norm_split) = whitebox_order_from_code(self.routing_code());
        self.routing_order = norm_order;
        self.mid_stack_split = norm_split;
        self.active_schematic_id = self.active_schematic_id.min((BUILTIN_AMP_COUNT - 1) as u8);
        self
    }

    pub fn encode(&self, out: &mut [u8; OWBX_WIRE_LEN]) {
        let s = (*self).clamped();
        out.fill(0);
        out[0..4].copy_from_slice(&OWBX_MAGIC);
        out[4] = OWBX_VERSION;
        out[5] = s.topology;
        out[6] = u8::from(s.enabled) | (((s.active_schematic_id >> 3) & 0x07) << 1);
        out[7] = (s.routing_code() & 0x1F) | ((s.active_schematic_id & 0x07) << 5);
        out[8..24].copy_from_slice(&s.name);
        let vals = [
            s.pre_hpf_hz,
            s.bright_db,
            s.drive_db,
            s.bias_asym,
            s.hardness,
            s.miller_lpf_hz,
            s.psu_sag,
            s.tx_sat,
            s.bass,
            s.mid,
            s.treble,
            s.presence,
            s.mix,
            s.level_db,
        ];
        for (i, v) in vals.iter().enumerate() {
            let off = 24 + i * 4;
            out[off..off + 4].copy_from_slice(&v.to_le_bytes());
        }
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < OWBX_WIRE_LEN || bytes[0..4] != OWBX_MAGIC || bytes[4] != OWBX_VERSION {
            return None;
        }
        let mut name = [0u8; 16];
        name.copy_from_slice(&bytes[8..24]);
        let (routing_order, mid_stack_split) = whitebox_order_from_code(bytes[7] & 0x1F);
        let active_schematic_id =
            ((bytes[7] >> 5) & 0x07) | (((bytes[6] >> 1) & 0x07) << 3);
        let rd = |idx: usize| -> f32 {
            let off = 24 + idx * 4;
            f32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]])
        };
        Some(
            Self {
                enabled: (bytes[6] & 0x01) != 0,
                topology: bytes[5],
                name,
                pre_hpf_hz: rd(0),
                bright_db: rd(1),
                drive_db: rd(2),
                bias_asym: rd(3),
                hardness: rd(4),
                miller_lpf_hz: rd(5),
                psu_sag: rd(6),
                tx_sat: rd(7),
                bass: rd(8),
                mid: rd(9),
                treble: rd(10),
                presence: rd(11),
                mix: rd(12),
                level_db: rd(13),
                routing_order,
                mid_stack_split,
                active_schematic_id,
            }
            .clamped(),
        )
    }
}

// ============================================================================
// Modular Physical Analog Circuit Primitives (`no_std`, zero-alloc)
// ============================================================================

/// Physical 1-pole RC filter parameterized by `R` (Ohms) and `C` (Farads), `f_c = 1 / (2*pi*R*C)`.
#[derive(Debug, Clone, Copy)]
pub struct RcFilterStage {
    pub r_ohm: f32,
    pub c_farad: f32,
}

impl RcFilterStage {
    pub const fn new(r_ohm: f32, c_farad: f32) -> Self {
        Self { r_ohm, c_farad }
    }

    #[inline]
    pub const fn fc_hz(self) -> f32 {
        let rc = self.r_ohm * self.c_farad;
        if rc <= 1e-12 { 20_000.0 } else { 1.0 / (TAU * rc) }
    }

    #[inline(always)]
    pub fn process_hpf(state: &mut f32, x: f32, alpha: f32) -> f32 {
        *state += alpha * (x - *state);
        flush_subnormal(x - *state)
    }

    #[inline(always)]
    pub fn process_lpf(state: &mut f32, x: f32, alpha: f32) -> f32 {
        *state += alpha * (x - *state);
        *state = flush_subnormal(*state);
        *state
    }
}

/// Physical 12AX7 common-cathode triode stage parameterized by schematic plate/cathode/coupling R/C values.
#[derive(Debug, Clone, Copy)]
pub struct Triode12AX7Params {
    pub rp_ohm: f32,
    pub rk_ohm: f32,
    pub ck_farad: f32, // 0.0 => unbypassed cathode resistor (local NFB + cold bias when Rk large)
    pub cc_farad: f32, // interstage coupling capacitor
    pub rg_ohm: f32,   // following grid-leak / load resistance
    pub b_plus_v: f32,
    pub drive_scale: f32,
    pub asym_bias: f32,   // normalized quiescent grid shift V_gk0
    pub miller_lpf_hz: f32,
    pub coupling_hpf_hz: f32,
}

impl Triode12AX7Params {
    pub const fn new(
        rp_ohm: f32,
        rk_ohm: f32,
        ck_farad: f32,
        cc_farad: f32,
        rg_ohm: f32,
        b_plus_v: f32,
        drive_scale: f32,
        asym_bias: f32,
        miller_lpf_hz: f32,
    ) -> Self {
        let rc = rg_ohm * cc_farad;
        let fc = if rc <= 1e-12 { 15.0 } else { 1.0 / (TAU * rc) };
        Self {
            rp_ohm,
            rk_ohm,
            ck_farad,
            cc_farad,
            rg_ohm,
            b_plus_v,
            drive_scale,
            asym_bias,
            miller_lpf_hz,
            coupling_hpf_hz: fc,
        }
    }

    /// Cathode bypass corner `f_k = 1 / (2*pi*R_k*C_k)` (0 Hz if unbypassed).
    pub const fn fk_hz(&self) -> f32 {
        if self.ck_farad <= 0.0 || self.rk_ohm <= 0.0 {
            0.0
        } else {
            1.0 / (TAU * self.rk_ohm * self.ck_farad)
        }
    }
}

/// Stateful stereo 12AX7 triode gain stage with cathode-bypass shelf, grid-conduction
/// coupling-capacitor charging (dynamic blocking compression), Miller slew, and plate cutoff.
#[derive(Debug, Clone, Copy)]
pub struct Triode12AX7Stage {
    pub cathode_lp: [f32; 2],
    pub coup_lp: [f32; 2],
    pub miller_lp: [f32; 2],
    pub grid_bias: [f32; 2],
}

impl Triode12AX7Stage {
    pub const fn zeroed() -> Self {
        Self {
            cathode_lp: [0.0; 2],
            coup_lp: [0.0; 2],
            miller_lp: [0.0; 2],
            grid_bias: [0.0; 2],
        }
    }

    #[inline(always)]
    pub fn process_os2(
        &mut self,
        ch: usize,
        x: f32,
        in_gain: f32,
        rail: f32,
        fk_alpha: f32,
        fk_boost: f32,
        coup_alpha: f32,
        miller_alpha: f32,
        asym_bias: f32,
    ) -> f32 {
        // Interstage/cathode bypass shelf: unbypassed R_k attenuates sub-f_k gain (~35-55%)
        let xin = if fk_boost > 0.0 {
            self.cathode_lp[ch] += fk_alpha * (x - self.cathode_lp[ch]);
            let hp = x - self.cathode_lp[ch];
            x * (1.0 - 0.32 * fk_boost) + hp * (0.45 * fk_boost)
        } else {
            x
        };
        // Positive grid-to-cathode current charges coupling cap Cc, pulling quiescent bias negative
        // (dynamic tube compression + blocking envelope on hot pick attacks & cranked Gain).
        let v_raw = (xin * in_gain) / rail;
        let pos_grid = (v_raw + asym_bias - 0.12).max(0.0);
        if pos_grid > self.grid_bias[ch] {
            self.grid_bias[ch] += 0.016 * (pos_grid - self.grid_bias[ch]);
        } else {
            self.grid_bias[ch] *= 0.9996;
        }
        self.grid_bias[ch] = flush_subnormal(self.grid_bias[ch].min(1.8));
        let v = v_raw + asym_bias - 0.42 * self.grid_bias[ch];
        // Grid conduction compresses positive peaks tightly (~0.84 rail); plate cutoff curves smoothly negative.
        let nl = if v >= 0.0 {
            let g_comp = v / (1.0 + 0.35 * v);
            fast_tanh_wb(g_comp * 1.48) * 0.84
        } else {
            fast_tanh_wb(v * 0.86) * 1.05
        };
        let plate = (nl - 0.12 * asym_bias) * rail;
        self.miller_lp[ch] += miller_alpha * (plate - self.miller_lp[ch]);
        self.coup_lp[ch] += coup_alpha * (self.miller_lp[ch] - self.coup_lp[ch]);
        flush_subnormal(self.miller_lp[ch] - self.coup_lp[ch])
    }
}

/// DC-coupled 12AX7 cathode follower (`R_k = 56k` Chime / `100k` Stack & Lead) before passive tone stacks.
#[derive(Debug, Clone, Copy)]
pub struct CathodeFollowerStage {
    pub lp: [f32; 2],
}

impl CathodeFollowerStage {
    pub const fn zeroed() -> Self {
        Self { lp: [0.0; 2] }
    }

    #[inline(always)]
    pub fn process(&mut self, ch: usize, x: f32, softness: f32) -> f32 {
        self.lp[ch] += 0.22 * (x - self.lp[ch]);
        // Unity-ish cathode follower buffer with smooth asymmetrical positive compression
        let v = x + 0.06 * softness * self.lp[ch];
        if v > 0.65 {
            0.65 + fast_tanh_wb((v - 0.65) * (0.85 + 0.3 * softness)) * 0.45
        } else if v < -0.90 {
            -0.90 + fast_tanh_wb((v + 0.90) * 0.85) * 0.35
        } else {
            v
        }
    }
}

/// Passive RC tone-stack topologies corresponding directly to the schematic amps.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToneStackKind {
    CaliScoop = 0, // Rs=100k, C1=250p, C2=100n, C3=47n, T=250k, B=250k, M=10k (deep ~500 Hz scoop)
    BritChime = 1, // Rs=100k, C1=50p, C2=22n, C3=22n, T=1M, B=1M + interactive chime
    BritStack = 2, // Rs=33k, C1=470p, C2=22n, C3=22n, T=250k, B=1M, M=25k (~700 Hz roar)
    CitrusBax = 3, // Passive James/Baxandall 2-band shelving (1M B/T, flat/woody mids)
    SoloLead = 4,  // Rs=47k, C1=470p, C2=22n, C3=22n, T=500k, B=1M, M=25k (tight high-gain)
}

#[derive(Debug, Clone, Copy)]
pub struct PassiveToneStack {
    pub lp_low: [f32; 2],
    pub lp_mid: [f32; 2],
    pub lp_hi: [f32; 2],
}

impl PassiveToneStack {
    pub const fn zeroed() -> Self {
        Self {
            lp_low: [0.0; 2],
            lp_mid: [0.0; 2],
            lp_hi: [0.0; 2],
        }
    }

    #[inline(always)]
    pub fn process(
        &mut self,
        kind: ToneStackKind,
        ch: usize,
        x: f32,
        fs: f32,
        bass_0_100: f32,
        mid_0_100: f32,
        treble_0_100: f32,
    ) -> f32 {
        let b = (bass_0_100.clamp(0.0, 100.0) * 0.01).powf_approx(1.2);
        let m = mid_0_100.clamp(0.0, 100.0) * 0.01;
        let t = treble_0_100.clamp(0.0, 100.0) * 0.01;

        let (f_lo, f_mid, f_hi, g_lo, g_mid, g_hi, makeup) = match kind {
            ToneStackKind::CaliScoop => (
                125.0,
                500.0,
                2200.0,
                0.35 + b * 0.95,
                0.14 + m * 0.72, // mid-scoop TMB response
                0.28 + t * 1.18,
                1.05,
            ),
            ToneStackKind::BritChime => (
                145.0,
                650.0,
                2900.0,
                0.30 + b * 1.05 - t * 0.14, // interactive chime treble/bass coupling
                0.38 + m * 0.58,
                0.30 + t * 1.25 - b * 0.10,
                0.98,
            ),
            ToneStackKind::BritStack => (
                135.0,
                720.0,
                2350.0,
                0.36 + b * 0.92,
                0.42 + m * 1.08, // focused 720 Hz midrange bark
                0.32 + t * 1.12,
                0.90,
            ),
            ToneStackKind::CitrusBax => (
                110.0,
                560.0,
                1850.0,
                0.38 + b * 1.15,
                0.68 + m * 0.55, // thick un-scooped Baxandall midrange
                0.34 + t * 0.92,
                0.92,
            ),
            ToneStackKind::SoloLead => (
                120.0,
                620.0,
                2500.0,
                0.34 + b * 0.95,
                0.40 + m * 1.02,
                0.34 + t * 1.18,
                0.88,
            ),
        };

        let a_lo = one_pole_alpha_fast(f_lo, fs);
        let a_mid = one_pole_alpha_fast(f_mid, fs);
        let a_hi = one_pole_alpha_fast(f_hi, fs);

        self.lp_low[ch] += a_lo * (x - self.lp_low[ch]);
        self.lp_mid[ch] += a_mid * (x - self.lp_mid[ch]);
        self.lp_hi[ch] += a_hi * (x - self.lp_hi[ch]);

        let band_lo = self.lp_low[ch];
        let band_mid = self.lp_mid[ch] - self.lp_low[ch];
        let band_pres_hi = x - self.lp_hi[ch];
        let band_upper_mid = self.lp_hi[ch] - self.lp_mid[ch];

        flush_subnormal(
            (band_lo * g_lo + band_mid * g_mid + band_upper_mid * (0.45 * g_mid + 0.55 * g_hi) + band_pres_hi * g_hi)
                * makeup,
        )
    }
}

/// Output power stage + phase inverter + dynamic B+ sag + NFB Presence / Depth / Tone Cut.
#[derive(Debug, Clone, Copy)]
pub struct PowerAmpStage {
    pub sag_env: [f32; 2],
    pub nfb_lp: [f32; 2],
    pub tone_cut_lp: [f32; 2],
    pub depth_lp: [f32; 2],
    pub ot_lp: [f32; 2],
}

impl PowerAmpStage {
    pub const fn zeroed() -> Self {
        Self {
            sag_env: [0.0; 2],
            nfb_lp: [0.0; 2],
            tone_cut_lp: [0.0; 2],
            depth_lp: [0.0; 2],
            ot_lp: [0.0; 2],
        }
    }

    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    pub fn process(
        &mut self,
        amp: BuiltinAmpId,
        ch: usize,
        x: f32,
        fs: f32,
        master_0_100: f32,
        pres_0_100: f32,
    ) -> f32 {
        let master = (master_0_100.clamp(0.0, 100.0) / 50.0).clamp(0.0, 2.0);
        if master <= 0.005 {
            return 0.0;
        }
        let pres_norm = pres_0_100.clamp(0.0, 100.0) * 0.01 - 0.5; // -0.5 .. +0.5

        let (sag_amt, sag_dec, pi_drive, push_hard, nfb_amount, tx_amt, tone_cut_fc, depth_boost, has_nfb_pres) =
            match amp {
                BuiltinAmpId::CaliDoubleClean => (0.11, 0.9996, 0.66, 0.80, 0.50, 0.11, 16_000.0, 0.0, true),
                BuiltinAmpId::BritChime30 => (0.58, 0.9993, 1.35, 1.25, 0.0, 0.42, (11_000.0 - (pres_0_100.clamp(0.0, 100.0) * 0.01) * 9800.0).clamp(1100.0, 11_000.0), 0.0, false),
                BuiltinAmpId::BritStack800 => (0.36, 0.9994, 1.32, 1.35, 0.30, 0.38, 9500.0, 0.08, true),
                BuiltinAmpId::CitrusRoar120 => (0.54, 0.9993, 1.28, 1.28, 0.25, 0.46, 5600.0, 0.14, true),
                BuiltinAmpId::SoloLead100 => (0.24, 0.9995, 1.40, 1.30, 0.35, 0.28, 8800.0, 0.22, true),
                BuiltinAmpId::DualTreadCh1 => (0.18, 0.9994, 0.88, 1.00, 0.40, 0.20, 12_500.0, 0.0, true),
                BuiltinAmpId::DualTreadCh2 => (0.38, 0.9994, 1.38, 1.25, 0.25, 0.26, 5800.0, 0.12, true),
                BuiltinAmpId::DualTreadCh3 => (0.20, 0.9992, 1.56, 1.32, 0.00, 0.22, 8200.0, 0.18, false),
                BuiltinAmpId::BritDom30 => (0.42, 0.9993, 1.18, 1.10, 0.08, 0.34, (11_800.0 - (pres_0_100.clamp(0.0, 100.0) * 0.01) * 9200.0).clamp(1400.0, 11_800.0), 0.0, false),
                BuiltinAmpId::Tweed59 => (0.62, 0.9992, 1.22, 1.08, 0.24, 0.44, 10_800.0, 0.10, true),
                BuiltinAmpId::BritPlex68 => (0.42, 0.9994, 1.34, 1.30, 0.28, 0.40, 9800.0, 0.10, true),
                BuiltinAmpId::UsHigh65 => (0.16, 0.9995, 1.48, 1.36, 0.42, 0.22, 8600.0, 0.24, true),
                BuiltinAmpId::BoutiqueOds => (0.26, 0.9995, 1.05, 0.98, 0.38, 0.24, 10_500.0, 0.06, true),
                BuiltinAmpId::StudioBass15 => (0.22, 0.9995, 0.92, 0.86, 0.40, 0.30, 11_000.0, 0.26, true),
                BuiltinAmpId::TubeBass300 => (0.14, 0.9996, 0.98, 0.92, 0.44, 0.34, 12_000.0, 0.30, true),
                BuiltinAmpId::AcousticStudioPre => (0.00, 0.9996, 0.50, 0.30, 0.80, 0.00, 18_500.0, 0.0, false),
            };

        // B+ rectifier sag envelope
        let mag = x.abs();
        if mag > self.sag_env[ch] {
            self.sag_env[ch] += 0.020 * (mag - self.sag_env[ch]);
        } else {
            self.sag_env[ch] *= sag_dec;
        }
        let rail = (1.0 - sag_amt * 0.46 * self.sag_env[ch]).clamp(0.48, 1.0);

        // Phase inverter -> push-pull power tube pair
        let driven = x * (0.45 + 0.85 * master) * pi_drive / rail;
        // Subtle even-harmonic asymmetry from real LTP / Cathodyne imbalance + odd-harmonic crossover compression
        let push = if driven >= 0.0 {
            fast_tanh_wb(driven * push_hard)
        } else {
            fast_tanh_wb(driven * (push_hard * 0.94)) * 1.03
        };
        let pwr = push * rail;

        // Global NFB loop + Presence shelf (skipped on non-NFB amps like Chim30 & TrdCh3 Modern)
        let with_pres = if has_nfb_pres {
            self.nfb_lp[ch] += one_pole_alpha_fast(1900.0, fs) * (pwr - self.nfb_lp[ch]);
            let pres_hi = pwr - self.nfb_lp[ch];
            pwr + pres_hi * (pres_norm * (0.65 - 0.35 * nfb_amount))
        } else {
            pwr
        };

        let with_depth = if depth_boost > 0.0 {
            self.depth_lp[ch] += one_pole_alpha_fast(72.0, fs) * (with_pres - self.depth_lp[ch]);
            with_pres + self.depth_lp[ch] * depth_boost
        } else {
            with_pres
        };

        // Post-PI Tone Cut (critical for Brit Chime treble control & Citrus 120 HF roll-off)
        self.tone_cut_lp[ch] += one_pole_alpha_fast(tone_cut_fc, fs) * (with_depth - self.tone_cut_lp[ch]);
        let cut = self.tone_cut_lp[ch];

        // Output transformer core magnetic hysteresis saturation (warm LF push)
        self.ot_lp[ch] += 0.085 * (cut - self.ot_lp[ch]);
        let ot = cut * (1.0 - 0.22 * tx_amt)
            + fast_tanh_wb(self.ot_lp[ch] * (1.0 + 2.4 * tx_amt)) * (0.42 * tx_amt);
        flush_subnormal(ot * (0.58 + 0.55 * master))
    }
}

#[inline(always)]
pub(crate) fn flush_subnormal(x: f32) -> f32 {
    #[cfg(target_os = "none")]
    {
        // Cortex-M7F runs with hardware FPSCR.FZ=1 and DN=1 enabled in Reset/firmware_main.
        x
    }
    #[cfg(not(target_os = "none"))]
    {
        if !x.is_finite() || x.abs() < 1e-20 { 0.0 } else { x }
    }
}

trait ApproxPow {
    fn powf_approx(self, exp: f32) -> f32;
}

impl ApproxPow for f32 {
    #[inline(always)]
    fn powf_approx(self, exp: f32) -> f32 {
        let x = self.clamp(0.0, 1.0);
        if (exp - 1.2).abs() < 0.05 {
            x * (0.68 + 0.32 * x)
        } else {
            x
        }
    }
}

// ============================================================================
// WhiteboxEngine (supports both Custom `WhiteboxSpec` AND 5 Built-In Amps)
// ============================================================================

/// Single-channel state for a 12AX7 triode gain stage with 1st-order ADAA & unity-lows cathode bypass shelf.
#[derive(Debug, Clone, Copy)]
pub struct TriodeChState {
    pub cathode_lp: f32,
    pub coup_lp: f32,
    pub miller_lp: f32,
    pub grid_bias: f32,
    pub adaa_prev_u: f32,
    pub adaa_prev_f1: f32,
}

/// Precomputed asymmetric ADAA1 reciprocals/squares hoisted outside 64-sample triode loops.
#[derive(Debug, Clone, Copy)]
pub struct TriodeAsym {
    pub inv_pos: f32,
    pub pos2: f32,
    pub inv_neg: f32,
    pub neg2: f32,
}

impl TriodeAsym {
    #[inline(always)]
    pub fn from_bias(asym_bias: f32) -> Self {
        let pos_cap = (0.86 - 0.48 * asym_bias).clamp(0.40, 0.92);
        let neg_cap = 1.08 + 0.18 * asym_bias;
        Self {
            inv_pos: 1.0 / pos_cap,
            pos2: pos_cap * pos_cap,
            inv_neg: 1.0 / neg_cap,
            neg2: neg_cap * neg_cap,
        }
    }
}

/// Hoisted block-rate configuration for `PowerAmpChState::process_power_stage_block`.
#[derive(Debug, Clone, Copy)]
pub struct PowerStageBlockCfg {
    pub pwr_drive: f32,
    pub pc: PowerStagePrecomp,
    pub bias_asym: f32,
    pub sag_amt: f32,
    pub sag_atk: f32,
    pub sag_dec: f32,
    pub variac_scale: f32,
    pub a_nfb: f32,
    pub pres_g: f32,
    pub a_depth: f32,
    pub depth_boost: f32,
    pub a_cut: f32,
    pub ot_sat: f32,
    pub a_ot_hpf: f32,
    pub a_ot_lpf: f32,
}

/// Precomputed power-stage ADAA1 & output-transformer scale reciprocals hoisted outside 64-sample loops.
#[derive(Debug, Clone, Copy)]
pub struct PowerStagePrecomp {
    pub push_hard: f32,
    pub inv_pos: f32,
    pub pos2: f32,
    pub inv_neg: f32,
    pub neg2: f32,
    pub ot_in_scale: f32,
    pub inv_ot_scale: f32,
}

impl PowerStagePrecomp {
    #[inline(always)]
    pub fn new(push_hard: f32, ot_sat: f32) -> Self {
        let ph = push_hard.max(0.35);
        let inv_h = 1.0 / ph;
        let neg_cap = inv_h * 1.07;
        let ot_in_scale = 0.85 + 0.75 * ot_sat;
        Self {
            push_hard,
            inv_pos: ph,
            pos2: inv_h * inv_h,
            inv_neg: ph * (1.0 / 1.07),
            neg2: neg_cap * neg_cap,
            ot_in_scale,
            inv_ot_scale: 1.0 / ot_in_scale,
        }
    }
}

impl TriodeChState {
    pub const fn zeroed() -> Self {
        Self {
            cathode_lp: 0.0,
            coup_lp: 0.0,
            miller_lp: 0.0,
            grid_bias: 0.0,
            adaa_prev_u: 0.0,
            adaa_prev_f1: 0.0,
        }
    }

    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    pub fn process_fast(
        &mut self,
        x: f32,
        in_gain: f32,
        inv_rail: f32,
        rail: f32,
        fk_alpha: f32,
        fk_boost: f32,
        coup_alpha: f32,
        miller_alpha: f32,
        asym_bias: f32,
    ) -> f32 {
        self.process_fast_precomp(
            x,
            in_gain,
            inv_rail,
            rail,
            fk_alpha,
            fk_boost,
            coup_alpha,
            miller_alpha,
            TriodeAsym::from_bias(asym_bias),
        )
    }

    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    pub fn process_fast_precomp(
        &mut self,
        x: f32,
        in_gain: f32,
        inv_rail: f32,
        rail: f32,
        fk_alpha: f32,
        fk_boost: f32,
        coup_alpha: f32,
        miller_alpha: f32,
        asym: TriodeAsym,
    ) -> f32 {
        // Authentic cathode-bypass shelf: preserves 1.0x fundamental low-end weight below f_k = 1/(2*pi*Rk*Ck)
        // while boosting upper frequencies above f_k (zero artificial low-end stripping!).
        let xin = if fk_boost > 0.0 {
            self.cathode_lp += fk_alpha * (x - self.cathode_lp);
            let hp = x - self.cathode_lp;
            x + hp * (0.55 * fk_boost)
        } else {
            x
        };
        let v_raw = (xin * in_gain) * inv_rail;
        let pos_grid = (v_raw - 0.55).max(0.0);
        if pos_grid > self.grid_bias {
            self.grid_bias += 0.014 * (pos_grid - self.grid_bias);
        } else {
            self.grid_bias *= 0.9994;
        }
        self.grid_bias = flush_subnormal(self.grid_bias.min(1.6));
        let v = v_raw - 0.14 * self.grid_bias;
        // C2-continuous 1st-order ADAA asymmetric 12AX7 transfer (zero hard clamp corners, anti-aliased harmonics).
        let nl = adaa1_asym_precomp(
            v,
            asym.inv_pos,
            asym.pos2,
            asym.inv_neg,
            asym.neg2,
            &mut self.adaa_prev_u,
            &mut self.adaa_prev_f1,
        );
        let plate = nl * rail;
        self.miller_lp += miller_alpha * (plate - self.miller_lp);
        self.coup_lp += coup_alpha * (self.miller_lp - self.coup_lp);
        flush_subnormal(self.miller_lp - self.coup_lp)
    }

    /// Zero-spill ITCM block pass for a single pre-sanitized 12AX7 triode gain stage.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    pub fn process_block_precomp(
        &mut self,
        buf: &mut [f32],
        in_gain: f32,
        inv_rail: f32,
        rail: f32,
        fk_alpha: f32,
        fk_boost: f32,
        coup_alpha: f32,
        miller_alpha: f32,
        asym: TriodeAsym,
        track_peak: bool,
    ) -> f32 {
        let mut cath = self.cathode_lp;
        let mut coup = self.coup_lp;
        let mut mil = self.miller_lp;
        let mut gb = self.grid_bias;
        let mut pu = self.adaa_prev_u;
        let mut pf1 = self.adaa_prev_f1;
        let use_fk = fk_boost > 0.0;
        let fk_k = 0.55 * fk_boost;
        let mut pk = 0.0f32;

        for s in buf.iter_mut() {
            let x = *s;
            let xin = if use_fk {
                cath += fk_alpha * (x - cath);
                x + (x - cath) * fk_k
            } else {
                x
            };
            let v_raw = (xin * in_gain) * inv_rail;
            let pos_grid = if v_raw > 0.55 { v_raw - 0.55 } else { 0.0 };
            if pos_grid > gb {
                gb += 0.014 * (pos_grid - gb);
            } else {
                gb *= 0.9994;
            }
            if gb > 1.6 {
                gb = 1.6;
            }
            let v = v_raw - 0.14 * gb;
            let nl = adaa1_asym_precomp_finite(
                v,
                asym.inv_pos,
                asym.pos2,
                asym.inv_neg,
                asym.neg2,
                &mut pu,
                &mut pf1,
            );
            let plate = nl * rail;
            mil += miller_alpha * (plate - mil);
            coup += coup_alpha * (mil - coup);
            let y = flush_subnormal(mil - coup);
            if track_peak {
                let a = y.abs();
                if a > pk {
                    pk = a;
                }
            }
            *s = y;
        }
        self.cathode_lp = cath;
        self.coup_lp = coup;
        self.miller_lp = mil;
        self.grid_bias = flush_subnormal(gb);
        self.adaa_prev_u = pu;
        self.adaa_prev_f1 = pf1;
        pk
    }
}

/// Single-channel passive RC tone-stack filter states.
#[derive(Debug, Clone, Copy)]
pub struct ToneStackChState {
    pub lp_low: f32,
    pub lp_mid: f32,
    pub lp_hi: f32,
}

impl ToneStackChState {
    pub const fn zeroed() -> Self {
        Self {
            lp_low: 0.0,
            lp_mid: 0.0,
            lp_hi: 0.0,
        }
    }

    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    pub fn process_fast(
        &mut self,
        x: f32,
        a_lo: f32,
        a_mid: f32,
        a_hi: f32,
        g_lo: f32,
        g_mid: f32,
        g_hi: f32,
        makeup: f32,
    ) -> f32 {
        self.lp_low += a_lo * (x - self.lp_low);
        self.lp_mid += a_mid * (x - self.lp_mid);
        self.lp_hi += a_hi * (x - self.lp_hi);
        let band_lo = self.lp_low;
        let band_mid = self.lp_mid - self.lp_low;
        let band_upper_mid = self.lp_hi - self.lp_mid;
        let band_pres_hi = x - self.lp_hi;
        flush_subnormal(
            (band_lo * g_lo
                + band_mid * g_mid
                + band_upper_mid * (0.45 * g_mid + 0.55 * g_hi)
                + band_pres_hi * g_hi)
                * makeup,
        )
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    pub fn process_block_fast(
        &mut self,
        buf: &mut [f32],
        a_lo: f32,
        a_mid: f32,
        a_hi: f32,
        g_lo: f32,
        g_mid: f32,
        g_hi: f32,
        makeup: f32,
    ) {
        let mut lp_lo = self.lp_low;
        let mut lp_mid = self.lp_mid;
        let mut lp_hi = self.lp_hi;
        let g_um = 0.45 * g_mid + 0.55 * g_hi;
        for s in buf.iter_mut() {
            let x = *s;
            lp_lo += a_lo * (x - lp_lo);
            lp_mid += a_mid * (x - lp_mid);
            lp_hi += a_hi * (x - lp_hi);
            let y = (lp_lo * g_lo
                + (lp_mid - lp_lo) * g_mid
                + (lp_hi - lp_mid) * g_um
                + (x - lp_hi) * g_hi)
                * makeup;
            *s = flush_subnormal(y);
        }
        self.lp_low = lp_lo;
        self.lp_mid = lp_mid;
        self.lp_hi = lp_hi;
    }
}

/// Single-channel power stage + dual-TC B+ sag + OT magnetic hysteresis + Reactive Speaker Load.
#[derive(Debug, Clone, Copy)]
pub struct PowerAmpChState {
    pub sag_env: f32,
    pub sag_cap: f32,
    pub nfb_lp: f32,
    pub tone_cut_lp: f32,
    pub depth_lp: f32,
    pub ot_hpf: f32,
    pub ot_lp: f32,
    pub ot_lpf: f32,
    pub pwr_u: f32,
    pub pwr_f1: f32,
    pub ot_u: f32,
    pub ot_f1: f32,
    pub reactive: ReactiveLoadState,
}

impl PowerAmpChState {
    pub const fn zeroed() -> Self {
        Self {
            sag_env: 0.0,
            sag_cap: 0.0,
            nfb_lp: 0.0,
            tone_cut_lp: 0.0,
            depth_lp: 0.0,
            ot_hpf: 0.0,
            ot_lp: 0.0,
            ot_lpf: 0.0,
            pwr_u: 0.0,
            pwr_f1: 0.0,
            ot_u: 0.0,
            ot_f1: 0.0,
            reactive: ReactiveLoadState::zeroed(),
        }
    }

    /// Runs push-pull power tubes (ADAA1) -> NFB Presence/Depth -> Post-PI Tone Cut ->
    /// Output Transformer (45 Hz HPF + LF-integrated core hysteresis + 12 kHz leakage LPF) ->
    /// Reactive Speaker Impedance Load (`ReactiveLoadState`).
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    pub fn process_power_stage_no_reactive(
        &mut self,
        x_in: f32,
        pwr_drive: f32,
        pc: PowerStagePrecomp,
        bias_asym: f32,
        sag_amt: f32,
        sag_atk: f32,
        sag_dec: f32,
        variac_scale: f32,
        a_nfb: f32,
        pres_g: f32,
        a_depth: f32,
        depth_boost: f32,
        a_cut: f32,
        ot_sat: f32,
        a_ot_hpf: f32,
        a_ot_lpf: f32,
    ) -> (f32, f32) {
        // Dual-time-constant B+ power-supply sag (fast rectifier drop + slow filter-cap droop).
        let cur_draw = (x_in * pwr_drive).abs().min(4.0);
        if cur_draw > self.sag_env {
            self.sag_env += sag_atk * (cur_draw - self.sag_env);
        } else {
            self.sag_env *= sag_dec;
        }
        self.sag_cap += 0.0018 * (self.sag_env - self.sag_cap);
        let total_sag = 0.55 * self.sag_env + 0.45 * self.sag_cap;
        let rail = ((1.0 - sag_amt * 0.34 * total_sag) * variac_scale).clamp(0.42, 1.0);

        let inv_rail = if total_sag < 1.0e-4 && (variac_scale - 1.0).abs() < 1.0e-5 {
            1.0
        } else {
            1.0 / rail
        };
        let driven = (x_in * pwr_drive) * inv_rail + bias_asym;
        let push = adaa1_asym_precomp(
            driven,
            pc.inv_pos,
            pc.pos2,
            pc.inv_neg,
            pc.neg2,
            &mut self.pwr_u,
            &mut self.pwr_f1,
        ) * pc.push_hard
            - 0.45 * bias_asym;
        let pwr = push * rail;

        let with_pres = if pres_g.abs() > 1e-4 {
            self.nfb_lp += a_nfb * (pwr - self.nfb_lp);
            pwr + (pwr - self.nfb_lp) * pres_g
        } else {
            pwr
        };
        let with_depth = if depth_boost > 1e-4 {
            self.depth_lp += a_depth * (with_pres - self.depth_lp);
            with_pres + self.depth_lp * depth_boost
        } else {
            with_pres
        };

        self.tone_cut_lp += a_cut * (with_depth - self.tone_cut_lp);
        let cut = self.tone_cut_lp;

        // Output transformer primary inductance (~45 Hz HPF) + LF-weighted 1/f magnetic core flux hysteresis
        // + leakage inductance (~11–13.5 kHz LPF).
        self.ot_hpf += a_ot_hpf * (cut - self.ot_hpf);
        let v_pri = cut - self.ot_hpf;
        self.ot_lp = flush_subnormal(self.ot_lp * 0.9935 + 0.0065 * v_pri);
        let flux_nl = self.ot_lp * (1.0 + 3.2 * ot_sat);
        let v_mag = v_pri + (0.48 * ot_sat) * flux_nl * flux_nl.abs().min(2.5);
        let ot_sat_out = adaa1_softclip(v_mag * pc.ot_in_scale, &mut self.ot_u, &mut self.ot_f1)
            * pc.inv_ot_scale;
        self.ot_lpf += a_ot_lpf * (ot_sat_out - self.ot_lpf);
        (self.ot_lpf, pwr)
    }

    /// Block-rate register-cached push-pull power stage + B+ sag + NFB Presence/Depth + OT hysteresis.
    /// Returns the peak raw power-tube output (`pk_pwr`) for stage metering.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    #[inline(never)]
    pub fn process_power_stage_block(
        &mut self,
        buf: &mut [f32],
        cfg: &PowerStageBlockCfg,
    ) -> f32 {
        let mut sag_env = self.sag_env;
        let mut sag_cap = self.sag_cap;
        let mut nfb_lp = self.nfb_lp;
        let mut tone_cut_lp = self.tone_cut_lp;
        let mut depth_lp = self.depth_lp;
        let mut ot_hpf = self.ot_hpf;
        let mut ot_lp = self.ot_lp;
        let mut ot_lpf = self.ot_lpf;
        let mut pwr_u = self.pwr_u;
        let mut pwr_f1 = self.pwr_f1;
        let mut ot_u = self.ot_u;
        let mut ot_f1 = self.ot_f1;

        let pwr_drive = cfg.pwr_drive;
        let pc = cfg.pc;
        let bias_asym = cfg.bias_asym;
        let bias_comp = 0.45 * bias_asym;
        let sag_k = cfg.sag_amt * 0.34;
        let sag_atk = cfg.sag_atk;
        let sag_dec = cfg.sag_dec;
        let variac_scale = cfg.variac_scale;
        let variac_unit = (variac_scale - 1.0).abs() < 1.0e-5;
        let a_nfb = cfg.a_nfb;
        let pres_g = cfg.pres_g;
        let use_pres = pres_g.abs() > 1e-4;
        let a_depth = cfg.a_depth;
        let depth_boost = cfg.depth_boost;
        let use_depth = depth_boost > 1e-4;
        let a_cut = cfg.a_cut;
        let ot_sat = cfg.ot_sat;
        let flux_k = 1.0 + 3.2 * ot_sat;
        let mag_k = 0.48 * ot_sat;
        let a_ot_hpf = cfg.a_ot_hpf;
        let a_ot_lpf = cfg.a_ot_lpf;

        let mut pk_pwr = 0.0f32;
        let init_sag = 0.55 * sag_env + 0.45 * sag_cap;
        let init_rail = ((1.0 - sag_k * init_sag) * variac_scale).clamp(0.42, 1.0);
        let mut inv_rail_nr = 1.0 / init_rail;
        for sample in buf.iter_mut() {
            let x_in = *sample;
            let pre_drive = x_in * pwr_drive;
            let cur_draw = pre_drive.abs().min(4.0);
            if cur_draw > sag_env {
                sag_env += sag_atk * (cur_draw - sag_env);
            } else {
                sag_env *= sag_dec;
            }
            sag_cap += 0.0018 * (sag_env - sag_cap);
            let total_sag = 0.55 * sag_env + 0.45 * sag_cap;
            let rail = ((1.0 - sag_k * total_sag) * variac_scale).clamp(0.42, 1.0);
            let inv_rail = if total_sag < 1.0e-4 && variac_unit {
                inv_rail_nr = 1.0;
                1.0
            } else {
                // 1-step Newton-Raphson (rail changes <0.1%/sample via B+ sag -> <1e-7 error, zero vdiv!)
                inv_rail_nr = inv_rail_nr * fma_f32(-rail, inv_rail_nr, 2.0);
                inv_rail_nr
            };
            let driven = pre_drive * inv_rail + bias_asym;
            let push = adaa1_asym_precomp_finite(
                driven,
                pc.inv_pos,
                pc.pos2,
                pc.inv_neg,
                pc.neg2,
                &mut pwr_u,
                &mut pwr_f1,
            ) * pc.push_hard
                - bias_comp;
            let pwr = push * rail;
            let pa = pwr.abs();
            if pa > pk_pwr {
                pk_pwr = pa;
            }

            let with_pres = if use_pres {
                nfb_lp += a_nfb * (pwr - nfb_lp);
                pwr + (pwr - nfb_lp) * pres_g
            } else {
                pwr
            };
            let with_depth = if use_depth {
                depth_lp += a_depth * (with_pres - depth_lp);
                with_pres + depth_lp * depth_boost
            } else {
                with_pres
            };
            tone_cut_lp += a_cut * (with_depth - tone_cut_lp);
            let cut = tone_cut_lp;
            ot_hpf += a_ot_hpf * (cut - ot_hpf);
            let v_pri = cut - ot_hpf;
            ot_lp = flush_subnormal(ot_lp * 0.9935 + 0.0065 * v_pri);
            let flux_nl = ot_lp * flux_k;
            let v_mag = v_pri + mag_k * flux_nl * flux_nl.abs().min(2.5);
            let ot_sat_out = adaa1_softclip(v_mag * pc.ot_in_scale, &mut ot_u, &mut ot_f1)
                * pc.inv_ot_scale;
            ot_lpf += a_ot_lpf * (ot_sat_out - ot_lpf);
            *sample = ot_lpf;
        }
        self.sag_env = sag_env;
        self.sag_cap = sag_cap;
        self.nfb_lp = nfb_lp;
        self.tone_cut_lp = tone_cut_lp;
        self.depth_lp = depth_lp;
        self.ot_hpf = ot_hpf;
        self.ot_lp = ot_lp;
        self.ot_lpf = ot_lpf;
        self.pwr_u = pwr_u;
        self.pwr_f1 = pwr_f1;
        self.ot_u = ot_u;
        self.ot_f1 = ot_f1;
        pk_pwr
    }

    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    pub fn process_power_stage(
        &mut self,
        x_in: f32,
        pwr_drive: f32,
        pc: PowerStagePrecomp,
        bias_asym: f32,
        sag_amt: f32,
        sag_atk: f32,
        sag_dec: f32,
        variac_scale: f32,
        a_nfb: f32,
        pres_g: f32,
        a_depth: f32,
        depth_boost: f32,
        a_cut: f32,
        ot_sat: f32,
        a_ot_hpf: f32,
        a_ot_lpf: f32,
        master_g: f32,
    ) -> (f32, f32) {
        let (ot_lpf, pwr) = self.process_power_stage_no_reactive(
            x_in,
            pwr_drive,
            pc,
            bias_asym,
            sag_amt,
            sag_atk,
            sag_dec,
            variac_scale,
            a_nfb,
            pres_g,
            a_depth,
            depth_boost,
            a_cut,
            ot_sat,
            a_ot_hpf,
            a_ot_lpf,
        );
        // Coupled reactive speaker impedance load (pentode/beam-tetrode current source driving Z_spk(f)).
        let loaded = self.reactive.process(ot_lpf);
        // Unity -18 dBFS reference calibration after ADAA1 + OT flux + reactive load.
        (flush_subnormal(loaded * master_g * 1.58), pwr)
    }
}

/// Selectable tube power-amp & output-transformer voicings for the NAM A2-Lite block.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerTubeVoice {
    Off = 0,
    Tube6L6 = 1,
    TubeEl34 = 2,
    TubeEl84 = 3,
    TubeKt88 = 4,
}

impl PowerTubeVoice {
    #[inline]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Tube6L6,
            2 => Self::TubeEl34,
            3 => Self::TubeEl84,
            4 => Self::TubeKt88,
            _ => Self::Off,
        }
    }
}

/// Complete Tube Power Amp + Output Transformer + Reactive Speaker Impedance Load processor
/// used as the optional post-NAM power stage (`6L6 | EL34 | EL84 | KT88`).
#[derive(Debug, Clone, Copy)]
pub struct PowerAmpTransformer {
    pub pi_hpf: f32,
    pub stage: PowerAmpChState,
    cached_key: u32,
    a_pi_hpf: f32,
    a_nfb: f32,
    a_depth: f32,
    a_cut: f32,
    a_ot_hpf: f32,
    a_ot_lpf: f32,
}

impl PowerAmpTransformer {
    pub const fn zeroed() -> Self {
        Self {
            pi_hpf: 0.0,
            stage: PowerAmpChState::zeroed(),
            cached_key: 0xFFFF_FFFF,
            a_pi_hpf: 0.0,
            a_nfb: 0.0,
            a_depth: 0.0,
            a_cut: 0.0,
            a_ot_hpf: 0.0,
            a_ot_lpf: 0.0,
        }
    }

    pub fn clear(&mut self) {
        self.pi_hpf = 0.0;
        self.stage = PowerAmpChState::zeroed();
        self.cached_key = 0xFFFF_FFFF;
    }

    /// Processes a single sample through PI coupling, push-pull ADAA1 power tubes with B+ sag,
    /// NFB Presence/Resonance, Output Transformer saturation/ultrasonic roll-off, and reactive speaker load.
    #[inline]
    pub fn process_sample(
        &mut self,
        x_in: f32,
        voice: PowerTubeVoice,
        presence: f32,
        resonance: f32,
        drive_boost: f32,
        fs: f32,
    ) -> f32 {
        if voice == PowerTubeVoice::Off {
            return x_in;
        }
        let (load, nfb_damp, pi_fc, push_hard, bias_asym, sag_amt, sag_atk, sag_dec, ot_sat, ot_hpf_fc, ot_lpf_fc, cut_fc, nfb_fc, depth_fc, base_drive) = match voice {
            PowerTubeVoice::Tube6L6 => (
                ReactiveCabLoad::Oversized_4x12,
                0.72f32,
                34.0f32,
                1.22f32,
                0.05f32,
                0.22f32,
                0.015f32,
                0.9965f32,
                0.20f32,
                40.0f32,
                16_000.0f32,
                16_500.0f32,
                1_900.0f32,
                95.0f32,
                1.18f32,
            ),
            PowerTubeVoice::TubeEl34 => (
                ReactiveCabLoad::BritVCone_4x12,
                0.55,
                42.0,
                1.08,
                0.09,
                0.28,
                0.018,
                0.9962,
                0.30,
                45.0,
                15_200.0,
                15_500.0,
                2_150.0,
                105.0,
                1.22,
            ),
            PowerTubeVoice::TubeEl84 => (
                ReactiveCabLoad::OpenBack_2x12,
                0.14,
                48.0,
                0.95,
                0.13,
                0.36,
                0.022,
                0.9958,
                0.34,
                50.0,
                14_800.0,
                14_800.0,
                2_500.0,
                112.0,
                1.28,
            ),
            PowerTubeVoice::TubeKt88 => (
                ReactiveCabLoad::GreenCone_4x12,
                0.84,
                28.0,
                1.38,
                0.03,
                0.14,
                0.012,
                0.9972,
                0.15,
                34.0,
                16_800.0,
                17_500.0,
                1_850.0,
                88.0,
                1.12,
            ),
            PowerTubeVoice::Off => return x_in,
        };

        let pres_clamped = if presence.is_finite() { presence.clamp(0.0, 10.0) } else { 5.0 };
        let res_clamped = if resonance.is_finite() { resonance.clamp(0.0, 10.0) } else { 5.0 };
        let pres_q = (pres_clamped * 10.0 + 0.5) as u32;
        let fs_q = if fs < 46_000.0 { 0u32 } else { 1u32 };
        let key = ((voice as u32) << 16) | (pres_q << 4) | fs_q;
        if self.cached_key != key {
            self.cached_key = key;
            let sr = fs.max(44_100.0);
            self.a_pi_hpf = one_pole_alpha_fast(pi_fc, sr);
            self.a_nfb = one_pole_alpha_fast(nfb_fc, sr);
            self.a_depth = one_pole_alpha_fast(depth_fc, sr);
            self.a_cut = one_pole_alpha_fast(cut_fc, sr);
            self.a_ot_hpf = one_pole_alpha_fast(ot_hpf_fc, sr);
            self.a_ot_lpf = one_pole_alpha_fast(ot_lpf_fc, sr);
            let pres_norm = (pres_clamped - 5.0) * 0.1; // -0.5 .. +0.5
            self.stage.reactive.configure(load, nfb_damp, pres_norm, sr);
        }

        // Phase inverter coupling HPF keeps sub-bass intermodulation tight before push-pull tubes.
        self.pi_hpf = flush_subnormal(self.pi_hpf + self.a_pi_hpf * (x_in - self.pi_hpf));
        let pi_sig = x_in - self.pi_hpf;

        let pres_delta = (pres_clamped - 5.0) * 0.2; // -1.0 .. +1.0
        let pres_g = (pres_delta * 0.65).max(-0.42);
        let depth_boost = ((res_clamped - 2.0) * 0.075).max(0.0);
        let pwr_drive = base_drive * drive_boost.clamp(0.5, 2.5);
        // Small-signal 1 kHz unity calibration (cancels pwr_drive and 1.58 whitebox trim).
        let master_g = 1.0 / (pwr_drive * 1.58);

        let pwr_pc = PowerStagePrecomp::new(push_hard, ot_sat);
        let (out, _raw_pwr) = self.stage.process_power_stage(
            pi_sig,
            pwr_drive,
            pwr_pc,
            bias_asym,
            sag_amt,
            sag_atk,
            sag_dec,
            1.0,
            self.a_nfb,
            pres_g,
            self.a_depth,
            depth_boost,
            self.a_cut,
            ot_sat,
            self.a_ot_hpf,
            self.a_ot_lpf,
            master_g,
        );
        out
    }
}

/// Per-channel state for a built-in schematic amp bank (isolated L vs R, and Bank 0 vs Bank 1).
#[derive(Debug, Clone, Copy)]
pub struct BuiltinAmpChState {
    pub pre: [TriodeChState; 4],
    pub cf_lp: f32,
    pub cf_u: f32,
    pub cf_f1: f32,
    pub tmb: ToneStackChState,
    pub power: PowerAmpChState,
    pub os2: Halfband2xState,
    pub os4: Halfband2xState,
    pub in_hpf: f32,
    pub bright_lp: f32,
    pub peaker_lp: f32,
    pub boost_hpf: f32,
    pub prev_os: f32,
    pub dc_x: f32,
    pub dc_y: f32,
    pub active_id: u8,
}

impl BuiltinAmpChState {
    pub const fn zeroed() -> Self {
        Self {
            pre: [TriodeChState::zeroed(); 4],
            cf_lp: 0.0,
            cf_u: 0.0,
            cf_f1: 0.0,
            tmb: ToneStackChState::zeroed(),
            power: PowerAmpChState::zeroed(),
            os2: Halfband2xState::zeroed(),
            os4: Halfband2xState::zeroed(),
            in_hpf: 0.0,
            bright_lp: 0.0,
            peaker_lp: 0.0,
            boost_hpf: 0.0,
            prev_os: 0.0,
            dc_x: 0.0,
            dc_y: 0.0,
            active_id: 255,
        }
    }

    pub fn clear_state(&mut self) {
        self.pre = [TriodeChState::zeroed(); 4];
        self.cf_lp = 0.0;
        self.cf_u = 0.0;
        self.cf_f1 = 0.0;
        self.tmb = ToneStackChState::zeroed();
        self.power = PowerAmpChState::zeroed();
        self.os2 = Halfband2xState::zeroed();
        self.os4 = Halfband2xState::zeroed();
        self.in_hpf = 0.0;
        self.bright_lp = 0.0;
        self.peaker_lp = 0.0;
        self.boost_hpf = 0.0;
        self.prev_os = 0.0;
        self.dc_x = 0.0;
        self.dc_y = 0.0;
    }

    /// DC-coupled 12AX7 Cathode Follower (`Rk = 100k`) with smooth ADAA1 grid-current compression.
    #[inline(always)]
    pub fn process_cf(&mut self, x: f32) -> f32 {
        self.cf_lp += 0.22 * (x - self.cf_lp);
        let v = x + 0.04 * self.cf_lp;
        adaa1_asym_precomp(
            v,
            1.0 / 0.88,
            0.88 * 0.88,
            1.0 / 1.18,
            1.18 * 1.18,
            &mut self.cf_u,
            &mut self.cf_f1,
        )
    }
}

/// Stereo pair of independent built-in amp channel states (`[L, R]`).
#[derive(Debug, Clone, Copy)]
pub struct BuiltinAmpBank {
    pub ch: [BuiltinAmpChState; 2],
}

impl BuiltinAmpBank {
    pub const fn zeroed() -> Self {
        Self {
            ch: [BuiltinAmpChState::zeroed(); 2],
        }
    }

    pub fn clear_state(&mut self) {
        self.ch[0].clear_state();
        self.ch[1].clear_state();
        self.ch[0].active_id = 255;
        self.ch[1].active_id = 255;
    }
}

/// Real-time stateful analog sub-circuit processor (zero-initialized `.bss`).
#[derive(Debug, Clone, Copy)]
pub struct WhiteboxEngine {
    pub spec: WhiteboxSpec,
    sample_rate: u32,
    hpf_alpha: f32,
    miller_alpha: f32,
    tone_low_alpha: f32,
    tone_hi_alpha: f32,
    sag_decay: f32,
    drive_lin: f32,
    bright_lin: f32,
    out_lin: f32,

    // Custom WhiteboxSpec state (stereo `[L, R]`)
    hpf_state: [f32; 2],
    bright_lp: [f32; 2],
    prev_pre: [f32; 2],
    inter_lp: [f32; 2],
    inter_lp2: [f32; 2],
    miller_state: [f32; 2],
    sag_env: [f32; 2],
    tx_state: [f32; 2],
    tone_low: [f32; 2],
    tone_hi: [f32; 2],
    dc_x: [f32; 2],
    dc_y: [f32; 2],
    wb_grid_bias: [f32; 2],

    // 3 independent stereo built-in amp banks so dual L/R amps (banks 0..1) and Amp Mix B (bank 2) never reset each other
    pub banks: [BuiltinAmpBank; 3],
    // Live stage peak instrumentation for `--audio-diag` (`StageDiag`)
    pub last_in_peak: f32,
    pub last_stage_peaks: [f32; 4],
    pub last_out_peak: f32,
}

#[derive(Clone, Copy)]
struct WhiteboxHoistedCoeffs {
    drive: f32,
    out_gain: f32,
    hard: f32,
    bias: f32,
    sag_amt: f32,
    bass_g: f32,
    mid_g: f32,
    treb_plus_pres_g: f32,
    mix: f32,
    dry_mix: f32,
    bright_gain: f32,
    tx_dry_wt: f32,
    tx_drive: f32,
    tx_wet_wt: f32,
    topo: WhiteboxTopology,
    routing_order: [u8; 4],
    mid_stack_split: bool,
}

impl WhiteboxEngine {
    pub const fn zeroed() -> Self {
        Self {
            spec: WhiteboxSpec::zeroed(),
            sample_rate: 0,
            hpf_alpha: 0.0,
            miller_alpha: 0.0,
            tone_low_alpha: 0.0,
            tone_hi_alpha: 0.0,
            sag_decay: 0.0,
            drive_lin: 0.0,
            bright_lin: 0.0,
            out_lin: 0.0,
            hpf_state: [0.0; 2],
            bright_lp: [0.0; 2],
            prev_pre: [0.0; 2],
            inter_lp: [0.0; 2],
            inter_lp2: [0.0; 2],
            miller_state: [0.0; 2],
            sag_env: [0.0; 2],
            tx_state: [0.0; 2],
            tone_low: [0.0; 2],
            tone_hi: [0.0; 2],
            dc_x: [0.0; 2],
            dc_y: [0.0; 2],
            wb_grid_bias: [0.0; 2],
            banks: [BuiltinAmpBank::zeroed(); 3],
            last_in_peak: 0.0,
            last_stage_peaks: [0.0; 4],
            last_out_peak: 0.0,
        }
    }

    pub fn clear_state(&mut self) {
        self.hpf_state = [0.0; 2];
        self.bright_lp = [0.0; 2];
        self.prev_pre = [0.0; 2];
        self.inter_lp = [0.0; 2];
        self.inter_lp2 = [0.0; 2];
        self.miller_state = [0.0; 2];
        self.sag_env = [0.0; 2];
        self.tx_state = [0.0; 2];
        self.tone_low = [0.0; 2];
        self.tone_hi = [0.0; 2];
        self.dc_x = [0.0; 2];
        self.dc_y = [0.0; 2];
        self.wb_grid_bias = [0.0; 2];
        self.banks[0].clear_state();
        self.banks[1].clear_state();
        self.banks[2].clear_state();
    }

    #[inline(always)]
    fn copy_ch0_to_ch1_state(&mut self) {
        self.hpf_state[1] = self.hpf_state[0];
        self.bright_lp[1] = self.bright_lp[0];
        self.prev_pre[1] = self.prev_pre[0];
        self.inter_lp[1] = self.inter_lp[0];
        self.inter_lp2[1] = self.inter_lp2[0];
        self.miller_state[1] = self.miller_state[0];
        self.sag_env[1] = self.sag_env[0];
        self.tx_state[1] = self.tx_state[0];
        self.tone_low[1] = self.tone_low[0];
        self.tone_hi[1] = self.tone_hi[0];
        self.dc_x[1] = self.dc_x[0];
        self.dc_y[1] = self.dc_y[0];
        self.wb_grid_bias[1] = self.wb_grid_bias[0];
    }

    pub fn load_spec(&mut self, spec: WhiteboxSpec) {
        self.spec = spec.clamped();
        let sr = if self.sample_rate == 44_100 { 44_100 } else { SAMPLE_RATE };
        self.recalc_coeffs(sr);
    }

    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        let sr = if sample_rate < 46_000 { 44_100 } else { 48_000 };
        self.recalc_coeffs(sr);
    }

    fn recalc_coeffs(&mut self, sr: u32) {
        self.sample_rate = sr;
        let fs = sr as f32;
        self.hpf_alpha = one_pole_alpha(self.spec.pre_hpf_hz, fs);
        self.miller_alpha = one_pole_alpha(self.spec.miller_lpf_hz, fs);
        self.tone_low_alpha = one_pole_alpha(260.0, fs);
        self.tone_hi_alpha = one_pole_alpha(2200.0, fs);
        self.sag_decay = 1.0 - (14.0 / fs).min(0.02);
        self.drive_lin = approx_db_to_lin(self.spec.drive_db);
        self.bright_lin = approx_db_to_lin(self.spec.bright_db) - 1.0;
        self.out_lin = approx_db_to_lin(self.spec.level_db);
    }

    /// Processes one mono sample using the loaded `WhiteboxSpec` without panel knob offsets.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    pub fn process_sample(&mut self, sample: f32, sample_rate: u32) -> f32 {
        let sr = if sample_rate < 46_000 { 44_100 } else { SAMPLE_RATE };
        if self.sample_rate != sr {
            self.recalc_coeffs(sr);
        }
        self.process_sample_with_knobs(0, sample, 50.0, 50.0, 50.0, 50.0, 50.0)
    }

    /// Processes one sample on channel `ch` (`0=L, 1=R`) with AMP panel knob offsets (`50.0` = neutral).
    #[allow(clippy::too_many_arguments)]
    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    pub fn process_sample_with_knobs(
        &mut self,
        ch: usize,
        sample: f32,
        gain_knob: f32,
        bass_knob: f32,
        mid_knob: f32,
        treble_knob: f32,
        master_knob: f32,
    ) -> f32 {
        self.process_sample_with_all_knobs(
            ch,
            sample,
            gain_knob,
            bass_knob,
            mid_knob,
            treble_knob,
            50.0,
            master_knob,
        )
    }

    /// Processes one sample on channel `ch` (`0=L, 1=R`) with all 6 AMP panel knob offsets (`50.0` = neutral).
    #[allow(clippy::too_many_arguments)]
    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    #[inline(always)]
    fn prepare_hoisted_coeffs(
        &self,
        gain_knob: f32,
        bass_knob: f32,
        mid_knob: f32,
        treble_knob: f32,
        pres_knob: f32,
        master_knob: f32,
    ) -> WhiteboxHoistedCoeffs {
        let gain_knob = if gain_knob.is_finite() { gain_knob } else { 50.0 };
        let bass_knob = if bass_knob.is_finite() { bass_knob } else { 50.0 };
        let mid_knob = if mid_knob.is_finite() { mid_knob } else { 50.0 };
        let treble_knob = if treble_knob.is_finite() { treble_knob } else { 50.0 };
        let pres_knob = if pres_knob.is_finite() { pres_knob } else { 50.0 };
        let master_knob = if master_knob.is_finite() { master_knob } else { 50.0 };

        // Audio-taper Gain pot: 0..50 cleans up cleanly (-24..0 dB), 50..100 drives +0..+24 dB into cascading saturation.
        let gain_norm = gain_knob.clamp(0.0, 100.0) * 0.01;
        let gain_taper = gain_norm * (0.28 + 0.72 * gain_norm);
        let gain_offset_db = (gain_norm - 0.5) * 48.0;
        let master_offset_db = ((master_knob.clamp(0.0, 100.0) - 50.0) / 50.0) * 14.0;
        let drive = self.drive_lin * (0.45 + 1.15 * gain_taper) * approx_db_to_lin(gain_offset_db);
        // Gentle cascade output trim prevents Gain from acting as a raw volume boost while stage compression blooms.
        let gain_compress_comp = 1.0 / (1.0 + 0.55 * (gain_norm - 0.5).max(0.0));
        let out_gain = self.out_lin * approx_db_to_lin(master_offset_db) * gain_compress_comp;

        let eff_bass = (self.spec.bass + (bass_knob.clamp(0.0, 100.0) - 50.0)).clamp(0.0, 100.0);
        let eff_mid = (self.spec.mid + (mid_knob.clamp(0.0, 100.0) - 50.0)).clamp(0.0, 100.0);
        let eff_treble = (self.spec.treble + (treble_knob.clamp(0.0, 100.0) - 50.0)).clamp(0.0, 100.0);
        let eff_pres = (self.spec.presence + (pres_knob.clamp(0.0, 100.0) - 50.0)).clamp(0.0, 100.0);

        let hard = self.spec.hardness.clamp(0.2, 4.0);
        let bias = self.spec.bias_asym * 0.42;
        let sag_amt = self.spec.psu_sag;
        let tx_amt = self.spec.tx_sat;
        let bass_g = 0.45 + (eff_bass / 100.0) * 1.15;
        let mid_g = 0.45 + (eff_mid / 100.0) * 1.15;
        let treb_g = 0.45 + (eff_treble / 100.0) * 1.15;
        let pres_g = (eff_pres / 100.0 - 0.5) * 0.85;
        let mix = (self.spec.mix / 100.0).clamp(0.0, 1.0);
        let topo = WhiteboxTopology::from_u8(self.spec.topology);
        let bright_wiper = 0.45 + 0.85 * (1.0 - gain_norm).max(0.0);

        WhiteboxHoistedCoeffs {
            drive,
            out_gain,
            hard,
            bias,
            sag_amt,
            bass_g,
            mid_g,
            treb_plus_pres_g: treb_g + pres_g,
            mix,
            dry_mix: 1.0 - mix,
            bright_gain: self.bright_lin * bright_wiper,
            tx_dry_wt: 1.0 - 0.25 * tx_amt,
            tx_drive: 1.0 + tx_amt * 2.5,
            tx_wet_wt: 0.45 * tx_amt,
            topo,
            routing_order: self.spec.routing_order,
            mid_stack_split: self.spec.mid_stack_split,
        }
    }

    #[inline(always)]
    fn run_custom_pre(&mut self, ch: usize, x: f32, c: &WhiteboxHoistedCoeffs) -> f32 {
        self.hpf_state[ch] += self.hpf_alpha * (x - self.hpf_state[ch]);
        let hpf = x - self.hpf_state[ch];
        self.bright_lp[ch] += 0.14 * (hpf - self.bright_lp[ch]);
        hpf + (hpf - self.bright_lp[ch]) * c.bright_gain
    }

    #[inline(always)]
    fn run_custom_tonestack(&mut self, ch: usize, x: f32, c: &WhiteboxHoistedCoeffs) -> f32 {
        self.tone_low[ch] += self.tone_low_alpha * (x - self.tone_low[ch]);
        self.tone_hi[ch] += self.tone_hi_alpha * (x - self.tone_hi[ch]);
        let mids = self.tone_hi[ch] - self.tone_low[ch];
        let highs = x - self.tone_hi[ch];
        (self.tone_low[ch] * c.bass_g + mids * c.mid_g + highs * c.treb_plus_pres_g) * 0.58
    }

    #[inline(always)]
    fn run_custom_preamp(&mut self, ch: usize, x: f32, c: &WhiteboxHoistedCoeffs) -> f32 {
        let rail = (1.0 - c.sag_amt * 0.52 * self.sag_env[ch]).clamp(0.45, 1.0);
        let grid_excursion = ((x * c.drive / rail) - 0.20).max(0.0);
        if grid_excursion > self.wb_grid_bias[ch] {
            self.wb_grid_bias[ch] += 0.014 * (grid_excursion - self.wb_grid_bias[ch]);
        } else {
            self.wb_grid_bias[ch] *= 0.9995;
        }
        self.wb_grid_bias[ch] = flush_subnormal(self.wb_grid_bias[ch].min(1.8));

        let pre_mid = 0.5 * (self.prev_pre[ch] + x);
        self.prev_pre[ch] = x;
        let bias_sag = c.bias * (1.0 - c.sag_amt * 0.2 * self.sag_env[ch]) - 0.36 * self.wb_grid_bias[ch];
        let y_mid = shape_multistage(
            c.topo,
            pre_mid * c.drive,
            bias_sag,
            c.hard,
            rail,
            &mut self.inter_lp[ch],
            &mut self.inter_lp2[ch],
        );
        let y_cur = shape_multistage(
            c.topo,
            x * c.drive,
            bias_sag,
            c.hard,
            rail,
            &mut self.inter_lp[ch],
            &mut self.inter_lp2[ch],
        );
        let shaped = 0.5 * (y_mid + y_cur) * rail;

        self.miller_state[ch] += self.miller_alpha * (shaped - self.miller_state[ch]);
        let dc_out = self.miller_state[ch] - self.dc_x[ch] + 0.9985 * self.dc_y[ch];
        self.dc_x[ch] = self.miller_state[ch];
        self.dc_y[ch] = flush_subnormal(dc_out);
        self.dc_y[ch]
    }

    #[inline(always)]
    fn run_custom_power(&mut self, ch: usize, x: f32, c: &WhiteboxHoistedCoeffs) -> f32 {
        let lvl = x.abs();
        if lvl > self.sag_env[ch] {
            self.sag_env[ch] += 0.025 * (lvl - self.sag_env[ch]);
        } else {
            self.sag_env[ch] *= self.sag_decay;
        }
        let rail = (1.0 - c.sag_amt * 0.45 * self.sag_env[ch]).clamp(0.48, 1.0);
        let sagged = x * rail;
        self.tx_state[ch] += 0.08 * (sagged - self.tx_state[ch]);
        sagged * c.tx_dry_wt + fast_tanh_wb(self.tx_state[ch] * c.tx_drive) * c.tx_wet_wt
    }

    fn process_sample_hoisted(&mut self, ch: usize, sample: f32, c: &WhiteboxHoistedCoeffs) -> f32 {
        let ch = ch & 1;
        let dry = if sample.is_finite() { sample } else { 0.0 };
        let mut x = dry;

        if c.mid_stack_split {
            // Mid-Stack split routing (`routing_code == 24`):
            // Pre (HPF+Bright) -> Preamp Stage 1 (V1A) -> ToneStack -> Preamp Stage 2 (V1B/V2 + Miller) -> Power/Tx
            x = self.run_custom_pre(ch, x, c);
            let rail = (1.0 - c.sag_amt * 0.52 * self.sag_env[ch]).clamp(0.45, 1.0);
            let grid_excursion = ((x * c.drive / rail) - 0.20).max(0.0);
            if grid_excursion > self.wb_grid_bias[ch] {
                self.wb_grid_bias[ch] += 0.014 * (grid_excursion - self.wb_grid_bias[ch]);
            } else {
                self.wb_grid_bias[ch] *= 0.9995;
            }
            self.wb_grid_bias[ch] = flush_subnormal(self.wb_grid_bias[ch].min(1.8));
            let bias_sag = c.bias * (1.0 - c.sag_amt * 0.2 * self.sag_env[ch])
                - 0.36 * self.wb_grid_bias[ch];

            // Preamp Stage 1 (2x oversampled V1A + interstage HPF)
            let pre_mid = 0.5 * (self.prev_pre[ch] + x);
            self.prev_pre[ch] = x;
            let s1_mid = shape_topology(c.topo, (pre_mid * c.drive * 0.78 / rail + bias_sag) * c.hard);
            let s1_cur = shape_topology(c.topo, (x * c.drive * 0.78 / rail + bias_sag) * c.hard);
            let s1 = 0.5 * (s1_mid + s1_cur);
            self.inter_lp[ch] += 0.0072 * (s1 - self.inter_lp[ch]);
            let hp1 = s1 - self.inter_lp[ch];

            // Inter-stage ToneStack (between V1A and V1B/V2)
            let eqd = self.run_custom_tonestack(ch, hp1, c);

            // Preamp Stage 2 (cascaded saturation + Miller LPF + 11 Hz DC blocker)
            let s2 = shape_topology(c.topo, (eqd * (1.75 + 0.55 * c.hard) + bias_sag * 0.35) * c.hard);
            self.inter_lp2[ch] += 0.0065 * (s2 - self.inter_lp2[ch]);
            let hp2 = s2 - self.inter_lp2[ch];
            let s3 = shape_topology(c.topo, (hp2 * (1.25 + 0.25 * c.hard) + bias_sag * 0.2) * c.hard) * rail;
            self.miller_state[ch] += self.miller_alpha * (s3 - self.miller_state[ch]);
            let dc_out = self.miller_state[ch] - self.dc_x[ch] + 0.9985 * self.dc_y[ch];
            self.dc_x[ch] = self.miller_state[ch];
            self.dc_y[ch] = flush_subnormal(dc_out);

            // Power / B+ Sag / Output Transformer
            x = self.run_custom_power(ch, self.dc_y[ch], c);
        } else {
            for &stage in &c.routing_order {
                x = match stage {
                    WB_STAGE_PRE => self.run_custom_pre(ch, x, c),
                    WB_STAGE_PREAMP => self.run_custom_preamp(ch, x, c),
                    WB_STAGE_TONESTACK => self.run_custom_tonestack(ch, x, c),
                    _ => self.run_custom_power(ch, x, c),
                };
            }
        }

        let wet = x * c.out_gain;
        soft_limit_wb(dry * c.dry_mix + wet * c.mix)
    }

    pub fn process_sample_with_all_knobs(
        &mut self,
        ch: usize,
        sample: f32,
        gain_knob: f32,
        bass_knob: f32,
        mid_knob: f32,
        treble_knob: f32,
        pres_knob: f32,
        master_knob: f32,
    ) -> f32 {
        if self.sample_rate == 0 {
            self.recalc_coeffs(SAMPLE_RATE);
        }
        let c = self.prepare_hoisted_coeffs(
            gain_knob,
            bass_knob,
            mid_knob,
            treble_knob,
            pres_knob,
            master_knob,
        );
        self.process_sample_hoisted(ch, sample, &c)
    }

    #[inline(never)]
    fn process_channel_hoisted(&mut self, ch: usize, buf: &mut [f32], c: &WhiteboxHoistedCoeffs) {
        let meter_on = (ch & 1) == 0;
        let mut pk_in = 0.0f32;
        let mut pk_out = 0.0f32;
        for s in buf.iter_mut() {
            if meter_on {
                let a = s.abs();
                if a.is_finite() && a > pk_in {
                    pk_in = a;
                }
            }
            let y = self.process_sample_hoisted(ch, *s, c);
            if meter_on {
                let a = y.abs();
                if a.is_finite() && a > pk_out {
                    pk_out = a;
                }
            }
            *s = y;
        }
        if meter_on {
            self.last_in_peak = pk_in.max(self.last_in_peak * 0.95);
            self.last_out_peak = pk_out.max(self.last_out_peak * 0.95);
        }
    }

    pub fn process_stereo(&mut self, left: &mut [f32], right: &mut [f32], slot_params: &[f32]) {
        self.process_stereo_routed(left, right, slot_params, 0);
    }

    pub fn process_stereo_routed(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        slot_params: &[f32],
        route: u8,
    ) {
        if self.sample_rate == 0 {
            self.recalc_coeffs(SAMPLE_RATE);
        }
        let n = left.len().min(right.len());
        if n == 0 {
            return;
        }
        let c = self.prepare_hoisted_coeffs(
            slot_params[0],
            slot_params[2],
            slot_params[3],
            slot_params[4],
            slot_params[5],
            slot_params[1],
        );
        if route == 1 {
            self.process_channel_hoisted(0, &mut left[..n], &c);
            return;
        }
        if route == 2 {
            self.process_channel_hoisted(1, &mut right[..n], &c);
            return;
        }
        if left[..n] == right[..n] && (self.dc_y[0] - self.dc_y[1]).abs() < 1e-5 {
            self.process_channel_hoisted(0, &mut left[..n], &c);
            right[..n].copy_from_slice(&left[..n]);
            self.copy_ch0_to_ch1_state();
            return;
        }
        self.process_channel_hoisted(0, &mut left[..n], &c);
        self.process_channel_hoisted(1, &mut right[..n], &c);
    }

    /// Processes a single audio sample through one of the 5 schematic-accurate built-in amps (`0..=4`)
    /// with 2x oversampled non-linear stages and physical RC tone stacks + power tube/NFB modeling.
    ///
    /// Schematic topologies modeled stage-by-stage:
    /// - `0` **Californian Double Clean (`DBLCAL`)**:
    ///   V1A (100k/1.5k/25uF) -> Pre-Gain Mid-Scoop Passive TMB (between V1A/V1B, 500 Hz scoop) + 120pF Bright ->
    ///   V1B (100k/1.5k/25uF) -> 12AT7 LTP PI (82k/100k) -> Quad 6L6GC (455V, heavy NFB, high clean headroom)
    /// - `1` **Brit Chime 30 (`CHIM30`)**:
    ///   V1A (100k/1.5k/25uF) + 500pF bright coupling -> V2A (100k/1.5k) -> V2B DC Cathode Follower (56k) ->
    ///   Interactive Chime T/B -> 12AX7 LTP PI + Tone Cut (250k/4.7nF) -> Quad EL84 cathode bias (50R||50uF, 0 NFB)
    /// - `2` **Brit Stack 800 (`STK800`)**:
    ///   V1B (100k/2.7k/0.68uF) -> 470k||470pF peaker -> V1A 10k Cold Clipper -> V2A (100k/820R) ->
    ///   V2B Cathode Follower (100k) -> Brit Stack Passive TMB -> 12AX7 LTP PI -> Quad EL34 (460V, NFB/Presence)
    /// - `3` **Citrus Roar 120 (`CT120`)**:
    ///   V1A (100k/1.5k/25uF) -> FAC interstage HPF (58.9 Hz) -> James/Baxandall Passive T/B ->
    ///   V1B/V2A Gain Recovery (Miller LPF 4.9 kHz) -> Cathodyne PI (56k/56k) -> Quad EL34 (490V, heavy OT sat & sag)
    /// - `4` **Solo Lead 100 (`SOL100`)**:
    ///   V1A (100k/1.8k/1uF) -> V1B (100k/1.8k/1uF) -> V2A 39k Cold Clipper + 470pF snubber ->
    ///   V2B (100k/1.8k) -> V3A Cathode Follower (100k) -> Solo Lead TMB -> Quad 6L6GC (495V, Presence + Depth)
    /// Compatibility wrapper: processes a single sample on Bank 0 (prefers `process_builtin_stereo_bank`).
    pub fn process_builtin_sample(
        &mut self,
        amp_idx: usize,
        ch: usize,
        sample: f32,
        p: &[f32],
    ) -> f32 {
        let mut s = [sample];
        self.process_builtin_channel_block(0, amp_idx, ch & 1, &mut s, p);
        s[0]
    }

    /// Pure `no_std` power-amp Master warmth curve & loudness auto-compensation.
    /// Returns `(pwr_drive_mult, master_gain_comp, ot_warm_lpf_hz, pi_warm_asym, nfb_bloom)`.
    #[inline]
    fn master_tube_warmth_curve(master_0_100: f32) -> (f32, f32, f32, f32, f32) {
        let m = (master_0_100 * 0.01).clamp(0.0, 1.0);
        let m_nl = m * m;
        let drive_mult = 0.65 + 2.55 * m_nl;
        let gain_comp = 0.55 + 0.68 * (m_nl / (0.28 + m_nl));
        let ot_warm_hz = (16_500.0 - 10_500.0 * (m_nl * m)).clamp(5_500.0, 16_500.0);
        let pi_warm_asym = 0.010 + 0.095 * m_nl;
        let nfb_bloom = (m - 0.45).max(0.0) * 0.24;
        (drive_mult, gain_comp, ot_warm_hz, pi_warm_asym, nfb_bloom)
    }

    /// Pure `no_std` dB-to-linear gain helper (`< 1e-6` relative error over `-18..+12 dB`).
    #[inline]
    fn db_to_lin_wb(db: f32) -> f32 {
        if db == 0.0 {
            return 1.0;
        }
        let x = db.clamp(-40.0, 24.0) * 0.166_096_4_f32; // log2(10) / 20
        let k = if x >= 0.0 { (x + 0.5) as i32 } else { (x - 0.5) as i32 };
        let f = x - (k as f32);
        let ln2 = core::f32::consts::LN_2;
        let t = f * ln2;
        // 5th-order Taylor of exp(t) on [-0.347, +0.347] -> < 1e-5 error.
        let p = 1.0 + t * (1.0 + t * (0.5 + t * (0.166_666_67 + t * (0.041_666_67 + t * 0.008_333_33))));
        let pow2k = f32::from_bits(((k + 127) as u32) << 23);
        p * pow2k
    }

    /// Block-hoisted schematic processor for one mono channel (`bank_idx` 0..2, `ch` 0..2) across 5 built-in amps.
    ///
    /// Schematic topologies + panel switches/channels:
    /// - `0` **Californian Double Clean**: Channel (`Normal` / `Vibrato`), Bright (`120 pF` cap), `Mid Boost`.
    /// - `1` **Brit Chime 30**: Channel (`Chime Boost` / `Normal`), `Bright` (Brilliance), `Hot Bias` (EL84), `Tone Cut`.
    /// - `2` **Brit Stack 800**: Input (`High` / `Low` bypassing V1B), `Bright` (`1000 pF`), `Boost` (mod gain).
    /// - `3` **Citrus Roar 120**: 6-pos `FAC` coupling switch (`16..380 Hz`), `Boost` (Drive), `HF Drive`.
    /// - `4` **Solo Lead 100**: Channel (`Overdrive` / `Crunch` / `Clean`), `Bright`, NFB `Depth` control.
    pub fn process_builtin_channel_block(
        &mut self,
        bank_idx: usize,
        amp_idx: usize,
        ch: usize,
        buf: &mut [f32],
        p: &[f32],
    ) {
        let n = buf.len().min(64);
        if n == 0 {
            return;
        }
        let buf = &mut buf[..n];
        if self.sample_rate == 0 {
            self.sample_rate = SAMPLE_RATE;
        }
        let fs = self.sample_rate.max(44_100) as f32;
        let fs_os2 = fs * 2.0;
        let amp = BuiltinAmpId::from_usize(amp_idx);
        let st = &mut self.banks[bank_idx.min(2)].ch[ch & 1];
        if st.active_id != amp as u8 {
            st.clear_state();
            st.active_id = amp as u8;
        }

        let knob = |idx: usize| -> f32 {
            let v = p[idx];
            if v.is_finite() { v.clamp(0.0, 100.0) } else { 50.0 }
        };
        let gain_norm = knob(0) * 0.01;
        let gain_taper = gain_norm * (0.24 + 0.76 * gain_norm * gain_norm);
        let master_0_100 = knob(1);
        let (m_drive, m_comp, m_ot_hz, m_warm_asym, m_nfb_bloom) =
            Self::master_tube_warmth_curve(master_0_100);
        if master_0_100 <= 0.25 {
            st.clear_state();
            st.active_id = amp as u8;
            buf.fill(0.0);
            return;
        }
        let bass = knob(2);
        let mid = knob(3);
        let treble = knob(4);
        let pres = knob(5);
        let p6 = if p[6].is_finite() { p[6] } else { 0.0 };
        let p7 = if p[7].is_finite() { p[7] } else { 0.0 };
        let p8 = if p[8].is_finite() { p[8] } else { 0.0 };
        let p9 = if p[9].is_finite() { p[9] } else { 0.0 };
        let p10 = if p[10].is_finite() { p[10] } else { 0.0 };
        let out_db = if p.len() > 11 && p[11].is_finite() {
            p[11].clamp(-18.0, 12.0)
        } else {
            0.0
        };
        let out_trim = Self::db_to_lin_wb(out_db);
        let a_ot_hpf = one_pole_alpha_fast(45.0, fs);
        let a_ot_lpf_hi = one_pole_alpha_fast(m_ot_hz.min(16_000.0), fs);
        let a_ot_lpf_mid = one_pole_alpha_fast(m_ot_hz.min(14_500.0), fs);

        let pres_norm = pres * 0.01 - 0.5;
        let b_norm = (bass * 0.01).powf_approx(1.2);
        let m_norm = mid * 0.01;
        let t_norm = treble * 0.01;
        let mut pk_in = 0.0f32;
        let mut pk_st = [0.0f32; 4];
        let mut pk_out = 0.0f32;

        let (master_g_tail, pwr_cfg) = match amp {
            BuiltinAmpId::CaliDoubleClean => {
                // Cali Double Clean: 68k/1M -> V1A (Rp=100k, Rk=1.5k/Ck=25uF, B+ 290V)
                // -> Pre-distortion Mid-Scoop TMB (100k, 250pF/100nF/47nF) -> 1MA Vol + 120pF Bright -> V1B
                // -> 12AT7 LTP + Push-Pull 6L6GC w/ tight 820R/100R NFB -> 2x12 Open-Back Reactive Load.
                let vibrato_ch = p6 >= 0.5;
                let bright_on = p7 >= 0.5;
                let mid_boost = p8 >= 0.5;
                let cab_load = cab_load_for_match_param(amp, p9);
                st.power.reactive.configure(cab_load, 0.78, pres_norm, fs);

                let a_in = one_pole_alpha_fast(22.0, fs_os2);
                let a_br = one_pole_alpha_fast(2200.0, fs_os2);
                let a_fk = one_pole_alpha_fast(4.24, fs_os2); // 1.5k || 25uF
                let a_cc = one_pole_alpha_fast(if vibrato_ch { 16.0 } else { 7.5 }, fs_os2);
                let a_mil = one_pole_alpha_fast(15_500.0, fs_os2);
                let g_v1a = (2.10 + gain_taper * 12.0) * if vibrato_ch { 1.18 } else { 1.0 };
                let g_v1b = (2.00 + gain_taper * 2.05) * if mid_boost { 1.32 } else { 1.0 };
                let g_vib = 1.42 + gain_taper * 1.22;
                let bright_wt = if bright_on { 1.12 * (1.0 - gain_norm * 0.90) } else { 0.0 };

                let mid_eff = if mid_boost { (m_norm + 0.44).min(1.35) } else { m_norm };
                let a_ts_lo = one_pole_alpha_fast(105.0, fs_os2);
                let a_ts_mid = one_pole_alpha_fast(440.0, fs_os2);
                let a_ts_hi = one_pole_alpha_fast(1950.0, fs_os2);
                let g_ts_lo = 0.34 + b_norm * 0.90;
                let g_ts_mid = 0.12 + mid_eff * 0.74;
                let g_ts_hi = 0.30 + t_norm * 1.28;
                let ts_makeup = 1.06;

                let a_nfb = one_pole_alpha_fast(2100.0, fs);
                let a_cut = one_pole_alpha_fast(16_000.0, fs);
                let pwr_drive = m_drive * 0.66;
                let pres_g = pres_norm * (0.72 - 0.35 * 0.50);
                let master_g = m_comp * 0.312;

                let pwr_pc = PowerStagePrecomp::new(0.80, 0.11);
                let asym_v1a = TriodeAsym::from_bias(0.06);
                let asym_v1b = TriodeAsym::from_bias(0.05);
                let asym_vib = TriodeAsym::from_bias(0.06);

                for sample in buf.iter_mut() {
                    let dry = if sample.is_finite() { *sample } else { 0.0 };
                    pk_in = pk_in.max(dry.abs());
                    let (u_even, u_odd) = st.os2.upsample(dry);
                    let mut os_out = [0.0f32; 2];
                    for (k, u0) in [u_even, u_odd].into_iter().enumerate() {
                        st.in_hpf += a_in * (u0 - st.in_hpf);
                        let hp_in = u0 - st.in_hpf;
                        let sig_in = if bright_wt > 0.0 {
                            st.bright_lp += a_br * (hp_in - st.bright_lp);
                            hp_in + (hp_in - st.bright_lp) * bright_wt
                        } else {
                            hp_in
                        };
                        let v1a = st.pre[0].process_fast_precomp(sig_in, g_v1a, 1.0, 1.0, a_fk, 0.28, a_cc, a_mil, asym_v1a);
                        pk_st[0] = pk_st[0].max(v1a.abs());
                        let ts = st.tmb.process_fast(v1a, a_ts_lo, a_ts_mid, a_ts_hi, g_ts_lo, g_ts_mid, g_ts_hi, ts_makeup);
                        let mut out_pre = st.pre[1].process_fast_precomp(ts, g_v1b, 1.0, 1.0, a_fk, 0.22, a_cc, a_mil, asym_v1b);
                        pk_st[1] = pk_st[1].max(out_pre.abs());
                        if vibrato_ch {
                            out_pre = st.pre[2].process_fast_precomp(out_pre, g_vib, 1.0, 1.0, a_fk, 0.24, a_cc, a_mil, asym_vib);
                            pk_st[2] = pk_st[2].max(out_pre.abs());
                        }
                        os_out[k] = out_pre;
                    }
                    let x_p = st.os2.downsample(os_out[0], os_out[1]);
                    *sample = x_p;
                }
                (
                    master_g,
                    PowerStageBlockCfg {
                        pwr_drive,
                        pc: pwr_pc,
                        bias_asym: m_warm_asym * 0.65,
                        sag_amt: 0.11,
                        sag_atk: 0.020,
                        sag_dec: 0.9996,
                        variac_scale: 1.0,
                        a_nfb,
                        pres_g,
                        a_depth: one_pole_alpha_fast(95.0, fs),
                        depth_boost: m_nfb_bloom * 0.45,
                        a_cut,
                        ot_sat: 0.11,
                        a_ot_hpf,
                        a_ot_lpf: a_ot_lpf_hi,
                    },
                )
            }
            BuiltinAmpId::BritChime30 => {
                // Brit Chime 30: V1 (68k -> Rp=220k, Rk=1.5k/Ck=25uF) -> 500pF Chime cap -> 500kA Vol
                // -> V2A (100k/1.5k) -> V2B CF (Rk=100k) -> Interactive Chime Stack (100k, 50pF, 22nF/22nF)
                // -> Post-PI Tone Cut (250k + 4.7nF) -> 0 dB NFB -> Cathode-biased Quad EL84 (50R/250uF)
                // + Selectable Tight / GZ34 Tube Sag -> 2x12 Open-Back Alnico Reactive Load.
                let normal_ch = p6 >= 0.5;
                let bright_on = p7 >= 0.5;
                let tube_sag = p8 >= 0.5; // 0 = Tight, 1 = Tube Sag (GZ34)
                let cab_load = cab_load_for_match_param(amp, p9);
                // ZERO global NFB (`nfb_damping = 0.0`) -> full expressive open-back Alnico resonance!
                st.power.reactive.configure(cab_load, 0.0, pres_norm, fs);

                let a_in = one_pole_alpha_fast(32.0, fs_os2);
                let a_br = one_pole_alpha_fast(1900.0, fs_os2);
                let a_fk1 = one_pole_alpha_fast(4.24, fs_os2); // 1.5k || 25uF
                // Chime Boost couples via 500pF cap into 500kA Vol (fc ~ 318..636 Hz depending on Vol taper).
                let a_cc_tb = one_pole_alpha_fast(if normal_ch { 7.2 } else { 260.0 }, fs_os2);
                let a_cc2 = one_pole_alpha_fast(7.2, fs_os2);
                let a_mil = one_pole_alpha_fast(12_200.0, fs_os2);
                let g1 = if normal_ch { 1.05 + gain_taper * 16.5 } else { 1.25 + gain_taper * 26.5 }; // Rp=220k V1
                let g2 = 1.15 + gain_taper * 7.8;
                let bright_wt = if bright_on { 0.48 * (1.0 - gain_norm * 0.65) } else { 0.0 };

                let (a_ts_lo, a_ts_mid, a_ts_hi, g_ts_lo, g_ts_mid, g_ts_hi, ts_makeup) = if normal_ch {
                    (
                        one_pole_alpha_fast(150.0, fs),
                        one_pole_alpha_fast(580.0, fs),
                        one_pole_alpha_fast(2100.0, fs),
                        0.36 + b_norm * 0.86,
                        0.72 + m_norm * 0.55,
                        0.28 + t_norm * 0.88,
                        0.96,
                    )
                } else {
                    (
                        one_pole_alpha_fast(135.0, fs),
                        one_pole_alpha_fast(620.0, fs), // 480-780 Hz interactive TB mid-scoop
                        one_pole_alpha_fast(2900.0, fs),
                        0.30 + b_norm * 0.92 - t_norm * 0.14,
                        0.36 + m_norm * 0.58,
                        0.32 + t_norm * 1.25 - b_norm * 0.10,
                        0.98,
                    )
                };

                let sag_amt = if tube_sag { 0.78 } else { 0.34 };
                let pi_drive = if tube_sag { 1.48 } else { 1.32 };
                let push_hard = if tube_sag { 1.42 } else { 1.22 };
                let variac = if tube_sag { 0.86 } else { 1.0 };
                let bias_el84 = (if tube_sag { 0.08 } else { 0.03 }) + m_warm_asym * 1.2;
                let pwr_drive = m_drive * pi_drive;
                let cut01 = (pres * 0.01).clamp(0.0, 1.0);
                // 250k pot + 4.7nF bridged across opposing LTP PI outputs (`fc ~ 1.1..11 kHz`)
                let tone_cut_fc = (11_000.0 - cut01 * 9800.0).clamp(1100.0, 11_000.0);
                let a_cut = one_pole_alpha_fast(tone_cut_fc, fs);
                let master_g = m_comp * if normal_ch { 0.245 } else { 0.260 };

                let pwr_pc = PowerStagePrecomp::new(push_hard, 0.44);
                let asym_v1a = TriodeAsym::from_bias(0.14);
                let asym_v2a = TriodeAsym::from_bias(0.16);

                for sample in buf.iter_mut() {
                    let dry = if sample.is_finite() { *sample } else { 0.0 };
                    pk_in = pk_in.max(dry.abs());
                    let (u_even, u_odd) = st.os2.upsample(dry);
                    let mut os_out = [0.0f32; 2];
                    for (k, u0) in [u_even, u_odd].into_iter().enumerate() {
                        st.in_hpf += a_in * (u0 - st.in_hpf);
                        let hp = u0 - st.in_hpf;
                        let sig_in = if bright_wt > 0.0 {
                            st.bright_lp += a_br * (hp - st.bright_lp);
                            hp + (hp - st.bright_lp) * bright_wt
                        } else {
                            hp
                        };
                        let v1a = st.pre[0].process_fast_precomp(sig_in, g1, 1.0 / 0.92, 0.92, a_fk1, 0.35, a_cc_tb, a_mil, asym_v1a);
                        pk_st[0] = pk_st[0].max(v1a.abs());
                        os_out[k] = if normal_ch {
                            v1a * 1.15
                        } else {
                            let v2a = st.pre[1].process_fast_precomp(v1a, g2, 1.0 / 0.92, 0.92, 0.1, 0.0, a_cc2, a_mil, asym_v2a);
                            pk_st[1] = pk_st[1].max(v2a.abs());
                            let cf = st.process_cf(v2a);
                            pk_st[2] = pk_st[2].max(cf.abs());
                            cf
                        };
                    }
                    let pre_ds = st.os2.downsample(os_out[0], os_out[1]);
                    *sample = st.tmb.process_fast(pre_ds, a_ts_lo, a_ts_mid, a_ts_hi, g_ts_lo, g_ts_mid, g_ts_hi, ts_makeup);
                }
                (
                    master_g,
                    PowerStageBlockCfg {
                        pwr_drive,
                        pc: pwr_pc,
                        bias_asym: bias_el84,
                        sag_amt,
                        sag_atk: 0.025,
                        sag_dec: 0.9993,
                        variac_scale: variac,
                        a_nfb: 0.05,
                        pres_g: 0.0,
                        a_depth: 0.01,
                        depth_boost: 0.0,
                        a_cut,
                        ot_sat: 0.44,
                        a_ot_hpf,
                        a_ot_lpf: a_ot_lpf_mid,
                    },
                )
            }
            BuiltinAmpId::BritStack800 => {
                // Brit Stack 800: High/Low Input -> V1B (2.7k||0.68uF = 86.7Hz) -> 22nF -> 1MA Preamp + 1nF Bright
                // -> V1A 10k unbypassed cold clipper (4x nested OS + ADAA1!) -> 470k/470pF peaker + 470k divider
                // -> V2A (820R||0.68uF = 285Hz) -> V2B 100k CF -> 33k/470pF/22nF/22nF TMB -> LTP + EL34 + 100k NFB + 22k/0.1uF Pres.
                let low_in = p6 >= 0.5;
                let bright_on = p7 >= 0.5;
                let boost_on = p8 >= 0.5;
                let cab_load = cab_load_for_match_param(amp, p9);
                st.power.reactive.configure(cab_load, 0.58, pres_norm, fs);

                let a_in = one_pole_alpha_fast(30.0, fs_os2);
                let a_br = one_pole_alpha_fast(1100.0, fs_os2);
                let a_boost = one_pole_alpha_fast(160.0, fs_os2);
                let a_fk1 = one_pole_alpha_fast(86.7, fs_os2);   // 2.7k || 0.68uF
                let a_fk2 = one_pole_alpha_fast(285.0, fs_os2);  // 820R || 0.68uF (V2A)
                let a_cc = one_pole_alpha_fast(7.2, fs_os2);     // 22nF -> 1M (7.23 Hz, preserves palm-mute lows!)
                let a_cc4 = one_pole_alpha_fast(7.2, fs_os2 * 2.0);
                let a_mil = one_pole_alpha_fast(7_600.0, fs_os2);
                let a_mil_cc4 = one_pole_alpha_fast(6_200.0, fs_os2 * 2.0);
                let a_peak = one_pole_alpha_fast(721.0, fs_os2); // 470k || 470pF

                let boost_mul = if boost_on { 1.48 } else { 1.0 };
                let g1 = (2.1 + gain_norm * 4.8) * boost_mul;
                let g_v1a = if low_in {
                    (0.45 + gain_taper * 2.8) * boost_mul
                } else {
                    (0.28 + gain_taper * 13.8) * boost_mul
                };
                let g_v2a = if low_in { 1.45 * boost_mul } else { 1.80 + gain_taper * 13.5 };
                let bright_wt = if bright_on { 0.62 * (1.0 - gain_norm * 0.85) } else { 0.0 };
                let pk_base = 0.74;
                let pk_hi = 0.70;

                let a_ts_lo = one_pole_alpha_fast(135.0, fs);
                let a_ts_mid = one_pole_alpha_fast(720.0, fs);
                let a_ts_hi = one_pole_alpha_fast(2350.0, fs);
                let g_ts_lo = 0.54 + b_norm * 0.96;
                let g_ts_mid = 0.44 + m_norm * 1.08;
                let g_ts_hi = 0.30 + t_norm * 1.12;
                let ts_makeup = 0.92;

                let a_nfb = one_pole_alpha_fast(1900.0, fs);
                let a_depth = one_pole_alpha_fast(80.0, fs);
                let a_cut = one_pole_alpha_fast(11_400.0, fs);
                let pwr_drive = m_drive * 1.32;
                let pres_g = pres_norm * (0.65 - 0.35 * 0.30);
                let master_g = m_comp * 0.145;

                let pwr_pc = PowerStagePrecomp::new(1.35, 0.38);
                let asym_v1b = TriodeAsym::from_bias(0.12);
                let asym_v1a = TriodeAsym::from_bias(if low_in { 0.16 } else { 0.42 });
                let asym_v2a = TriodeAsym::from_bias(0.16);

                for sample in buf.iter_mut() {
                    let dry = if sample.is_finite() { *sample } else { 0.0 };
                    pk_in = pk_in.max(dry.abs());
                    let (u_even, u_odd) = st.os2.upsample(dry);
                    let mut os_out = [0.0f32; 2];
                    for (k, u0) in [u_even, u_odd].into_iter().enumerate() {
                        st.in_hpf += a_in * (u0 - st.in_hpf);
                        let hp = u0 - st.in_hpf;
                        let br = if bright_wt > 0.0 {
                            st.bright_lp += a_br * (hp - st.bright_lp);
                            hp + (hp - st.bright_lp) * bright_wt
                        } else {
                            hp
                        };
                        let v1a_in = if low_in {
                            if boost_on {
                                st.boost_hpf += a_boost * (br - st.boost_hpf);
                                br - st.boost_hpf * 0.55
                            } else {
                                br
                            }
                        } else {
                            let v1b = st.pre[0].process_fast_precomp(br, g1, 1.0 / 0.96, 0.96, a_fk1, 0.78, a_cc, a_mil, asym_v1b);
                            pk_st[0] = pk_st[0].max(v1b.abs());
                            st.peaker_lp += a_peak * (v1b - st.peaker_lp);
                            let pk = v1b * pk_base + (v1b - st.peaker_lp) * pk_hi;
                            if boost_on {
                                st.boost_hpf += a_boost * (pk - st.boost_hpf);
                                pk - st.boost_hpf * 0.55
                            } else {
                                pk
                            }
                        };
                        // Nested 4x OS around 10k unbypassed cold clipper eliminates upper-harmonic aliasing fizz!
                        let v1a = if low_in {
                            st.pre[1].process_fast_precomp(v1a_in, g_v1a, 1.0 / 0.96, 0.96, 0.1, 0.0, a_cc, a_mil, asym_v1a)
                        } else {
                            let (c0, c1) = st.os4.upsample(v1a_in);
                            let y0 = st.pre[1].process_fast_precomp(c0, g_v1a, 1.0 / 0.96, 0.96, 0.1, 0.0, a_cc4, a_mil_cc4, asym_v1a);
                            let y1 = st.pre[1].process_fast_precomp(c1, g_v1a, 1.0 / 0.96, 0.96, 0.1, 0.0, a_cc4, a_mil_cc4, asym_v1a);
                            st.os4.downsample(y0, y1)
                        };
                        pk_st[1] = pk_st[1].max(v1a.abs());
                        let v2a = st.pre[2].process_fast_precomp(v1a, g_v2a, 1.0 / 0.98, 0.98, a_fk2, 0.45, a_cc, a_mil, asym_v2a);
                        pk_st[2] = pk_st[2].max(v2a.abs());
                        os_out[k] = st.process_cf(v2a);
                    }
                    let pre_ds = st.os2.downsample(os_out[0], os_out[1]);
                    *sample = st.tmb.process_fast(pre_ds, a_ts_lo, a_ts_mid, a_ts_hi, g_ts_lo, g_ts_mid, g_ts_hi, ts_makeup);
                }
                (
                    master_g,
                    PowerStageBlockCfg {
                        pwr_drive,
                        pc: pwr_pc,
                        bias_asym: m_warm_asym * 0.9,
                        sag_amt: 0.36,
                        sag_atk: 0.020,
                        sag_dec: 0.9994,
                        variac_scale: 1.0,
                        a_nfb,
                        pres_g,
                        a_depth,
                        depth_boost: m_nfb_bloom * 0.75,
                        a_cut,
                        ot_sat: 0.38,
                        a_ot_hpf,
                        a_ot_lpf: a_ot_lpf_mid,
                    },
                )
            }
            BuiltinAmpId::CitrusRoar120 => {
                // Citrus Roar 120: V1A (100k, 1.5k/22uF) -> Passive Baxandall -> V1B (100k, 1.5k)
                // -> Exact 6-pos FAC into 1M grid leak:
                //    Pos 1: 470pF (338.6 Hz), Pos 2: 1nF (159.2 Hz), Pos 3: 2.2nF (72.3 Hz),
                //    Pos 4: 4.7nF (33.9 Hz),  Pos 5: 10nF (15.9 Hz), Pos 6: 47nF (3.4 Hz)
                // -> V2A -> LTP PI w/ HF Drive -> Quad EL34 -> 4x12 Reactive Load.
                const FAC_HZ: [f32; 6] = [338.6, 159.2, 72.3, 33.9, 15.9, 3.4];
                let fac_idx = (p6.clamp(0.0, 5.0) + 0.5) as usize;
                let boost_on = p7 >= 0.5;
                let cab_load = cab_load_for_match_param(amp, p8);
                // HF Drive adjusts LTP PI negative feedback (lower NFB damping => heavier doom cab resonance).
                let hf_drive_01 = (pres * 0.01).clamp(0.0, 1.0);
                st.power.reactive.configure(cab_load, 0.42 * (1.0 - 0.6 * hf_drive_01), pres_norm, fs);

                let a_fac = one_pole_alpha_fast(FAC_HZ[fac_idx.min(5)], fs_os2);
                let a_fk = one_pole_alpha_fast(4.82, fs_os2); // 1.5k || 22uF
                let a_cc = one_pole_alpha_fast(7.2, fs_os2);
                let a_mil = one_pole_alpha_fast(10_200.0, fs_os2);
                let g1 = 0.95 + gain_taper * 24.0;
                let g_v1b = (1.15 + gain_taper * 8.2) * if boost_on { 1.45 } else { 1.0 };
                let g_v2a = if boost_on { 4.2 } else { 1.70 + gain_taper * 2.5 };
                let g_od = 1.65 + gain_taper * 1.45;

                // Passive Baxandall Tone Stack (100k series/shunt, 470pF treble, 4.7nF & 22nF bass)
                let a_ts_lo = one_pole_alpha_fast(110.0, fs_os2);
                let a_ts_mid = one_pole_alpha_fast(560.0, fs_os2);
                let a_ts_hi = one_pole_alpha_fast(1850.0, fs_os2);
                let g_ts_lo = 0.34 + b_norm * 1.02;
                let g_ts_mid = 0.72 + m_norm * 0.55;
                let g_ts_hi = 0.34 + t_norm * 0.96;
                let ts_makeup = 0.92;

                let a_nfb = one_pole_alpha_fast(1750.0, fs);
                let a_depth = one_pole_alpha_fast(72.0, fs);
                let a_cut = one_pole_alpha_fast(11_500.0 + hf_drive_01 * 4500.0, fs);
                let pwr_drive = m_drive * (1.22 + 0.25 * hf_drive_01);
                let pres_g = pres_norm * 0.68;
                let master_g = m_comp * 0.160;

                let pwr_pc = PowerStagePrecomp::new(1.28, 0.48);
                let asym_v1a = TriodeAsym::from_bias(0.20);
                let asym_v1b = TriodeAsym::from_bias(0.24);
                let asym_v2a = TriodeAsym::from_bias(0.18);
                let asym_od = TriodeAsym::from_bias(0.14);
                let meter_on = (ch & 1) == 0;
                const INV_094: f32 = 1.0 / 0.94;
                const INV_096: f32 = 1.0 / 0.96;

                let n = buf.len().min(64);
                for sample in buf[..n].iter_mut() {
                    let dry = if sample.is_finite() { *sample } else { 0.0 };
                    *sample = dry;
                    if meter_on {
                        let a = dry.abs();
                        if a > pk_in {
                            pk_in = a;
                        }
                    }
                }
                let mut os_buf = [0.0f32; 128];
                let os_len = n * 2;
                st.os2.upsample_block(&buf[..n], &mut os_buf);
                let p0 = st.pre[0].process_block_precomp(&mut os_buf[..os_len], g1, INV_094, 0.94, a_fk, 0.45, a_cc, a_mil, asym_v1a, meter_on);
                st.tmb.process_block_fast(&mut os_buf[..os_len], a_ts_lo, a_ts_mid, a_ts_hi, g_ts_lo, g_ts_mid, g_ts_hi, ts_makeup);
                let p1 = st.pre[1].process_block_precomp(&mut os_buf[..os_len], g_v1b, INV_094, 0.94, a_fk, 0.30, a_cc, a_mil, asym_v1b, meter_on);
                let mut in_hpf = st.in_hpf;
                for s in os_buf[..os_len].iter_mut() {
                    let x = *s;
                    in_hpf += a_fac * (x - in_hpf);
                    *s = x - in_hpf;
                }
                st.in_hpf = in_hpf;
                let mut p2 = st.pre[2].process_block_precomp(&mut os_buf[..os_len], g_v2a, INV_096, 0.96, 0.1, 0.0, a_cc, a_mil, asym_v2a, meter_on && !boost_on);
                if boost_on {
                    p2 = st.pre[3].process_block_precomp(&mut os_buf[..os_len], g_od, INV_096, 0.96, 0.1, 0.0, a_cc, a_mil, asym_od, meter_on);
                }
                st.os2.downsample_block(&os_buf, &mut buf[..n]);
                if meter_on {
                    if p0 > pk_st[0] { pk_st[0] = p0; }
                    if p1 > pk_st[1] { pk_st[1] = p1; }
                    if p2 > pk_st[2] { pk_st[2] = p2; }
                }
                (
                    master_g,
                    PowerStageBlockCfg {
                        pwr_drive,
                        pc: pwr_pc,
                        bias_asym: m_warm_asym * 0.95,
                        sag_amt: 0.54,
                        sag_atk: 0.022,
                        sag_dec: 0.9993,
                        variac_scale: 1.0,
                        a_nfb,
                        pres_g,
                        a_depth,
                        depth_boost: 0.06 + m_nfb_bloom * 0.65,
                        a_cut,
                        ot_sat: 0.48,
                        a_ot_hpf,
                        a_ot_lpf: a_ot_lpf_mid,
                    },
                )
            }
            BuiltinAmpId::SoloLead100 => {
                // Solo Lead 100: Mode (0=Overdrive, 1=Crunch, 2=Normal/Clean), Bright (Off/On),
                // Cascaded 12AX7 + 39k Cold Clipper (V2B, 4x nested OS + ADAA1) + DC-coupled CF
                // -> 33k/470pF/22nF/22nF TMB -> Push-Pull 6L6GC w/ active Depth & Presence -> 4x12 Brit V-Cone Reactive Load.
                let chan = (p6.clamp(0.0, 2.0) + 0.5) as usize;
                let bright_on = p7 >= 0.5;
                let depth_norm = (p8.clamp(0.0, 100.0) * 0.01).clamp(0.0, 1.0);
                let cab_load = cab_load_for_match_param(amp, p9);
                // Active Depth reduces LF NFB damping, blooming speaker resonance organically.
                st.power.reactive.configure(cab_load, (0.62 - 0.35 * depth_norm).clamp(0.15, 0.70), pres_norm, fs);

                let a_in = one_pole_alpha_fast(if chan == 2 { 12.0 } else if chan == 1 { 32.0 } else { 52.0 }, fs_os2);
                let br_hz = if chan == 0 { 2600.0 } else { 1400.0 };
                let a_br = one_pole_alpha_fast(br_hz, fs_os2);
                let bright_wt = if bright_on {
                    if chan == 0 {
                        0.36 * (1.0 - gain_norm * 0.55)
                    } else {
                        0.58 * (1.0 - gain_norm * 0.80)
                    }
                } else {
                    0.0
                };
                let a_fk = one_pole_alpha_fast(88.4, fs_os2); // 1.8k || 1uF
                let a_cc = one_pole_alpha_fast(7.2, fs_os2);  // 22nF -> 1M
                let a_cc4 = one_pole_alpha_fast(7.2, fs_os2 * 2.0);
                let a_mil = one_pole_alpha_fast(if chan == 2 { 14_500.0 } else { 11_800.0 }, fs_os2);
                let a_snub4 = one_pole_alpha_fast(7_400.0, fs_os2 * 2.0);
                let g_in = match chan {
                    2 => 1.4 + gain_taper * 6.5,   // Normal (Clean)
                    1 => 1.9 + gain_taper * 18.0,  // Crunch
                    _ => 1.85 + gain_norm * 5.5,   // Overdrive V1A pre-pot stays dynamic
                };
                let g_v1b = if chan == 0 { 0.24 + gain_taper * 14.5 } else { 1.8 + gain_taper * 6.2 };
                let g_od = 1.15 + gain_taper * 10.5;
                let g_v2b = 1.65 + gain_taper * 8.5;

                // Exact 33k slope / 470pF / 22nF / 22nF TMB
                let a_ts_lo = one_pole_alpha_fast(115.0, fs);
                let a_ts_mid = one_pole_alpha_fast(640.0, fs);
                let a_ts_hi = one_pole_alpha_fast(2500.0, fs);
                let g_ts_lo = 0.32 + b_norm * 0.88;
                let g_ts_mid = 0.42 + m_norm * 1.02;
                let g_ts_hi = 0.34 + t_norm * 1.18;
                let ts_makeup = if chan == 2 { 0.96 } else { 0.90 };

                let a_nfb = one_pole_alpha_fast(1900.0, fs);
                let a_depth = one_pole_alpha_fast(95.0, fs);
                let a_cut = one_pole_alpha_fast(if chan == 2 { 15_500.0 } else { 14_000.0 }, fs);
                let pi_drive = match chan {
                    2 => 0.88,
                    1 => 1.18,
                    _ => 1.40,
                };
                let push_hard = if chan == 2 { 0.95 } else { 1.30 };
                let pwr_drive = m_drive * pi_drive;
                let pres_g = pres_norm * (0.65 - 0.35 * 0.35);
                let depth_boost = depth_norm * 0.42 + m_nfb_bloom * 0.6;
                let master_g = m_comp * match chan {
                    2 => 0.240,
                    1 => 0.132,
                    _ => 0.134,
                };

                let pwr_pc = PowerStagePrecomp::new(push_hard, 0.28);
                let asym_c2_a = TriodeAsym::from_bias(0.06);
                let asym_c2_b = TriodeAsym::from_bias(0.05);
                let asym_c1_a = TriodeAsym::from_bias(0.10);
                let asym_c1_b = TriodeAsym::from_bias(0.14);
                let asym_c0_a = TriodeAsym::from_bias(0.12);
                let asym_c0_b = TriodeAsym::from_bias(0.14);
                let asym_c0_od = TriodeAsym::from_bias(0.48);
                let asym_c0_v2b = TriodeAsym::from_bias(0.16);

                for sample in buf.iter_mut() {
                    let dry = if sample.is_finite() { *sample } else { 0.0 };
                    pk_in = pk_in.max(dry.abs());
                    let (u_even, u_odd) = st.os2.upsample(dry);
                    let mut os_out = [0.0f32; 2];
                    for (k, u0) in [u_even, u_odd].into_iter().enumerate() {
                        st.in_hpf += a_in * (u0 - st.in_hpf);
                        let hp = u0 - st.in_hpf;
                        let sig_in = if bright_wt > 0.0 {
                            st.bright_lp += a_br * (hp - st.bright_lp);
                            hp + (hp - st.bright_lp) * bright_wt
                        } else {
                            hp
                        };
                        os_out[k] = match chan {
                            2 => {
                                let v1a = st.pre[0].process_fast_precomp(sig_in, g_in, 1.0 / 1.35, 1.35, a_fk, 0.25, a_cc, a_mil, asym_c2_a);
                                pk_st[0] = pk_st[0].max(v1a.abs());
                                let v1b = st.pre[1].process_fast_precomp(v1a, 1.85 + gain_taper * 1.4, 1.0 / 1.35, 1.35, a_fk, 0.20, a_cc, a_mil, asym_c2_b);
                                pk_st[1] = pk_st[1].max(v1b.abs());
                                v1b
                            }
                            1 => {
                                let v1a = st.pre[0].process_fast_precomp(sig_in, g_in, 1.0, 1.0, a_fk, 0.70, a_cc, a_mil, asym_c1_a);
                                pk_st[0] = pk_st[0].max(v1a.abs());
                                let v1b = st.pre[1].process_fast_precomp(v1a, 3.6 + gain_taper * 4.5, 1.0, 1.0, a_fk, 0.55, a_cc, a_mil, asym_c1_b);
                                pk_st[1] = pk_st[1].max(v1b.abs());
                                st.process_cf(v1b)
                            }
                            _ => {
                                let v1a = st.pre[0].process_fast_precomp(sig_in, g_in, 1.0, 1.0, a_fk, 0.75, a_cc, a_mil, asym_c0_a);
                                pk_st[0] = pk_st[0].max(v1a.abs());
                                let v1b = st.pre[1].process_fast_precomp(v1a, g_v1b, 1.0, 1.0, a_fk, 0.65, a_cc, a_mil, asym_c0_b);
                                pk_st[1] = pk_st[1].max(v1b.abs());
                                // Nested 4x OS around 39k cold clipper (`V2B`) for glass-smooth high-gain harmonics!
                                let (c0, c1) = st.os4.upsample(v1b);
                                let y0 = st.pre[2].process_fast_precomp(c0, g_od, 1.0, 1.0, 0.1, 0.0, a_cc4, a_snub4, asym_c0_od);
                                let y1 = st.pre[2].process_fast_precomp(c1, g_od, 1.0, 1.0, 0.1, 0.0, a_cc4, a_snub4, asym_c0_od);
                                let v2a = st.os4.downsample(y0, y1);
                                pk_st[2] = pk_st[2].max(v2a.abs());
                                let v2b = st.pre[3].process_fast_precomp(v2a, g_v2b, 1.0, 1.0, a_fk, 0.45, a_cc, a_mil, asym_c0_v2b);
                                st.process_cf(v2b)
                            }
                        };
                    }
                    let pre_ds = st.os2.downsample(os_out[0], os_out[1]);
                    *sample = st.tmb.process_fast(pre_ds, a_ts_lo, a_ts_mid, a_ts_hi, g_ts_lo, g_ts_mid, g_ts_hi, ts_makeup);
                }
                (
                    master_g,
                    PowerStageBlockCfg {
                        pwr_drive,
                        pc: pwr_pc,
                        bias_asym: m_warm_asym * 0.85,
                        sag_amt: 0.24,
                        sag_atk: 0.020,
                        sag_dec: 0.9995,
                        variac_scale: 1.0,
                        a_nfb,
                        pres_g,
                        a_depth,
                        depth_boost,
                        a_cut,
                        ot_sat: 0.28,
                        a_ot_hpf,
                        a_ot_lpf: a_ot_lpf_hi,
                    },
                )
            }
            BuiltinAmpId::DualTreadCh1 => {
                // Dual Tread Ch1 (`Clean | Pushed`) + `Silicon | 5U4 Tube` + `Bold | Spongy` Variac
                // + `6L6GC | EL34` + Reactive Cab Load.
                let pushed = p6 >= 0.5;
                let tube_rect = p7 >= 0.5;
                let el34_tubes = p8 >= 0.5;
                let spongy = p9 >= 0.5; // Variac ~15% B+ voltage drop
                let cab_load = cab_load_for_match_param(amp, p10);
                st.power.reactive.configure(cab_load, 0.68, pres_norm, fs);

                let a_in = one_pole_alpha_fast(22.0, fs_os2);
                let a_fk = one_pole_alpha_fast(if pushed { 42.0 } else { 7.0 }, fs_os2); // 1.5k || 15uF
                let a_cc = one_pole_alpha_fast(if pushed { 20.0 } else { 7.2 }, fs_os2);
                let a_mil = one_pole_alpha_fast(if pushed { 12_400.0 } else { 14_500.0 }, fs_os2);
                let g_v1a = if pushed { 3.2 + gain_taper * 18.0 } else { 1.9 + gain_taper * 9.5 };
                let g_v1b = if pushed { 2.4 + gain_taper * 3.8 } else { 1.65 + gain_taper * 1.4 };

                let a_ts_lo = one_pole_alpha_fast(115.0, fs_os2);
                let a_ts_mid = one_pole_alpha_fast(480.0, fs_os2);
                let a_ts_hi = one_pole_alpha_fast(2250.0, fs_os2);
                let g_ts_lo = 0.34 + b_norm * 0.86;
                let g_ts_mid = if pushed { 0.36 + m_norm * 0.92 } else { 0.24 + m_norm * 0.80 };
                let g_ts_hi = 0.32 + t_norm * 1.12;
                let ts_makeup = if pushed { 1.02 } else { 1.04 };

                let a_nfb = one_pole_alpha_fast(1950.0, fs);
                let a_cut = one_pole_alpha_fast(if el34_tubes { 14_200.0 } else { 15_500.0 }, fs);
                let sag_amt = if tube_rect { 0.64 } else { 0.14 };
                let sag_atk = if tube_rect { 0.032 } else { 0.016 };
                let sag_dec = if tube_rect { 0.9994 } else { 0.9986 };
                let variac = if spongy { 0.85 } else { 1.0 };
                let push_hard = (if el34_tubes { 1.18 } else { 0.96 }) * if spongy { 1.12 } else { 1.0 };
                let ot_sat = if el34_tubes { 0.34 } else { 0.20 };
                let pwr_drive = m_drive * if pushed { 1.05 } else { 0.78 };
                let pres_g = pres_norm * 0.52;
                let master_g = m_comp * if pushed { 0.240 } else { 0.285 };

                let pwr_pc = PowerStagePrecomp::new(push_hard, ot_sat);
                let asym_v1a = TriodeAsym::from_bias(0.08);
                let asym_v1b = TriodeAsym::from_bias(0.07);
                let asym_v2 = TriodeAsym::from_bias(0.12);

                for sample in buf.iter_mut() {
                    let dry = if sample.is_finite() { *sample } else { 0.0 };
                    pk_in = pk_in.max(dry.abs());
                    let (u_even, u_odd) = st.os2.upsample(dry);
                    let mut os_out = [0.0f32; 2];
                    for (k, u0) in [u_even, u_odd].into_iter().enumerate() {
                        st.in_hpf += a_in * (u0 - st.in_hpf);
                        let hp_in = u0 - st.in_hpf;
                        let v1a = st.pre[0].process_fast_precomp(hp_in, g_v1a, 1.0, 1.0, a_fk, 0.30, a_cc, a_mil, asym_v1a);
                        pk_st[0] = pk_st[0].max(v1a.abs());
                        let ts = st.tmb.process_fast(v1a, a_ts_lo, a_ts_mid, a_ts_hi, g_ts_lo, g_ts_mid, g_ts_hi, ts_makeup);
                        let mut out_pre = st.pre[1].process_fast_precomp(ts, g_v1b, 1.0, 1.0, a_fk, 0.25, a_cc, a_mil, asym_v1b);
                        pk_st[1] = pk_st[1].max(out_pre.abs());
                        if pushed {
                            out_pre = st.pre[2].process_fast_precomp(out_pre, 1.95 + gain_taper * 2.2, 1.0, 1.0, a_fk, 0.35, a_cc, a_mil, asym_v2);
                            pk_st[2] = pk_st[2].max(out_pre.abs());
                        }
                        os_out[k] = out_pre;
                    }
                    let x_p = st.os2.downsample(os_out[0], os_out[1]);
                    *sample = x_p;
                }
                (
                    master_g,
                    PowerStageBlockCfg {
                        pwr_drive,
                        pc: pwr_pc,
                        bias_asym: m_warm_asym * 0.75,
                        sag_amt,
                        sag_atk,
                        sag_dec,
                        variac_scale: variac,
                        a_nfb,
                        pres_g,
                        a_depth: one_pole_alpha_fast(95.0, fs),
                        depth_boost: m_nfb_bloom * 0.45,
                        a_cut,
                        ot_sat,
                        a_ot_hpf,
                        a_ot_lpf: a_ot_lpf_hi,
                    },
                )
            }
            BuiltinAmpId::DualTreadCh2 | BuiltinAmpId::DualTreadCh3 => {
                // Dual Tread High-Gain Head — Ch2 (Amber) & Ch3 (Red):
                //   V1A (100k, 1.5k/15uF) -> V1B (Rp=220k, Rk=1.8k/1uF) -> 1MA Gain
                //   -> V2A (100k, 1.8k) -> 470k/470pF peaker -> 22nF (Ch2 4.7nF / Ch3 2.2nF tightening)
                //   -> V3A 39k unbypassed cold clipper (4x nested OS + ADAA1!) -> 22nF -> 470k divider
                //   -> V3B/V4 100k DC Cathode Follower -> Tread TMB (33k, 250pF/22nF/22nF) -> Channel Master
                //   -> Raw (47k+100nF NFB) | Vintage (~9dB NFB + NFB Pres) | Modern (0 dB NFB + Ch2 25k/1.6kHz or Ch3 100k/2.24kHz)
                //   -> Bold | Spongy Variac + Silicon | 5U4 Tube + 6L6GC | EL34 -> 4x12 Oversized Reactive Load!
                let is_ch3 = matches!(amp, BuiltinAmpId::DualTreadCh3);
                let mode = (p6.clamp(0.0, 2.0) + 0.5) as usize; // 0=Raw, 1=Vintage, 2=Modern
                let tube_rect = p7 >= 0.5;
                let el34_tubes = p8 >= 0.5;
                let spongy = p9 >= 0.5;
                let cab_load = cab_load_for_match_param(amp, p10);
                // Modern disconnects global NFB (`0.0`) -> full +7.8 dB 88 Hz Oversized 4x12 chest-thump!
                let nfb_damp = match mode {
                    1 => 0.72, // Vintage closed-loop NFB (~9 dB)
                    0 => 0.42, // Raw fixed 47k+100nF NFB
                    _ => 0.0,  // Modern: NFB disconnected!
                };
                st.power.reactive.configure(cab_load, nfb_damp, pres_norm, fs);

                let a_in = one_pole_alpha_fast(if is_ch3 { 48.0 } else { 42.0 }, fs_os2);
                let a_br = one_pole_alpha_fast(if is_ch3 { 2400.0 } else { 1500.0 }, fs_os2);
                let bright_wt = (if is_ch3 { 0.44 } else { 0.22 }) * (1.0 - gain_norm.min(0.75) * 0.65);
                let a_fk_in = one_pole_alpha_fast(7.0, fs_os2);  // V1A 1.5k || 15uF
                let a_fk_b = one_pole_alpha_fast(88.4, fs_os2);  // V1B 1.8k || 1uF
                let a_cc_v1a = one_pole_alpha_fast(if is_ch3 { 42.0 } else { 32.0 }, fs_os2);
                let a_cc_inter = one_pole_alpha_fast(if is_ch3 { 95.0 } else { 72.0 }, fs_os2);
                let a_cc = one_pole_alpha_fast(7.2, fs_os2);
                let a_cc4 = one_pole_alpha_fast(7.2, fs_os2 * 2.0);
                let a_peak = one_pole_alpha_fast(721.0, fs_os2);
                let a_mil = one_pole_alpha_fast(if is_ch3 { 9_200.0 } else { 7_800.0 }, fs_os2);
                let a_snub4 = one_pole_alpha_fast(5_200.0, fs_os2 * 2.0);

                let raw_scale = if mode == 0 { 0.44 } else { 1.0 };
                let g_v1a = (1.15 + gain_norm * 3.0) * if is_ch3 { 1.12 } else { 1.0 };
                let g_v1b = (0.24 + gain_taper * 5.8) * if mode == 0 { 0.55 } else { 1.0 }; // Rp=220k V1B
                let g_v2a = (0.85 + gain_taper * 4.2) * raw_scale;
                let g_v3a = (1.10 + gain_taper * 4.5) * if is_ch3 { 1.10 } else { 1.0 };

                let a_ts_lo = one_pole_alpha_fast(125.0, fs);
                let a_ts_mid = one_pole_alpha_fast(560.0, fs);
                let a_ts_hi = one_pole_alpha_fast(if is_ch3 { 2750.0 } else { 2300.0 }, fs);
                let g_ts_lo = 0.48 + b_norm * 1.02;
                let g_ts_mid = 0.34 + m_norm * 0.98;
                let g_ts_hi = (0.36 + t_norm * 1.24) * if is_ch3 { 1.08 } else { 1.0 };
                let ts_makeup = 0.94;

                // Post-EQ Modern/Raw Presence axis: Ch2 Amber 25k @ 1.6 kHz vs Ch3 Red 100k @ 2.24 kHz
                let mod_axis_hz = if is_ch3 { 2240.0 } else { 1600.0 };
                let pres_01 = (pres * 0.01).clamp(0.0, 1.0);
                let post_cut_fc = if mode == 1 {
                    if is_ch3 { 11_800.0 } else { 9800.0 }
                } else if is_ch3 {
                    mod_axis_hz + pres_01 * pres_01 * 12_800.0
                } else {
                    mod_axis_hz + pres_01 * pres_01 * 8000.0
                };
                let a_cut = one_pole_alpha_fast(post_cut_fc, fs);
                let a_nfb = one_pole_alpha_fast(1900.0, fs);
                let nfb_pres_shelf = match mode {
                    1 => pres_norm * 0.62,
                    0 => -0.10,
                    _ => 0.0,
                };
                let modern_thump = if mode == 2 { 0.16 } else { 0.0 };
                let a_thump = one_pole_alpha_fast(105.0, fs);

                let sag_amt = if tube_rect { 0.64 } else { 0.14 };
                let sag_atk = if tube_rect { 0.035 } else { 0.016 };
                let sag_dec = if tube_rect { 0.9994 } else { 0.9985 };
                let variac = if spongy { 0.85 } else { 1.0 };
                let push_hard = (if el34_tubes { 1.38 } else { 1.18 })
                    * if mode == 2 { 1.14 } else { 1.0 }
                    * if spongy { 1.10 } else { 1.0 };
                let ot_sat = if el34_tubes { 0.36 } else { 0.24 };
                let pi_drive = match mode {
                    0 => 1.10,
                    1 => 1.30,
                    _ => 1.50 + 0.16 * gain_norm,
                };
                let pwr_drive = m_drive * pi_drive;
                let master_g = m_comp * match (is_ch3, mode) {
                    (_, 0) => 0.185,
                    (false, 1) => 0.172,
                    (true, 1) => 0.166,
                    (false, _) => 0.154,
                    (true, _) => 0.150,
                };

                let pwr_pc = PowerStagePrecomp::new(push_hard, ot_sat);
                let asym_v1a = TriodeAsym::from_bias(0.12);
                let asym_v1b = TriodeAsym::from_bias(0.14);
                let asym_v2a = TriodeAsym::from_bias(0.16);
                let asym_v3a = TriodeAsym::from_bias(0.34);

                for sample in buf.iter_mut() {
                    let dry = if sample.is_finite() { *sample } else { 0.0 };
                    pk_in = pk_in.max(dry.abs());
                    let (u_even, u_odd) = st.os2.upsample(dry);
                    let mut os_out = [0.0f32; 2];
                    for (k, u0) in [u_even, u_odd].into_iter().enumerate() {
                        st.in_hpf += a_in * (u0 - st.in_hpf);
                        let hp = u0 - st.in_hpf;
                        st.bright_lp += a_br * (hp - st.bright_lp);
                        let sig_in = hp + (hp - st.bright_lp) * bright_wt;

                        let v1a = st.pre[0].process_fast_precomp(sig_in, g_v1a, 1.0, 1.0, a_fk_in, 0.35, a_cc_v1a, a_mil, asym_v1a);
                        pk_st[0] = pk_st[0].max(v1a.abs());
                        let v1b = st.pre[1].process_fast_precomp(v1a, g_v1b, 1.0, 1.0, a_fk_b, 0.72, a_cc_inter, a_mil, asym_v1b);
                        pk_st[1] = pk_st[1].max(v1b.abs());

                        st.peaker_lp += a_peak * (v1b - st.peaker_lp);
                        let pk = v1b * 0.64 + (v1b - st.peaker_lp) * 0.78;
                        let v2a = st.pre[2].process_fast_precomp(pk, g_v2a, 1.0, 1.0, a_fk_b, 0.48, a_cc, a_mil, asym_v2a);
                        // Nested 4x OS around iconic 39k cold clipper (`V3A`) for surgical palm-mute definition!
                        let (c0, c1) = st.os4.upsample(v2a);
                        let y0 = st.pre[3].process_fast_precomp(c0, g_v3a, 1.0, 1.0, 0.1, 0.0, a_cc4, a_snub4, asym_v3a);
                        let y1 = st.pre[3].process_fast_precomp(c1, g_v3a, 1.0, 1.0, 0.1, 0.0, a_cc4, a_snub4, asym_v3a);
                        let v3a = st.os4.downsample(y0, y1);
                        pk_st[2] = pk_st[2].max(v3a.abs());
                        os_out[k] = st.process_cf(v3a);
                    }
                    let pre_ds = st.os2.downsample(os_out[0], os_out[1]);
                    *sample = st.tmb.process_fast(pre_ds, a_ts_lo, a_ts_mid, a_ts_hi, g_ts_lo, g_ts_mid, g_ts_hi, ts_makeup);
                }
                (
                    master_g,
                    PowerStageBlockCfg {
                        pwr_drive,
                        pc: pwr_pc,
                        bias_asym: m_warm_asym * if mode == 2 { 0.75 } else { 0.90 },
                        sag_amt,
                        sag_atk,
                        sag_dec,
                        variac_scale: variac,
                        a_nfb,
                        pres_g: nfb_pres_shelf,
                        a_depth: a_thump,
                        depth_boost: modern_thump + m_nfb_bloom * 0.65,
                        a_cut,
                        ot_sat,
                        a_ot_hpf,
                        a_ot_lpf: a_ot_lpf_hi,
                    },
                )
            }
            BuiltinAmpId::BritDom30 => {
                // Brit Dom 30 (Clean/Edge): ECC83/EF86-style tight voiced preamp -> chime TMB
                // -> cathode-biased push-pull EL84 power stage with sweet sag & Tone Cut.
                let bright_ch = p6 >= 0.5;
                let bright_on = p7 >= 0.5;
                let tube_rect = p8 >= 0.5;
                let cab_load = cab_load_for_match_param(amp, p9);
                st.power.reactive.configure(cab_load, 0.72, pres_norm, fs);

                let a_in = one_pole_alpha_fast(if bright_ch { 95.0 } else { 58.0 }, fs_os2);
                let a_br = one_pole_alpha_fast(2350.0, fs_os2);
                let a_fk = one_pole_alpha_fast(5.6, fs_os2);
                let a_cc = one_pole_alpha_fast(24.0, fs_os2);
                let a_mil = one_pole_alpha_fast(11_200.0, fs_os2);
                let g_v1 = (2.15 + gain_taper * 14.0) * if bright_ch { 1.18 } else { 1.0 };
                let g_v2 = 1.75 + gain_taper * 3.8;
                let bright_wt = if bright_on { 0.85 * (1.0 - gain_norm * 0.85) } else { 0.0 };

                let a_ts_lo = one_pole_alpha_fast(125.0, fs_os2);
                let a_ts_mid = one_pole_alpha_fast(620.0, fs_os2);
                let a_ts_hi = one_pole_alpha_fast(2500.0, fs_os2);
                let g_ts_lo = 0.28 + b_norm * 0.80;
                let g_ts_mid = 0.24 + m_norm * 0.76;
                let g_ts_hi = 0.30 + t_norm * 1.12;

                let cut_fc = (11_800.0 - pres * 92.0).clamp(1400.0, 11_800.0);
                let pwr_pc = PowerStagePrecomp::new(1.10, 0.34);
                let asym1 = TriodeAsym::from_bias(0.14);
                let asym2 = TriodeAsym::from_bias(0.20);
                for sample in buf.iter_mut() {
                    let dry = if sample.is_finite() { *sample } else { 0.0 };
                    pk_in = pk_in.max(dry.abs());
                    let (u_even, u_odd) = st.os2.upsample(dry);
                    let mut os_out = [0.0f32; 2];
                    for (k, u0) in [u_even, u_odd].into_iter().enumerate() {
                        st.in_hpf += a_in * (u0 - st.in_hpf);
                        let hp = u0 - st.in_hpf;
                        let sig = if bright_wt > 0.0 {
                            st.bright_lp += a_br * (hp - st.bright_lp);
                            hp + (hp - st.bright_lp) * bright_wt
                        } else {
                            hp
                        };
                        let v1 = st.pre[0].process_fast_precomp(sig, g_v1, 1.0, 1.0, a_fk, 0.32, a_cc, a_mil, asym1);
                        pk_st[0] = pk_st[0].max(v1.abs());
                        let v2 = st.pre[1].process_fast_precomp(v1, g_v2, 1.0, 1.0, a_fk, 0.28, a_cc, a_mil, asym2);
                        pk_st[1] = pk_st[1].max(v2.abs());
                        os_out[k] = st.tmb.process_fast(v2, a_ts_lo, a_ts_mid, a_ts_hi, g_ts_lo, g_ts_mid, g_ts_hi, 0.98);
                    }
                    *sample = st.os2.downsample(os_out[0], os_out[1]);
                }
                (
                    m_comp * 0.255,
                    PowerStageBlockCfg {
                        pwr_drive: m_drive * 1.18,
                        pc: pwr_pc,
                        bias_asym: m_warm_asym * 0.72,
                        sag_amt: if tube_rect { 0.56 } else { 0.28 },
                        sag_atk: 0.022,
                        sag_dec: if tube_rect { 0.9992 } else { 0.9995 },
                        variac_scale: 1.0,
                        a_nfb: one_pole_alpha_fast(1800.0, fs),
                        pres_g: 0.0,
                        a_depth: one_pole_alpha_fast(100.0, fs),
                        depth_boost: m_nfb_bloom * 0.35,
                        a_cut: one_pole_alpha_fast(cut_fc, fs),
                        ot_sat: 0.34,
                        a_ot_hpf,
                        a_ot_lpf: a_ot_lpf_hi,
                    },
                )
            }
            BuiltinAmpId::Tweed59 => {
                // Tweed 59 (Clean/Warm Bloom): 4x10 cathode-follower passive TMB stack,
                // warm midrange focus, pronounced 5AR4 tube-rectifier sag & bloom.
                let norm_in = p6 >= 0.5;
                let bright_on = p7 >= 0.5;
                let tight_rect = p8 >= 0.5;
                let cab_load = cab_load_for_match_param(amp, p9);
                st.power.reactive.configure(cab_load, 0.68, pres_norm, fs);

                let a_in = one_pole_alpha_fast(if norm_in { 36.0 } else { 62.0 }, fs_os2);
                let a_br = one_pole_alpha_fast(1900.0, fs_os2);
                let a_fk = one_pole_alpha_fast(4.8, fs_os2);
                let a_cc = one_pole_alpha_fast(18.0, fs_os2);
                let a_mil = one_pole_alpha_fast(9600.0, fs_os2);
                let g_v1 = (2.25 + gain_taper * 15.0) * if norm_in { 0.92 } else { 1.12 };
                let g_v2 = 1.9 + gain_taper * 4.2;
                let bright_wt = if bright_on { 0.72 * (1.0 - gain_norm * 0.85) } else { 0.0 };

                let a_ts_lo = one_pole_alpha_fast(135.0, fs_os2);
                let a_ts_mid = one_pole_alpha_fast(560.0, fs_os2);
                let a_ts_hi = one_pole_alpha_fast(2100.0, fs_os2);
                let g_ts_lo = 0.34 + b_norm * 0.84;
                let g_ts_mid = 0.32 + m_norm * 0.84;
                let g_ts_hi = 0.24 + t_norm * 1.00;

                let pwr_pc = PowerStagePrecomp::new(1.08, 0.44);
                let asym1 = TriodeAsym::from_bias(0.18);
                let asym2 = TriodeAsym::from_bias(0.24);
                for sample in buf.iter_mut() {
                    let dry = if sample.is_finite() { *sample } else { 0.0 };
                    pk_in = pk_in.max(dry.abs());
                    let (u_even, u_odd) = st.os2.upsample(dry);
                    let mut os_out = [0.0f32; 2];
                    for (k, u0) in [u_even, u_odd].into_iter().enumerate() {
                        st.in_hpf += a_in * (u0 - st.in_hpf);
                        let hp = u0 - st.in_hpf;
                        let sig = if bright_wt > 0.0 {
                            st.bright_lp += a_br * (hp - st.bright_lp);
                            hp + (hp - st.bright_lp) * bright_wt
                        } else {
                            hp
                        };
                        let v1 = st.pre[0].process_fast_precomp(sig, g_v1, 1.0, 1.0, a_fk, 0.35, a_cc, a_mil, asym1);
                        pk_st[0] = pk_st[0].max(v1.abs());
                        let v2 = st.pre[1].process_fast_precomp(v1, g_v2, 1.0, 1.0, a_fk, 0.32, a_cc, a_mil, asym2);
                        let cf = st.process_cf(v2);
                        pk_st[1] = pk_st[1].max(cf.abs());
                        os_out[k] = st.tmb.process_fast(cf, a_ts_lo, a_ts_mid, a_ts_hi, g_ts_lo, g_ts_mid, g_ts_hi, 0.96);
                    }
                    *sample = st.os2.downsample(os_out[0], os_out[1]);
                }
                (
                    m_comp * 0.250,
                    PowerStageBlockCfg {
                        pwr_drive: m_drive * 1.22,
                        pc: pwr_pc,
                        bias_asym: m_warm_asym * 0.85,
                        sag_amt: if tight_rect { 0.26 } else { 0.62 },
                        sag_atk: 0.026,
                        sag_dec: if tight_rect { 0.9995 } else { 0.9991 },
                        variac_scale: 0.98,
                        a_nfb: one_pole_alpha_fast(1700.0, fs),
                        pres_g: pres_norm * 0.55,
                        a_depth: one_pole_alpha_fast(110.0, fs),
                        depth_boost: 0.10 + m_nfb_bloom * 0.55,
                        a_cut: one_pole_alpha_fast(10_800.0, fs),
                        ot_sat: 0.44,
                        a_ot_hpf,
                        a_ot_lpf: a_ot_lpf_mid,
                    },
                )
            }
            BuiltinAmpId::BritPlex68 => {
                // Brit Plex 68 (Crunch): 4-input jumper bright/normal parallel blend
                // -> cascaded EL34 power stage with bright cap & touch-sensitive crunch.
                let in_sel = (p6 + 0.5) as usize; // 0=Jumper, 1=Bright, 2=Normal
                let bright_on = p7 >= 0.5;
                let boost_on = p8 >= 0.5;
                let cab_load = cab_load_for_match_param(amp, p9);
                st.power.reactive.configure(cab_load, 0.78, pres_norm, fs);

                let a_in_br = one_pole_alpha_fast(135.0, fs_os2);
                let a_in_nm = one_pole_alpha_fast(45.0, fs_os2);
                let a_br = one_pole_alpha_fast(1850.0, fs_os2);
                let a_fk = one_pole_alpha_fast(6.4, fs_os2);
                let a_cc = one_pole_alpha_fast(28.0, fs_os2);
                let a_mil = one_pole_alpha_fast(8200.0, fs_os2);
                let boost_g = if boost_on { 1.48 } else { 1.0 };
                let g_v1 = (1.35 + gain_taper * 22.0) * boost_g;
                let g_v2 = (1.25 + gain_taper * 8.2) * if boost_on { 1.18 } else { 1.0 };
                let bright_wt = if bright_on { 0.82 * (1.0 - gain_norm * 0.82) } else { 0.0 };

                let a_ts_lo = one_pole_alpha_fast(125.0, fs_os2);
                let a_ts_mid = one_pole_alpha_fast(650.0, fs_os2);
                let a_ts_hi = one_pole_alpha_fast(2350.0, fs_os2);
                let g_ts_lo = 0.28 + b_norm * 0.85;
                let g_ts_mid = 0.30 + m_norm * 0.88;
                let g_ts_hi = 0.30 + t_norm * 1.14;

                let pwr_pc = PowerStagePrecomp::new(1.30, 0.40);
                let asym1 = TriodeAsym::from_bias(0.24);
                let asym2 = TriodeAsym::from_bias(0.32);
                for sample in buf.iter_mut() {
                    let dry = if sample.is_finite() { *sample } else { 0.0 };
                    pk_in = pk_in.max(dry.abs());
                    let (u_even, u_odd) = st.os2.upsample(dry);
                    let mut os_out = [0.0f32; 2];
                    for (k, u0) in [u_even, u_odd].into_iter().enumerate() {
                        st.in_hpf += a_in_br * (u0 - st.in_hpf);
                        st.boost_hpf += a_in_nm * (u0 - st.boost_hpf);
                        let br_ch = u0 - st.in_hpf;
                        let nm_ch = u0 - st.boost_hpf;
                        let mixed = match in_sel {
                            1 => br_ch,
                            2 => nm_ch,
                            _ => br_ch * 0.62 + nm_ch * 0.48, // 4-input jumper blend
                        };
                        let sig = if bright_wt > 0.0 {
                            st.bright_lp += a_br * (mixed - st.bright_lp);
                            mixed + (mixed - st.bright_lp) * bright_wt
                        } else {
                            mixed
                        };
                        let v1 = st.pre[0].process_fast_precomp(sig, g_v1, 1.0, 1.0, a_fk, 0.42, a_cc, a_mil, asym1);
                        pk_st[0] = pk_st[0].max(v1.abs());
                        let v2 = st.pre[1].process_fast_precomp(v1, g_v2, 1.0, 1.0, a_fk, 0.36, a_cc, a_mil, asym2);
                        let cf = st.process_cf(v2);
                        pk_st[1] = pk_st[1].max(cf.abs());
                        os_out[k] = st.tmb.process_fast(cf, a_ts_lo, a_ts_mid, a_ts_hi, g_ts_lo, g_ts_mid, g_ts_hi, 0.96);
                    }
                    *sample = st.os2.downsample(os_out[0], os_out[1]);
                }
                (
                    m_comp * 0.215,
                    PowerStageBlockCfg {
                        pwr_drive: m_drive * 1.34,
                        pc: pwr_pc,
                        bias_asym: m_warm_asym * 0.88,
                        sag_amt: 0.42,
                        sag_atk: 0.020,
                        sag_dec: 0.9994,
                        variac_scale: 1.0,
                        a_nfb: one_pole_alpha_fast(1850.0, fs),
                        pres_g: pres_norm * 0.68,
                        a_depth: one_pole_alpha_fast(95.0, fs),
                        depth_boost: 0.10 + m_nfb_bloom * 0.55,
                        a_cut: one_pole_alpha_fast(9800.0, fs),
                        ot_sat: 0.40,
                        a_ot_hpf,
                        a_ot_lpf: a_ot_lpf_mid,
                    },
                )
            }
            BuiltinAmpId::UsHigh65 => {
                // US High 65 (High Gain): 5-stage cascaded triode with tight low-cut coupling caps,
                // 39k cold-clipper (4x OS), tight 6L6GC Resonance & Presence.
                let res_norm = if p6.is_finite() { p6.clamp(0.0, 100.0) * 0.01 } else { 0.5 };
                let bright_on = p7 >= 0.5;
                let tight_on = p8 >= 0.5;
                let cab_load = cab_load_for_match_param(amp, p9);
                st.power.reactive.configure(cab_load, 0.82, pres_norm, fs);

                let a_in = one_pole_alpha_fast(if tight_on { 220.0 } else { 150.0 }, fs_os2);
                let a_br = one_pole_alpha_fast(2100.0, fs_os2);
                let a_fk = one_pole_alpha_fast(14.0, fs_os2);
                let a_cc = one_pole_alpha_fast(if tight_on { 115.0 } else { 78.0 }, fs_os2);
                let a_cc4 = one_pole_alpha_fast(85.0, fs_os2 * 2.0);
                let a_mil = one_pole_alpha_fast(7200.0, fs_os2);
                let a_snub4 = one_pole_alpha_fast(13_500.0, fs_os2 * 2.0);
                let a_peak = one_pole_alpha_fast(1350.0, fs_os2);
                let bright_wt = if bright_on { 0.85 * (1.0 - gain_norm * 0.65) } else { 0.0 };

                let g_v1a = 1.25 + gain_taper * 26.0;
                let g_v1b = 1.35 + gain_taper * 14.0;
                let g_v2a = 1.35 + gain_taper * 8.0;
                let g_v3a = 1.60 + gain_taper * 6.5;

                let a_ts_lo = one_pole_alpha_fast(108.0, fs_os2);
                let a_ts_mid = one_pole_alpha_fast(540.0, fs_os2);
                let a_ts_hi = one_pole_alpha_fast(2450.0, fs_os2);
                let g_ts_lo = 0.26 + b_norm * 0.92;
                let g_ts_mid = 0.20 + m_norm * 0.86;
                let g_ts_hi = 0.28 + t_norm * 1.18;

                let pwr_pc = PowerStagePrecomp::new(1.36, 0.22);
                let asym_a = TriodeAsym::from_bias(0.24);
                let asym_b = TriodeAsym::from_bias(0.36);
                let asym_c = TriodeAsym::from_bias(0.64); // 39k cold clipper
                for sample in buf.iter_mut() {
                    let dry = if sample.is_finite() { *sample } else { 0.0 };
                    pk_in = pk_in.max(dry.abs());
                    let (u_even, u_odd) = st.os2.upsample(dry);
                    let mut os_out = [0.0f32; 2];
                    for (k, u0) in [u_even, u_odd].into_iter().enumerate() {
                        st.in_hpf += a_in * (u0 - st.in_hpf);
                        let hp = u0 - st.in_hpf;
                        st.bright_lp += a_br * (hp - st.bright_lp);
                        let sig = hp + (hp - st.bright_lp) * bright_wt;

                        let v1a = st.pre[0].process_fast_precomp(sig, g_v1a, 1.0, 1.0, a_fk, 0.36, a_cc, a_mil, asym_a);
                        pk_st[0] = pk_st[0].max(v1a.abs());
                        let v1b = st.pre[1].process_fast_precomp(v1a, g_v1b, 1.0, 1.0, a_fk, 0.56, a_cc, a_mil, asym_b);
                        st.peaker_lp += a_peak * (v1b - st.peaker_lp);
                        let pk = v1b * 0.62 + (v1b - st.peaker_lp) * 0.82;
                        let v2a = st.pre[2].process_fast_precomp(pk, g_v2a, 1.0, 1.0, a_fk, 0.48, a_cc, a_mil, asym_b);
                        let (c0, c1) = st.os4.upsample(v2a);
                        let y0 = st.pre[3].process_fast_precomp(c0, g_v3a, 1.0, 1.0, 0.1, 0.0, a_cc4, a_snub4, asym_c);
                        let y1 = st.pre[3].process_fast_precomp(c1, g_v3a, 1.0, 1.0, 0.1, 0.0, a_cc4, a_snub4, asym_c);
                        let v3a = st.os4.downsample(y0, y1);
                        pk_st[2] = pk_st[2].max(v3a.abs());
                        let cf = st.process_cf(v3a);
                        os_out[k] = st.tmb.process_fast(cf, a_ts_lo, a_ts_mid, a_ts_hi, g_ts_lo, g_ts_mid, g_ts_hi, 0.90);
                    }
                    *sample = st.os2.downsample(os_out[0], os_out[1]);
                }
                (
                    m_comp * 0.168,
                    PowerStageBlockCfg {
                        pwr_drive: m_drive * 1.48,
                        pc: pwr_pc,
                        bias_asym: m_warm_asym * 0.80,
                        sag_amt: 0.16,
                        sag_atk: 0.018,
                        sag_dec: 0.9995,
                        variac_scale: 1.0,
                        a_nfb: one_pole_alpha_fast(2200.0, fs),
                        pres_g: pres_norm * 0.78,
                        a_depth: one_pole_alpha_fast(85.0, fs),
                        depth_boost: 0.06 + res_norm * 0.44 + m_nfb_bloom * 0.50,
                        a_cut: one_pole_alpha_fast(8600.0, fs),
                        ot_sat: 0.22,
                        a_ot_hpf,
                        a_ot_lpf: a_ot_lpf_hi,
                    },
                )
            }
            BuiltinAmpId::BoutiqueOds => {
                // Boutique ODS (Crunch/Smooth Lead): Clean input -> mid-focused TMB stack
                // -> cascaded warm OD stages -> smooth soft-knee bloom.
                let od_mode = p6 >= 0.5;
                let bright_on = p7 >= 0.5;
                let mid_boost = p8 >= 0.5;
                let cab_load = cab_load_for_match_param(amp, p9);
                st.power.reactive.configure(cab_load, 0.76, pres_norm, fs);

                let a_in = one_pole_alpha_fast(48.0, fs_os2);
                let a_br = one_pole_alpha_fast(2150.0, fs_os2);
                let a_fk = one_pole_alpha_fast(5.2, fs_os2);
                let a_cc = one_pole_alpha_fast(if od_mode { 28.0 } else { 12.0 }, fs_os2);
                let a_mil = one_pole_alpha_fast(if od_mode { 8400.0 } else { 11_800.0 }, fs_os2);
                let bright_wt = if bright_on { 0.80 * (1.0 - gain_norm * 0.82) } else { 0.0 };

                let g_v1 = (1.10 + gain_taper * 14.0) * if od_mode { 1.25 } else { 1.0 };
                let g_od1 = 1.05 + gain_taper * 9.0;
                let g_od2 = 1.00 + gain_taper * 4.5;
                let mid_eff = if mid_boost { (m_norm + 0.38).min(1.35) } else { m_norm };

                let a_ts_lo = one_pole_alpha_fast(125.0, fs_os2);
                let a_ts_mid = one_pole_alpha_fast(680.0, fs_os2);
                let a_ts_hi = one_pole_alpha_fast(2250.0, fs_os2);
                let g_ts_lo = 0.32 + b_norm * 0.82;
                let g_ts_mid = 0.32 + mid_eff * 0.88;
                let g_ts_hi = 0.28 + t_norm * 1.02;

                let pwr_pc = PowerStagePrecomp::new(0.98, 0.24);
                let asym1 = TriodeAsym::from_bias(0.10);
                let asym2 = TriodeAsym::from_bias(0.18);
                for sample in buf.iter_mut() {
                    let dry = if sample.is_finite() { *sample } else { 0.0 };
                    pk_in = pk_in.max(dry.abs());
                    let (u_even, u_odd) = st.os2.upsample(dry);
                    let mut os_out = [0.0f32; 2];
                    for (k, u0) in [u_even, u_odd].into_iter().enumerate() {
                        st.in_hpf += a_in * (u0 - st.in_hpf);
                        let hp = u0 - st.in_hpf;
                        let sig = if bright_wt > 0.0 {
                            st.bright_lp += a_br * (hp - st.bright_lp);
                            hp + (hp - st.bright_lp) * bright_wt
                        } else {
                            hp
                        };
                        let v1 = st.pre[0].process_fast_precomp(sig, g_v1, 1.0, 1.0, a_fk, 0.28, a_cc, a_mil, asym1);
                        pk_st[0] = pk_st[0].max(v1.abs());
                        let ts = st.tmb.process_fast(v1, a_ts_lo, a_ts_mid, a_ts_hi, g_ts_lo, g_ts_mid, g_ts_hi, 1.02);
                        let mut out_p = st.pre[1].process_fast_precomp(ts, 1.40, 1.0, 1.0, a_fk, 0.24, a_cc, a_mil, asym1);
                        if od_mode {
                            let od1 = st.pre[2].process_fast_precomp(out_p, g_od1, 1.0, 1.0, a_fk, 0.30, a_cc, a_mil, asym2);
                            out_p = st.pre[3].process_fast_precomp(od1, g_od2, 1.0, 1.0, a_fk, 0.26, a_cc, a_mil, asym2);
                            pk_st[2] = pk_st[2].max(out_p.abs());
                        }
                        os_out[k] = out_p;
                    }
                    *sample = st.os2.downsample(os_out[0], os_out[1]);
                }
                (
                    m_comp * if od_mode { 0.210 } else { 0.275 },
                    PowerStageBlockCfg {
                        pwr_drive: m_drive * 1.05,
                        pc: pwr_pc,
                        bias_asym: m_warm_asym * 0.70,
                        sag_amt: 0.26,
                        sag_atk: 0.022,
                        sag_dec: 0.9995,
                        variac_scale: 1.0,
                        a_nfb: one_pole_alpha_fast(2000.0, fs),
                        pres_g: pres_norm * 0.56,
                        a_depth: one_pole_alpha_fast(95.0, fs),
                        depth_boost: 0.06 + m_nfb_bloom * 0.45,
                        a_cut: one_pole_alpha_fast(10_500.0, fs),
                        ot_sat: 0.24,
                        a_ot_hpf,
                        a_ot_lpf: a_ot_lpf_hi,
                    },
                )
            }
            BuiltinAmpId::StudioBass15 | BuiltinAmpId::TubeBass300 => {
                // Dedicated Bass Tube Amps (`BASS15` 1x15 studio / `BS300` 300W 6550/KT88 head):
                // Flat-center Baxandall/James Bass & Treble + 5-pos Mid Shift + Ultra-Lo / Ultra-Hi switches.
                let is_300 = matches!(amp, BuiltinAmpId::TubeBass300);
                let mid_shift_idx = ((p6 + 0.5) as usize).min(4);
                let ultra_lo = p7 >= 0.5;
                let ultra_hi = p8 >= 0.5;
                let cab_load = cab_load_for_match_param(amp, p9);
                st.power.reactive.configure(cab_load, 0.80, pres_norm, fs);

                const MID_FREQS: [f32; 5] = [220.0, 450.0, 800.0, 1600.0, 3000.0];
                let mid_fc = MID_FREQS[mid_shift_idx];
                let a_in = one_pole_alpha_fast(22.0, fs_os2);
                let a_fk = one_pole_alpha_fast(3.8, fs_os2);
                let a_cc = one_pole_alpha_fast(12.0, fs_os2);
                let a_mil = one_pole_alpha_fast(if is_300 { 11_200.0 } else { 9800.0 }, fs_os2);
                let a_ulo = one_pole_alpha_fast(95.0, fs_os2);
                let a_uhi = one_pole_alpha_fast(2800.0, fs_os2);
                let g_v1 = 1.65 + gain_taper * if is_300 { 9.5 } else { 7.8 };
                let g_v2 = 1.45 + gain_taper * if is_300 { 3.2 } else { 2.5 };

                let a_ts_lo = one_pole_alpha_fast(92.0, fs_os2);
                let a_ts_mid = one_pole_alpha_fast(mid_fc, fs_os2);
                let a_ts_hi = one_pole_alpha_fast(2600.0, fs_os2);
                let g_ts_lo = (0.35 + b_norm * 0.95) * if ultra_lo { 1.38 } else { 1.0 };
                let g_ts_mid = (0.28 + m_norm * 0.88) * if ultra_lo { 0.82 } else { 1.0 };
                let g_ts_hi = (0.28 + t_norm * 0.96) * if ultra_hi { 1.48 } else { 1.0 };

                let pwr_pc = PowerStagePrecomp::new(if is_300 { 0.92 } else { 0.86 }, if is_300 { 0.34 } else { 0.30 });
                let asym = TriodeAsym::from_bias(if is_300 { 0.16 } else { 0.14 });
                for sample in buf.iter_mut() {
                    let dry = if sample.is_finite() { *sample } else { 0.0 };
                    pk_in = pk_in.max(dry.abs());
                    let (u_even, u_odd) = st.os2.upsample(dry);
                    let mut os_out = [0.0f32; 2];
                    for (k, u0) in [u_even, u_odd].into_iter().enumerate() {
                        st.in_hpf += a_in * (u0 - st.in_hpf);
                        let hp = u0 - st.in_hpf;
                        let mut shaped = hp;
                        if ultra_lo {
                            st.boost_hpf += a_ulo * (shaped - st.boost_hpf);
                            shaped += st.boost_hpf * 0.42;
                        }
                        if ultra_hi {
                            st.bright_lp += a_uhi * (shaped - st.bright_lp);
                            shaped += (shaped - st.bright_lp) * 0.55;
                        }
                        let v1 = st.pre[0].process_fast_precomp(shaped, g_v1, 1.0, 1.0, a_fk, 0.22, a_cc, a_mil, asym);
                        pk_st[0] = pk_st[0].max(v1.abs());
                        let ts = st.tmb.process_fast(v1, a_ts_lo, a_ts_mid, a_ts_hi, g_ts_lo, g_ts_mid, g_ts_hi, 0.96);
                        let v2 = st.pre[1].process_fast_precomp(ts, g_v2, 1.0, 1.0, a_fk, 0.20, a_cc, a_mil, asym);
                        pk_st[1] = pk_st[1].max(v2.abs());
                        os_out[k] = v2;
                    }
                    *sample = st.os2.downsample(os_out[0], os_out[1]);
                }
                (
                    m_comp * if is_300 { 0.255 } else { 0.270 },
                    PowerStageBlockCfg {
                        pwr_drive: m_drive * if is_300 { 0.98 } else { 0.92 },
                        pc: pwr_pc,
                        bias_asym: m_warm_asym * 0.65,
                        sag_amt: if is_300 { 0.14 } else { 0.22 },
                        sag_atk: 0.024,
                        sag_dec: if is_300 { 0.9996 } else { 0.9995 },
                        variac_scale: 1.0,
                        a_nfb: one_pole_alpha_fast(1800.0, fs),
                        pres_g: pres_norm * 0.50,
                        a_depth: one_pole_alpha_fast(68.0, fs),
                        depth_boost: if is_300 { 0.28 } else { 0.24 } + m_nfb_bloom * 0.45,
                        a_cut: one_pole_alpha_fast(if is_300 { 12_000.0 } else { 11_000.0 }, fs),
                        ot_sat: if is_300 { 0.34 } else { 0.30 },
                        a_ot_hpf: one_pole_alpha_fast(28.0, fs),
                        a_ot_lpf: a_ot_lpf_hi,
                    },
                )
            }
            BuiltinAmpId::AcousticStudioPre => {
                // Acoustic Studio Pre: high-headroom clean preamp with warm body resonance EQ,
                // anti-feedback SVF notch (`p3` freq 60..400Hz, `p5` depth 0..100%),
                // top-end air sheen (`p4`), gentle optical compression (`p6`), phase inv (`p7`),
                // and 80Hz low cut (`p8`). Default `Cab Match` (`p9`) = 0 (FlatResistive).
                let notch_norm = if mid.is_finite() { (mid * 0.01).clamp(0.0, 1.0) } else { 0.5 };
                let notch_fc = 60.0 + notch_norm * 340.0;
                let notch_depth = pres * 0.01;
                let comp_amt = p6.clamp(0.0, 100.0) * 0.01;
                let phase_sign = if p7 >= 0.5 { -1.0f32 } else { 1.0f32 };
                let low_cut_on = p8 >= 0.5;
                let cab_load = cab_load_for_match_param(amp, p9);
                st.power.reactive.configure(cab_load, 0.50, 0.0, fs);

                let a_in = one_pole_alpha_fast(if low_cut_on { 80.0 } else { 24.0 }, fs);
                let a_body = one_pole_alpha_fast(185.0, fs);
                let a_air = one_pole_alpha_fast(6500.0, fs);
                let body_g = (b_norm - 0.5) * 1.1;
                let air_g = (t_norm - 0.5) * 1.25;
                let pre_gain = (4.75 + gain_norm * 9.50) * phase_sign;

                // SVF notch coeffs reused on `st.cf_lp`, `st.cf_u` (bandpass state)
                let f_svf = (2.0 * fast_sin_cos_rad(core::f32::consts::PI * (notch_fc / fs).clamp(0.001, 0.15)).0).clamp(0.004, 0.5);
                let q_inv = 0.18; // sharp feedback-suppressor notch

                for sample in buf.iter_mut() {
                    let dry = if sample.is_finite() { *sample } else { 0.0 };
                    pk_in = pk_in.max(dry.abs());
                    st.in_hpf += a_in * (dry - st.in_hpf);
                    let mut x = (dry - st.in_hpf) * pre_gain;

                    // Body shelf & Air sheen
                    st.bright_lp += a_body * (x - st.bright_lp);
                    x += st.bright_lp * body_g;
                    st.peaker_lp += a_air * (x - st.peaker_lp);
                    x += (x - st.peaker_lp) * air_g;

                    // Anti-feedback SVF notch
                    if notch_depth > 0.01 {
                        let hp = x - st.cf_lp - q_inv * st.cf_u;
                        st.cf_u += f_svf * hp;
                        st.cf_lp += f_svf * st.cf_u;
                        x -= notch_depth * q_inv * st.cf_u;
                    }

                    // Gentle optical compression using `st.cf_f1` as envelope follower
                    let mag = x.abs();
                    if mag > st.cf_f1 {
                        st.cf_f1 += 0.004 * (mag - st.cf_f1);
                    } else {
                        st.cf_f1 += 0.00018 * (mag - st.cf_f1);
                    }
                    if comp_amt > 0.01 && st.cf_f1 > 0.20 {
                        let over = (st.cf_f1 - 0.20) * 3.5 * comp_amt;
                        let gr = 1.0 / (1.0 + over);
                        x *= gr * (1.0 + comp_amt * 0.28);
                    }

                    // Soft high-headroom rail clip so extreme inputs stay musical
                    let y = fast_tanh_wb(x * 2.2) * (1.0 / 2.2);
                    pk_st[0] = pk_st[0].max(y.abs());
                    *sample = y;
                }
                (
                    m_comp * 0.175,
                    PowerStageBlockCfg {
                        pwr_drive: m_drive * 1.0,
                        pc: PowerStagePrecomp::new(1.20, 0.0),
                        bias_asym: 0.0,
                        sag_amt: 0.0,
                        sag_atk: 0.0,
                        sag_dec: 0.9999,
                        variac_scale: 1.0,
                        a_nfb: one_pole_alpha_fast(2000.0, fs),
                        pres_g: 0.0,
                        a_depth: one_pole_alpha_fast(90.0, fs),
                        depth_boost: 0.0,
                        a_cut: one_pole_alpha_fast(18_500.0, fs),
                        ot_sat: 0.0,
                        a_ot_hpf: one_pole_alpha_fast(22.0, fs),
                        a_ot_lpf: a_ot_lpf_hi,
                    },
                )
            }
        };
        pk_st[3] = st.power.process_power_stage_block(buf, &pwr_cfg);
        st.power.reactive.process_block(buf);
        let mg = master_g_tail * 1.58;
        let mut dc_x = st.dc_x;
        let mut dc_y = st.dc_y;
        for sample in buf.iter_mut() {
            let wet = *sample * mg;
            let dc = wet - dc_x + 0.9985 * dc_y;
            dc_x = wet;
            dc_y = flush_subnormal(dc);
            let y = (soft_limit_wb(dc_y) * out_trim).clamp(-1.99, 1.99);
            pk_out = pk_out.max(y.abs());
            *sample = y;
        }
        st.dc_x = dc_x;
        st.dc_y = dc_y;
        if (ch & 1) == 0 {
            self.last_in_peak = pk_in.max(self.last_in_peak * 0.95);
            for i in 0..4 {
                self.last_stage_peaks[i] = pk_st[i].max(self.last_stage_peaks[i] * 0.95);
            }
            self.last_out_peak = pk_out.max(self.last_out_peak * 0.95);
        }
    }

    /// Processes a stereo audio block through built-in schematic whitebox amp `amp_idx` (`0..=4`) on Bank 0.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    pub fn process_builtin_stereo(
        &mut self,
        amp_idx: usize,
        left: &mut [f32],
        right: &mut [f32],
        slot_params: &[f32],
        route: u8,
    ) {
        self.process_builtin_stereo_bank(0, amp_idx, left, right, slot_params, route);
    }

    /// Processes a stereo audio block through built-in schematic whitebox amp `amp_idx` (`0..=4`) on bank `bank_idx` (`0..=1`),
    /// keeping L and R states completely isolated so dual different L/R amps never reset each other.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    pub fn process_builtin_stereo_bank(
        &mut self,
        bank_idx: usize,
        amp_idx: usize,
        left: &mut [f32],
        right: &mut [f32],
        slot_params: &[f32],
        route: u8,
    ) {
        if self.sample_rate == 0 {
            self.sample_rate = SAMPLE_RATE;
        }
        let n = left.len().min(right.len());
        if n == 0 {
            return;
        }
        let b = bank_idx.min(2);
        if route == 1 {
            self.process_builtin_channel_block(b, amp_idx, 0, &mut left[..n], slot_params);
            return;
        }
        if route == 2 {
            self.process_builtin_channel_block(b, amp_idx, 1, &mut right[..n], slot_params);
            return;
        }
        let amp_u8 = BuiltinAmpId::from_usize(amp_idx) as u8;
        let same_model_synced = self.banks[b].ch[0].active_id == amp_u8
            && self.banks[b].ch[1].active_id == amp_u8
            && (self.banks[b].ch[0].dc_y - self.banks[b].ch[1].dc_y).abs() < 1e-5
            && (self.banks[b].ch[0].power.sag_env - self.banks[b].ch[1].power.sag_env).abs()
                < 1e-5;
        if left[..n] == right[..n] && (same_model_synced || self.banks[b].ch[0].active_id == 255) {
            self.process_builtin_channel_block(b, amp_idx, 0, &mut left[..n], slot_params);
            right[..n].copy_from_slice(&left[..n]);
            self.banks[b].ch[1] = self.banks[b].ch[0];
            return;
        }
        self.process_builtin_channel_block(b, amp_idx, 0, &mut left[..n], slot_params);
        self.process_builtin_channel_block(b, amp_idx, 1, &mut right[..n], slot_params);
    }
}

#[inline(always)]
fn shape_multistage(
    topo: WhiteboxTopology,
    driven: f32,
    bias: f32,
    hard: f32,
    rail: f32,
    inter_lp1: &mut f32,
    inter_lp2: &mut f32,
) -> f32 {
    match topo {
        WhiteboxTopology::Triode12AX7 => {
            // Stage 1 triode with soft cathode/grid asymmetry + cascade interstage coupling HPF + Stage 2/3 compression
            let s1 = shape_topology(topo, (driven * 0.85 / rail + bias) * hard);
            *inter_lp1 += 0.0072 * (s1 - *inter_lp1);
            let hp1 = s1 - *inter_lp1;
            let s2 = shape_topology(topo, (hp1 * (1.45 + 0.45 * hard) + bias * 0.35) * hard);
            *inter_lp2 += 0.0065 * (s2 - *inter_lp2);
            let hp2 = s2 - *inter_lp2;
            shape_topology(topo, (hp2 * (1.25 + 0.25 * hard) + bias * 0.2) * hard)
        }
        WhiteboxTopology::JfetClassA => {
            // Tight 3-stage modern JFET preamp with progressive 150 Hz interstage high-pass filtering
            let s1 = shape_topology(topo, (driven * 0.38 / rail + bias * 0.5) * hard);
            *inter_lp1 += 0.0098 * (s1 - *inter_lp1);
            let hp1 = s1 - *inter_lp1;
            let s2 = shape_topology(topo, (hp1 * 1.45 + bias * 0.35) * hard);
            *inter_lp2 += 0.0098 * (s2 - *inter_lp2);
            let hp2 = s2 - *inter_lp2;
            shape_topology(topo, hp2 * 1.55 * hard)
        }
        _ => shape_topology(topo, (driven / rail + bias) * hard),
    }
}

/// Strictly monotonic physical nonlinearities (zero foldback distortion across all amplitudes).
#[inline(always)]
pub fn shape_topology(topo: WhiteboxTopology, x: f32) -> f32 {
    match topo {
        WhiteboxTopology::Triode12AX7 => {
            if x >= 0.0 {
                // Grid conduction soft-limits positive half earlier.
                fast_tanh_wb(x * 1.15) * 0.88
            } else {
                // Extended negative plate swing until cutoff.
                fast_tanh_wb(x * 0.78) * 1.05
            }
        }
        WhiteboxTopology::JfetClassA => {
            // Strictly monotonic JFET square-law pinch-off on negative gate swing, tanh compression on positive.
            if x >= 0.0 {
                fast_tanh_wb(x * 1.12) * 0.92
            } else {
                let ax = -x;
                -0.90 * (ax / (1.0 + 0.85 * ax))
            }
        }
        WhiteboxTopology::SiliconAsymClip => {
            let thr_pos = 0.35;
            let thr_neg = -0.68;
            if x > thr_pos {
                thr_pos + fast_tanh_wb((x - thr_pos) * 2.2) * 0.22
            } else if x < thr_neg {
                thr_neg + fast_tanh_wb((x - thr_neg) * 1.8) * 0.25
            } else {
                x
            }
        }
        WhiteboxTopology::GermaniumFuzz => {
            // Strictly monotonic asymmetric germanium soft saturation (warm even harmonics, zero foldback).
            if x >= 0.0 {
                fast_tanh_wb(x * 1.45) * 0.88
            } else {
                0.72 * fast_tanh_wb(x * 1.10) + 0.16 * fast_tanh_wb(x * 0.35)
            }
        }
        WhiteboxTopology::CmosOverdrive => {
            let s1 = fast_tanh_wb(x * 0.9);
            fast_tanh_wb(s1 * 2.4)
        }
    }
}

#[inline(always)]
fn soft_limit_wb(x: f32) -> f32 {
    const KNEE: f32 = 0.82;
    let a = x.abs();
    if a <= KNEE {
        x
    } else {
        let y = KNEE + (0.995 - KNEE) * fast_tanh_wb((a - KNEE) / (1.0 - KNEE));
        if x < 0.0 { -y } else { y }
    }
}

#[inline(always)]
fn fast_tanh_wb(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    let x2 = x * x;
    x * (27.0 + x2) / (27.0 + 9.0 * x2)
}

#[inline(always)]
fn one_pole_alpha_fast(fc: f32, fs: f32) -> f32 {
    let w = (TAU * fc) / fs.max(1000.0);
    (w / (1.0 + w)).clamp(0.0001, 0.96)
}

fn one_pole_alpha(fc: f32, fs: f32) -> f32 {
    let w = (TAU * fc) / fs.max(1000.0);
    (w / (1.0 + w)).clamp(0.001, 0.95)
}

pub(crate) fn approx_db_to_lin(db: f32) -> f32 {
    // Accurate piecewise exponential mapping for 10^(db/20) without libm powf in no_std.
    let mut g = 1.0f32;
    let mut rem = db.clamp(-24.0, 48.0);
    while rem >= 6.0 {
        g *= 1.995_262_3;
        rem -= 6.0;
    }
    while rem <= -6.0 {
        g *= 0.501_187_2;
        rem += 6.0;
    }
    let ln10_20 = 0.115_129_25_f32 * rem;
    g * (1.0 + ln10_20 + 0.5 * ln10_20 * ln10_20)
}

fn clamp_f(v: f32, lo: f32, hi: f32, def: f32) -> f32 {
    if v.is_finite() { v.clamp(lo, hi) } else { def }
}

// ============================================================================
// Whitebox Circuit Introspection API (`no_std` metadata for CLI & Suite UI)
// ============================================================================

/// Single circuit block entry displayed in the Whitebox Circuit Inspector.
#[derive(Debug, Clone, Copy)]
pub struct WhiteboxStageInfo {
    pub name: &'static str,
    pub primitive: &'static str,
    pub components: &'static str,
    pub fc_or_bias: &'static str,
    pub est_cycles_64: u32,
}

/// Complete schematic inspection descriptor for a built-in Whitebox amp.
#[derive(Debug, Clone, Copy)]
pub struct BuiltinAmpMeta {
    pub id: BuiltinAmpId,
    pub short_name: &'static str,
    pub full_name: &'static str,
    pub topology: &'static str,
    pub oversampling: u8,
    pub est_total_cycles_64: u32,
    pub est_cpu_pct: f32,
    pub stages: &'static [WhiteboxStageInfo],
}

const STAGES_DBLCAL: [WhiteboxStageInfo; 5] = [
    WhiteboxStageInfo {
        name: "Input 68k/1M + V1A 12AX7",
        primitive: "triode_12ax7 (ADAA1)",
        components: "68k grid, 1M in, Rp=100k, Rk=1.5k||25uF, B+=290V",
        fc_or_bias: "fk=4.24Hz full-lows, 120pF Bright cap, 2x HB OS",
        est_cycles_64: 6400,
    },
    WhiteboxStageInfo {
        name: "Pre-Gain Mid-Scoop Passive TMB",
        primitive: "tonestack",
        components: "Rs=100k, C1=250pF, C2=0.1uF, C3=47nF, 250kA/250kA/10kB",
        fc_or_bias: "500Hz scoop + 1MA Vol w/ 120pF Bright",
        est_cycles_64: 3400,
    },
    WhiteboxStageInfo {
        name: "V1B Recovery Triode",
        primitive: "triode_12ax7 (ADAA1)",
        components: "Rp=100k, Rk=1.5k||25uF, Cc=47nF, Miller=13kHz",
        fc_or_bias: "fk=4.24Hz, clean headroom, 2x HB OS",
        est_cycles_64: 5800,
    },
    WhiteboxStageInfo {
        name: "12AT7 LTP + Push-Pull 6L6GC",
        primitive: "power_amp (ADAA1 + OT)",
        components: "820R/100R tight NFB, B+ sag + 45Hz/13kHz OT hysteresis",
        fc_or_bias: "Tight NFB damping, low sag 14%",
        est_cycles_64: 5200,
    },
    WhiteboxStageInfo {
        name: "2x12 Open-Back Reactive Load",
        primitive: "reactive_load",
        components: "92Hz +5.6dB res, 410Hz trough, 2.8kHz voice-coil",
        fc_or_bias: "NFB-coupled impedance + 11.5Hz DC block",
        est_cycles_64: 2100,
    },
];

const STAGES_CHIM30: [WhiteboxStageInfo; 5] = [
    WhiteboxStageInfo {
        name: "V1 12AX7 + 500pF Chime Cap",
        primitive: "triode_12ax7 (ADAA1)",
        components: "68k -> Rp=220k, Rk=1.5k||25uF -> 500pF -> 500kA Vol",
        fc_or_bias: "Normal vs Chime 500pF coupling, 2x HB OS",
        est_cycles_64: 6200,
    },
    WhiteboxStageInfo {
        name: "V2A Gain + V2B 100k CF",
        primitive: "triode + cathode_follower",
        components: "V2A Rp=100k/Rk=1.5k -> DC-coupled V2B Rk=100k",
        fc_or_bias: "ADAA1 triode + CF transient compression",
        est_cycles_64: 6800,
    },
    WhiteboxStageInfo {
        name: "Interactive Chime Tone Stack",
        primitive: "tonestack",
        components: "Rs=100k, 50pF treble, 2x 22nF, 1MA Treble & Bass",
        fc_or_bias: "Interactive 480-780Hz mid-scoop",
        est_cycles_64: 2600,
    },
    WhiteboxStageInfo {
        name: "LTP + Tone Cut + Quad EL84",
        primitive: "power_amp (0dB NFB)",
        components: "Cut 250k+4.7nF, 50R||250uF cathode bias, Tight/GZ34",
        fc_or_bias: "ZERO global NFB, rich Class-AB1 chime & OT sat",
        est_cycles_64: 5400,
    },
    WhiteboxStageInfo {
        name: "2x12 Alnico Blue Reactive Load",
        primitive: "reactive_load",
        components: "92Hz +5.6dB undamped res, 2.8kHz inductive shimmer",
        fc_or_bias: "Full 0dB-NFB speaker coupling + 11.5Hz DC block",
        est_cycles_64: 2100,
    },
];

const STAGES_STK800: [WhiteboxStageInfo; 6] = [
    WhiteboxStageInfo {
        name: "V1B High Input + 1nF Bright",
        primitive: "triode_12ax7 (ADAA1)",
        components: "68k -> Rp=100k, Rk=2.7k||0.68uF -> 22nF -> 1MA + 1nF",
        fc_or_bias: "High/Low bypass V1B, fk=86.7Hz shelf, 2x HB OS",
        est_cycles_64: 6400,
    },
    WhiteboxStageInfo {
        name: "V1A 10k Cold Clipper + Peaker",
        primitive: "triode_12ax7 (4x OS ADAA1)",
        components: "Rp=100k, Rk=10k unbypassed -> 22nF -> 470k||470pF",
        fc_or_bias: "Asym cold-bias clipping, 721Hz peaker, 4x OS",
        est_cycles_64: 8600,
    },
    WhiteboxStageInfo {
        name: "V2A (820R||0.68uF) + V2B CF",
        primitive: "triode + cathode_follower",
        components: "Rp=100k, Rk=820R||0.68uF -> DC-coupled Rk=100k CF",
        fc_or_bias: "fk=285Hz shelf + CF compression",
        est_cycles_64: 6800,
    },
    WhiteboxStageInfo {
        name: "Brit Stack 800 Passive TMB",
        primitive: "tonestack",
        components: "Rs=33k, 470pF/22nF/22nF, 250kB/1MA/25kB -> 1MA Master",
        fc_or_bias: "Classic 720Hz bark & punch",
        est_cycles_64: 2600,
    },
    WhiteboxStageInfo {
        name: "LTP PI + Push-Pull EL34 + NFB",
        primitive: "power_amp (ADAA1 + OT)",
        components: "100k NFB + 22k/0.1uF Presence, 45Hz/11.2kHz OT",
        fc_or_bias: "EL34 crunch, OT flux hysteresis, 36% sag",
        est_cycles_64: 5400,
    },
    WhiteboxStageInfo {
        name: "4x12 Green Cone Reactive Load",
        primitive: "reactive_load",
        components: "96Hz +6.2dB res, 330Hz trough, 2.5kHz inductance",
        fc_or_bias: "NFB-coupled cab thump + 11.5Hz DC block",
        est_cycles_64: 2100,
    },
];

const STAGES_CT120: [WhiteboxStageInfo; 5] = [
    WhiteboxStageInfo {
        name: "V1A Input + Passive Baxandall",
        primitive: "triode + baxandall",
        components: "Rp=100k, Rk=1.5k||22uF -> 100k Baxandall 470pF/4.7n/22n",
        fc_or_bias: "fk=4.8Hz full lows, woody 560Hz mids, 2x HB OS",
        est_cycles_64: 8200,
    },
    WhiteboxStageInfo {
        name: "V1B + 6-Pos FAC Coupling",
        primitive: "triode + rc_filter",
        components: "FAC -> 1M: 470pF / 1nF / 2.2nF / 4.7nF / 10nF / 47nF",
        fc_or_bias: "Pos1=338Hz tight -> Pos6=3.4Hz doom",
        est_cycles_64: 6200,
    },
    WhiteboxStageInfo {
        name: "V2A Recovery + Roar Boost",
        primitive: "triode_12ax7 (ADAA1)",
        components: "Rp=100k, Rk=1.5k, Miller LPF=5.4kHz",
        fc_or_bias: "Thick sludge saturation, 2x HB OS",
        est_cycles_64: 6400,
    },
    WhiteboxStageInfo {
        name: "LTP HF Drive + Quad EL34 OT",
        primitive: "power_amp (ADAA1 + OT)",
        components: "Variable HF Drive PI NFB + heavy EL34 OT core sat",
        fc_or_bias: "Sag 54%, heavy LF magnetic flux hysteresis",
        est_cycles_64: 5400,
    },
    WhiteboxStageInfo {
        name: "4x12 Green Cone Reactive Load",
        primitive: "reactive_load",
        components: "96Hz +6.2dB res, 330Hz trough, 2.5kHz coil shelf",
        fc_or_bias: "HF-Drive coupled cab bloom + 11.5Hz DC block",
        est_cycles_64: 2100,
    },
];

const STAGES_SOL100: [WhiteboxStageInfo; 6] = [
    WhiteboxStageInfo {
        name: "V1A + V1B Cascaded Triodes",
        primitive: "triode_12ax7 (ADAA1)",
        components: "2x (Rp=100k, Rk=1.8k||1uF, Cc=22nF) + Bright",
        fc_or_bias: "Normal/Crunch/OD, fk=88.4Hz shelf, 2x HB OS",
        est_cycles_64: 9800,
    },
    WhiteboxStageInfo {
        name: "V2B 39k Cold Clipper + Snubber",
        primitive: "triode_12ax7 (4x OS ADAA1)",
        components: "Rp=100k, Rk=39k unbypassed, C_snub=470pF",
        fc_or_bias: "Liquid asym 39k clipping, 4x nested HB OS",
        est_cycles_64: 8600,
    },
    WhiteboxStageInfo {
        name: "V2A Drive + DC Cathode Follower",
        primitive: "triode + cathode_follower",
        components: "Rp=100k, Rk=1.8k||1uF -> Rk=100k DC CF",
        fc_or_bias: "Smooth CF tone-stack driver",
        est_cycles_64: 6800,
    },
    WhiteboxStageInfo {
        name: "Solo Lead Passive TMB",
        primitive: "tonestack",
        components: "Rs=33k, C1=470pF, C2=22nF, C3=22nF",
        fc_or_bias: "Focused 640Hz lead voice",
        est_cycles_64: 2600,
    },
    WhiteboxStageInfo {
        name: "LTP + 6L6GC + Depth & Presence",
        primitive: "power_amp (ADAA1 + OT)",
        components: "Active NFB Depth (95Hz) + Presence (1.9kHz) + OT",
        fc_or_bias: "24% sag, dynamic Depth resonance",
        est_cycles_64: 5400,
    },
    WhiteboxStageInfo {
        name: "4x12 Brit V-Cone Reactive",
        primitive: "reactive_load",
        components: "102Hz +6.8dB res, 360Hz trough, 2.2kHz coil shelf",
        fc_or_bias: "Depth/NFB-coupled V-Cone punch + 11.5Hz DC block",
        est_cycles_64: 2100,
    },
];

const STAGES_TRDCH1: [WhiteboxStageInfo; 5] = [
    WhiteboxStageInfo {
        name: "V1A Input (`Clean | Pushed`)",
        primitive: "triode_12ax7 (ADAA1)",
        components: "Rp=100k, Rk=1.5k||15uF -> Clean / Pushed V1B boost",
        fc_or_bias: "fk=7.0Hz full lows, 2x HB OS",
        est_cycles_64: 6400,
    },
    WhiteboxStageInfo {
        name: "Tread Clean Passive TMB",
        primitive: "tonestack",
        components: "Rs=33k, C1=250pF, C2=100nF, C3=22nF",
        fc_or_bias: "480Hz clean scoop",
        est_cycles_64: 3200,
    },
    WhiteboxStageInfo {
        name: "V1B / Push Recovery Triode",
        primitive: "triode_12ax7 (ADAA1)",
        components: "Rp=100k, Rk=1.5k, Pushed adds gritty 2nd stage",
        fc_or_bias: "Smooth clean-to-pushed breakup",
        est_cycles_64: 6400,
    },
    WhiteboxStageInfo {
        name: "Bold/Spongy + Silicon/5U4 + 6L6",
        primitive: "power_amp (ADAA1 + OT)",
        components: "Variac 100%/85%, Diode/5U4 sag, 6L6GC/EL34 + NFB",
        fc_or_bias: "14%/48% sag, OT hysteresis",
        est_cycles_64: 5400,
    },
    WhiteboxStageInfo {
        name: "2x12 Open-Back Reactive Load",
        primitive: "reactive_load",
        components: "92Hz +5.6dB res, 410Hz trough, 2.8kHz inductance",
        fc_or_bias: "NFB-coupled cab response + 11.5Hz DC block",
        est_cycles_64: 2100,
    },
];

const STAGES_TRDCH2: [WhiteboxStageInfo; 6] = [
    WhiteboxStageInfo {
        name: "V1A (100k) + V1B (Rp=220k/1uF)",
        primitive: "triode_12ax7 (ADAA1)",
        components: "V1A 1.5k||15uF -> V1B 220k/1.8k||1uF -> 1MA Gain",
        fc_or_bias: "fk=88.4Hz shelf, Amber rhythm weight, 2x HB OS",
        est_cycles_64: 9800,
    },
    WhiteboxStageInfo {
        name: "V2A + 470pF + V3A 39k Cold Clip",
        primitive: "triode_12ax7 (4x OS ADAA1)",
        components: "470k||470pF peaker -> V3A Rk=39k unbypassed -> 22nF",
        fc_or_bias: "Tread 39k asym growl, 4x nested HB OS",
        est_cycles_64: 11_200,
    },
    WhiteboxStageInfo {
        name: "V3B/V4 100k CF + Tread TMB",
        primitive: "cf + tonestack",
        components: "Rk=100k DC CF -> 33k, 250pF/22nF/22nF (250kA/1MA/25kB)",
        fc_or_bias: "Thick low-end & 640Hz voice",
        est_cycles_64: 4800,
    },
    WhiteboxStageInfo {
        name: "Ch2 Raw / Vintage / Modern PI",
        primitive: "nfb_presence_switch",
        components: "Vintage 9dB NFB | Raw 47k+100n | Modern 0dB NFB + 25k/1.6kHz",
        fc_or_bias: "Ch2 Amber 25k @ 1.6kHz post-EQ Modern axis",
        est_cycles_64: 2100,
    },
    WhiteboxStageInfo {
        name: "Bold/Spongy + 5U4/Diode + 6L6",
        primitive: "power_amp (ADAA1 + OT)",
        components: "Variac 100%/85%, Silicon/5U4 sag, 6L6GC/EL34 OT",
        fc_or_bias: "OT LF core flux hysteresis + dual-TC sag",
        est_cycles_64: 5400,
    },
    WhiteboxStageInfo {
        name: "4x12 Oversized Cab Reactive",
        primitive: "reactive_load",
        components: "88Hz +7.8dB res, 290Hz trough, 2.0kHz coil shelf",
        fc_or_bias: "0dB-NFB Modern chest-thump + 11.5Hz DC block",
        est_cycles_64: 2100,
    },
];

const STAGES_TRDCH3: [WhiteboxStageInfo; 6] = [
    WhiteboxStageInfo {
        name: "V1A (100k) + V1B (Rp=220k/1uF)",
        primitive: "triode_12ax7 (ADAA1)",
        components: "V1A 1.5k||15uF -> V1B 220k/1.8k||1uF -> 1MA + 120pF",
        fc_or_bias: "Tight Red high-gain cascade, 2x HB OS",
        est_cycles_64: 9800,
    },
    WhiteboxStageInfo {
        name: "V2A + 470pF + V3A 39k Cold Clip",
        primitive: "triode_12ax7 (4x OS ADAA1)",
        components: "470k||470pF peaker -> V3A Rk=39k unbypassed -> 22nF",
        fc_or_bias: "Surgical 39k cold-clipper attack, 4x nested HB OS",
        est_cycles_64: 11_200,
    },
    WhiteboxStageInfo {
        name: "V3B/V4 100k CF + Tread TMB",
        primitive: "cf + tonestack",
        components: "Rk=100k DC CF -> 33k, 250pF/22nF/22nF (250kA/1MA/25kB)",
        fc_or_bias: "Aggressive Red pick attack & cut",
        est_cycles_64: 4800,
    },
    WhiteboxStageInfo {
        name: "Ch3 Raw / Vintage / Modern PI",
        primitive: "nfb_presence_switch",
        components: "Vintage 9dB NFB | Raw 47k+100n | Modern 0dB NFB + 100k/2.24kHz",
        fc_or_bias: "Ch3 Red 100k @ 2.24kHz post-EQ Modern axis",
        est_cycles_64: 2100,
    },
    WhiteboxStageInfo {
        name: "Bold/Spongy + 5U4/Diode + 6L6",
        primitive: "power_amp (ADAA1 + OT)",
        components: "Variac 100%/85%, Silicon/5U4 sag, 6L6GC/EL34 OT",
        fc_or_bias: "OT LF core flux hysteresis + dual-TC sag",
        est_cycles_64: 5400,
    },
    WhiteboxStageInfo {
        name: "4x12 Oversized Cab Reactive",
        primitive: "reactive_load",
        components: "88Hz +7.8dB res, 290Hz trough, 2.0kHz coil shelf",
        fc_or_bias: "0dB-NFB Modern sub-bass roar + 11.5Hz DC block",
        est_cycles_64: 2100,
    },
];

pub const BUILTIN_AMP_METAS: [BuiltinAmpMeta; BUILTIN_AMP_COUNT] = [
    BuiltinAmpMeta {
        id: BuiltinAmpId::CaliDoubleClean,
        short_name: "DBLCAL",
        full_name: "Twin Cali Clean",
        topology: "V1A 290V -> Deep Mid-Scoop TMB + Glassy Bright -> V1B -> Dual-6L6GC -> 2x12 Reactive",
        oversampling: 2,
        est_total_cycles_64: 22_900,
        est_cpu_pct: 2.9,
        stages: &STAGES_DBLCAL,
    },
    BuiltinAmpMeta {
        id: BuiltinAmpId::BritChime30,
        short_name: "CHIM30",
        full_name: "Brit Chime 30",
        topology: "V1 220k + 500pF -> V2A + 100k CF -> Chime Stack -> 250k/4.7nF Cut -> 0dB NFB EL84 (GZ34)",
        oversampling: 2,
        est_total_cycles_64: 23_100,
        est_cpu_pct: 2.9,
        stages: &STAGES_CHIM30,
    },
    BuiltinAmpMeta {
        id: BuiltinAmpId::BritStack800,
        short_name: "STK800",
        full_name: "Brit Stack 800",
        topology: "Hi/Lo -> V1B 2.7k/0.68u + 1nF Bright -> 10k Cold V1A (4x) -> 100k CF -> 33k TMB -> EL34",
        oversampling: 4,
        est_total_cycles_64: 31_900,
        est_cpu_pct: 4.0,
        stages: &STAGES_STK800,
    },
    BuiltinAmpMeta {
        id: BuiltinAmpId::CitrusRoar120,
        short_name: "CT120",
        full_name: "Citrus Roar 120",
        topology: "V1A -> Baxandall -> V1B -> 6-Pos FAC (470pF..47nF) -> V2A -> HF Drive EL34 -> 4x12",
        oversampling: 2,
        est_total_cycles_64: 28_300,
        est_cpu_pct: 3.5,
        stages: &STAGES_CT120,
    },
    BuiltinAmpMeta {
        id: BuiltinAmpId::SoloLead100,
        short_name: "SOL100",
        full_name: "Solo Lead 100",
        topology: "Normal/Crunch/OD + Bright -> 39k Cold V2B (4x) -> CF -> 33k TMB -> 6L6GC Depth/Pres",
        oversampling: 4,
        est_total_cycles_64: 35_300,
        est_cpu_pct: 4.4,
        stages: &STAGES_SOL100,
    },
    BuiltinAmpMeta {
        id: BuiltinAmpId::DualTreadCh1,
        short_name: "TRDCH1",
        full_name: "Dual Tread Ch1 (Clean)",
        topology: "Clean/Pushed -> Tread TMB -> Bold/Spongy + Silicon/5U4 -> 6L6GC/EL34 -> 2x12 Reactive",
        oversampling: 2,
        est_total_cycles_64: 23_500,
        est_cpu_pct: 2.9,
        stages: &STAGES_TRDCH1,
    },
    BuiltinAmpMeta {
        id: BuiltinAmpId::DualTreadCh2,
        short_name: "TRDCH2",
        full_name: "Dual Tread Ch2 (Amber)",
        topology: "V1B 220k -> 39k Cold V3A (4x) -> 100k CF -> Raw/Vint/Mod (25k/1.6kHz) -> 4x12 Oversized",
        oversampling: 4,
        est_total_cycles_64: 35_400,
        est_cpu_pct: 4.4,
        stages: &STAGES_TRDCH2,
    },
    BuiltinAmpMeta {
        id: BuiltinAmpId::DualTreadCh3,
        short_name: "TRDCH3",
        full_name: "Dual Tread Ch3 (Red)",
        topology: "V1B 220k -> 39k Cold V3A (4x) -> 100k CF -> Raw/Vint/Mod (100k/2.24kHz) -> 4x12 Oversized",
        oversampling: 4,
        est_total_cycles_64: 35_400,
        est_cpu_pct: 4.4,
        stages: &STAGES_TRDCH3,
    },
    BuiltinAmpMeta {
        id: BuiltinAmpId::BritDom30,
        short_name: "DOM30",
        full_name: "Brit Dom 30",
        topology: "ECC83/EF86 Voice -> Chime TMB -> Cathode-Biased Push-Pull EL84 (GZ34/Tight) -> 2x12",
        oversampling: 2,
        est_total_cycles_64: 23_000,
        est_cpu_pct: 2.9,
        stages: &STAGES_CHIM30,
    },
    BuiltinAmpMeta {
        id: BuiltinAmpId::Tweed59,
        short_name: "TWD59",
        full_name: "Tweed 59",
        topology: "Warm V1 -> V2 + CF -> Passive TMB -> 5AR4 Tube-Sag Push-Pull 6L6 -> 2x12 Open-Back",
        oversampling: 2,
        est_total_cycles_64: 23_200,
        est_cpu_pct: 2.9,
        stages: &STAGES_DBLCAL,
    },
    BuiltinAmpMeta {
        id: BuiltinAmpId::BritPlex68,
        short_name: "PLX68",
        full_name: "Brit Plex 68",
        topology: "4-Input Jumper Br/Norm -> Bright Cap -> Cascaded V1/V2 + CF -> EL34 Crunch -> 4x12",
        oversampling: 2,
        est_total_cycles_64: 25_800,
        est_cpu_pct: 3.2,
        stages: &STAGES_STK800,
    },
    BuiltinAmpMeta {
        id: BuiltinAmpId::UsHigh65,
        short_name: "USHI65",
        full_name: "US High 65",
        topology: "Tight HPF -> 5-Stage Cascaded + 39k Cold V3A (4x) -> CF -> 6L6GC Res/Pres -> 4x12",
        oversampling: 4,
        est_total_cycles_64: 35_800,
        est_cpu_pct: 4.5,
        stages: &STAGES_TRDCH3,
    },
    BuiltinAmpMeta {
        id: BuiltinAmpId::BoutiqueOds,
        short_name: "BTQODS",
        full_name: "Boutique ODS",
        topology: "Clean Input -> Mid-Focused TMB -> Dual Warm OD Stages -> Soft-Knee 6L6 -> 2x12",
        oversampling: 2,
        est_total_cycles_64: 24_600,
        est_cpu_pct: 3.1,
        stages: &STAGES_DBLCAL,
    },
    BuiltinAmpMeta {
        id: BuiltinAmpId::StudioBass15,
        short_name: "BASS15",
        full_name: "Studio Bass 15",
        topology: "Ultra-Lo/Hi -> Tube Pre -> James/Baxandall + 5-Pos Mid Shift -> Warm Power -> Flat Load",
        oversampling: 2,
        est_total_cycles_64: 22_400,
        est_cpu_pct: 2.8,
        stages: &STAGES_CT120,
    },
    BuiltinAmpMeta {
        id: BuiltinAmpId::TubeBass300,
        short_name: "BS300",
        full_name: "Tube Bass 300",
        topology: "Ultra-Lo/Hi -> Dual-Triode Pre -> 5-Pos Mid Shift -> 6550/KT88 Punch -> Flat Load",
        oversampling: 2,
        est_total_cycles_64: 22_800,
        est_cpu_pct: 2.8,
        stages: &STAGES_CT120,
    },
    BuiltinAmpMeta {
        id: BuiltinAmpId::AcousticStudioPre,
        short_name: "ACPRE",
        full_name: "Acoustic Studio Pre",
        topology: "Phase/80Hz Cut -> Body/Air EQ -> Anti-Feedback SVF Notch -> Optical Comp -> Clean Headroom",
        oversampling: 1,
        est_total_cycles_64: 9_600,
        est_cpu_pct: 1.2,
        stages: &STAGES_DBLCAL,
    },
];

pub const fn builtin_amp_meta(id: usize) -> &'static BuiltinAmpMeta {
    let idx = if id >= BUILTIN_AMP_COUNT { BUILTIN_AMP_COUNT - 1 } else { id };
    &BUILTIN_AMP_METAS[idx]
}
