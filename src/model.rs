// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150 — GP-150 preset, effects database, library slot, and WAV IR models.

use std::sync::OnceLock;

use serde::Deserialize;

use crate::protocol::{LibraryKind, OWBX_WIRE_LEN, WhiteboxSpec, WhiteboxTopology};
use opengp150_core::nam::{
    A2_LITE_CHANNELS, A2_LITE_DILATIONS, A2_LITE_HEAD_K, A2_LITE_KERNELS, A2_LITE_LAYERS,
    A2_LITE_WEIGHT_COUNT, NAM_MAX_CHANNELS, NAM_MAX_LAYERS, NamA2LiteEngine, NamActivation,
    OPNM_MAGIC, OPNM_WIRE_LEN,
};
use opengp150_core::whitebox::{
    BUILTIN_AMP_COUNT, BUILTIN_AMP_METAS, OWBX_MAGIC, WB_STAGE_POWER, WB_STAGE_PRE,
    WB_STAGE_PREAMP, WB_STAGE_TONESTACK, WhiteboxRoutingPreset, parse_builtin_amp_name,
};
pub use opengp150_core::{PRESET_LEN, ParamTaper, ParamUnit};

pub const IMPORT_RECORD_LEN: usize = 0x201c; // 8220 bytes
pub const IMPORT_PAYLOAD_MAX: usize = 0x2000; // 8192 bytes

pub const SLOT_SHORT_NAMES: [&str; 12] = [
    "PRE", "WAH", "DST", "NAM", "AMP", "NR", "CAB", "EQ", "MOD", "DLY", "RVB", "VOL",
];

pub const CATEGORY_SHORT_NAMES: [&str; opengp150_core::CATEGORY_COUNT] = [
    "PRE", "WAH", "DST", "NAM", "AMP", "NR", "CAB", "EQ", "MOD", "DLY", "RVB", "VOL", "AMIX", "USB",
];

fn default_unit() -> ParamUnit {
    ParamUnit::Plain
}
fn default_taper() -> ParamTaper {
    ParamTaper::Linear
}

#[derive(Debug, Clone, Deserialize)]
pub struct ParamDef {
    pub name: String,
    pub low: f32,
    pub high: f32,
    pub step: f32,
    pub index: u8,
    #[serde(default)]
    pub default: f32,
    #[serde(skip, default = "default_unit")]
    pub unit: ParamUnit,
    #[serde(skip, default = "default_taper")]
    pub taper: ParamTaper,
    #[serde(default)]
    pub labels: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct EffectDef {
    pub index: u32,
    pub id: u32,
    pub native: u32,
    pub name: String,
    pub weight: f32,
    #[serde(default)]
    pub params: Vec<ParamDef>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct EffectsDb {
    pub groups: Vec<Vec<EffectDef>>,
}

static EFFECTS_DB: OnceLock<EffectsDb> = OnceLock::new();

/// Builds the OpenGP150 catalog straight from the firmware's own model tables so that every model
/// the desktop app offers is a model the firmware DSP really implements (`0xE4CC_VVVV` IDs).
fn build_effects_db() -> EffectsDb {
    use opengp150_core::{
        CAB_IR_BANK, CATEGORY_COUNT, MODELS, NAM_BANK, ParamUnit, effect_id_for_model,
        effect_param_descs,
    };
    const WEIGHTS: [f32; CATEGORY_COUNT] = [3.0, 3.0, 3.0, 8.0, 6.0, 2.0, 10.0, 2.5, 4.5, 4.0, 5.5, 1.0, 7.5, 0.0];
    let groups = (0..CATEGORY_COUNT)
        .map(|cat| {
            MODELS[cat]
                .iter()
                .enumerate()
                .map(|(m, (_, full))| {
                    let fx_id = effect_id_for_model(cat, m);
                    let params: Vec<ParamDef> = effect_param_descs(fx_id, cat)
                        .iter()
                        .filter(|d| d.unit != ParamUnit::ModelIndex)
                        .map(|d| {
                            let labels: Vec<String> = match d.unit {
                                ParamUnit::SlotIndex if cat == 6 => std::iter::once("Built-in".to_string())
                                    .chain((1..=CAB_IR_BANK).map(|i| format!("User IR {i}")))
                                    .collect(),
                                ParamUnit::SlotIndex => (1..=NAM_BANK)
                                    .map(|i| format!("User NAM {i}"))
                                    .collect(),
                                ParamUnit::SyncDiv => ["Off", "1/4", "1/8D", "1/8", "1/4T", "1/16"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::CompMode => ["VCA", "OPTO", "FET"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::PhaserStage => ["4 Stages", "6 Stages", "8 Stages"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::RotarySpeed => ["Slow", "Fast", "Brake"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::AmpCalChan => ["Normal", "Vibrato"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::AmpChimeChan => ["Chime Boost", "Normal"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::AmpChimeRect => ["Tight", "GZ34 Tube"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::AmpHiLo => ["High (V1B+V2)", "Low (Bypass V1B)"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::AmpCitrusFac => [
                                    "1: 470pF (339Hz)",
                                    "2: 1.0nF (159Hz)",
                                    "3: 2.2nF (72Hz)",
                                    "4: 4.7nF (34Hz)",
                                    "5: 10nF (16Hz)",
                                    "6: 47nF (3.4Hz)",
                                ]
                                .into_iter()
                                .map(str::to_string)
                                .collect(),
                                ParamUnit::AmpSoloChan => ["Overdrive", "Crunch", "Clean"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::AmpTreadCh1Mode => ["Clean", "Pushed"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::AmpTreadMode => ["Raw", "Vintage", "Modern"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::AmpTreadRect => ["Silicon Diode", "5U4 Tube Sag"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::AmpPowerTube => ["6L6GC", "EL34"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::AmpPowerVariac => ["Bold", "Spongy"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::NamPowerAmp => ["Off", "6L6", "EL34", "EL84", "KT88"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::CabModel => (0..opengp150_core::WhiteboxCabId::COUNT)
                                    .map(|i| opengp150_core::WhiteboxCabId::from_u8(i as u8).label().to_string())
                                    .collect(),
                                ParamUnit::CabMode => ["Mono", "Stereo"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::CabIrRes => ["512", "1024", "2048"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::CabMic => (0..opengp150_core::CabMicModel::COUNT)
                                    .map(|i| opengp150_core::CabMicModel::from_u8(i as u8).label().to_string())
                                    .collect(),
                                ParamUnit::CabRoomType => (0..opengp150_core::CabRoomType::COUNT)
                                    .map(|i| opengp150_core::CabRoomType::from_u8(i as u8).label().to_string())
                                    .collect(),
                                ParamUnit::AmpMixModel => MODELS[4]
                                    .iter()
                                    .map(|(_, name)| (*name).to_string())
                                    .chain((1..=NAM_BANK).map(|i| format!("User NAM {i}")))
                                    .collect(),
                                ParamUnit::AmpMixRouting => ["Parallel", "Series A->B"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::PhaseInv => ["Normal", "Invert Ø"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::BoostVoice => ["Flat", "Tape Warm", "Mid Push"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::Voltage918 => ["9V", "18V"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::TrebleRange => ["Treble 4.7n", "Mid 10n", "Full 47n"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::TransistorGeSi => ["Ge", "Si"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::OctMode => ["Oct+Fuzz", "Fuzz Only"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::OctVoice => ["Vintage Oct", "Scoop"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::PolyDropInterval => [
                                    "-1 st", "-2 st", "-3 st", "-4 st", "-5 st", "-6 st",
                                    "-7 st", "-8 st", "-9 st", "-10 st", "-11 st", "-12 st",
                                    "Oct + Dry",
                                ]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::PolyDropTrack => ["Fast (Tight)", "Smooth (Chords)"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::WahVoice => ["Red Inductor", "Yellow Inductor", "Wide Sweep"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::AutoWahDir => ["Up", "Down"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::AutoWahMode => ["Bandpass", "Lowpass"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::G9Clip => ["Sym 2x1N914", "Asym 3x1N914"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::AsymOdClip => ["Asym 3x1N914", "Sym 2x1N914"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::RodentMode => ["Vintage Si", "Turbo LED", "Dirty Ge"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::PiFuzzToneMode => ["Scoop", "Flat Mid", "Bypass"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::PiFuzzVoice => ["Big City", "Siberian", "Horned"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::MythosClip => ["1N34A Ge", "Si Mod"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::OrgDstMod => ["Stock", "Bright LED", "Dual LED"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::ObsidianPeak => ["LP (33k)", "HP (13.2k)"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::BlkBoxComp => ["Std", "Open", "Tight"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::DawnGain => ["Blue", "Red"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::GateAttack => ["Fast", "Smooth"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::EqVoice => ["Wide", "Tight"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::ChorusMode => [
                                    "Tri-Chorus",
                                    "Classic Chorus",
                                    "Classic Vibrato",
                                    "Space I",
                                    "Space II",
                                    "Space III",
                                    "Space IV",
                                ]
                                .into_iter()
                                .map(str::to_string)
                                .collect(),
                                ParamUnit::DetuneMode => ["Dual", "Symphonic"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::TremWave => ["Sine", "Triangle", "Square"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::TremMode => ["Opto", "Bias"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::FlangeMode => ["BBD", "Thru-Zero", "Matrix"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::PhaserVoice => ["Script", "Block (R28)"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::BbdModMode => ["Chorus", "Vibrato", "Off"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::DualRatio => ["3:4 Dot", "1:1", "2:3 Trip", "Golden"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::TapeHead => [
                                    "Head 1",
                                    "Head 2",
                                    "Head 3",
                                    "1 + 2",
                                    "2 + 3",
                                    "1 + 2 + 3",
                                ]
                                .into_iter()
                                .map(str::to_string)
                                .collect(),
                                ParamUnit::RvbVoice => ["Vintage", "Modern"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::SpringTank => ["3-Spring", "2-Spring"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::ShimmerInt => ["+12st", "+12/+7", "-12/+12"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::VolTaper => ["Audio Log", "Linear"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::PitchBendMode => [
                                    "+2 Oct (+24st)",
                                    "+1 Oct (+12st)",
                                    "+5th (+7st)",
                                    "+4th (+5st)",
                                    "-2nd (-2st)",
                                    "-4th (-5st)",
                                    "-5th (-7st)",
                                    "-1 Oct (-12st)",
                                    "-2 Oct (-24st)",
                                    "Dive Bomb (-36st)",
                                    "Harm +m3 / +M3",
                                    "Harm +4th / +5th",
                                    "Harm -5th / -4th",
                                    "Harm -Oct / +Oct",
                                    "Detune Shallow",
                                    "Detune Deep",
                                ]
                                .into_iter()
                                .map(str::to_string)
                                .collect(),
                                ParamUnit::PitchBendFeel => ["Classic", "Smooth"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                ParamUnit::PitchBendDir => ["Normal", "Invert"]
                                    .into_iter()
                                    .map(str::to_string)
                                    .collect(),
                                _ => Vec::new(),
                            };
                            ParamDef {
                                name: d.name.to_string(),
                                low: d.min,
                                high: d.max,
                                step: d.step.max(0.05),
                                index: d.param_idx,
                                default: d.default,
                                unit: d.unit,
                                taper: d.taper,
                                labels,
                            }
                        })
                        .collect();
                    EffectDef {
                        index: m as u32,
                        id: fx_id,
                        native: m as u32,
                        name: (*full).to_string(),
                        weight: WEIGHTS[cat],
                        params,
                    }
                })
                .collect()
        })
        .collect();
    EffectsDb { groups }
}

pub fn effects_db() -> &'static EffectsDb {
    EFFECTS_DB.get_or_init(build_effects_db)
}

impl EffectsDb {
    pub fn locate(&self, slot_hint: Option<usize>, effect_id: u32) -> Option<(usize, &EffectDef)> {
        if let Some(g) = slot_hint
            && let Some(group) = self.groups.get(g)
            && let Some(fx) = group.iter().find(|e| e.id == effect_id)
        {
            return Some((g, fx));
        }
        for (g, group) in self.groups.iter().enumerate() {
            if let Some(fx) = group.iter().find(|e| e.id == effect_id) {
                return Some((g, fx));
            }
        }
        None
    }
}

pub fn default_params_for(effect: &EffectDef) -> [f32; opengp150_core::MAX_SLOT_PARAMS] {
    opengp150_core::default_params_for_effect(effect.id, 11)
}

#[derive(Debug, Clone)]
pub struct ModuleState {
    pub enabled: bool,
    pub effect_id: u32,
    pub params: [f32; opengp150_core::MAX_SLOT_PARAMS],
}

#[derive(Debug, Clone)]
pub struct Preset {
    pub slot: u16,
    pub device_id: u16,
    pub device_name: String,
    pub name: String,
    pub routes: [u8; 12],
    pub order: [u8; 12],
    pub modules: [ModuleState; 12],
    pub raw: [u8; PRESET_LEN],
}

impl Preset {
    pub fn parse(body: &[u8]) -> Result<Self, String> {
        if body.len() != PRESET_LEN {
            return Err(format!(
                "invalid preset size {} bytes (expected {PRESET_LEN})",
                body.len()
            ));
        }
        let tag0 = u16::from_le_bytes([body[0], body[1]]);
        if tag0 != 0x3011 {
            return Err(format!("unexpected preset magic 0x{tag0:04x}"));
        }
        let slot = opengp150_core::normalize_preset_slot(u16::from_le_bytes([body[4], body[5]]));
        let tag8 = u16::from_le_bytes([body[8], body[9]]);
        if tag8 != 0x3010 {
            return Err(format!("unexpected preset inner tag 0x{tag8:04x}"));
        }
        let device_id = u16::from_le_bytes([body[12], body[13]]);
        let device_name = match device_id {
            0x1500 => "GP-150".to_string(),
            0x1800 => "GP-180".to_string(),
            other => format!("Device(0x{other:04x})"),
        };

        let name_bytes = &body[0x2c..0x3c];
        let nul = name_bytes.iter().position(|&b| b == 0).unwrap_or(16);
        let name = String::from_utf8_lossy(&name_bytes[..nul]).trim().to_string();

        let mut raw = [0u8; PRESET_LEN];
        raw.copy_from_slice(body);
        let _ = opengp150_core::migrate_legacy_preset_bytes(&mut raw);

        let mut routes = [0u8; 12];
        for (dst, &b) in routes.iter_mut().zip(raw[0x6c..0x78].iter()) {
            *dst = b.min(2);
        }
        let mut order = [0u8; 12];
        order.copy_from_slice(&raw[0x78..0x84]);

        let modules = std::array::from_fn(|i| {
            let base = 0x84 + i * 0x44;
            let enabled = raw[base] != 0 || raw[base + 1] != 0;
            let effect_id = u32::from_le_bytes(raw[base + 4..base + 8].try_into().unwrap());
            let mut params = [0.0f32; opengp150_core::MAX_SLOT_PARAMS];
            for p in 0..opengp150_core::MAX_SLOT_PARAMS {
                let off = opengp150_core::preset_param_offset(i, p);
                params[p] = f32::from_le_bytes(raw[off..off + 4].try_into().unwrap());
            }
            ModuleState {
                enabled,
                effect_id,
                params,
            }
        });

        Ok(Self {
            slot,
            device_id,
            device_name,
            name,
            order,
            routes,
            modules,
            raw,
        })
    }

    pub fn to_bytes(&self) -> [u8; PRESET_LEN] {
        let mut out = self.raw;
        out[0..2].copy_from_slice(&0x3011u16.to_le_bytes());
        out[4..6].copy_from_slice(&self.slot.to_le_bytes());
        out[8..10].copy_from_slice(&0x3010u16.to_le_bytes());
        out[12..14].copy_from_slice(&self.device_id.to_le_bytes());
        out[opengp150_core::PRESET_SCHEMA_OFFSET..opengp150_core::PRESET_SCHEMA_OFFSET + 2]
            .copy_from_slice(&opengp150_core::PRESET_SCHEMA_V8.to_le_bytes());

        let mut name_buf = [0u8; 16];
        let bytes = self.name.as_bytes();
        let copy_len = bytes.len().min(16);
        name_buf[..copy_len].copy_from_slice(&bytes[..copy_len]);
        out[0x2c..0x3c].copy_from_slice(&name_buf);

        for i in 0..12 {
            out[0x6c + i] = self.routes[i].min(2);
        }
        out[0x78..0x84].copy_from_slice(&self.order);
        for (i, m) in self.modules.iter().enumerate() {
            let base = 0x84 + i * 0x44;
            out[base] = u8::from(m.enabled);
            out[base + 1] = 0;
            out[base + 4..base + 8].copy_from_slice(&m.effect_id.to_le_bytes());
            for p in 0..opengp150_core::MAX_SLOT_PARAMS {
                let off = opengp150_core::preset_param_offset(i, p);
                out[off..off + 4].copy_from_slice(&m.params[p].to_le_bytes());
            }
        }
        out
    }

    /// Reads precision/sample-rate switch from CAB slot 6, param 7 (`0..=2` => 48k, `3..=5` => 44.1k).
    pub fn cab_precision_is_44k(&self) -> bool {
        let code = self.modules[6].params[7].round() as i32;
        (3..=5).contains(&code)
    }

    pub fn demo_default(db: &EffectsDb) -> Self {
        // (category, model index, enabled): COMP, Green Skreamer 9, NAM A2 Lite, Gate, Cab IR, Chorus, Digital Delay, Room, Volume
        let pick_idx = [
            (0usize, 0usize, true),
            (1, 0, false),
            (2, 0, true),
            (3, 0, true),
            (4, 0, false),
            (5, 0, true),
            (6, 0, true),
            (7, 0, false),
            (8, 0, false),
            (9, 0, true),
            (10, 0, true),
            (11, 0, true),
        ];
        let modules = std::array::from_fn(|i| {
            let (g, idx, enabled) = pick_idx[i];
            let fx = db
                .groups
                .get(g)
                .and_then(|grp| grp.get(idx).or_else(|| grp.first()))
                .expect("group must contain at least one effect");
            ModuleState {
                enabled,
                effect_id: fx.id,
                params: default_params_for(fx),
            }
        });
        let mut preset = Self {
            slot: opengp150_core::PRESET_SLOT_MIN,
            device_id: 0x1500,
            device_name: "GP-150 (Demo)".to_string(),
            name: "Open Clean".to_string(),
            order: std::array::from_fn(|i| i as u8),
            routes: [0u8; 12],
            modules,
            raw: [0u8; PRESET_LEN],
        };
        preset.raw = preset.to_bytes();
        preset
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotEntry {
    pub index: u16,
    pub occupied: bool,
    pub name: String,
}

pub fn parse_slot_entries(body: &[u8]) -> Result<Vec<SlotEntry>, String> {
    if body.len() < 4 {
        return Err("slot entry response shorter than 4 bytes".to_string());
    }
    let tag = u16::from_le_bytes([body[0], body[1]]);
    if !matches!(tag, 0x1042 | 0x1052 | 0x1092) {
        return Err(format!("unexpected slot reply header 0x{tag:04x}"));
    }
    let rest = &body[4..];
    if rest.len() % 20 != 0 {
        return Err(format!("slot entry table length {} not multiple of 20", rest.len()));
    }
    let mut entries = Vec::with_capacity(rest.len() / 20);
    for chunk in rest.chunks_exact(20) {
        let index = u16::from_le_bytes([chunk[0], chunk[1]]);
        let occupied = u16::from_le_bytes([chunk[2], chunk[3]]) == 1;
        let name_bytes = &chunk[4..20];
        let nul = name_bytes.iter().position(|&b| b == 0).unwrap_or(16);
        let name = String::from_utf8_lossy(&name_bytes[..nul]).trim().to_string();
        entries.push(SlotEntry {
            index,
            occupied,
            name,
        });
    }
    Ok(entries)
}

pub fn create_import_record(
    kind: LibraryKind,
    slot: u16,
    name: &str,
    payload: &[u8],
) -> Result<Vec<u8>, String> {
    if payload.is_empty() || payload.len() > IMPORT_PAYLOAD_MAX {
        return Err(format!(
            "import payload must be 1..={IMPORT_PAYLOAD_MAX} bytes, got {}",
            payload.len()
        ));
    }
    let mut long_buf = [0u8; opengp150_core::SLOT_LONG_NAME_LEN];
    opengp150_core::sanitize_model_display_name(name.as_bytes(), &mut long_buf);
    let clean_full = opengp150_core::decode_cstr(&long_buf).trim();
    let safe_name: String = clean_full
        .chars()
        .filter(|c| !c.is_control())
        .take(15)
        .collect();
    if safe_name.is_empty() {
        return Err("import slot name cannot be empty".to_string());
    }

    let upload_cmd = kind.upload_cmd();
    let tag = match kind {
        LibraryKind::CabIr => 0x1040u16,
        LibraryKind::Nam => 0x1050u16,
        LibraryKind::Alt => 0x1090u16,
    };

    let mut out = vec![0u8; IMPORT_RECORD_LEN];
    out[0..2].copy_from_slice(&tag.to_le_bytes());
    out[2..4].copy_from_slice(&(IMPORT_RECORD_LEN as u16).to_le_bytes());
    out[4..6].copy_from_slice(&slot.to_le_bytes());
    out[8] = (upload_cmd & 0xFF) as u8;
    out[9] = 0x10;
    out[10] = 0x1c;
    out[11] = 0x20;
    let nb = safe_name.as_bytes();
    let nlen = nb.len().min(15);
    out[12..12 + nlen].copy_from_slice(&nb[..nlen]);
    out[28..28 + payload.len()].copy_from_slice(payload);
    if 28 + payload.len() <= 8168 {
        out[8168..8172].copy_from_slice(b"NM48");
        out[8172..8220].copy_from_slice(&long_buf);
    }
    Ok(out)
}

/// Converts a WAV impulse response (PCM 16/24/32 or IEEE float32) into a 2048-sample 24-bit `[i32; 2048]` buffer (`8192` bytes).
pub fn prepare_ir_wav(wav_bytes: &[u8], target_rate: u32) -> Result<Vec<u8>, String> {
    if wav_bytes.len() < 44 || &wav_bytes[0..4] != b"RIFF" || &wav_bytes[8..12] != b"WAVE" {
        return Err("not a valid RIFF/WAVE file".to_string());
    }
    if target_rate != 44_100 && target_rate != 48_000 {
        return Err(format!("target_rate must be 44100 or 48000, got {target_rate}"));
    }

    let mut pos = 12usize;
    let mut audio_fmt = 0u16;
    let mut channels = 0u16;
    let mut sample_rate = 0u32;
    let mut bits_per_sample = 0u16;
    let mut data_slice: Option<&[u8]> = None;

    while pos + 8 <= wav_bytes.len() {
        let id = &wav_bytes[pos..pos + 4];
        let size = u32::from_le_bytes(wav_bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let body_start = pos + 8;
        let body_end = body_start.saturating_add(size).min(wav_bytes.len());
        if id == b"fmt " && body_end - body_start >= 16 {
            let fmt = &wav_bytes[body_start..body_end];
            audio_fmt = u16::from_le_bytes([fmt[0], fmt[1]]);
            channels = u16::from_le_bytes([fmt[2], fmt[3]]);
            sample_rate = u32::from_le_bytes(fmt[4..8].try_into().unwrap());
            bits_per_sample = u16::from_le_bytes([fmt[14], fmt[15]]);
        } else if id == b"data" {
            data_slice = Some(&wav_bytes[body_start..body_end]);
        }
        pos = body_end + (size & 1);
    }

    let data = data_slice.ok_or_else(|| "WAV missing data chunk".to_string())?;
    if channels == 0 || sample_rate == 0 {
        return Err("WAV missing valid fmt chunk".to_string());
    }

    let bytes_per_sample = (bits_per_sample / 8) as usize;
    let frame_stride = bytes_per_sample * channels as usize;
    if frame_stride == 0 {
        return Err("invalid WAV bit depth".to_string());
    }

    let frame_count = data.len() / frame_stride;
    let mut mono = Vec::with_capacity(frame_count);
    for f in 0..frame_count {
        let base = f * frame_stride;
        let sample = match (audio_fmt, bits_per_sample) {
            (1, 16) => {
                let v = i16::from_le_bytes([data[base], data[base + 1]]);
                (v as f64) / 32_768.0
            }
            (1, 24) => {
                let raw = ((data[base + 2] as i8 as i32) << 16)
                    | ((data[base + 1] as i32) << 8)
                    | (data[base] as i32);
                (raw as f64) / 8_388_608.0
            }
            (1, 32) => {
                let v = i32::from_le_bytes(data[base..base + 4].try_into().unwrap());
                (v as f64) / 2_147_483_648.0
            }
            (3, 32) => f32::from_le_bytes(data[base..base + 4].try_into().unwrap()) as f64,
            _ => {
                return Err(format!(
                    "unsupported WAV format={audio_fmt} bits={bits_per_sample}"
                ));
            }
        };
        mono.push(sample);
    }

    let resampled = resample_sinc(&mono, sample_rate, target_rate);

    let mut samples = [0.0f64; 2048];
    let copy_n = resampled.len().min(2048);
    samples[..copy_n].copy_from_slice(&resampled[..copy_n]);
    // Convert arbitrary/delayed speaker mic captures into causal minimum-phase alignment
    // so cabinet switching and parallel routing exhibit zero comb-filter phase cancellation.
    minimum_phase_ir_2048(&mut samples);
    for i in 0..64 {
        let w = 0.5 * (1.0 + (std::f64::consts::PI * (i as f64) / 64.0).cos());
        samples[2048 - 64 + i] *= w;
    }

    let mut out = Vec::with_capacity(IMPORT_PAYLOAD_MAX);
    for s in samples {
        let scaled = (s * 8_388_608.0).round().clamp(-8_388_608.0, 8_388_607.0) as i32;
        out.extend_from_slice(&scaled.to_le_bytes());
    }
    Ok(out)
}

/// Band-limited windowed-sinc resampler for 44.1 / 48 / 96 kHz `.nam` & `.wav` IR conversion.
fn resample_sinc(samples: &[f64], src_rate: u32, dst_rate: u32) -> Vec<f64> {
    if samples.is_empty() || src_rate == 0 || dst_rate == 0 || src_rate == dst_rate {
        return samples.to_vec();
    }
    let ratio = (src_rate as f64) / (dst_rate as f64);
    let out_len = ((samples.len() as f64) / ratio).round().max(1.0) as usize;
    let cutoff = ((dst_rate as f64) / (src_rate as f64)).min(1.0);
    const HALF: isize = 24;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let src_pos = (i as f64) * ratio;
        let center = src_pos.floor() as isize;
        let mut acc = 0.0f64;
        let mut w_sum = 0.0f64;
        for m in (center - HALF)..=(center + HALF) {
            let d = (m as f64) - src_pos;
            if d.abs() > HALF as f64 {
                continue;
            }
            let x = std::f64::consts::PI * d * cutoff;
            let sinc = if x.abs() < 1e-9 {
                cutoff
            } else {
                x.sin() / (std::f64::consts::PI * d)
            };
            let win = 0.5 * (1.0 + (std::f64::consts::PI * d / (HALF as f64)).cos());
            let k = sinc * win;
            w_sum += k;
            if m >= 0 && (m as usize) < samples.len() {
                acc += samples[m as usize] * k;
            }
        }
        out.push(if w_sum.abs() > 1e-12 { acc / w_sum } else { 0.0 });
    }
    out
}

fn parse_strict_weights(root: &serde_json::Value) -> Result<Vec<f32>, String> {
    let arr = root
        .get("weights")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "missing weights array in .nam model".to_string())?;
    let mut weights = Vec::with_capacity(arr.len());
    for (idx, v) in arr.iter().enumerate() {
        let Some(x) = v.as_f64() else {
            return Err(format!("non-numeric weight at index {idx} in .nam model"));
        };
        let f = x as f32;
        if !f.is_finite() {
            return Err(format!("non-finite weight at index {idx} in .nam model"));
        }
        weights.push(f);
    }
    if weights.is_empty() {
        return Err("empty weights array in .nam model".to_string());
    }
    Ok(weights)
}

#[derive(Debug, Clone)]
pub struct NamA2Summary {
    pub architecture: String,
    pub sample_rate: u32,
    pub channels: u8,
    pub layers: u8,
    pub source_weights: usize,
    pub estimated_cpu_pct: f32,
    pub payload_bytes: usize,
    pub mode: String,
    pub esr: f32,
}

fn is_a2_lite_submodel(s: &serde_json::Value, model: &serde_json::Value) -> bool {
    let min_size_lite = s
        .get("max_value")
        .and_then(|v| v.as_f64())
        .is_some_and(|sz| sz <= 0.5)
        || s.get("min_size")
            .or_else(|| s.get("size"))
            .and_then(|v| v.as_f64())
            .is_some_and(|sz| sz < 0.5);
    let wlen = model.get("weights").and_then(|w| w.as_array()).map(|a| a.len()).unwrap_or(0);
    let arr0 = model.get("config").and_then(|c| c.get("layers")).and_then(|l| l.as_array()).and_then(|a| a.first());
    let ch3_23l = arr0
        .and_then(|a| a.get("channels"))
        .and_then(|v| v.as_u64())
        == Some(A2_LITE_CHANNELS as u64)
        && arr0
            .and_then(|a| a.get("dilations"))
            .and_then(|v| v.as_array())
            .is_some_and(|d| d.len() == A2_LITE_LAYERS);
    (wlen == A2_LITE_WEIGHT_COUNT && ch3_23l) || (min_size_lite && wlen > 0)
}

/// Returns the model object carrying weights: `v` itself, or for `SlimmableContainer` /
/// `SlimmableWaveNet` prefers the exact A2-Lite (`max_value <= 0.5` / `size < 0.5`, 3ch x 23L = 1871 weights) submodel.
fn resolve_nam_model(v: &serde_json::Value) -> Option<serde_json::Value> {
    let own = v.get("weights").and_then(|w| w.as_array()).map(|a| a.len()).unwrap_or(0);
    if own > 0 {
        let mut m = v.clone();
        if m.get("metadata").is_none() {
            m["metadata"] = serde_json::Value::Null;
        }
        return Some(m);
    }
    let arch = v.get("architecture").and_then(|a| a.as_str()).unwrap_or("");
    let is_slimmable = matches!(arch, "SlimmableContainer" | "SlimmableWaveNet" | "");
    if !is_slimmable {
        return None;
    }
    let subs = v.get("config")?.get("submodels")?.as_array()?;
    let mut best = subs
        .iter()
        .filter_map(|s| {
            let m = resolve_nam_model(s.get("model").unwrap_or(s))?;
            let wlen = m.get("weights").and_then(|w| w.as_array()).map(|a| a.len()).unwrap_or(0);
            let is_lite = is_a2_lite_submodel(s, &m);
            Some((is_lite, wlen, m))
        })
        .max_by(|(a_lite, a_w, _), (b_lite, b_w, _)| {
            a_lite.cmp(b_lite).then_with(|| b_w.cmp(a_w))
        })
        .map(|(_, _, m)| m)?;
    if best.get("sample_rate").is_none()
        && let Some(sr) = v.get("sample_rate")
    {
        best["sample_rate"] = sr.clone();
    }
    if let Some(parent_meta) = v.get("metadata").and_then(|m| m.as_object()) {
        if best.get("metadata").and_then(|m| m.as_object()).is_none() {
            best["metadata"] = serde_json::Value::Object(serde_json::Map::new());
        }
        if let Some(child_meta) = best.get_mut("metadata").and_then(|m| m.as_object_mut()) {
            for (k, val) in parent_meta {
                if child_meta.get(k).is_none_or(|c| c.is_null()) {
                    child_meta.insert(k.clone(), val.clone());
                }
            }
        }
    }
    Some(best)
}

#[derive(Clone, Copy)]
enum RefActivationKind {
    Identity,
    Tanh,
    FastTanh,
    HardTanh,
    LeakyHardTanh {
        min_val: f32,
        max_val: f32,
        min_slope: f32,
        max_slope: f32,
    },
    Relu,
    LeakyRelu(f32),
    Sigmoid,
    Silu,
    HardSwish,
    Softsign,
}

#[derive(Clone)]
struct RefActivation {
    kind: RefActivationKind,
    prelu_slopes: Vec<f32>, // used only when non-empty (PReLU)
}

impl RefActivation {
    fn simple(kind: RefActivationKind) -> Self {
        Self {
            kind,
            prelu_slopes: Vec::new(),
        }
    }

    fn from_json(v: Option<&serde_json::Value>) -> Result<Self, String> {
        let Some(val) = v else {
            return Ok(Self::simple(RefActivationKind::Tanh));
        };
        if val.is_null() {
            return Ok(Self::simple(RefActivationKind::Tanh));
        }
        let type_str = if let Some(s) = val.as_str() {
            s
        } else if let Some(obj) = val.as_object() {
            obj.get("type")
                .and_then(|t| t.as_str())
                .ok_or_else(|| "activation object missing 'type'".to_string())?
        } else {
            return Err("activation must be string or object".to_string());
        };

        let low = type_str.to_ascii_lowercase().replace('_', "");
        let kind = match low.as_str() {
            "identity" | "none" => RefActivationKind::Identity,
            "tanh" => RefActivationKind::Tanh,
            "fasttanh" => RefActivationKind::FastTanh,
            "hardtanh" => RefActivationKind::HardTanh,
            "leakyhardtanh" => {
                let min_val = val.get("min_val").and_then(|x| x.as_f64()).unwrap_or(-1.0) as f32;
                let max_val = val.get("max_val").and_then(|x| x.as_f64()).unwrap_or(1.0) as f32;
                let min_slope = val.get("min_slope").and_then(|x| x.as_f64()).unwrap_or(0.01) as f32;
                let max_slope = val.get("max_slope").and_then(|x| x.as_f64()).unwrap_or(0.01) as f32;
                RefActivationKind::LeakyHardTanh {
                    min_val,
                    max_val,
                    min_slope,
                    max_slope,
                }
            }
            "relu" => RefActivationKind::Relu,
            "leakyrelu" | "prelu" => {
                let slope = val.get("negative_slope").and_then(|x| x.as_f64()).unwrap_or(0.01) as f32;
                if low == "prelu"
                    && let Some(arr) = val.get("negative_slopes").and_then(|x| x.as_array())
                {
                    let slopes: Vec<f32> = arr
                        .iter()
                        .filter_map(|x| x.as_f64().map(|n| n as f32))
                        .collect();
                    if !slopes.is_empty() {
                        return Ok(Self {
                            kind: RefActivationKind::LeakyRelu(slope),
                            prelu_slopes: slopes,
                        });
                    }
                }
                RefActivationKind::LeakyRelu(slope)
            }
            "sigmoid" => RefActivationKind::Sigmoid,
            "silu" | "swish" => RefActivationKind::Silu,
            "hardswish" => RefActivationKind::HardSwish,
            "softsign" => RefActivationKind::Softsign,
            _ => return Err(format!("unsupported NAM activation '{type_str}'")),
        };
        Ok(Self::simple(kind))
    }

    fn to_opnm(&self) -> Option<NamActivation> {
        if !self.prelu_slopes.is_empty() {
            return None;
        }
        match self.kind {
            RefActivationKind::Tanh => Some(NamActivation::Tanh),
            RefActivationKind::FastTanh => Some(NamActivation::FastTanh),
            RefActivationKind::LeakyRelu(s) if (s - 0.01).abs() < 1e-6 => Some(NamActivation::LeakyRelu),
            RefActivationKind::Silu => Some(NamActivation::Silu),
            _ => None,
        }
    }

    #[inline]
    fn eval_ch(&self, ch: usize, x: f32) -> f32 {
        if !self.prelu_slopes.is_empty() {
            let s = self.prelu_slopes[ch % self.prelu_slopes.len()];
            return if x > 0.0 { x } else { s * x };
        }
        match self.kind {
            RefActivationKind::Identity => x,
            RefActivationKind::Tanh => x.tanh(),
            RefActivationKind::FastTanh => {
                let ax = x.abs();
                let x2 = x * x;
                x * (2.455_507_5 + 2.455_507_5 * ax + (0.893_229_85 + 0.821_226_66 * ax) * x2)
                    / (2.445_066_3 + (2.445_066_3 + x2) * (x + 0.814_642_74 * x * ax).abs())
            }
            RefActivationKind::HardTanh => x.clamp(-1.0, 1.0),
            RefActivationKind::LeakyHardTanh {
                min_val,
                max_val,
                min_slope,
                max_slope,
            } => {
                if x < min_val {
                    (x - min_val) * min_slope + min_val
                } else if x > max_val {
                    (x - max_val) * max_slope + max_val
                } else {
                    x
                }
            }
            RefActivationKind::Relu => x.max(0.0),
            RefActivationKind::LeakyRelu(s) => {
                if x > 0.0 {
                    x
                } else {
                    s * x
                }
            }
            RefActivationKind::Sigmoid => 1.0 / (1.0 + (-x).exp()),
            RefActivationKind::Silu => x / (1.0 + (-x).exp()),
            RefActivationKind::HardSwish => x * (x + 3.0).clamp(0.0, 6.0) * (1.0 / 6.0),
            RefActivationKind::Softsign => x / (1.0 + x.abs()),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RefGatingMode {
    None,
    Gated,
    Blended,
}

#[derive(Clone)]
struct RefConv1d {
    in_ch: usize,
    out_ch: usize,
    kernel_size: usize,
    dilation: usize,
    groups: usize,
    do_bias: bool,
    /// Dense layout `[oc][ic][tap]`, index `(oc * in_ch + ic) * kernel_size + tap`.
    w: Vec<f32>,
    b: Vec<f32>,
}

impl RefConv1d {
    fn from_weights(
        in_ch: usize,
        out_ch: usize,
        kernel_size: usize,
        dilation: usize,
        groups: usize,
        do_bias: bool,
        weights: &[f32],
        pos: &mut usize,
        ctx: &str,
    ) -> Result<Self, String> {
        if in_ch == 0 || out_ch == 0 || kernel_size == 0 || dilation == 0 || groups == 0 {
            return Err(format!("{ctx}: zero dimension"));
        }
        if !in_ch.is_multiple_of(groups) || !out_ch.is_multiple_of(groups) {
            return Err(format!("{ctx}: channels ({in_ch},{out_ch}) not divisible by groups ({groups})"));
        }
        let in_per_g = in_ch / groups;
        let out_per_g = out_ch / groups;
        let need_w = groups * out_per_g * in_per_g * kernel_size;
        let need_b = if do_bias { out_ch } else { 0 };
        if *pos + need_w + need_b > weights.len() {
            return Err(format!(
                "{ctx}: insufficient weights at offset {} (need {}, total {})",
                *pos,
                need_w + need_b,
                weights.len()
            ));
        }

        let mut w = vec![0.0f32; out_ch * in_ch * kernel_size];
        for g in 0..groups {
            for i in 0..out_per_g {
                let oc = g * out_per_g + i;
                for j in 0..in_per_g {
                    let ic = g * in_per_g + j;
                    for k in 0..kernel_size {
                        w[(oc * in_ch + ic) * kernel_size + k] = weights[*pos];
                        *pos += 1;
                    }
                }
            }
        }
        let b = if do_bias {
            let s = weights[*pos..*pos + out_ch].to_vec();
            *pos += out_ch;
            s
        } else {
            Vec::new()
        };

        Ok(Self {
            in_ch,
            out_ch,
            kernel_size,
            dilation,
            groups,
            do_bias,
            w,
            b,
        })
    }

    fn eval_sample(&self, ring: &mut [f32], wr: usize, mask: usize, input: &[f32], out: &mut [f32]) {
        ring[wr * self.in_ch..(wr + 1) * self.in_ch].copy_from_slice(&input[..self.in_ch]);
        for oc in 0..self.out_ch {
            let mut sum = if self.do_bias { self.b[oc] } else { 0.0 };
            let oc_base = oc * self.in_ch * self.kernel_size;
            for k in 0..self.kernel_size {
                let lag = (self.kernel_size - 1 - k) * self.dilation;
                let slot = (wr + mask + 1 - (lag & mask)) & mask;
                let in_slice = &ring[slot * self.in_ch..(slot + 1) * self.in_ch];
                for ic in 0..self.in_ch {
                    sum += in_slice[ic] * self.w[oc_base + ic * self.kernel_size + k];
                }
            }
            out[oc] = sum;
        }
    }

    fn eval_1x1(&self, input: &[f32], out: &mut [f32]) {
        for oc in 0..self.out_ch {
            let mut sum = if self.do_bias { self.b[oc] } else { 0.0 };
            let oc_base = oc * self.in_ch;
            for ic in 0..self.in_ch {
                sum += input[ic] * self.w[oc_base + ic];
            }
            out[oc] = sum;
        }
    }
}

#[derive(Clone)]
struct RefFiLM {
    cond_to_ss: RefConv1d,
    do_shift: bool,
    dim: usize,
}

impl RefFiLM {
    fn apply(&self, cond: &[f32], data: &mut [f32]) {
        let mut ss = vec![0.0f32; self.cond_to_ss.out_ch];
        self.cond_to_ss.eval_1x1(cond, &mut ss);
        if self.do_shift {
            for c in 0..self.dim {
                data[c] = data[c] * ss[c] + ss[c + self.dim];
            }
        } else {
            for c in 0..self.dim {
                data[c] *= ss[c];
            }
        }
    }
}

#[derive(Clone)]
struct RefWaveNetLayer {
    conv: RefConv1d,
    input_mixin: RefConv1d,
    layer1x1: Option<RefConv1d>,
    head1x1: Option<RefConv1d>,
    conv_pre_film: Option<RefFiLM>,
    conv_post_film: Option<RefFiLM>,
    input_mixin_pre_film: Option<RefFiLM>,
    input_mixin_post_film: Option<RefFiLM>,
    activation_pre_film: Option<RefFiLM>,
    activation_post_film: Option<RefFiLM>,
    layer1x1_post_film: Option<RefFiLM>,
    head1x1_post_film: Option<RefFiLM>,
    activation: RefActivation,
    gating_mode: RefGatingMode,
    secondary_activation: RefActivation,
    channels: usize,
    bottleneck: usize,
}

#[derive(Clone)]
struct RefWaveNetArray {
    rechannel: RefConv1d,
    layers: Vec<RefWaveNetLayer>,
    head_rechannel: RefConv1d,
    input_size: usize,
    condition_size: usize,
    head_size: usize,
    channels: usize,
    bottleneck: usize,
    head_output_size: usize,
}

#[derive(Clone)]
struct RefPostHead {
    in_channels: usize,
    convs: Vec<RefConv1d>,
    activations: Vec<RefActivation>,
}

#[derive(Clone)]
enum RefConditionDsp {
    WaveNet(Box<RefWaveNet>),
    Lstm {
        num_layers: usize,
        input_size: usize,
        hidden_size: usize,
        out_channels: usize,
        cells_w: Vec<Vec<f32>>,
        cells_b: Vec<Vec<f32>>,
        head_w: Vec<f32>,
        head_b: Vec<f32>,
    },
}

#[derive(Clone)]
struct RefWaveNet {
    arrays: Vec<RefWaveNetArray>,
    post_head: Option<RefPostHead>,
    condition_dsp: Option<RefConditionDsp>,
    head_scale: f32,
}

impl RefWaveNet {
    fn receptive_field(&self) -> usize {
        let mut rf = 1usize;
        for a in &self.arrays {
            for l in &a.layers {
                rf += (l.conv.kernel_size - 1) * l.conv.dilation;
            }
            rf += (a.head_rechannel.kernel_size - 1) * a.head_rechannel.dilation;
        }
        if let Some(h) = &self.post_head {
            for c in &h.convs {
                rf += c.kernel_size - 1;
            }
        }
        rf
    }
}

fn parse_ref_lstm_weights(root: &serde_json::Value) -> Option<(usize, usize, usize, Vec<f32>)> {
    let cfg = root.get("config")?;
    let num_layers = cfg.get("num_layers").and_then(|v| v.as_u64())? as usize;
    let input_size = cfg.get("input_size").and_then(|v| v.as_u64()).unwrap_or(1) as usize;
    let hidden_size = cfg.get("hidden_size").and_then(|v| v.as_u64())? as usize;
    let weights: Vec<f32> = root
        .get("weights")?
        .as_array()?
        .iter()
        .filter_map(|v| v.as_f64().map(|x| x as f32))
        .collect();
    if num_layers == 0 || hidden_size == 0 || input_size == 0 || weights.is_empty() {
        return None;
    }
    Some((num_layers, input_size, hidden_size, weights))
}

fn parse_condition_dsp(val: &serde_json::Value) -> Result<RefConditionDsp, String> {
    let arch = val.get("architecture").and_then(|v| v.as_str()).unwrap_or("");
    if arch.eq_ignore_ascii_case("WaveNet") {
        let weights: Vec<f32> = val
            .get("weights")
            .and_then(|v| v.as_array())
            .ok_or("condition_dsp WaveNet missing weights")?
            .iter()
            .filter_map(|v| v.as_f64().map(|x| x as f32))
            .collect();
        let net = parse_ref_wavenet(val, &weights)?;
        return Ok(RefConditionDsp::WaveNet(Box::new(net)));
    }
    if arch.eq_ignore_ascii_case("LSTM")
        && let Some((num_layers, input_size, hidden_size, weights)) = parse_ref_lstm_weights(val)
    {
        let out_channels = val
            .get("config")
            .and_then(|c| c.get("out_channels"))
            .and_then(|v| v.as_u64())
            .unwrap_or(1) as usize;
        let mut cell_base = 0usize;
        for l in 0..num_layers {
            let in_d = if l == 0 { input_size } else { hidden_size };
            cell_base += 4 * hidden_size * (in_d + hidden_size) + 4 * hidden_size;
        }
        let core = cell_base + out_channels * hidden_size + out_channels;
        let with_states = core + num_layers * 2 * hidden_size;
        if weights.len() != core && weights.len() != with_states {
            return Err("condition_dsp LSTM weights count mismatch".to_string());
        }
        let mut pos = 0usize;
        let mut cells_w = Vec::with_capacity(num_layers);
        let mut cells_b = Vec::with_capacity(num_layers);
        for l in 0..num_layers {
            let in_d = if l == 0 { input_size } else { hidden_size };
            let wl = 4 * hidden_size * (in_d + hidden_size);
            let bl = 4 * hidden_size;
            cells_w.push(weights[pos..pos + wl].to_vec());
            pos += wl;
            cells_b.push(weights[pos..pos + bl].to_vec());
            pos += bl;
        }
        let head_w = weights[pos..pos + out_channels * hidden_size].to_vec();
        pos += out_channels * hidden_size;
        let head_b = weights[pos..pos + out_channels].to_vec();
        return Ok(RefConditionDsp::Lstm {
            num_layers,
            input_size,
            hidden_size,
            out_channels,
            cells_w,
            cells_b,
            head_w,
            head_b,
        });
    }
    Err(format!("unsupported condition_dsp architecture '{arch}'"))
}

fn parse_film_spec(
    layer_cfg: &serde_json::Value,
    key: &str,
    cond_dim: usize,
    in_dim: usize,
    weights: &[f32],
    pos: &mut usize,
) -> Result<Option<RefFiLM>, String> {
    let Some(fc) = layer_cfg.get(key) else {
        return Ok(None);
    };
    if fc.is_null() || fc.as_bool() == Some(false) {
        return Ok(None);
    }
    let active = fc.get("active").and_then(|v| v.as_bool()).unwrap_or(true);
    if !active {
        return Ok(None);
    }
    let do_shift = fc.get("shift").and_then(|v| v.as_bool()).unwrap_or(true);
    let groups = fc.get("groups").and_then(|v| v.as_u64()).unwrap_or(1).max(1) as usize;
    let out_dim = (if do_shift { 2 } else { 1 }) * in_dim;
    let conv = RefConv1d::from_weights(cond_dim, out_dim, 1, 1, groups, true, weights, pos, key)?;
    Ok(Some(RefFiLM {
        cond_to_ss: conv,
        do_shift,
        dim: in_dim,
    }))
}

fn parse_gating_mode_str(s: &str) -> Result<RefGatingMode, String> {
    match s.to_ascii_lowercase().as_str() {
        "gated" => Ok(RefGatingMode::Gated),
        "blended" => Ok(RefGatingMode::Blended),
        "none" => Ok(RefGatingMode::None),
        _ => Err(format!("invalid gating_mode '{s}'")),
    }
}

fn parse_ref_wavenet(root: &serde_json::Value, weights: &[f32]) -> Result<RefWaveNet, String> {
    let cfg = root.get("config").ok_or("missing WaveNet config")?;
    let arr_specs = cfg
        .get("layers")
        .or_else(|| cfg.get("layers_configs"))
        .and_then(|v| v.as_array())
        .ok_or("missing config.layers array")?;
    if arr_specs.is_empty() {
        return Err("empty config.layers array".to_string());
    }

    let condition_dsp = match cfg.get("condition_dsp") {
        Some(v) if !v.is_null() => Some(parse_condition_dsp(v)?),
        _ => None,
    };

    let mut pos = 0usize;
    let mut arrays = Vec::with_capacity(arr_specs.len());

    for (ai, a) in arr_specs.iter().enumerate() {
        let input_size = a.get("input_size").and_then(|v| v.as_u64()).unwrap_or(1) as usize;
        let condition_size = a.get("condition_size").and_then(|v| v.as_u64()).unwrap_or(1) as usize;
        let channels = a
            .get("channels")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| format!("layer array {ai}: missing channels"))? as usize;
        let bottleneck = a.get("bottleneck").and_then(|v| v.as_u64()).unwrap_or(channels as u64) as usize;
        let groups_input = a
            .get("groups_input")
            .or_else(|| a.get("groups"))
            .and_then(|v| v.as_u64())
            .unwrap_or(1)
            .max(1) as usize;
        let groups_input_mixin = a
            .get("groups_input_mixin")
            .and_then(|v| v.as_u64())
            .unwrap_or(1)
            .max(1) as usize;

        let dils: Vec<usize> = a
            .get("dilations")
            .and_then(|v| v.as_array())
            .ok_or_else(|| format!("layer array {ai}: missing dilations"))?
            .iter()
            .filter_map(|d| d.as_u64().map(|x| x.max(1) as usize))
            .collect();
        let num_layers = dils.len();
        if num_layers == 0 || channels == 0 || bottleneck == 0 {
            return Err(format!("layer array {ai}: invalid zero dimension"));
        }

        let kernel_sizes: Vec<usize> = if let Some(ks_arr) = a.get("kernel_sizes").and_then(|v| v.as_array()) {
            let ks: Vec<usize> = ks_arr.iter().filter_map(|v| v.as_u64().map(|x| x as usize)).collect();
            if ks.len() != num_layers {
                return Err(format!("layer array {ai}: kernel_sizes len != dilations len"));
            }
            ks
        } else {
            let k = a.get("kernel_size").and_then(|v| v.as_u64()).unwrap_or(3) as usize;
            vec![k; num_layers]
        };

        let layer1x1_active = a
            .get("layer1x1")
            .and_then(|l| l.get("active"))
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let layer1x1_groups = a
            .get("layer1x1")
            .and_then(|l| l.get("groups"))
            .and_then(|v| v.as_u64())
            .unwrap_or(1)
            .max(1) as usize;

        let head1x1_active = a
            .get("head1x1")
            .and_then(|h| h.get("active"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let head1x1_out_channels = a
            .get("head1x1")
            .and_then(|h| h.get("out_channels"))
            .and_then(|v| v.as_u64())
            .unwrap_or(channels as u64) as usize;
        let head1x1_groups = a
            .get("head1x1")
            .and_then(|h| h.get("groups"))
            .and_then(|v| v.as_u64())
            .unwrap_or(1)
            .max(1) as usize;

        let (head_size, head_kernel_size, head_dilation, head_bias) =
            if let Some(hj) = a.get("head").filter(|h| !h.is_null()) {
                let hs = hj
                    .get("out_channels")
                    .and_then(|v| v.as_u64())
                    .ok_or_else(|| format!("layer array {ai}: head.out_channels missing"))?
                    as usize;
                let hks = hj.get("kernel_size").and_then(|v| v.as_u64()).unwrap_or(1) as usize;
                let hdil = hj
                    .get("dilation")
                    .or_else(|| hj.get("head_dilation"))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(1) as usize;
                let hb = hj.get("bias").and_then(|v| v.as_bool()).unwrap_or(false);
                (hs, hks, hdil, hb)
            } else {
                let hs = a.get("head_size").and_then(|v| v.as_u64()).unwrap_or(1) as usize;
                let hb = a.get("head_bias").and_then(|v| v.as_bool()).unwrap_or(false);
                (hs, 1, 1, hb)
            };

        let activations: Vec<RefActivation> = if let Some(act_arr) = a.get("activation").and_then(|v| v.as_array()) {
            if act_arr.len() != num_layers {
                return Err(format!("layer array {ai}: activation array len mismatch"));
            }
            act_arr
                .iter()
                .map(|x| RefActivation::from_json(Some(x)))
                .collect::<Result<Vec<_>, _>>()?
        } else {
            let single = RefActivation::from_json(a.get("activation"))?;
            vec![single; num_layers]
        };

        let mut gating_modes = Vec::with_capacity(num_layers);
        let mut secondary_acts = Vec::with_capacity(num_layers);
        if let Some(gm_val) = a.get("gating_mode") {
            let sec_val = a.get("secondary_activation");
            let sec_arr = sec_val.and_then(|v| v.as_array());
            if let Some(gm_arr) = gm_val.as_array() {
                if gm_arr.len() != num_layers {
                    return Err(format!("layer array {ai}: gating_mode array len mismatch"));
                }
                for (li, gmv) in gm_arr.iter().enumerate() {
                    let s = gmv.as_str().ok_or("gating_mode entry must be string")?;
                    let mode = parse_gating_mode_str(s)?;
                    gating_modes.push(mode);
                    let sa = if mode == RefGatingMode::None {
                        RefActivation::simple(RefActivationKind::Identity)
                    } else if let Some(arr) = sec_arr {
                        RefActivation::from_json(arr.get(li))?
                    } else if let Some(sv) = sec_val {
                        RefActivation::from_json(Some(sv))?
                    } else {
                        RefActivation::simple(RefActivationKind::Sigmoid)
                    };
                    secondary_acts.push(sa);
                }
            } else {
                let s = gm_val.as_str().ok_or("gating_mode must be string or array")?;
                let mode = parse_gating_mode_str(s)?;
                gating_modes.resize(num_layers, mode);
                let sa = if mode == RefGatingMode::None {
                    RefActivation::simple(RefActivationKind::Identity)
                } else if let Some(sv) = sec_val {
                    RefActivation::from_json(Some(sv))?
                } else {
                    RefActivation::simple(RefActivationKind::Sigmoid)
                };
                secondary_acts.resize(num_layers, sa);
            }
        } else {
            let gated = a.get("gated").and_then(|v| v.as_bool()).unwrap_or(false);
            gating_modes.resize(
                num_layers,
                if gated {
                    RefGatingMode::Gated
                } else {
                    RefGatingMode::None
                },
            );
            secondary_acts.resize(
                num_layers,
                RefActivation::simple(if gated {
                    RefActivationKind::Sigmoid
                } else {
                    RefActivationKind::Identity
                }),
            );
        }

        let rechannel = RefConv1d::from_weights(
            input_size,
            channels,
            1,
            1,
            1,
            false,
            weights,
            &mut pos,
            &format!("arr{ai}.rechannel"),
        )?;

        let mut layers = Vec::with_capacity(num_layers);
        for li in 0..num_layers {
            let gm = gating_modes[li];
            let z_ch = bottleneck * if gm != RefGatingMode::None { 2 } else { 1 };
            let conv = RefConv1d::from_weights(
                channels,
                z_ch,
                kernel_sizes[li],
                dils[li],
                groups_input,
                true,
                weights,
                &mut pos,
                &format!("arr{ai}.l{li}.conv"),
            )?;
            let input_mixin = RefConv1d::from_weights(
                condition_size,
                z_ch,
                1,
                1,
                groups_input_mixin,
                false,
                weights,
                &mut pos,
                &format!("arr{ai}.l{li}.mixin"),
            )?;
            let layer1x1 = if layer1x1_active {
                Some(RefConv1d::from_weights(
                    bottleneck,
                    channels,
                    1,
                    1,
                    layer1x1_groups,
                    true,
                    weights,
                    &mut pos,
                    &format!("arr{ai}.l{li}.layer1x1"),
                )?)
            } else {
                None
            };
            let head1x1 = if head1x1_active {
                Some(RefConv1d::from_weights(
                    bottleneck,
                    head1x1_out_channels,
                    1,
                    1,
                    head1x1_groups,
                    true,
                    weights,
                    &mut pos,
                    &format!("arr{ai}.l{li}.head1x1"),
                )?)
            } else {
                None
            };
            let conv_pre_film =
                parse_film_spec(a, "conv_pre_film", condition_size, channels, weights, &mut pos)?;
            let conv_post_film =
                parse_film_spec(a, "conv_post_film", condition_size, z_ch, weights, &mut pos)?;
            let input_mixin_pre_film =
                parse_film_spec(a, "input_mixin_pre_film", condition_size, condition_size, weights, &mut pos)?;
            let input_mixin_post_film =
                parse_film_spec(a, "input_mixin_post_film", condition_size, z_ch, weights, &mut pos)?;
            let activation_pre_film =
                parse_film_spec(a, "activation_pre_film", condition_size, z_ch, weights, &mut pos)?;
            let activation_post_film =
                parse_film_spec(a, "activation_post_film", condition_size, bottleneck, weights, &mut pos)?;
            let layer1x1_post_film = if layer1x1_active {
                parse_film_spec(a, "layer1x1_post_film", condition_size, channels, weights, &mut pos)?
            } else {
                None
            };
            let head1x1_post_film = if head1x1_active {
                parse_film_spec(
                    a,
                    "head1x1_post_film",
                    condition_size,
                    head1x1_out_channels,
                    weights,
                    &mut pos,
                )?
            } else {
                None
            };

            layers.push(RefWaveNetLayer {
                conv,
                input_mixin,
                layer1x1,
                head1x1,
                conv_pre_film,
                conv_post_film,
                input_mixin_pre_film,
                input_mixin_post_film,
                activation_pre_film,
                activation_post_film,
                layer1x1_post_film,
                head1x1_post_film,
                activation: activations[li].clone(),
                gating_mode: gm,
                secondary_activation: secondary_acts[li].clone(),
                channels,
                bottleneck,
            });
        }

        let head_output_size = if head1x1_active {
            head1x1_out_channels
        } else {
            bottleneck
        };
        let head_rechannel = RefConv1d::from_weights(
            head_output_size,
            head_size,
            head_kernel_size,
            head_dilation,
            1,
            head_bias,
            weights,
            &mut pos,
            &format!("arr{ai}.head_rechannel"),
        )?;

        arrays.push(RefWaveNetArray {
            rechannel,
            layers,
            head_rechannel,
            input_size,
            condition_size,
            head_size,
            channels,
            bottleneck,
            head_output_size,
        });
    }

    let post_head = if let Some(hj) = cfg.get("head").filter(|v| !v.is_null()) {
        let in_ch = arrays.last().map(|a| a.head_size).unwrap_or(1);
        let h_ch = hj.get("channels").and_then(|v| v.as_u64()).unwrap_or(1) as usize;
        let out_ch = hj.get("out_channels").and_then(|v| v.as_u64()).unwrap_or(1) as usize;
        let k_sizes: Vec<usize> = hj
            .get("kernel_sizes")
            .and_then(|v| v.as_array())
            .ok_or("config.head missing kernel_sizes")?
            .iter()
            .filter_map(|v| v.as_u64().map(|x| x.max(1) as usize))
            .collect();
        if k_sizes.is_empty() {
            return Err("config.head empty kernel_sizes".to_string());
        }
        let act = RefActivation::from_json(hj.get("activation"))?;
        let mut convs = Vec::with_capacity(k_sizes.len());
        let mut acts = Vec::with_capacity(k_sizes.len());
        let mut cin = in_ch;
        for (i, &ks) in k_sizes.iter().enumerate() {
            let cout = if i + 1 == k_sizes.len() { out_ch } else { h_ch };
            convs.push(RefConv1d::from_weights(
                cin,
                cout,
                ks,
                1,
                1,
                true,
                weights,
                &mut pos,
                &format!("head.conv{i}"),
            )?);
            acts.push(act.clone());
            cin = cout;
        }
        Some(RefPostHead {
            in_channels: in_ch,
            convs,
            activations: acts,
        })
    } else {
        None
    };

    let head_scale = if pos + 1 == weights.len() {
        weights[pos]
    } else if pos == weights.len() {
        cfg.get("head_scale")
            .and_then(|v| v.as_f64())
            .unwrap_or(1.0) as f32
    } else {
        return Err(format!(
            "weight count mismatch: consumed {pos}, provided {}",
            weights.len()
        ));
    };

    Ok(RefWaveNet {
        arrays,
        post_head,
        condition_dsp,
        head_scale,
    })
}

fn eval_ref_wavenet_inner(net: &RefWaveNet, input: &[f32]) -> Vec<f32> {
    let cond_stream: Option<Vec<Vec<f32>>> = net.condition_dsp.as_ref().map(|cdsp| match cdsp {
        RefConditionDsp::WaveNet(cnet) => {
            let ys = eval_ref_wavenet(cnet, input);
            ys.into_iter().map(|v| vec![v]).collect()
        }
        RefConditionDsp::Lstm {
            num_layers,
            input_size,
            hidden_size,
            out_channels,
            cells_w,
            cells_b,
            head_w,
            head_b,
        } => {
            let mut hs = vec![vec![0.0f32; *hidden_size]; *num_layers];
            let mut cs = vec![vec![0.0f32; *hidden_size]; *num_layers];
            let sig = |z: f32| 1.0f32 / (1.0 + (-z).exp());
            let mut out = Vec::with_capacity(input.len());
            for &x in input {
                let mut cur_x = vec![x];
                for l in 0..*num_layers {
                    let in_d = if l == 0 { *input_size } else { *hidden_size };
                    let stride = in_d + *hidden_size;
                    let mut new_h = vec![0.0f32; *hidden_size];
                    let mut new_c = vec![0.0f32; *hidden_size];
                    for j in 0..*hidden_size {
                        let gate = |g_idx: usize| -> f32 {
                            let row = g_idx * *hidden_size + j;
                            let wr = &cells_w[l][row * stride..(row + 1) * stride];
                            let mut s = cells_b[l][row];
                            for k in 0..in_d.min(cur_x.len()) {
                                s += wr[k] * cur_x[k];
                            }
                            for k in 0..*hidden_size {
                                s += wr[in_d + k] * hs[l][k];
                            }
                            s
                        };
                        let ig = sig(gate(0));
                        let fg = sig(gate(1));
                        let gg = gate(2).tanh();
                        let og = sig(gate(3));
                        let cn = fg * cs[l][j] + ig * gg;
                        new_c[j] = cn;
                        new_h[j] = og * cn.tanh();
                    }
                    hs[l] = new_h.clone();
                    cs[l] = new_c;
                    cur_x = new_h;
                }
                let mut y = vec![0.0f32; *out_channels];
                for oc in 0..*out_channels {
                    let mut s = head_b[oc];
                    for (j, &hj) in hs[*num_layers - 1].iter().enumerate() {
                        s += head_w[oc * *hidden_size + j] * hj;
                    }
                    if oc < *input_size {
                        s += x;
                    }
                    y[oc] = s;
                }
                out.push(y);
            }
            out
        }
    });

    let max_d = net
        .arrays
        .iter()
        .flat_map(|a| {
            a.layers
                .iter()
                .map(|l| (l.conv.kernel_size - 1) * l.conv.dilation)
                .chain(std::iter::once(
                    (a.head_rechannel.kernel_size - 1) * a.head_rechannel.dilation,
                ))
        })
        .chain(
            net.post_head
                .iter()
                .flat_map(|h| h.convs.iter().map(|c| c.kernel_size - 1)),
        )
        .max()
        .unwrap_or(0);
    let ring_len = (max_d + 2).next_power_of_two().max(16);
    let ring_mask = ring_len - 1;

    let mut layer_rings: Vec<Vec<Vec<f32>>> = net
        .arrays
        .iter()
        .map(|a| vec![vec![0.0f32; ring_len * a.channels]; a.layers.len()])
        .collect();
    let mut head_rech_rings: Vec<Vec<f32>> = net
        .arrays
        .iter()
        .map(|a| vec![0.0f32; ring_len * a.head_output_size])
        .collect();
    let mut post_head_rings: Vec<Vec<f32>> = net
        .post_head
        .as_ref()
        .map(|h| h.convs.iter().map(|c| vec![0.0f32; ring_len * c.in_ch]).collect())
        .unwrap_or_default();

    let mut out = vec![0.0f32; input.len()];
    let mut dummy_cond = vec![0.0f32; 1];
    for (t, &x) in input.iter().enumerate() {
        let wr = t & ring_mask;
        let cond: &[f32] = if let Some(cs) = cond_stream.as_deref() {
            &cs[t]
        } else {
            dummy_cond[0] = x;
            &dummy_cond
        };

        let mut layer_in = vec![x];
        let mut head_in: Vec<f32> = Vec::new();
        for (ai, arr) in net.arrays.iter().enumerate() {
            let mut cur = vec![0.0f32; arr.channels];
            arr.rechannel.eval_1x1(&layer_in, &mut cur);

            if head_in.len() != arr.head_output_size {
                let prev = head_in;
                head_in = vec![0.0f32; arr.head_output_size];
                for c in 0..arr.head_output_size.min(prev.len()) {
                    head_in[c] = prev[c];
                }
            }

            for (li, l) in arr.layers.iter().enumerate() {
                let mut conv_in = cur.clone();
                if let Some(f) = &l.conv_pre_film {
                    f.apply(cond, &mut conv_in);
                }
                let mut conv_out = vec![0.0f32; l.conv.out_ch];
                l.conv
                    .eval_sample(&mut layer_rings[ai][li], wr, ring_mask, &conv_in, &mut conv_out);
                if let Some(f) = &l.conv_post_film {
                    f.apply(cond, &mut conv_out);
                }

                let mut mix_in = cond[..arr.condition_size.min(cond.len())].to_vec();
                if mix_in.len() < arr.condition_size {
                    mix_in.resize(arr.condition_size, 0.0);
                }
                if let Some(f) = &l.input_mixin_pre_film {
                    f.apply(cond, &mut mix_in);
                }
                let mut mix_out = vec![0.0f32; l.input_mixin.out_ch];
                l.input_mixin.eval_1x1(&mix_in, &mut mix_out);
                if let Some(f) = &l.input_mixin_post_film {
                    f.apply(cond, &mut mix_out);
                }

                let mut z = vec![0.0f32; l.conv.out_ch];
                for c in 0..z.len() {
                    z[c] = conv_out[c] + mix_out[c];
                }
                if let Some(f) = &l.activation_pre_film {
                    f.apply(cond, &mut z);
                }

                let mut act = vec![0.0f32; l.bottleneck];
                match l.gating_mode {
                    RefGatingMode::None => {
                        for c in 0..l.bottleneck {
                            act[c] = l.activation.eval_ch(c, z[c]);
                        }
                    }
                    RefGatingMode::Gated => {
                        for c in 0..l.bottleneck {
                            let p = l.activation.eval_ch(c, z[c]);
                            let g = l.secondary_activation.eval_ch(c, z[c + l.bottleneck]);
                            act[c] = p * g;
                        }
                    }
                    RefGatingMode::Blended => {
                        for c in 0..l.bottleneck {
                            let pre = z[c];
                            let p = l.activation.eval_ch(c, pre);
                            let alpha = l.secondary_activation.eval_ch(c, z[c + l.bottleneck]);
                            act[c] = alpha * p + (1.0 - alpha) * pre;
                        }
                    }
                }
                if let Some(f) = &l.activation_post_film {
                    f.apply(cond, &mut act);
                }

                if let Some(l1x1) = &l.layer1x1 {
                    let mut res = vec![0.0f32; l.channels];
                    l1x1.eval_1x1(&act, &mut res);
                    if let Some(f) = &l.layer1x1_post_film {
                        f.apply(cond, &mut res);
                    }
                    for c in 0..l.channels {
                        cur[c] += res[c];
                    }
                }

                let head_contrib = if let Some(h1x1) = &l.head1x1 {
                    let mut hc = vec![0.0f32; h1x1.out_ch];
                    h1x1.eval_1x1(&act, &mut hc);
                    if let Some(f) = &l.head1x1_post_film {
                        f.apply(cond, &mut hc);
                    }
                    hc
                } else {
                    act
                };
                for c in 0..arr.head_output_size.min(head_contrib.len()) {
                    head_in[c] += head_contrib[c];
                }
            }

            let mut head_out = vec![0.0f32; arr.head_size];
            arr.head_rechannel.eval_sample(
                &mut head_rech_rings[ai],
                wr,
                ring_mask,
                &head_in,
                &mut head_out,
            );
            layer_in = cur;
            head_in = head_out;
        }

        if let Some(ph) = &net.post_head {
            let mut work = vec![0.0f32; ph.in_channels];
            for c in 0..ph.in_channels.min(head_in.len()) {
                work[c] = head_in[c] * net.head_scale;
            }
            for (ci, conv) in ph.convs.iter().enumerate() {
                for (c, v) in work.iter_mut().enumerate() {
                    *v = ph.activations[ci].eval_ch(c, *v);
                }
                let mut nxt = vec![0.0f32; conv.out_ch];
                conv.eval_sample(&mut post_head_rings[ci], wr, ring_mask, &work, &mut nxt);
                work = nxt;
            }
            out[t] = work.first().copied().unwrap_or(0.0);
        } else {
            out[t] = head_in.first().copied().unwrap_or(0.0) * net.head_scale;
        }
    }
    out
}

fn eval_ref_wavenet(net: &RefWaveNet, input: &[f32]) -> Vec<f32> {
    let prewarm = net.receptive_field().max(512).min(16384);
    let mut padded = Vec::with_capacity(prewarm + input.len());
    padded.resize(prewarm, 0.0f32);
    padded.extend_from_slice(input);
    eval_ref_wavenet_inner(net, &padded).split_off(prewarm)
}

fn eval_ref_wavenet_with_const_prewarm(
    net: &RefWaveNet,
    input: &[f32],
    const_in: f32,
) -> (Vec<f32>, f32) {
    let prewarm = net.receptive_field().clamp(512, 16384);
    let mut padded = Vec::with_capacity(prewarm + input.len());
    padded.resize(prewarm, const_in);
    padded.extend_from_slice(input);
    let mut full = eval_ref_wavenet_inner(net, &padded);
    let const_out = if prewarm > 0 { full[prewarm - 1] } else { 0.0 };
    let out = full.split_off(prewarm);
    (out, const_out)
}

fn eval_ref_lstm_with_const_prewarm(
    root: &serde_json::Value,
    weights: &[f32],
    input: &[f32],
    const_in: f32,
) -> Option<(Vec<f32>, f32)> {
    let cfg = root.get("config")?;
    let num_layers = cfg.get("num_layers").and_then(|v| v.as_u64())? as usize;
    let input_size = cfg.get("input_size").and_then(|v| v.as_u64()).unwrap_or(1) as usize;
    let hidden_size = cfg.get("hidden_size").and_then(|v| v.as_u64())? as usize;
    if num_layers == 0 || hidden_size == 0 || input_size == 0 {
        return None;
    }
    let mut cell_base = 0usize;
    for l in 0..num_layers {
        let in_d = if l == 0 { input_size } else { hidden_size };
        cell_base += 4 * hidden_size * (in_d + hidden_size) + 4 * hidden_size;
    }
    let core = cell_base + hidden_size + 1;
    let with_states = core + num_layers * 2 * hidden_size;
    if weights.len() != core && weights.len() != with_states {
        return None;
    }

    let mut pos = 0usize;
    struct LstmCellWeights {
        in_dim: usize,
        w: Vec<f32>,
        b: Vec<f32>,
    }
    let mut cells = Vec::with_capacity(num_layers);
    for l in 0..num_layers {
        let in_d = if l == 0 { input_size } else { hidden_size };
        let w_len = 4 * hidden_size * (in_d + hidden_size);
        let b_len = 4 * hidden_size;
        let w = weights[pos..pos + w_len].to_vec();
        pos += w_len;
        let b = weights[pos..pos + b_len].to_vec();
        pos += b_len;
        cells.push(LstmCellWeights { in_dim: in_d, w, b });
    }
    let head_w = &weights[pos..pos + hidden_size];
    let head_b = weights[pos + hidden_size];

    let prewarm = 1024usize;
    let mut hs = vec![vec![0.0f32; hidden_size]; num_layers];
    let mut cs = vec![vec![0.0f32; hidden_size]; num_layers];
    let mut out = vec![0.0f32; input.len()];
    let mut const_out = 0.0f32;
    let sigmoid = |z: f32| 1.0f32 / (1.0 + (-z).exp());

    for t in 0..(prewarm + input.len()) {
        let x = if t < prewarm { const_in } else { input[t - prewarm] };
        let mut cur_x = vec![x];
        for (l, cell) in cells.iter().enumerate() {
            let stride = cell.in_dim + hidden_size;
            let mut new_h = vec![0.0f32; hidden_size];
            let mut new_c = vec![0.0f32; hidden_size];
            for j in 0..hidden_size {
                let gate = |g_idx: usize| -> f32 {
                    let row = g_idx * hidden_size + j;
                    let w_row = &cell.w[row * stride..(row + 1) * stride];
                    let mut sum = cell.b[row];
                    for (k, &xk) in cur_x.iter().enumerate().take(cell.in_dim) {
                        sum += w_row[k] * xk;
                    }
                    for k in 0..hidden_size {
                        sum += w_row[cell.in_dim + k] * hs[l][k];
                    }
                    sum
                };
                // PyTorch / NAM LSTM gate order: i, f, g, o
                let i_g = sigmoid(gate(0));
                let f_g = sigmoid(gate(1));
                let g_g = gate(2).tanh();
                let o_g = sigmoid(gate(3));
                let c_next = f_g * cs[l][j] + i_g * g_g;
                new_c[j] = c_next;
                new_h[j] = o_g * c_next.tanh();
            }
            hs[l] = new_h.clone();
            cs[l] = new_c;
            cur_x = new_h;
        }
        let mut y = head_b + x;
        for (j, &hj) in hs[num_layers - 1].iter().enumerate() {
            y += head_w[j] * hj;
        }
        if t + 1 == prewarm {
            const_out = y;
        }
        if t >= prewarm {
            out[t - prewarm] = y;
        }
    }
    Some((out, const_out))
}

fn eval_ref_lstm(root: &serde_json::Value, weights: &[f32], input: &[f32]) -> Option<Vec<f32>> {
    eval_ref_lstm_with_const_prewarm(root, weights, input, 0.0).map(|(out, _)| out)
}

pub const A2_FULL_CHANNELS: usize = 8;
pub const A2_FULL_LAYERS: usize = 23;
pub const A2_FULL_HEAD_K: usize = 16;
pub const A2_FULL_WEIGHT_COUNT: usize = 12_146;

#[derive(Clone)]
struct A2FullLayer {
    kernel_size: usize,
    dilation: usize,
    conv: Vec<f32>, // [tap][oc][ic], len = kernel_size * 64
    conv_b: [f32; A2_FULL_CHANNELS],
    mixin: [f32; A2_FULL_CHANNELS],
    layer1x1: [[f32; A2_FULL_CHANNELS]; A2_FULL_CHANNELS],
    layer1x1_b: [f32; A2_FULL_CHANNELS],
    history: Vec<f32>, // [history_len][8]
    history_len: usize,
    pos: usize,
}

/// Exact host reference engine for official NAM **A2-Full** (`8 ch x 23 layers`,
/// `12,146` weights, `head_k = 16`, `LeakyReLU(0.01)`), matching `tone-3000/nam-a2-engine`.
#[derive(Clone)]
pub struct A2FullEngine {
    pub sample_rate: u32,
    rechannel: [f32; A2_FULL_CHANNELS],
    layers: Vec<A2FullLayer>,
    head: [[f32; A2_FULL_CHANNELS]; A2_FULL_HEAD_K],
    head_dilation: usize,
    head_b: f32,
    head_scale: f32,
    head_hist: Vec<f32>,
    head_hist_len: usize,
    head_pos: usize,
}

impl A2FullEngine {
    pub fn from_raw_weights(
        weights: &[f32],
        sample_rate: u32,
        head_dilation: usize,
    ) -> Result<Self, String> {
        if weights.len() != A2_FULL_WEIGHT_COUNT {
            return Err(format!(
                "invalid A2-Full weight count {} (expected {A2_FULL_WEIGHT_COUNT})",
                weights.len()
            ));
        }
        if let Some((idx, _)) = weights.iter().enumerate().find(|(_, w)| !w.is_finite()) {
            return Err(format!("non-finite A2-Full weight at index {idx}"));
        }
        let c = A2_FULL_CHANNELS;
        let mut pos = 0usize;
        let mut rechannel = [0.0f32; A2_FULL_CHANNELS];
        for r in &mut rechannel {
            *r = weights[pos];
            pos += 1;
        }
        let mut layers = Vec::with_capacity(A2_FULL_LAYERS);
        for li in 0..A2_FULL_LAYERS {
            let ks = opengp150_core::nam::A2_LITE_KERNELS[li] as usize;
            let dil = opengp150_core::nam::A2_LITE_DILATIONS[li] as usize;
            let mut conv = vec![0.0f32; ks * c * c];
            for oc in 0..c {
                for ic in 0..c {
                    for k in 0..ks {
                        conv[k * (c * c) + oc * c + ic] = weights[pos];
                        pos += 1;
                    }
                }
            }
            let mut conv_b = [0.0f32; A2_FULL_CHANNELS];
            for b in &mut conv_b {
                *b = weights[pos];
                pos += 1;
            }
            let mut mixin = [0.0f32; A2_FULL_CHANNELS];
            for m in &mut mixin {
                *m = weights[pos];
                pos += 1;
            }
            let mut layer1x1 = [[0.0f32; A2_FULL_CHANNELS]; A2_FULL_CHANNELS];
            for row in &mut layer1x1 {
                for w in row {
                    *w = weights[pos];
                    pos += 1;
                }
            }
            let mut layer1x1_b = [0.0f32; A2_FULL_CHANNELS];
            for b in &mut layer1x1_b {
                *b = weights[pos];
                pos += 1;
            }
            let history_len = (ks - 1) * dil + 1;
            layers.push(A2FullLayer {
                kernel_size: ks,
                dilation: dil,
                conv,
                conv_b,
                mixin,
                layer1x1,
                layer1x1_b,
                history: vec![0.0f32; history_len * c],
                history_len,
                pos: 0,
            });
        }
        let mut head = [[0.0f32; A2_FULL_CHANNELS]; A2_FULL_HEAD_K];
        for ic in 0..c {
            for hk in &mut head {
                hk[ic] = weights[pos];
                pos += 1;
            }
        }
        let head_b = weights[pos];
        pos += 1;
        let head_scale = weights[pos];
        let hd = head_dilation.clamp(1, opengp150_core::nam::A2_LITE_MAX_HEAD_DILATION);
        let head_hist_len = (A2_FULL_HEAD_K - 1) * hd + 1;
        Ok(Self {
            sample_rate: sample_rate.max(8_000),
            rechannel,
            layers,
            head,
            head_dilation: hd,
            head_b,
            head_scale,
            head_hist: vec![0.0f32; head_hist_len * c],
            head_hist_len,
            head_pos: 0,
        })
    }

    /// O(1) settled state for any constant input `x` (matches running `>= 6347` constant samples).
    pub fn prewarm_constant(&mut self, x: f32) -> f32 {
        const C: usize = A2_FULL_CHANNELS;
        let mut h = [0.0f32; C];
        let mut head_sum = [0.0f32; C];
        for i in 0..C {
            h[i] = self.rechannel[i] * x;
        }
        for l in &mut self.layers {
            for col in 0..l.history_len {
                let dst = col * C;
                l.history[dst..dst + C].copy_from_slice(&h);
            }
            l.pos = 0;

            let mut a = [0.0f32; C];
            for i in 0..C {
                let mut z = l.conv_b[i] + l.mixin[i] * x;
                for j in 0..C {
                    let mut w_sum = 0.0f32;
                    for k in 0..l.kernel_size {
                        w_sum += l.conv[k * (C * C) + i * C + j];
                    }
                    z += w_sum * h[j];
                }
                a[i] = if z >= 0.0 { z } else { 0.01 * z };
            }
            for i in 0..C {
                head_sum[i] += a[i];
                let mut r = l.layer1x1_b[i];
                for j in 0..C {
                    r += l.layer1x1[i][j] * a[j];
                }
                h[i] += r;
            }
        }
        for col in 0..self.head_hist_len {
            let dst = col * C;
            self.head_hist[dst..dst + C].copy_from_slice(&head_sum);
        }
        self.head_pos = 0;
        let mut y = self.head_b;
        for j in 0..C {
            let mut hw = 0.0f32;
            for k in 0..A2_FULL_HEAD_K {
                hw += self.head[k][j];
            }
            y += hw * head_sum[j];
        }
        y * self.head_scale
    }

    #[inline]
    pub fn process_sample(&mut self, x: f32) -> f32 {
        const C: usize = A2_FULL_CHANNELS;
        let mut h = [0.0f32; C];
        let mut head_sum = [0.0f32; C];
        for i in 0..C {
            h[i] = self.rechannel[i] * x;
        }
        for l in &mut self.layers {
            let wr = l.pos * C;
            l.history[wr..wr + C].copy_from_slice(&h);
            let mut a = [0.0f32; C];
            for i in 0..C {
                let mut z = l.conv_b[i] + l.mixin[i] * x;
                for k in 0..l.kernel_size {
                    let ago = (l.kernel_size - 1 - k) * l.dilation;
                    let at = (l.pos + l.history_len - ago) % l.history_len;
                    let past = &l.history[at * C..at * C + C];
                    let w_base = k * (C * C) + i * C;
                    for j in 0..C {
                        z += l.conv[w_base + j] * past[j];
                    }
                }
                a[i] = if z >= 0.0 { z } else { 0.01 * z };
            }
            for i in 0..C {
                head_sum[i] += a[i];
                let mut r = l.layer1x1_b[i];
                for j in 0..C {
                    r += l.layer1x1[i][j] * a[j];
                }
                h[i] += r;
            }
            l.pos = if l.pos + 1 < l.history_len { l.pos + 1 } else { 0 };
        }
        let hw = self.head_pos * C;
        self.head_hist[hw..hw + C].copy_from_slice(&head_sum);
        let mut y = self.head_b;
        for k in 0..A2_FULL_HEAD_K {
            let ago = (A2_FULL_HEAD_K - 1 - k) * self.head_dilation;
            let at = (self.head_pos + self.head_hist_len - ago) % self.head_hist_len;
            let past = &self.head_hist[at * C..at * C + C];
            for j in 0..C {
                y += self.head[k][j] * past[j];
            }
        }
        self.head_pos = if self.head_pos + 1 < self.head_hist_len {
            self.head_pos + 1
        } else {
            0
        };
        y * self.head_scale
    }

    pub fn eval(&mut self, input: &[f32]) -> Vec<f32> {
        self.prewarm_constant(0.0);
        input.iter().map(|&x| self.process_sample(x)).collect()
    }
}

fn is_exact_a2_shape(net: &RefWaveNet, weights: &[f32], channels: usize, expected_weights: usize) -> bool {
    if weights.len() != expected_weights
        || net.arrays.len() != 1
        || net.post_head.is_some()
        || net.condition_dsp.is_some()
    {
        return false;
    }
    let arr = &net.arrays[0];
    if arr.input_size != 1
        || arr.condition_size != 1
        || arr.head_size != 1
        || arr.channels != channels
        || arr.bottleneck != channels
        || arr.layers.len() != A2_LITE_LAYERS
        || arr.head_rechannel.kernel_size != A2_LITE_HEAD_K
        || !(1..=opengp150_core::nam::A2_LITE_MAX_HEAD_DILATION)
            .contains(&arr.head_rechannel.dilation)
        || !arr.head_rechannel.do_bias
        || arr.head_rechannel.groups != 1
        || arr.rechannel.groups != 1
    {
        return false;
    }
    for (li, l) in arr.layers.iter().enumerate() {
        let is_lrelu = matches!(l.activation.kind, RefActivationKind::LeakyRelu(a) if (a - 0.01).abs() < 1e-4)
            || l.activation.to_opnm() == Some(NamActivation::LeakyRelu);
        if !is_lrelu
            || l.gating_mode != RefGatingMode::None
            || l.conv.dilation != A2_LITE_DILATIONS[li] as usize
            || l.conv.kernel_size != A2_LITE_KERNELS[li] as usize
            || l.conv.groups != 1
            || l.input_mixin.groups != 1
            || l.layer1x1.is_none()
            || l.layer1x1.as_ref().is_some_and(|x| x.groups != 1)
            || l.head1x1.is_some()
            || l.conv_pre_film.is_some()
            || l.conv_post_film.is_some()
            || l.input_mixin_pre_film.is_some()
            || l.input_mixin_post_film.is_some()
            || l.activation_pre_film.is_some()
            || l.activation_post_film.is_some()
            || l.layer1x1_post_film.is_some()
            || l.head1x1_post_film.is_some()
        {
            return false;
        }
    }
    true
}

fn is_exact_a2_lite_net(net: &RefWaveNet, weights: &[f32]) -> bool {
    is_exact_a2_shape(net, weights, A2_LITE_CHANNELS, A2_LITE_WEIGHT_COUNT)
}

fn is_exact_a2_full_net(net: &RefWaveNet, weights: &[f32]) -> bool {
    is_exact_a2_shape(net, weights, A2_FULL_CHANNELS, A2_FULL_WEIGHT_COUNT)
}

enum ParsedNambA2 {
    Lite(NamA2LiteEngine, u32),
    Full(A2FullEngine, u32, Option<f32>, Option<f32>, Option<f32>),
}

fn parse_namb_a2(bytes: &[u8]) -> Result<ParsedNambA2, String> {
    if bytes.len() < 84 || u32::from_le_bytes(bytes[0..4].try_into().unwrap()) != 0x4E41_4D42 {
        return Err("not a .namb binary".to_string());
    }
    let ver = u16::from_le_bytes([bytes[4], bytes[5]]);
    if ver != 1 {
        return Err(format!("unsupported .namb version {ver}"));
    }
    let total_size = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let weights_off = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let weight_count = u32::from_le_bytes(bytes[16..20].try_into().unwrap()) as usize;
    let stored_crc = u32::from_le_bytes(bytes[24..28].try_into().unwrap());
    if total_size < 84 || total_size > bytes.len() || weights_off + weight_count * 4 > total_size {
        return Err("truncated .namb file".to_string());
    }
    let mut crc = 0xFFFF_FFFFu32;
    for (i, &b) in bytes[..total_size].iter().enumerate() {
        if (24..28).contains(&i) {
            continue;
        }
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if (crc & 1) != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    if (!crc) != stored_crc {
        return Err("corrupted .namb CRC32".to_string());
    }
    let meta_flags = bytes[35];
    let sr = f64::from_le_bytes(bytes[36..44].try_into().unwrap()).round().clamp(8000.0, 192000.0) as u32;
    let loudness = f64::from_le_bytes(bytes[44..52].try_into().unwrap()) as f32;
    let in_dbu = f64::from_le_bytes(bytes[52..60].try_into().unwrap()) as f32;
    let out_dbu = f64::from_le_bytes(bytes[60..68].try_into().unwrap()) as f32;
    let has_loudness = (meta_flags & 1) != 0 && loudness.is_finite();
    let has_in_dbu = (meta_flags & 2) != 0 && in_dbu.is_finite();
    let has_out_dbu = (meta_flags & 4) != 0 && out_dbu.is_finite();

    if bytes[80] != 3 || bytes[84] != 1 || bytes[86] != 1 || bytes[87] != 0 {
        return Err("unsupported .namb model shape (expected single WaveNet layer array)".to_string());
    }
    let ch = u16::from_le_bytes([bytes[94], bytes[95]]) as usize;
    let bn = u16::from_le_bytes([bytes[96], bytes[97]]) as usize;
    let head_k = u16::from_le_bytes([bytes[98], bytes[99]]) as usize;
    let layers = bytes[101] as usize;
    let is_lite = weight_count == A2_LITE_WEIGHT_COUNT
        && ch == A2_LITE_CHANNELS
        && bn == A2_LITE_CHANNELS
        && head_k == A2_LITE_HEAD_K
        && layers == A2_LITE_LAYERS;
    let is_full = weight_count == A2_FULL_WEIGHT_COUNT
        && ch == A2_FULL_CHANNELS
        && bn == A2_FULL_CHANNELS
        && head_k == A2_FULL_HEAD_K
        && layers == A2_FULL_LAYERS;
    if !is_lite && !is_full {
        return Err(format!(
            "unsupported .namb shape {ch}ch x {layers}L ({weight_count} weights; only A2-Lite 3ch or A2-Full 8ch x 23L supported)"
        ));
    }
    let mut weights = Vec::with_capacity(weight_count);
    for i in 0..weight_count {
        let off = weights_off + i * 4;
        weights.push(f32::from_le_bytes(bytes[off..off + 4].try_into().unwrap()));
    }
    let in_opt = has_in_dbu.then_some(in_dbu);
    let out_opt = has_out_dbu.then_some(out_dbu);
    let loud_opt = has_loudness.then_some(loudness);
    if is_lite {
        let (in_g, out_g) = compute_a2_gains(in_opt, out_opt, loud_opt);
        let mut eng = NamA2LiteEngine::zeroed();
        eng.load_a2_lite_raw_weights(&weights, sr, in_g, out_g, in_opt, out_opt, loud_opt)?;
        Ok(ParsedNambA2::Lite(eng, sr))
    } else {
        let full = A2FullEngine::from_raw_weights(&weights, sr, 1)?;
        Ok(ParsedNambA2::Full(full, sr, in_opt, out_opt, loud_opt))
    }
}

fn distill_a2_full(
    full: &mut A2FullEngine,
    sr: u32,
    in_dbu: Option<f32>,
    out_dbu: Option<f32>,
    loudness_db: Option<f32>,
) -> (NamA2LiteEngine, f32) {
    let stim_len = if cfg!(debug_assertions) { 3072 } else { 6144 };
    let val_len = if cfg!(debug_assertions) { 1024 } else { 2048 };
    let stim = generate_distill_stimulus(stim_len);
    let val_stim = generate_validation_stimulus(val_len);
    let in_scale = in_dbu
        .map(|d| 10.0f32.powf((12.0 - d) / 20.0).clamp(0.0625, 16.0))
        .unwrap_or(1.0);
    let scaled_stim: Vec<f32> = stim.iter().map(|&x| x * in_scale).collect();
    let scaled_val: Vec<f32> = val_stim.iter().map(|&x| x * in_scale).collect();
    let target = full.eval(&scaled_stim);
    let val_target = full.eval(&scaled_val);
    let (mut eng, esr) = distill_wavenet_adam(&stim, &target, &val_stim, &val_target, sr);
    if let Some(odbu) = out_dbu {
        eng.output_level_dbu = odbu;
        eng.calib_flags |= 2;
    }
    if let Some(loud) = loudness_db {
        eng.loudness_db = loud;
        eng.calib_flags |= 4;
    }
    (eng, esr)
}

fn compute_a2_gains(
    in_dbu: Option<f32>,
    out_dbu: Option<f32>,
    loudness_db: Option<f32>,
) -> (f32, f32) {
    NamA2LiteEngine::calibrate_a2_gains(in_dbu, out_dbu, loudness_db)
}

fn direct_map_wavenet(net: &RefWaveNet, sample_rate: u32) -> Option<NamA2LiteEngine> {
    if net.arrays.len() != 1 || net.post_head.is_some() || net.condition_dsp.is_some() {
        return None;
    }
    let arr = &net.arrays[0];
    if arr.input_size != 1
        || arr.condition_size != 1
        || arr.head_size != 1
        || arr.channels > NAM_MAX_CHANNELS
        || arr.bottleneck != arr.channels
        || arr.layers.len() > NAM_MAX_LAYERS
        || arr.head_rechannel.kernel_size != 1
        || arr.rechannel.groups != 1
        || arr.head_rechannel.groups != 1
    {
        return None;
    }
    let first_act = arr.layers.first()?.activation.to_opnm()?;
    for l in &arr.layers {
        if l.gating_mode != RefGatingMode::None
            || l.conv.kernel_size != 3
            || l.conv.dilation == 0
            || l.conv.dilation > 63
            || l.conv.groups != 1
            || l.input_mixin.groups != 1
            || l.layer1x1.is_none()
            || l.layer1x1.as_ref().is_some_and(|x| x.groups != 1)
            || l.head1x1.is_some()
            || l.conv_pre_film.is_some()
            || l.conv_post_film.is_some()
            || l.input_mixin_pre_film.is_some()
            || l.input_mixin_post_film.is_some()
            || l.activation_pre_film.is_some()
            || l.activation_post_film.is_some()
            || l.layer1x1_post_film.is_some()
            || l.head1x1_post_film.is_some()
            || l.activation.to_opnm() != Some(first_act)
        {
            return None;
        }
    }

    let mut eng = NamA2LiteEngine::zeroed();
    eng.loaded = true;
    eng.active_channels = arr.channels as u8;
    eng.active_layers = arr.layers.len() as u8;
    eng.activation = first_act as u8;
    eng.sample_rate = sample_rate.max(8_000);
    eng.input_gain = 1.0;
    eng.output_gain = 1.0;
    eng.head_scale = net.head_scale;
    eng.head_bias = arr.head_rechannel.b.first().copied().unwrap_or(0.0) * net.head_scale;
    for (c, &w) in arr.rechannel.w.iter().enumerate().take(NAM_MAX_CHANNELS) {
        eng.rechannel_w[c] = w;
    }
    let ch = arr.channels;
    for (li, src) in arr.layers.iter().enumerate() {
        let dst = &mut eng.layers[li];
        let l1x1 = src.layer1x1.as_ref()?;
        dst.dilation = src.conv.dilation as u16;
        for oc in 0..ch {
            for tap in 0..3 {
                for ic in 0..ch {
                    dst.conv_w[oc][tap][ic] = src.conv.w[(oc * ch + ic) * 3 + tap];
                }
            }
            dst.conv_b[oc] = src.conv.b[oc];
            dst.input_mixin_w[oc] = src.input_mixin.w[oc];
            for ic in 0..ch {
                dst.res_w[oc][ic] = l1x1.w[oc * ch + ic];
            }
            dst.res_b[oc] = l1x1.b[oc];
            dst.head_w[oc] = arr.head_rechannel.w[oc];
        }
    }
    Some(eng)
}

fn generate_distill_stimulus(n: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; n];
    // Keep [0..256] and [n-256..n] at pure 0.0 to enforce zero self-noise floor.
    let s1 = 256.min(n);
    let s2 = (s1 + (n.saturating_sub(512)) / 3).min(n);
    let s3 = (s1 + 2 * (n.saturating_sub(512)) / 3).min(n);
    let s4 = n.saturating_sub(256).max(s3);

    const CHORD_FREQS: [f32; 10] = [
        82.4, 123.5, 164.8, 246.9, 329.6, 493.9, 659.3, 1318.5, 2637.0, 4186.0,
    ];
    for i in s1..s2 {
        let t = (i - s1) as f32 / 48_000.0;
        let p = (i - s1) as f32 / (s2 - s1).max(1) as f32;
        let env = 0.03 + 0.92 * (0.5 - 0.5 * (std::f32::consts::TAU * 2.0 * p).cos());
        let mut s = 0.0f32;
        for (k, &f) in CHORD_FREQS.iter().enumerate() {
            let amp = 0.34 / (1.0 + 0.35 * k as f32);
            s += amp * (std::f32::consts::TAU * f * t + k as f32 * 0.61).sin();
        }
        out[i] = (env * s).clamp(-0.98, 0.98);
    }

    for i in s2..s3 {
        let t = (i - s2) as f32 / 48_000.0;
        let p = (i - s2) as f32 / (s3 - s2).max(1) as f32;
        let env = 0.08 + 0.85 * (0.5 + 0.5 * (std::f32::consts::TAU * 3.0 * p + 0.7).sin());
        let mut s = 0.0f32;
        for k in 0..20usize {
            let frac = k as f32 / 19.0;
            let f = 90.0 * (6800.0f32 / 90.0).powf(frac);
            let ph = ((k * 73 + 19) % 100) as f32 * 0.0628;
            s += (0.14 / (1.0 + 0.12 * k as f32)) * (std::f32::consts::TAU * f * t + ph).sin();
        }
        let trans = if (i - s2) == (s3 - s2) / 5 || (i - s2) == (4 * (s3 - s2)) / 5 {
            0.55
        } else {
            0.0
        };
        out[i] = (env * s + trans).clamp(-0.98, 0.98);
    }

    let mut phase = 0.0f32;
    for i in s3..s4 {
        let p = (i - s3) as f32 / (s4 - s3).max(1) as f32;
        let inst_f = 80.0 * (5500.0f32 / 80.0).powf(p);
        phase += std::f32::consts::TAU * inst_f / 48_000.0;
        let env = 0.70 * (-4.5 * p).exp() + 0.08 * (1.0 - p);
        let t = (i - s3) as f32 / 48_000.0;
        let sub = 0.25 * (std::f32::consts::TAU * 110.0 * t).sin();
        out[i] = (env * (phase.sin() * 0.8 + sub)).clamp(-0.98, 0.98);
    }
    out
}

fn generate_validation_stimulus(n: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; n];
    let s1 = 192.min(n);
    let s2 = n.saturating_sub(256).max(s1);
    const VAL_FREQS: [f32; 9] = [110.0, 165.0, 220.0, 277.2, 440.0, 880.0, 1760.0, 3520.0, 5280.0];
    for i in s1..s2 {
        let t = (i - s1) as f32 / 48_000.0;
        let p = (i - s1) as f32 / (s2 - s1).max(1) as f32;
        let env = 0.05 + 0.85 * (1.0 - p) * (0.65 + 0.35 * (std::f32::consts::TAU * 2.5 * p).sin());
        let mut s = 0.0f32;
        for (k, &f) in VAL_FREQS.iter().enumerate() {
            s += (0.32 / (1.0 + 0.35 * k as f32)) * (std::f32::consts::TAU * f * t + 0.3 * k as f32).sin();
        }
        let click = if (i - s1) == (s2 - s1) / 3 { 0.42 } else { 0.0 };
        out[i] = (env * s + click).clamp(-0.98, 0.98);
    }
    out
}

fn compute_esr(pred: &[f32], target: &[f32], warmup: usize) -> f32 {
    if pred.len() <= warmup || target.len() <= warmup {
        return 1.0;
    }
    let mut err_sq = 0.0f64;
    let mut tgt_sq = 0.0f64;
    for (&p, &t) in pred[warmup..].iter().zip(target[warmup..].iter()) {
        let d = (p - t) as f64;
        err_sq += d * d;
        tgt_sq += (t as f64) * (t as f64);
    }
    (err_sq / (tgt_sq + 1e-8)).min(10.0) as f32
}

fn apply_dc_block_11hz(samples: &[f32]) -> Vec<f32> {
    let mut out = Vec::with_capacity(samples.len());
    let mut prev_x = samples.first().copied().unwrap_or(0.0);
    if !prev_x.is_finite() {
        prev_x = 0.0;
    }
    let mut prev_y = 0.0f32;
    for &x in samples {
        let y = x - prev_x + 0.9985 * prev_y;
        prev_x = x;
        prev_y = if y.is_finite() { y } else { 0.0 };
        out.push(prev_y);
    }
    out
}

fn measure_opnm_esr(eng: &NamA2LiteEngine, stimulus: &[f32], target: &[f32], warmup: usize) -> f32 {
    let mut tmp = [0u8; OPNM_WIRE_LEN];
    eng.encode_opnm(&mut tmp);
    let mut hw = NamA2LiteEngine::zeroed();
    if hw.decode_opnm(&tmp).is_err() {
        return 1.0;
    }
    let mut sil = [0.0f32; 64];
    for _ in 0..96 {
        sil.fill(0.0);
        hw.process_block(&mut sil, 0.0, 0.0);
    }
    let mut sim = stimulus.to_vec();
    for chunk in sim.chunks_mut(64) {
        hw.process_block(chunk, 0.0, 0.0);
    }
    let target_ac = apply_dc_block_11hz(target);
    compute_esr(&sim, &target_ac, warmup)
}

/// Distills any reference `.nam` response onto a cache-resident causal WaveNet (`C=4, L=6, d=[1,2,4,8,16,32]`)
/// using Adam backpropagation over broadband multi-amplitude guitar excitation + held-out validation.
fn distill_wavenet_adam(
    stimulus: &[f32],
    target_raw: &[f32],
    val_stim: &[f32],
    val_target_raw: &[f32],
    sample_rate: u32,
) -> (NamA2LiteEngine, f32) {
    let target_ac = apply_dc_block_11hz(target_raw);
    let target = target_ac.as_slice();
    const C: usize = 4;
    const L: usize = 6;
    const DILS: [usize; L] = [1, 2, 4, 8, 16, 32];
    const WARMUP: usize = 128;
    let n = stimulus.len().min(target.len());
    let tgt_energy: f32 = target[WARMUP..n].iter().map(|&v| v * v).sum::<f32>();
    let inv_denom = 1.0 / (tgt_energy + 1e-4);

    let mut tgt_pre = vec![0.0f32; n];
    let mut pre_energy = 0.0f32;
    for t in (WARMUP + 1)..n {
        let p = target[t] - 0.85 * target[t - 1];
        tgt_pre[t] = p;
        pre_energy += p * p;
    }
    let inv_pre_denom = 0.35 / (pre_energy + 1e-4);
    let sil_end = 256.min(n);
    let inv_sil = if sil_end > WARMUP {
        4.0 / ((sil_end - WARMUP) as f32)
    } else {
        0.0
    };

    let mut quiet_stim_sq = 0.0f32;
    let mut quiet_tgt_sq = 0.0f32;
    for t in WARMUP..n {
        let sx = stimulus[t].abs();
        if (0.005..0.12).contains(&sx) {
            quiet_stim_sq += stimulus[t] * stimulus[t];
            quiet_tgt_sq += target[t] * target[t];
        }
    }
    let quiet_gain = if quiet_stim_sq > 1e-5 {
        (quiet_tgt_sq / quiet_stim_sq).sqrt()
    } else {
        1.0
    };
    let pre_drive = quiet_gain.clamp(1.0, 6.0);

    let mut eng = NamA2LiteEngine::zeroed();
    eng.loaded = true;
    eng.active_channels = C as u8;
    eng.active_layers = L as u8;
    eng.activation = NamActivation::Tanh as u8;
    eng.sample_rate = sample_rate.max(8_000);
    eng.input_gain = pre_drive;
    eng.output_gain = 1.0;
    eng.head_scale = 1.0;
    eng.head_bias = 0.0;
    eng.rechannel_w[..C].copy_from_slice(&[0.85, -0.60, 0.45, -0.32]);
    for (li, &d) in DILS.iter().enumerate() {
        let lay = &mut eng.layers[li];
        lay.dilation = d as u16;
        for c in 0..C {
            lay.conv_w[c][2][c] = 0.42;
            lay.conv_w[c][1][(c + 1) % C] = 0.14;
            lay.conv_w[c][0][(c + 2) % C] = -0.09;
            lay.input_mixin_w[c] = if (c & 1) == 0 { 0.18 } else { -0.14 };
            if li + 1 < L {
                lay.res_w[c][c] = 0.28;
            }
            lay.head_w[c] = if (c & 1) == 0 { 0.24 } else { -0.18 };
        }
    }

    #[derive(Clone, Copy)]
    struct Adam {
        m: f32,
        v: f32,
    }
    const PER_L: usize = C * 3 * C + C + C + C * C + C + C; // 80
    const N_PARAMS: usize = C + 1 + L * PER_L; // 485
    let mut adam = vec![Adam { m: 0.0, v: 0.0 }; N_PARAMS];
    let mut grads = vec![0.0f32; N_PARAMS];
    fn pack(e: &NamA2LiteEngine, dst: &mut [f32]) {
        const C: usize = 4;
        const L: usize = 6;
        let mut p = 0usize;
        for c in 0..C {
            dst[p] = e.rechannel_w[c];
            p += 1;
        }
        dst[p] = e.head_bias;
        p += 1;
        for l in 0..L {
            let lay = &e.layers[l];
            for oc in 0..C {
                for tap in 0..3 {
                    for ic in 0..C {
                        dst[p] = lay.conv_w[oc][tap][ic];
                        p += 1;
                    }
                }
            }
            for oc in 0..C {
                dst[p] = lay.conv_b[oc];
                p += 1;
            }
            for oc in 0..C {
                dst[p] = lay.input_mixin_w[oc];
                p += 1;
            }
            for oc in 0..C {
                for ic in 0..C {
                    dst[p] = lay.res_w[oc][ic];
                    p += 1;
                }
            }
            for oc in 0..C {
                dst[p] = lay.res_b[oc];
                p += 1;
            }
            for oc in 0..C {
                dst[p] = lay.head_w[oc];
                p += 1;
            }
        }
    }
    fn unpack(e: &mut NamA2LiteEngine, vals: &[f32]) {
        const C: usize = 4;
        const L: usize = 6;
        let mut p = 0usize;
        for c in 0..C {
            e.rechannel_w[c] = vals[p].clamp(-12.0, 12.0);
            p += 1;
        }
        e.head_bias = vals[p].clamp(-4.0, 4.0);
        p += 1;
        for l in 0..L {
            let lay = &mut e.layers[l];
            for oc in 0..C {
                for tap in 0..3 {
                    for ic in 0..C {
                        lay.conv_w[oc][tap][ic] = vals[p].clamp(-12.0, 12.0);
                        p += 1;
                    }
                }
            }
            for oc in 0..C {
                lay.conv_b[oc] = vals[p].clamp(-8.0, 8.0);
                p += 1;
            }
            for oc in 0..C {
                lay.input_mixin_w[oc] = vals[p].clamp(-8.0, 8.0);
                p += 1;
            }
            for oc in 0..C {
                for ic in 0..C {
                    lay.res_w[oc][ic] = if l + 1 < L { vals[p].clamp(-3.0, 3.0) } else { 0.0 };
                    p += 1;
                }
            }
            for oc in 0..C {
                lay.res_b[oc] = if l + 1 < L { vals[p].clamp(-4.0, 4.0) } else { 0.0 };
                p += 1;
            }
            for oc in 0..C {
                lay.head_w[oc] = vals[p].clamp(-12.0, 12.0);
                p += 1;
            }
        }
    }

    let mut cur_s = vec![[[0.0f32; C]; L]; n];
    let mut act_s = vec![[[0.0f32; C]; L]; n];
    let mut d_cur = vec![[[0.0f32; C]; L]; n];
    let mut y_pred = vec![0.0f32; n];
    let mut params = vec![0.0f32; N_PARAMS];
    pack(&eng, &mut params);
    let mut best_params = params.clone();
    let mut best_loss = f32::INFINITY;

    let epochs = if cfg!(debug_assertions) { 120usize } else { 200usize };
    let mut b1_pow = 1.0f32;
    let mut b2_pow = 1.0f32;

    for ep in 0..epochs {
        grads.fill(0.0);
        for row in &mut d_cur {
            *row = [[0.0; C]; L];
        }

        for t in 0..n {
            let x = (stimulus[t] * eng.input_gain).clamp(-16.0, 16.0);
            let mut cur = [0.0f32; C];
            for c in 0..C {
                cur[c] = x * eng.rechannel_w[c];
            }
            let mut skip = eng.head_bias;
            for (l_idx, &d) in DILS.iter().enumerate() {
                cur_s[t][l_idx] = cur;
                let lay = &eng.layers[l_idx];
                let r1 = if t >= d { cur_s[t - d][l_idx] } else { [0.0; C] };
                let r0 = if t >= 2 * d { cur_s[t - 2 * d][l_idx] } else { [0.0; C] };
                let mut act = [0.0f32; C];
                for oc in 0..C {
                    let mut s = lay.conv_b[oc] + lay.input_mixin_w[oc] * x;
                    for ic in 0..C {
                        s += r0[ic] * lay.conv_w[oc][0][ic]
                            + r1[ic] * lay.conv_w[oc][1][ic]
                            + cur[ic] * lay.conv_w[oc][2][ic];
                    }
                    let a = s.tanh();
                    act[oc] = a;
                    skip += lay.head_w[oc] * a;
                }
                act_s[t][l_idx] = act;
                if l_idx + 1 < L {
                    let mut next = cur;
                    for oc in 0..C {
                        let mut r = lay.res_b[oc];
                        for ic in 0..C {
                            r += lay.res_w[oc][ic] * act[ic];
                        }
                        next[oc] = (next[oc] + r).clamp(-16.0, 16.0);
                    }
                    cur = next;
                }
            }
            y_pred[t] = skip;
        }

        let mut ep_err_sq = 0.0f32;
        for t in WARMUP..n {
            let e = y_pred[t] - target[t];
            ep_err_sq += e * e;
        }
        let cur_loss = ep_err_sq * inv_denom;
        if cur_loss.is_finite() && cur_loss < best_loss {
            best_loss = cur_loss;
            best_params.copy_from_slice(&params);
        }

        let mut d_eng = NamA2LiteEngine::zeroed();
        for t in (0..n).rev() {
            let x = (stimulus[t] * eng.input_gain).clamp(-16.0, 16.0);
            let mut d_y = 0.0f32;
            if t >= WARMUP {
                d_y += 2.0 * (y_pred[t] - target[t]) * inv_denom;
                if t < sil_end {
                    d_y += 2.0 * (y_pred[t] - target[t]) * inv_sil;
                }
                if t > WARMUP {
                    let ep_t = (y_pred[t] - 0.85 * y_pred[t - 1]) - tgt_pre[t];
                    d_y += 2.0 * ep_t * inv_pre_denom;
                }
                if t + 1 < n && t + 1 > WARMUP {
                    let ep_next = (y_pred[t + 1] - 0.85 * y_pred[t]) - tgt_pre[t + 1];
                    d_y += -1.7 * ep_next * inv_pre_denom;
                }
            }
            d_eng.head_bias += d_y;
            let mut d_next = [0.0f32; C];

            for l_idx in (0..L).rev() {
                let lay = &eng.layers[l_idx];
                let act = &act_s[t][l_idx];
                let cur = &cur_s[t][l_idx];
                let d_lay = &mut d_eng.layers[l_idx];
                let d = DILS[l_idx];

                let mut d_act = [0.0f32; C];
                for c in 0..C {
                    d_lay.head_w[c] += d_y * act[c];
                    d_act[c] = d_y * lay.head_w[c];
                }
                if l_idx + 1 < L {
                    for c in 0..C {
                        d_cur[t][l_idx][c] += d_next[c];
                        d_lay.res_b[c] += d_next[c];
                    }
                    for oc in 0..C {
                        let dn = d_next[oc];
                        if dn != 0.0 {
                            for ic in 0..C {
                                d_lay.res_w[oc][ic] += dn * act[ic];
                                d_act[ic] += dn * lay.res_w[oc][ic];
                            }
                        }
                    }
                }
                let mut d_pre = [0.0f32; C];
                for oc in 0..C {
                    let a = act[oc];
                    d_pre[oc] = d_act[oc] * (1.0 - a * a);
                    d_lay.conv_b[oc] += d_pre[oc];
                    d_lay.input_mixin_w[oc] += d_pre[oc] * x;
                }

                for tap in 0..3 {
                    let lag = (2 - tap) * d;
                    if t >= lag {
                        let src_t = t - lag;
                        let src_vec = if lag == 0 { cur } else { &cur_s[src_t][l_idx] };
                        for oc in 0..C {
                            let dp = d_pre[oc];
                            for ic in 0..C {
                                d_lay.conv_w[oc][tap][ic] += dp * src_vec[ic];
                                d_cur[src_t][l_idx][ic] += dp * lay.conv_w[oc][tap][ic];
                            }
                        }
                    }
                }
                d_next = d_cur[t][l_idx];
            }
            for c in 0..C {
                d_eng.rechannel_w[c] += d_next[c] * x;
            }
        }

        pack(&d_eng, &mut grads);
        for i in 0..N_PARAMS {
            grads[i] += 2e-4 * params[i];
        }
        let grad_norm_sq: f32 = grads.iter().map(|&g| g * g).sum();
        let grad_scale = if grad_norm_sq > 25.0 { 5.0 / grad_norm_sq.sqrt() } else { 1.0 };

        b1_pow *= 0.9;
        b2_pow *= 0.999;
        let prog = (ep as f32) / (epochs as f32);
        let cosine = 0.5 * (1.0 + (std::f32::consts::PI * prog).cos());
        let lr = 0.002 + (0.035 - 0.002) * cosine;
        for i in 0..N_PARAMS {
            let g = grads[i] * grad_scale;
            if !g.is_finite() {
                continue;
            }
            adam[i].m = 0.9 * adam[i].m + 0.1 * g;
            adam[i].v = 0.999 * adam[i].v + 0.001 * g * g;
            let m_hat = adam[i].m / (1.0 - b1_pow);
            let v_hat = adam[i].v / (1.0 - b2_pow);
            params[i] -= lr * m_hat / (v_hat.sqrt() + 1e-6);
        }
        unpack(&mut eng, &params);
    }

    unpack(&mut eng, &best_params);
    let val_esr = measure_opnm_esr(&eng, val_stim, val_target_raw, WARMUP);
    (eng, val_esr)
}

fn compile_fallback_fixture(
    src_channels: usize,
    src_layers: usize,
    weights: &[f32],
    head_scale: f32,
    loudness_db: f32,
    sample_rate: u32,
) -> NamA2LiteEngine {
    let mut sq_sum = 0.0f64;
    let mut signed_sum = 0.0f64;
    let mut pos_energy = 0.0f64;
    let mut neg_energy = 0.0f64;
    for (i, &w) in weights.iter().enumerate() {
        let wf = w as f64;
        sq_sum += wf * wf;
        signed_sum += wf;
        if (i & 1) == 0 {
            pos_energy += wf.abs();
        } else {
            neg_energy += wf.abs();
        }
    }
    let w_rms = (sq_sum / weights.len().max(1) as f64).sqrt().clamp(0.05, 4.0) as f32;
    let asym = ((signed_sum / weights.len().max(1) as f64) * 0.25).clamp(-0.22, 0.22) as f32;

    let active_channels = src_channels.clamp(2, NAM_MAX_CHANNELS);
    let active_layers = src_layers.clamp(2, NAM_MAX_LAYERS);

    let mut eng = NamA2LiteEngine::zeroed();
    eng.loaded = true;
    eng.active_channels = active_channels as u8;
    eng.active_layers = active_layers as u8;
    eng.activation = NamActivation::Tanh as u8;
    eng.sample_rate = sample_rate.max(8_000);
    eng.input_gain = (1.1 + w_rms * 1.2).clamp(0.6, 3.0);
    eng.output_gain = 1.0;
    eng.head_scale = head_scale.clamp(0.2, 2.0);
    eng.head_bias = asym;

    let stride = weights.len().max(1);
    let mut wi = 0usize;
    let mut next_w = |scale: f32| -> f32 {
        let w = weights[wi % stride];
        wi += 1;
        (w / w_rms).clamp(-2.5, 2.5) * scale
    };

    for c in 0..active_channels {
        eng.rechannel_w[c] = next_w(0.75);
    }

    let dils = [1u16, 2, 4, 8, 16, 32];
    let inv_ch = 1.0 / (active_channels as f32);
    let tilt = ((pos_energy - neg_energy) / (pos_energy + neg_energy + 1e-6)) as f32;
    for l_idx in 0..NAM_MAX_LAYERS {
        let l = &mut eng.layers[l_idx];
        l.dilation = dils[l_idx];
        for c in 0..active_channels {
            for tap in 0..3 {
                let tap_scale = match tap {
                    2 => 0.72 * inv_ch,
                    1 => 0.25 * inv_ch,
                    _ => 0.12 * inv_ch,
                };
                for in_c in 0..active_channels {
                    l.conv_w[c][tap][in_c] = next_w(tap_scale);
                }
            }
            l.conv_b[c] = next_w(0.08);
            l.input_mixin_w[c] = next_w(0.12);
            for in_c in 0..active_channels {
                l.res_w[c][in_c] = next_w(if c == in_c { 0.45 } else { 0.12 * inv_ch });
            }
            let sign = if (c & 1) == 0 { 1.0 + tilt * 0.25 } else { 1.0 - tilt * 0.25 };
            l.head_w[c] = 0.55 * sign;
        }
    }

    let mut cal_eng = NamA2LiteEngine::zeroed();
    let mut tmp_buf = [0u8; OPNM_WIRE_LEN];
    eng.encode_opnm(&mut tmp_buf);
    if cal_eng.decode_opnm(&tmp_buf).is_ok() {
        let mut test_sig = [0.0f32; 256];
        for (i, s) in test_sig.iter_mut().enumerate() {
            *s = 0.35 * ((i as f32 * 0.045).sin());
        }
        cal_eng.process_block(&mut test_sig, 0.0, 0.0);
        let rms_out = (test_sig.iter().map(|x| x * x).sum::<f32>() / 256.0).sqrt().max(0.02);
        let target_rms = (0.25 * (1.0 + (loudness_db + 18.0) * 0.02)).clamp(0.12, 0.45);
        eng.output_gain = (target_rms / rms_out).clamp(0.25, 4.0);
    }
    eng
}

/// Parses a `.nam` JSON file (WaveNet / LSTM / A2 SlimmableContainer), `.namb` binary, or `OPNM` binary
/// and compiles an `OPNM` v3 (`A2-Lite`, `7680` B) or `OPNM` v2 (`WaveNet`, `<= 6L`) model (`<= IMPORT_PAYLOAD_MAX`).
pub fn prepare_nam_a2_lite(bytes: &[u8]) -> Result<(Vec<u8>, NamA2Summary), String> {
    if bytes.starts_with(&OPNM_MAGIC) {
        let mut eng = NamA2LiteEngine::zeroed();
        eng.decode_opnm(bytes)?;
        let mut out = vec![0u8; OPNM_WIRE_LEN];
        let arr: &mut [u8; OPNM_WIRE_LEN] = out.as_mut_slice().try_into().unwrap();
        eng.encode_opnm(arr);
        let summary = NamA2Summary {
            architecture: if eng.is_a2_lite {
                "OPNM v3 A2-Lite".to_string()
            } else {
                "OPNM v2 WaveNet".to_string()
            },
            sample_rate: eng.sample_rate,
            channels: eng.active_channels,
            layers: eng.active_layers,
            source_weights: if eng.is_a2_lite { A2_LITE_WEIGHT_COUNT } else { 0 },
            estimated_cpu_pct: eng.estimated_cpu_pct(),
            payload_bytes: OPNM_WIRE_LEN,
            mode: "OPNM-Direct".to_string(),
            esr: 0.0,
        };
        return Ok((out, summary));
    }

    if bytes.len() >= 84 && u32::from_le_bytes(bytes[0..4].try_into().unwrap()) == 0x4E41_4D42 {
        let mut out = vec![0u8; OPNM_WIRE_LEN];
        let summary = match parse_namb_a2(bytes)? {
            ParsedNambA2::Lite(eng, sample_rate) => {
                let arr: &mut [u8; OPNM_WIRE_LEN] = out.as_mut_slice().try_into().unwrap();
                eng.encode_opnm(arr);
                NamA2Summary {
                    architecture: "A2-Lite NAMB (WaveNet 3ch x 23L)".to_string(),
                    sample_rate,
                    channels: eng.active_channels,
                    layers: eng.active_layers,
                    source_weights: A2_LITE_WEIGHT_COUNT,
                    estimated_cpu_pct: eng.estimated_cpu_pct(),
                    payload_bytes: out.len(),
                    mode: "Exact-NAMB-A2Lite".to_string(),
                    esr: 0.0,
                }
            }
            ParsedNambA2::Full(mut full, sample_rate, in_dbu, out_dbu, loud_db) => {
                let (eng, esr) = distill_a2_full(&mut full, sample_rate, in_dbu, out_dbu, loud_db);
                let arr: &mut [u8; OPNM_WIRE_LEN] = out.as_mut_slice().try_into().unwrap();
                eng.encode_opnm(arr);
                NamA2Summary {
                    architecture: "A2-Full NAMB (WaveNet 8ch x 23L)".to_string(),
                    sample_rate,
                    channels: eng.active_channels,
                    layers: eng.active_layers,
                    source_weights: A2_FULL_WEIGHT_COUNT,
                    estimated_cpu_pct: eng.estimated_cpu_pct(),
                    payload_bytes: out.len(),
                    mode: "Distilled-A2Full".to_string(),
                    esr,
                }
            }
        };
        return Ok((out, summary));
    }

    let top: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| format!("invalid .nam JSON: {e}"))?;
    let container = top
        .get("architecture")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if container.eq_ignore_ascii_case("Sequential") {
        let mut flat = Vec::new();
        let resolved_sr = flatten_sequential_stages(&top, None, None, &mut flat)?;
        validate_sequential_channel_links(&flat)?;
        if flat.len() == 1 {
            let single_bytes = serde_json::to_vec(&flat[0])
                .map_err(|e| format!("Sequential serialize error: {e}"))?;
            return prepare_nam_a2_lite(&single_bytes);
        }
        let sample_rate = resolved_sr.unwrap_or(48_000.0).round().max(8_000.0) as u32;
        let meta_obj = top.get("metadata").filter(|m| !m.is_null());
        let meta_loudness = meta_obj.and_then(|m| m.get("loudness")).and_then(|v| v.as_f64()).map(|v| v as f32);
        let meta_in_dbu = meta_obj.and_then(|m| m.get("input_level_dbu")).and_then(|v| v.as_f64()).map(|v| v as f32);
        let meta_out_dbu = meta_obj.and_then(|m| m.get("output_level_dbu")).and_then(|v| v.as_f64()).map(|v| v as f32);
        let (eng, esr) = distill_sequential_stages(&flat, sample_rate, meta_in_dbu, meta_out_dbu, meta_loudness)?;
        let mut out = vec![0u8; OPNM_WIRE_LEN];
        let arr: &mut [u8; OPNM_WIRE_LEN] = out.as_mut_slice().try_into().unwrap();
        eng.encode_opnm(arr);
        let total_weights: usize = flat
            .iter()
            .filter_map(|s| s.get("weights").and_then(|w| w.as_array()).map(|a| a.len()))
            .sum();
        let summary = NamA2Summary {
            architecture: format!("Sequential ({} Stages)", flat.len()),
            sample_rate,
            channels: eng.active_channels,
            layers: eng.active_layers,
            source_weights: total_weights,
            estimated_cpu_pct: eng.estimated_cpu_pct(),
            payload_bytes: out.len(),
            mode: "Distilled-Sequential".to_string(),
            esr,
        };
        return Ok((out, summary));
    }
    let root = resolve_nam_model(&top).ok_or_else(|| {
        format!("no usable weights found in .nam model (architecture '{container}')")
    })?;
    let sample_rate_hint = top.get("sample_rate").and_then(|v| v.as_u64());
    let root = &root;
    let leaf_arch = root
        .get("architecture")
        .and_then(|v| v.as_str())
        .unwrap_or("WaveNet")
        .to_string();
    let mut arch = leaf_arch.clone();
    if matches!(container.as_str(), "SlimmableContainer" | "SlimmableWaveNet") {
        arch = format!("A2 Slimmable ({arch})");
    }
    let sample_rate = root
        .get("sample_rate")
        .and_then(|v| v.as_f64())
        .or_else(|| top.get("sample_rate").and_then(|v| v.as_f64()))
        .or(sample_rate_hint.map(|x| x as f64))
        .unwrap_or(48_000.0)
        .round()
        .max(8_000.0) as u32;
    let weights = parse_strict_weights(root)?;

    let cfg = root.get("config");
    if let Some(hs_val) = cfg.and_then(|c| c.get("head_scale")) {
        let hs = hs_val
            .as_f64()
            .ok_or_else(|| "non-numeric config.head_scale in .nam model".to_string())? as f32;
        if !hs.is_finite() || hs == 0.0 {
            return Err("config.head_scale must be finite and non-zero".to_string());
        }
    }
    if weights.len() == A2_LITE_WEIGHT_COUNT
        && (!weights[A2_LITE_WEIGHT_COUNT - 1].is_finite() || weights[A2_LITE_WEIGHT_COUNT - 1] == 0.0)
    {
        return Err("head_scale weight must be finite and non-zero".to_string());
    }
    let src_layers = cfg
        .and_then(|c| c.get("layers"))
        .and_then(|v| v.as_array())
        .map(|a| {
            let dlen: usize = a
                .iter()
                .filter_map(|la| la.get("dilations").and_then(|d| d.as_array()).map(|v| v.len()))
                .sum();
            dlen.max(a.len())
        })
        .unwrap_or(2);
    let src_channels = cfg
        .and_then(|c| c.get("layers"))
        .and_then(|v| v.get(0))
        .and_then(|l| l.get("channels"))
        .and_then(|v| v.as_u64())
        .unwrap_or(8) as usize;
    let head_scale = cfg
        .and_then(|c| c.get("head_scale"))
        .and_then(|v| v.as_f64())
        .unwrap_or(1.0) as f32;
    let meta_obj = root.get("metadata").filter(|m| !m.is_null()).or_else(|| top.get("metadata"));
    let meta_loudness = meta_obj
        .and_then(|m| m.get("loudness"))
        .and_then(|v| v.as_f64())
        .map(|v| v as f32);
    let meta_in_dbu = meta_obj
        .and_then(|m| m.get("input_level_dbu"))
        .and_then(|v| v.as_f64())
        .map(|v| v as f32);
    let meta_out_dbu = meta_obj
        .and_then(|m| m.get("output_level_dbu"))
        .and_then(|v| v.as_f64())
        .map(|v| v as f32);
    let loudness_db = meta_loudness.unwrap_or(-18.0);

    let stim_len = if cfg!(debug_assertions) { 3072 } else { 6144 };
    let val_len = if cfg!(debug_assertions) { 1024 } else { 2048 };
    let (eng, mode, esr) = if leaf_arch.eq_ignore_ascii_case("LSTM") {
        let stim = generate_distill_stimulus(stim_len);
        let val_stim = generate_validation_stimulus(val_len);
        if let (Some(target), Some(val_target)) = (
            eval_ref_lstm(root, &weights, &stim),
            eval_ref_lstm(root, &weights, &val_stim),
        ) {
            let (e, esr) = distill_wavenet_adam(&stim, &target, &val_stim, &val_target, sample_rate);
            (e, "Distilled-LSTM".to_string(), esr)
        } else if weights.len() >= 1024 {
            return Err(format!(
                "Unsupported .nam {leaf_arch} layout ({} weights): config/weight mismatch",
                weights.len()
            ));
        } else {
            (
                compile_fallback_fixture(src_channels, src_layers, &weights, head_scale, loudness_db, sample_rate),
                "Fallback-Fixture".to_string(),
                1.0,
            )
        }
    } else if leaf_arch.eq_ignore_ascii_case("WaveNet") || leaf_arch.is_empty() {
        match parse_ref_wavenet(root, &weights) {
            Ok(ref_net) => {
                if is_exact_a2_lite_net(&ref_net, &weights) {
                    let (in_g, out_g) = compute_a2_gains(meta_in_dbu, meta_out_dbu, meta_loudness);
                    let hd = ref_net.arrays[0].head_rechannel.dilation.clamp(1, 8) as u8;
                    let mut exact = NamA2LiteEngine::zeroed();
                    exact.load_a2_lite_raw_weights_dilated(
                        &weights,
                        sample_rate,
                        in_g,
                        out_g,
                        meta_in_dbu,
                        meta_out_dbu,
                        meta_loudness,
                        hd,
                    )?;
                    (exact, "Exact-A2Lite".to_string(), 0.0)
                } else if is_exact_a2_full_net(&ref_net, &weights) {
                    let hd = ref_net.arrays[0].head_rechannel.dilation;
                    let mut full = A2FullEngine::from_raw_weights(&weights, sample_rate, hd)?;
                    let (e, esr) = distill_a2_full(&mut full, sample_rate, meta_in_dbu, meta_out_dbu, meta_loudness);
                    (e, "Distilled-A2Full".to_string(), esr)
                } else {
                    let val_stim = generate_validation_stimulus(val_len);
                    let val_target = eval_ref_wavenet(&ref_net, &val_stim);
                    if let Some(direct) = direct_map_wavenet(&ref_net, sample_rate) {
                        let warmup = ref_net.receptive_field().clamp(32, 256);
                        let esr = measure_opnm_esr(&direct, &val_stim, &val_target, warmup);
                        (direct, "Exact-WaveNet".to_string(), esr)
                    } else {
                        let stim = generate_distill_stimulus(stim_len);
                        let target = eval_ref_wavenet(&ref_net, &stim);
                        let (e, esr) = distill_wavenet_adam(&stim, &target, &val_stim, &val_target, sample_rate);
                        (e, "Distilled-WaveNet".to_string(), esr)
                    }
                }
            }
            Err(reason) if weights.len() >= 1024 => {
                return Err(format!(
                    "Unsupported .nam {leaf_arch} layout ({} weights): {reason}",
                    weights.len()
                ));
            }
            Err(_) => (
                compile_fallback_fixture(src_channels, src_layers, &weights, head_scale, loudness_db, sample_rate),
                "Fallback-Fixture".to_string(),
                1.0,
            ),
        }
    } else if weights.len() >= 1024 {
        return Err(format!(
            "Unsupported .nam architecture '{leaf_arch}' ({} weights)",
            weights.len()
        ));
    } else {
        (
            compile_fallback_fixture(src_channels, src_layers, &weights, head_scale, loudness_db, sample_rate),
            "Fallback-Fixture".to_string(),
            1.0,
        )
    };

    let mut out = vec![0u8; OPNM_WIRE_LEN];
    let arr: &mut [u8; OPNM_WIRE_LEN] = out.as_mut_slice().try_into().unwrap();
    eng.encode_opnm(arr);

    let summary = NamA2Summary {
        architecture: arch,
        sample_rate,
        channels: eng.active_channels,
        layers: eng.active_layers,
        source_weights: weights.len(),
        estimated_cpu_pct: eng.estimated_cpu_pct(),
        payload_bytes: out.len(),
        mode,
        esr,
    };
    Ok((out, summary))
}

/// Strictly validates whether a `.nam` file matches the A2-Lite hardware fast-path (`#301` / `#315`).
pub fn validate_a2_lite_nam(bytes: &[u8]) -> Result<(), String> {
    let top: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| format!("invalid .nam JSON: {e}"))?;
    let root = resolve_nam_model(&top).ok_or_else(|| "no usable submodel in .nam".to_string())?;
    let arch = root.get("architecture").and_then(|v| v.as_str()).unwrap_or("");
    if !arch.eq_ignore_ascii_case("WaveNet") {
        return Err(format!("expected WaveNet architecture, got '{arch}'"));
    }
    let weights = parse_strict_weights(&root)?;
    let cfg = root.get("config").ok_or("missing WaveNet config")?;
    if let Some(hs_val) = cfg.get("head_scale") {
        let hs = hs_val
            .as_f64()
            .ok_or_else(|| "non-numeric config.head_scale".to_string())? as f32;
        if !hs.is_finite() || hs == 0.0 {
            return Err("head_scale must be finite and non-zero".to_string());
        }
    }
    let net = parse_ref_wavenet(&root, &weights)?;
    if net.arrays.len() != 1 || net.condition_dsp.is_some() {
        return Err("A2-Lite fast-path requires single unconditioned layer array".to_string());
    }
    let arr = &net.arrays[0];
    if arr.condition_size != 1 {
        return Err(format!(
            "conditioned WaveNet rejected (condition_size={})",
            arr.condition_size
        ));
    }
    if arr.layers.iter().any(|l| l.gating_mode != RefGatingMode::None) {
        return Err("gated WaveNet activation rejected from A2-Lite fast-path".to_string());
    }
    if !is_exact_a2_lite_net(&net, &weights) {
        return Err("WaveNet shape or weight count does not match A2-Lite (3ch x 23L)".to_string());
    }
    if net.head_scale == 0.0 || !net.head_scale.is_finite() {
        return Err("head_scale must be finite and non-zero".to_string());
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct CabNamSummary {
    pub architecture: String,
    pub sample_rate: u32,
    pub out_channels: u8,
    pub taps: usize,
    pub is_opnm: bool,
}

/// Compiles a `.nam` file (`Linear` 1->1 / 1->2 stereo, or nonlinear A2-Lite `WaveNet`/`SlimmableContainer`)
/// or raw `OPNM` binary into a `CMD_UPLOAD_CAB` payload at `target_rate`.
pub fn prepare_cab_nam(bytes: &[u8], target_rate: u32) -> Result<(Vec<u8>, CabNamSummary), String> {
    if bytes.starts_with(&opengp150_core::nam::OPNM_MAGIC) {
        let mut eng = NamA2LiteEngine::zeroed();
        eng.decode_opnm(bytes)?;
        let mut out = vec![0u8; OPNM_WIRE_LEN];
        let arr: &mut [u8; OPNM_WIRE_LEN] = out.as_mut_slice().try_into().unwrap();
        eng.encode_opnm(arr);
        let summary = CabNamSummary {
            architecture: "OPNM A2-Lite Cab".to_string(),
            sample_rate: eng.sample_rate,
            out_channels: 1,
            taps: 0,
            is_opnm: true,
        };
        return Ok((out, summary));
    }

    let top: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| format!("invalid .nam JSON: {e}"))?;
    let top = if top
        .get("architecture")
        .and_then(|v| v.as_str())
        .is_some_and(|a| a.eq_ignore_ascii_case("Sequential"))
    {
        let mut flat = Vec::new();
        let resolved_sr = flatten_sequential_stages(&top, None, None, &mut flat)?;
        validate_sequential_channel_links(&flat)?;
        if flat
            .iter()
            .all(|s| s.get("architecture").and_then(|v| v.as_str()).is_some_and(|a| a.eq_ignore_ascii_case("Linear")))
        {
            convolve_linear_stages_f64(&flat, resolved_sr.unwrap_or(target_rate as f64).round() as u32)?
        } else {
            top
        }
    } else {
        top
    };
    let arch = top.get("architecture").and_then(|v| v.as_str()).unwrap_or("");
    if arch.eq_ignore_ascii_case("Linear") {
        let cfg = top.get("config").ok_or("missing Linear .nam config")?;
        let rf = cfg
            .get("receptive_field")
            .and_then(|v| v.as_u64())
            .ok_or("Linear .nam missing receptive_field")? as usize;
        if rf == 0 || rf > 65_536 {
            return Err(format!("invalid Linear receptive_field {rf}"));
        }
        let bias = cfg.get("bias").and_then(|v| v.as_bool()).unwrap_or(false);
        let in_ch = cfg.get("in_channels").and_then(|v| v.as_u64()).unwrap_or(1) as usize;
        let out_ch = cfg.get("out_channels").and_then(|v| v.as_u64()).unwrap_or(1) as usize;
        if in_ch != 1 || !(1..=2).contains(&out_ch) {
            return Err(format!(
                "unsupported Linear .nam channels ({in_ch} -> {out_ch}); expected 1->1 or 1->2"
            ));
        }
        let weights = parse_strict_weights(&top)?;
        let expected = out_ch * rf + if bias { out_ch } else { 0 };
        if weights.len() != expected {
            return Err(format!(
                "Linear .nam weight count mismatch: expected {expected}, got {}",
                weights.len()
            ));
        }
        let src_rate = top
            .get("sample_rate")
            .and_then(|v| v.as_f64())
            .unwrap_or(target_rate as f64)
            .round()
            .clamp(8_000.0, 192_000.0) as u32;
        let out_dbu = top
            .get("metadata")
            .and_then(|m| m.get("output_level_dbu"))
            .and_then(|v| v.as_f64());
        let cal_gain = out_dbu.map(|dbu| 10.0f64.powf(-dbu / 20.0)).unwrap_or(1.0);

        // NAM Linear Conv1d kernel layout: weights[oc * rf + k], where k=rf-1 is lag 0.
        let extract_ir = |oc: usize| -> Vec<f64> {
            let base = oc * rf;
            let raw: Vec<f64> = (0..rf)
                .map(|i| weights[base + (rf - 1 - i)] as f64 * cal_gain)
                .collect();
            resample_sinc(&raw, src_rate, target_rate)
        };

        let ir_l = extract_ir(0);
        if out_ch == 1 {
            let mut taps = vec![0.0f64; 2048];
            let copy_n = ir_l.len().min(2048);
            taps[..copy_n].copy_from_slice(&ir_l[..copy_n]);
            if ir_l.len() > 2048 {
                for i in 0..64 {
                    let w = 0.5 * (1.0 + (std::f64::consts::PI * (i as f64) / 64.0).cos());
                    taps[2048 - 64 + i] *= w;
                }
            }
            let mut out = Vec::with_capacity(IMPORT_PAYLOAD_MAX);
            for s in taps {
                let scaled = (s * 8_388_608.0).round().clamp(-8_388_608.0, 8_388_607.0) as i32;
                out.extend_from_slice(&scaled.to_le_bytes());
            }
            return Ok((
                out,
                CabNamSummary {
                    architecture: "Linear Cab".to_string(),
                    sample_rate: src_rate,
                    out_channels: 1,
                    taps: copy_n,
                    is_opnm: false,
                },
            ));
        }

        let ir_r = extract_ir(1);
        let max_stereo = opengp150_core::CAB_STEREO_IR_TAPS;
        let taps = ir_l.len().max(ir_r.len()).clamp(1, max_stereo);
        let mut out = Vec::with_capacity(16 + taps * 8);
        out.extend_from_slice(&opengp150_core::STIR_MAGIC);
        out.extend_from_slice(&1u16.to_le_bytes()); // flags = 1 (raw linear calibrated FIR)
        out.extend_from_slice(&(taps as u16).to_le_bytes());
        out.extend_from_slice(&target_rate.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        for ch in [&ir_l, &ir_r] {
            for i in 0..taps {
                let v = ch.get(i).copied().unwrap_or(0.0);
                let w = if ch.len() > max_stereo && i >= taps - 32 {
                    0.5 * (1.0 + (std::f64::consts::PI * ((i - (taps - 32)) as f64) / 32.0).cos())
                } else {
                    1.0
                };
                let scaled = (v * w * 8_388_608.0).round().clamp(-8_388_608.0, 8_388_607.0) as i32;
                out.extend_from_slice(&scaled.to_le_bytes());
            }
        }
        return Ok((
            out,
            CabNamSummary {
                architecture: "Linear Stereo Cab".to_string(),
                sample_rate: src_rate,
                out_channels: 2,
                taps,
                is_opnm: false,
            },
        ));
    }

    let (opnm, sum) = prepare_nam_a2_lite(bytes)?;
    Ok((
        opnm,
        CabNamSummary {
            architecture: sum.architecture,
            sample_rate: sum.sample_rate,
            out_channels: 1,
            taps: 0,
            is_opnm: true,
        },
    ))
}

#[derive(Debug, Clone)]
pub struct SequentialRig {
    pub layer_count: usize,
    pub stage0_opnm: Vec<u8>,
    pub stage0_summary: NamA2Summary,
    pub stage0_json: Vec<u8>,
    pub stage1_cab: Vec<u8>,
    pub stage1_summary: CabNamSummary,
    pub stage1_json: Vec<u8>,
}

fn positive_sample_rate(v: &serde_json::Value) -> Option<f64> {
    v.get("sample_rate")
        .and_then(|s| s.as_f64())
        .filter(|&sr| sr.is_finite() && sr > 0.0)
}

fn check_sample_rate_match(resolved: &mut Option<f64>, candidate: Option<f64>) -> Result<(), String> {
    let Some(sr) = candidate else {
        return Ok(());
    };
    if let Some(exp) = *resolved {
        if (exp - sr).abs() > 0.5 {
            return Err(format!(
                "SequentialModel: submodel sample rate mismatch (expected {exp}, got {sr})"
            ));
        }
    } else {
        *resolved = Some(sr);
    }
    Ok(())
}

fn flatten_sequential_stages(
    val: &serde_json::Value,
    parent_ver: Option<&serde_json::Value>,
    parent_sr: Option<f64>,
    out: &mut Vec<serde_json::Value>,
) -> Result<Option<f64>, String> {
    if val
        .get("weights")
        .and_then(|w| w.as_array())
        .is_some_and(|a| !a.is_empty())
    {
        return Err(
            "Sequential: top-level weights must be empty; weights belong to the child models"
                .to_string(),
        );
    }
    let mut resolved_sr = parent_sr;
    check_sample_rate_match(&mut resolved_sr, positive_sample_rate(val))?;

    let cfg = val.get("config").ok_or("Sequential .nam missing config")?;
    let stages = cfg
        .get("models")
        .or_else(|| cfg.get("layers"))
        .and_then(|v| v.as_array())
        .ok_or("Sequential .nam missing config.models/layers array")?;
    if stages.is_empty() {
        return Err("Sequential: 'models' must be a non-empty array".to_string());
    }

    let cur_ver = val.get("version").or(parent_ver);
    let cur_meta = val.get("metadata").filter(|m| m.is_object());

    for child in stages {
        let obj_map = child
            .as_object()
            .ok_or("Sequential: each child model must be a JSON object")?;
        if !obj_map.contains_key("architecture") || !obj_map.contains_key("config") {
            return Err(
                "Sequential: each child must specify architecture and config".to_string(),
            );
        }
        let child_arch = child.get("architecture").and_then(|v| v.as_str()).unwrap_or("");
        if child_arch.eq_ignore_ascii_case("Sequential") {
            resolved_sr = flatten_sequential_stages(child, cur_ver, resolved_sr, out)?;
        } else {
            check_sample_rate_match(&mut resolved_sr, positive_sample_rate(child))?;
            let mut leaf = child.clone();
            if leaf.get("version").is_none()
                && let Some(ver) = cur_ver
            {
                leaf["version"] = ver.clone();
            }
            if positive_sample_rate(&leaf).is_none()
                && let Some(sr) = resolved_sr
            {
                leaf["sample_rate"] = serde_json::json!(sr);
            }
            // Metadata isolation (`sequential.cpp`): never leak container output_level_dbu into Linear cabs.
            if !child_arch.eq_ignore_ascii_case("Linear")
                && let Some(pm) = cur_meta.and_then(|m| m.as_object())
            {
                if leaf.get("metadata").is_none_or(|m| m.is_null()) {
                    leaf["metadata"] = serde_json::Value::Object(serde_json::Map::new());
                }
                if let Some(cm) = leaf.get_mut("metadata").and_then(|m| m.as_object_mut()) {
                    for (k, v) in pm {
                        if cm.get(k).is_none_or(|c| c.is_null()) {
                            cm.insert(k.clone(), v.clone());
                        }
                    }
                }
            }
            out.push(leaf);
        }
    }
    Ok(resolved_sr)
}

fn stage_channel_shape(stage: &serde_json::Value) -> Result<(usize, usize), String> {
    let arch = stage.get("architecture").and_then(|v| v.as_str()).unwrap_or("");
    if arch.eq_ignore_ascii_case("Linear") {
        let cfg = stage.get("config").ok_or("missing Linear config")?;
        let in_ch = cfg.get("in_channels").and_then(|v| v.as_u64()).unwrap_or(1) as usize;
        let out_ch = cfg.get("out_channels").and_then(|v| v.as_u64()).unwrap_or(1) as usize;
        if in_ch == 0 || out_ch == 0 {
            return Err("Linear stage channel count must be >= 1".to_string());
        }
        return Ok((in_ch, out_ch));
    }
    let resolved = resolve_nam_model(stage).unwrap_or_else(|| stage.clone());
    let cfg = resolved.get("config");
    let in_ch = cfg
        .and_then(|c| c.get("in_channels").or_else(|| c.get("input_size")))
        .and_then(|v| v.as_u64())
        .or_else(|| {
            cfg.and_then(|c| c.get("layers"))
                .and_then(|l| l.as_array())
                .and_then(|a| a.first())
                .and_then(|l0| l0.get("input_size"))
                .and_then(|v| v.as_u64())
        })
        .unwrap_or(1) as usize;
    let out_ch = cfg
        .and_then(|c| c.get("out_channels"))
        .and_then(|v| v.as_u64())
        .unwrap_or(1) as usize;
    Ok((in_ch.max(1), out_ch.max(1)))
}

fn validate_sequential_channel_links(stages: &[serde_json::Value]) -> Result<Vec<(usize, usize)>, String> {
    let mut shapes = Vec::with_capacity(stages.len());
    for s in stages {
        shapes.push(stage_channel_shape(s)?);
    }
    for i in 1..shapes.len() {
        if shapes[i - 1].1 != shapes[i].0 {
            return Err(format!(
                "SequentialModel: channel mismatch between submodels {} and {} ({} output channels versus {} input channels)",
                i - 1,
                i,
                shapes[i - 1].1,
                shapes[i].0
            ));
        }
    }
    Ok(shapes)
}

struct ParsedLinearFir {
    in_ch: usize,
    out_ch: usize,
    rf: usize,
    // kernel[oc][ic][lag]
    kernel: Vec<Vec<Vec<f64>>>,
    bias: Vec<f64>,
}

fn parse_linear_stage_f64(stage: &serde_json::Value) -> Result<ParsedLinearFir, String> {
    let cfg = stage.get("config").ok_or("missing Linear .nam config")?;
    let rf = cfg
        .get("receptive_field")
        .and_then(|v| v.as_u64())
        .ok_or("Linear .nam missing receptive_field")? as usize;
    if rf == 0 || rf > 65_536 {
        return Err(format!("invalid Linear receptive_field {rf}"));
    }
    let has_bias = cfg.get("bias").and_then(|v| v.as_bool()).unwrap_or(false);
    let in_ch = cfg.get("in_channels").and_then(|v| v.as_u64()).unwrap_or(1) as usize;
    let out_ch = cfg.get("out_channels").and_then(|v| v.as_u64()).unwrap_or(1) as usize;
    if !(1..=2).contains(&in_ch) || !(1..=2).contains(&out_ch) {
        return Err(format!("unsupported Linear .nam channels ({in_ch} -> {out_ch})"));
    }
    let weights = parse_strict_weights(stage)?;
    let expected = out_ch * in_ch * rf + if has_bias { out_ch } else { 0 };
    if weights.len() != expected {
        return Err(format!(
            "Linear .nam weight count mismatch: expected {expected}, got {}",
            weights.len()
        ));
    }
    let cal_gain = stage
        .get("metadata")
        .and_then(|m| m.get("output_level_dbu"))
        .and_then(|v| v.as_f64())
        .map(|dbu| 10.0f64.powf(-dbu / 20.0))
        .unwrap_or(1.0);
    let mut kernel = vec![vec![vec![0.0f64; rf]; in_ch]; out_ch];
    for (oc, out_row) in kernel.iter_mut().enumerate() {
        for (ic, tap_vec) in out_row.iter_mut().enumerate() {
            let base = (oc * in_ch + ic) * rf;
            for (lag, tap) in tap_vec.iter_mut().enumerate() {
                *tap = weights[base + (rf - 1 - lag)] as f64 * cal_gain;
            }
        }
    }
    let bias = (0..out_ch)
        .map(|oc| {
            if has_bias {
                weights[out_ch * in_ch * rf + oc] as f64 * cal_gain
            } else {
                0.0
            }
        })
        .collect();
    Ok(ParsedLinearFir { in_ch, out_ch, rf, kernel, bias })
}

fn convolve_linear_stages_f64(
    stages: &[serde_json::Value],
    fallback_sr: u32,
) -> Result<serde_json::Value, String> {
    if stages.is_empty() {
        return Err("no Linear stages to convolve".to_string());
    }
    let mut acc = parse_linear_stage_f64(&stages[0])?;
    for s in &stages[1..] {
        let nxt = parse_linear_stage_f64(s)?;
        if acc.out_ch != nxt.in_ch {
            return Err(format!(
                "Linear FIR channel mismatch ({} vs {})",
                acc.out_ch, nxt.in_ch
            ));
        }
        let new_rf = (acc.rf + nxt.rf - 1).min(65_536);
        let mut combined = vec![vec![vec![0.0f64; new_rf]; acc.in_ch]; nxt.out_ch];
        let mut new_bias = nxt.bias.clone();
        for (oc, comb_oc) in combined.iter_mut().enumerate() {
            for (mid, acc_mid) in acc.kernel.iter().enumerate() {
                let nxt_om = &nxt.kernel[oc][mid];
                let nxt_sum: f64 = nxt_om.iter().sum();
                new_bias[oc] += nxt_sum * acc.bias[mid];
                for (ic, acc_mi) in acc_mid.iter().enumerate() {
                    let dst = &mut comb_oc[ic];
                    for (t1, &a_val) in acc_mi.iter().enumerate() {
                        if a_val == 0.0 {
                            continue;
                        }
                        for (t2, &b_val) in nxt_om.iter().enumerate() {
                            let t = t1 + t2;
                            if t < new_rf {
                                dst[t] += a_val * b_val;
                            }
                        }
                    }
                }
            }
        }
        acc = ParsedLinearFir {
            in_ch: acc.in_ch,
            out_ch: nxt.out_ch,
            rf: new_rf,
            kernel: combined,
            bias: new_bias,
        };
    }

    let mut weights_out = Vec::with_capacity(
        acc.out_ch * acc.in_ch * acc.rf + if acc.bias.iter().any(|b| b.abs() > 1e-12) { acc.out_ch } else { 0 },
    );
    for out_row in &acc.kernel {
        for tap_vec in out_row {
            for lag in (0..acc.rf).rev() {
                weights_out.push(tap_vec[lag]);
            }
        }
    }
    let emit_bias = acc.bias.iter().any(|b| b.abs() > 1e-12);
    if emit_bias {
        weights_out.extend_from_slice(&acc.bias);
    }
    let sr = positive_sample_rate(&stages[0])
        .unwrap_or(fallback_sr as f64)
        .round();
    Ok(serde_json::json!({
        "version": stages[0].get("version").cloned().unwrap_or_else(|| serde_json::json!("0.7.0")),
        "architecture": "Linear",
        "sample_rate": sr,
        "config": {
            "receptive_field": acc.rf,
            "bias": emit_bias,
            "in_channels": acc.in_ch,
            "out_channels": acc.out_ch
        },
        "weights": weights_out
    }))
}

fn eval_ref_sequential(stages: &[serde_json::Value], input: &[f32]) -> Result<Vec<f32>, String> {
    let mut cur: Vec<Vec<f32>> = vec![input.to_vec()];
    let mut const_in: Vec<f32> = vec![0.0];
    let n = input.len();

    for (idx, stage) in stages.iter().enumerate() {
        let arch = stage.get("architecture").and_then(|v| v.as_str()).unwrap_or("");
        if arch.eq_ignore_ascii_case("Linear") {
            let lin = parse_linear_stage_f64(stage)?;
            if cur.len() != lin.in_ch {
                return Err(format!("Sequential stage {idx} channel mismatch"));
            }
            let mut nxt = vec![vec![0.0f32; n]; lin.out_ch];
            let mut nxt_c = vec![0.0f32; lin.out_ch];
            for oc in 0..lin.out_ch {
                let mut dc = lin.bias[oc];
                for (ic, &cval) in const_in.iter().enumerate() {
                    let h_sum: f64 = lin.kernel[oc][ic].iter().sum();
                    dc += h_sum * (cval as f64);
                }
                nxt_c[oc] = dc as f32;
                for t in 0..n {
                    let mut sum = lin.bias[oc];
                    for ic in 0..lin.in_ch {
                        let kvec = &lin.kernel[oc][ic];
                        let xch = &cur[ic];
                        let cin = const_in[ic] as f64;
                        for (lag, &hv) in kvec.iter().enumerate() {
                            let x = if t >= lag { xch[t - lag] as f64 } else { cin };
                            sum += hv * x;
                        }
                    }
                    nxt[oc][t] = sum as f32;
                }
            }
            cur = nxt;
            const_in = nxt_c;
            continue;
        }

        if cur.len() != 1 {
            return Err(format!(
                "Sequential stage {idx} ('{arch}') requires mono input (got {} ch)",
                cur.len()
            ));
        }
        let root = resolve_nam_model(stage)
            .ok_or_else(|| format!("Sequential stage {idx} has no usable weights"))?;
        let leaf_arch = root.get("architecture").and_then(|v| v.as_str()).unwrap_or("WaveNet");
        let weights = parse_strict_weights(&root)?;
        let sr = positive_sample_rate(&root).unwrap_or(48_000.0).round() as u32;
        let c0 = const_in[0];

        let (out_mono, out_c) = if leaf_arch.eq_ignore_ascii_case("LSTM") {
            eval_ref_lstm_with_const_prewarm(&root, &weights, &cur[0], c0)
                .ok_or_else(|| format!("Sequential stage {idx} unsupported LSTM layout"))?
        } else {
            let net = parse_ref_wavenet(&root, &weights)?;
            if is_exact_a2_full_net(&net, &weights) {
                let hd = net.arrays[0].head_rechannel.dilation;
                let mut full = A2FullEngine::from_raw_weights(&weights, sr, hd)?;
                let steady = full.prewarm_constant(c0);
                let vec_out: Vec<f32> = cur[0].iter().map(|&x| full.process_sample(x)).collect();
                (vec_out, steady)
            } else {
                eval_ref_wavenet_with_const_prewarm(&net, &cur[0], c0)
            }
        };
        cur = vec![out_mono];
        const_in = vec![out_c];
    }

    if cur.len() == 1 {
        Ok(cur.remove(0))
    } else {
        let mut mono = vec![0.0f32; n];
        let inv = 1.0f32 / (cur.len() as f32);
        for t in 0..n {
            mono[t] = cur.iter().map(|c| c[t]).sum::<f32>() * inv;
        }
        Ok(mono)
    }
}

fn distill_sequential_stages(
    stages: &[serde_json::Value],
    sr: u32,
    in_dbu: Option<f32>,
    out_dbu: Option<f32>,
    loudness_db: Option<f32>,
) -> Result<(NamA2LiteEngine, f32), String> {
    let stim_len = if cfg!(debug_assertions) { 3072 } else { 6144 };
    let val_len = if cfg!(debug_assertions) { 1024 } else { 2048 };
    let stim = generate_distill_stimulus(stim_len);
    let val_stim = generate_validation_stimulus(val_len);
    let in_scale = in_dbu
        .map(|d| 10.0f32.powf((12.0 - d) / 20.0).clamp(0.0625, 16.0))
        .unwrap_or(1.0);
    let scaled_stim: Vec<f32> = stim.iter().map(|&x| x * in_scale).collect();
    let scaled_val: Vec<f32> = val_stim.iter().map(|&x| x * in_scale).collect();
    let target = eval_ref_sequential(stages, &scaled_stim)?;
    let val_target = eval_ref_sequential(stages, &scaled_val)?;
    let (mut eng, esr) = distill_wavenet_adam(&stim, &target, &val_stim, &val_target, sr);
    if let Some(odbu) = out_dbu {
        eng.output_level_dbu = odbu;
        eng.calib_flags |= 2;
    }
    if let Some(loud) = loudness_db {
        eng.loudness_db = loud;
        eng.calib_flags |= 4;
    }
    Ok((eng, esr))
}

/// Parses a `Sequential` `.nam` rig (`Stages -> NAM + optional convolved Linear CAB`),
/// enforcing NeuralAmpModelerCore validation (empty top-level weights, sample rate & channel links,
/// nested flattening, and metadata isolation).
pub fn parse_sequential_nam(bytes: &[u8], target_rate: u32) -> Result<Option<SequentialRig>, String> {
    let top: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| format!("invalid .nam JSON: {e}"))?;
    let arch = top.get("architecture").and_then(|v| v.as_str()).unwrap_or("");
    if !arch.eq_ignore_ascii_case("Sequential") {
        return Ok(None);
    }
    let mut flat = Vec::new();
    let resolved_sr = flatten_sequential_stages(&top, None, None, &mut flat)?;
    validate_sequential_channel_links(&flat)?;
    if flat.len() < 2 {
        return Ok(None);
    }
    let is_lin = |s: &serde_json::Value| {
        s.get("architecture")
            .and_then(|v| v.as_str())
            .is_some_and(|a| a.eq_ignore_ascii_case("Linear"))
    };
    let trailing_lin_count = flat.iter().rev().take_while(|s| is_lin(s)).count();
    if trailing_lin_count == flat.len() {
        return Ok(None);
    }
    let split = if trailing_lin_count > 0 {
        flat.len() - trailing_lin_count
    } else {
        flat.len() - 1
    };

    let stage0_json = if split == 1 {
        serde_json::to_vec_pretty(&flat[0]).unwrap_or_default()
    } else {
        let mut amp_container = serde_json::json!({
            "version": top.get("version").cloned().unwrap_or_else(|| serde_json::json!("0.7.0")),
            "architecture": "Sequential",
            "config": { "models": flat[..split].to_vec() },
            "weights": []
        });
        if let Some(sr) = resolved_sr {
            amp_container["sample_rate"] = serde_json::json!(sr);
        }
        if let Some(meta) = top.get("metadata").filter(|m| !m.is_null()) {
            amp_container["metadata"] = meta.clone();
        }
        serde_json::to_vec_pretty(&amp_container).unwrap_or_default()
    };

    let stage1_val = if flat.len() - split == 1 {
        flat[split].clone()
    } else {
        let fb = resolved_sr.unwrap_or(target_rate as f64).round() as u32;
        convolve_linear_stages_f64(&flat[split..], fb)?
    };
    let stage1_json = serde_json::to_vec_pretty(&stage1_val).unwrap_or_default();

    let (stage0_opnm, stage0_summary) = prepare_nam_a2_lite(&stage0_json)?;
    let (stage1_cab, stage1_summary) = prepare_cab_nam(&stage1_json, target_rate)?;
    Ok(Some(SequentialRig {
        layer_count: flat.len(),
        stage0_opnm,
        stage0_summary,
        stage0_json,
        stage1_cab,
        stage1_summary,
        stage1_json,
    }))
}

fn fft_radix2(re: &mut [f64], im: &mut [f64], inverse: bool) {
    let n = re.len();
    debug_assert!(n.is_power_of_two() && im.len() == n);
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while (j & bit) != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let sign = if inverse { 1.0 } else { -1.0 };
    let mut len = 2usize;
    while len <= n {
        let ang = sign * 2.0 * std::f64::consts::PI / (len as f64);
        let wlen_re = ang.cos();
        let wlen_im = ang.sin();
        let half = len / 2;
        for start in (0..n).step_by(len) {
            let (mut w_re, mut w_im) = (1.0f64, 0.0f64);
            for k in 0..half {
                let u_re = re[start + k];
                let u_im = im[start + k];
                let v_re = re[start + k + half] * w_re - im[start + k + half] * w_im;
                let v_im = re[start + k + half] * w_im + im[start + k + half] * w_re;
                re[start + k] = u_re + v_re;
                im[start + k] = u_im + v_im;
                re[start + k + half] = u_re - v_re;
                im[start + k + half] = u_im - v_im;
                let nxt_re = w_re * wlen_re - w_im * wlen_im;
                w_im = w_re * wlen_im + w_im * wlen_re;
                w_re = nxt_re;
            }
        }
        len <<= 1;
    }
    if inverse {
        let inv_n = 1.0 / (n as f64);
        for (r, i) in re.iter_mut().zip(im.iter_mut()) {
            *r *= inv_n;
            *i *= inv_n;
        }
    }
}

/// Real-cepstrum minimum-phase factorization over 2048 samples (`|H(w)|` preserved, minimum group delay).
fn minimum_phase_ir_2048(ir: &mut [f64; 2048]) {
    let orig_energy: f64 = ir.iter().map(|x| x * x).sum();
    if orig_energy < 1e-12 {
        return;
    }
    let mut re = ir.to_vec();
    let mut im = vec![0.0f64; 2048];
    fft_radix2(&mut re, &mut im, false);
    for (r, i) in re.iter_mut().zip(im.iter_mut()) {
        let mag = (*r * *r + *i * *i).sqrt().max(1e-7);
        *r = mag.ln();
        *i = 0.0;
    }
    fft_radix2(&mut re, &mut im, true);

    // Causal cepstral window: keep DC + Nyquist x1, positive lags x2, negative lags = 0.
    for (idx, v) in re.iter_mut().enumerate().skip(1).take(1023) {
        *v *= 2.0;
        im[idx] *= 2.0;
    }
    for idx in 1025..2048 {
        re[idx] = 0.0;
        im[idx] = 0.0;
    }
    fft_radix2(&mut re, &mut im, false);
    for (r, i) in re.iter_mut().zip(im.iter_mut()) {
        let amp = r.exp();
        let phase = *i;
        *r = amp * phase.cos();
        *i = amp * phase.sin();
    }
    fft_radix2(&mut re, &mut im, true);

    let new_energy: f64 = re.iter().map(|x| x * x).sum();
    let norm = if new_energy > 1e-12 {
        (orig_energy / new_energy).sqrt()
    } else {
        1.0
    };
    for (dst, &src) in ir.iter_mut().zip(re.iter()) {
        *dst = src * norm;
    }
}

fn topology_token(t: u8) -> &'static str {
    match t {
        1 => "jfet_class_a",
        2 => "silicon_asym",
        3 => "germanium_fuzz",
        4 => "cmos_od",
        _ => "triode_12ax7",
    }
}

fn parse_topology_str(raw: &str, line_no: usize) -> Result<u8, String> {
    let t = raw.trim().trim_matches(|c| c == '"' || c == '\'');
    if let Ok(n) = t.parse::<u8>() {
        if n <= 4 {
            return Ok(n);
        }
        return Err(format!("line {line_no}: topology index '{n}' must be 0..4"));
    }
    let low = t.to_ascii_lowercase();
    if low.contains("triode") || low.contains("12ax7") || low.contains("tube") || low == "brit_gold" {
        Ok(0)
    } else if low.contains("jfet") || low.contains("vintage_sag") {
        Ok(1)
    } else if low.contains("si") || low.contains("led") || low.contains("diode") {
        Ok(2)
    } else if low.contains("ge") || low.contains("fuzz") {
        Ok(3)
    } else if low.contains("cmos") || low.contains("overdrive") || low == "od" {
        Ok(4)
    } else {
        Err(format!("line {line_no}: unknown topology '{t}'"))
    }
}

fn parse_numeric_with_unit(raw: &str, line_no: usize, key: &str) -> Result<f32, String> {
    let trimmed = raw.trim().trim_matches(|c| c == '"' || c == '\'');
    let low = trimmed.to_ascii_lowercase();
    let (num_str, mul) = if let Some(s) = low.strip_suffix("khz") {
        (s.trim(), 1000.0f32)
    } else if let Some(s) = low.strip_suffix("hz") {
        (s.trim(), 1.0)
    } else if let Some(s) = low.strip_suffix("db") {
        (s.trim(), 1.0)
    } else if let Some(s) = low.strip_suffix('%') {
        (s.trim(), 1.0)
    } else if let Some(s) = low.strip_suffix('x') {
        (s.trim(), 1.0)
    } else {
        (trimmed, 1.0)
    };
    num_str
        .parse::<f32>()
        .map(|v| v * mul)
        .map_err(|_| format!("line {line_no}: invalid number '{raw}' for '{key}'"))
}

pub fn whitebox_stage_token(stage: u8) -> &'static str {
    match stage {
        WB_STAGE_PRE => "pre",
        WB_STAGE_PREAMP => "preamp",
        WB_STAGE_TONESTACK => "tonestack",
        WB_STAGE_POWER => "power",
        _ => "pre",
    }
}

pub fn whitebox_stage_label(stage: u8) -> &'static str {
    match stage {
        WB_STAGE_PRE => "Pre-EQ",
        WB_STAGE_PREAMP => "Preamp",
        WB_STAGE_TONESTACK => "Tone Stack",
        WB_STAGE_POWER => "Power & Out",
        _ => "Pre-EQ",
    }
}

pub fn parse_whitebox_stage_token(raw: &str) -> Option<u8> {
    let low = raw
        .trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .to_ascii_lowercase()
        .replace('-', "_");
    match low.as_str() {
        "pre" | "input" | "pre_eq" | "hpf" | "0" => Some(WB_STAGE_PRE),
        "preamp" | "gain" | "clip" | "drive" | "1" => Some(WB_STAGE_PREAMP),
        "tonestack" | "tone_stack" | "eq" | "tone" | "stack" | "2" => Some(WB_STAGE_TONESTACK),
        "power" | "poweramp" | "power_amp" | "tx" | "sag" | "output" | "3" => Some(WB_STAGE_POWER),
        _ => None,
    }
}

pub fn whitebox_routing_order_csv(order: [u8; 4]) -> String {
    format!(
        "{}, {}, {}, {}",
        whitebox_stage_token(order[0]),
        whitebox_stage_token(order[1]),
        whitebox_stage_token(order[2]),
        whitebox_stage_token(order[3]),
    )
}

pub fn parse_whitebox_routing_order(raw: &str, line_no: usize) -> Result<[u8; 4], String> {
    let cleaned = raw.trim().trim_matches(|c| c == '"' || c == '\'' || c == '[' || c == ']');
    let parts: Vec<&str> = cleaned
        .split(|c| c == ',' || c == '>' || c == '|')
        .map(|p| p.trim().trim_start_matches('-').trim())
        .filter(|p| !p.is_empty())
        .collect();
    if parts.len() != 4 {
        return Err(format!(
            "line {line_no}: routing order must contain 4 distinct stages (pre, preamp, tonestack, power), got '{raw}'"
        ));
    }
    let mut out = [0u8; 4];
    let mut seen = [false; 4];
    for (i, tok) in parts.iter().enumerate() {
        let Some(st) = parse_whitebox_stage_token(tok) else {
            return Err(format!(
                "line {line_no}: unknown routing stage '{tok}' (expected pre, preamp, tonestack, power)"
            ));
        };
        if seen[st as usize] {
            return Err(format!(
                "line {line_no}: duplicate routing stage '{tok}' in order '{raw}'"
            ));
        }
        seen[st as usize] = true;
        out[i] = st;
    }
    Ok(out)
}

pub fn whitebox_schematic_token(id: u8) -> &'static str {
    let idx = (id as usize).min(BUILTIN_AMP_COUNT - 1);
    match idx {
        0 => "dblcal",
        1 => "chim30",
        2 => "stk800",
        3 => "ct120",
        4 => "sol100",
        5 => "trdch1",
        6 => "trdch2",
        _ => "trdch3",
    }
}

pub fn parse_whitebox_schematic_token(raw: &str) -> Option<u8> {
    let cleaned = raw.trim().trim_matches(|c| c == '"' || c == '\'');
    if let Ok(n) = cleaned.parse::<usize>()
        && n < BUILTIN_AMP_COUNT
    {
        return Some(n as u8);
    }
    parse_builtin_amp_name(cleaned).map(|id| id as u8)
}

/// Formats a `WhiteboxSpec` as a human-editable Whitebox Netlist circuit config text file.
pub fn export_whitebox_netlist_text(spec: &WhiteboxSpec) -> String {
    let s = (*spec).clamped();
    let name_raw = if s.name_str().is_empty() { "Custom Circuit" } else { s.name_str() };
    let name = name_raw.replace('"', "'");
    let preset_tok = s.routing_preset().token();
    let order_csv = whitebox_routing_order_csv(s.routing_order);
    let schem_tok = whitebox_schematic_token(s.active_schematic_id);
    format!(
        "# OpenGP150 Whitebox Netlist Circuit Definition\n\
[routing]\n\
preset = {preset_tok}   # classic | mid_stack | post_preamp_eq | pre_stack | custom\n\
order = {order_csv}\n\
schematic = {schem_tok}   # dblcal | chim30 | stk800 | ct120 | sol100 | trdch1 | trdch2 | trdch3\n\n\
[amp]\n\
name = \"{name}\"\n\
enabled = {}\n\
topology = {}   # triode_12ax7 | jfet_class_a | silicon_asym | germanium_fuzz | cmos_od\n\n\
[preamp]\n\
pre_hpf = {:.1} Hz\n\
bright = {:.2} dB\n\
drive = {:.2} dB\n\
bias_asym = {:.3}\n\
hardness = {:.2}\n\
miller_lpf = {:.1} Hz\n\n\
[power]\n\
psu_sag = {:.3}\n\
tx_sat = {:.3}\n\n\
[tonestack]\n\
bass = {:.1} %\n\
mid = {:.1} %\n\
treble = {:.1} %\n\
presence = {:.1} %\n\n\
[output]\n\
mix = {:.1} %\n\
level = {:.2} dB\n",
        if s.enabled { "true" } else { "false" },
        topology_token(s.topology),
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
        s.level_db
    )
}

fn strip_netlist_comment(raw: &str) -> &str {
    let bytes = raw.as_bytes();
    let mut quote: Option<u8> = None;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
        } else if b == b'"' || b == b'\'' {
            quote = Some(b);
        } else if b == b'#' || b == b';' || (b == b'/' && bytes.get(i + 1) == Some(&b'/')) {
            return &raw[..i];
        }
        i += 1;
    }
    raw
}

/// Parses a Whitebox Netlist text circuit definition (`.amp` / `.txt` INI sections) into `WhiteboxSpec`.
pub fn parse_whitebox_netlist_text(text: &str) -> Result<WhiteboxSpec, String> {
    let mut spec = WhiteboxSpec::preset(0);
    let mut seen_fields = 0usize;
    let mut explicit_preset: Option<WhiteboxRoutingPreset> = None;
    let mut explicit_order: Option<[u8; 4]> = None;

    for (idx, raw_line) in text.lines().enumerate() {
        let line_no = idx + 1;
        let line = strip_netlist_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let sec = line[1..line.len() - 1].trim().to_ascii_lowercase();
            match sec.as_str() {
                "routing" | "amp" | "preamp" | "power" | "tonestack" | "output" => continue,
                _ => return Err(format!("line {line_no}: unknown section '[{sec}]'")),
            }
        }
        let (k_raw, v_raw) = line
            .split_once('=')
            .or_else(|| line.split_once(':'))
            .ok_or_else(|| format!("line {line_no}: expected 'key = value', got '{line}'"))?;
        let key = k_raw.trim().to_ascii_lowercase().replace('-', "_");
        let val = v_raw.trim();
        seen_fields += 1;

        match key.as_str() {
            "preset" | "routing_preset" => {
                let cleaned = val.trim_matches(|c| c == '"' || c == '\'');
                let Some(p) = WhiteboxRoutingPreset::from_token(cleaned) else {
                    return Err(format!(
                        "line {line_no}: unknown routing preset '{cleaned}' (expected classic, mid_stack, post_preamp_eq, pre_stack, custom)"
                    ));
                };
                explicit_preset = Some(p);
            }
            "order" | "routing_order" => {
                explicit_order = Some(parse_whitebox_routing_order(val, line_no)?);
            }
            "schematic" | "active_schematic" | "builtin_amp" => {
                let Some(id) = parse_whitebox_schematic_token(val) else {
                    return Err(format!(
                        "line {line_no}: unknown schematic amp '{val}' (expected dblcal..trdch3)"
                    ));
                };
                spec.active_schematic_id = id;
            }
            "routing_code" => {
                let code = val
                    .trim_matches(|c| c == '"' || c == '\'')
                    .parse::<u8>()
                    .map_err(|_| format!("line {line_no}: invalid routing_code '{val}'"))?;
                spec.apply_routing_code(code);
            }
            "name" | "model" => spec.set_name(val.trim_matches(|c| c == '"' || c == '\'')),
            "enabled" | "active" => {
                let low = val.trim_matches(|c| c == '"' || c == '\'').to_ascii_lowercase();
                spec.enabled = match low.as_str() {
                    "true" | "1" | "on" | "yes" => true,
                    "false" | "0" | "off" | "no" => false,
                    _ => return Err(format!("line {line_no}: invalid boolean '{val}' for '{key}'")),
                };
            }
            "topology" | "stage" | "clip" | "circuit" => {
                spec.topology = parse_topology_str(val, line_no)?;
            }
            "pre_hpf" | "pre_hpf_hz" | "hpf" | "tight" => {
                spec.pre_hpf_hz = parse_numeric_with_unit(val, line_no, &key)?;
            }
            "bright" | "bright_db" => {
                spec.bright_db = parse_numeric_with_unit(val, line_no, &key)?;
            }
            "drive" | "drive_db" | "gain" | "preamp_gain" => {
                spec.drive_db = parse_numeric_with_unit(val, line_no, &key)?;
            }
            "bias_asym" | "bias" | "asym" => {
                spec.bias_asym = parse_numeric_with_unit(val, line_no, &key)?;
            }
            "hardness" | "knee" => {
                spec.hardness = parse_numeric_with_unit(val, line_no, &key)?;
            }
            "miller_lpf" | "miller_lpf_hz" | "lpf" => {
                spec.miller_lpf_hz = parse_numeric_with_unit(val, line_no, &key)?;
            }
            "psu_sag" | "sag" => {
                spec.psu_sag = parse_numeric_with_unit(val, line_no, &key)?;
            }
            "tx_sat" | "tx" | "transformer" => {
                spec.tx_sat = parse_numeric_with_unit(val, line_no, &key)?;
            }
            "bass" => spec.bass = parse_numeric_with_unit(val, line_no, &key)?,
            "mid" | "middle" => spec.mid = parse_numeric_with_unit(val, line_no, &key)?,
            "treble" => spec.treble = parse_numeric_with_unit(val, line_no, &key)?,
            "presence" => spec.presence = parse_numeric_with_unit(val, line_no, &key)?,
            "mix" | "dry_wet" => spec.mix = parse_numeric_with_unit(val, line_no, &key)?,
            "level" | "level_db" | "output" | "trim" => {
                spec.level_db = parse_numeric_with_unit(val, line_no, &key)?;
            }
            _ => return Err(format!("line {line_no}: unknown whitebox parameter '{key}'")),
        }
    }

    if seen_fields == 0 {
        return Err("whitebox netlist text config contains no parameters".to_string());
    }
    if explicit_preset == Some(WhiteboxRoutingPreset::MidStack)
        && (explicit_order.is_none()
            || explicit_order
                == Some([
                    WB_STAGE_PRE,
                    WB_STAGE_PREAMP,
                    WB_STAGE_TONESTACK,
                    WB_STAGE_POWER,
                ]))
    {
        spec.set_routing_preset(WhiteboxRoutingPreset::MidStack);
    } else if let Some(ord) = explicit_order {
        spec.routing_order = ord;
        spec.mid_stack_split = false;
    } else if let Some(preset) = explicit_preset {
        spec.set_routing_preset(preset);
    }
    Ok(spec.clamped())
}

/// Parses an `OWBX` binary, Whitebox JSON, or Whitebox Netlist text circuit definition into an 80-byte `OWBX` payload.
pub fn prepare_whitebox_effect(bytes: &[u8]) -> Result<Vec<u8>, String> {
    if bytes.starts_with(&OWBX_MAGIC) {
        let mut spec = WhiteboxSpec::decode(bytes).ok_or("invalid OWBX binary header")?;
        spec.enabled = true;
        let mut out = vec![0u8; OWBX_WIRE_LEN];
        spec.encode(out.as_mut_slice().try_into().unwrap());
        return Ok(out);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| "whitebox config must be valid UTF-8 or OWBX binary".to_string())?;
    let trimmed = text.trim_start();
    if trimmed.starts_with('{') {
        let v: serde_json::Value =
            serde_json::from_slice(bytes).map_err(|e| format!("invalid whitebox JSON: {e}"))?;
        let mut spec = WhiteboxSpec::preset(0);
        spec.enabled = true;
        if let Some(name) = v.get("name").and_then(|x| x.as_str()) {
            spec.set_name(name);
        }
        if let Some(t) = v.get("topology").and_then(|x| x.as_u64()) {
            spec.topology = t as u8;
        } else if let Some(ts) = v.get("topology").and_then(|x| x.as_str()) {
            spec.topology = parse_topology_str(ts, 1).unwrap_or(0);
        }
        let f = |key: &str, def: f32| -> f32 {
            v.get(key).and_then(|x| x.as_f64()).map(|n| n as f32).unwrap_or(def)
        };
        spec.pre_hpf_hz = f("pre_hpf_hz", spec.pre_hpf_hz);
        spec.bright_db = f("bright_db", spec.bright_db);
        spec.drive_db = f("drive_db", spec.drive_db);
        spec.bias_asym = f("bias_asym", spec.bias_asym);
        spec.hardness = f("hardness", spec.hardness);
        spec.miller_lpf_hz = f("miller_lpf_hz", spec.miller_lpf_hz);
        spec.psu_sag = f("psu_sag", spec.psu_sag);
        spec.tx_sat = f("tx_sat", spec.tx_sat);
        spec.bass = f("bass", spec.bass);
        spec.mid = f("mid", spec.mid);
        spec.treble = f("treble", spec.treble);
        spec.presence = f("presence", spec.presence);
        spec.mix = f("mix", spec.mix);
        spec.level_db = f("level_db", spec.level_db);
        if let Some(p_str) = v.get("routing_preset").and_then(|x| x.as_str())
            && let Some(p) = WhiteboxRoutingPreset::from_token(p_str)
        {
            spec.set_routing_preset(p);
        }
        if let Some(arr) = v.get("routing_order").and_then(|x| x.as_array())
            && arr.len() == 4
        {
            let mut ord = [0u8; 4];
            let mut ok = true;
            let mut seen = [false; 4];
            for (i, item) in arr.iter().enumerate() {
                let st = item
                    .as_u64()
                    .and_then(|n| if n < 4 { Some(n as u8) } else { None })
                    .or_else(|| item.as_str().and_then(parse_whitebox_stage_token));
                if let Some(s_id) = st
                    && !seen[s_id as usize]
                {
                    seen[s_id as usize] = true;
                    ord[i] = s_id;
                } else {
                    ok = false;
                    break;
                }
            }
            if ok {
                spec.routing_order = ord;
            }
        }
        if let Some(ms) = v.get("mid_stack_split").and_then(|x| x.as_bool()) {
            spec.mid_stack_split = ms;
        }
        if let Some(sc) = v.get("active_schematic_id").and_then(|x| x.as_u64()) {
            spec.active_schematic_id = (sc as usize).min(BUILTIN_AMP_COUNT - 1) as u8;
        } else if let Some(sc_str) = v.get("active_schematic").and_then(|x| x.as_str())
            && let Some(id) = parse_whitebox_schematic_token(sc_str)
        {
            spec.active_schematic_id = id;
        }

        let mut out = vec![0u8; OWBX_WIRE_LEN];
        spec.clamped().encode(out.as_mut_slice().try_into().unwrap());
        return Ok(out);
    }

    let mut spec = parse_whitebox_netlist_text(text)?;
    spec.enabled = true;
    let mut out = vec![0u8; OWBX_WIRE_LEN];
    spec.encode(out.as_mut_slice().try_into().unwrap());
    Ok(out)
}

pub fn export_whitebox_json(spec: &WhiteboxSpec) -> String {
    let s = (*spec).clamped();
    serde_json::to_string_pretty(&serde_json::json!({
        "format": "opengp150-whitebox-v1",
        "name": s.name_str(),
        "topology": s.topology,
        "routing_preset": s.routing_preset().token(),
        "routing_order": s.routing_order.iter().map(|&st| whitebox_stage_token(st)).collect::<Vec<_>>(),
        "mid_stack_split": s.mid_stack_split,
        "active_schematic_id": s.active_schematic_id,
        "active_schematic": whitebox_schematic_token(s.active_schematic_id),
        "pre_hpf_hz": s.pre_hpf_hz,
        "bright_db": s.bright_db,
        "drive_db": s.drive_db,
        "bias_asym": s.bias_asym,
        "hardness": s.hardness,
        "miller_lpf_hz": s.miller_lpf_hz,
        "psu_sag": s.psu_sag,
        "tx_sat": s.tx_sat,
        "bass": s.bass,
        "mid": s.mid,
        "treble": s.treble,
        "presence": s.presence,
        "mix": s.mix,
        "level_db": s.level_db,
    }))
    .unwrap_or_default()
}

/// Owned inspection descriptor shared by CLI `--inspect-whitebox` and Suite Whitebox Inspector.
#[derive(Debug, Clone)]
pub struct WhiteboxStageInspectRow {
    pub index: usize,
    pub name: String,
    pub primitive: String,
    pub components: String,
    pub fc_or_bias: String,
    pub est_cycles_64: u32,
}

/// Full stage-by-stage netlist inspection report for either a built-in schematic amp or custom `.amp` `WhiteboxSpec`.
#[derive(Debug, Clone)]
pub struct WhiteboxCircuitReport {
    pub title: String,
    pub topology: String,
    pub oversampling: u8,
    pub est_total_cycles_64: u32,
    pub est_cpu_pct: f32,
    pub stages: Vec<WhiteboxStageInspectRow>,
}

pub fn inspect_builtin_whitebox(id: usize) -> WhiteboxCircuitReport {
    let meta = opengp150_core::whitebox::builtin_amp_meta(id);
    let stages = meta
        .stages
        .iter()
        .enumerate()
        .map(|(i, s)| WhiteboxStageInspectRow {
            index: i + 1,
            name: s.name.to_string(),
            primitive: s.primitive.to_string(),
            components: s.components.to_string(),
            fc_or_bias: s.fc_or_bias.to_string(),
            est_cycles_64: s.est_cycles_64,
        })
        .collect();
    WhiteboxCircuitReport {
        title: format!("{} ({})", meta.full_name, meta.short_name),
        topology: meta.topology.to_string(),
        oversampling: meta.oversampling,
        est_total_cycles_64: meta.est_total_cycles_64,
        est_cpu_pct: meta.est_cpu_pct,
        stages,
    }
}

/// Builds a physical netlist & M7F DSP cycle report for any `.amp` / `OWBX` `WhiteboxSpec`.
pub fn inspect_custom_whitebox(spec: &WhiteboxSpec) -> WhiteboxCircuitReport {
    let s = (*spec).clamped();
    let topo = WhiteboxTopology::from_u8(s.topology);
    let (prim, nl_cycles): (&str, u32) = match topo {
        WhiteboxTopology::Triode12AX7 => ("triode_12ax7 (2-stage 2x OS)", 6800),
        WhiteboxTopology::JfetClassA => ("jfet_class_a (3-stage 2x OS)", 7400),
        WhiteboxTopology::SiliconAsymClip => ("silicon_asym (2x OS)", 4600),
        WhiteboxTopology::GermaniumFuzz => ("germanium_fuzz (2x OS)", 4800),
        WhiteboxTopology::CmosOverdrive => ("cmos_od (2x OS)", 4700),
    };
    let hpf_c_nf = 1.0e9 / (2.0 * std::f32::consts::PI * 100_000.0 * s.pre_hpf_hz.max(1.0));
    let miller_c_pf = 1.0e12 / (2.0 * std::f32::consts::PI * 50_000.0 * s.miller_lpf_hz.max(100.0));

    let pre_row = WhiteboxStageInspectRow {
        index: 0,
        name: "Input Coupling HPF + Bright Shelf".to_string(),
        primitive: "rc_filter".to_string(),
        components: format!("R=100k, C_in={hpf_c_nf:.2}nF, Bright={:+.2}dB", s.bright_db),
        fc_or_bias: format!("fc={:.1} Hz HPF, Drive={:.1} dB", s.pre_hpf_hz, s.drive_db),
        est_cycles_64: 1800,
    };
    let preamp_row = WhiteboxStageInspectRow {
        index: 0,
        name: if s.mid_stack_split {
            "Preamp Stage 1 (Input Gain)".to_string()
        } else {
            "Preamp Nonlinear Stage".to_string()
        },
        primitive: prim.to_string(),
        components: format!("Knee={:.2}x, Sag_mod={:.2}", s.hardness, s.psu_sag),
        fc_or_bias: format!("Asym_bias={:+.3}, Coupling HPF~110Hz (2x OS)", s.bias_asym),
        est_cycles_64: nl_cycles,
    };
    let miller_row = WhiteboxStageInspectRow {
        index: 0,
        name: if s.mid_stack_split {
            "Preamp Stage 2 + Miller LPF / DC Block".to_string()
        } else {
            "Miller Slew LPF + 11 Hz DC Blocker".to_string()
        },
        primitive: "rc_filter".to_string(),
        components: format!("Req=50k, C_miller={miller_c_pf:.0}pF, R_dc=0.9985"),
        fc_or_bias: format!("Miller fc={:.0} Hz LPF, DC fc=11.5 Hz", s.miller_lpf_hz),
        est_cycles_64: 1600,
    };
    let tone_row = WhiteboxStageInspectRow {
        index: 0,
        name: "3-Band Tone Stack + Presence".to_string(),
        primitive: "tonestack".to_string(),
        components: format!(
            "B={:.0}% M={:.0}% T={:.0}% Pres={:.0}%",
            s.bass, s.mid, s.treble, s.presence
        ),
        fc_or_bias: format!("260Hz/2.2kHz, Mix={:.0}%, Trim={:+.1}dB", s.mix, s.level_db),
        est_cycles_64: 2200,
    };
    let power_row = WhiteboxStageInspectRow {
        index: 0,
        name: "Output Transformer + Rectifier Sag".to_string(),
        primitive: "power_amp".to_string(),
        components: format!("Sag={:.2}, Tx_sat={:.2}", s.psu_sag, s.tx_sat),
        fc_or_bias: "B+ compression + core hysteresis".to_string(),
        est_cycles_64: 2400,
    };

    let mut stages = Vec::with_capacity(5);
    if s.mid_stack_split {
        stages.push(pre_row);
        stages.push(preamp_row);
        stages.push(tone_row);
        stages.push(miller_row);
        stages.push(power_row);
    } else {
        for &st in &s.routing_order {
            match st {
                WB_STAGE_PRE => stages.push(pre_row.clone()),
                WB_STAGE_PREAMP => {
                    stages.push(preamp_row.clone());
                    stages.push(miller_row.clone());
                }
                WB_STAGE_TONESTACK => stages.push(tone_row.clone()),
                WB_STAGE_POWER => stages.push(power_row.clone()),
                _ => {}
            }
        }
    }
    for (i, row) in stages.iter_mut().enumerate() {
        row.index = i + 1;
    }

    let total: u32 = stages.iter().map(|r| r.est_cycles_64).sum();
    let route_desc = if s.mid_stack_split {
        "Mid-Stack (Pre -> Gain S1 -> Tone Stack -> Gain S2 -> Power)".to_string()
    } else {
        format!(
            "{} ({} -> {} -> {} -> {})",
            s.routing_preset().label(),
            whitebox_stage_label(s.routing_order[0]),
            whitebox_stage_label(s.routing_order[1]),
            whitebox_stage_label(s.routing_order[2]),
            whitebox_stage_label(s.routing_order[3]),
        )
    };
    let active_schem = BUILTIN_AMP_METAS[(s.active_schematic_id as usize).min(BUILTIN_AMP_COUNT - 1)].short_name;
    WhiteboxCircuitReport {
        title: format!(
            "{} [Custom Whitebox/OWBX, {}]",
            if s.name_str().is_empty() { "Unnamed Whitebox" } else { s.name_str() },
            if s.enabled { "ACTIVE" } else { "Bypassed" }
        ),
        topology: format!("{} | Routing: {} | Schematic: {}", topo.label(), route_desc, active_schem),
        oversampling: 2,
        est_total_cycles_64: total,
        est_cpu_pct: (total as f32) * (100.0 / 800_000.0),
        stages,
    }
}
