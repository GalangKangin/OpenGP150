// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-Core — Physical Whitebox Speaker Cabinet, Studio Microphone & Room-Mic Simulation.
//
// Models speaker-enclosure acoustics, cone breakup & off-axis beaming, cardioid/ribbon/condenser
// microphone capsule & proximity physics, and true stereo early-reflection + FDN room depth,
// with strict `no_std` execution and zero DTCM overhead.

use crate::whitebox::{
    BuiltinAmpId, ReactiveCabLoad, WbBiquad, fast_sqrt_wb, flush_subnormal,
};

pub const CAB_ROOM_BUF_LEN: usize = 2048;
pub const CAB_ROOM_BUF_MASK: usize = CAB_ROOM_BUF_LEN - 1;

/// Selectable physical guitar cabinet voicing (`0 = Matched` tracks active AMP + Cab Load).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhiteboxCabId {
    Matched = 0,
    BritVCone4x12 = 1,
    GreenCone4x12 = 2,
    Oversized4x12 = 3,
    CitrusHeavy4x12 = 4,
    CaliSilver2x12 = 5,
    CobaltBell2x12 = 6,
    TweedPine1x12 = 7,
}

impl WhiteboxCabId {
    pub const COUNT: usize = 8;

    #[inline]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::BritVCone4x12,
            2 => Self::GreenCone4x12,
            3 => Self::Oversized4x12,
            4 => Self::CitrusHeavy4x12,
            5 => Self::CaliSilver2x12,
            6 => Self::CobaltBell2x12,
            7 => Self::TweedPine1x12,
            _ => Self::Matched,
        }
    }

    /// Resolves `Matched` using the active AMP block model & its `Cab Load` setting.
    #[inline]
    pub const fn resolve(self, active_amp: Option<(BuiltinAmpId, ReactiveCabLoad)>) -> Self {
        match self {
            Self::Matched => match active_amp {
                Some((amp, load)) => match load {
                    ReactiveCabLoad::BritVCone_4x12 => Self::BritVCone4x12,
                    ReactiveCabLoad::GreenCone_4x12 => Self::GreenCone4x12,
                    ReactiveCabLoad::Oversized_4x12 => Self::Oversized4x12,
                    ReactiveCabLoad::OpenBack_2x12 => Self::CaliSilver2x12,
                    ReactiveCabLoad::FlatResistive => Self::BritVCone4x12,
                    ReactiveCabLoad::Matched => match amp {
                        BuiltinAmpId::CaliDoubleClean
                        | BuiltinAmpId::DualTreadCh1
                        | BuiltinAmpId::BoutiqueOds => Self::CaliSilver2x12,
                        BuiltinAmpId::BritChime30 | BuiltinAmpId::BritDom30 => {
                            Self::CobaltBell2x12
                        }
                        BuiltinAmpId::Tweed59 | BuiltinAmpId::AcousticStudioPre => {
                            Self::TweedPine1x12
                        }
                        BuiltinAmpId::BritStack800 | BuiltinAmpId::BritPlex68 => {
                            Self::GreenCone4x12
                        }
                        BuiltinAmpId::CitrusRoar120
                        | BuiltinAmpId::StudioBass15
                        | BuiltinAmpId::TubeBass300 => Self::CitrusHeavy4x12,
                        BuiltinAmpId::SoloLead100 => Self::BritVCone4x12,
                        BuiltinAmpId::DualTreadCh2
                        | BuiltinAmpId::DualTreadCh3
                        | BuiltinAmpId::UsHigh65 => Self::Oversized4x12,
                    },
                },
                None => Self::CaliSilver2x12,
            },
            explicit => explicit,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Matched => "Matched Cab",
            Self::BritVCone4x12 => "4x12 Brit V-Cone",
            Self::GreenCone4x12 => "4x12 Green Cone",
            Self::Oversized4x12 => "4x12 Oversized",
            Self::CitrusHeavy4x12 => "4x12 Citrus Heavy",
            Self::CaliSilver2x12 => "2x12 Cali Silver",
            Self::CobaltBell2x12 => "2x12 Cobalt Bell",
            Self::TweedPine1x12 => "1x12 Tweed Pine",
        }
    }

    pub const fn short_label(self) -> &'static [u8] {
        match self {
            Self::Matched => b"MATCH",
            Self::BritVCone4x12 => b"4x12VC",
            Self::GreenCone4x12 => b"4x12GC",
            Self::Oversized4x12 => b"4x12OS",
            Self::CitrusHeavy4x12 => b"4x12CT",
            Self::CaliSilver2x12 => b"2x12CS",
            Self::CobaltBell2x12 => b"2x12CB",
            Self::TweedPine1x12 => b"1x12TP",
        }
    }

    pub const fn matched_for_amp(amp: BuiltinAmpId) -> Self {
        match amp {
            BuiltinAmpId::CaliDoubleClean
            | BuiltinAmpId::DualTreadCh1
            | BuiltinAmpId::BoutiqueOds => Self::CaliSilver2x12,
            BuiltinAmpId::BritChime30 | BuiltinAmpId::BritDom30 => Self::CobaltBell2x12,
            BuiltinAmpId::Tweed59 | BuiltinAmpId::AcousticStudioPre => Self::TweedPine1x12,
            BuiltinAmpId::BritStack800 | BuiltinAmpId::BritPlex68 => Self::GreenCone4x12,
            BuiltinAmpId::CitrusRoar120
            | BuiltinAmpId::StudioBass15
            | BuiltinAmpId::TubeBass300 => Self::CitrusHeavy4x12,
            BuiltinAmpId::SoloLead100 => Self::BritVCone4x12,
            BuiltinAmpId::DualTreadCh2
            | BuiltinAmpId::DualTreadCh3
            | BuiltinAmpId::UsHigh65 => Self::Oversized4x12,
        }
    }
}

/// Studio close-microphone voicings with trademark-safe numbered generic names.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CabMicModel {
    Dyn57 = 0,
    Rib121 = 1,
    Cond87 = 2,
    Dyn421 = 3,
}

impl CabMicModel {
    pub const COUNT: usize = 4;

    #[inline]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Rib121,
            2 => Self::Cond87,
            3 => Self::Dyn421,
            _ => Self::Dyn57,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Dyn57 => "Dyn 57",
            Self::Rib121 => "Rib 121",
            Self::Cond87 => "Cond 87",
            Self::Dyn421 => "Dyn 421",
        }
    }

    pub const fn short_label(self) -> &'static [u8] {
        match self {
            Self::Dyn57 => b"DYN57",
            Self::Rib121 => b"RIB121",
            Self::Cond87 => b"CND87",
            Self::Dyn421 => b"DYN421",
        }
    }

    pub const fn num_tag(self) -> &'static str {
        match self {
            Self::Dyn57 => "57",
            Self::Rib121 => "121",
            Self::Cond87 => "87",
            Self::Dyn421 => "421",
        }
    }
}

/// Stereo room-mic ambience environment types for natural speaker depth.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CabRoomType {
    IsoBooth = 0,
    LiveRoom = 1,
    StudioHall = 2,
}

impl CabRoomType {
    pub const COUNT: usize = 3;

    #[inline]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::IsoBooth,
            2 => Self::StudioHall,
            _ => Self::LiveRoom,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::IsoBooth => "Iso Booth",
            Self::LiveRoom => "Live Room",
            Self::StudioHall => "Studio Hall",
        }
    }

    pub const fn short_label(self) -> &'static [u8] {
        match self {
            Self::IsoBooth => b"BOOTH",
            Self::LiveRoom => b"LIVE",
            Self::StudioHall => b"HALL",
        }
    }
}

struct CabAcousticSpec {
    hp_hz: f32,
    hp_q: f32,
    res_hz: f32,
    res_db: f32,
    res_q: f32,
    notch_hz: f32,
    notch_db: f32,
    notch_q: f32,
    cone1_hz: f32,
    cone1_db: f32,
    cone1_q: f32,
    cone2_hz: f32,
    cone2_db: f32,
    cone2_q: f32,
    lp_hz: f32,
    lp_q: f32,
    cone_drive: f32,
    allpass_k: f32,
    baffle_mix: f32,
}

struct MicAcousticSpec {
    base_low_db: f32,
    prox_max_db: f32,
    prox_hz: f32,
    mid_hz: f32,
    mid_db: f32,
    mid_q: f32,
    hi_hz: f32,
    hi_db: f32,
    xfmr_warmth: f32,
}

const fn cab_spec(cab: WhiteboxCabId) -> CabAcousticSpec {
    match cab {
        WhiteboxCabId::BritVCone4x12 | WhiteboxCabId::Matched => CabAcousticSpec {
            hp_hz: 74.0,
            hp_q: 0.74,
            res_hz: 185.0,
            res_db: 4.6,
            res_q: 0.70,
            notch_hz: 660.0,
            notch_db: 1.8,
            notch_q: 0.85,
            cone1_hz: 1900.0,
            cone1_db: 1.4,
            cone1_q: 1.20,
            cone2_hz: 3150.0,
            cone2_db: -1.4,
            cone2_q: 1.35,
            lp_hz: 4100.0,
            lp_q: 0.76,
            cone_drive: 0.08,
            allpass_k: 0.34,
            baffle_mix: 0.19,
        },
        WhiteboxCabId::GreenCone4x12 => CabAcousticSpec {
            hp_hz: 76.0,
            hp_q: 0.74,
            res_hz: 190.0,
            res_db: 4.4,
            res_q: 0.70,
            notch_hz: 680.0,
            notch_db: 2.0,
            notch_q: 0.85,
            cone1_hz: 1450.0,
            cone1_db: 2.2,
            cone1_q: 1.18,
            cone2_hz: 3100.0,
            cone2_db: -1.6,
            cone2_q: 1.30,
            lp_hz: 3950.0,
            lp_q: 0.76,
            cone_drive: 0.14,
            allpass_k: 0.38,
            baffle_mix: 0.19,
        },
        WhiteboxCabId::Oversized4x12 => CabAcousticSpec {
            hp_hz: 72.0,
            hp_q: 0.74,
            res_hz: 175.0,
            res_db: 5.0,
            res_q: 0.68,
            notch_hz: 640.0,
            notch_db: 1.6,
            notch_q: 0.85,
            cone1_hz: 2050.0,
            cone1_db: 1.6,
            cone1_q: 1.25,
            cone2_hz: 3400.0,
            cone2_db: -1.0,
            cone2_q: 1.40,
            lp_hz: 4450.0,
            lp_q: 0.76,
            cone_drive: 0.06,
            allpass_k: 0.31,
            baffle_mix: 0.20,
        },
        WhiteboxCabId::CitrusHeavy4x12 => CabAcousticSpec {
            hp_hz: 74.0,
            hp_q: 0.74,
            res_hz: 185.0,
            res_db: 4.8,
            res_q: 0.70,
            notch_hz: 720.0,
            notch_db: 2.2,
            notch_q: 0.85,
            cone1_hz: 1250.0,
            cone1_db: 1.8,
            cone1_q: 1.15,
            cone2_hz: 3100.0,
            cone2_db: -1.8,
            cone2_q: 1.30,
            lp_hz: 3800.0,
            lp_q: 0.76,
            cone_drive: 0.13,
            allpass_k: 0.41,
            baffle_mix: 0.20,
        },
        WhiteboxCabId::CaliSilver2x12 => CabAcousticSpec {
            hp_hz: 76.0,
            hp_q: 0.70,
            res_hz: 165.0,
            res_db: 3.4,
            res_q: 0.72,
            notch_hz: 520.0,
            notch_db: -1.0,
            notch_q: 1.00,
            cone1_hz: 1650.0,
            cone1_db: 1.4,
            cone1_q: 1.15,
            cone2_hz: 3650.0,
            cone2_db: 2.0,
            cone2_q: 1.30,
            lp_hz: 5400.0,
            lp_q: 0.74,
            cone_drive: 0.05,
            allpass_k: 0.24,
            baffle_mix: 0.15,
        },
        WhiteboxCabId::CobaltBell2x12 => CabAcousticSpec {
            hp_hz: 78.0,
            hp_q: 0.70,
            res_hz: 170.0,
            res_db: 3.6,
            res_q: 0.72,
            notch_hz: 520.0,
            notch_db: -0.8,
            notch_q: 1.00,
            cone1_hz: 2300.0,
            cone1_db: 2.2,
            cone1_q: 1.28,
            cone2_hz: 3750.0,
            cone2_db: 0.6,
            cone2_q: 1.40,
            lp_hz: 4900.0,
            lp_q: 0.76,
            cone_drive: 0.17,
            allpass_k: 0.29,
            baffle_mix: 0.15,
        },
        WhiteboxCabId::TweedPine1x12 => CabAcousticSpec {
            hp_hz: 112.0,
            hp_q: 0.72,
            res_hz: 155.0,
            res_db: 2.2,
            res_q: 1.15,
            notch_hz: 540.0,
            notch_db: -1.2,
            notch_q: 1.08,
            cone1_hz: 1350.0,
            cone1_db: 1.8,
            cone1_q: 1.20,
            cone2_hz: 2850.0,
            cone2_db: 0.4,
            cone2_q: 1.35,
            lp_hz: 4400.0,
            lp_q: 0.74,
            cone_drive: 0.22,
            allpass_k: 0.27,
            baffle_mix: 0.12,
        },
    }
}

const fn mic_spec(mic: CabMicModel) -> MicAcousticSpec {
    match mic {
        CabMicModel::Dyn57 => MicAcousticSpec {
            base_low_db: 0.8,
            prox_max_db: 3.2,
            prox_hz: 195.0,
            mid_hz: 2950.0,
            mid_db: 2.2,
            mid_q: 1.25,
            hi_hz: 5200.0,
            hi_db: -4.8,
            xfmr_warmth: 0.05,
        },
        CabMicModel::Rib121 => MicAcousticSpec {
            base_low_db: 0.6,
            prox_max_db: 5.2,
            prox_hz: 185.0,
            mid_hz: 1700.0,
            mid_db: -1.8,
            mid_q: 0.90,
            hi_hz: 4100.0,
            hi_db: -7.0,
            xfmr_warmth: 0.16,
        },
        CabMicModel::Cond87 => MicAcousticSpec {
            base_low_db: 1.0,
            prox_max_db: 2.6,
            prox_hz: 145.0,
            mid_hz: 2650.0,
            mid_db: 1.0,
            mid_q: 0.95,
            hi_hz: 6800.0,
            hi_db: -1.0,
            xfmr_warmth: 0.05,
        },
        CabMicModel::Dyn421 => MicAcousticSpec {
            base_low_db: 1.4,
            prox_max_db: 3.2,
            prox_hz: 150.0,
            mid_hz: 3600.0,
            mid_db: 2.2,
            mid_q: 1.25,
            hi_hz: 6000.0,
            hi_db: -3.2,
            xfmr_warmth: 0.03,
        },
    }
}

#[derive(Debug, Clone, Copy)]
struct MicBranchFilter {
    cone_p1: WbBiquad,
    cone_p2: WbBiquad,
    cone_lp: WbBiquad,
    cone_lp2: WbBiquad,
    mic_low: WbBiquad,
    mic_mid: WbBiquad,
    mic_hi: WbBiquad,
}

impl MicBranchFilter {
    const fn zeroed() -> Self {
        Self {
            cone_p1: WbBiquad::identity(),
            cone_p2: WbBiquad::identity(),
            cone_lp: WbBiquad::identity(),
            cone_lp2: WbBiquad::identity(),
            mic_low: WbBiquad::identity(),
            mic_mid: WbBiquad::identity(),
            mic_hi: WbBiquad::identity(),
        }
    }

    fn clear(&mut self) {
        self.cone_p1.clear();
        self.cone_p2.clear();
        self.cone_lp.clear();
        self.cone_lp2.clear();
        self.mic_low.clear();
        self.mic_mid.clear();
        self.mic_hi.clear();
    }

    fn configure(
        &mut self,
        cs: &CabAcousticSpec,
        mic: CabMicModel,
        eff_axis: f32,
        dist: f32,
        fs: f32,
    ) {
        let ms = mic_spec(mic);
        let ax = eff_axis.clamp(0.0, 1.0);
        let ds = dist.clamp(0.0, 1.0);
        let cone_shift = 1.0 - 0.34 * ax;
        let cone_gain_scale = 1.0 - 0.42 * ax;
        let lp_fc = (cs.lp_hz * (1.0 - 0.40 * ax)).clamp(1900.0, 6200.0);
        let lp2_fc = (lp_fc * 1.12).clamp(2100.0, 7200.0);
        let one_minus_d = 1.0 - ds;
        let prox_curve = one_minus_d * fast_sqrt_wb(one_minus_d);
        let low_db = ms.base_low_db + ms.prox_max_db * prox_curve + 0.8 * ax;
        let air_atten_db = -2.2 * ds;

        self.cone_p1.set_peaking(
            cs.cone1_hz * (1.0 - 0.22 * ax),
            fs,
            cs.cone1_q,
            cs.cone1_db * (1.0 - 0.25 * ax),
        );
        self.cone_p2
            .set_peaking(cs.cone2_hz * cone_shift, fs, cs.cone2_q, cs.cone2_db * cone_gain_scale);
        self.cone_lp.set_low_pass(lp_fc, fs, cs.lp_q);
        self.cone_lp2.set_low_pass(lp2_fc, fs, 0.72);
        self.mic_low.set_low_shelf(ms.prox_hz, fs, 0.72, low_db);
        self.mic_mid
            .set_peaking(ms.mid_hz * (1.0 - 0.16 * ax), fs, ms.mid_q, ms.mid_db * (1.0 - 0.28 * ax));
        self.mic_hi
            .set_high_shelf(ms.hi_hz, fs, 0.68, ms.hi_db + air_atten_db - 1.2 * ax);
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    #[inline(never)]
    fn process_block(&mut self, buf: &mut [f32], xfmr_warmth: f32) {
        WbBiquad::process_block_3(&mut self.cone_p1, &mut self.cone_p2, &mut self.cone_lp, buf);
        self.cone_lp2.process_block(buf);
        if xfmr_warmth > 0.001 {
            let k = xfmr_warmth * 0.025;
            for s in buf.iter_mut() {
                let lp = *s;
                *s = lp + k * lp * lp.clamp(-1.5, 1.5);
            }
        }
        WbBiquad::process_block_3(&mut self.mic_low, &mut self.mic_mid, &mut self.mic_hi, buf);
    }

    fn eval_complex(&self, c1: f32, s1: f32, c2: f32, s2: f32) -> (f32, f32) {
        let mut h = (1.0f32, 0.0f32);
        for b in [
            &self.cone_p1,
            &self.cone_p2,
            &self.cone_lp,
            &self.cone_lp2,
            &self.mic_low,
            &self.mic_mid,
            &self.mic_hi,
        ] {
            let k = b.eval_complex(c1, s1, c2, s2);
            h = (h.0 * k.0 - h.1 * k.1, h.0 * k.1 + h.1 * k.0);
        }
        h
    }
}

#[derive(Debug, Clone, Copy)]
struct CabChannelFilter {
    hp_box: WbBiquad,
    box_res: WbBiquad,
    box_notch: WbBiquad,
    mic_a: MicBranchFilter,
    mic_b: MicBranchFilter,
    ap_x: f32,
    ap_y: f32,
    baffle_idx: usize,
    baffle_lp: f32,
    lf_lp: f32,
    lf_env: f32,
}

impl CabChannelFilter {
    const fn zeroed() -> Self {
        Self {
            hp_box: WbBiquad::identity(),
            box_res: WbBiquad::identity(),
            box_notch: WbBiquad::identity(),
            mic_a: MicBranchFilter::zeroed(),
            mic_b: MicBranchFilter::zeroed(),
            ap_x: 0.0,
            ap_y: 0.0,
            baffle_idx: 0,
            baffle_lp: 0.0,
            lf_lp: 0.0,
            lf_env: 0.0,
        }
    }

    fn clear_state(&mut self) {
        self.hp_box.clear();
        self.box_res.clear();
        self.box_notch.clear();
        self.mic_a.clear();
        self.mic_b.clear();
        self.ap_x = 0.0;
        self.ap_y = 0.0;
        self.baffle_idx = 0;
        self.baffle_lp = 0.0;
        self.lf_lp = 0.0;
        self.lf_env = 0.0;
    }
}

/// Configuration snapshot for Dual-Mic speaker-cab processing & composite response curve evaluation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DualMicCabConfig {
    pub cab: WhiteboxCabId,
    pub mic_a: CabMicModel,
    pub vol_a: f32,
    pub pos_a: f32,
    pub dist_a: f32,
    pub off_axis_a: bool,
    pub mic_b: CabMicModel,
    pub vol_b: f32,
    pub pos_b: f32,
    pub dist_b: f32,
    pub off_axis_b: bool,
    pub phase_b_inv: bool,
}

/// Evaluates `(composite_db, mic_a_db, mic_b_db)` at `freq_hz` (`20..=20000`) including complex Dual-Mic interference.
pub fn eval_dual_mic_cab_mag_db(
    cfg: &DualMicCabConfig,
    lo_hz: f32,
    hi_hz: f32,
    freq_hz: f32,
    sr: f32,
) -> (f32, f32, f32) {
    let fs = sr.max(44_100.0);
    let cs = cab_spec(cfg.cab);
    let mut hp_box = WbBiquad::identity();
    let mut box_res = WbBiquad::identity();
    let mut box_notch = WbBiquad::identity();
    hp_box.set_high_pass(cs.hp_hz, fs, cs.hp_q);
    box_res.set_peaking(cs.res_hz, fs, cs.res_q, cs.res_db);
    box_notch.set_peaking(cs.notch_hz, fs, cs.notch_q, cs.notch_db);

    let ax_a = (cfg.pos_a.clamp(0.0, 1.0) + if cfg.off_axis_a { 0.36 } else { 0.0 }).clamp(0.0, 1.0);
    let ax_b = (cfg.pos_b.clamp(0.0, 1.0) + if cfg.off_axis_b { 0.36 } else { 0.0 }).clamp(0.0, 1.0);
    let mut br_a = MicBranchFilter::zeroed();
    let mut br_b = MicBranchFilter::zeroed();
    br_a.configure(&cs, cfg.mic_a, ax_a, cfg.dist_a, fs);
    br_b.configure(&cs, cfg.mic_b, ax_b, cfg.dist_b, fs);

    let mut cut_hp = WbBiquad::identity();
    let mut cut_lp = WbBiquad::identity();
    cut_hp.set_high_pass(lo_hz.clamp(20.0, 2000.0), fs, 0.707);
    if hi_hz < 19_500.0 {
        cut_lp.set_low_pass(hi_hz.clamp(2000.0, 20_000.0), fs, 0.707);
    }

    let w = core::f32::consts::TAU * freq_hz.clamp(10.0, fs * 0.45) / fs;
    let c1 = crate::dsp::fast_cos_rad(w);
    let s1 = crate::dsp::fast_sin_rad(w);
    let c2 = 2.0 * c1 * c1 - 1.0;
    let s2 = 2.0 * s1 * c1;
    let cmul = |a: (f32, f32), b: (f32, f32)| -> (f32, f32) {
        (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0)
    };
    let mut h_box = (1.0f32, 0.0f32);
    for b in [&hp_box, &box_res, &box_notch, &cut_hp, &cut_lp] {
        h_box = cmul(h_box, b.eval_complex(c1, s1, c2, s2));
    }
    let ha = cmul(h_box, br_a.eval_complex(c1, s1, c2, s2));
    let hb = cmul(h_box, br_b.eval_complex(c1, s1, c2, s2));

    let va = cfg.vol_a.clamp(0.0, 1.0);
    let vb = cfg.vol_b.clamp(0.0, 1.0);
    let pb = if cfg.phase_b_inv { -1.0f32 } else { 1.0f32 };
    let norm = 1.0 / (va + vb).max(1.0);
    let sum_re = (ha.0 * va + hb.0 * vb * pb) * norm;
    let sum_im = (ha.1 * va + hb.1 * vb * pb) * norm;

    let mag_db = |mag2: f32| -> f32 {
        (3.010_3 * crate::dsp::fast_log2(mag2.max(1e-8))).clamp(-36.0, 18.0)
    };
    let comp_db = mag_db(sum_re * sum_re + sum_im * sum_im);
    let a_db = mag_db((ha.0 * ha.0 + ha.1 * ha.1) * (va * va).max(1e-6));
    let b_db = mag_db((hb.0 * hb.0 + hb.1 * hb.1) * (vb * vb).max(1e-6));
    (comp_db, a_db, b_db)
}

/// Complete physical speaker-cab + isolated dual studio-mic + room-mic DSP engine (`.ocram_bss`, zero DTCM).
#[derive(Debug, Clone, Copy)]
pub struct WhiteboxCabEngine {
    ch: [CabChannelFilter; 2],
    cached_key: u64,
    cone_drive: f32,
    xfmr_a: f32,
    xfmr_b: f32,
    allpass_k: f32,
    baffle_mix: f32,
    room_er_idx_l: usize,
    room_er_idx_r: usize,
    room_fdn_idx: [usize; 4],
    room_fdn_lp: [f32; 4],
    room_hp_x_l: f32,
    room_hp_y_l: f32,
    room_hp_x_r: f32,
    room_hp_y_r: f32,
    room_mix_smooth: f32,
    pub last_resolved_cab: u8,
}

impl WhiteboxCabEngine {
    pub const fn zeroed() -> Self {
        Self {
            ch: [CabChannelFilter::zeroed(), CabChannelFilter::zeroed()],
            cached_key: u64::MAX,
            cone_drive: 0.08,
            xfmr_a: 0.0,
            xfmr_b: 0.0,
            allpass_k: 0.34,
            baffle_mix: 0.19,
            room_er_idx_l: 0,
            room_er_idx_r: 0,
            room_fdn_idx: [0; 4],
            room_fdn_lp: [0.0; 4],
            room_hp_x_l: 0.0,
            room_hp_y_l: 0.0,
            room_hp_x_r: 0.0,
            room_hp_y_r: 0.0,
            room_mix_smooth: 0.0,
            last_resolved_cab: 0,
        }
    }

    pub fn cached_key(&self) -> u64 {
        self.cached_key
    }

    pub fn clear_state(&mut self) {
        self.ch[0].clear_state();
        self.ch[1].clear_state();
        self.room_fdn_lp = [0.0; 4];
        self.room_hp_x_l = 0.0;
        self.room_hp_y_l = 0.0;
        self.room_hp_x_r = 0.0;
        self.room_hp_y_r = 0.0;
        self.room_mix_smooth = 0.0;
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    #[inline(always)]
    fn configure_dual(&mut self, cfg: &DualMicCabConfig, fs: f32) {
        let ax_a = (cfg.pos_a.clamp(0.0, 1.0) + if cfg.off_axis_a { 0.36 } else { 0.0 }).clamp(0.0, 1.0);
        let ds_a = cfg.dist_a.clamp(0.0, 1.0);
        let ax_b = (cfg.pos_b.clamp(0.0, 1.0) + if cfg.off_axis_b { 0.36 } else { 0.0 }).clamp(0.0, 1.0);
        let ds_b = cfg.dist_b.clamp(0.0, 1.0);
        let key = ((cfg.cab as u64) << 56)
            | ((cfg.mic_a as u64) << 52)
            | ((cfg.mic_b as u64) << 48)
            | (((ax_a * 64.0 + 0.5) as u64) << 40)
            | (((ds_a * 64.0 + 0.5) as u64) << 32)
            | (((ax_b * 64.0 + 0.5) as u64) << 24)
            | (((ds_b * 64.0 + 0.5) as u64) << 16)
            | (if fs < 46_000.0 { 0u64 } else { 1u64 });
        self.last_resolved_cab = cfg.cab as u8;
        if self.cached_key == key {
            return;
        }
        self.reconfigure_dual(cfg, ax_a, ds_a, ax_b, ds_b, key, fs);
    }

    #[cold]
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn reconfigure_dual(
        &mut self,
        cfg: &DualMicCabConfig,
        ax_a: f32,
        ds_a: f32,
        ax_b: f32,
        ds_b: f32,
        key: u64,
        fs: f32,
    ) {
        self.cached_key = key;

        let cs = cab_spec(cfg.cab);
        self.cone_drive = cs.cone_drive;
        self.xfmr_a = mic_spec(cfg.mic_a).xfmr_warmth;
        self.xfmr_b = mic_spec(cfg.mic_b).xfmr_warmth;
        self.allpass_k = cs.allpass_k;
        self.baffle_mix = cs.baffle_mix;

        for f in &mut self.ch {
            f.hp_box.set_high_pass(cs.hp_hz, fs, cs.hp_q);
            f.box_res.set_peaking(cs.res_hz, fs, cs.res_q, cs.res_db);
            f.box_notch.set_peaking(cs.notch_hz, fs, cs.notch_q, cs.notch_db);
            f.mic_a.configure(&cs, cfg.mic_a, ax_a, ds_a, fs);
            f.mic_b.configure(&cs, cfg.mic_b, ax_b, ds_b, fs);
        }
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    fn run_dual_mic_ch(
        &mut self,
        ch_idx: usize,
        buf: &mut [f32],
        baffle_buf: &mut [f32; 256],
        va: f32,
        vb: f32,
        dist_a: f32,
        dist_b: f32,
        phase_b: f32,
        norm: f32,
    ) {
        let use_a = va > 0.0001;
        let use_b = vb > 0.0001;
        if !use_a && !use_b {
            buf.fill(0.0);
            return;
        }
        let n = buf.len().min(64);
        let buf = &mut buf[..n];
        let drive = self.cone_drive;
        let xf_a = self.xfmr_a;
        let xf_b = self.xfmr_b;
        let ap_k = self.allpass_k;
        let b_mix = self.baffle_mix;
        let delay_a = (dist_a.clamp(0.0, 1.0) * 48.0 + 0.5) as usize;
        let delay_b = (dist_b.clamp(0.0, 1.0) * 48.0 + 0.5) as usize;
        let f = &mut self.ch[ch_idx & 1];

        for s in buf.iter_mut() {
            *s = (*s).clamp(-6.0, 6.0);
        }
        WbBiquad::process_block_3(&mut f.hp_box, &mut f.box_res, &mut f.box_notch, buf);

        let mut ap_x = f.ap_x;
        let mut ap_y = f.ap_y;
        let mut b_idx = f.baffle_idx & 255;
        let mut b_lp = f.baffle_lp;
        let mut lf_lp = f.lf_lp;
        let mut lf_env = f.lf_env;
        let dp1 = 1.0 + drive;
        let k_sq = 0.06 * drive;
        let k_as = 0.018 * drive;
        let has_drive = drive > 0.001;

        let mut tmp_b = [0.0f32; 64];
        for (i, s) in buf.iter_mut().enumerate() {
            let y_raw = *s;
            // Dynamic low-frequency cone air-excursion ("thump" < 200 Hz @ 48 kHz).
            lf_lp = flush_subnormal(lf_lp + 0.026 * (y_raw - lf_lp));
            let lf_abs = lf_lp.abs();
            lf_env = flush_subnormal(if lf_abs > lf_env {
                lf_env + 0.04 * (lf_abs - lf_env)
            } else {
                lf_env * 0.9994
            });
            let lf_push = lf_lp * (0.09 * (1.0 + (lf_env * 0.8).min(0.8)));
            let y2 = (y_raw + lf_push).clamp(-6.0, 6.0);

            let cone_nl = if has_drive {
                let d = y2 * dp1;
                let sq = (d * d).min(3.0);
                y2 * (1.0 - k_sq * sq) + k_as * d * y2.abs()
            } else {
                y2
            };
            let ap = ap_k * (cone_nl - ap_y) + ap_x;
            ap_x = cone_nl;
            ap_y = flush_subnormal(ap);

            // Pure-FIR baffle / multi-driver / grillcloth early acoustic reflections (0.23..3.15 ms).
            baffle_buf[b_idx] = ap;
            let ref_sum = baffle_buf[b_idx.wrapping_sub(11) & 255] * 0.22
                - baffle_buf[b_idx.wrapping_sub(26) & 255] * 0.17
                + baffle_buf[b_idx.wrapping_sub(49) & 255] * 0.13
                - baffle_buf[b_idx.wrapping_sub(89) & 255] * 0.10
                + baffle_buf[b_idx.wrapping_sub(151) & 255] * 0.07;
            b_lp = flush_subnormal(b_lp + 0.36 * (ref_sum - b_lp));
            let b_ref = b_mix * b_lp;

            if use_a && use_b {
                *s = baffle_buf[b_idx.wrapping_sub(delay_a) & 255] + b_ref;
                tmp_b[i] = baffle_buf[b_idx.wrapping_sub(delay_b) & 255] + b_ref;
            } else if use_a {
                *s = baffle_buf[b_idx.wrapping_sub(delay_a) & 255] + b_ref;
            } else {
                *s = baffle_buf[b_idx.wrapping_sub(delay_b) & 255] + b_ref;
            }
            b_idx = (b_idx + 1) & 255;
        }
        f.ap_x = ap_x;
        f.ap_y = ap_y;
        f.baffle_idx = b_idx;
        f.baffle_lp = b_lp;
        f.lf_lp = lf_lp;
        f.lf_env = lf_env;

        if use_a && use_b {
            f.mic_a.process_block(buf, xf_a);
            f.mic_b.process_block(&mut tmp_b[..n], xf_b);
            let va_n = va * norm;
            let vb_n = vb * phase_b * norm;
            for (a, b) in buf.iter_mut().zip(tmp_b[..n].iter()) {
                *a = *a * va_n + *b * vb_n;
            }
        } else if use_a {
            f.mic_a.process_block(buf, xf_a);
            let g = va * norm;
            for s in buf.iter_mut() {
                *s *= g;
            }
        } else {
            f.mic_b.process_block(buf, xf_b);
            let g = vb * phase_b * norm;
            for s in buf.iter_mut() {
                *s *= g;
            }
        }
    }

    /// Processes stereo speaker-cab + isolated Dual-Mic blending in-place. Returns `true` if R was deduplicated from L.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    pub fn process_dual_mic(
        &mut self,
        cfg: &DualMicCabConfig,
        level_gain: f32,
        fs: f32,
        left: &mut [f32],
        right: &mut [f32],
        baffle_l: &mut [f32; 256],
        baffle_r: &mut [f32; 256],
        do_l: bool,
        do_r: bool,
    ) -> bool {
        self.configure_dual(cfg, fs);
        let n = left.len().min(right.len());
        if n == 0 {
            return false;
        }
        let va = cfg.vol_a.clamp(0.0, 1.0);
        let vb = cfg.vol_b.clamp(0.0, 1.0);
        if va <= 0.0001 && vb <= 0.0001 {
            if do_l {
                left[..n].fill(0.0);
            }
            if do_r {
                right[..n].fill(0.0);
            }
            return do_l && do_r;
        }
        let phase_b = if cfg.phase_b_inv { -1.0f32 } else { 1.0f32 };
        let norm = (1.0 / (va + vb).max(1.0)) * level_gain;

        if do_l && do_r && left[..n] == right[..n] && self.states_match() {
            self.run_dual_mic_ch(
                0,
                &mut left[..n],
                baffle_l,
                va,
                vb,
                cfg.dist_a,
                cfg.dist_b,
                phase_b,
                norm,
            );
            right[..n].copy_from_slice(&left[..n]);
            baffle_r.copy_from_slice(baffle_l);
            self.sync_r_from_l();
            return true;
        }
        if do_l {
            self.run_dual_mic_ch(
                0,
                &mut left[..n],
                baffle_l,
                va,
                vb,
                cfg.dist_a,
                cfg.dist_b,
                phase_b,
                norm,
            );
        }
        if do_r {
            self.run_dual_mic_ch(
                1,
                &mut right[..n],
                baffle_r,
                va,
                vb,
                cfg.dist_a,
                cfg.dist_b,
                phase_b,
                norm,
            );
        }
        false
    }

    /// Back-compat single-mic convenience wrapper (runs Mic A at 100%, Mic B muted).
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    pub fn process_speaker_and_mic(
        &mut self,
        cab: WhiteboxCabId,
        mic: CabMicModel,
        axis: f32,
        dist: f32,
        level_gain: f32,
        fs: f32,
        left: &mut [f32],
        right: &mut [f32],
        do_l: bool,
        do_r: bool,
    ) -> bool {
        let cfg = DualMicCabConfig {
            cab,
            mic_a: mic,
            vol_a: 1.0,
            pos_a: axis,
            dist_a: dist,
            off_axis_a: false,
            mic_b: CabMicModel::Rib121,
            vol_b: 0.0,
            pos_b: 0.55,
            dist_b: 0.30,
            off_axis_b: false,
            phase_b_inv: false,
        };
        let mut baffle_l = [0.0f32; 256];
        let mut baffle_r = [0.0f32; 256];
        self.process_dual_mic(
            &cfg,
            level_gain,
            fs,
            left,
            right,
            &mut baffle_l,
            &mut baffle_r,
            do_l,
            do_r,
        )
    }

    #[inline]
    pub fn states_match(&self) -> bool {
        (self.ch[0].ap_y - self.ch[1].ap_y).abs() < 1e-6
            && (self.ch[0].ap_x - self.ch[1].ap_x).abs() < 1e-6
            && self.ch[0].baffle_idx == self.ch[1].baffle_idx
            && (self.ch[0].baffle_lp - self.ch[1].baffle_lp).abs() < 1e-6
            && (self.ch[0].lf_lp - self.ch[1].lf_lp).abs() < 1e-6
            && (self.ch[0].lf_env - self.ch[1].lf_env).abs() < 1e-6
    }

    #[inline]
    pub fn sync_r_from_l(&mut self) {
        self.ch[1] = self.ch[0];
    }

    /// True stereo early-reflection + 4-line Householder FDN studio room-mic layer.
    /// Operates strictly in `.sdram_bss` room ring buffers and respects L/R routing.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    pub fn process_room_mic(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        er_l: &mut [f32; CAB_ROOM_BUF_LEN],
        er_r: &mut [f32; CAB_ROOM_BUF_LEN],
        fdn: &mut [[f32; CAB_ROOM_BUF_LEN + 64]; 4],
        room_mix: f32,
        room_size: f32,
        room_type: CabRoomType,
        fs: f32,
        do_l: bool,
        do_r: bool,
    ) {
        let n = left.len().min(right.len()).min(64);
        let left = &mut left[..n];
        let right = &mut right[..n];
        if n == 0 || (!do_l && !do_r) {
            return;
        }
        let target_mix = room_mix.clamp(0.0, 1.0);
        if target_mix < 0.002 && self.room_mix_smooth < 0.002 {
            self.room_mix_smooth = 0.0;
            return;
        }

        let sz = room_size.clamp(0.0, 1.0);
        let (type_scale, fdn_fb, damp_alpha, tail_gain) = match room_type {
            CabRoomType::IsoBooth => (0.58 + 0.42 * sz, 0.34 + 0.14 * sz, 0.32, 0.28),
            CabRoomType::LiveRoom => (0.85 + 0.65 * sz, 0.46 + 0.18 * sz, 0.46, 0.36),
            CabRoomType::StudioHall => (1.15 + 0.85 * sz, 0.56 + 0.18 * sz, 0.56, 0.44),
        };
        let sr_scale = (fs / 48_000.0).clamp(0.85, 1.1) * type_scale;

        // Prime-ratio early reflections (2.5 ms .. 32 ms range) asymmetric between L and R room mics
        let er_l_taps: [(usize, f32); 6] = [
            (((137.0 * sr_scale) as usize).clamp(12, CAB_ROOM_BUF_MASK - 2), 0.34),
            (((269.0 * sr_scale) as usize).clamp(24, CAB_ROOM_BUF_MASK - 2), -0.26),
            (((419.0 * sr_scale) as usize).clamp(36, CAB_ROOM_BUF_MASK - 2), 0.21),
            (((613.0 * sr_scale) as usize).clamp(48, CAB_ROOM_BUF_MASK - 2), -0.17),
            (((853.0 * sr_scale) as usize).clamp(64, CAB_ROOM_BUF_MASK - 2), 0.14),
            (((1097.0 * sr_scale) as usize).clamp(80, CAB_ROOM_BUF_MASK - 2), -0.10),
        ];
        let er_r_taps: [(usize, f32); 6] = [
            (((163.0 * sr_scale) as usize).clamp(14, CAB_ROOM_BUF_MASK - 2), 0.33),
            (((293.0 * sr_scale) as usize).clamp(26, CAB_ROOM_BUF_MASK - 2), -0.25),
            (((449.0 * sr_scale) as usize).clamp(38, CAB_ROOM_BUF_MASK - 2), 0.20),
            (((647.0 * sr_scale) as usize).clamp(50, CAB_ROOM_BUF_MASK - 2), -0.16),
            (((887.0 * sr_scale) as usize).clamp(66, CAB_ROOM_BUF_MASK - 2), 0.13),
            (((1151.0 * sr_scale) as usize).clamp(82, CAB_ROOM_BUF_MASK - 2), -0.10),
        ];
        let fdn_delays: [usize; 4] = [
            ((541.0 * sr_scale) as usize).clamp(40, CAB_ROOM_BUF_MASK - 2),
            ((701.0 * sr_scale) as usize).clamp(50, CAB_ROOM_BUF_MASK - 2),
            ((863.0 * sr_scale) as usize).clamp(60, CAB_ROOM_BUF_MASK - 2),
            ((1019.0 * sr_scale) as usize).clamp(70, CAB_ROOM_BUF_MASK - 2),
        ];

        const HP_R: f32 = 0.9805; // ~150 Hz room-mic bottom tightener @ 48 kHz
        let mut idx_l = self.room_er_idx_l & CAB_ROOM_BUF_MASK;
        let mut idx_r = self.room_er_idx_r & CAB_ROOM_BUF_MASK;
        let mut f_idx = [
            self.room_fdn_idx[0] & CAB_ROOM_BUF_MASK,
            self.room_fdn_idx[1] & CAB_ROOM_BUF_MASK,
            self.room_fdn_idx[2] & CAB_ROOM_BUF_MASK,
            self.room_fdn_idx[3] & CAB_ROOM_BUF_MASK,
        ];
        let mut mix_s = self.room_mix_smooth;
        let smooth_active = (target_mix - mix_s).abs() >= 1.0e-5;
        if !smooth_active {
            mix_s = target_mix;
        }
        let mut lp0 = self.room_fdn_lp[0];
        let mut lp1 = self.room_fdn_lp[1];
        let mut lp2 = self.room_fdn_lp[2];
        let mut lp3 = self.room_fdn_lp[3];
        let mut hp_xl = self.room_hp_x_l;
        let mut hp_yl = self.room_hp_y_l;
        let mut hp_xr = self.room_hp_x_r;
        let mut hp_yr = self.room_hp_y_r;
        let fix_dry_wt = 1.0 - 0.14 * mix_s;
        let fix_wet_wt = mix_s * 0.72;

        for i in 0..n {
            let (dry_wt, wet_wt) = if smooth_active {
                mix_s += (target_mix - mix_s) * 0.04;
                (1.0 - 0.14 * mix_s, mix_s * 0.72)
            } else {
                (fix_dry_wt, fix_wet_wt)
            };
            let dry_l = if do_l { left[i] } else { 0.0 };
            let dry_r = if do_r { right[i] } else { 0.0 };

            let mut early_l = 0.0f32;
            let mut early_r = 0.0f32;
            if do_l {
                er_l[idx_l] = dry_l;
                early_l = er_l[idx_l.wrapping_sub(er_l_taps[0].0) & CAB_ROOM_BUF_MASK] * er_l_taps[0].1
                    + er_l[idx_l.wrapping_sub(er_l_taps[1].0) & CAB_ROOM_BUF_MASK] * er_l_taps[1].1
                    + er_l[idx_l.wrapping_sub(er_l_taps[2].0) & CAB_ROOM_BUF_MASK] * er_l_taps[2].1
                    + er_l[idx_l.wrapping_sub(er_l_taps[3].0) & CAB_ROOM_BUF_MASK] * er_l_taps[3].1
                    + er_l[idx_l.wrapping_sub(er_l_taps[4].0) & CAB_ROOM_BUF_MASK] * er_l_taps[4].1
                    + er_l[idx_l.wrapping_sub(er_l_taps[5].0) & CAB_ROOM_BUF_MASK] * er_l_taps[5].1;
                idx_l = (idx_l + 1) & CAB_ROOM_BUF_MASK;
            }
            if do_r {
                er_r[idx_r] = dry_r;
                early_r = er_r[idx_r.wrapping_sub(er_r_taps[0].0) & CAB_ROOM_BUF_MASK] * er_r_taps[0].1
                    + er_r[idx_r.wrapping_sub(er_r_taps[1].0) & CAB_ROOM_BUF_MASK] * er_r_taps[1].1
                    + er_r[idx_r.wrapping_sub(er_r_taps[2].0) & CAB_ROOM_BUF_MASK] * er_r_taps[2].1
                    + er_r[idx_r.wrapping_sub(er_r_taps[3].0) & CAB_ROOM_BUF_MASK] * er_r_taps[3].1
                    + er_r[idx_r.wrapping_sub(er_r_taps[4].0) & CAB_ROOM_BUF_MASK] * er_r_taps[4].1
                    + er_r[idx_r.wrapping_sub(er_r_taps[5].0) & CAB_ROOM_BUF_MASK] * er_r_taps[5].1;
                idx_r = (idx_r + 1) & CAB_ROOM_BUF_MASK;
            }

            // 4-line Householder FDN late diffuse tail
            let d0 = fdn[0][f_idx[0].wrapping_sub(fdn_delays[0]) & CAB_ROOM_BUF_MASK];
            let d1 = fdn[1][f_idx[1].wrapping_sub(fdn_delays[1]) & CAB_ROOM_BUF_MASK];
            let d2 = fdn[2][f_idx[2].wrapping_sub(fdn_delays[2]) & CAB_ROOM_BUF_MASK];
            let d3 = fdn[3][f_idx[3].wrapping_sub(fdn_delays[3]) & CAB_ROOM_BUF_MASK];

            lp0 = flush_subnormal(lp0 + damp_alpha * (d0 - lp0));
            lp1 = flush_subnormal(lp1 + damp_alpha * (d1 - lp1));
            lp2 = flush_subnormal(lp2 + damp_alpha * (d2 - lp2));
            lp3 = flush_subnormal(lp3 + damp_alpha * (d3 - lp3));

            let sum_h = 0.5 * (lp0 + lp1 + lp2 + lp3);
            let in_l = if do_l && !do_r {
                dry_l
            } else if do_r && !do_l {
                dry_r
            } else {
                0.707 * dry_l + 0.293 * early_l
            };
            let in_r = if do_r && !do_l {
                dry_r
            } else if do_l && !do_r {
                dry_l
            } else {
                0.707 * dry_r + 0.293 * early_r
            };

            fdn[0][f_idx[0]] = flush_subnormal(in_l * 0.35 + (sum_h - lp0) * fdn_fb);
            fdn[1][f_idx[1]] = flush_subnormal(in_r * 0.35 + (sum_h - lp1) * fdn_fb);
            fdn[2][f_idx[2]] = flush_subnormal(in_l * 0.25 + (sum_h - lp2) * fdn_fb);
            fdn[3][f_idx[3]] = flush_subnormal(in_r * 0.25 + (sum_h - lp3) * fdn_fb);
            f_idx[0] = (f_idx[0] + 1) & CAB_ROOM_BUF_MASK;
            f_idx[1] = (f_idx[1] + 1) & CAB_ROOM_BUF_MASK;
            f_idx[2] = (f_idx[2] + 1) & CAB_ROOM_BUF_MASK;
            f_idx[3] = (f_idx[3] + 1) & CAB_ROOM_BUF_MASK;

            if do_l {
                let raw_l = early_l * 0.58 + (lp0 - lp2) * tail_gain;
                let hp_l = HP_R * (hp_yl + raw_l - hp_xl);
                hp_xl = raw_l;
                hp_yl = flush_subnormal(hp_l);
                left[i] = dry_l * dry_wt + hp_l * wet_wt;
            }
            if do_r {
                let raw_r = early_r * 0.58 + (lp1 - lp3) * tail_gain;
                let hp_r = HP_R * (hp_yr + raw_r - hp_xr);
                hp_xr = raw_r;
                hp_yr = flush_subnormal(hp_r);
                right[i] = dry_r * dry_wt + hp_r * wet_wt;
            }
        }

        self.room_fdn_lp = [lp0, lp1, lp2, lp3];
        self.room_hp_x_l = hp_xl;
        self.room_hp_y_l = hp_yl;
        self.room_hp_x_r = hp_xr;
        self.room_hp_y_r = hp_yr;
        self.room_er_idx_l = idx_l;
        self.room_er_idx_r = idx_r;
        self.room_fdn_idx = f_idx;
        self.room_mix_smooth = mix_s;
    }
}
