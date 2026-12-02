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
                        BuiltinAmpId::CaliDoubleClean | BuiltinAmpId::DualTreadCh1 => {
                            Self::CaliSilver2x12
                        }
                        BuiltinAmpId::BritChime30 => Self::CobaltBell2x12,
                        BuiltinAmpId::BritStack800 => Self::GreenCone4x12,
                        BuiltinAmpId::CitrusRoar120 => Self::CitrusHeavy4x12,
                        BuiltinAmpId::SoloLead100 => Self::BritVCone4x12,
                        BuiltinAmpId::DualTreadCh2 | BuiltinAmpId::DualTreadCh3 => {
                            Self::Oversized4x12
                        }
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
}

/// Studio close-microphone voicings with fictional names modeled after studio guitar mics.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CabMicModel {
    Dyn57 = 0,
    Dyn421 = 1,
    Ribbon121 = 2,
    Cond87 = 3,
    Dyn906 = 4,
    Ribbon160 = 5,
}

impl CabMicModel {
    pub const COUNT: usize = 6;

    #[inline]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Dyn421,
            2 => Self::Ribbon121,
            3 => Self::Cond87,
            4 => Self::Dyn906,
            5 => Self::Ribbon160,
            _ => Self::Dyn57,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Dyn57 => "Dyn 57",
            Self::Dyn421 => "Dyn 421",
            Self::Ribbon121 => "Ribbon 121",
            Self::Cond87 => "Cond 87",
            Self::Dyn906 => "Dyn 906",
            Self::Ribbon160 => "Ribbon 160",
        }
    }

    pub const fn short_label(self) -> &'static [u8] {
        match self {
            Self::Dyn57 => b"DYN57",
            Self::Dyn421 => b"DYN421",
            Self::Ribbon121 => b"RIB121",
            Self::Cond87 => b"CND87",
            Self::Dyn906 => b"DYN906",
            Self::Ribbon160 => b"RIB160",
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
            hp_hz: 82.0,
            hp_q: 0.84,
            res_hz: 104.0,
            res_db: 4.2,
            res_q: 2.1,
            notch_hz: 375.0,
            notch_db: -2.4,
            notch_q: 1.15,
            cone1_hz: 1850.0,
            cone1_db: 4.5,
            cone1_q: 1.35,
            cone2_hz: 3150.0,
            cone2_db: 3.1,
            cone2_q: 1.55,
            lp_hz: 4900.0,
            lp_q: 0.82,
            cone_drive: 0.08,
            allpass_k: 0.34,
        },
        WhiteboxCabId::GreenCone4x12 => CabAcousticSpec {
            hp_hz: 78.0,
            hp_q: 0.78,
            res_hz: 98.0,
            res_db: 3.6,
            res_q: 1.95,
            notch_hz: 340.0,
            notch_db: -1.6,
            notch_q: 1.05,
            cone1_hz: 1480.0,
            cone1_db: 3.9,
            cone1_q: 1.25,
            cone2_hz: 2600.0,
            cone2_db: 2.4,
            cone2_q: 1.45,
            lp_hz: 4450.0,
            lp_q: 0.76,
            cone_drive: 0.14,
            allpass_k: 0.38,
        },
        WhiteboxCabId::Oversized4x12 => CabAcousticSpec {
            hp_hz: 68.0,
            hp_q: 0.90,
            res_hz: 88.0,
            res_db: 5.0,
            res_q: 2.25,
            notch_hz: 310.0,
            notch_db: -3.0,
            notch_q: 1.20,
            cone1_hz: 2150.0,
            cone1_db: 4.7,
            cone1_q: 1.45,
            cone2_hz: 3450.0,
            cone2_db: 3.4,
            cone2_q: 1.65,
            lp_hz: 5250.0,
            lp_q: 0.85,
            cone_drive: 0.06,
            allpass_k: 0.31,
        },
        WhiteboxCabId::CitrusHeavy4x12 => CabAcousticSpec {
            hp_hz: 74.0,
            hp_q: 0.84,
            res_hz: 94.0,
            res_db: 4.5,
            res_q: 2.05,
            notch_hz: 325.0,
            notch_db: -1.2,
            notch_q: 1.00,
            cone1_hz: 1180.0,
            cone1_db: 3.5,
            cone1_q: 1.20,
            cone2_hz: 2250.0,
            cone2_db: 2.0,
            cone2_q: 1.40,
            lp_hz: 4200.0,
            lp_q: 0.74,
            cone_drive: 0.13,
            allpass_k: 0.41,
        },
        WhiteboxCabId::CaliSilver2x12 => CabAcousticSpec {
            hp_hz: 86.0,
            hp_q: 0.66,
            res_hz: 96.0,
            res_db: 2.3,
            res_q: 1.65,
            notch_hz: 420.0,
            notch_db: -2.0,
            notch_q: 0.95,
            cone1_hz: 1650.0,
            cone1_db: 2.0,
            cone1_q: 1.15,
            cone2_hz: 3700.0,
            cone2_db: 4.2,
            cone2_q: 1.35,
            lp_hz: 5850.0,
            lp_q: 0.72,
            cone_drive: 0.05,
            allpass_k: 0.24,
        },
        WhiteboxCabId::CobaltBell2x12 => CabAcousticSpec {
            hp_hz: 88.0,
            hp_q: 0.68,
            res_hz: 102.0,
            res_db: 2.6,
            res_q: 1.75,
            notch_hz: 405.0,
            notch_db: -1.5,
            notch_q: 0.95,
            cone1_hz: 2380.0,
            cone1_db: 4.6,
            cone1_q: 1.45,
            cone2_hz: 3880.0,
            cone2_db: 2.9,
            cone2_q: 1.50,
            lp_hz: 5250.0,
            lp_q: 0.74,
            cone_drive: 0.17,
            allpass_k: 0.29,
        },
        WhiteboxCabId::TweedPine1x12 => CabAcousticSpec {
            hp_hz: 102.0,
            hp_q: 0.72,
            res_hz: 122.0,
            res_db: 3.2,
            res_q: 1.85,
            notch_hz: 460.0,
            notch_db: -2.3,
            notch_q: 1.10,
            cone1_hz: 1350.0,
            cone1_db: 3.7,
            cone1_q: 1.25,
            cone2_hz: 2900.0,
            cone2_db: 2.5,
            cone2_q: 1.45,
            lp_hz: 4600.0,
            lp_q: 0.72,
            cone_drive: 0.22,
            allpass_k: 0.27,
        },
    }
}

const fn mic_spec(mic: CabMicModel) -> MicAcousticSpec {
    match mic {
        CabMicModel::Dyn57 => MicAcousticSpec {
            base_low_db: -0.9,
            prox_max_db: 2.8,
            prox_hz: 135.0,
            mid_hz: 3550.0,
            mid_db: 3.4,
            mid_q: 1.35,
            hi_hz: 6800.0,
            hi_db: -3.6,
            xfmr_warmth: 0.0,
        },
        CabMicModel::Dyn421 => MicAcousticSpec {
            base_low_db: 1.1,
            prox_max_db: 3.4,
            prox_hz: 115.0,
            mid_hz: 4250.0,
            mid_db: 3.8,
            mid_q: 1.45,
            hi_hz: 7500.0,
            hi_db: -1.8,
            xfmr_warmth: 0.0,
        },
        CabMicModel::Ribbon121 => MicAcousticSpec {
            base_low_db: 1.4,
            prox_max_db: 5.8,
            prox_hz: 145.0,
            mid_hz: 1850.0,
            mid_db: -1.4,
            mid_q: 0.90,
            hi_hz: 4800.0,
            hi_db: -5.4,
            xfmr_warmth: 0.10,
        },
        CabMicModel::Cond87 => MicAcousticSpec {
            base_low_db: 0.6,
            prox_max_db: 2.2,
            prox_hz: 120.0,
            mid_hz: 2800.0,
            mid_db: 1.4,
            mid_q: 1.00,
            hi_hz: 8200.0,
            hi_db: 2.4,
            xfmr_warmth: 0.02,
        },
        CabMicModel::Dyn906 => MicAcousticSpec {
            base_low_db: -0.4,
            prox_max_db: 2.5,
            prox_hz: 130.0,
            mid_hz: 2450.0,
            mid_db: 3.0,
            mid_q: 1.20,
            hi_hz: 6200.0,
            hi_db: -2.8,
            xfmr_warmth: 0.0,
        },
        CabMicModel::Ribbon160 => MicAcousticSpec {
            base_low_db: 0.7,
            prox_max_db: 3.4,
            prox_hz: 135.0,
            mid_hz: 1600.0,
            mid_db: 1.2,
            mid_q: 0.95,
            hi_hz: 5400.0,
            hi_db: -3.4,
            xfmr_warmth: 0.07,
        },
    }
}

#[derive(Debug, Clone, Copy)]
struct CabChannelFilter {
    hp_box: WbBiquad,
    box_res: WbBiquad,
    box_notch: WbBiquad,
    cone_p1: WbBiquad,
    cone_p2: WbBiquad,
    cone_lp: WbBiquad,
    mic_low: WbBiquad,
    mic_mid: WbBiquad,
    mic_hi: WbBiquad,
    ap_x: f32,
    ap_y: f32,
}

impl CabChannelFilter {
    const fn zeroed() -> Self {
        Self {
            hp_box: WbBiquad::identity(),
            box_res: WbBiquad::identity(),
            box_notch: WbBiquad::identity(),
            cone_p1: WbBiquad::identity(),
            cone_p2: WbBiquad::identity(),
            cone_lp: WbBiquad::identity(),
            mic_low: WbBiquad::identity(),
            mic_mid: WbBiquad::identity(),
            mic_hi: WbBiquad::identity(),
            ap_x: 0.0,
            ap_y: 0.0,
        }
    }

    fn clear_state(&mut self) {
        self.hp_box.clear();
        self.box_res.clear();
        self.box_notch.clear();
        self.cone_p1.clear();
        self.cone_p2.clear();
        self.cone_lp.clear();
        self.mic_low.clear();
        self.mic_mid.clear();
        self.mic_hi.clear();
        self.ap_x = 0.0;
        self.ap_y = 0.0;
    }
}

/// Complete physical speaker-cab + studio-mic + room-mic DSP engine (`.ocram_bss`, zero DTCM).
#[derive(Debug, Clone, Copy)]
pub struct WhiteboxCabEngine {
    ch: [CabChannelFilter; 2],
    cached_key: u64,
    cone_drive: f32,
    xfmr_warmth: f32,
    allpass_k: f32,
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
            xfmr_warmth: 0.0,
            allpass_k: 0.34,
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

    #[inline(never)]
    fn configure(&mut self, cab: WhiteboxCabId, mic: CabMicModel, axis: f32, dist: f32, fs: f32) {
        let ax = axis.clamp(0.0, 1.0);
        let ds = dist.clamp(0.0, 1.0);
        let ax_q = (ax * 64.0 + 0.5) as u64;
        let ds_q = (ds * 64.0 + 0.5) as u64;
        let fs_q = if fs < 46_000.0 { 0u64 } else { 1u64 };
        let key = ((cab as u64) << 24)
            | ((mic as u64) << 16)
            | (ax_q << 8)
            | (ds_q << 1)
            | fs_q;
        self.last_resolved_cab = cab as u8;
        if self.cached_key == key {
            return;
        }
        self.cached_key = key;

        let cs = cab_spec(cab);
        let ms = mic_spec(mic);
        self.cone_drive = cs.cone_drive;
        self.xfmr_warmth = ms.xfmr_warmth;
        self.allpass_k = cs.allpass_k;

        // Off-axis (`ax`: 0=center cap .. 1=cone edge) lowers beaming & softens harsh upper peaks.
        let cone_shift = 1.0 - 0.34 * ax;
        let cone_gain_scale = 1.0 - 0.42 * ax;
        let lp_fc = (cs.lp_hz * (1.0 - 0.44 * ax)).clamp(1900.0, 6500.0);

        // Proximity effect peaks up close (`ds -> 0`) and decays as ~(1 - dist)^1.6.
        let one_minus_d = 1.0 - ds;
        let prox_curve = one_minus_d * fast_sqrt_wb(one_minus_d);
        let low_db = ms.base_low_db + ms.prox_max_db * prox_curve + 1.5 * ax;
        let air_atten_db = -2.4 * ds;

        for f in &mut self.ch {
            f.hp_box.set_high_pass(cs.hp_hz, fs, cs.hp_q);
            f.box_res.set_peaking(cs.res_hz, fs, cs.res_q, cs.res_db);
            f.box_notch.set_peaking(cs.notch_hz, fs, cs.notch_q, cs.notch_db);
            f.cone_p1.set_peaking(
                cs.cone1_hz * (1.0 - 0.22 * ax),
                fs,
                cs.cone1_q,
                cs.cone1_db * (1.0 - 0.25 * ax),
            );
            f.cone_p2
                .set_peaking(cs.cone2_hz * cone_shift, fs, cs.cone2_q, cs.cone2_db * cone_gain_scale);
            f.cone_lp.set_low_pass(lp_fc, fs, cs.lp_q);
            f.mic_low.set_low_shelf(ms.prox_hz, fs, 0.72, low_db);
            f.mic_mid
                .set_peaking(ms.mid_hz * (1.0 - 0.16 * ax), fs, ms.mid_q, ms.mid_db * (1.0 - 0.28 * ax));
            f.mic_hi
                .set_high_shelf(ms.hi_hz, fs, 0.68, ms.hi_db + air_atten_db - 1.2 * ax);
        }
    }

    #[inline(always)]
    fn process_sample_ch(&mut self, ch_idx: usize, x_in: f32) -> f32 {
        let drive = self.cone_drive;
        let xfmr = self.xfmr_warmth;
        let ap_k = self.allpass_k;
        let f = &mut self.ch[ch_idx];

        let x = x_in.clamp(-6.0, 6.0);
        // Enclosure acoustic filter + Helmholtz baffle resonance + standing-wave dip
        let y0 = f.hp_box.process(x);
        let y1 = f.box_res.process(y0);
        let y2 = f.box_notch.process(y1);

        // Mild paper-cone progressive compliance nonlinearity
        let cone_nl = if drive > 0.001 {
            let d = y2 * (1.0 + drive);
            let sq = d * d;
            y2 * (1.0 - 0.06 * drive * sq.min(3.0)) + 0.018 * drive * d * y2.abs()
        } else {
            y2
        };

        // Speaker cone / dust-cap beaming + 1st-order enclosure diffraction allpass
        let c1 = f.cone_p1.process(cone_nl);
        let c2 = f.cone_p2.process(c1);
        let lp = f.cone_lp.process(c2);
        let ap = ap_k * (lp - f.ap_y) + f.ap_x;
        f.ap_x = lp;
        f.ap_y = flush_subnormal(ap);

        // Microphone capsule + transformer warmth + proximity low shelf + presence/top
        let mic_in = if xfmr > 0.001 {
            ap + xfmr * 0.025 * ap * ap.clamp(-1.5, 1.5)
        } else {
            ap
        };
        let m0 = f.mic_low.process(mic_in);
        let m1 = f.mic_mid.process(m0);
        f.mic_hi.process(m1)
    }

    /// Processes stereo speaker + close-mic path in-place. Returns `true` if mono R channel
    /// was deduplicated verbatim from L.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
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
        self.configure(cab, mic, axis, dist, fs);
        let n = left.len().min(right.len());
        if n == 0 {
            return false;
        }
        if do_l && do_r && left[..n] == right[..n] && self.states_match() {
            for s in &mut left[..n] {
                *s = self.process_sample_ch(0, *s) * level_gain;
            }
            right[..n].copy_from_slice(&left[..n]);
            self.sync_r_from_l();
            return true;
        }
        if do_l {
            for s in &mut left[..n] {
                *s = self.process_sample_ch(0, *s) * level_gain;
            }
        }
        if do_r {
            for s in &mut right[..n] {
                *s = self.process_sample_ch(1, *s) * level_gain;
            }
        }
        false
    }

    #[inline]
    fn states_match(&self) -> bool {
        (self.ch[0].ap_y - self.ch[1].ap_y).abs() < 1e-6
            && (self.ch[0].ap_x - self.ch[1].ap_x).abs() < 1e-6
    }

    #[inline]
    fn sync_r_from_l(&mut self) {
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
        fdn: &mut [[f32; CAB_ROOM_BUF_LEN]; 4],
        room_mix: f32,
        room_size: f32,
        room_type: CabRoomType,
        fs: f32,
        do_l: bool,
        do_r: bool,
    ) {
        let n = left.len().min(right.len());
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
        let mut idx_l = self.room_er_idx_l;
        let mut idx_r = self.room_er_idx_r;
        let mut f_idx = self.room_fdn_idx;
        let mut mix_s = self.room_mix_smooth;

        for i in 0..n {
            mix_s += (target_mix - mix_s) * 0.04;
            let dry_l = if do_l { left[i] } else { 0.0 };
            let dry_r = if do_r { right[i] } else { 0.0 };

            let mut early_l = 0.0f32;
            let mut early_r = 0.0f32;
            if do_l {
                er_l[idx_l] = dry_l;
                for &(d, g) in &er_l_taps {
                    early_l += er_l[idx_l.wrapping_sub(d) & CAB_ROOM_BUF_MASK] * g;
                }
                idx_l = (idx_l + 1) & CAB_ROOM_BUF_MASK;
            }
            if do_r {
                er_r[idx_r] = dry_r;
                for &(d, g) in &er_r_taps {
                    early_r += er_r[idx_r.wrapping_sub(d) & CAB_ROOM_BUF_MASK] * g;
                }
                idx_r = (idx_r + 1) & CAB_ROOM_BUF_MASK;
            }

            // 4-line Householder FDN late diffuse tail
            let d0 = fdn[0][f_idx[0].wrapping_sub(fdn_delays[0]) & CAB_ROOM_BUF_MASK];
            let d1 = fdn[1][f_idx[1].wrapping_sub(fdn_delays[1]) & CAB_ROOM_BUF_MASK];
            let d2 = fdn[2][f_idx[2].wrapping_sub(fdn_delays[2]) & CAB_ROOM_BUF_MASK];
            let d3 = fdn[3][f_idx[3].wrapping_sub(fdn_delays[3]) & CAB_ROOM_BUF_MASK];

            let lp0 = self.room_fdn_lp[0] + damp_alpha * (d0 - self.room_fdn_lp[0]);
            let lp1 = self.room_fdn_lp[1] + damp_alpha * (d1 - self.room_fdn_lp[1]);
            let lp2 = self.room_fdn_lp[2] + damp_alpha * (d2 - self.room_fdn_lp[2]);
            let lp3 = self.room_fdn_lp[3] + damp_alpha * (d3 - self.room_fdn_lp[3]);
            self.room_fdn_lp = [
                flush_subnormal(lp0),
                flush_subnormal(lp1),
                flush_subnormal(lp2),
                flush_subnormal(lp3),
            ];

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

            let w0 = in_l * 0.35 + (sum_h - lp0) * fdn_fb;
            let w1 = in_r * 0.35 + (sum_h - lp1) * fdn_fb;
            let w2 = in_l * 0.25 + (sum_h - lp2) * fdn_fb;
            let w3 = in_r * 0.25 + (sum_h - lp3) * fdn_fb;

            fdn[0][f_idx[0]] = flush_subnormal(w0);
            fdn[1][f_idx[1]] = flush_subnormal(w1);
            fdn[2][f_idx[2]] = flush_subnormal(w2);
            fdn[3][f_idx[3]] = flush_subnormal(w3);
            for k in 0..4 {
                f_idx[k] = (f_idx[k] + 1) & CAB_ROOM_BUF_MASK;
            }

            if do_l {
                let raw_l = early_l * 0.58 + (lp0 - lp2) * tail_gain;
                let hp_l = HP_R * (self.room_hp_y_l + raw_l - self.room_hp_x_l);
                self.room_hp_x_l = raw_l;
                self.room_hp_y_l = flush_subnormal(hp_l);
                left[i] = dry_l * (1.0 - 0.14 * mix_s) + hp_l * (mix_s * 0.72);
            }
            if do_r {
                let raw_r = early_r * 0.58 + (lp1 - lp3) * tail_gain;
                let hp_r = HP_R * (self.room_hp_y_r + raw_r - self.room_hp_x_r);
                self.room_hp_x_r = raw_r;
                self.room_hp_y_r = flush_subnormal(hp_r);
                right[i] = dry_r * (1.0 - 0.14 * mix_s) + hp_r * (mix_s * 0.72);
            }
        }

        self.room_er_idx_l = idx_l;
        self.room_er_idx_r = idx_r;
        self.room_fdn_idx = f_idx;
        self.room_mix_smooth = mix_s;
    }
}
