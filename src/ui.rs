// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150 — Studio Grid controller UI for GP-150 (eframe/egui).

use std::collections::HashSet;
use std::f32::consts::PI;
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Frame, Margin, Pos2, Rect, RichText, Sense, Stroke, Ui,
    Vec2,
};

use opengp150_core::pmu::PmuChargeState;
use opengp150_core::whitebox::{
    AmpCategory, BUILTIN_AMP_COUNT, BUILTIN_AMP_METAS, BuiltinAmpId, WB_STAGE_POWER, WB_STAGE_PRE,
    WB_STAGE_PREAMP, WB_STAGE_TONESTACK, WhiteboxRoutingPreset, amp_category, amp_category_label,
};
use opengp150_core::{
    CAB_IR_BANK, NAM_BANK, PRESET_SLOT_MAX, PRESET_SLOT_MIN, apply_exp_curve, decode_cstr,
    effect_category_from_id, effect_id_for_model, effect_model_from_id, effect_param_descs,
    normalize_preset_slot,
};

use crate::ble::{BleDeviceInfo, BleMidiBridge, scan_ble_controllers, scan_ble_devices};
use crate::firmware::{FirmwarePackage, FlashSafetyVerdict};
use crate::link::{Link, PortPair, TargetLink, VirtualFirmware, discover_ports};
use crate::model::{
    CATEGORY_SHORT_NAMES, EffectDef, EffectsDb, ModuleState, PRESET_LEN, ParamDef, ParamUnit,
    Preset, SLOT_SHORT_NAMES, SlotEntry, default_params_for, effects_db,
    export_whitebox_json, export_whitebox_netlist_text, inspect_builtin_whitebox,
    inspect_custom_whitebox, parse_sequential_nam, parse_whitebox_netlist_text, prepare_cab_nam,
    prepare_ir_wav, prepare_nam_a2_lite, prepare_whitebox_effect, whitebox_stage_label,
    SequentialRig,
};
use crate::protocol::{
    AudioEngineConfig, CMD_CHAIN_ORDER, CMD_CUSTOM_SLOT_ROUTES, CMD_FX_PARAM, CMD_FX_POWER,
    CMD_FX_SELECT, CustomDspTestReport, CustomExtDiag, CustomFwInfo, CustomNamDiag,
    CustomTelemetry, DrumState, FwUpdateStatus, GlobalSettings, LibraryKind, LooperState,
    LooperStatus, MIDI_CC_MAP_COUNT, MidiCcParamMap, MidiDiagSnapshot, MidiLearnState,
    OWBX_WIRE_LEN, PresetControlMap, PresetMidiConfig, PresetScenes, SCENE_COUNT,
    STOMP_SLOT_COUNT, StompAssign, StompTarget, StompTargetKind, TunerState, WhiteboxSpec,
    WhiteboxTopology, build_chain_order, build_fx_param, build_fx_power, build_fx_select, frames,
    to_sysex,
};
use opengp150_core::{
    CustomLcdLayout, LcdWidget, LcdWidgetKind, SceneSyncEvent, qk_decode_slot_param,
    qk_encode_slot_param,
};

enum FwFlashEvent {
    Progress(f32, String),
    Done(Box<TargetLink>, Result<FwUpdateStatus, String>),
}

enum OtaEvent {
    Checked(Result<crate::ota::OtaReleaseInfo, String>),
    Progress(f32, String),
    Downloaded(Result<(PathBuf, FirmwarePackage), String>),
}

enum LibUploadEvent {
    Progress(f32, String),
    Done(Box<TargetLink>, Result<(), String>),
}

/// What to do on the UI thread once a background library upload finishes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LibUploadPost {
    /// "IR loader" / "NAM loader" shortcut inside a block.
    BlockImport,
    /// Library panel "Upload to Slot".
    Panel,
    /// Whitebox "Save to Alt Slot".
    Whitebox,
    /// Sequential Stage 0 (NAM) finished -> chain Stage 1 (CAB).
    SequentialNam,
    /// Sequential Stage 1 (CAB) finished -> enable CAB & report status.
    SequentialCab,
}

struct LibUploadJob {
    rx: std::sync::mpsc::Receiver<LibUploadEvent>,
    post: LibUploadPost,
    kind: LibraryKind,
    slot: u16,
    name: String,
    progress: f32,
    msg: String,
}

/// Applies a click on one of the 8 built-in schematic amp buttons (`DBLCAL`..`TRDCH3`).
/// When `auto_seed` is false, custom Whitebox is bypassed (`spec.enabled = false`), `active_schematic_id`
/// and `inspect_choice` update immediately, and Slot 4 stays enabled with the selected built-in amp.
/// When `auto_seed` is true, custom sliders are seeded via `WhiteboxSpec::from_builtin` and enabled.
pub fn apply_whitebox_builtin_click(
    spec: &mut WhiteboxSpec,
    whitebox_name: &mut String,
    inspect_choice: &mut usize,
    slot4: &mut ModuleState,
    idx: usize,
    auto_seed: bool,
) -> String {
    let clamped_idx = idx.min(BUILTIN_AMP_COUNT - 1);
    let meta = &BUILTIN_AMP_METAS[clamped_idx];
    let amp_fx_id = effect_id_for_model(4, clamped_idx);
    slot4.effect_id = amp_fx_id;
    slot4.enabled = true;
    if auto_seed {
        let mut seeded = WhiteboxSpec::from_builtin(BuiltinAmpId::from_usize(clamped_idx));
        seeded.enabled = true;
        seeded.active_schematic_id = clamped_idx as u8;
        *spec = seeded;
        *whitebox_name = spec.name_str().to_string();
        *inspect_choice = BUILTIN_AMP_COUNT;
        format!(
            "Seeded custom Whitebox '{}' from {} and activated on Slot 4.",
            whitebox_name, meta.short_name
        )
    } else {
        spec.enabled = false;
        spec.active_schematic_id = clamped_idx as u8;
        *inspect_choice = clamped_idx;
        format!(
            "Active on Slot 4: {} ({}) — Built-in Schematic (Custom Whitebox bypassed).",
            meta.short_name, meta.full_name
        )
    }
}

/// Copies the currently inspected (or active) built-in schematic amp into Custom Whitebox sliders
/// and enables custom DSP on Slot 4.
pub fn apply_whitebox_seed_from_inspected(
    spec: &mut WhiteboxSpec,
    whitebox_name: &mut String,
    inspect_choice: &mut usize,
    slot4: &mut ModuleState,
) -> String {
    let seed_idx = if *inspect_choice < BUILTIN_AMP_COUNT {
        *inspect_choice
    } else {
        (spec.active_schematic_id as usize).min(BUILTIN_AMP_COUNT - 1)
    };
    let meta = &BUILTIN_AMP_METAS[seed_idx];
    let mut seeded = WhiteboxSpec::from_builtin(BuiltinAmpId::from_usize(seed_idx));
    seeded.enabled = true;
    seeded.active_schematic_id = seed_idx as u8;
    *spec = seeded;
    *whitebox_name = spec.name_str().to_string();
    *inspect_choice = BUILTIN_AMP_COUNT;
    slot4.enabled = true;
    format!(
        "Seeded Custom Whitebox '{}' from {} (ACTIVE on Slot 4).",
        whitebox_name, meta.short_name
    )
}

/// Applies the firmware/virtual-engine ACK from `CMD_CUSTOM_WHITEBOX`.
/// Critically: when `ack.enabled == false`, Slot 4 is NOT disabled so the built-in schematic amp continues playing.
pub fn apply_whitebox_fw_ack(
    spec: &mut WhiteboxSpec,
    whitebox_name: &str,
    slot4: &mut ModuleState,
    ack: WhiteboxSpec,
) -> String {
    *spec = ack;
    if ack.enabled {
        slot4.enabled = true;
        format!("Whitebox '{}' synced to FW (CUSTOM ACTIVE on Slot 4).", whitebox_name)
    } else {
        let meta = &BUILTIN_AMP_METAS[(ack.active_schematic_id as usize).min(BUILTIN_AMP_COUNT - 1)];
        format!(
            "Slot 4 running built-in schematic {} ({}) — Custom Whitebox bypassed.",
            meta.short_name, meta.full_name
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeKind {
    DarkStudio,
    WarmAmber,
    OledMono,
    StudioSlate,
    DaylightLab,
}

impl ThemeKind {
    pub const ALL: [Self; 5] = [
        Self::DarkStudio,
        Self::WarmAmber,
        Self::OledMono,
        Self::StudioSlate,
        Self::DaylightLab,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::DarkStudio => "obsidian",
            Self::WarmAmber => "amber",
            Self::OledMono => "oled",
            Self::StudioSlate => "slate",
            Self::DaylightLab => "daylight",
        }
    }

    pub fn from_id(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "amber" => Self::WarmAmber,
            "oled" => Self::OledMono,
            "slate" => Self::StudioSlate,
            "daylight" | "light" => Self::DaylightLab,
            _ => Self::DarkStudio,
        }
    }

    pub fn is_light(self) -> bool {
        matches!(self, Self::DaylightLab)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::DarkStudio => "Studio Graphite",
            Self::WarmAmber => "Warm Amber",
            Self::OledMono => "OLED Pure",
            Self::StudioSlate => "Studio Slate",
            Self::DaylightLab => "Daylight Studio",
        }
    }

    fn palette(self) -> Palette {
        match self {
            Self::DarkStudio => Palette {
                canvas: Color32::from_rgb(11, 13, 16),
                bg: Color32::from_rgb(20, 23, 28),
                card: Color32::from_rgb(28, 33, 41),
                card_alt: Color32::from_rgb(38, 44, 54),
                border: Color32::from_rgb(50, 58, 70),
                wire: Color32::from_rgb(108, 118, 132),
                accent: Color32::from_rgb(41, 182, 246),
                amp_mix: Color32::from_rgb(236, 64, 122),
                empty: Color32::from_rgb(76, 84, 96),
                text: Color32::from_rgb(242, 244, 248),
                muted: Color32::from_rgb(142, 151, 164),
                ok: Color32::from_rgb(67, 209, 88),
                warn: Color32::from_rgb(242, 169, 59),
                danger: Color32::from_rgb(229, 57, 53),
            },
            Self::WarmAmber => Palette {
                canvas: Color32::from_rgb(16, 12, 8),
                bg: Color32::from_rgb(28, 21, 15),
                card: Color32::from_rgb(42, 32, 23),
                card_alt: Color32::from_rgb(58, 44, 31),
                border: Color32::from_rgb(84, 65, 46),
                wire: Color32::from_rgb(148, 124, 98),
                accent: Color32::from_rgb(245, 158, 11),
                amp_mix: Color32::from_rgb(244, 114, 182),
                empty: Color32::from_rgb(98, 82, 66),
                text: Color32::from_rgb(250, 242, 230),
                muted: Color32::from_rgb(184, 160, 134),
                ok: Color32::from_rgb(110, 214, 98),
                warn: Color32::from_rgb(251, 191, 36),
                danger: Color32::from_rgb(239, 83, 80),
            },
            Self::OledMono => Palette {
                canvas: Color32::BLACK,
                bg: Color32::from_rgb(6, 6, 8),
                card: Color32::from_rgb(15, 15, 18),
                card_alt: Color32::from_rgb(26, 26, 32),
                border: Color32::from_rgb(54, 56, 64),
                wire: Color32::from_rgb(122, 124, 134),
                accent: Color32::from_rgb(232, 236, 244),
                amp_mix: Color32::from_rgb(210, 214, 224),
                empty: Color32::from_rgb(72, 74, 82),
                text: Color32::from_rgb(250, 250, 252),
                muted: Color32::from_rgb(150, 154, 164),
                ok: Color32::from_rgb(102, 224, 122),
                warn: Color32::from_rgb(236, 206, 88),
                danger: Color32::from_rgb(235, 76, 72),
            },
            Self::StudioSlate => Palette {
                canvas: Color32::from_rgb(10, 16, 28),
                bg: Color32::from_rgb(18, 28, 44),
                card: Color32::from_rgb(26, 40, 62),
                card_alt: Color32::from_rgb(36, 54, 82),
                border: Color32::from_rgb(56, 78, 112),
                wire: Color32::from_rgb(112, 136, 170),
                accent: Color32::from_rgb(45, 212, 191),
                amp_mix: Color32::from_rgb(244, 114, 182),
                empty: Color32::from_rgb(76, 94, 122),
                text: Color32::from_rgb(236, 244, 252),
                muted: Color32::from_rgb(144, 164, 192),
                ok: Color32::from_rgb(52, 211, 153),
                warn: Color32::from_rgb(250, 204, 21),
                danger: Color32::from_rgb(248, 113, 113),
            },
            Self::DaylightLab => Palette {
                canvas: Color32::from_rgb(236, 240, 246),
                bg: Color32::from_rgb(245, 248, 252),
                card: Color32::from_rgb(255, 255, 255),
                card_alt: Color32::from_rgb(231, 237, 246),
                border: Color32::from_rgb(192, 203, 218),
                wire: Color32::from_rgb(118, 132, 152),
                accent: Color32::from_rgb(14, 116, 210),
                amp_mix: Color32::from_rgb(190, 24, 93),
                empty: Color32::from_rgb(164, 176, 192),
                text: Color32::from_rgb(20, 26, 36),
                muted: Color32::from_rgb(86, 98, 116),
                ok: Color32::from_rgb(22, 138, 66),
                warn: Color32::from_rgb(194, 108, 12),
                danger: Color32::from_rgb(205, 42, 42),
            },
        }
    }
}

/// Ordered startup/default LCD view choices across Desktop Suite (`Simplified | Original | Custom`).
pub const STARTUP_VIEW_OPTIONS: [(u8, &str); 3] = [
    (opengp150_core::STARTUP_VIEW_SIMPLIFIED, "Simplified"),
    (opengp150_core::STARTUP_VIEW_RIG_VIEW, "Original"),
    (opengp150_core::STARTUP_VIEW_CUSTOM, "Custom"),
];

/// Smooth sRGB interpolation between `a` and `b` (`t = 0.0 -> a`, `t = 1.0 -> b`).
/// Unlike `Color32::linear_multiply`, this produces predictable subtle tints on both dark and light themes.
pub fn mix_color32(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    Color32::from_rgb(
        (a.r() as f32 * inv + b.r() as f32 * t).round().clamp(0.0, 255.0) as u8,
        (a.g() as f32 * inv + b.g() as f32 * t).round().clamp(0.0, 255.0) as u8,
        (a.b() as f32 * inv + b.b() as f32 * t).round().clamp(0.0, 255.0) as u8,
    )
}

/// WCAG 2.1 relative luminance for an sRGB `Color32` in `[0.0, 1.0]`.
pub fn wcag_relative_luminance(c: Color32) -> f32 {
    fn ch(v: u8) -> f32 {
        let s = v as f32 / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
}

/// WCAG 2.1 contrast ratio between two opaque colors (`>= 1.0`, `>= 4.5` for normal text AA).
pub fn wcag_contrast_ratio(a: Color32, b: Color32) -> f32 {
    let la = wcag_relative_luminance(a);
    let lb = wcag_relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Picks the highest-contrast foreground ink (`>= 4.5:1` WCAG AA for every possible sRGB `bg`).
/// Prefers soft studio inks (`#0E1014` / `#FAFBFD`) when they clear `4.5:1`, falling back to
/// pure black/white so mid-luminance saturated colors (e.g. `#D84339`) still guarantee AA contrast.
pub fn wcag_contrast_fg(bg: Color32) -> Color32 {
    let soft_dark = Color32::from_rgb(14, 16, 20);
    let soft_light = Color32::from_rgb(250, 251, 253);
    let r_sd = wcag_contrast_ratio(bg, soft_dark);
    let r_sl = wcag_contrast_ratio(bg, soft_light);
    if r_sd >= 4.5 && r_sd >= r_sl {
        return soft_dark;
    }
    if r_sl >= 4.5 && r_sl >= r_sd {
        return soft_light;
    }
    if wcag_contrast_ratio(bg, Color32::BLACK) >= wcag_contrast_ratio(bg, Color32::WHITE) {
        Color32::BLACK
    } else {
        Color32::WHITE
    }
}

#[derive(Clone, Copy)]
struct Palette {
    canvas: Color32,
    bg: Color32,
    card: Color32,
    card_alt: Color32,
    border: Color32,
    wire: Color32,
    accent: Color32,
    amp_mix: Color32,
    empty: Color32,
    text: Color32,
    muted: Color32,
    ok: Color32,
    warn: Color32,
    danger: Color32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WorkspaceView {
    Rig,
    Vault,
    Stomps,
    MidiMap,
    Inspector,
    System,
}

impl WorkspaceView {
    fn id(self) -> &'static str {
        match self {
            Self::Rig => "rig",
            Self::Vault => "vault",
            Self::Stomps => "stomps",
            Self::MidiMap => "midi_map",
            Self::Inspector => "inspector",
            Self::System => "system",
        }
    }
    fn from_id(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "vault" => Self::Vault,
            "stomps" => Self::Stomps,
            "midi_map" => Self::MidiMap,
            "inspector" => Self::Inspector,
            "system" => Self::System,
            _ => Self::Rig,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SidebarTab {
    Presets,
    Models,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SystemTab {
    Global,
    GlobalEq,
    TunerDrum,
    Setlists,
    CtrlMap,
    CustomFw,
    Firmware,
    SysExLog,
}

impl SystemTab {
    fn id(self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::GlobalEq => "global_eq",
            Self::TunerDrum => "tuner_drum",
            Self::Setlists => "setlists",
            Self::CtrlMap => "ctrl_map",
            Self::CustomFw => "custom_fw",
            Self::Firmware => "firmware",
            Self::SysExLog => "sysex_log",
        }
    }
    fn from_id(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "global_eq" => Self::GlobalEq,
            "tuner_drum" => Self::TunerDrum,
            "setlists" => Self::Setlists,
            "ctrl_map" => Self::CtrlMap,
            "custom_fw" => Self::CustomFw,
            "firmware" => Self::Firmware,
            "sysex_log" => Self::SysExLog,
            _ => Self::Global,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToastKind {
    Info,
    Success,
    Warn,
    Error,
}

/// Persistent Desktop Suite preferences saved cleanly across restarts (`ui_prefs.json`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct DesktopPrefs {
    pub ui_scale: f32,
    pub theme: String,
    pub workspace_view: String,
    pub system_tab: String,
    pub show_sidebar: bool,
    pub midi_view_visual: bool,
    pub ir_taps: u16,
    pub sample_rate: u32,
    pub global_filter_idx: u8,
    pub global_collapsed: [bool; 6],
    pub last_dir: Option<String>,
}

impl Default for DesktopPrefs {
    fn default() -> Self {
        Self {
            ui_scale: 1.0,
            theme: ThemeKind::DarkStudio.id().to_string(),
            workspace_view: WorkspaceView::Rig.id().to_string(),
            system_tab: SystemTab::Global.id().to_string(),
            show_sidebar: true,
            midi_view_visual: true,
            ir_taps: 1024,
            sample_rate: 48_000,
            global_filter_idx: 0,
            global_collapsed: [false; 6],
            last_dir: None,
        }
    }
}

impl DesktopPrefs {
    pub fn sanitized(mut self) -> Self {
        self.ui_scale = clamp_ui_scale(self.ui_scale);
        self.theme = ThemeKind::from_id(&self.theme).id().to_string();
        self.workspace_view = WorkspaceView::from_id(&self.workspace_view).id().to_string();
        self.system_tab = SystemTab::from_id(&self.system_tab).id().to_string();
        self.ir_taps = match self.ir_taps {
            512 | 1024 | 2048 => self.ir_taps,
            _ => 1024,
        };
        self.sample_rate = if self.sample_rate < 46_000 { 44_100 } else { 48_000 };
        self.global_filter_idx = self.global_filter_idx.min(5);
        self
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(&self.clone().sanitized()).unwrap_or_default()
    }

    pub fn from_json_or_default(s: &str) -> Self {
        serde_json::from_str::<Self>(s)
            .map(Self::sanitized)
            .unwrap_or_default()
    }

    pub fn load_from_path(path: &std::path::Path) -> Self {
        if let Ok(txt) = std::fs::read_to_string(path) {
            return Self::from_json_or_default(&txt);
        }
        Self::default()
    }

    pub fn save_to_path(&self, path: &std::path::Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(path, self.to_json()).map_err(|e| e.to_string())
    }
}

/// Returns `true` when remote telemetry / poll updates must be deferred to avoid
/// snapping back an active knob/slider drag or very recent local edit.
pub fn should_defer_remote_poll(
    is_using_pointer: bool,
    has_pending_drag_updates: bool,
    last_drag_ms: Option<u64>,
    last_ui_edit_ms: Option<u64>,
) -> bool {
    is_using_pointer
        || has_pending_drag_updates
        || last_drag_ms.is_some_and(|ms| ms < 800)
        || last_ui_edit_ms.is_some_and(|ms| ms < 800)
}

/// Steps a preset slot (`1..=199`) cleanly by `delta` (`-1` for `[`, `+1` for `]`).
pub fn step_preset_slot(cur: u16, delta: i32) -> u16 {
    let min_s = PRESET_SLOT_MIN as i32;
    let max_s = PRESET_SLOT_MAX as i32;
    let next = (normalize_preset_slot(cur) as i32 + delta).clamp(min_s, max_s);
    next as u16
}

#[derive(Debug, Clone, PartialEq)]
pub struct TopBarLayout {
    /// `[x, y, w, h]` for Row 1 (Transport, Preset, Live Meters & Connection).
    pub row1_rect: [f32; 4],
    /// `[x, y, w, h]` for Row 2 (Workspace Navigation Tabs).
    pub row2_rect: [f32; 4],
    pub total_height: f32,
}

/// Computes strictly disjoint Row 1 (Transport & Connection) and Row 2 (Navigation Tabs) strips
/// so header controls never collide or paint over navigation tabs at any window width or DPI scale.
pub fn compute_top_bar_layout(avail_w: f32, ui_scale: f32) -> TopBarLayout {
    let w = avail_w.max(320.0);
    let _s = clamp_ui_scale(ui_scale);
    let row1_h = 34.0_f32;
    let gap = 4.0_f32;
    let row2_y = row1_h + gap;
    let row2_h = 30.0_f32;
    TopBarLayout {
        row1_rect: [0.0, 0.0, w, row1_h],
        row2_rect: [0.0, row2_y, w, row2_h],
        total_height: row2_y + row2_h,
    }
}

/// Computes `(cols, card_w)` for Parameter Deck grids so `cols * card_w + (cols - 1) * 8.0 <= avail_w`.
pub fn compute_param_grid_layout(avail_w: f32) -> (usize, f32) {
    let min_card_w = 136.0_f32;
    let gap = 8.0_f32;
    // Reserve 14px so vertical scrollbar never slices the rightmost column (e.g. Presence).
    let usable = (avail_w - 14.0).max(min_card_w);
    let cols = if usable < min_card_w * 2.0 + gap {
        1
    } else {
        (((usable + gap) / (min_card_w + gap)).floor() as usize).clamp(2, 6)
    };
    let card_w = ((usable - gap * (cols as f32 - 1.0)) / cols as f32).floor();
    (cols, card_w.max(min_card_w))
}

/// Computes deterministic flat-aligned cell `Rect`s for one grid row inside `row_rect` so every
/// card in the row shares exact `top == row_rect.top()` and `height == row_rect.height()` (0px staircase drift).
pub fn compute_param_row_rects(
    row_rect: Rect,
    count: usize,
    cols: usize,
    card_w: f32,
    gap: f32,
) -> Vec<Rect> {
    let n = count.min(cols.max(1));
    (0..n)
        .map(|col| {
            let x = row_rect.left() + (col as f32) * (card_w + gap);
            Rect::from_min_size(Pos2::new(x, row_rect.top()), Vec2::new(card_w, row_rect.height()))
        })
        .collect()
}

/// Computes responsive `(cols, card_w)` for the Stomp Deck (`4` cols wide, `3` medium, `2` compact).
pub fn compute_stomp_grid_layout(avail_w: f32) -> (usize, f32) {
    let gap = 10.0_f32;
    let cols = if avail_w >= 660.0 {
        4
    } else if avail_w >= 480.0 {
        3
    } else {
        2
    };
    let usable = avail_w.max(300.0);
    let card_w = ((usable - gap * (cols as f32 - 1.0)) / cols as f32).floor();
    (cols, card_w.max(132.0))
}

/// Computes responsive `(cols, tile_w)` for `System -> EXP / FS Assign` hardware mode cards.
pub fn compute_exp_mode_grid_layout(avail_w: f32) -> (usize, f32) {
    let gap = 8.0_f32;
    let cols = if avail_w >= 720.0 {
        3
    } else if avail_w >= 440.0 {
        2
    } else {
        1
    };
    let usable = avail_w.max(220.0);
    let tile_w = ((usable - gap * (cols as f32 - 1.0)) / cols as f32).floor();
    (cols, tile_w.max(180.0))
}

fn is_disconnect_err(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    lower.contains("disconnected")
        || lower.contains("shutting down")
        || lower.contains("timed out")
        || lower.contains("timeout")
        || lower.contains("broken pipe")
        || lower.contains("send")
        || lower.contains("not connected")
}

/// Computes `(step_w, content_w)` for the Signal Path canvas so all blocks scale cleanly down
/// to `76 px` minimum tile width, or scroll smoothly horizontally without clipping `IN`/`OUT`.
pub fn compute_signal_chain_step_w(avail_w: f32, extra_cols: f32) -> (f32, f32) {
    let cols = extra_cols.max(1.0);
    let edge_pad = 96.0_f32;
    let step_w = ((avail_w - edge_pad) / cols).clamp(76.0, 96.0);
    let content_w = (cols * step_w + edge_pad).max(avail_w);
    (step_w, content_w)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainLayout {
    pub pre_slots: Vec<usize>,
    pub lane_a_slots: Vec<usize>,
    pub amp_mix_slot: Option<usize>,
    pub post_slots: Vec<usize>,
}

/// Splits the active chain into serial pre, dual-parallel `AMP MIX` (`AMP A` || `AMP B -> Mix`),
/// and serial post segments for Studio Grid routing visualization.
pub fn build_chain_layout(preset: &Preset) -> ChainLayout {
    let ordered: Vec<usize> = preset.order.iter().map(|&s| (s as usize).min(11)).collect();
    let mix_pos = ordered.iter().position(|&s| {
        let m = &preset.modules[s];
        m.enabled && opengp150_core::is_amp_mix_effect(m.effect_id, s)
    });
    if let Some(mp) = mix_pos {
        ChainLayout {
            pre_slots: ordered[..mp].to_vec(),
            lane_a_slots: Vec::new(),
            amp_mix_slot: Some(ordered[mp]),
            post_slots: ordered[mp + 1..].to_vec(),
        }
    } else {
        ChainLayout {
            pre_slots: ordered,
            lane_a_slots: Vec::new(),
            amp_mix_slot: None,
            post_slots: Vec::new(),
        }
    }
}

pub fn block_color(effect_id: u32, slot_idx: usize) -> Color32 {
    if opengp150_core::is_effect_empty(effect_id) {
        return Color32::from_rgb(0x4A, 0x4E, 0x58);
    }
    if opengp150_core::is_amp_mix_effect(effect_id, slot_idx) {
        return Color32::from_rgb(0xEC, 0x40, 0x7A);
    }
    match effect_category_from_id(effect_id, slot_idx) {
        0 | 1 | 5 => Color32::from_rgb(0xE8, 0xC5, 0x47), // Dynamics / Wah / Gate
        2 => Color32::from_rgb(0xF5, 0x82, 0x20),         // Drive / Dist / Fuzz
        3 | 4 => Color32::from_rgb(0xE5, 0x39, 0x35),     // NAM / Amp
        6 => Color32::from_rgb(0xD8, 0x43, 0x39),         // Cab / IR
        7 => Color32::from_rgb(0x26, 0xA6, 0x9A),         // EQ
        8 => Color32::from_rgb(0x29, 0xB6, 0xF6),         // Modulation
        9 => Color32::from_rgb(0x43, 0xD1, 0x58),         // Delay
        10 => Color32::from_rgb(0xFF, 0x70, 0x43),        // Reverb
        12 => Color32::from_rgb(0xEC, 0x40, 0x7A),        // Amp Mix
        opengp150_core::CAT_USB_FX_LOOP => Color32::from_rgb(64, 230, 214), // USB FX Loop
        _ => Color32::from_rgb(0x9C, 0xA3, 0xAF),         // Volume
    }
}

fn category_group_title(cat: usize) -> &'static str {
    match cat {
        0 => "Dynamics / Comp",
        1 => "Wah / Filter",
        2 => "Drive / Distortion",
        3 => "NAM Neural Amps",
        4 => "Whitebox Amps",
        5 => "Noise Gate / Exp",
        6 => "Cab / IR Loader",
        7 => "EQ",
        8 => "Modulation",
        9 => "Delay",
        10 => "Reverb",
        12 => "Amp Mix (Dual A/B)",
        opengp150_core::CAT_USB_FX_LOOP => "USB FX Loop",
        _ => "Volume",
    }
}

struct LogLine {
    dir: &'static str,
    summary: String,
    hex_preview: String,
}

pub struct OpenGp150App {
    db: &'static EffectsDb,
    theme: ThemeKind,
    ui_scale: f32,
    ports: Vec<PortPair>,
    selected_port: Option<String>,
    ble_devices: Vec<BleDeviceInfo>,
    selected_ble: Option<String>,
    ble_scan_rx: Option<mpsc::Receiver<Result<Vec<BleDeviceInfo>, String>>>,
    ble_connect_rx: Option<mpsc::Receiver<Result<Link, String>>>,
    usb_connect_rx: Option<mpsc::Receiver<Result<(TargetLink, UsbHydrateSnapshot), String>>>,
    usb_scan_rx: Option<mpsc::Receiver<Result<Vec<PortPair>, String>>>,
    ir_cfg_rx: Option<mpsc::Receiver<(Box<TargetLink>, Result<AudioEngineConfig, String>)>>,
    port_poll_rx: Option<mpsc::Receiver<Vec<PortPair>>>,
    device_popover_open: bool,
    device_popover_anchor: Pos2,
    auto_reconnect_usb: bool,
    user_disconnected: bool,
    rig_looper_open: bool,
    global_midi_learn_mode: bool,
    midi_map_advanced: bool,
    midi_easy_slot: usize,
    quick_guide_open: bool,
    quick_guide_tab: u8,
    quick_guide_search: String,
    quick_guide_cat: u8,
    link: Option<TargetLink>,
    demo_mode: bool,
    midi_test_ch: u8,
    midi_test_cc: u8,
    midi_test_val: u8,

    preset: Preset,
    target_slot: u16,
    name_draft: String,
    selected_slot_idx: usize,
    fx_search: String,

    workspace_view: WorkspaceView,
    show_sidebar: bool,
    sidebar_auto_checked: bool,
    sidebar_tab: SidebarTab,
    system_tab: SystemTab,
    preset_search: String,
    model_search: String,
    show_favorites_only: bool,
    favorite_fx: HashSet<u32>,
    cached_preset_names: Vec<Option<String>>,
    undo_stack: Vec<Preset>,
    redo_stack: Vec<Preset>,
    preset_dirty: bool,
    clipboard_block: Option<(ModuleState, u8)>,
    empty_picker_slot: Option<usize>,
    tap_times: Vec<std::time::Instant>,

    lib_kind: LibraryKind,
    lib_slots: Vec<SlotEntry>,
    nam_slot_names: Vec<(bool, String)>,
    cab_slot_names: Vec<(bool, String)>,
    cab_ir_previews: Vec<Option<Vec<f32>>>,
    upload_slot: u16,
    upload_name: String,
    upload_file_path: Option<PathBuf>,
    upload_payload: Option<Vec<u8>>,
    pending_sequential: Option<SequentialRig>,
    pending_seq_cab: Option<(u16, String, Vec<u8>, bool)>,
    user_fx_slots: Vec<opengp150_core::UserFxSlotSummary>,
    user_fx_upload_slot: u8,
    user_fx_upload_cat: u8,
    user_fx_assign_chain: u8,

    custom_info: Option<CustomFwInfo>,
    custom_telemetry: Option<CustomTelemetry>,
    custom_nam_diag: Option<CustomNamDiag>,
    custom_ext_diag: Option<CustomExtDiag>,
    custom_dsp_report: Option<CustomDspTestReport>,
    audio_cfg: AudioEngineConfig,
    whitebox: WhiteboxSpec,
    whitebox_name: String,
    whitebox_text: String,
    whitebox_text_err: Option<String>,
    whitebox_inspect_choice: usize,
    whitebox_auto_seed: bool,
    global: GlobalSettings,
    scenes: PresetScenes,
    looper: LooperStatus,
    tuner: TunerState,
    drum: DrumState,
    ctrl_map: PresetControlMap,
    midi_cfg: PresetMidiConfig,
    midi_diag: MidiDiagSnapshot,
    midi_learn: MidiLearnState,
    selected_stomp_idx: usize,
    last_midi_rx_total: u64,
    midi_view_visual: bool,
    visual_action_cat: u8,
    visual_ab_pick_b: bool,
    visual_cc_map_idx: usize,
    midi_rx_flash_until: Option<std::time::Instant>,
    bt_bridge_devices: Vec<BleDeviceInfo>,
    bt_bridge_selected: Option<String>,
    bt_bridge_scan_rx: Option<mpsc::Receiver<Result<Vec<BleDeviceInfo>, String>>>,
    bt_bridge_connect_rx: Option<mpsc::Receiver<Result<(BleMidiBridge, mpsc::Receiver<Vec<u8>>), String>>>,
    bt_bridge: Option<BleMidiBridge>,
    bt_bridge_msg_rx: Option<mpsc::Receiver<Vec<u8>>>,
    bt_bridge_fwd_count: u64,
    exp_cal_step: u8,
    exp_cal_target: u8,
    exp_preview_pos: f32,
    auto_trim_until: Option<std::time::Instant>,
    auto_trim_peak: f32,
    auto_trim_live_peak: f32,
    auto_trim_msg: String,
    pending_factory_reset_scope: Option<u8>,
    last_fault_status: Option<String>,
    setlist_bank: opengp150_core::setlist::SetlistBank,
    setlist_edit_idx: usize,
    setlist_name_draft: String,
    new_song_name: String,
    new_song_preset: u8,
    new_song_scene: u8,
    new_song_bpm: u16,
    ogp_share_code_open: bool,
    ogp_share_code_buf: String,
    ogp_missing_assets: Vec<String>,

    firmware: Option<FirmwarePackage>,
    firmware_path: Option<PathBuf>,
    fw_progress: f32,
    fw_stage_msg: String,
    fw_status: Option<FwUpdateStatus>,
    fw_flash_rx: Option<std::sync::mpsc::Receiver<FwFlashEvent>>,
    lib_upload: Option<LibUploadJob>,
    ota_rx: Option<std::sync::mpsc::Receiver<OtaEvent>>,
    ota_reconnect_rx: Option<std::sync::mpsc::Receiver<Result<Link, String>>>,
    ota_state: crate::ota::OtaCheckState,
    ota_release: Option<crate::ota::OtaReleaseInfo>,
    ota_latest_release: Option<crate::ota::OtaReleaseInfo>,
    ota_startup_checked: bool,
    ota_check_silent: bool,
    ota_progress: f32,
    ota_msg: String,
    ota_auto_flash: bool,
    ota_expected_version: Option<String>,
    ota_flash_error: Option<String>,
    bt_enabled: bool,
    bt_audio_connected: bool,
    ble_connected: bool,

    status_msg: String,
    logs: Vec<LogLine>,
    last_sync_at: std::time::Instant,
    sync_tick: u32,
    meter_clip_until: Option<std::time::Instant>,
    last_ui_edit_at: Option<std::time::Instant>,
    last_drag_send_at: Option<std::time::Instant>,
    deferred_drag_updates: Vec<(usize, u8, f32)>,
    preset_name_scan_next: Option<u16>,
    shutdown_done: bool,
    consecutive_link_errors: u8,
    drag_chain_pos: Option<usize>,
    amp_mix_tab: u8,
    cab_mic_tab: u8,
    peq_band_tab: u8,
    cab_drag_mic: Option<u8>,
    custom_lcd_screens: [CustomLcdLayout; opengp150_core::CUSTOM_LCD_SCREEN_COUNT],
    custom_lcd_active_screen: usize,
    custom_lcd_preview_page: u8,
    custom_lcd_preview_cache: Option<(u64, egui::TextureHandle)>,
    global_filter_idx: u8,
    global_collapsed: [bool; 6],
    last_dir: Option<PathBuf>,
    last_title: String,
    last_toast_src: String,
    toast: Option<(String, ToastKind, std::time::Instant)>,
    qa_shots: Option<DesktopQaShotRunner>,
}

struct UsbHydrateSnapshot {
    preset: Option<Result<Preset, String>>,
    custom_info: Option<CustomFwInfo>,
    custom_telemetry: Option<CustomTelemetry>,
    custom_nam_diag: Option<CustomNamDiag>,
    custom_dsp_report: Option<CustomDspTestReport>,
    audio_cfg: Option<AudioEngineConfig>,
    whitebox: Option<WhiteboxSpec>,
    global: Option<GlobalSettings>,
    tuner: Option<TunerState>,
    drum: Option<DrumState>,
    ctrl_map: Option<PresetControlMap>,
    stomp_cfg: Option<(u8, [opengp150_core::midi::StompAssign; opengp150_core::midi::STOMP_SLOT_COUNT])>,
    cc_maps: Option<(MidiLearnState, [opengp150_core::midi::MidiCcParamMap; opengp150_core::midi::MIDI_CC_MAP_COUNT])>,
    midi_diag: Option<MidiDiagSnapshot>,
    bt_diag: Option<[u8; 32]>,
    slot_long_names: Option<(Vec<(bool, String)>, Vec<(bool, String)>)>,
    scenes: Option<PresetScenes>,
    looper: Option<LooperStatus>,
    custom_lcd_screens: [Option<CustomLcdLayout>; opengp150_core::CUSTOM_LCD_SCREEN_COUNT],
    lib_slots: Option<Vec<SlotEntry>>,
}

fn hydrate_usb_link(target: &mut TargetLink, lib_kind: LibraryKind) -> UsbHydrateSnapshot {
    let mut snap = UsbHydrateSnapshot {
        preset: None,
        custom_info: None,
        custom_telemetry: None,
        custom_nam_diag: None,
        custom_dsp_report: None,
        audio_cfg: None,
        whitebox: None,
        global: None,
        tuner: None,
        drum: None,
        ctrl_map: None,
        stomp_cfg: None,
        cc_maps: None,
        midi_diag: None,
        bt_diag: None,
        slot_long_names: None,
        scenes: None,
        looper: None,
        custom_lcd_screens: [None; opengp150_core::CUSTOM_LCD_SCREEN_COUNT],
        lib_slots: None,
    };
    if target.session_mode() == Some(0) {
        return snap;
    }
    snap.preset = Some(target.read_preset(None));
    snap.custom_info = target.custom_info().ok();
    if snap.custom_info.is_some() {
        snap.custom_telemetry = target.custom_telemetry().ok();
        snap.custom_nam_diag = target.read_nam_diag().ok();
        snap.custom_dsp_report = target.custom_dsp_test(None, 8).ok();
        snap.audio_cfg = target.get_audio_cfg().ok();
        snap.whitebox = target.get_whitebox().ok();
        snap.global = target.get_global().ok();
        snap.tuner = target.get_tuner().ok();
        snap.drum = target.get_drum().ok();
        snap.ctrl_map = target.get_ctrl_map().ok();
        snap.stomp_cfg = target.get_stomp_config().ok();
        snap.cc_maps = target.get_cc_maps().ok();
        snap.midi_diag = target.get_midi_diag().ok();
        snap.bt_diag = target.bt_diag().ok();
        snap.slot_long_names = target.read_slot_long_names().ok();
        snap.scenes = target.get_scenes().ok();
        snap.looper = target.get_looper_status().ok();
        for sid in 0..opengp150_core::CUSTOM_LCD_SCREEN_COUNT {
            snap.custom_lcd_screens[sid] = target.get_custom_lcd_layout_screen(sid as u8).ok();
        }
    }
    snap.lib_slots = target.read_library_slots(lib_kind).ok();
    snap
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum QaSuiteMode {
    Default,
    PolishBefore,
    PolishAfter,
    Overhaul,
    CommunityUpdate,
}

struct DesktopQaShotRunner {
    out_dir: PathBuf,
    mode: QaSuiteMode,
    step: usize,
    phase: u8, // 0=configure+resize, 1=wait_settle, 2=request_shot, 3=wait_event
    settle_frames: u8,
    whitebox_scroll_to_bottom: bool,
}

impl DesktopQaShotRunner {
    fn total_steps(&self) -> usize {
        match self.mode {
            QaSuiteMode::Default => 16,
            QaSuiteMode::PolishBefore => 5,
            QaSuiteMode::PolishAfter => 7,
            QaSuiteMode::Overhaul => 13,
            QaSuiteMode::CommunityUpdate => 4,
        }
    }
    fn new(out_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&out_dir);
        let mode = match std::env::var("OPENGP150_QA_SUITE").as_deref() {
            Ok("polish_before") => QaSuiteMode::PolishBefore,
            Ok("polish_after") => QaSuiteMode::PolishAfter,
            Ok("overhaul") => QaSuiteMode::Overhaul,
            Ok("community_update") => QaSuiteMode::CommunityUpdate,
            _ => QaSuiteMode::Default,
        };
        Self {
            out_dir,
            mode,
            step: 0,
            phase: 0,
            settle_frames: 0,
            whitebox_scroll_to_bottom: false,
        }
    }
    fn filename(&self, step: usize) -> &'static str {
        if self.mode == QaSuiteMode::CommunityUpdate {
            return match step {
                0 => "suite_amp_grouped.png",
                1 => "suite_pitch_fx.png",
                2 => "suite_fs_modes_hybrid.png",
                _ => "suite_quick_guide.png",
            };
        }
        if self.mode == QaSuiteMode::Overhaul {
            return match step {
                0 => "amp_1024x680_dark.png",
                1 => "amp_1366x820_dark.png",
                2 => "amp_1680x960_dark.png",
                3 => "cab_1024x680_dark.png",
                4 => "cab_1366x820_dark.png",
                5 => "cab_1680x960_dark.png",
                6 => "cab_1366x820_daylight.png",
                7 => "nam_1366x820_dark.png",
                8 => "stomp_1366x820_dark.png",
                9 => "midi_1366x820_dark.png",
                10 => "inspector_1366x820_dark.png",
                11 => "global_eq_1366x820_dark.png",
                _ => "amp_1366x820_daylight.png",
            };
        }
        if self.mode == QaSuiteMode::PolishBefore {
            return match step {
                0 => "rig_dual_amp.png",
                1 => "popover_theme.png",
                2 => "midi_mapper.png",
                3 => "stomp_deck.png",
                _ => "global_eq.png",
            };
        }
        if self.mode == QaSuiteMode::PolishAfter {
            return match step {
                0 => "rig_dual_amp.png",
                1 => "popover_theme_amber.png",
                2 => "popover_theme_daylight.png",
                3 => "midi_mapper_easy.png",
                4 => "midi_mapper_advanced.png",
                5 => "stomp_deck.png",
                _ => "global_eq.png",
            };
        }
        match step {
            0 => "01_rig_1280_dark.png",
            1 => "02_rig_920_amber.png",
            2 => "03_whitebox_top_1280.png",
            3 => "04_whitebox_bottom_1280.png",
            4 => "05_custom_lcd_maker_1280.png",
            5 => "06_custom_lcd_maker_920.png",
            6 => "07_global_settings_1280_dark.png",
            7 => "08_global_settings_920_light.png",
            8 => "09_nam_vault_1280.png",
            9 => "10_cab_ir_1280.png",
            10 => "11_stomps_2x6_1280.png",
            11 => "12_exp_ctrl_map_1280.png",
            12 => "13_setlists_1280.png",
            13 => "14_looper_drum_1280.png",
            14 => "15_ogp_tools_1280.png",
            _ => "16_rig_1280_light.png",
        }
    }
}

impl Default for OpenGp150App {
    fn default() -> Self {
        let db = effects_db();
        let preset = Preset::demo_default(db);
        let name_draft = preset.name.clone();
        let ports = discover_ports().unwrap_or_default();
        let selected_port = ports
            .iter()
            .find(|p| p.is_gp150)
            .or_else(|| ports.first())
            .map(|p| p.display_name.clone());
        let demo_mode = true;
        let has_gp150 = ports.iter().any(|p| p.is_gp150);
        let status_msg = if has_gp150 {
            "GP-150 USB-MIDI port detected. Connecting to OpenGP150...".to_string()
        } else {
            "No GP-150 hardware detected — running in Demo / Offline Workstation mode.".to_string()
        };
        let mut cached_preset_names = vec![None; PRESET_SLOT_MAX as usize + 1];
        if (preset.slot as usize) < cached_preset_names.len() {
            cached_preset_names[preset.slot as usize] = Some(preset.name.clone());
        }

        let prefs = load_desktop_prefs();
        let saved_theme = ThemeKind::from_id(&prefs.theme);
        let saved_view = WorkspaceView::from_id(&prefs.workspace_view);
        let saved_sys_tab = SystemTab::from_id(&prefs.system_tab);
        let mut init_audio_cfg = AudioEngineConfig::default();
        init_audio_cfg.ir_taps = prefs.ir_taps;
        init_audio_cfg.sample_rate = prefs.sample_rate;
        let mut init_global = GlobalSettings::defaults();
        init_global.ir_taps_pref = match prefs.ir_taps {
            512 => 0,
            2048 => 2,
            _ => 1,
        };
        let mut app = Self {
            db,
            theme: saved_theme,
            ui_scale: prefs.ui_scale,
            ports,
            selected_port,
            link: None,
            demo_mode,
            preset,
            target_slot: PRESET_SLOT_MIN,
            name_draft,
            selected_slot_idx: 4, // AMP default focus
            fx_search: String::new(),
            workspace_view: saved_view,
            show_sidebar: prefs.show_sidebar,
            sidebar_auto_checked: false,
            sidebar_tab: SidebarTab::Presets,
            system_tab: saved_sys_tab,
            preset_search: String::new(),
            model_search: String::new(),
            show_favorites_only: false,
            favorite_fx: HashSet::new(),
            cached_preset_names,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            preset_dirty: false,
            clipboard_block: None,
            empty_picker_slot: None,
            tap_times: Vec::new(),
            lib_kind: LibraryKind::CabIr,
            lib_slots: (0..20)
                .map(|i| SlotEntry {
                    index: i,
                    occupied: false,
                    name: String::new(),
                })
                .collect(),
            nam_slot_names: (0..NAM_BANK).map(|_| (false, String::new())).collect(),
            cab_slot_names: (0..CAB_IR_BANK).map(|_| (false, String::new())).collect(),
            cab_ir_previews: vec![None; CAB_IR_BANK],
            upload_slot: 0,
            upload_name: "CustomIR".to_string(),
            upload_file_path: None,
            upload_payload: None,
            pending_sequential: None,
            pending_seq_cab: None,
            user_fx_slots: (0..opengp150_core::USER_FX_SLOTS)
                .map(|i| opengp150_core::UserFxSlotSummary::empty(i as u8))
                .collect(),
            user_fx_upload_slot: 0,
            user_fx_upload_cat: opengp150_core::USER_FX_CAT_DST,
            user_fx_assign_chain: 2,
            custom_info: None,
            custom_telemetry: None,
            custom_nam_diag: None,
            custom_ext_diag: None,
            custom_dsp_report: None,
            audio_cfg: init_audio_cfg,
            whitebox: WhiteboxSpec::preset(0),
            whitebox_name: "Brit Gold 50".to_string(),
            whitebox_text: export_whitebox_netlist_text(&WhiteboxSpec::preset(0)),
            whitebox_text_err: None,
            whitebox_inspect_choice: 0,
            whitebox_auto_seed: false,
            global: init_global,
            scenes: PresetScenes::default(),
            looper: LooperStatus::default(),
            tuner: TunerState::default(),
            drum: DrumState::default(),
            ctrl_map: PresetControlMap::default(),
            midi_cfg: PresetMidiConfig::defaults(),
            midi_diag: MidiDiagSnapshot::default(),
            midi_learn: MidiLearnState::Idle,
            selected_stomp_idx: 0,
            last_midi_rx_total: 0,
            midi_view_visual: prefs.midi_view_visual,
            visual_action_cat: 0,
            visual_ab_pick_b: false,
            visual_cc_map_idx: 0,
            midi_rx_flash_until: None,
            bt_bridge_devices: Vec::new(),
            bt_bridge_selected: None,
            bt_bridge_scan_rx: None,
            bt_bridge_connect_rx: None,
            bt_bridge: None,
            bt_bridge_msg_rx: None,
            bt_bridge_fwd_count: 0,
            exp_cal_step: 0,
            exp_cal_target: 0,
            exp_preview_pos: 0.5,
            auto_trim_until: None,
            auto_trim_peak: 0.0,
            auto_trim_live_peak: 0.0,
            auto_trim_msg: String::new(),
            pending_factory_reset_scope: None,
            last_fault_status: None,
            setlist_bank: opengp150_core::setlist::SetlistBank::empty(),
            setlist_edit_idx: 0,
            setlist_name_draft: String::new(),
            new_song_name: String::new(),
            new_song_preset: 1,
            new_song_scene: 0,
            new_song_bpm: 0,
            ogp_share_code_open: false,
            ogp_share_code_buf: String::new(),
            ogp_missing_assets: Vec::new(),
            firmware: None,
            firmware_path: None,
            fw_progress: 0.0,
            fw_stage_msg: String::new(),
            fw_status: None,
            fw_flash_rx: None,
            lib_upload: None,
            ota_rx: None,
            ota_reconnect_rx: None,
            ota_state: crate::ota::OtaCheckState::Disconnected,
            ota_release: None,
            ota_latest_release: None,
            ota_startup_checked: false,
            ota_check_silent: false,
            ota_progress: 0.0,
            ota_msg: String::new(),
            ota_auto_flash: false,
            ota_expected_version: None,
            ota_flash_error: None,
            bt_enabled: false,
            bt_audio_connected: false,
            ble_connected: false,
            status_msg,
            logs: Vec::new(),
            last_sync_at: std::time::Instant::now(),
            sync_tick: 0,
            meter_clip_until: None,
            last_ui_edit_at: None,
            last_drag_send_at: None,
            deferred_drag_updates: Vec::new(),
            preset_name_scan_next: None,
            shutdown_done: false,
            consecutive_link_errors: 0,
            drag_chain_pos: None,
            amp_mix_tab: 0,
            cab_mic_tab: 0,
            peq_band_tab: 0,
            cab_drag_mic: None,
            custom_lcd_screens: [
                CustomLcdLayout::default_for_screen(opengp150_core::CUSTOM_LCD_SCREEN_HOME),
                CustomLcdLayout::default_for_screen(opengp150_core::CUSTOM_LCD_SCREEN_FX_EDIT),
                CustomLcdLayout::default_for_screen(opengp150_core::CUSTOM_LCD_SCREEN_STOMP),
            ],
            custom_lcd_active_screen: 0,
            custom_lcd_preview_page: 0,
            custom_lcd_preview_cache: None,
            global_filter_idx: prefs.global_filter_idx,
            global_collapsed: prefs.global_collapsed,
            last_dir: prefs.last_dir.map(PathBuf::from),
            last_title: String::new(),
            last_toast_src: String::new(),
            toast: None,
            qa_shots: None,
            ble_devices: Vec::new(),
            selected_ble: None,
            ble_scan_rx: None,
            ble_connect_rx: None,
            usb_connect_rx: None,
            usb_scan_rx: None,
            ir_cfg_rx: None,
            port_poll_rx: None,
            device_popover_open: false,
            device_popover_anchor: Pos2::new(1260.0, 44.0),
            auto_reconnect_usb: true,
            user_disconnected: false,
            rig_looper_open: false,
            global_midi_learn_mode: false,
            midi_map_advanced: false,
            midi_easy_slot: 0,
            quick_guide_open: false,
            quick_guide_tab: 0,
            quick_guide_search: String::new(),
            quick_guide_cat: 0,
            midi_test_ch: 1,
            midi_test_cc: 21,
            midi_test_val: 127,
        };
        #[cfg(not(test))]
        if std::env::var("OPENGP150_QA_SUITE").is_err() {
            app.start_usb_port_poller();
            if has_gp150 {
                app.connect_hardware();
            }
        }
        app
    }
}

impl OpenGp150App {
    fn push_log(&mut self, dir: &'static str, summary: String, sysex: &[u8]) {
        let hex_preview = sysex
            .iter()
            .take(24)
            .map(|b| format!("{b:02x}"))
            .collect::<Vec<_>>()
            .join(" ");
        let suffix = if sysex.len() > 24 {
            format!(" ... ({} bytes)", sysex.len())
        } else {
            format!(" ({} bytes)", sysex.len())
        };
        self.logs.push(LogLine {
            dir,
            summary,
            hex_preview: format!("{hex_preview}{suffix}"),
        });
        if self.logs.len() > 120 {
            self.logs.drain(0..20);
        }
    }

    fn log_wire_command(&mut self, sub: u8, cmd: u32, payload: &[u8], summary: &str) {
        if let Ok(raw) = frames(sub, cmd, payload, 1, 0x78)
            && let Some(first) = raw.first()
            && let Ok(syx) = to_sysex(first)
        {
            self.push_log("TX", summary.to_string(), &syx);
        }
    }

    fn cache_current_preset_name(&mut self) {
        let s = normalize_preset_slot(self.preset.slot) as usize;
        if s < self.cached_preset_names.len() {
            self.cached_preset_names[s] = Some(self.preset.name.clone());
        }
    }

    fn push_undo(&mut self) {
        if self.undo_stack.len() >= 32 {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(self.preset.clone());
        self.redo_stack.clear();
        self.preset_dirty = true;
    }

    fn undo(&mut self) {
        if let Some(prev) = self.undo_stack.pop() {
            self.redo_stack.push(self.preset.clone());
            self.restore_preset_snapshot(prev);
            self.status_msg = "Undo applied.".to_string();
        }
    }

    fn redo(&mut self) {
        if let Some(next) = self.redo_stack.pop() {
            self.undo_stack.push(self.preset.clone());
            self.restore_preset_snapshot(next);
            self.status_msg = "Redo applied.".to_string();
        }
    }

    fn restore_preset_snapshot(&mut self, snap: Preset) {
        self.last_ui_edit_at = Some(std::time::Instant::now());
        let old = self.preset.clone();
        self.preset = snap.clone();
        self.name_draft = snap.name.clone();
        self.preset_dirty = true;
        if let Some(link) = self.link.as_mut() {
            if old.order != snap.order {
                let _ = link.set_chain_order(&snap.order);
            }
            if old.routes != snap.routes {
                let _ = link.set_slot_routes(&snap.routes);
            }
            for i in 0..12 {
                let om = &old.modules[i];
                let nm = &snap.modules[i];
                if om.effect_id != nm.effect_id {
                    let _ = link.select_fx(i as u8, nm.effect_id);
                    if !opengp150_core::is_effect_empty(nm.effect_id) {
                        for p in 0..15 {
                            let _ = link.set_fx_param(i as u8, nm.effect_id, p as u8, nm.params[p]);
                        }
                    }
                } else if !opengp150_core::is_effect_empty(nm.effect_id) {
                    for p in 0..15 {
                        if (om.params[p] - nm.params[p]).abs() > 1e-4 {
                            let _ = link.set_fx_param(i as u8, nm.effect_id, p as u8, nm.params[p]);
                        }
                    }
                }
                if om.enabled != nm.enabled || om.effect_id != nm.effect_id {
                    let _ = link.set_fx_power(i as u8, nm.enabled);
                }
            }
        }
        if self.custom_info.is_some() {
            self.poll_custom_telemetry();
        }
    }

    fn load_preset_slot(&mut self, raw_slot: u16) {
        let slot = normalize_preset_slot(raw_slot);
        self.target_slot = slot;
        self.empty_picker_slot = None;
        if let Some(link) = self.link.as_mut() {
            match link.read_preset(Some(slot)) {
                Ok(p) => {
                    let sc = link.get_scenes().ok();
                    self.name_draft = p.name.clone();
                    self.preset = p;
                    self.cache_current_preset_name();
                    self.undo_stack.clear();
                    self.redo_stack.clear();
                    self.preset_dirty = false;
                    if let Some(sc) = sc {
                        self.scenes = sc;
                    }
                    self.status_msg = format!("Loaded preset P{slot:03}.");
                }
                Err(e) => self.status_msg = format!("Load preset P{slot:03} error: {e}"),
            }
        } else {
            self.preset.slot = slot;
            if let Some(Some(nm)) = self.cached_preset_names.get(slot as usize) {
                self.preset.name = nm.clone();
                self.name_draft = nm.clone();
            }
            self.undo_stack.clear();
            self.redo_stack.clear();
            self.preset_dirty = false;
            self.status_msg = format!("Demo mode: switched to P{slot:03}.");
        }
    }

    fn save_current_preset(&mut self, slot_override: Option<u16>) {
        let slot = normalize_preset_slot(slot_override.unwrap_or(self.target_slot));
        self.target_slot = slot;
        let name = if self.name_draft.trim().is_empty() {
            format!("Patch {slot:03}")
        } else {
            self.name_draft.trim().chars().take(16).collect()
        };
        if let Some(link) = self.link.as_mut() {
            match link.save_preset(slot, &name) {
                Ok(()) => {
                    self.preset.slot = slot;
                    self.preset.name = name.clone();
                    self.name_draft = name;
                    self.cache_current_preset_name();
                    self.preset_dirty = false;
                    self.status_msg = format!("Saved preset to P{slot:03}.");
                }
                Err(e) => self.status_msg = format!("Save error: {e}"),
            }
        } else {
            self.preset.slot = slot;
            self.preset.name = name.clone();
            self.name_draft = name;
            self.cache_current_preset_name();
            self.preset_dirty = false;
            self.status_msg = format!("Demo mode: saved P{slot:03}.");
        }
    }

    fn start_usb_port_poller(&mut self) {
        if self.port_poll_rx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.port_poll_rx = Some(rx);
        std::thread::spawn(move || {
            while !crate::ble::is_shutting_down() {
                std::thread::sleep(std::time::Duration::from_millis(1800));
                if crate::ble::is_shutting_down() {
                    break;
                }
                if let Ok(ports) = discover_ports() {
                    if tx.send(ports).is_err() {
                        break;
                    }
                }
            }
        });
    }

    fn apply_discovered_ports(&mut self, p: Vec<PortPair>, announce: bool) -> bool {
        let had_gp150 = self.ports.iter().any(|x| x.is_gp150);
        let has_gp150 = p.iter().any(|x| x.is_gp150);
        let changed = self.ports.len() != p.len()
            || self
                .ports
                .iter()
                .zip(p.iter())
                .any(|(a, b)| a.display_name != b.display_name || a.is_gp150 != b.is_gp150);
        self.ports = p;
        if self.selected_port.is_none()
            || self
                .ports
                .iter()
                .all(|x| Some(&x.display_name) != self.selected_port.as_ref())
        {
            self.selected_port = self
                .ports
                .iter()
                .find(|x| x.is_gp150)
                .or_else(|| self.ports.first())
                .map(|x| x.display_name.clone());
        }
        if announce {
            self.status_msg = format!("Found {} paired MIDI port(s).", self.ports.len());
        } else if changed && !had_gp150 && has_gp150 {
            self.status_msg = "GP-150 USB-MIDI detected.".to_string();
        } else if changed && had_gp150 && !has_gp150 && self.link.is_none() {
            self.status_msg = "GP-150 USB-MIDI unplugged.".to_string();
        }
        !had_gp150 && has_gp150
    }

    fn refresh_ports(&mut self) {
        if self.usb_scan_rx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.usb_scan_rx = Some(rx);
        self.status_msg = "Scanning USB-MIDI ports...".to_string();
        std::thread::spawn(move || {
            let _ = tx.send(discover_ports());
        });
    }

    fn activate_link(&mut self, mut target: TargetLink) {
        self.consecutive_link_errors = 0;
        let label = target.label().to_string();
        if !target.is_virtual() && target.session_mode() == Some(0) {
            self.custom_info = None;
            self.custom_telemetry = None;
            self.custom_nam_diag = None;
            self.custom_dsp_report = None;
            self.demo_mode = false;
            self.workspace_view = WorkspaceView::System;
            self.system_tab = SystemTab::Firmware;
            self.status_msg = format!(
                "Connected to {label} (Stock USB Bootloader — ready to flash .bin)."
            );
            self.link = Some(target);
            return;
        }
        match target.read_preset(None) {
            Ok(p) => {
                self.target_slot = normalize_preset_slot(p.slot);
                self.name_draft = p.name.clone();
                self.preset = p;
                self.cache_current_preset_name();
                self.undo_stack.clear();
                self.redo_stack.clear();
                self.preset_dirty = false;
                self.status_msg = format!("Connected to {label}; loaded active preset.");
            }
            Err(e) => {
                self.status_msg = format!("Connected to {label} (preset read skipped: {e})");
            }
        }
        self.custom_info = target.custom_info().ok();
        if self.custom_info.is_some() {
            self.custom_telemetry = target.custom_telemetry().ok();
            self.custom_nam_diag = target.read_nam_diag().ok();
            self.custom_dsp_report = target.custom_dsp_test(None, 8).ok();
            if let Ok(cfg) = target.get_audio_cfg() {
                self.audio_cfg = cfg;
            }
            if let Ok(wb) = target.get_whitebox() {
                self.whitebox_name = wb.name_str().to_string();
                self.whitebox = wb;
                self.whitebox_text = export_whitebox_netlist_text(&self.whitebox);
                self.whitebox_text_err = None;
                self.whitebox_inspect_choice = if self.whitebox.enabled {
                    BUILTIN_AMP_COUNT
                } else {
                    (self.whitebox.active_schematic_id as usize).min(BUILTIN_AMP_COUNT - 1)
                };
            }
            if let Ok(g) = target.get_global() {
                self.global = g;
            }
            if let Ok(t) = target.get_tuner() {
                self.tuner = t;
            }
            if let Ok(d) = target.get_drum() {
                self.drum = d;
            }
            if let Ok(m) = target.get_ctrl_map() {
                self.ctrl_map = m;
            }
            if let Ok((fs_mode, stomps)) = target.get_stomp_config() {
                self.global.footswitch_mode = fs_mode;
                self.midi_cfg.stomps = stomps;
            }
            if let Ok((learn, maps)) = target.get_cc_maps() {
                self.midi_learn = learn;
                self.midi_cfg.cc_maps = maps;
            }
            if let Ok(md) = target.get_midi_diag() {
                self.last_midi_rx_total =
                    md.usb_midi_rx as u64 + md.ble_midi_rx as u64 + md.trs_midi_rx as u64;
                self.midi_diag = md;
            }
            if let Ok(bt) = target.bt_diag() {
                self.apply_bt_diag(&bt);
            }
            if let Ok((nams, cabs)) = target.read_slot_long_names() {
                self.nam_slot_names = nams;
                self.cab_slot_names = cabs;
            }
            if let Ok(sc) = target.get_scenes() {
                self.scenes = sc;
            }
            if let Ok(lp) = target.get_looper_status() {
                self.looper = lp;
            }
            for sid in 0..opengp150_core::CUSTOM_LCD_SCREEN_COUNT {
                if let Ok(layout) = target.get_custom_lcd_layout_screen(sid as u8) {
                    self.custom_lcd_screens[sid] = layout;
                }
            }
        } else {
            self.custom_telemetry = None;
            self.custom_dsp_report = None;
        }
        if let Ok(entries) = target.read_library_slots(self.lib_kind) {
            self.lib_slots = entries;
        }
        self.demo_mode = false;
        self.preset_name_scan_next = if self.custom_info.is_some() {
            Some(PRESET_SLOT_MIN)
        } else {
            None
        };
        self.link = Some(target);
        self.reset_ota_state();
    }

    fn set_cab_ir_precision_44k(&mut self, use_44k: bool) {
        let next_sr = if use_44k { 44_100 } else { 48_000 };
        self.audio_cfg.sample_rate = next_sr;
        let next_cfg = self.audio_cfg;
        if let Some(TargetLink::Virtual(_)) = self.link.as_ref() {
            if let Some(link) = self.link.as_mut() {
                match link.set_audio_cfg(next_cfg) {
                    Ok(ack) => {
                        self.audio_cfg = ack;
                        self.custom_info = link.custom_info().ok();
                        self.poll_custom_telemetry();
                        self.status_msg = format!(
                            "IR Precision switched -> {} Hz ({}t FIR Cab).",
                            ack.sample_rate, ack.ir_taps
                        );
                    }
                    Err(e) => self.status_msg = format!("IR Precision switch failed: {e}"),
                }
            }
        } else if self.link.is_some() && self.ir_cfg_rx.is_none() {
            if let Some(mut link) = self.link.take() {
                let (tx, rx) = mpsc::channel();
                self.ir_cfg_rx = Some(rx);
                self.status_msg = format!("Switching IR Precision -> {} Hz...", next_sr);
                std::thread::spawn(move || {
                    let res = link.set_audio_cfg(next_cfg);
                    let _ = tx.send((Box::new(link), res));
                });
            }
        } else {
            self.status_msg = format!(
                "IR Precision set -> {} Hz (for next IR / .nam import).",
                next_sr
            );
        }
        self.persist_prefs();
    }

    fn set_cab_ir_taps(&mut self, taps: u16) -> bool {
        let (norm_taps, pref) = match taps {
            1024 => (1024u16, 1u8),
            2048 => (2048u16, 2u8),
            _ => (512u16, 0u8),
        };
        self.global.ir_taps_pref = pref;
        let mut next_cfg = self.audio_cfg;
        next_cfg.ir_taps = norm_taps;
        self.audio_cfg = next_cfg;
        if let Some(link) = self.link.as_mut() {
            match link.set_audio_cfg(next_cfg) {
                Ok(ack) => {
                    self.audio_cfg = ack;
                    self.custom_info = link.custom_info().ok();
                    self.poll_custom_telemetry();
                    self.status_msg = format!(
                        "IR Resolution switched -> {} samples @ {} Hz.",
                        ack.ir_taps, ack.sample_rate
                    );
                }
                Err(e) => self.status_msg = format!("IR Resolution switch failed: {e}"),
            }
        } else {
            self.status_msg = format!("IR Resolution set -> {} samples.", norm_taps);
        }
        self.persist_prefs();
        true
    }

    fn nam_display_name(&self, slot_param: usize) -> String {
        if slot_param == 0 {
            return "Built-In Clean".to_string();
        }
        let idx = slot_param - 1;
        if let Some((occ, nm)) = self.nam_slot_names.get(idx) {
            if *occ && !nm.trim().is_empty() {
                return nm.trim().to_string();
            }
        }
        format!("NAM Slot {} (Empty)", idx + 1)
    }

    fn cab_display_name(&self, slot_param: usize) -> String {
        if slot_param == 0 {
            return "Whitebox Cab Sim".to_string();
        }
        let idx = slot_param - 1;
        if let Some((occ, nm)) = self.cab_slot_names.get(idx) {
            if *occ && !nm.trim().is_empty() {
                return nm.trim().to_string();
            }
        }
        format!("User IR {slot_param}")
    }

    fn cab_block_display_name(&self, mod_state: &ModuleState) -> String {
        let cs = (mod_state.params[opengp150_core::CAB_IR_SLOT_PARAM_IDX]
            .clamp(0.0, CAB_IR_BANK as f32)
            + 0.5) as usize;
        if cs > 0 {
            return self.cab_display_name(cs);
        }
        let cab_raw = if mod_state.params[6].is_finite() && mod_state.params[6] <= 7.5 {
            (mod_state.params[6].max(0.0) + 0.5) as u8
        } else {
            0
        };
        let mic_a = opengp150_core::CabMicModel::from_u8(
            if mod_state.params[7].is_finite() { (mod_state.params[7].max(0.0) + 0.5) as u8 } else { 0 },
        );
        let mic_b = opengp150_core::CabMicModel::from_u8(
            if mod_state.params[10].is_finite() { (mod_state.params[10].max(0.0) + 0.5) as u8 } else { 1 },
        );
        let vol_a = mod_state.params[4].clamp(0.0, 100.0);
        let vol_b = mod_state.params[5].clamp(0.0, 100.0);
        let active_amp = self.preset.modules.iter().enumerate().find_map(|(i, m)| {
            if !m.enabled || opengp150_core::is_effect_empty(m.effect_id) {
                return None;
            }
            if effect_category_from_id(m.effect_id, i) == 4 {
                let model = effect_model_from_id(m.effect_id, i);
                let amp = opengp150_core::whitebox::BuiltinAmpId::from_usize(model);
                let cm_idx = opengp150_core::amp_cab_match_param_idx(model);
                let load = opengp150_core::whitebox::cab_load_for_match_param(amp, m.params[cm_idx]);
                Some((amp, load))
            } else {
                None
            }
        });
        let cab = opengp150_core::WhiteboxCabId::from_u8(cab_raw);
        let resolved = cab.resolve(active_amp);
        let mic_tag = match (vol_a > 0.1, vol_b > 0.1) {
            (true, true) => format!("{} + {}", mic_a.num_tag(), mic_b.num_tag()),
            (true, false) => mic_a.label().to_string(),
            (false, true) => mic_b.label().to_string(),
            (false, false) => "Muted".to_string(),
        };
        format!("{} · {}", resolved.label(), mic_tag)
    }

    fn sync_local_cab_match(&mut self, amp_slot: usize) {
        let m = &self.preset.modules[amp_slot];
        if opengp150_core::is_effect_empty(m.effect_id)
            || effect_category_from_id(m.effect_id, amp_slot) != 4
        {
            return;
        }
        let model = effect_model_from_id(m.effect_id, amp_slot);
        let match_idx = opengp150_core::amp_cab_match_param_idx(model);
        if m.params[match_idx] < 0.5 {
            return;
        }
        let matched = opengp150_core::WhiteboxCabId::matched_for_amp(
            opengp150_core::whitebox::BuiltinAmpId::from_usize(model),
        ) as u8 as f32;
        for c_idx in 0..12 {
            let cm = &mut self.preset.modules[c_idx];
            if !opengp150_core::is_effect_empty(cm.effect_id)
                && effect_category_from_id(cm.effect_id, c_idx) == 6
                && cm.params[opengp150_core::CAB_IR_SLOT_PARAM_IDX] < 0.5
            {
                cm.params[6] = matched;
            }
        }
    }

    fn refresh_slot_names(&mut self) {
        if let Some(link) = self.link.as_mut()
            && let Ok((nams, cabs)) = link.read_slot_long_names()
        {
            self.nam_slot_names = nams;
            self.cab_slot_names = cabs;
        }
    }

    fn apply_bt_diag(&mut self, bt: &[u8; 32]) {
        self.bt_enabled = (bt[4] & 2) != 0;
        self.bt_audio_connected = bt[1] != 0;
        self.ble_connected = bt[2] >= 2 || bt[3] >= 8;
    }

    fn apply_usb_hydrate_snapshot(&mut self, target: TargetLink, snap: UsbHydrateSnapshot) {
        self.consecutive_link_errors = 0;
        let label = target.label().to_string();
        if !target.is_virtual() && target.session_mode() == Some(0) {
            self.custom_info = None;
            self.custom_telemetry = None;
            self.custom_nam_diag = None;
            self.custom_dsp_report = None;
            self.demo_mode = false;
            self.workspace_view = WorkspaceView::System;
            self.system_tab = SystemTab::Firmware;
            self.status_msg = format!(
                "Connected to {label} (Stock USB Bootloader — ready to flash .bin)."
            );
            self.link = Some(target);
            return;
        }
        if let Some(res) = snap.preset {
            match res {
                Ok(p) => {
                    self.target_slot = normalize_preset_slot(p.slot);
                    self.name_draft = p.name.clone();
                    self.preset = p;
                    self.cache_current_preset_name();
                    self.undo_stack.clear();
                    self.redo_stack.clear();
                    self.preset_dirty = false;
                    self.status_msg = format!("Connected to {label}; loaded active preset.");
                }
                Err(e) => {
                    self.status_msg = format!("Connected to {label} (preset read skipped: {e})");
                }
            }
        }
        self.custom_info = snap.custom_info;
        if self.custom_info.is_some() {
            self.custom_telemetry = snap.custom_telemetry;
            self.custom_nam_diag = snap.custom_nam_diag;
            self.custom_dsp_report = snap.custom_dsp_report;
            if let Some(cfg) = snap.audio_cfg {
                self.audio_cfg = cfg;
            }
            if let Some(wb) = snap.whitebox {
                self.whitebox_name = wb.name_str().to_string();
                self.whitebox = wb;
                self.whitebox_text = export_whitebox_netlist_text(&self.whitebox);
                self.whitebox_text_err = None;
                self.whitebox_inspect_choice = if self.whitebox.enabled {
                    BUILTIN_AMP_COUNT
                } else {
                    (self.whitebox.active_schematic_id as usize).min(BUILTIN_AMP_COUNT - 1)
                };
            }
            if let Some(g) = snap.global {
                self.global = g;
            }
            if let Some(t) = snap.tuner {
                self.tuner = t;
            }
            if let Some(d) = snap.drum {
                self.drum = d;
            }
            if let Some(m) = snap.ctrl_map {
                self.ctrl_map = m;
            }
            if let Some((fs_mode, stomps)) = snap.stomp_cfg {
                self.global.footswitch_mode = fs_mode;
                self.midi_cfg.stomps = stomps;
            }
            if let Some((learn, maps)) = snap.cc_maps {
                self.midi_learn = learn;
                self.midi_cfg.cc_maps = maps;
            }
            if let Some(md) = snap.midi_diag {
                self.last_midi_rx_total =
                    md.usb_midi_rx as u64 + md.ble_midi_rx as u64 + md.trs_midi_rx as u64;
                self.midi_diag = md;
            }
            if let Some(bt) = snap.bt_diag {
                self.apply_bt_diag(&bt);
            }
            if let Some((nams, cabs)) = snap.slot_long_names {
                self.nam_slot_names = nams;
                self.cab_slot_names = cabs;
            }
            if let Some(sc) = snap.scenes {
                self.scenes = sc;
            }
            if let Some(lp) = snap.looper {
                self.looper = lp;
            }
            for (sid, opt) in snap.custom_lcd_screens.into_iter().enumerate() {
                if let Some(layout) = opt {
                    self.custom_lcd_screens[sid] = layout;
                }
            }
            self.custom_lcd_preview_cache = None;
        } else {
            self.custom_telemetry = None;
            self.custom_dsp_report = None;
        }
        if let Some(entries) = snap.lib_slots {
            self.lib_slots = entries;
        }
        self.demo_mode = false;
        self.preset_name_scan_next = if self.custom_info.is_some() {
            Some(PRESET_SLOT_MIN)
        } else {
            None
        };
        self.link = Some(target);
        self.reset_ota_state();
    }

    fn connect_hardware(&mut self) {
        if self.usb_connect_rx.is_some() {
            return;
        }
        self.user_disconnected = false;
        let filter = self.selected_port.clone();
        let lib_kind = self.lib_kind;
        let (tx, rx) = mpsc::channel();
        self.usb_connect_rx = Some(rx);
        self.status_msg = "Connecting via USB-MIDI...".to_string();
        std::thread::spawn(move || {
            let res = Link::connect(filter.as_deref()).map(|link| {
                let mut target = TargetLink::Hardware(link);
                let snap = hydrate_usb_link(&mut target, lib_kind);
                (target, snap)
            });
            let _ = tx.send(res);
        });
    }

    fn start_ble_scan(&mut self) {
        if self.ble_scan_rx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.ble_scan_rx = Some(rx);
        self.status_msg = "Scanning Bluetooth LE MIDI devices (GP-150 BLE)...".to_string();
        std::thread::spawn(move || {
            let _ = tx.send(scan_ble_devices(std::time::Duration::from_millis(2400)));
        });
    }

    fn connect_ble_hardware(&mut self) {
        if self.ble_connect_rx.is_some() {
            return;
        }
        if self.link.is_some() {
            self.disconnect_hardware();
        }
        let filter = self.selected_ble.clone();
        let (tx, rx) = mpsc::channel();
        self.ble_connect_rx = Some(rx);
        self.status_msg = "Connecting wirelessly via Bluetooth LE MIDI...".to_string();
        std::thread::spawn(move || {
            let _ = tx.send(Link::connect_ble(filter.as_deref()));
        });
    }

    fn poll_ble_tasks(&mut self, ctx: &egui::Context) {
        if self.usb_scan_rx.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
        }
        if let Some(rx) = self.usb_scan_rx.as_ref()
            && let Ok(res) = rx.try_recv()
        {
            self.usb_scan_rx = None;
            match res {
                Ok(ports) => {
                    self.apply_discovered_ports(ports, true);
                }
                Err(e) => self.status_msg = format!("Port scan failed: {e}"),
            }
        }
        if self.ir_cfg_rx.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
        }
        if let Some(rx) = self.ir_cfg_rx.as_ref()
            && let Ok((link_box, res)) = rx.try_recv()
        {
            self.ir_cfg_rx = None;
            let mut link = *link_box;
            match res {
                Ok(ack) => {
                    self.audio_cfg = ack;
                    self.custom_info = link.custom_info().ok();
                    self.link = Some(link);
                    self.poll_custom_telemetry();
                    self.status_msg = format!(
                        "IR Precision switched -> {} Hz ({}t FIR Cab).",
                        ack.sample_rate, ack.ir_taps
                    );
                }
                Err(e) => {
                    self.link = Some(link);
                    self.status_msg = format!("IR Precision switch failed: {e}");
                }
            }
        }
        if let Some(rx) = self.port_poll_rx.as_ref() {
            let mut latest = None;
            while let Ok(p) = rx.try_recv() {
                latest = Some(p);
            }
            if let Some(ports) = latest {
                let plugged_in = self.apply_discovered_ports(ports, false);
                if plugged_in
                    && self.auto_reconnect_usb
                    && !self.user_disconnected
                    && self.link.is_none()
                    && self.usb_connect_rx.is_none()
                    && self.ble_connect_rx.is_none()
                    && self.fw_flash_rx.is_none()
                    && self.qa_shots.is_none()
                {
                    self.connect_hardware();
                }
            }
        }
        if self.usb_connect_rx.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
        }
        if let Some(rx) = self.usb_connect_rx.as_ref()
            && let Ok(res) = rx.try_recv()
        {
            self.usb_connect_rx = None;
            match res {
                Ok((link, snap)) => self.apply_usb_hydrate_snapshot(link, snap),
                Err(e) => self.status_msg = format!("USB connect failed: {e}"),
            }
        }
        if self.ble_scan_rx.is_some() || self.ble_connect_rx.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
        }
        if let Some(rx) = self.ble_scan_rx.as_ref()
            && let Ok(res) = rx.try_recv()
        {
            self.ble_scan_rx = None;
            match res {
                Ok(devs) => {
                    self.selected_ble = devs
                        .iter()
                        .find(|d| d.is_gp150)
                        .or_else(|| devs.first())
                        .map(|d| d.name.clone());
                    self.status_msg = if devs.is_empty() {
                        "No BLE MIDI devices found (enable Bluetooth on GP-150 in GLOBAL SETUP)."
                            .to_string()
                    } else {
                        format!("Found {} BLE MIDI peripheral(s).", devs.len())
                    };
                    self.ble_devices = devs;
                }
                Err(e) => {
                    self.status_msg = format!("BLE scan error: {e}");
                }
            }
        }
        if let Some(rx) = self.ble_connect_rx.as_ref()
            && let Ok(res) = rx.try_recv()
        {
            self.ble_connect_rx = None;
            match res {
                Ok(link) => self.activate_link(TargetLink::Hardware(link)),
                Err(e) => self.status_msg = format!("BLE connect error: {e}"),
            }
        }
        if self.bt_bridge_scan_rx.is_some() || self.bt_bridge_connect_rx.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
        }
        if let Some(rx) = self.bt_bridge_scan_rx.as_ref()
            && let Ok(res) = rx.try_recv()
        {
            self.bt_bridge_scan_rx = None;
            match res {
                Ok(devs) => {
                    self.bt_bridge_selected = devs.first().map(|d| d.name.clone());
                    self.status_msg = if devs.is_empty() {
                        "No wireless BT MIDI controllers found.".to_string()
                    } else {
                        format!("Found {} BT MIDI controller(s).", devs.len())
                    };
                    self.bt_bridge_devices = devs;
                }
                Err(e) => self.status_msg = format!("BT MIDI Bridge scan error: {e}"),
            }
        }
        if let Some(rx) = self.bt_bridge_connect_rx.as_ref()
            && let Ok(res) = rx.try_recv()
        {
            self.bt_bridge_connect_rx = None;
            match res {
                Ok((bridge, msg_rx)) => {
                    let nm = bridge.device_name.clone();
                    self.bt_bridge = Some(bridge);
                    self.bt_bridge_msg_rx = Some(msg_rx);
                    self.status_msg = format!("BT MIDI Bridge active: forwarding '{nm}' -> GP-150.");
                }
                Err(e) => self.status_msg = format!("BT MIDI Bridge connect error: {e}"),
            }
        }
        let mut forwarded_any = false;
        if let Some(rx) = self.bt_bridge_msg_rx.as_ref() {
            let mut batch = Vec::new();
            while let Ok(pkt) = rx.try_recv() {
                batch.push(pkt);
                if batch.len() >= 16 {
                    break;
                }
            }
            if !batch.is_empty()
                && let Some(link) = self.link.as_mut()
            {
                for pkt in batch {
                    if link.send_raw_midi(&pkt).is_ok() {
                        self.bt_bridge_fwd_count = self.bt_bridge_fwd_count.saturating_add(1);
                        forwarded_any = true;
                    }
                }
            }
        }
        if forwarded_any {
            self.midi_rx_flash_until =
                Some(std::time::Instant::now() + std::time::Duration::from_millis(280));
            ctx.request_repaint_after(std::time::Duration::from_millis(40));
        }
    }

    fn connect_virtual_fw(&mut self) {
        self.activate_link(TargetLink::Virtual(VirtualFirmware::default()));
        self.workspace_view = WorkspaceView::Rig;
    }

    fn disconnect_hardware(&mut self) {
        self.user_disconnected = true;
        if let Some(old_link) = self.link.take() {
            // Drop CoreMIDI / BLE handles off the UI thread so disconnect never stalls AppKit.
            std::thread::spawn(move || drop(old_link));
        }
        self.consecutive_link_errors = 0;
        self.drag_chain_pos = None;
        self.preset_name_scan_next = None;
        self.custom_info = None;
        self.custom_telemetry = None;
        self.custom_nam_diag = None;
        self.custom_dsp_report = None;
        self.bt_enabled = false;
        self.bt_audio_connected = false;
        self.ble_connected = false;
        self.demo_mode = true;
        self.reset_ota_state();
        self.status_msg = "Disconnected target — switched to Demo mode.".to_string();
    }

    fn poll_custom_telemetry(&mut self) {
        let mut info_became_available = false;
        if let Some(link) = self.link.as_mut() {
            if self.custom_info.is_none() {
                self.custom_info = link.custom_info().ok();
                info_became_available = self.custom_info.is_some();
            }
            match link.custom_telemetry() {
                Ok(t) => self.custom_telemetry = Some(t),
                Err(e) => self.status_msg = format!("Telemetry error: {e}"),
            }
            if let Ok(nd) = link.read_nam_diag() {
                self.custom_nam_diag = Some(nd);
            }
            if let Ok(ed) = link.read_ext_diag() {
                self.custom_ext_diag = Some(ed);
            }
            if let Ok(lp) = link.get_looper_status() {
                self.looper = lp;
            }
        }
        if info_became_available && matches!(self.ota_state, crate::ota::OtaCheckState::Disconnected) {
            self.reset_ota_state();
        }
    }

    /// Clean, bounded cooperative teardown invoked on window close / Cmd+Q / `on_exit`.
    /// Never blocks the main AppKit/Win32 thread on BLE CoreBluetooth/WinRT disconnect.
    pub fn shutdown_cleanly(&mut self) {
        if self.shutdown_done {
            return;
        }
        self.shutdown_done = true;
        crate::ble::signal_shutdown();
        self.persist_prefs();
        self.ble_scan_rx = None;
        self.ble_connect_rx = None;
        self.usb_connect_rx = None;
        self.usb_scan_rx = None;
        self.ir_cfg_rx = None;
        self.port_poll_rx = None;
        self.device_popover_open = false;
        self.fw_flash_rx = None;
        self.lib_upload = None;
        self.preset_name_scan_next = None;
        self.deferred_drag_updates.clear();
        if let Some(old_link) = self.link.take() {
            drop(old_link);
        }
    }

    fn poll_preset_name_scan(&mut self, ctx: &egui::Context) {
        let Some(next_slot) = self.preset_name_scan_next else {
            return;
        };
        if self.fw_flash_rx.is_some() || self.lib_upload.is_some() || ctx.is_using_pointer() {
            return;
        }
        let Some(link) = self.link.as_mut() else {
            self.preset_name_scan_next = None;
            return;
        };
        match link.read_preset_names_batch(next_slot, 16) {
            Ok(batch) if !batch.is_empty() => {
                let mut max_seen = next_slot;
                for (slot_id, nm) in batch {
                    let s = normalize_preset_slot(slot_id);
                    if (s as usize) < self.cached_preset_names.len() {
                        self.cached_preset_names[s as usize] = Some(nm);
                    }
                    if s >= max_seen {
                        max_seen = s;
                    }
                }
                if max_seen >= PRESET_SLOT_MAX {
                    self.preset_name_scan_next = None;
                } else {
                    self.preset_name_scan_next = Some(max_seen + 1);
                    ctx.request_repaint_after(std::time::Duration::from_millis(16));
                }
            }
            _ => {
                self.preset_name_scan_next = None;
            }
        }
    }

    fn poll_live_hardware_sync(&mut self, ctx: &egui::Context) {
        if self.fw_flash_rx.is_some()
            || self.ota_rx.is_some()
            || self.ota_reconnect_rx.is_some()
            || self.lib_upload.is_some()
            || self.preset_name_scan_next.is_some()
            || self
                .link
                .as_ref()
                .is_none_or(|l| !l.is_virtual() && l.session_mode() == Some(0))
        {
            return;
        }
        let custom_connected = self.custom_info.is_some();
        let ble_connected = self.link.as_ref().is_some_and(|l| l.is_ble());
        let sel_idx = self.selected_slot_idx.min(11);
        let edit_gr_slot = if self.workspace_view == WorkspaceView::Rig
            && opengp150_core::is_dynamics_effect(self.preset.modules[sel_idx].effect_id, sel_idx)
        {
            Some(sel_idx)
        } else {
            None
        };
        let interval_ms = if self.auto_trim_until.is_some() {
            if ble_connected { 120 } else { 50 }
        } else if ble_connected {
            if edit_gr_slot.is_some() { 115 } else { 250 }
        } else if custom_connected {
            if edit_gr_slot.is_some() { 55 } else { 90 }
        } else {
            250
        };
        ctx.request_repaint_after(std::time::Duration::from_millis(interval_ms));
        let recent_drag_ms = self.last_drag_send_at.map(|t| t.elapsed().as_millis() as u64);
        let recent_edit_ms = self.last_ui_edit_at.map(|t| t.elapsed().as_millis() as u64);
        if self.last_sync_at.elapsed() < std::time::Duration::from_millis(interval_ms)
            || should_defer_remote_poll(
                ctx.is_using_pointer(),
                !self.deferred_drag_updates.is_empty(),
                recent_drag_ms,
                None,
            )
        {
            return;
        }
        let ui_busy = ctx.wants_keyboard_input()
            || ctx.memory(|m| m.any_popup_open())
            || should_defer_remote_poll(false, !self.deferred_drag_updates.is_empty(), recent_drag_ms, recent_edit_ms);
        self.last_sync_at = std::time::Instant::now();
        self.sync_tick = self.sync_tick.wrapping_add(1);

        let cur_mask: u16 = self
            .preset
            .modules
            .iter()
            .enumerate()
            .fold(0u16, |acc, (i, m)| if m.enabled { acc | (1 << i) } else { acc });
        let cur_slot = self.preset.slot;
        let mut info_became_available = false;
        let mut scene_sync_applied = false;
        let mut need_preset_refresh = false;
        let mut need_scenes_refresh = false;
        let recent_local_edit = should_defer_remote_poll(
            ctx.is_using_pointer(),
            !self.deferred_drag_updates.is_empty(),
            recent_drag_ms,
            recent_edit_ms,
        );

        if let Some(link) = self.link.as_mut() {
            let is_ble = link.is_ble();
            if self.custom_info.is_none() {
                self.custom_info = link.custom_info().ok();
                info_became_available = self.custom_info.is_some();
            }
            for ev in link.drain_scene_sync_events() {
                let (applied, refresh_preset) = Self::apply_remote_scene_sync_to(
                    &mut self.scenes,
                    &mut self.preset,
                    &mut self.preset_dirty,
                    &ev,
                );
                scene_sync_applied |= applied;
                need_preset_refresh |= refresh_preset;
            }
            let telem = match link.custom_telemetry_with_gr_timeout(
                edit_gr_slot,
                std::time::Duration::from_millis(if is_ble { 1200 } else { 450 }),
            ) {
                Ok(t) => {
                    self.consecutive_link_errors = 0;
                    Some(t)
                }
                Err(e) => {
                    self.consecutive_link_errors = self.consecutive_link_errors.saturating_add(1);
                    let limit = if is_ble { 3 } else { 3 };
                    if is_disconnect_err(&e) || self.consecutive_link_errors >= limit {
                        let msg = format!("Hardware disconnected ({e}) — switched to Demo mode.");
                        self.disconnect_hardware();
                        self.status_msg = msg;
                        return;
                    }
                    None
                }
            };
            let hw_state_changed = telem
                .as_ref()
                .is_some_and(|t| {
                    t.active_slot != cur_slot
                        || t.active_blocks_mask != cur_mask
                        || (t.scene_valid && t.active_scene != self.scenes.active_scene)
                });
            if let Some(mut t) = telem {
                t.input_peak = opengp150_core::dsp::sanitize_meter_peak(t.input_peak);
                t.output_peak = opengp150_core::dsp::sanitize_meter_peak(t.output_peak);
                if t.output_clip || t.input_peak >= 0.995 || t.output_peak >= 0.995 {
                    self.meter_clip_until =
                        Some(std::time::Instant::now() + std::time::Duration::from_millis(1500));
                } else if self
                    .meter_clip_until
                    .is_some_and(|until| std::time::Instant::now() >= until)
                {
                    self.meter_clip_until = None;
                }
                if !ui_busy {
                    self.preset_dirty = t.preset_dirty;
                }
                let prev_active_scene = self.scenes.active_scene;
                let telem_applied = Self::apply_remote_telemetry_scene_to(
                    &mut self.scenes,
                    &mut self.preset,
                    &t,
                    recent_local_edit,
                );
                scene_sync_applied |= telem_applied;
                if t.scene_valid && t.active_scene != prev_active_scene {
                    // Scene changed on hardware: poll authoritative CMD_CUSTOM_SCENE_SYNC
                    // (active_scene + bypass_mask + effective overrides) in case an unsolicited
                    // push was missed over BLE, and refresh preset/scenes metadata.
                    if let Ok(ev) = link.get_scene_sync() {
                        let (applied, refresh_p) = Self::apply_remote_scene_sync_to(
                            &mut self.scenes,
                            &mut self.preset,
                            &mut self.preset_dirty,
                            &ev,
                        );
                        scene_sync_applied |= applied;
                        need_preset_refresh |= refresh_p;
                    } else {
                        need_preset_refresh = true;
                    }
                    need_scenes_refresh = true;
                } else if !t.scene_valid && hw_state_changed {
                    need_scenes_refresh = true;
                }
                self.custom_telemetry = Some(t);
            }
            if scene_sync_applied {
                ctx.request_repaint();
            }

            let mut midi_activity_refresh = false;
            if self.custom_info.is_some()
                && (self.sync_tick % 2 == 0
                    || matches!(
                        self.midi_learn,
                        MidiLearnState::ArmedStomp { .. } | MidiLearnState::ArmedParam { .. }
                    )
                    || matches!(self.workspace_view, WorkspaceView::Stomps | WorkspaceView::MidiMap))
            {
                if let Ok(md) = link.get_midi_diag() {
                    let rx_total =
                        md.usb_midi_rx as u64 + md.ble_midi_rx as u64 + md.trs_midi_rx as u64;
                    let learn_now =
                        MidiLearnState::decode(&md.learn_wire).unwrap_or(MidiLearnState::Idle);
                    let just_captured = matches!(
                        (&self.midi_learn, &learn_now),
                        (
                            MidiLearnState::ArmedStomp { .. } | MidiLearnState::ArmedParam { .. },
                            MidiLearnState::Captured { .. }
                        )
                    );
                    if rx_total != self.last_midi_rx_total
                        || md.stomp_active_mask != self.midi_diag.stomp_active_mask
                        || just_captured
                    {
                        if rx_total != self.last_midi_rx_total {
                            self.midi_rx_flash_until = Some(
                                std::time::Instant::now() + std::time::Duration::from_millis(320),
                            );
                        }
                        self.last_midi_rx_total = rx_total;
                        midi_activity_refresh = true;
                    }
                    if just_captured {
                        if let MidiLearnState::Captured { mode, ch, num, is_note, .. } = learn_now {
                            let tag = if is_note { "Note" } else { "CC" };
                            let kind = if mode == 1 { "Stomp" } else { "Param" };
                            self.status_msg = format!(
                                "MIDI Learn bound {kind} -> Ch {ch} {tag} #{num}"
                            );
                        }
                    }
                    self.midi_learn = learn_now;
                    self.midi_diag = md;
                }
            }
            if (!ui_busy && (hw_state_changed || midi_activity_refresh || (self.sync_tick % 4 == 0)))
                || need_preset_refresh
            {
                if let Ok(p) = link.read_preset(None) {
                    let slot_changed = p.slot != self.preset.slot;
                    if slot_changed || midi_activity_refresh || need_scenes_refresh {
                        if slot_changed {
                            self.target_slot = p.slot;
                            self.preset_dirty = false;
                            self.undo_stack.clear();
                            self.redo_stack.clear();
                            if self.custom_info.is_some()
                                && let Ok(m) = link.get_ctrl_map()
                            {
                                self.ctrl_map = m;
                            }
                        }
                        if self.custom_info.is_some() {
                            if (slot_changed || need_scenes_refresh)
                                && let Ok(sc) = link.get_scenes()
                            {
                                self.scenes = sc;
                            }
                            if let Ok((fs_mode, stomps)) = link.get_stomp_config() {
                                self.global.footswitch_mode = fs_mode;
                                self.midi_cfg.stomps = stomps;
                            }
                            if let Ok((learn, maps)) = link.get_cc_maps() {
                                self.midi_learn = learn;
                                self.midi_cfg.cc_maps = maps;
                            }
                        }
                    }
                    if (slot_changed || p.name != self.preset.name)
                        && !ctx.memory(|m| m.focused().is_some())
                    {
                        self.name_draft = p.name.clone();
                    }
                    let cs = normalize_preset_slot(p.slot) as usize;
                    if cs < self.cached_preset_names.len() {
                        self.cached_preset_names[cs] = Some(p.name.clone());
                    }
                    self.preset = p;
                    ctx.request_repaint();
                }
            }
            if self.custom_info.is_some() {
                if self.tuner.enabled || (self.sync_tick % 3 == 0) {
                    if let Ok(t) = link.get_tuner() {
                        self.tuner = t;
                    }
                }
                if hw_state_changed
                    || (self.sync_tick % 4 == 0)
                    || matches!(self.workspace_view, WorkspaceView::System)
                {
                    if let Ok(nd) = link.read_nam_diag() {
                        self.custom_nam_diag = Some(nd);
                    }
                }
                if !ui_busy && self.sync_tick % 5 == 0 {
                    if let Ok(d) = link.get_drum() {
                        self.drum = d;
                    }
                    if let Ok(bt) = link.bt_diag() {
                        self.bt_enabled = (bt[4] & 2) != 0;
                        self.bt_audio_connected = bt[1] != 0;
                        self.ble_connected = bt[2] >= 2 || bt[3] >= 8;
                    }
                }
                if self.auto_trim_until.is_some() {
                    if let Ok(ed) = link.read_ext_diag() {
                        let pk = opengp150_core::dsp::sanitize_meter_peak(ed.raw_adc_peak);
                        self.custom_ext_diag = Some(ed);
                        self.auto_trim_live_peak = pk.max(self.auto_trim_live_peak * 0.85);
                        if pk > self.auto_trim_peak {
                            self.auto_trim_peak = pk;
                        }
                    } else if let Some(t) = self.custom_telemetry {
                        let trim_lin = 10.0f32.powf((self.global.input_level_db as f32) / 20.0).max(0.05);
                        let est = opengp150_core::dsp::sanitize_meter_peak(t.input_peak / trim_lin);
                        self.auto_trim_live_peak = est.max(self.auto_trim_live_peak * 0.85);
                        if est > self.auto_trim_peak {
                            self.auto_trim_peak = est;
                        }
                    }
                }
                if !ui_busy && self.sync_tick % 8 == 0 {
                    if let Ok(g) = link.get_global() {
                        self.global = g;
                    }
                    if self.auto_trim_until.is_none() {
                        if let Ok(ed) = link.read_ext_diag() {
                            self.custom_ext_diag = Some(ed);
                        }
                    }
                }
                if !ui_busy && self.sync_tick % 16 == 0 {
                    if let Ok(cfg) = link.get_audio_cfg() {
                        self.audio_cfg = cfg;
                    }
                }
            }
        }
        if info_became_available
            && matches!(self.ota_state, crate::ota::OtaCheckState::Disconnected)
        {
            self.sync_ota_state_with_cached_release();
        }
    }

    /// "IR loader" / "NAM loader" shortcut shown inside the CAB / NAM module: pick a file, compile it,
    /// upload it to the slot chosen in the block's slot selector (or the first free one) and activate it.
    fn import_block_asset(&mut self, slot_idx: usize, cat: usize) {
        let (kind, slot_param, bank, exts): (LibraryKind, usize, usize, &[&str]) = if cat == 6 {
            (LibraryKind::CabIr, 3, CAB_IR_BANK, &["wav", "nam", "opnm"])
        } else {
            (LibraryKind::Nam, 6, NAM_BANK, &["nam", "namb", "opnm"])
        };
        let Some(path) = rfd::FileDialog::new()
            .add_filter(if cat == 6 { "Cabinet IR / .nam" } else { "NAM model" }, exts)
            .pick_file()
        else {
            return;
        };
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let stem: String = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Custom")
            .chars()
            .filter(|c| !c.is_control())
            .take(opengp150_core::SLOT_LONG_NAME_LEN)
            .collect();
        let raw = match fs::read(&path) {
            Ok(r) => r,
            Err(e) => {
                self.status_msg = format!("Read error: {e}");
                return;
            }
        };
        let payload = if cat == 6 {
            let rate = if self.audio_cfg.sample_rate == 44_100 || self.preset.cab_precision_is_44k()
            {
                44_100
            } else {
                48_000
            };
            if ext == "nam" || ext == "opnm" {
                prepare_cab_nam(&raw, rate).map(|(b, _)| b)
            } else {
                prepare_ir_wav(&raw, rate)
            }
        } else {
            prepare_nam_a2_lite(&raw).map(|(b, _)| b)
        };
        let payload = match payload {
            Ok(p) => p,
            Err(e) => {
                self.status_msg = format!("Import failed: {e}");
                return;
            }
        };
        if let Some(link) = self.link.as_mut()
            && let Ok(entries) = link.read_library_slots(kind)
        {
            self.lib_slots = entries;
        }
        let cur = self.preset.modules[slot_idx].params[slot_param].round() as usize;
        let slot = if (1..=bank).contains(&cur) {
            cur - 1
        } else {
            (0..bank)
                .find(|&i| !self.lib_slots.get(i).map(|s| s.occupied).unwrap_or(false))
                .unwrap_or(0)
        };
        self.lib_kind = kind;
        self.upload_slot = slot as u16;
        if self.link.is_some() {
            self.start_lib_upload(kind, slot as u16, stem, payload, LibUploadPost::BlockImport);
            return;
        } else {
            self.preset.modules[slot_idx].enabled = true;
            self.preset.modules[slot_idx].params[slot_param] = (slot + 1) as f32;
            if kind == LibraryKind::Nam && slot < self.nam_slot_names.len() {
                self.nam_slot_names[slot] = (true, stem.clone());
            } else if kind == LibraryKind::CabIr && slot < self.cab_slot_names.len() {
                self.cab_slot_names[slot] = (true, stem.clone());
            }
            self.preset_dirty = true;
        }
        if let Some(s) = self.lib_slots.get_mut(slot) {
            s.occupied = true;
            s.name = stem.clone();
        }
        self.status_msg = format!(
            "Imported '{stem}' -> {} slot {} and activated it{}.",
            kind.label(),
            slot + 1,
            if self.link.is_none() {
                " (demo mode, staged only)"
            } else {
                ""
            }
        );
    }

    /// Applies an unsolicited `CMD_CUSTOM_SCENE_SYNC` push event from hardware without ever
    /// echoing commands back to the pedal. Returns `(ui_changed, needs_preset_refresh)`.
    fn apply_remote_scene_sync_to(
        scenes: &mut PresetScenes,
        preset: &mut Preset,
        preset_dirty: &mut bool,
        ev: &SceneSyncEvent,
    ) -> (bool, bool) {
        let next_scene = ev.active_scene.min((SCENE_COUNT - 1) as u8);
        let mut ui_changed = scenes.active_scene != next_scene;
        scenes.active_scene = next_scene;

        let same_slot = normalize_preset_slot(ev.active_slot) == normalize_preset_slot(preset.slot);
        if same_slot {
            let mask = ev.bypass_mask & 0x0FFF;
            for (s, m) in preset.modules.iter_mut().enumerate() {
                let en = ((mask >> s) & 1) != 0;
                if m.enabled != en {
                    m.enabled = en;
                    ui_changed = true;
                }
            }
            let cnt = (ev.override_count as usize).min(ev.overrides.len());
            for ov in &ev.overrides[..cnt] {
                let si = ov.slot_idx as usize;
                let pi = ov.param_idx as usize;
                if let Some(m) = preset.modules.get_mut(si)
                    && let Some(p) = m.params.get_mut(pi)
                {
                    let next_v = ov.value_tenths as f32 * 0.1;
                    if (*p - next_v).abs() > 1e-4 {
                        *p = next_v;
                        ui_changed = true;
                    }
                }
            }
            *preset_dirty = ev.preset_dirty;
        }
        let needs_preset_refresh = !same_slot
            || ev.has_model_overrides
            || ev.overrides_truncated
            || (ev.override_count as usize) >= opengp150_core::SCENE_MAX_OVERRIDES;
        (ui_changed, needs_preset_refresh)
    }

    #[cfg(test)]
    fn apply_remote_scene_sync(&mut self, ev: &SceneSyncEvent) -> (bool, bool) {
        Self::apply_remote_scene_sync_to(
            &mut self.scenes,
            &mut self.preset,
            &mut self.preset_dirty,
            ev,
        )
    }

    /// Applies authoritative `active_scene` + live 12-bit `active_blocks_mask` from
    /// `CustomTelemetry` without ever echoing commands back to the pedal.
    fn apply_remote_telemetry_scene_to(
        scenes: &mut PresetScenes,
        preset: &mut Preset,
        tel: &CustomTelemetry,
        recent_local_edit: bool,
    ) -> bool {
        let mut ui_changed = false;
        let scene_changed = tel.scene_valid && tel.active_scene != scenes.active_scene;
        if scene_changed {
            scenes.active_scene = tel.active_scene.min((SCENE_COUNT - 1) as u8);
            ui_changed = true;
        }
        let same_slot =
            normalize_preset_slot(tel.active_slot) == normalize_preset_slot(preset.slot);
        if same_slot && (scene_changed || !recent_local_edit) {
            let mask = tel.active_blocks_mask & 0x0FFF;
            for (s, m) in preset.modules.iter_mut().enumerate() {
                let en = ((mask >> s) & 1) != 0;
                if m.enabled != en {
                    m.enabled = en;
                    ui_changed = true;
                }
            }
        }
        ui_changed
    }

    #[cfg(test)]
    fn apply_remote_telemetry_scene(
        &mut self,
        tel: &CustomTelemetry,
        recent_local_edit: bool,
    ) -> bool {
        Self::apply_remote_telemetry_scene_to(&mut self.scenes, &mut self.preset, tel, recent_local_edit)
    }

    fn send_fx_power(&mut self, slot_idx: usize, enabled: bool) {
        self.push_undo();
        self.last_ui_edit_at = Some(std::time::Instant::now());
        self.preset.modules[slot_idx].enabled = enabled;
        let payload = build_fx_power(slot_idx as u8, enabled);
        self.log_wire_command(
            0,
            CMD_FX_POWER,
            &payload,
            &format!("FX_POWER slot={slot_idx} enabled={enabled}"),
        );
        if let Some(link) = self.link.as_mut()
            && let Err(e) = link.set_fx_power(slot_idx as u8, enabled)
        {
            self.status_msg = format!("MIDI error: {e}");
        }
        if self.custom_info.is_some() {
            self.poll_custom_telemetry();
        }
    }

    fn supports_usb_fx_loop(&self) -> bool {
        self.custom_info
            .as_ref()
            .is_some_and(|info| info.capabilities & CustomFwInfo::USB_FX_LOOP != 0)
    }

    fn can_select_category(&self, slot: usize, cat: usize) -> bool {
        cat != opengp150_core::CAT_USB_FX_LOOP
            || (self.supports_usb_fx_loop()
                && !self.preset.modules.iter().enumerate().any(|(i, m)| {
                    i != slot && effect_category_from_id(m.effect_id, i) == cat
                }))
    }

    fn send_fx_select(&mut self, slot_idx: usize, fx: &EffectDef) {
        let cat = effect_category_from_id(fx.id, slot_idx);
        if !self.can_select_category(slot_idx, cat) {
            self.status_msg =
                "USB FX Loop requires compatible firmware and one loop block per preset.".into();
            return;
        }
        self.push_undo();
        self.last_ui_edit_at = Some(std::time::Instant::now());
        self.preset.modules[slot_idx].effect_id = fx.id;
        let mut params = default_params_for(fx);
        if cat == 3 && params[opengp150_core::NAM_SLOT_PARAM_IDX] < 0.5 {
            if let Some(idx) = self
                .nam_slot_names
                .iter()
                .position(|(occ, name)| *occ && !name.trim().is_empty())
                .or_else(|| self.nam_slot_names.iter().position(|(occ, _)| *occ))
            {
                params[opengp150_core::NAM_SLOT_PARAM_IDX] = (idx + 1) as f32;
            }
        }
        self.preset.modules[slot_idx].params = params;
        if cat == 4 {
            self.sync_local_cab_match(slot_idx);
        }
        let payload = build_fx_select(slot_idx as u8, fx.id);
        self.log_wire_command(
            0,
            CMD_FX_SELECT,
            &payload,
            &format!("FX_SELECT slot={slot_idx} id=0x{:08x} ({})", fx.id, fx.name),
        );
        if let Some(link) = self.link.as_mut() {
            if let Err(e) = link.select_fx(slot_idx as u8, fx.id) {
                self.status_msg = format!("MIDI error: {e}");
            } else {
                let has_model_param = opengp150_core::model_count(cat) > 1;
                for (p_idx, &val) in params.iter().enumerate() {
                    if has_model_param && opengp150_core::is_model_select_param(cat, opengp150_core::effect_model_from_id(fx.id, slot_idx), p_idx) {
                        continue;
                    }
                    let _ = link.set_fx_param(slot_idx as u8, fx.id, p_idx as u8, val);
                }
            }
        }
        if self.custom_info.is_some() {
            self.poll_custom_telemetry();
        }
    }

    fn send_fx_param(&mut self, slot_idx: usize, param_idx: u8, value: f32) {
        self.last_ui_edit_at = Some(std::time::Instant::now());
        self.preset_dirty = true;
        let fx_id = self.preset.modules[slot_idx].effect_id;
        if (param_idx as usize) < opengp150_core::MAX_SLOT_PARAMS {
            self.preset.modules[slot_idx].params[param_idx as usize] = value;
        }
        let payload = build_fx_param(slot_idx as u8, fx_id, param_idx, value);
        self.log_wire_command(
            0,
            CMD_FX_PARAM,
            &payload,
            &format!("FX_PARAM slot={slot_idx} p={param_idx} val={value:.2}"),
        );
        if let Some(link) = self.link.as_mut()
            && let Err(e) = link.set_fx_param(slot_idx as u8, fx_id, param_idx, value)
        {
            if is_disconnect_err(&e) {
                let msg = format!("Hardware disconnected ({e}) — switched to Demo mode.");
                self.disconnect_hardware();
                self.status_msg = msg;
            } else {
                self.status_msg = format!("MIDI error: {e}");
            }
        }
    }

    fn send_chain_order(&mut self) {
        self.last_ui_edit_at = Some(std::time::Instant::now());
        self.preset_dirty = true;
        let order = self.preset.order;
        if let Ok(payload) = build_chain_order(&order) {
            self.log_wire_command(0, CMD_CHAIN_ORDER, &payload, &format!("CHAIN_ORDER {order:?}"));
        }
        if let Some(link) = self.link.as_mut()
            && let Err(e) = link.set_chain_order(&order)
        {
            if is_disconnect_err(&e) {
                let msg = format!("Hardware disconnected ({e}) — switched to Demo mode.");
                self.disconnect_hardware();
                self.status_msg = msg;
                return;
            }
            self.status_msg = format!("MIDI error: {e}");
        }
        if self.custom_info.is_some() {
            self.poll_custom_telemetry();
        }
    }

    fn send_slot_routes(&mut self) {
        self.preset_dirty = true;
        let routes = self.preset.routes;
        let mut req = Vec::with_capacity(13);
        req.push(1);
        req.extend_from_slice(&routes);
        self.log_wire_command(
            3,
            CMD_CUSTOM_SLOT_ROUTES,
            &req,
            &format!("SLOT_ROUTES {routes:?}"),
        );
        if let Some(link) = self.link.as_mut() {
            match link.set_slot_routes(&routes) {
                Ok(ack) => self.preset.routes = ack,
                Err(e) => self.status_msg = format!("MIDI error: {e}"),
            }
        }
    }

    fn total_dsp_weight(&self) -> f32 {
        self.preset
            .modules
            .iter()
            .enumerate()
            .filter(|(_, m)| m.enabled && !opengp150_core::is_effect_empty(m.effect_id))
            .filter_map(|(slot_idx, m)| {
                let cat = effect_category_from_id(m.effect_id, slot_idx);
                self.db
                    .locate(Some(cat), m.effect_id)
                    .map(|(_, fx)| fx.weight)
            })
            .sum()
    }

    fn clear_slot_to_empty(&mut self, slot_idx: usize) {
        self.push_undo();
        self.last_ui_edit_at = Some(std::time::Instant::now());
        self.fx_search.clear();
        self.preset.modules[slot_idx].enabled = false;
        self.preset.modules[slot_idx].effect_id = opengp150_core::EFFECT_ID_EMPTY;
        self.preset.modules[slot_idx].params = [0.0; opengp150_core::MAX_SLOT_PARAMS];
        if let Some(link) = self.link.as_mut() {
            let _ = link.select_fx(slot_idx as u8, opengp150_core::EFFECT_ID_EMPTY);
            let _ = link.set_fx_power(slot_idx as u8, false);
        }
        if self.custom_info.is_some() {
            self.poll_custom_telemetry();
        }
    }

    fn paste_block_into(&mut self, slot_idx: usize) {
        let Some((copied, route)) = self.clipboard_block.clone() else {
            return;
        };
        self.push_undo();
        self.last_ui_edit_at = Some(std::time::Instant::now());
        self.preset.modules[slot_idx] = copied.clone();
        self.preset.routes[slot_idx] = route;
        if let Some(link) = self.link.as_mut() {
            let _ = link.select_fx(slot_idx as u8, copied.effect_id);
            if !opengp150_core::is_effect_empty(copied.effect_id) {
                for p in 0..15 {
                    let _ = link.set_fx_param(slot_idx as u8, copied.effect_id, p as u8, copied.params[p]);
                }
            }
            let _ = link.set_fx_power(slot_idx as u8, copied.enabled);
            let _ = link.set_slot_routes(&self.preset.routes);
        }
        if self.custom_info.is_some() {
            self.poll_custom_telemetry();
        }
    }
}

impl eframe::App for OpenGp150App {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.shutdown_cleanly();
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if ctx.input(|i| i.viewport().close_requested()) {
            self.shutdown_cleanly();
            return;
        }
        if self.qa_shots.is_some() {
            self.step_qa_shots_pre(ctx);
        }
        // On compact windows (<= 1160 px wide) start with the preset/model sidebar collapsed
        // so the central signal chain and deck keep their full width; the top-bar toggle
        // still opens it on demand.
        if !self.sidebar_auto_checked {
            self.sidebar_auto_checked = true;
            if ctx.screen_rect().width() < 1160.0 {
                self.show_sidebar = false;
            }
        }
        if !self.deferred_drag_updates.is_empty()
            && self
                .last_drag_send_at
                .is_none_or(|t| t.elapsed() >= std::time::Duration::from_millis(33))
        {
            self.last_drag_send_at = Some(std::time::Instant::now());
            let pending = std::mem::take(&mut self.deferred_drag_updates);
            for (s, p, v) in pending {
                self.send_fx_param(s, p, v);
            }
        }
        if !self.ota_startup_checked {
            self.ota_startup_checked = true;
            self.start_ota_check_with_mode(true);
        }
        self.poll_fw_flash(ctx);
        self.poll_ota_reconnect(ctx);
        self.poll_lib_upload(ctx);
        self.poll_ota(ctx);
        self.poll_ble_tasks(ctx);
        self.poll_preset_name_scan(ctx);
        self.poll_live_hardware_sync(ctx);

        let no_text = !ctx.wants_keyboard_input() && !ctx.memory(|m| m.any_popup_open());
        let (zoom_delta, do_undo, do_redo, do_save, toggle_space, scene_key, preset_step, esc_pressed) =
            ctx.input(|i| {
                let zoom = if !i.modifiers.command {
                    0.0_f32
                } else if i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals) {
                    0.1
                } else if i.key_pressed(egui::Key::Minus) {
                    -0.1
                } else if i.key_pressed(egui::Key::Num0) {
                    f32::NAN
                } else {
                    0.0
                };
                let undo = i.modifiers.command && !i.modifiers.shift && i.key_pressed(egui::Key::Z);
                let redo = i.modifiers.command
                    && ((i.modifiers.shift && i.key_pressed(egui::Key::Z))
                        || i.key_pressed(egui::Key::Y));
                let save = i.modifiers.command && i.key_pressed(egui::Key::S);
                let space = no_text && i.key_pressed(egui::Key::Space);
                let plain = no_text && !i.modifiers.command && !i.modifiers.ctrl && !i.modifiers.alt;
                let sc = if !plain {
                    None
                } else if i.key_pressed(egui::Key::Num1) {
                    Some(0u8)
                } else if i.key_pressed(egui::Key::Num2) {
                    Some(1u8)
                } else if i.key_pressed(egui::Key::Num3) {
                    Some(2u8)
                } else if i.key_pressed(egui::Key::Num4) {
                    Some(3u8)
                } else {
                    None
                };
                let p_step = if !plain {
                    0i32
                } else if i.key_pressed(egui::Key::OpenBracket) {
                    -1
                } else if i.key_pressed(egui::Key::CloseBracket) {
                    1
                } else {
                    0
                };
                let esc = i.key_pressed(egui::Key::Escape);
                (zoom, undo, redo, save, space, sc, p_step, esc)
            });
        if zoom_delta.is_nan() {
            self.ui_scale = 1.0;
            self.persist_prefs();
        } else if zoom_delta != 0.0 {
            self.ui_scale = clamp_ui_scale(self.ui_scale + zoom_delta);
            self.persist_prefs();
        }
        ctx.set_zoom_factor(clamp_ui_scale(self.ui_scale));
        if esc_pressed {
            self.ogp_share_code_open = false;
            self.device_popover_open = false;
            self.quick_guide_open = false;
            ctx.data_mut(|d| {
                d.insert_temp(egui::Id::new("opengp150_lcd_maker_open"), false);
                d.insert_temp(
                    egui::Id::new("opengp150_param_picker_target"),
                    None::<ParamPickerTarget>,
                );
            });
        }
        if do_undo {
            self.undo();
        } else if do_redo {
            self.redo();
        }
        if do_save {
            self.save_current_preset(None);
        }
        if let Some(s_idx) = scene_key {
            self.select_scene_slot(s_idx);
        }
        if preset_step != 0 {
            let next_slot = step_preset_slot(self.preset.slot, preset_step);
            if next_slot != normalize_preset_slot(self.preset.slot) {
                self.load_preset_slot(next_slot);
            }
        }
        if toggle_space && self.workspace_view == WorkspaceView::Rig {
            let s = self.selected_slot_idx.min(11);
            if !opengp150_core::is_effect_empty(self.preset.modules[s].effect_id) {
                let next = !self.preset.modules[s].enabled;
                self.send_fx_power(s, next);
            }
        }

        // Dynamic window title with unsaved `*` indicator
        if self.qa_shots.is_none() {
            let cur_slot = normalize_preset_slot(self.preset.slot);
            let dirty_star = if self.preset_dirty { "*" } else { "" };
            let next_title = format!(
                "OpenGP150 Suite v{} — P{cur_slot:03} {}{dirty_star}",
                opengp150_core::FW_VERSION_STR,
                self.preset.name.trim()
            );
            if next_title != self.last_title {
                self.last_title = next_title.clone();
                ctx.send_viewport_cmd(egui::ViewportCommand::Title(next_title));
            }
        }

        // Mirror status_msg updates into a non-blocking floating toast
        if !self.status_msg.is_empty() && self.status_msg != self.last_toast_src {
            let low = self.status_msg.to_ascii_lowercase();
            let kind = if low.contains("failed") || low.contains("error") || low.contains("refused") {
                ToastKind::Error
            } else if low.contains("warn") || low.contains("disconnect") || low.contains("missing") {
                ToastKind::Warn
            } else if low.contains("saved")
                || low.contains("applied")
                || low.contains("exported")
                || low.contains("connected")
                || low.contains("complete")
                || low.contains("copied")
            {
                ToastKind::Success
            } else {
                ToastKind::Info
            };
            self.last_toast_src = self.status_msg.clone();
            if self.qa_shots.is_none() {
                self.toast = Some((self.status_msg.clone(), kind, std::time::Instant::now()));
            }
        }

        let pal = self.theme.palette();

        let mut visuals = if self.theme.is_light() {
            egui::Visuals::light()
        } else {
            egui::Visuals::dark()
        };
        visuals.panel_fill = pal.bg;
        visuals.window_fill = pal.card;
        visuals.window_stroke = Stroke::new(1.0_f32, pal.border);
        visuals.faint_bg_color = pal.card_alt;
        visuals.extreme_bg_color = pal.canvas;
        visuals.override_text_color = Some(pal.text);
        visuals.hyperlink_color = pal.accent;
        visuals.widgets.noninteractive.bg_fill = pal.card;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, pal.border);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, pal.text);
        visuals.widgets.inactive.bg_fill = pal.card_alt;
        visuals.widgets.inactive.weak_bg_fill = pal.card_alt;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, pal.border);
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, pal.text);
        visuals.widgets.hovered.bg_fill = pal.border;
        visuals.widgets.hovered.weak_bg_fill = pal.border;
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, pal.accent);
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, pal.text);
        visuals.widgets.active.bg_fill = pal.accent.linear_multiply(0.28);
        visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, pal.accent);
        visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, pal.text);
        visuals.widgets.open.bg_fill = pal.card_alt;
        visuals.selection.bg_fill = pal.accent.linear_multiply(0.32);
        visuals.selection.stroke = Stroke::new(1.0_f32, pal.accent);
        ctx.set_visuals(visuals);
        ctx.style_mut(|st| {
            st.spacing.scroll = egui::style::ScrollStyle::solid();
            st.spacing.scroll.floating = false;
            st.spacing.scroll.bar_width = 7.0;
        });

        // Zone 1: Top Transport & Hardware Header Bar
        egui::TopBottomPanel::top("gp150_top_bar")
            .frame(
                Frame::new()
                    .fill(pal.bg)
                    .inner_margin(Margin::symmetric(12, 7))
                    .stroke(Stroke::new(1.0_f32, pal.border)),
            )
            .show(ctx, |ui| {
                self.render_top_bar(ui, pal);
            });

        self.render_device_popover(ctx, pal);

        // Subtle Footer Status Strip
        egui::TopBottomPanel::bottom("gp150_status_bar")
            .frame(
                Frame::new()
                    .fill(pal.bg)
                    .inner_margin(Margin::symmetric(12, 5))
                    .stroke(Stroke::new(1.0_f32, pal.border)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (badge_col, badge_txt) = match &self.link {
                        _ if self.fw_flash_rx.is_some() => (pal.warn, "FLASHING FW"),
                        Some(TargetLink::Virtual(_)) => (pal.ok, "VIRTUAL FW"),
                        Some(TargetLink::Hardware(l)) if l.is_ble() => {
                            (pal.accent, "GP-150 BLE")
                        }
                        Some(TargetLink::Hardware(_)) if self.custom_info.is_some() => {
                            (pal.ok, "OPENGP150 LIVE")
                        }
                        Some(TargetLink::Hardware(l)) if l.session_mode == Some(0) => {
                            (pal.warn, "BOOTLOADER (DFU)")
                        }
                        Some(TargetLink::Hardware(_)) => (pal.ok, "LIVE USB"),
                        None => (pal.muted, "OFFLINE / DEMO"),
                    };
                    ui.colored_label(badge_col, RichText::new(badge_txt).strong().small());
                    ui.separator();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let hw_ver = match (&self.link, &self.custom_info) {
                            _ if self.fw_flash_rx.is_some() => "Flashing".to_string(),
                            (Some(_), Some(info)) => {
                                format!("FW v{}", crate::firmware::format_custom_fw_version(info))
                            }
                            (Some(TargetLink::Hardware(l)), None) if l.session_mode == Some(0) => {
                                "DFU".to_string()
                            }
                            (Some(_), None) => "Stock FW".to_string(),
                            (None, _) => "Offline".to_string(),
                        };
                        ui.colored_label(
                            pal.muted,
                            RichText::new(format!(
                                "{} · {} · Est. DSP {:.0}% · GPL-3.0",
                                self.preset.device_name,
                                hw_ver,
                                self.total_dsp_weight()
                            ))
                            .small(),
                        );
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&self.status_msg).small().color(pal.text),
                                )
                                .truncate(),
                            );
                        });
                    });
                });
            });

        // Zone 2: Left Collapsible Preset & Model Sidebar
        if self.show_sidebar {
            egui::SidePanel::left("gp150_left_sidebar")
                .default_width(236.0)
                .width_range(196.0..=320.0)
                .frame(
                    Frame::new()
                        .fill(pal.bg)
                        .inner_margin(Margin::symmetric(10, 10))
                        .stroke(Stroke::new(1.0_f32, pal.border)),
                )
                .show(ctx, |ui| {
                    self.render_left_sidebar(ui, pal);
                });
        }

        // Zones 3 & 4 (Rig) or Vault / Inspector / System workspace
        egui::CentralPanel::default()
            .frame(Frame::new().fill(pal.canvas).inner_margin(Margin::same(12)))
            .show(ctx, |ui| match self.workspace_view {
                WorkspaceView::Rig => {
                    self.render_signal_chain(ui, pal);
                    ui.add_space(10.0);
                    self.render_module_deck(ui, pal);
                }
                WorkspaceView::Stomps => {
                    self.render_stomps_view(ui, pal);
                }
                WorkspaceView::MidiMap => {
                    self.render_midi_map_view(ui, pal);
                }
                WorkspaceView::Vault => {
                    Frame::new()
                        .fill(pal.bg)
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(14))
                        .stroke(Stroke::new(1.0_f32, pal.border))
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("vault_outer_scroll")
                                .auto_shrink([false, false])
                                .max_height(f32::INFINITY)
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new("NAM A2 LITE & CAB IR VAULT")
                                            .strong()
                                            .size(14.0)
                                            .color(pal.text),
                                    );
                                    ui.separator();
                                    self.render_library_tab(ui, pal);
                                });
                        });
                }
                WorkspaceView::Inspector => {
                    Frame::new()
                        .fill(pal.bg)
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(12))
                        .stroke(Stroke::new(1.0_f32, pal.border))
                        .show(ui, |ui| {
                            let mut sa = egui::ScrollArea::vertical()
                                .id_salt("whitebox_page_scroll")
                                .auto_shrink([false, false])
                                .max_height(f32::INFINITY);
                            if self
                                .qa_shots
                                .as_ref()
                                .is_some_and(|q| q.whitebox_scroll_to_bottom)
                            {
                                sa = sa.vertical_scroll_offset(780.0);
                            }
                            sa.show(ui, |ui| {
                                self.render_whitebox_tab(ui, pal);
                            });
                        });
                }
                WorkspaceView::System => {
                    Frame::new()
                        .fill(pal.bg)
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(14))
                        .stroke(Stroke::new(1.0_f32, pal.border))
                        .show(ui, |ui| {
                            ui.set_min_size(ui.available_size());
                            ui.horizontal_wrapped(|ui| {
                                for (tab, lbl) in [
                                    (SystemTab::Global, "Global & EXP"),
                                    (SystemTab::GlobalEq, "Global EQ"),
                                    (SystemTab::TunerDrum, "Tuner & Drum"),
                                    (SystemTab::Setlists, "Setlists"),
                                    (SystemTab::CtrlMap, "EXP / FS Assign"),
                                    (SystemTab::CustomFw, "Engine Telemetry"),
                                    (SystemTab::Firmware, "Firmware (.bin)"),
                                    (SystemTab::SysExLog, "SysEx Trace"),
                                ] {
                                    ui.selectable_value(&mut self.system_tab, tab, lbl);
                                }
                            });
                            ui.separator();
                            match self.system_tab {
                                SystemTab::Global => self.render_global_tab(ui, pal),
                                SystemTab::GlobalEq => self.render_global_eq_tab(ui, pal),
                                SystemTab::TunerDrum => self.render_tuner_drum_tab(ui, pal),
                                SystemTab::Setlists => self.render_setlists_tab(ui, pal),
                                SystemTab::CtrlMap => self.render_ctrl_map_tab(ui, pal),
                                SystemTab::CustomFw => self.render_custom_fw_tab(ui, pal),
                                SystemTab::Firmware => self.render_firmware_tab(ui, pal),
                                SystemTab::SysExLog => self.render_log_tab(ui, pal),
                            }
                        });
                }
            });
        self.render_param_picker_window(ctx, pal);
        self.render_custom_lcd_maker_window(ctx, pal);
        self.render_ogp_share_modal(ctx, pal);
        self.render_quick_guide_modal(ctx, pal);
        self.render_floating_toast(ctx, pal);
        if self.qa_shots.is_some() {
            self.step_qa_shots_post(ctx);
        }
    }
}

impl OpenGp150App {
    fn snapshot_prefs(&self) -> DesktopPrefs {
        DesktopPrefs {
            ui_scale: clamp_ui_scale(self.ui_scale),
            theme: self.theme.id().to_string(),
            workspace_view: self.workspace_view.id().to_string(),
            system_tab: self.system_tab.id().to_string(),
            show_sidebar: self.show_sidebar,
            midi_view_visual: self.midi_view_visual,
            ir_taps: self.audio_cfg.ir_taps,
            sample_rate: self.audio_cfg.sample_rate,
            global_filter_idx: self.global_filter_idx.min(5),
            global_collapsed: self.global_collapsed,
            last_dir: self.last_dir.as_ref().map(|p| p.to_string_lossy().to_string()),
        }
    }

    fn persist_prefs(&self) {
        if self.qa_shots.is_some() {
            return;
        }
        save_desktop_prefs(&self.snapshot_prefs());
    }

    fn file_dialog(&self) -> rfd::FileDialog {
        let mut dlg = rfd::FileDialog::new();
        if let Some(dir) = self.last_dir.as_ref().filter(|p| p.is_dir()) {
            dlg = dlg.set_directory(dir);
        }
        dlg
    }

    fn remember_dir(&mut self, path: &std::path::Path) {
        let dir = if path.is_dir() {
            Some(path.to_path_buf())
        } else {
            path.parent().map(|p| p.to_path_buf())
        };
        if let Some(d) = dir {
            self.last_dir = Some(d);
            self.persist_prefs();
        }
    }

    fn select_scene_slot(&mut self, s_idx: u8) {
        let s_idx = s_idx.min((SCENE_COUNT - 1) as u8);
        if let Some(link) = self.link.as_mut() {
            if let Ok(sc) = link.select_scene(s_idx) {
                self.scenes = sc;
                if let Ok(p) = link.read_preset(None) {
                    self.preset = p;
                }
                self.status_msg = format!("Switched to Scene S{}.", s_idx + 1);
            }
        } else {
            self.scenes.active_scene = s_idx;
            self.status_msg = format!("Switched to Scene S{} (Demo).", s_idx + 1);
        }
    }

    fn render_ogp_share_modal(&mut self, ctx: &egui::Context, pal: Palette) {
        if !self.ogp_share_code_open {
            return;
        }
        let mut open = self.ogp_share_code_open;
        let mut close_now = false;
        egui::Window::new("OGP1 Preset Share Code")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .constrain(true)
            .default_size(Vec2::new(500.0, 290.0))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(
                        "Copy this portable OGP1: code to share your preset, scenes, MIDI & EXP map, or paste a code below and click Apply.",
                    )
                    .small()
                    .color(pal.muted),
                );
                ui.add_space(6.0);
                egui::ScrollArea::vertical()
                    .id_salt("ogp_share_modal_scroll")
                    .max_height(145.0)
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut self.ogp_share_code_buf)
                                .code_editor()
                                .desired_rows(6)
                                .desired_width(f32::INFINITY)
                                .hint_text("Paste OGP1:... share code here"),
                        );
                    });
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(RichText::new("Apply OGP1 Code").strong().color(pal.accent))
                        .clicked()
                    {
                        match crate::ogp_bundle::OgpSharePayload::decode_share_code(
                            &self.ogp_share_code_buf,
                        ) {
                            Ok(payload) => {
                                let nam_occ: Vec<bool> =
                                    self.nam_slot_names.iter().map(|s| s.0).collect();
                                let ir_occ: Vec<bool> =
                                    self.cab_slot_names.iter().map(|s| s.0).collect();
                                self.ogp_missing_assets =
                                    payload.check_missing_assets(&nam_occ, &ir_occ);
                                self.apply_ogp_payload(&payload);
                                close_now = true;
                                self.status_msg = "Applied OGP1: share code.".to_string();
                            }
                            Err(e) => self.status_msg = format!("OGP1 decode failed: {e}"),
                        }
                    }
                    if ui.button("Copy Code").clicked() {
                        if self.ogp_share_code_buf.trim().is_empty() {
                            self.ogp_share_code_buf = self.build_ogp_share_code();
                        }
                        ui.ctx().copy_text(self.ogp_share_code_buf.clone());
                        self.status_msg = "Copied OGP1: share code to clipboard.".to_string();
                    }
                    if ui.button("Refresh from Current Preset").clicked() {
                        self.ogp_share_code_buf = self.build_ogp_share_code();
                    }
                    if ui.button("Close (Esc)").clicked() {
                        close_now = true;
                    }
                });
            });
        self.ogp_share_code_open = open && !close_now;
    }

    fn render_quick_guide_modal(&mut self, ctx: &egui::Context, pal: Palette) {
        if !self.quick_guide_open {
            return;
        }
        let mut open = self.quick_guide_open;
        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("quick_guide_backdrop"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .interactable(true)
            .show(ctx, |ui| {
                let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(
                    rect,
                    CornerRadius::ZERO,
                    Color32::from_black_alpha(if self.theme.is_light() { 70 } else { 150 }),
                );
                if resp.clicked() {
                    open = false;
                }
            });
        egui::Window::new("Quick Guide")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .constrain(true)
            .fade_in(false)
            .order(egui::Order::Foreground)
            .frame(
                Frame::new()
                    .fill(pal.card)
                    .corner_radius(CornerRadius::same(10))
                    .stroke(Stroke::new(1.2_f32, pal.border))
                    .inner_margin(Margin::same(14))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 8],
                        blur: 24,
                        spread: 0,
                        color: Color32::from_black_alpha(if self.theme.is_light() { 40 } else { 150 }),
                    }),
            )
            .default_size(Vec2::new(780.0, 560.0))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    segmented_control(
                        ui,
                        "quick_guide_tab_seg",
                        &mut self.quick_guide_tab,
                        &[
                            (0u8, "5-Minute Quick Start"),
                            (1, "Amp & FX Character Reference"),
                        ],
                        pal.accent,
                        pal,
                        false,
                    );
                });
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(6.0);

                if self.quick_guide_tab == 0 {
                    egui::ScrollArea::vertical()
                        .id_salt("quick_guide_start_scroll")
                        .show(ui, |ui| {
                            let step_card = |ui: &mut Ui, title: &str, body: &str| {
                                Frame::new()
                                    .fill(pal.card_alt)
                                    .corner_radius(CornerRadius::same(8))
                                    .stroke(Stroke::new(1.0_f32, pal.border))
                                    .inner_margin(Margin::same(12))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.label(
                                            RichText::new(title)
                                                .size(13.0)
                                                .strong()
                                                .color(pal.accent),
                                        );
                                        ui.add_space(4.0);
                                        ui.label(RichText::new(body).size(12.0).color(pal.text));
                                    });
                                ui.add_space(8.0);
                            };

                            step_card(
                                ui,
                                "1. Hardware Controls & Navigation",
                                "Turn PARA to select a block or scroll settings. Press PARA to open full paged parameters or confirm. Press BACK to step up one level. EDIT switches between the play view and the 2x6 chain editor. Tap FS A / FS B to perform active mode actions; hold FS A+B to toggle Looper directly (or Cycle Modes, selectable in System -> Control -> FS A+B Hold). Use Enabled Modes and Hybrid Layout to tailor gig switching.",
                            );
                            step_card(
                                ui,
                                "2. LCD View Modes (Simplified | Original | Custom)",
                                "Simplified: high-contrast play view with inline 2x6 Stomp Edit and 3 rotary quick knobs. Original: classic 12-block signal chain with bottom knob strip. Custom: build your own 320x240 layout and remap EDIT / PARA Press / BACK / GLOBAL in Custom LCD GUI Maker.",
                            );
                            step_card(
                                ui,
                                "3. 3-Step Expression Pedal (EXP1) Calibration",
                                "Open System -> Global & EXP (or EXP / FS Assign). Step 1: rock EXP1 fully heel-down and capture Heel. Step 2: rock fully toe-down and capture Toe. Step 3: confirm toe-switch press sensitivity (EXP 1-A <-> EXP 1-B) and optional heel/toe auto-engage for Wah or EXP Pitch.",
                            );
                            step_card(
                                ui,
                                "4. Loading NAM A2-Lite Neural Models & Cab IRs",
                                "Open NAM / IR Vault (or click Import inside any NAM or CAB block). Choose any slot 1..20, pick a .nam (WaveNet A2-Lite) or .wav IR file, choose 44.1 kHz or 48.0 kHz IR precision, and upload over USB-MIDI or BLE. IR resolution (512 / 1024 / 2048 taps) persists globally.",
                            );
                            step_card(
                                ui,
                                "5. Safe Firmware Updates (macOS / Windows / Linux / Android)",
                                "Always connect via USB cable (or stable BLE on mobile) and open System -> Firmware (.bin). The Suite verifies package headers, CRC-32 checksums, and hardware safety checks before writing flash. Every 4 KB sector is verified atomically; never power off until the pedal auto-reboots. Your P001 bank, IRs, and NAM slots stay preserved.",
                            );
                        });
                } else {
                    // Tab 2: Live searchable Amp & FX Character Reference (100% trademark-free)
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.quick_guide_search)
                                .desired_width(220.0)
                                .hint_text("Search topology, tone, or use..."),
                        );
                        ui.separator();
                        for (ci, clbl) in [
                            (0u8, "All"),
                            (1, "Clean"),
                            (2, "Crunch"),
                            (3, "High-Gain"),
                            (4, "Bass"),
                            (5, "Acoustic"),
                            (6, "Drives"),
                            (7, "Pitch"),
                            (8, "Mod/Time"),
                        ] {
                            let active = self.quick_guide_cat == ci;
                            let b = egui::Button::new(
                                RichText::new(clbl).small().strong().color(if active {
                                    wcag_contrast_fg(pal.accent)
                                } else {
                                    pal.text
                                }),
                            )
                            .fill(if active { pal.accent } else { pal.card_alt })
                            .corner_radius(CornerRadius::same(5));
                            if ui.add(b).clicked() {
                                self.quick_guide_cat = ci;
                            }
                        }
                    });
                    ui.add_space(8.0);

                    struct RefEntry {
                        cat: u8,
                        cat_lbl: &'static str,
                        name: &'static str,
                        topology: &'static str,
                        character: &'static str,
                        uses: &'static str,
                    }
                    const ENTRIES: &[RefEntry] = &[
                        // Clean Amps (cat=1)
                        RefEntry { cat: 1, cat_lbl: "Clean", name: "DBLCAL · Twin Cali Clean", topology: "Dual-6L6 high-headroom clean, passive mid-scoop stack", character: "Glassy top end, scooped midrange, tight punchy lows", uses: "Studio cleans, funk, ambient pedal platform" },
                        RefEntry { cat: 1, cat_lbl: "Clean", name: "CLNPOP · Clean Pop", topology: "Solid-headroom studio preamp, neutral tilt EQ", character: "Balanced, clear transients, wide stereo platform", uses: "Direct DI, pop rhythm, heavy FX stacks" },
                        RefEntry { cat: 1, cat_lbl: "Clean", name: "BOUTQ · Boutique Clean", topology: "Cathode-follower clean stage, airy tone recovery", character: "Chimey highs, articulate lows, dynamic bloom", uses: "Neo-soul, indie chords, fingerstyle" },
                        RefEntry { cat: 1, cat_lbl: "Clean", name: "DOM30 · Brit Dom 30", topology: "EL84 cathode-biased push-pull stage (Norm / TopBst)", character: "Bell-like chime, sweet edge-of-breakup compression", uses: "Jangly rhythm, indie rock, expressive lead" },
                        RefEntry { cat: 1, cat_lbl: "Clean", name: "TWD59 · Tweed 59", topology: "4x10 cathode-follower passive TMB, tube/diode rect", character: "Warm midrange, loose bloom, tactile sag", uses: "Roots, blues, vintage country grit" },
                        // Crunch Amps (cat=2)
                        RefEntry { cat: 2, cat_lbl: "Crunch", name: "STK800 · Brit Stack 800", topology: "3-stage cascaded preamp, EL34 push-pull power", character: "Focused upper-mid bite, tight percussive bark", uses: "Classic rock riffs, boosted hard-rock leads" },
                        RefEntry { cat: 2, cat_lbl: "Crunch", name: "ROAR120 · Citrus Roar 120", topology: "Thick cathode-coupled preamp, warm plate sag", character: "Woolly low-mids, syrupy harmonic growl", uses: "Alt-rock, fuzzy chords, warm solo sustain" },
                        RefEntry { cat: 2, cat_lbl: "Crunch", name: "PLX68 · Brit Plex 68", topology: "Non-master 4-input jumper/bright/norm -> EL34", character: "Open roar, woody harmonic bloom, cleans up on volume", uses: "Blues-rock, open arena power chords" },
                        RefEntry { cat: 2, cat_lbl: "Crunch", name: "BTQODS · Boutique ODS", topology: "Mid-focused TMB -> switchable smooth OD stages", character: "Vocal mid sustain, soft-knee singing compression", uses: "Fusion lead, blues legato, studio soloing" },
                        // High-Gain Amps (cat=3)
                        RefEntry { cat: 3, cat_lbl: "High-Gain", name: "SLT515 · High Gain 515", topology: "5-stage high-gain cascade, cold-clipper & tight NFB", character: "Aggressive midrange cut, ultra-fast palm mute tracking", uses: "Modern metal, tight drop-tuned rhythm" },
                        RefEntry { cat: 3, cat_lbl: "High-Gain", name: "RECTO · Modern Recto", topology: "Dual-rectifier high-gain preamp, deep bass scoop", character: "Massive wall of lows, sizzling upper harmonic bite", uses: "Heavy rock, down-tuned chords, wide doubles" },
                        RefEntry { cat: 3, cat_lbl: "High-Gain", name: "TRDCH3 · Dual Tread Ch3", topology: "Modern lead voicing, high-headroom 6L6 power stage", character: "Thick saturated low-end with crisp pick attack", uses: "Heavy lead, drop-C rhythm, progressive riffs" },
                        RefEntry { cat: 3, cat_lbl: "High-Gain", name: "USHI65 · US High 65", topology: "Tight low-cut 5-stage triode + 39k cold clipper", character: "Laser-tight bass, surgical articulation, resonant punch", uses: "Technical metal, djent, fast alternate picking" },
                        // Bass Amps (cat=4)
                        RefEntry { cat: 4, cat_lbl: "Bass", name: "BASS15 · Studio Bass 15", topology: "Flat Baxandall/James EQ, Mid Shift, Ultra-Lo/Hi", character: "Round tube warmth, even low-B definition", uses: "Studio tracking, R&B, classic rock bass" },
                        RefEntry { cat: 4, cat_lbl: "Bass", name: "BS300 · Tube Bass 300", topology: "300W 6550/KT88 tube head, Baxandall + Mid Shift", character: "Authoritative punch, musical harmonic drive", uses: "Live rock bass, picked punk/metal tone" },
                        // Acoustic (cat=5)
                        RefEntry { cat: 5, cat_lbl: "Acoustic", name: "ACPRE · Acoustic Studio Pre", topology: "Body resonance EQ, anti-feedback notch, optical comp", character: "Natural airy shimmer, controlled piezo transients", uses: "Steel/nylon acoustic-electric direct to PA" },
                        // Drives (cat=6)
                        RefEntry { cat: 6, cat_lbl: "Drives", name: "Green Skreamer", topology: "Mid-hump soft-clip op-amp overdrive", character: "Tightens sub-bass, lifts vocal upper-mids", uses: "Tightening high-gain amps, blues boost" },
                        RefEntry { cat: 6, cat_lbl: "Drives", name: "Asym OD / Gold Boost", topology: "Asymmetric diode clipping / clean treble boost", character: "Dynamic pick sensitivity, open harmonic grit", uses: "Edge-of-breakup push, solo level lift" },
                        RefEntry { cat: 6, cat_lbl: "Drives", name: "Ge Fuzz / Classic Fuzz", topology: "Transistor saturator with warm sag", character: "Thick sustaining fuzz, cleans up with guitar vol", uses: "Psychedelic leads, sludgy riffs" },
                        // Pitch FX (cat=7)
                        RefEntry { cat: 7, cat_lbl: "Pitch", name: "PITCH · Pitch Shift", topology: "Dual-window Hann/WSOLA shifter in SDRAM", character: "Low-latency +/-24 st, fine detune, Mono/Poly track", uses: "Drop tuning, octave bass/organ textures, detune" },
                        RefEntry { cat: 7, cat_lbl: "Pitch", name: "SMHARM · Smart Harm", topology: "4x-decimated YIN pitch tracker + diatonic quantizer", character: "Musical scale-locked thirds, fifths, sixths, octaves", uses: "Twin-guitar harmonized leads, soaring hooks" },
                        RefEntry { cat: 7, cat_lbl: "Pitch", name: "EXPPCH · EXP Pitch", topology: "Exponentially smoothed ratio sweep bound to EXP1", character: "Zipper-free real-time bend with 5 quick presets", uses: "Pitch-bend dives, octave swells, +7th bends" },
                        // Mod / Time (cat=8)
                        RefEntry { cat: 8, cat_lbl: "Mod/Time", name: "Stereo Chorus / Tremolo / Phaser", topology: "BBD-voiced LFO modulation & optical/bias tremolo", character: "Lush stereo width, warm vintage swirl", uses: "Clean arpeggios, shimmering pads, surf/blues" },
                        RefEntry { cat: 8, cat_lbl: "Mod/Time", name: "Studio Digital / Analog Delay", topology: "Clock-synced stereo delay with feedback damping", character: "Crisp modern repeats or dark decaying trails", uses: "Slapback, dotted-8th rhythmic lines, solo air" },
                        RefEntry { cat: 8, cat_lbl: "Mod/Time", name: "Tight Room / Plate / Hall Reverb", topology: "Multi-tap algorithmic diffusion tanks", character: "Natural cab space through lush ambient decay", uses: "Dry-room realism, ballads, cinematic washes" },
                    ];

                    let needle = self.quick_guide_search.trim().to_ascii_lowercase();
                    let filtered: Vec<&RefEntry> = ENTRIES
                        .iter()
                        .filter(|e| {
                            (self.quick_guide_cat == 0 || e.cat == self.quick_guide_cat)
                                && (needle.is_empty()
                                    || e.name.to_ascii_lowercase().contains(&needle)
                                    || e.cat_lbl.to_ascii_lowercase().contains(&needle)
                                    || e.topology.to_ascii_lowercase().contains(&needle)
                                    || e.character.to_ascii_lowercase().contains(&needle)
                                    || e.uses.to_ascii_lowercase().contains(&needle))
                        })
                        .collect();

                    egui::ScrollArea::vertical()
                        .id_salt("quick_guide_ref_scroll")
                        .show(ui, |ui| {
                            if filtered.is_empty() {
                                ui.label(RichText::new("No models match your search.").color(pal.muted));
                            } else {
                                for e in filtered {
                                    Frame::new()
                                        .fill(pal.card_alt)
                                        .corner_radius(CornerRadius::same(7))
                                        .stroke(Stroke::new(1.0_f32, pal.border))
                                        .inner_margin(Margin::symmetric(12, 9))
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(e.name)
                                                        .size(13.0)
                                                        .strong()
                                                        .color(pal.text),
                                                );
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(egui::Align::Center),
                                                    |ui| {
                                                        ui.label(
                                                            RichText::new(e.cat_lbl)
                                                                .small()
                                                                .strong()
                                                                .color(pal.accent),
                                                        );
                                                    },
                                                );
                                            });
                                            ui.add_space(2.0);
                                            ui.label(
                                                RichText::new(format!("Topology: {}", e.topology))
                                                    .size(12.0)
                                                    .color(pal.muted),
                                            );
                                            ui.label(
                                                RichText::new(format!("Character: {}  |  Best for: {}", e.character, e.uses))
                                                    .size(12.0)
                                                    .color(pal.text),
                                            );
                                        });
                                    ui.add_space(6.0);
                                }
                            }
                        });
                }
            });
        self.quick_guide_open = open;
    }

    fn render_floating_toast(&mut self, ctx: &egui::Context, pal: Palette) {
        let Some((msg, kind, since)) = self.toast.clone() else {
            return;
        };
        let elapsed = since.elapsed().as_secs_f32();
        if elapsed >= 3.6 {
            self.toast = None;
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(80));
        let alpha = if elapsed > 3.0 {
            ((3.6 - elapsed) / 0.6).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let accent = match kind {
            ToastKind::Success => pal.ok,
            ToastKind::Warn => pal.warn,
            ToastKind::Error => pal.danger,
            ToastKind::Info => pal.accent,
        };
        egui::Area::new(egui::Id::new("opengp150_floating_toast"))
            .order(egui::Order::Foreground)
            .interactable(false)
            .anchor(Align2::RIGHT_BOTTOM, Vec2::new(-16.0, -34.0))
            .show(ctx, |ui| {
                Frame::new()
                    .fill(pal.card.gamma_multiply(alpha))
                    .corner_radius(CornerRadius::same(8))
                    .stroke(Stroke::new(1.2_f32, accent.gamma_multiply(alpha)))
                    .inner_margin(Margin::symmetric(12, 7))
                    .show(ui, |ui| {
                        ui.set_max_width(420.0);
                        ui.horizontal(|ui| {
                            let (dot, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                            ui.painter()
                                .circle_filled(dot.center(), 3.5, accent.gamma_multiply(alpha));
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&msg)
                                        .small()
                                        .strong()
                                        .color(pal.text.gamma_multiply(alpha)),
                                )
                                .truncate(),
                            );
                        });
                    });
            });
    }
}

impl OpenGp150App {
    fn step_qa_shots_pre(&mut self, ctx: &egui::Context) {
        let (qa_mode, qa_total) = match self.qa_shots.as_ref() {
            Some(qa) => (qa.mode, qa.total_steps()),
            None => return,
        };
        if self.qa_shots.as_ref().is_some_and(|qa| qa.step >= qa_total) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        // Check for incoming screenshot event first.
        if self.qa_shots.as_ref().is_some_and(|qa| qa.phase == 3) {
            let shot = ctx.input(|i| {
                i.events.iter().find_map(|ev| match ev {
                    egui::Event::Screenshot { image, .. } => Some(image.clone()),
                    _ => None,
                })
            });
            if let Some(img) = shot {
                if let Some(ref mut qa) = self.qa_shots {
                    let path = qa.out_dir.join(qa.filename(qa.step));
                    let _ = crate::emulator::write_png_rgba(
                        &path,
                        img.size[0],
                        img.size[1],
                        img.as_raw(),
                    );
                    println!("Saved Desktop QA shot: {} ({}x{})", path.display(), img.size[0], img.size[1]);
                    qa.step += 1;
                    qa.phase = 0;
                    qa.settle_frames = 0;
                    qa.whitebox_scroll_to_bottom = false;
                    if qa.step >= qa_total {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        return;
                    }
                }
            }
            ctx.request_repaint();
            return;
        }

        let phase0_step = self
            .qa_shots
            .as_ref()
            .filter(|qa| qa.phase == 0)
            .map(|qa| qa.step);
        if let Some(step) = phase0_step {
            let open_id = egui::Id::new("opengp150_lcd_maker_open");
            ctx.data_mut(|d| d.insert_temp(open_id, false));
            self.ogp_share_code_open = false;
            self.ui_scale = 1.0;
            let mut size = Vec2::new(1280.0, 820.0);
            let mut scroll_wb_bot = false;
            if qa_mode == QaSuiteMode::CommunityUpdate {
                self.device_popover_open = false;
                self.rig_looper_open = false;
                self.show_sidebar = false;
                self.quick_guide_open = false;
                self.theme = ThemeKind::DarkStudio;
                size = Vec2::new(1366.0, 820.0);
                match step {
                    0 => {
                        self.workspace_view = WorkspaceView::Inspector;
                        self.whitebox_inspect_choice = 10; // PLX68
                    }
                    1 => {
                        self.workspace_view = WorkspaceView::Rig;
                        self.preset.modules[0].effect_id =
                            opengp150_core::effect_id_for_model(0, 8);
                        self.preset.modules[0].enabled = true;
                        self.preset.modules[0].params[0] = 35.0;
                        self.preset.modules[0].params[1] = 0.0;
                        self.preset.modules[0].params[2] = 12.0;
                        self.preset.modules[0].params[3] = 1.0;
                        self.preset.modules[0].params[4] = 100.0;
                        self.preset.modules[0].params[5] = 80.0;
                        self.selected_slot_idx = 0;
                    }
                    2 => {
                        self.workspace_view = WorkspaceView::System;
                        self.system_tab = SystemTab::Global;
                        self.global_filter_idx = 2; // Control
                        self.global.enabled_fs_modes = 0b01111; // Preset, Stomp, Scene, Hybrid
                        self.global.hybrid_layout = opengp150_core::HYBRID_LAYOUT_PRESET_FIRST;
                        scroll_wb_bot = true;
                    }
                    _ => {
                        self.workspace_view = WorkspaceView::Rig;
                        self.quick_guide_open = true;
                        self.quick_guide_tab = 1; // Amp & FX Character Reference
                        self.quick_guide_cat = 0;
                        self.quick_guide_search.clear();
                    }
                }
            } else if qa_mode == QaSuiteMode::Overhaul {
                // Ensure CAB uses built-in Dual-Mic mode (IR slot 0) so Mic A/B layout is exercised.
                self.preset.modules[6].effect_id =
                    opengp150_core::effect_id_for_model(6, 0);
                self.preset.modules[6].enabled = true;
                self.preset.modules[6].params[opengp150_core::CAB_IR_SLOT_PARAM_IDX] = 0.0;
                self.preset.modules[4].enabled = true;
                self.preset.modules[3].effect_id =
                    opengp150_core::effect_id_for_model(3, 0);
                self.preset.modules[3].enabled = true;
                self.device_popover_open = false;
                self.rig_looper_open = false;
                self.show_sidebar = false;
                match step {
                    0 => {
                        size = Vec2::new(1024.0, 680.0);
                        self.theme = ThemeKind::DarkStudio;
                        self.workspace_view = WorkspaceView::Rig;
                        self.selected_slot_idx = 4;
                    }
                    1 => {
                        size = Vec2::new(1366.0, 820.0);
                        self.theme = ThemeKind::DarkStudio;
                        self.workspace_view = WorkspaceView::Rig;
                        self.selected_slot_idx = 4;
                    }
                    2 => {
                        size = Vec2::new(1680.0, 960.0);
                        self.theme = ThemeKind::DarkStudio;
                        self.workspace_view = WorkspaceView::Rig;
                        self.selected_slot_idx = 4;
                    }
                    3 => {
                        size = Vec2::new(1024.0, 680.0);
                        self.theme = ThemeKind::DarkStudio;
                        self.workspace_view = WorkspaceView::Rig;
                        self.selected_slot_idx = 6;
                    }
                    4 => {
                        size = Vec2::new(1366.0, 820.0);
                        self.theme = ThemeKind::DarkStudio;
                        self.workspace_view = WorkspaceView::Rig;
                        self.selected_slot_idx = 6;
                    }
                    5 => {
                        size = Vec2::new(1680.0, 960.0);
                        self.theme = ThemeKind::DarkStudio;
                        self.workspace_view = WorkspaceView::Rig;
                        self.selected_slot_idx = 6;
                    }
                    6 => {
                        size = Vec2::new(1366.0, 820.0);
                        self.theme = ThemeKind::DaylightLab;
                        self.workspace_view = WorkspaceView::Rig;
                        self.selected_slot_idx = 6;
                    }
                    7 => {
                        size = Vec2::new(1366.0, 820.0);
                        self.theme = ThemeKind::DarkStudio;
                        self.workspace_view = WorkspaceView::Rig;
                        self.selected_slot_idx = 3;
                    }
                    8 => {
                        size = Vec2::new(1366.0, 820.0);
                        self.theme = ThemeKind::DarkStudio;
                        self.workspace_view = WorkspaceView::Stomps;
                        self.midi_view_visual = true;
                        self.selected_stomp_idx = 4;
                    }
                    9 => {
                        size = Vec2::new(1366.0, 820.0);
                        self.theme = ThemeKind::DarkStudio;
                        self.workspace_view = WorkspaceView::MidiMap;
                        self.midi_map_advanced = false;
                    }
                    10 => {
                        size = Vec2::new(1366.0, 820.0);
                        self.theme = ThemeKind::DarkStudio;
                        self.workspace_view = WorkspaceView::Inspector;
                    }
                    11 => {
                        size = Vec2::new(1366.0, 820.0);
                        self.theme = ThemeKind::DarkStudio;
                        self.workspace_view = WorkspaceView::System;
                        self.system_tab = SystemTab::GlobalEq;
                    }
                    _ => {
                        size = Vec2::new(1366.0, 820.0);
                        self.theme = ThemeKind::DaylightLab;
                        self.workspace_view = WorkspaceView::Rig;
                        self.selected_slot_idx = 4;
                    }
                }
            } else if qa_mode == QaSuiteMode::PolishBefore {
                // Ensure dual-amp Amp Mix is active on slot 7 so the parallel split is visible.
                let mix_slot = 7usize;
                self.preset.modules[mix_slot].effect_id =
                    opengp150_core::default_effect_id_for_category(12);
                self.preset.modules[mix_slot].enabled = true;
                self.preset.modules[mix_slot].params[0] = 2.0; // STK800
                self.preset.modules[mix_slot].params[6] = 0.0; // Built-in AMP B
                self.preset.modules[mix_slot].params[12] = 50.0;
                self.preset.modules[mix_slot].params[15] = 0.0; // Dual parallel
                self.midi_diag.stomp_active_mask = 0b0000_1011_0101;
                self.midi_cfg.apply_four_switch_template();
                match step {
                    0 => {
                        self.theme = ThemeKind::DarkStudio;
                        self.workspace_view = WorkspaceView::Rig;
                        self.show_sidebar = false;
                        self.selected_slot_idx = mix_slot;
                    }
                    1 => {
                        self.theme = ThemeKind::DarkStudio;
                        self.workspace_view = WorkspaceView::Rig;
                        self.show_sidebar = false;
                        self.selected_slot_idx = 4;
                    }
                    2 => {
                        self.theme = ThemeKind::DarkStudio;
                        self.workspace_view = WorkspaceView::MidiMap;
                        self.show_sidebar = false;
                    }
                    3 => {
                        self.theme = ThemeKind::DarkStudio;
                        self.workspace_view = WorkspaceView::Stomps;
                        self.show_sidebar = false;
                        self.midi_view_visual = true;
                        self.selected_stomp_idx = 4;
                    }
                    _ => {
                        self.theme = ThemeKind::DarkStudio;
                        self.workspace_view = WorkspaceView::System;
                        self.system_tab = SystemTab::GlobalEq;
                        self.show_sidebar = false;
                    }
                }
            } else if qa_mode == QaSuiteMode::PolishAfter {
                let mix_slot = 7usize;
                self.preset.modules[mix_slot].effect_id =
                    opengp150_core::default_effect_id_for_category(12);
                self.preset.modules[mix_slot].enabled = true;
                self.preset.modules[mix_slot].params[0] = 2.0; // STK800
                self.preset.modules[mix_slot].params[6] = 0.0; // Built-in AMP B
                self.preset.modules[mix_slot].params[12] = 50.0;
                self.preset.modules[mix_slot].params[15] = 0.0; // Dual parallel
                self.midi_diag.stomp_active_mask = 0b0000_1011_0101;
                self.midi_cfg.apply_four_switch_template();
                self.midi_cfg.cc_maps[0] = MidiCcParamMap {
                    enabled: true,
                    cc_num: 21,
                    cc_lsb: 0xFF,
                    midi_ch: 0,
                    block_slot: 2,
                    param_idx: 0,
                    min_pct: 0,
                    max_pct: 100,
                    curve: 0,
                    invert: false,
                    mode: 0,
                };
                self.midi_cfg.cc_maps[1] = MidiCcParamMap {
                    enabled: true,
                    cc_num: 11,
                    cc_lsb: 0xFF,
                    midi_ch: 0,
                    block_slot: 1,
                    param_idx: 1,
                    min_pct: 0,
                    max_pct: 100,
                    curve: 0,
                    invert: false,
                    mode: 0,
                };
                self.device_popover_open = false;
                self.device_popover_anchor = Pos2::new(1268.0, 44.0);
                self.rig_looper_open = false;
                match step {
                    0 => {
                        self.theme = ThemeKind::DarkStudio;
                        self.workspace_view = WorkspaceView::Rig;
                        self.show_sidebar = false;
                        self.selected_slot_idx = mix_slot;
                    }
                    1 => {
                        self.theme = ThemeKind::WarmAmber;
                        self.workspace_view = WorkspaceView::Rig;
                        self.show_sidebar = false;
                        self.selected_slot_idx = 4;
                        self.device_popover_open = true;
                    }
                    2 => {
                        self.theme = ThemeKind::DaylightLab;
                        self.workspace_view = WorkspaceView::Rig;
                        self.show_sidebar = false;
                        self.selected_slot_idx = 4;
                        self.device_popover_open = true;
                    }
                    3 => {
                        self.theme = ThemeKind::DarkStudio;
                        self.workspace_view = WorkspaceView::MidiMap;
                        self.midi_map_advanced = false;
                        self.show_sidebar = false;
                    }
                    4 => {
                        self.theme = ThemeKind::DarkStudio;
                        self.workspace_view = WorkspaceView::MidiMap;
                        self.midi_map_advanced = true;
                        self.show_sidebar = false;
                    }
                    5 => {
                        self.theme = ThemeKind::DarkStudio;
                        self.workspace_view = WorkspaceView::Stomps;
                        self.show_sidebar = false;
                        self.midi_view_visual = true;
                        self.selected_stomp_idx = 4;
                    }
                    _ => {
                        self.theme = ThemeKind::DarkStudio;
                        self.workspace_view = WorkspaceView::System;
                        self.system_tab = SystemTab::GlobalEq;
                        self.show_sidebar = false;
                    }
                }
            } else {
            match step {
                0 => {
                    self.theme = ThemeKind::DarkStudio;
                    self.workspace_view = WorkspaceView::Rig;
                    self.show_sidebar = true;
                    self.selected_slot_idx = 4;
                }
                1 => {
                    size = Vec2::new(920.0, 660.0);
                    self.theme = ThemeKind::WarmAmber;
                    self.workspace_view = WorkspaceView::Rig;
                    self.show_sidebar = false;
                    self.selected_slot_idx = 4;
                }
                2 => {
                    self.theme = ThemeKind::DarkStudio;
                    self.workspace_view = WorkspaceView::Inspector;
                    self.show_sidebar = false;
                }
                3 => {
                    self.theme = ThemeKind::DarkStudio;
                    self.workspace_view = WorkspaceView::Inspector;
                    self.show_sidebar = false;
                    scroll_wb_bot = true;
                }
                4 => {
                    self.theme = ThemeKind::DarkStudio;
                    self.workspace_view = WorkspaceView::Rig;
                    self.show_sidebar = false;
                    ctx.data_mut(|d| d.insert_temp(open_id, true));
                }
                5 => {
                    size = Vec2::new(920.0, 660.0);
                    self.theme = ThemeKind::StudioSlate;
                    self.workspace_view = WorkspaceView::Rig;
                    self.show_sidebar = false;
                    ctx.data_mut(|d| d.insert_temp(open_id, true));
                }
                6 => {
                    self.theme = ThemeKind::DarkStudio;
                    self.workspace_view = WorkspaceView::System;
                    self.system_tab = SystemTab::Global;
                    self.show_sidebar = false;
                }
                7 => {
                    size = Vec2::new(920.0, 660.0);
                    self.theme = ThemeKind::DaylightLab;
                    self.workspace_view = WorkspaceView::System;
                    self.system_tab = SystemTab::Global;
                    self.show_sidebar = false;
                }
                8 => {
                    self.theme = ThemeKind::DarkStudio;
                    self.workspace_view = WorkspaceView::Vault;
                    self.lib_kind = LibraryKind::Nam;
                    self.show_sidebar = false;
                }
                9 => {
                    self.theme = ThemeKind::WarmAmber;
                    self.workspace_view = WorkspaceView::Vault;
                    self.lib_kind = LibraryKind::CabIr;
                    self.show_sidebar = false;
                }
                10 => {
                    self.theme = ThemeKind::DarkStudio;
                    self.workspace_view = WorkspaceView::Stomps;
                    self.show_sidebar = false;
                }
                11 => {
                    self.theme = ThemeKind::DarkStudio;
                    self.workspace_view = WorkspaceView::System;
                    self.system_tab = SystemTab::CtrlMap;
                    self.show_sidebar = false;
                }
                12 => {
                    self.theme = ThemeKind::DarkStudio;
                    self.workspace_view = WorkspaceView::System;
                    self.system_tab = SystemTab::Setlists;
                    self.show_sidebar = false;
                }
                13 => {
                    self.theme = ThemeKind::DarkStudio;
                    self.workspace_view = WorkspaceView::System;
                    self.system_tab = SystemTab::TunerDrum;
                    self.show_sidebar = false;
                }
                14 => {
                    self.theme = ThemeKind::DarkStudio;
                    self.workspace_view = WorkspaceView::Rig;
                    self.show_sidebar = true;
                    self.ogp_share_code_buf = self.build_ogp_share_code();
                    self.ogp_share_code_open = true;
                }
                _ => {
                    self.theme = ThemeKind::DaylightLab;
                    self.workspace_view = WorkspaceView::Rig;
                    self.show_sidebar = true;
                    self.selected_slot_idx = 4;
                }
            }
            }
            if let Some(ref mut qa) = self.qa_shots {
                qa.whitebox_scroll_to_bottom = scroll_wb_bot;
                qa.phase = 1;
                qa.settle_frames = 0;
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
            ctx.request_repaint();
        }
    }

    fn step_qa_shots_post(&mut self, ctx: &egui::Context) {
        let Some(ref mut qa) = self.qa_shots else {
            return;
        };
        if qa.phase == 1 {
            qa.settle_frames += 1;
            if qa.settle_frames >= 5 {
                qa.phase = 2;
            }
            ctx.request_repaint();
        } else if qa.phase == 2 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            qa.phase = 3;
            ctx.request_repaint();
        }
    }
}

impl OpenGp150App {
    fn render_top_bar(&mut self, ui: &mut Ui, pal: Palette) {
        let _top_layout = compute_top_bar_layout(ui.available_width(), self.ui_scale);
        // Row 1: Transport, Preset, Save, Undo/Redo, BPM/Tap, Live Meters & Connection Menu
        egui::ScrollArea::horizontal()
            .id_salt("top_bar_row1_scroll")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    // 1. Left: Sidebar toggle + OpenGP150 Suite Badge + Preset Badge + Editable Name + Save + Undo/Redo
                    if icon_button(
                        ui,
                        UiIcon::Sidebar,
                        Vec2::new(28.0, 26.0),
                        if self.show_sidebar { pal.accent } else { pal.text },
                        if self.show_sidebar { pal.card_alt } else { pal.card },
                        true,
                        "Toggle Preset & Model Sidebar",
                    )
                    .clicked()
                    {
                        self.show_sidebar = !self.show_sidebar;
                    }

                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let (p_rect, _) =
                            ui.allocate_exact_size(Vec2::new(18.0, 14.0), Sense::hover());
                        let pts: [(f32, f32); 7] = [
                            (230.0, 512.0),
                            (352.0, 512.0),
                            (424.0, 316.0),
                            (516.0, 708.0),
                            (606.0, 432.0),
                            (664.0, 512.0),
                            (794.0, 512.0),
                        ];
                        let mapped: Vec<Pos2> = pts
                            .iter()
                            .map(|&(nx, ny)| {
                                Pos2::new(
                                    p_rect.left() + p_rect.width() * ((nx - 210.0) / 604.0),
                                    p_rect.top() + p_rect.height() * ((ny - 260.0) / 504.0),
                                )
                            })
                            .collect();
                        ui.painter().add(egui::Shape::line(
                            mapped,
                            Stroke::new(1.9_f32, pal.accent),
                        ));
                        ui.label(
                            RichText::new("OpenGP150")
                                .font(egui::FontId::new(15.0, egui::FontFamily::Name("Inter-SemiBold".into())))
                                .color(pal.text),
                        );
                    });
                    ui.separator();

                    let top_update_ver = match &self.ota_state {
                        crate::ota::OtaCheckState::UpdateAvailable { release, .. } => {
                            Some(release.version.as_str())
                        }
                        _ => self.suite_update_release().map(|r| r.version.as_str()),
                    };
                    if let Some(up_ver) = top_update_ver {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(format!("Update v{up_ver}"))
                                        .small()
                                        .strong()
                                        .color(pal.bg),
                                )
                                .fill(pal.warn),
                            )
                            .on_hover_text("Open Firmware & Suite Update panel")
                            .clicked()
                        {
                            self.workspace_view = WorkspaceView::System;
                            self.system_tab = SystemTab::Firmware;
                        }
                    }

                    let cur_slot = normalize_preset_slot(self.preset.slot);
                    let badge = if self.preset_dirty {
                        format!("P{cur_slot:03}*")
                    } else {
                        format!("P{cur_slot:03}")
                    };
                    ui.label(
                        RichText::new(badge)
                            .font(egui::FontId::new(13.0, egui::FontFamily::Name("Inter-SemiBold".into())))
                            .color(if self.preset_dirty { pal.warn } else { pal.muted }),
                    );

                    let name_edit = ui.add(
                        egui::TextEdit::singleline(&mut self.name_draft)
                            .desired_width(136.0)
                            .char_limit(16),
                    );
                    if name_edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        let slot = cur_slot;
                        let nm = self.name_draft.clone();
                        if let Some(link) = self.link.as_mut() {
                            if let Ok(()) = link.rename_preset(slot, &nm) {
                                self.preset.name = nm;
                                self.cache_current_preset_name();
                                self.status_msg = format!("Renamed P{slot:03}.");
                            }
                        } else {
                            self.preset.name = nm;
                            self.cache_current_preset_name();
                            self.preset_dirty = true;
                        }
                    }

                    if icon_text_button(
                        ui,
                        UiIcon::Save,
                        if self.preset_dirty { "Save*" } else { "Save" },
                        if self.preset_dirty { pal.warn } else { pal.text },
                        pal.card_alt,
                        "Save to active slot (Cmd/Ctrl+S)",
                    )
                    .clicked()
                    {
                        self.save_current_preset(Some(cur_slot));
                    }

                    if icon_button(
                        ui,
                        UiIcon::Undo,
                        Vec2::new(26.0, 24.0),
                        if !self.undo_stack.is_empty() { pal.text } else { pal.muted },
                        pal.card_alt,
                        !self.undo_stack.is_empty(),
                        "Undo (Cmd/Ctrl+Z)",
                    )
                    .clicked()
                    {
                        self.undo();
                    }
                    if icon_button(
                        ui,
                        UiIcon::Redo,
                        Vec2::new(26.0, 24.0),
                        if !self.redo_stack.is_empty() { pal.text } else { pal.muted },
                        pal.card_alt,
                        !self.redo_stack.is_empty(),
                        "Redo (Cmd/Ctrl+Shift+Z)",
                    )
                    .clicked()
                    {
                        self.redo();
                    }

                    ui.separator();

                    // 2. BPM + Tap Tempo
                    ui.label(RichText::new("BPM").small().color(pal.muted));
                    let bpm_resp = ui.add(egui::DragValue::new(&mut self.drum.bpm).range(40..=250));
                    if widget_committed(&bpm_resp) {
                        self.sync_drum();
                    }
                    if ui.small_button("Tap").on_hover_text("Tap tempo to update BPM").clicked() {
                        let now = std::time::Instant::now();
                        if self
                            .tap_times
                            .last()
                            .is_some_and(|t| now.duration_since(*t).as_secs_f32() > 2.0)
                        {
                            self.tap_times.clear();
                        }
                        self.tap_times.push(now);
                        if self.tap_times.len() > 5 {
                            self.tap_times.remove(0);
                        }
                        if self.tap_times.len() >= 2 {
                            let sum: f32 = self
                                .tap_times
                                .windows(2)
                                .map(|w| w[1].duration_since(w[0]).as_secs_f32())
                                .sum();
                            let avg = sum / (self.tap_times.len() - 1) as f32;
                            if avg > 0.1 {
                                self.drum.bpm = (60.0 / avg).round().clamp(40.0, 250.0) as u16;
                                self.sync_drum();
                            }
                        }
                    }

                    // 3. Slim Stereo I/O Peak Meters & Live CPU Load Bar
                    if let Some(tel) = self.custom_telemetry {
                        let (m_rect, _) = ui.allocate_exact_size(Vec2::new(72.0, 14.0), Sense::hover());
                        let mp = ui.painter_at(m_rect);
                        mp.rect_filled(m_rect, 3.0, pal.canvas);
                        mp.rect_stroke(m_rect, 3.0, Stroke::new(1.0_f32, pal.border), egui::StrokeKind::Inside);
                        let draw_lane = |y: f32, val: f32| {
                            let clean = opengp150_core::dsp::sanitize_meter_peak(val);
                            let norm = (clean / 0.995).clamp(0.0, 1.0).powf(0.5);
                            let w = (m_rect.width() - 4.0) * norm;
                            let col = if clean >= 0.995 {
                                pal.danger
                            } else if norm > 0.78 {
                                pal.warn
                            } else {
                                pal.ok
                            };
                            if w > 0.5 {
                                mp.rect_filled(
                                    Rect::from_min_size(Pos2::new(m_rect.left() + 2.0, y), Vec2::new(w, 4.0)),
                                    1.5,
                                    col,
                                );
                            }
                        };
                        draw_lane(m_rect.top() + 2.0, tel.input_peak);
                        draw_lane(m_rect.top() + 8.0, tel.output_peak);
                        if self
                            .meter_clip_until
                            .is_some_and(|until| std::time::Instant::now() < until)
                        {
                            ui.colored_label(pal.danger, RichText::new("CLIP").strong().size(10.5));
                        }

                        let cpu_pct = tel.dsp_load_pct.clamp(0.0, 100.0);
                        let cpu_col = if cpu_pct >= 88.0 {
                            pal.danger
                        } else if cpu_pct >= 70.0 {
                            pal.warn
                        } else {
                            pal.ok
                        };
                        let (c_rect, c_resp) = ui.allocate_exact_size(Vec2::new(66.0, 18.0), Sense::hover());
                        let cp = ui.painter_at(c_rect);
                        cp.rect_filled(c_rect, 4.0, pal.canvas);
                        cp.rect_stroke(c_rect, 4.0, Stroke::new(1.0_f32, pal.border), egui::StrokeKind::Inside);
                        let cw = ((c_rect.width() - 4.0) * (cpu_pct / 100.0)).max(0.0);
                        if cw > 0.5 {
                            cp.rect_filled(
                                Rect::from_min_size(
                                    Pos2::new(c_rect.left() + 2.0, c_rect.top() + 2.0),
                                    Vec2::new(cw, c_rect.height() - 4.0),
                                ),
                                2.5,
                                cpu_col.gamma_multiply(0.45),
                            );
                        }
                        cp.text(
                            c_rect.center(),
                            Align2::CENTER_CENTER,
                            if cpu_pct >= 88.0 {
                                format!("OVR {:.0}%", cpu_pct)
                            } else {
                                format!("CPU {:.0}%", cpu_pct)
                            },
                            egui::FontId::proportional(10.5),
                            if cpu_pct >= 88.0 { pal.danger } else { pal.text },
                        );
                        let cpu_hover = if let Some(nd) = self.custom_nam_diag.filter(|nd| nd.cpu_mhz > 0) {
                            let budget = ((nd.cpu_mhz as u64 * 1_000_000 * opengp150_core::AUDIO_BLOCK_SAMPLES as u64)
                                / opengp150_core::SAMPLE_RATE as u64)
                                .max(1);
                            format!(
                                "Live ARM Cortex-M7F DSP Load: {cpu_pct:.1}% @ {} MHz ({}/{} cyc)",
                                nd.cpu_mhz, nd.isr_cycles, budget
                            )
                        } else {
                            format!("Live ARM Cortex-M7F DSP Load: {cpu_pct:.1}%")
                        };
                        c_resp.on_hover_text(cpu_hover);

                        if tel.battery_pct <= 100 || tel.battery_pct == 255 {
                            let calibrating = tel.battery_pct == 255;
                            let chg_state = self
                                .custom_ext_diag
                                .map(|e| PmuChargeState::from_u8(e.pmu_chg_state));
                            let actively_chg = chg_state
                                .map(|s| s == PmuChargeState::ChargingCcCv)
                                .unwrap_or(tel.battery_charging);
                            let bat_col = if calibrating {
                                pal.muted
                            } else if actively_chg {
                                pal.accent
                            } else if tel.battery_pct <= 20 {
                                pal.danger
                            } else if tel.battery_pct <= 50 {
                                pal.warn
                            } else {
                                pal.ok
                            };
                            let label = if calibrating {
                                "--%".to_string()
                            } else if actively_chg {
                                format!("{}%+", tel.battery_pct)
                            } else {
                                format!("{}%", tel.battery_pct)
                            };
                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::new(64.0, 18.0), Sense::hover());
                            let p = ui.painter_at(rect);
                            p.rect_filled(rect, 4.0, pal.canvas);
                            p.rect_stroke(
                                rect,
                                4.0,
                                Stroke::new(1.0_f32, bat_col.gamma_multiply(0.55)),
                                egui::StrokeKind::Inside,
                            );
                            let body = Rect::from_min_size(
                                Pos2::new(rect.left() + 5.0, rect.center().y - 4.5),
                                Vec2::new(13.0, 9.0),
                            );
                            p.rect_stroke(body, 1.5, Stroke::new(1.1_f32, bat_col), egui::StrokeKind::Inside);
                            p.rect_filled(
                                Rect::from_min_size(
                                    Pos2::new(body.right(), rect.center().y - 2.0),
                                    Vec2::new(2.0, 4.0),
                                ),
                                0.5,
                                bat_col,
                            );
                            let fill_w = if calibrating {
                                0.0
                            } else {
                                (9.0 * (tel.battery_pct as f32 / 100.0)).clamp(1.0, 9.0)
                            };
                            p.rect_filled(
                                Rect::from_min_size(
                                    Pos2::new(body.left() + 2.0, body.top() + 2.0),
                                    Vec2::new(fill_w, 5.0),
                                ),
                                0.5,
                                bat_col,
                            );
                            p.text(
                                Pos2::new(rect.left() + 23.0, rect.center().y),
                                Align2::LEFT_CENTER,
                                &label,
                                egui::FontId::proportional(10.5),
                                bat_col,
                            );
                            resp.on_hover_text(if calibrating {
                                "GP-150 Battery: Calibrating...".to_string()
                            } else if let Some(st) = chg_state {
                                format!("GP-150 Battery: {}% ({})", tel.battery_pct, st.label())
                            } else {
                                format!(
                                    "GP-150 Battery: {}%{}",
                                    tel.battery_pct,
                                    if tel.battery_charging { " (Charging)" } else { "" }
                                )
                            });
                        }
                    }

                    ui.separator();

                    // 4. Compact BT pill + Connection menu
                    if self.custom_info.is_some() {
                        let bt_btn = egui::Button::new(
                            RichText::new("BT")
                                .small()
                                .strong()
                                .color(if self.bt_enabled { pal.canvas } else { pal.muted }),
                        )
                        .fill(if self.bt_enabled { pal.accent } else { pal.card_alt });
                        if ui.add(bt_btn).on_hover_text("Toggle Bluetooth").clicked() {
                            let next = !self.bt_enabled;
                            if let Some(link) = self.link.as_mut()
                                && let Ok(bt) = link.set_bt_enabled(next)
                            {
                                self.apply_bt_diag(&bt);
                            }
                        }
                    }

                    let busy_ble = self.ble_connect_rx.is_some()
                        || self.ble_scan_rx.is_some()
                        || self.usb_connect_rx.is_some()
                        || self.fw_flash_rx.is_some();
                    match &self.link {
                        None => {
                            let ble_lbl = if self.ble_connect_rx.is_some() || self.ble_scan_rx.is_some() {
                                "BLE..."
                            } else {
                                "Connect BLE"
                            };
                            let ble_btn = egui::Button::new(RichText::new(ble_lbl).small().strong().color(pal.accent))
                                .fill(pal.card_alt)
                                .stroke(Stroke::new(1.0_f32, pal.accent));
                            if ui
                                .add_enabled(!busy_ble, ble_btn)
                                .on_hover_text("Scan and connect wirelessly via Bluetooth LE MIDI (GP-150 BLE)")
                                .clicked()
                            {
                                self.connect_ble_hardware();
                            }
                            let usb_lbl = if self.usb_connect_rx.is_some() {
                                "USB..."
                            } else {
                                "USB"
                            };
                            let usb_btn = egui::Button::new(RichText::new(usb_lbl).small().strong())
                                .fill(pal.card_alt);
                            if ui
                                .add_enabled(!busy_ble, usb_btn)
                                .on_hover_text("Connect via USB-MIDI cable")
                                .clicked()
                            {
                                self.connect_hardware();
                            }
                        }
                        Some(TargetLink::Hardware(l)) if !l.is_ble() => {
                            let ble_lbl = if self.ble_connect_rx.is_some() || self.ble_scan_rx.is_some() {
                                "BLE..."
                            } else {
                                "BLE"
                            };
                            let ble_btn = egui::Button::new(RichText::new(ble_lbl).small().strong().color(pal.accent))
                                .fill(pal.card_alt)
                                .stroke(Stroke::new(1.0_f32, pal.accent));
                            if ui
                                .add_enabled(!busy_ble, ble_btn)
                                .on_hover_text("Switch connection to Bluetooth LE MIDI (GP-150 BLE)")
                                .clicked()
                            {
                                self.connect_ble_hardware();
                            }
                        }
                        Some(TargetLink::Hardware(l)) if l.is_ble() => {
                            let disc_btn = egui::Button::new(RichText::new("Disconnect").small())
                                .fill(pal.card_alt);
                            if ui
                                .add_enabled(!busy_ble, disc_btn)
                                .on_hover_text("Disconnect BLE MIDI session")
                                .clicked()
                            {
                                self.disconnect_hardware();
                            }
                        }
                        _ => {}
                    }

                    let qg_btn = egui::Button::new(
                        RichText::new("Quick Guide")
                            .small()
                            .strong()
                            .color(if self.quick_guide_open {
                                wcag_contrast_fg(pal.accent)
                            } else {
                                pal.text
                            }),
                    )
                    .fill(if self.quick_guide_open { pal.accent } else { pal.card })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if self.quick_guide_open { pal.accent } else { pal.border },
                    ))
                    .corner_radius(CornerRadius::same(5));
                    if ui
                        .add(qg_btn)
                        .on_hover_text("Open 5-Minute Quick Start & Amp/FX Character Reference")
                        .clicked()
                    {
                        self.quick_guide_open = !self.quick_guide_open;
                    }

                    let (conn_txt, conn_col, conn_live) = match &self.link {
                        Some(TargetLink::Hardware(l)) if l.is_ble() => ("BLE", pal.accent, true),
                        Some(TargetLink::Hardware(_)) if self.custom_info.is_some() => ("GP-150", pal.ok, true),
                        Some(TargetLink::Hardware(l)) if l.session_mode == Some(0) => ("DFU", pal.warn, true),
                        Some(TargetLink::Hardware(_)) => ("USB", pal.ok, true),
                        Some(TargetLink::Virtual(_)) => ("Virtual", pal.accent, true),
                        None => ("Offline", pal.muted, false),
                    };
                    if conn_live {
                        let (dot_r, _) = ui.allocate_exact_size(Vec2::new(8.0, 14.0), Sense::hover());
                        draw_ui_icon(ui.painter(), dot_r, UiIcon::Dot, conn_col);
                    }
                    let pop_lbl = if self.device_popover_open {
                        format!("{conn_txt} ^")
                    } else {
                        format!("{conn_txt} v")
                    };
                    let pop_btn = egui::Button::new(RichText::new(pop_lbl).strong().color(conn_col))
                        .fill(if self.device_popover_open { pal.card_alt } else { pal.card })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if self.device_popover_open { pal.accent } else { pal.border },
                        ))
                        .corner_radius(CornerRadius::same(5));
                    let pop_resp = ui
                        .add(pop_btn)
                        .on_hover_text("Connection, Theme, IR Precision & Display settings");
                    if pop_resp.clicked() {
                        self.device_popover_open = !self.device_popover_open;
                    }
                    self.device_popover_anchor = Pos2::new(
                        pop_resp.rect.right(),
                        pop_resp.rect.bottom() + 6.0,
                    );
                });
            });

        ui.add_space(4.0);
        ui.separator();
        ui.add_space(3.0);

        // Row 2: Clean Underline Navigation Tabs (zero bordered button wall)
        egui::ScrollArea::horizontal()
            .id_salt("top_bar_tabs_scroll")
            .auto_shrink([false, true])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 18.0;
                    for (view, lbl) in [
                        (WorkspaceView::Rig, "Rig"),
                        (WorkspaceView::Vault, "NAM / IR Vault"),
                        (WorkspaceView::Stomps, "Stomp Deck"),
                        (WorkspaceView::MidiMap, "MIDI Mapper"),
                        (WorkspaceView::Inspector, "Circuit Inspector"),
                        (WorkspaceView::System, "System"),
                    ] {
                        let active = self.workspace_view == view;
                        let font = egui::FontId::new(
                            13.0,
                            egui::FontFamily::Name(if active { "Inter-SemiBold" } else { "Inter-Medium" }.into()),
                        );
                        let galley = ui.painter().layout_no_wrap(lbl.to_string(), font.clone(), pal.text);
                        let tab_w = galley.size().x + 6.0;
                        let (trect, tresp) = ui.allocate_exact_size(Vec2::new(tab_w, 28.0), Sense::click());
                        let txt_col = if active || tresp.hovered() {
                            pal.text
                        } else {
                            pal.muted
                        };
                        ui.painter().text(
                            Pos2::new(trect.center().x, trect.center().y - 1.0),
                            Align2::CENTER_CENTER,
                            lbl,
                            font,
                            txt_col,
                        );
                        if active {
                            ui.painter().rect_filled(
                                Rect::from_min_max(
                                    Pos2::new(trect.left(), trect.bottom() - 2.0),
                                    Pos2::new(trect.right(), trect.bottom()),
                                ),
                                CornerRadius::ZERO,
                                pal.accent,
                            );
                        } else if tresp.hovered() {
                            ui.painter().rect_filled(
                                Rect::from_min_max(
                                    Pos2::new(trect.left(), trect.bottom() - 1.5),
                                    Pos2::new(trect.right(), trect.bottom()),
                                ),
                                CornerRadius::ZERO,
                                pal.border,
                            );
                        }
                        if tresp.clicked() {
                            self.workspace_view = view;
                        }
                    }
                });
            });
    }

    /// Explicit anchored Device / Theme / Display popover (`egui::Area`, ZERO nested `ComboBox`es).
    /// Eliminates the `menu_button` + nested `ComboBox` input trap and keeps all port/BLE/IR actions non-blocking.
    fn render_device_popover(&mut self, ctx: &egui::Context, pal: Palette) {
        if !self.device_popover_open {
            return;
        }
        let pop_w = 328.0_f32;
        let screen = ctx.screen_rect();
        let x = (self.device_popover_anchor.x - pop_w).clamp(8.0, (screen.right() - pop_w - 8.0).max(8.0));
        let y = self.device_popover_anchor.y.clamp(8.0, (screen.bottom() - 220.0).max(8.0));

        let area_resp = egui::Area::new(egui::Id::new("opengp150_device_popover"))
            .order(egui::Order::Foreground)
            .fade_in(false)
            .fixed_pos(Pos2::new(x, y))
            .show(ctx, |ui| {
                Frame::new()
                    .fill(pal.card)
                    .corner_radius(CornerRadius::same(10))
                    .stroke(Stroke::new(1.2_f32, pal.border))
                    .inner_margin(Margin::same(12))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 8],
                        blur: 24,
                        spread: 0,
                        color: Color32::from_black_alpha(if self.theme.is_light() { 40 } else { 130 }),
                    })
                    .show(ui, |ui| {
                        ui.set_width(pop_w - 24.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("DEVICE & WORKSPACE").strong().size(12.0).color(pal.accent));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("×").on_hover_text("Close (Esc)").clicked() {
                                    self.device_popover_open = false;
                                }
                            });
                        });
                        ui.separator();

                        // USB-MIDI Ports (flat selectable rows — zero nested ComboBox!)
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("USB-MIDI").small().strong().color(pal.muted));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.checkbox(&mut self.auto_reconnect_usb, RichText::new("Auto").small());
                            });
                        });
                        if self.ports.is_empty() {
                            ui.label(RichText::new("No USB-MIDI ports detected").small().color(pal.muted));
                        } else {
                            for p in &self.ports {
                                let sel = self.selected_port.as_deref() == Some(p.display_name.as_str());
                                let label = if p.is_gp150 {
                                    format!("[GP-150] {}", p.display_name)
                                } else {
                                    p.display_name.clone()
                                };
                                let btn = egui::Button::new(
                                    RichText::new(label)
                                        .small()
                                        .color(if sel { wcag_contrast_fg(pal.accent) } else { pal.text }),
                                )
                                .fill(if sel { pal.accent } else { pal.card_alt })
                                .min_size(Vec2::new(ui.available_width(), 22.0));
                                if ui.add(btn).clicked() {
                                    self.selected_port = Some(p.display_name.clone());
                                }
                            }
                        }
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            let busy = self.fw_flash_rx.is_some()
                                || self.ble_connect_rx.is_some()
                                || self.usb_connect_rx.is_some()
                                || self.ir_cfg_rx.is_some();
                            let scanning_usb = self.usb_scan_rx.is_some();
                            if ui
                                .add_enabled(
                                    !busy && !scanning_usb,
                                    egui::Button::new(if scanning_usb { "Scanning..." } else { "Scan USB" }),
                                )
                                .clicked()
                            {
                                self.refresh_ports();
                            }
                            if self.link.is_none() {
                                if ui.add_enabled(!busy, egui::Button::new("Connect USB")).clicked() {
                                    self.connect_hardware();
                                    self.device_popover_open = false;
                                }
                                if ui.add_enabled(!busy, egui::Button::new("Virtual")).clicked() {
                                    self.connect_virtual_fw();
                                    self.device_popover_open = false;
                                }
                            } else if ui.add_enabled(!busy, egui::Button::new("Disconnect")).clicked() {
                                self.disconnect_hardware();
                            }
                        });

                        ui.add_space(6.0);
                        ui.separator();

                        // Bluetooth LE (flat selectable rows — zero nested ComboBox!)
                        ui.label(RichText::new("BLUETOOTH LE MIDI").small().strong().color(pal.muted));
                        if self.ble_devices.is_empty() {
                            ui.label(RichText::new("GP-150 BLE (auto-find on connect)").small().color(pal.muted));
                        } else {
                            for d in &self.ble_devices {
                                let sel = self.selected_ble.as_deref() == Some(d.name.as_str());
                                let txt = if d.is_gp150 {
                                    format!("[GP-150] {}", d.name)
                                } else {
                                    d.name.clone()
                                };
                                let btn = egui::Button::new(
                                    RichText::new(txt)
                                        .small()
                                        .color(if sel { wcag_contrast_fg(pal.accent) } else { pal.text }),
                                )
                                .fill(if sel { pal.accent } else { pal.card_alt })
                                .min_size(Vec2::new(ui.available_width(), 22.0));
                                if ui.add(btn).clicked() {
                                    self.selected_ble = Some(d.name.clone());
                                }
                            }
                        }
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            let scanning = self.ble_scan_rx.is_some();
                            let connecting = self.ble_connect_rx.is_some();
                            let flashing = self.fw_flash_rx.is_some();
                            if ui
                                .add_enabled(
                                    !scanning && !connecting && !flashing,
                                    egui::Button::new(if scanning { "Scanning..." } else { "Scan BLE" }),
                                )
                                .clicked()
                            {
                                self.start_ble_scan();
                            }
                            if self.link.is_none()
                                && ui
                                    .add_enabled(
                                        !scanning && !connecting && !flashing,
                                        egui::Button::new(if connecting { "Connecting..." } else { "Connect BLE" }),
                                    )
                                    .clicked()
                            {
                                self.connect_ble_hardware();
                                self.device_popover_open = false;
                            }
                        });

                        ui.add_space(6.0);
                        ui.separator();

                        // IR Precision (non-blocking)
                        let is_44k = self.audio_cfg.sample_rate < 46_000;
                        let mut sr_choice = is_44k;
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("IR Precision").small().strong().color(pal.muted));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.add_enabled_ui(self.ir_cfg_rx.is_none(), |ui| {
                                    if segmented_control(
                                        ui,
                                        "pop_ir_sr",
                                        &mut sr_choice,
                                        &[(true, "44.1 kHz"), (false, "48.0 kHz")],
                                        pal.accent,
                                        pal,
                                        true,
                                    ) {
                                        self.set_cab_ir_precision_44k(sr_choice);
                                    }
                                });
                            });
                        });

                        ui.add_space(6.0);
                        ui.separator();

                        // Inline 5-Theme Swatches (instant commit + persist, zero ComboBox trap!)
                        ui.label(RichText::new("THEME").small().strong().color(pal.muted));
                        ui.add_space(2.0);
                        ui.horizontal_wrapped(|ui| {
                            for tk in ThemeKind::ALL {
                                let tp = tk.palette();
                                let sel = self.theme == tk;
                                let (rect, resp) = ui.allocate_exact_size(Vec2::new(136.0, 26.0), Sense::click());
                                let fill = if sel { mix_color32(tp.card, tp.accent, 0.22) } else { pal.card_alt };
                                let border = if sel { pal.accent } else { pal.border };
                                ui.painter().rect(
                                    rect,
                                    CornerRadius::same(5),
                                    fill,
                                    Stroke::new(if sel { 1.6_f32 } else { 1.0_f32 }, border),
                                    egui::StrokeKind::Inside,
                                );
                                let sw = Rect::from_min_size(
                                    Pos2::new(rect.left() + 6.0, rect.top() + 5.0),
                                    Vec2::new(16.0, 16.0),
                                );
                                ui.painter().rect_filled(sw, CornerRadius::same(3), tp.bg);
                                ui.painter().rect_filled(
                                    Rect::from_min_size(sw.center() - Vec2::splat(3.5), Vec2::splat(7.0)),
                                    CornerRadius::same(2),
                                    tp.accent,
                                );
                                ui.painter().text(
                                    Pos2::new(sw.right() + 6.0, rect.center().y),
                                    Align2::LEFT_CENTER,
                                    tk.label(),
                                    egui::FontId::proportional(11.5),
                                    wcag_contrast_fg(fill),
                                );
                                if resp.clicked() {
                                    self.theme = tk;
                                    self.persist_prefs();
                                    ctx.request_repaint();
                                }
                            }
                        });

                        ui.add_space(6.0);
                        ui.separator();

                        // UI Scale
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("UI Scale").small().strong().color(pal.muted));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("+").clicked() {
                                    self.ui_scale = clamp_ui_scale(self.ui_scale + 0.1);
                                    self.persist_prefs();
                                }
                                if ui.small_button(format!("{:.0}%", self.ui_scale * 100.0)).clicked() {
                                    self.ui_scale = 1.0;
                                    self.persist_prefs();
                                }
                                if ui.small_button("-").clicked() {
                                    self.ui_scale = clamp_ui_scale(self.ui_scale - 0.1);
                                    self.persist_prefs();
                                }
                            });
                        });
                        ui.horizontal_wrapped(|ui| {
                            for &(sc, lbl) in &[
                                (0.80_f32, "80%"),
                                (0.90, "90%"),
                                (1.00, "100%"),
                                (1.10, "110%"),
                                (1.25, "125%"),
                                (1.50, "150%"),
                            ] {
                                let sel = (self.ui_scale - sc).abs() < 0.03;
                                if ui.selectable_label(sel, RichText::new(lbl).small()).clicked() {
                                    self.ui_scale = sc;
                                    self.persist_prefs();
                                }
                            }
                        });
                    });
            });

        // Close cleanly on click outside popover (excluding the toggle button itself via small top bar grace)
        let clicked_outside = ctx.input(|i| {
            i.pointer.any_pressed()
                && i.pointer.interact_pos().is_some_and(|p| {
                    let toggle_zone = Rect::from_center_size(
                        Pos2::new(self.device_popover_anchor.x - 36.0, self.device_popover_anchor.y - 18.0),
                        Vec2::new(96.0, 32.0),
                    );
                    !area_resp.response.rect.contains(p) && !toggle_zone.contains(p)
                })
        });
        if clicked_outside {
            self.device_popover_open = false;
        }
    }

    fn render_left_sidebar(&mut self, ui: &mut Ui, pal: Palette) {
        ui.horizontal(|ui| {
            for (tab, lbl) in [
                (SidebarTab::Presets, "Presets"),
                (SidebarTab::Models, "Models"),
            ] {
                let active = self.sidebar_tab == tab;
                let btn = egui::Button::new(
                    RichText::new(lbl)
                        .strong()
                        .color(if active { pal.canvas } else { pal.muted }),
                )
                .fill(if active { pal.text } else { pal.card });
                if ui.add_sized([102.0, 24.0], btn).clicked() {
                    self.sidebar_tab = tab;
                }
            }
        });
        ui.separator();

        match self.sidebar_tab {
            SidebarTab::Presets => {
                ui.add(
                    egui::TextEdit::singleline(&mut self.preset_search)
                        .hint_text("Filter P001..P199 or name...")
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui
                        .small_button("Dup")
                        .on_hover_text("Save current patch to next slot")
                        .clicked()
                    {
                        let next_s = (normalize_preset_slot(self.preset.slot) + 1)
                            .min(PRESET_SLOT_MAX);
                        self.save_current_preset(Some(next_s));
                    }
                    if ui.small_button("Import").clicked()
                        && let Some(path) = rfd::FileDialog::new()
                            .add_filter("GP-150 Preset", &["bin", "prst"])
                            .pick_file()
                    {
                        match fs::read(&path)
                            .map_err(|e| e.to_string())
                            .and_then(|b| Preset::parse(&b))
                        {
                            Ok(p) => {
                                self.target_slot = p.slot;
                                self.name_draft = p.name.clone();
                                self.preset = p;
                                self.cache_current_preset_name();
                                self.preset_dirty = true;
                                self.status_msg = format!("Imported preset {}", path.display());
                            }
                            Err(e) => self.status_msg = format!("Import failed: {e}"),
                        }
                    }
                    if ui.small_button("Export").clicked()
                        && let Some(path) = rfd::FileDialog::new()
                            .set_file_name(format!("{}.bin", self.preset.name.replace(' ', "_")))
                            .save_file()
                    {
                        match fs::write(&path, self.preset.to_bytes()) {
                            Ok(()) => {
                                self.status_msg =
                                    format!("Exported {PRESET_LEN} B to {}", path.display())
                            }
                            Err(e) => self.status_msg = format!("Export failed: {e}"),
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if ui.small_button("Export .ogp").clicked()
                        && let Some(path) = rfd::FileDialog::new()
                            .add_filter("OpenGP150 Bundle", &["ogp"])
                            .set_file_name(format!("{}.ogp", self.preset.name.replace(' ', "_")))
                            .save_file()
                    {
                        let p_raw = self.preset.to_bytes();
                        let mut p_arr = [0u8; PRESET_LEN];
                        if p_raw.len() == PRESET_LEN {
                            p_arr.copy_from_slice(&p_raw);
                        }
                        let payload = crate::ogp_bundle::OgpSharePayload {
                            version: crate::ogp_bundle::OGP_BUNDLE_VERSION,
                            preset: p_arr,
                            ctrl_map: self.ctrl_map,
                            midi_cfg: self.midi_cfg,
                            scenes: self.scenes,
                            scene_led_colors: self.global.scene_led_colors,
                        };
                        let bundle = crate::ogp_bundle::OgpBundle::from_payload(payload);
                        match fs::write(&path, bundle.to_json()) {
                            Ok(()) => self.status_msg = format!("Exported .ogp to {}", path.display()),
                            Err(e) => self.status_msg = format!(".ogp export failed: {e}"),
                        }
                    }
                    if ui.small_button("Import .ogp").clicked()
                        && let Some(path) = rfd::FileDialog::new()
                            .add_filter("OpenGP150 Bundle", &["ogp", "json"])
                            .pick_file()
                    {
                        match fs::read_to_string(&path).and_then(|s| {
                            crate::ogp_bundle::OgpBundle::from_json(&s)
                                .map_err(std::io::Error::other)
                        }) {
                            Ok(bundle) => {
                                let nam_occ: Vec<bool> = self.nam_slot_names.iter().map(|s| s.0).collect();
                                let ir_occ: Vec<bool> = self.cab_slot_names.iter().map(|s| s.0).collect();
                                self.ogp_missing_assets = bundle.check_missing_assets(&nam_occ, &ir_occ);
                                self.apply_ogp_payload(&bundle.payload);
                                self.status_msg = format!("Imported .ogp bundle {}", path.display());
                            }
                            Err(e) => self.status_msg = format!(".ogp import failed: {e}"),
                        }
                    }
                    if ui
                        .small_button("Copy OGP1")
                        .on_hover_text("Copy portable OGP1: share code to clipboard")
                        .clicked()
                    {
                        let code = self.build_ogp_share_code();
                        ui.ctx().copy_text(code.clone());
                        self.ogp_share_code_buf = code;
                        self.status_msg = "Copied OGP1: share code to clipboard.".to_string();
                    }
                    if ui
                        .small_button("Paste OGP1")
                        .on_hover_text("Open OGP1: share code modal to paste or apply a preset")
                        .clicked()
                    {
                        if self.ogp_share_code_buf.trim().is_empty() {
                            self.ogp_share_code_buf = self.build_ogp_share_code();
                        }
                        self.ogp_share_code_open = !self.ogp_share_code_open;
                    }
                });
                if !self.ogp_missing_assets.is_empty() {
                    Frame::new()
                        .fill(pal.warn.linear_multiply(0.18))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(Margin::same(5))
                        .show(ui, |ui| {
                            ui.colored_label(
                                pal.warn,
                                RichText::new(format!("Missing: {}", self.ogp_missing_assets.join(" | "))).small(),
                            );
                        });
                }
                ui.add_space(4.0);
                let needle = self.preset_search.trim().to_lowercase();
                let mut picked_slot: Option<u16> = None;
                egui::ScrollArea::vertical()
                    .id_salt("sidebar_preset_list")
                    .show(ui, |ui| {
                        for s in PRESET_SLOT_MIN..=PRESET_SLOT_MAX {
                            let active = normalize_preset_slot(self.preset.slot) == s;
                            let cached_nm = self
                                .cached_preset_names
                                .get(s as usize)
                                .and_then(|x| x.as_deref())
                                .unwrap_or("");
                            let display_nm = if active {
                                self.preset.name.as_str()
                            } else if !cached_nm.is_empty() {
                                cached_nm
                            } else {
                                "Preset Slot"
                            };
                            let tag = format!("P{s:03}");
                            if !needle.is_empty()
                                && !tag.to_lowercase().contains(&needle)
                                && !display_nm.to_lowercase().contains(&needle)
                            {
                                continue;
                            }
                            let row_bg = if active { pal.card_alt } else { Color32::TRANSPARENT };
                            let resp = Frame::new()
                                .fill(row_bg)
                                .corner_radius(CornerRadius::same(4))
                                .inner_margin(Margin::symmetric(6, 4))
                                .stroke(if active {
                                    Stroke::new(1.0_f32, pal.accent)
                                } else {
                                    Stroke::NONE
                                })
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(&tag)
                                                .monospace()
                                                .strong()
                                                .small()
                                                .color(if active { pal.warn } else { pal.muted }),
                                        );
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(display_nm).small().color(if active {
                                                    pal.text
                                                } else {
                                                    pal.muted
                                                }),
                                            )
                                            .truncate(),
                                        );
                                    });
                                })
                                .response
                                .interact(Sense::click());
                            if resp.clicked() {
                                picked_slot = Some(s);
                            }
                        }
                    });
                if let Some(s) = picked_slot {
                    self.load_preset_slot(s);
                }
            }
            SidebarTab::Models => {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.model_search)
                            .hint_text("Search amps, drives, verbs...")
                            .desired_width(ui.available_width() - 48.0),
                    );
                    if icon_button(
                        ui,
                        if self.show_favorites_only {
                            UiIcon::StarFilled
                        } else {
                            UiIcon::StarOutline
                        },
                        Vec2::new(26.0, 22.0),
                        if self.show_favorites_only { pal.warn } else { pal.muted },
                        pal.card_alt,
                        true,
                        "Show starred favorites only",
                    )
                    .clicked()
                    {
                        self.show_favorites_only = !self.show_favorites_only;
                    }
                });
                ui.add_space(4.0);
                let sel_slot = self.selected_slot_idx.min(11);
                let cur_id = self.preset.modules[sel_slot].effect_id;
                let needle = self.model_search.trim().to_lowercase();
                let mut picked_fx: Option<EffectDef> = None;
                let mut toggle_fav: Option<u32> = None;
                egui::ScrollArea::vertical()
                    .id_salt("sidebar_model_list")
                    .show(ui, |ui| {
                        for (cat, list) in self.db.groups.iter().enumerate() {
                            let matching: Vec<&EffectDef> = list
                                .iter()
                                .filter(|fx| {
                                    (!self.show_favorites_only || self.favorite_fx.contains(&fx.id))
                                        && (needle.is_empty()
                                            || fx.name.to_lowercase().contains(&needle)
                                            || category_group_title(cat).to_lowercase().contains(&needle))
                                })
                                .collect();
                            if matching.is_empty() {
                                continue;
                            }
                            let cat_col = block_color(default_cat_id_preview(cat), cat);
                            egui::CollapsingHeader::new(
                                RichText::new(category_group_title(cat))
                                    .strong()
                                    .small()
                                    .color(cat_col),
                            )
                            .default_open(!needle.is_empty() || cat == 2 || cat == 4 || cat == 9 || cat == 10)
                            .show(ui, |ui| {
                                for fx in matching {
                                    let is_cur = fx.id == cur_id;
                                    let is_fav = self.favorite_fx.contains(&fx.id);
                                    ui.horizontal(|ui| {
                                        if icon_button(
                                            ui,
                                            if is_fav {
                                                UiIcon::StarFilled
                                            } else {
                                                UiIcon::StarOutline
                                            },
                                            Vec2::new(20.0, 18.0),
                                            if is_fav { pal.warn } else { pal.muted },
                                            pal.bg,
                                            true,
                                            "Toggle favorite",
                                        )
                                        .clicked()
                                        {
                                            toggle_fav = Some(fx.id);
                                        }
                                        let fx_col = block_color(fx.id, sel_slot);
                                        if ui
                                            .selectable_label(
                                                is_cur,
                                                RichText::new(&fx.name).small().color(if is_cur {
                                                    fx_col
                                                } else {
                                                    pal.text
                                                }),
                                            )
                                            .clicked()
                                        {
                                            picked_fx = Some(fx.clone());
                                        }
                                    });
                                }
                            });
                        }
                    });
                if let Some(id) = toggle_fav {
                    if !self.favorite_fx.remove(&id) {
                        self.favorite_fx.insert(id);
                    }
                }
                if let Some(fx) = picked_fx {
                    let was_empty = opengp150_core::is_effect_empty(cur_id);
                    self.send_fx_select(sel_slot, &fx);
                    if was_empty {
                        self.send_fx_power(sel_slot, true);
                    }
                    self.workspace_view = WorkspaceView::Rig;
                }
            }
        }
    }

    fn render_signal_chain(&mut self, ui: &mut Ui, pal: Palette) {
        let layout = build_chain_layout(&self.preset);
        let is_dual = layout.amp_mix_slot.is_some();

        Frame::new()
            .fill(pal.canvas)
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(12, 10))
            .stroke(Stroke::new(1.0_f32, pal.border))
            .show(ui, |ui| {
                // Single unified command bar: SIGNAL PATH + SCENES (S1-S4) + collapsible LOOPER + Move + MIDI Learn + LCD Maker
                let mut header_swap: Option<(usize, usize)> = None;
                let cur_scene = self.scenes.active_scene.min((SCENE_COUNT - 1) as u8);
                let mut next_scene = cur_scene;
                let lp = self.looper;
                let (lp_st_txt, lp_st_col) = match lp.state {
                    LooperState::Empty => ("EMPTY", pal.muted),
                    LooperState::Recording => ("REC", pal.danger),
                    LooperState::Playing => ("PLAY", pal.ok),
                    LooperState::Overdubbing => ("ODUB", pal.warn),
                    LooperState::Stopped => ("STOP", pal.text),
                };
                let pos_s = lp.pos_ms / 1000;
                let len_s = lp.len_ms / 1000;
                let max_s = (lp.max_ms / 1000).max(180);
                let denom_s = if len_s > 0 { len_s } else { max_s };

                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("Signal path")
                            .font(egui::FontId::new(13.0, egui::FontFamily::Name("Inter-SemiBold".into())))
                            .color(pal.text),
                    );
                    if is_dual {
                        let is_series = layout
                            .amp_mix_slot
                            .and_then(|s| self.preset.modules.get(s))
                            .map(|m| m.params.get(15).copied().unwrap_or(0.0) >= 0.5)
                            .unwrap_or(false);
                        let mix_lbl = if is_series { "Series A->B" } else { "Dual A+B" };
                        ui.label(RichText::new(mix_lbl).size(12.0).color(pal.muted));
                    }
                    ui.separator();
                    ui.label(RichText::new("Scenes").size(12.0).color(pal.muted));
                    if segmented_control(
                        ui,
                        "rig_scene_seg",
                        &mut next_scene,
                        &[(0u8, "S1"), (1, "S2"), (2, "S3"), (3, "S4")],
                        pal.accent,
                        pal,
                        true,
                    ) {
                        self.select_scene_slot(next_scene);
                    }
                    ui.separator();
                    let lp_chip_lbl = format!(
                        "Looper · {lp_st_txt} {:02}:{:02}",
                        pos_s / 60,
                        pos_s % 60,
                    );
                    let lp_btn = egui::Button::new(
                        RichText::new(lp_chip_lbl)
                            .size(12.0)
                            .color(if self.rig_looper_open { wcag_contrast_fg(pal.accent) } else { pal.text }),
                    )
                    .fill(if self.rig_looper_open { pal.accent } else { pal.card_alt })
                    .stroke(Stroke::new(1.0_f32, if self.rig_looper_open { pal.accent } else { pal.border }))
                    .corner_radius(CornerRadius::same(5));
                    if ui.add(lp_btn).on_hover_text("Toggle Looper & Scene tools drawer").clicked() {
                        self.rig_looper_open = !self.rig_looper_open;
                    }
                    if let Some(tel) = self.custom_telemetry {
                        ui.colored_label(
                            pal.muted,
                            RichText::new(format!("CPU {:.0}% · IR {}t", tel.dsp_load_pct, tel.ir_taps)).size(12.0),
                        );
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let hw_popup_id = egui::Id::new("opengp150_hw_knobs_popup_open");
                        let mut hw_open = ui
                            .ctx()
                            .data(|d| d.get_temp::<bool>(hw_popup_id).unwrap_or(false));
                        if ui
                            .selectable_label(hw_open, RichText::new("LCD Maker").small().strong())
                            .on_hover_text("Customize K1 / K2 / K3 quick knobs & open Custom LCD GUI Maker")
                            .clicked()
                        {
                            hw_open = !hw_open;
                        }
                        ui.ctx().data_mut(|d| d.insert_temp(hw_popup_id, hw_open));

                        let learn_btn = egui::Button::new(
                            RichText::new("MIDI Learn")
                                .small()
                                .strong()
                                .color(if self.global_midi_learn_mode {
                                    wcag_contrast_fg(pal.warn)
                                } else {
                                    pal.muted
                                }),
                        )
                        .fill(if self.global_midi_learn_mode { pal.warn } else { pal.card_alt })
                        .corner_radius(CornerRadius::same(5));
                        if ui
                            .add(learn_btn)
                            .on_hover_text("Show MIDI Learn controls on every parameter knob (or right-click any knob)")
                            .clicked()
                        {
                            self.global_midi_learn_mode = !self.global_midi_learn_mode;
                        }

                        let sel_slot = self.selected_slot_idx.min(11);
                        let sel_pos = self
                            .preset
                            .order
                            .iter()
                            .position(|&s| (s as usize).min(11) == sel_slot);
                        if let Some(pos) = sel_pos {
                            ui.add_enabled_ui(pos + 1 < 12, |ui| {
                                if ui.small_button(">").on_hover_text("Move selected block right").clicked() {
                                    header_swap = Some((pos, pos + 1));
                                }
                            });
                            ui.add_enabled_ui(pos > 0, |ui| {
                                if ui.small_button("<").on_hover_text("Move selected block left").clicked() {
                                    header_swap = Some((pos, pos - 1));
                                }
                            });
                        }
                    });
                });

                let hw_popup_id = egui::Id::new("opengp150_hw_knobs_popup_open");
                let mut hw_open = ui
                    .ctx()
                    .data(|d| d.get_temp::<bool>(hw_popup_id).unwrap_or(false));
                if hw_open {
                    let mut qk_changed = false;
                    ui.add_space(4.0);
                    Frame::new()
                        .fill(pal.card)
                        .corner_radius(CornerRadius::same(6))
                        .stroke(Stroke::new(1.0_f32, pal.border))
                        .inner_margin(Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("DISPLAY & HARDWARE KNOBS")
                                        .small()
                                        .strong()
                                        .color(pal.accent),
                                );
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.small_button("Close").clicked() {
                                        hw_open = false;
                                    }
                                });
                            });
                            ui.add_space(4.0);
                            qk_changed |= self.render_hw_knobs_controls(ui, "rig_popup_qk", pal);
                        });
                    if qk_changed {
                        self.sync_global();
                    }
                    ui.ctx().data_mut(|d| d.insert_temp(hw_popup_id, hw_open));
                }
                if let Some((a, b)) = header_swap {
                    self.push_undo();
                    self.preset.order.swap(a, b);
                    self.send_chain_order();
                }

                // Collapsible Looper & Scene Tools Drawer
                if self.rig_looper_open {
                    ui.add_space(4.0);
                    Frame::new()
                        .fill(pal.card)
                        .corner_radius(CornerRadius::same(6))
                        .stroke(Stroke::new(1.0_f32, pal.border))
                        .inner_margin(Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new("LOOPER").strong().small().color(pal.muted));
                                ui.colored_label(lp_st_col, RichText::new(lp_st_txt).strong().small());
                                ui.label(
                                    RichText::new(format!(
                                        "{:02}:{:02}/{:02}:{:02}",
                                        pos_s / 60,
                                        pos_s % 60,
                                        denom_s / 60,
                                        denom_s % 60
                                    ))
                                    .monospace()
                                    .small(),
                                );
                                let prog = if lp.len_ms > 0 {
                                    (lp.pos_ms as f32 / lp.len_ms as f32).clamp(0.0, 1.0)
                                } else if lp.state == LooperState::Recording {
                                    (lp.pos_ms as f32 / lp.max_ms.max(1) as f32).clamp(0.0, 1.0)
                                } else {
                                    0.0
                                };
                                ui.add_sized(Vec2::new(68.0, 12.0), egui::ProgressBar::new(prog));
                                for (op, lbl) in [(0u8, "Rec/Play"), (1u8, "Stop"), (2u8, "Undo"), (3u8, "Clear")] {
                                    let en = op != 2 || lp.undo_avail;
                                    if ui
                                        .add_enabled(en, egui::Button::new(RichText::new(lbl).small()))
                                        .clicked()
                                        && let Some(link) = self.link.as_mut()
                                        && let Ok(next_lp) = link.looper_action(op)
                                    {
                                        self.looper = next_lp;
                                    }
                                }
                                let mut cfg_dirty = false;
                                let mut post_fx = lp.post_fx;
                                let mut lvl = lp.level_pct;
                                let mut fdbk = lp.feedback_pct;
                                cfg_dirty |= segmented_control(
                                    ui,
                                    "rig_lp_pos",
                                    &mut post_fx,
                                    &[(false, "Pre-FX"), (true, "Post-FX")],
                                    pal.accent,
                                    pal,
                                    true,
                                );
                                if ui
                                    .selectable_label(self.global.looper_bar_sync, RichText::new("Bar-Sync").small())
                                    .on_hover_text("Quantize Looper Rec/Play to drum bar downbeats")
                                    .clicked()
                                {
                                    self.global.looper_bar_sync = !self.global.looper_bar_sync;
                                    self.sync_global();
                                }
                                ui.label(RichText::new("Lvl").small().color(pal.muted));
                                cfg_dirty |= ui.add(egui::DragValue::new(&mut lvl).range(0..=100).suffix("%")).changed();
                                ui.label(RichText::new("Fdbk").small().color(pal.muted));
                                cfg_dirty |= ui.add(egui::DragValue::new(&mut fdbk).range(0..=100).suffix("%")).changed();
                                if cfg_dirty {
                                    if let Some(link) = self.link.as_mut() {
                                        if let Ok(next_lp) = link.set_looper_config(lvl, fdbk, post_fx) {
                                            self.looper = next_lp;
                                        }
                                    } else {
                                        self.looper.post_fx = post_fx;
                                        self.looper.level_pct = lvl;
                                        self.looper.feedback_pct = fdbk;
                                    }
                                }
                                ui.separator();
                                if ui.small_button("Copy Scene ->").clicked() {
                                    let next = (cur_scene + 1) % (SCENE_COUNT as u8);
                                    if let Some(link) = self.link.as_mut()
                                        && let Ok(sc) = link.copy_scene(cur_scene, next)
                                    {
                                        self.scenes = sc;
                                        self.status_msg = format!("Copied S{} -> S{}.", cur_scene + 1, next + 1);
                                    }
                                }
                                if ui.small_button("Reset Scene").clicked()
                                    && let Some(link) = self.link.as_mut()
                                    && let Ok(sc) = link.reset_scene(cur_scene)
                                {
                                    self.scenes = sc;
                                    if let Ok(p) = link.read_preset(None) {
                                        self.preset = p;
                                    }
                                    self.status_msg = format!("Reset Scene S{}.", cur_scene + 1);
                                }
                                if ui.small_button("Learn Scene").clicked() {
                                    self.arm_param_midi_learn(MidiCcParamMap::SLOT_SCENE_SELECT, 0);
                                }
                                const SC_LED_NAMES: [&str; 8] =
                                    ["Auto", "Red", "Green", "Amber", "Blue", "Mag", "Cyan", "White"];
                                let cur_led = self.global.scene_led_colors[cur_scene as usize]
                                    .min(opengp150_core::FS_LED_MAX);
                                let mut next_led = cur_led;
                                egui::ComboBox::from_id_salt(("sc_led_col", cur_scene))
                                    .width(66.0)
                                    .selected_text(format!("LED:{}", SC_LED_NAMES[cur_led as usize]))
                                    .show_ui(ui, |ui| {
                                        for (ci, clbl) in SC_LED_NAMES.iter().enumerate() {
                                            ui.selectable_value(&mut next_led, ci as u8, *clbl);
                                        }
                                    });
                                if next_led != cur_led {
                                    self.global.scene_led_colors[cur_scene as usize] = next_led;
                                    self.sync_global();
                                }
                                if let Some(nam_slot) = self.preset.modules.iter().position(|b| {
                                    !opengp150_core::is_effect_empty(b.effect_id)
                                        && opengp150_core::effect_category_from_id(b.effect_id, 0) == 3
                                }) {
                                    let cur_nam = self.scenes.scenes[cur_scene as usize].nam_slot_idx(nam_slot);
                                    let lbl = match cur_nam {
                                        Some(n) if n >= 1 => format!("NAM: #{n}"),
                                        _ => "NAM: Preset".to_string(),
                                    };
                                    egui::ComboBox::from_id_salt(("scene_nam_slot", cur_scene))
                                        .width(116.0)
                                        .selected_text(lbl)
                                        .show_ui(ui, |ui| {
                                            let mut dirty = false;
                                            if ui.selectable_label(cur_nam.is_none(), "Follow Preset").clicked() {
                                                self.scenes.scenes[cur_scene as usize].set_nam_slot_idx(nam_slot, None);
                                                dirty = true;
                                            }
                                            for n in 1..=(opengp150_core::NAM_BANK as u8) {
                                                let entry_lbl = format!("#{n} {}", self.nam_display_name(n as usize));
                                                if ui.selectable_label(cur_nam == Some(n), entry_lbl).clicked() {
                                                    self.scenes.scenes[cur_scene as usize].set_nam_slot_idx(nam_slot, Some(n));
                                                    dirty = true;
                                                }
                                            }
                                            if dirty
                                                && let Some(link) = self.link.as_mut()
                                                && let Ok(sc) = link.set_scenes(&self.scenes)
                                            {
                                                self.scenes = sc;
                                                self.status_msg = format!("Staged Scene S{} NAM slot.", cur_scene + 1);
                                            }
                                        });
                                }
                            });
                        });
                }
                ui.add_space(6.0);

                // Geometry calculation for signal chain canvas (generous non-overlapping dual-amp lanes!)
                let canvas_h = if is_dual { 228.0 } else { 118.0 };
                let lane_len = if is_dual {
                    layout.lane_a_slots.len().max(1)
                } else {
                    0
                };
                let pre_n = layout.pre_slots.len();
                let post_n = layout.post_slots.len();
                let extra_cols = if is_dual {
                    1.6 + lane_len as f32 + 1.0 + pre_n as f32 + post_n as f32
                } else {
                    1.4 + pre_n as f32
                };
                let (step_w, content_w) = compute_signal_chain_step_w(ui.available_width(), extra_cols);

                let mut toggle_power: Option<(usize, bool)> = None;
                let mut select_slot: Option<(usize, bool)> = None;
                let mut drag_started_pos: Option<usize> = None;
                let mut drag_move: Option<(usize, usize)> = None;
                let mut ctx_swap: Option<(usize, usize)> = None;
                let mut ctx_route: Option<(usize, u8)> = None;
                let mut ctx_defaults: Option<usize> = None;
                let mut ctx_clear: Option<usize> = None;
                let mut ctx_copy: Option<usize> = None;
                let mut ctx_paste: Option<usize> = None;

                egui::ScrollArea::horizontal()
                    .id_salt("hx_signal_chain_scroll")
                    .auto_shrink([false, true])
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                    .show(ui, |ui| {
                        let (canvas_rect, _) = ui.allocate_exact_size(
                            Vec2::new(content_w, canvas_h),
                            Sense::hover(),
                        );
                        let p = ui.painter_at(canvas_rect);
                        p.rect_filled(canvas_rect, 6.0, pal.canvas);

                        let y_main = if is_dual {
                            canvas_rect.top() + 111.0
                        } else {
                            canvas_rect.top() + 44.0
                        };
                        let y_top = canvas_rect.top() + 58.0;
                        let y_bot = canvas_rect.top() + 164.0;
                        let lane_w = step_w.max(92.0);

                        let x_in = canvas_rect.left() + 26.0;
                        let x_out = canvas_rect.right() - 26.0;

                        // Draw wires underneath all block nodes
                        let wire_stroke = Stroke::new(1.6_f32, pal.wire);
                        if !is_dual {
                            p.line_segment([Pos2::new(x_in, y_main), Pos2::new(x_out, y_main)], wire_stroke);
                        } else {
                            let x_first = x_in + 44.0;
                            let x_split = x_first + (pre_n as f32) * step_w;
                            let x_merge = x_split + 24.0 + lane_w + 26.0;
                            p.line_segment([Pos2::new(x_in, y_main), Pos2::new(x_split, y_main)], wire_stroke);
                            // Clean crisp split branches
                            p.line_segment([Pos2::new(x_split, y_main), Pos2::new(x_split + 16.0, y_top)], wire_stroke);
                            p.line_segment([Pos2::new(x_split + 16.0, y_top), Pos2::new(x_merge - 16.0, y_top)], wire_stroke);
                            p.line_segment([Pos2::new(x_merge - 16.0, y_top), Pos2::new(x_merge, y_main)], wire_stroke);

                            p.line_segment([Pos2::new(x_split, y_main), Pos2::new(x_split + 16.0, y_bot)], wire_stroke);
                            p.line_segment([Pos2::new(x_split + 16.0, y_bot), Pos2::new(x_merge - 16.0, y_bot)], wire_stroke);
                            p.line_segment([Pos2::new(x_merge - 16.0, y_bot), Pos2::new(x_merge, y_main)], wire_stroke);
                            // Post mix trunk
                            p.line_segment([Pos2::new(x_merge, y_main), Pos2::new(x_out, y_main)], wire_stroke);

                            // Centered non-overlapping lane headers (generous clearance above boxes & below AMP A sub-label)
                            let cx_lane = x_split + 24.0 + lane_w * 0.5;
                            p.text(
                                Pos2::new(cx_lane, y_top - 39.0),
                                Align2::CENTER_CENTER,
                                "AMP A (PARALLEL)",
                                egui::FontId::proportional(9.5),
                                pal.accent,
                            );
                            p.text(
                                Pos2::new(cx_lane, y_bot - 39.0),
                                Align2::CENTER_CENTER,
                                "AMP B (PARALLEL)",
                                egui::FontId::proportional(9.5),
                                pal.amp_mix,
                            );
                        }

                        // Circular IN & OUT hardware terminal nodes
                        draw_io_icon(&p, Pos2::new(x_in, y_main), true, pal);
                        draw_io_icon(&p, Pos2::new(x_out, y_main), false, pal);

                        // Helper closure to paint and interact with any block slot at (cx, cy)
                        let x_start = x_in + 44.0;
                        let spacing = if !is_dual && pre_n > 1 {
                            ((x_out - x_start - 44.0) / (pre_n as f32 - 1.0)).max(step_w)
                        } else {
                            step_w
                        };

                        let mut drag_candidates: Vec<(usize, Pos2, Rect, String, Color32)> =
                            Vec::with_capacity(12);
                        let active_drag_pos = self.drag_chain_pos;
                        let mut render_slot_node = |slot_idx: usize, pos_in_order: usize, cx: f32, cy: f32| {
                            let mod_state = &self.preset.modules[slot_idx];
                            let is_empty = opengp150_core::is_effect_empty(mod_state.effect_id);
                            let cat = effect_category_from_id(mod_state.effect_id, slot_idx);
                            let base_col = block_color(mod_state.effect_id, slot_idx);
                            let is_selected = self.selected_slot_idx == slot_idx;
                            let route = self.preset.routes[slot_idx].min(2);
                            let fx_name: String = if is_empty {
                                "Empty".to_string()
                            } else if opengp150_core::is_amp_mix_effect(mod_state.effect_id, slot_idx) {
                                "Amp Mix".to_string()
                            } else if cat == 3 {
                                let ns = (mod_state.params[opengp150_core::NAM_SLOT_PARAM_IDX]
                                    .clamp(1.0, NAM_BANK as f32)
                                    + 0.5) as usize;
                                self.nam_display_name(ns)
                            } else if cat == 6 {
                                self.cab_block_display_name(mod_state)
                            } else {
                                self.db
                                    .locate(Some(cat), mod_state.effect_id)
                                    .map(|(_, fx)| fx.name.clone())
                                    .unwrap_or_else(|| "Unknown".to_string())
                            };

                            let box_rect = Rect::from_center_size(Pos2::new(cx, cy), Vec2::new(56.0, 56.0));
                            let led_rect = Rect::from_min_size(
                                Pos2::new(box_rect.right() - 15.0, box_rect.top() + 4.0),
                                Vec2::new(11.0, 11.0),
                            );
                            let led_resp = if !is_empty {
                                Some(ui.interact(
                                    led_rect,
                                    egui::Id::new(("chain_led", slot_idx)),
                                    Sense::click(),
                                ))
                            } else {
                                None
                            };
                            let node_resp = ui.interact(
                                box_rect,
                                egui::Id::new(("chain_node", slot_idx)),
                                Sense::click_and_drag(),
                            );
                            if node_resp.drag_started()
                                || (node_resp.dragged()
                                    && ui.ctx().input(|i| {
                                        i.pointer
                                            .press_origin()
                                            .zip(i.pointer.interact_pos())
                                            .is_none_or(|(a, b)| a.distance(b) >= 5.0)
                                    }))
                            {
                                drag_started_pos = Some(pos_in_order);
                            }

                            let is_drag_src = active_drag_pos == Some(pos_in_order);
                            let active = !is_empty && mod_state.enabled;
                            let hovered = node_resp.hovered();
                            let disp_col = if is_empty {
                                if is_selected || hovered { pal.text } else { pal.empty }
                            } else if active {
                                base_col
                            } else if self.theme.is_light() {
                                pal.muted
                            } else {
                                base_col.linear_multiply(0.35)
                            };
                            let disp_col = if is_drag_src {
                                disp_col.linear_multiply(0.35)
                            } else {
                                disp_col
                            };

                            // Box background & outline
                            if is_empty {
                                p.rect_filled(box_rect, 8.0, pal.canvas);
                                let dash_pts = [
                                    box_rect.left_top(),
                                    box_rect.right_top(),
                                    box_rect.right_bottom(),
                                    box_rect.left_bottom(),
                                    box_rect.left_top(),
                                ];
                                for seg in dash_pts.windows(2) {
                                    p.add(egui::Shape::dashed_line(
                                        &[seg[0], seg[1]],
                                        Stroke::new(if is_selected { 2.0_f32 } else { 1.2_f32 }, disp_col),
                                        4.0,
                                        3.0,
                                    ));
                                }
                            } else {
                                let fill = if is_selected {
                                    if self.theme.is_light() {
                                        pal.card_alt
                                    } else {
                                        base_col.linear_multiply(0.16)
                                    }
                                } else if self.theme.is_light() {
                                    pal.card
                                } else {
                                    pal.bg
                                };
                                p.rect_filled(box_rect, 8.0, fill);
                                if is_selected {
                                    p.rect_stroke(
                                        box_rect.expand(1.5),
                                        9.0,
                                        Stroke::new(2.0_f32, pal.text),
                                        egui::StrokeKind::Outside,
                                    );
                                }
                                p.rect_stroke(
                                    box_rect,
                                    8.0,
                                    Stroke::new(1.5_f32, disp_col),
                                    egui::StrokeKind::Inside,
                                );
                            }

                            // Vector icon centered inside block
                            draw_block_icon(
                                &p,
                                box_rect.center(),
                                24.0,
                                mod_state.effect_id,
                                slot_idx,
                                disp_col,
                                is_empty,
                                hovered || is_selected,
                            );

                            // Bypass dot top-right
                            if !is_empty {
                                if active {
                                    p.circle_filled(led_rect.center(), 3.6, disp_col);
                                } else {
                                    p.circle_stroke(led_rect.center(), 3.6, Stroke::new(1.2_f32, disp_col));
                                }
                            }

                            // Split route tag top-left
                            if !is_empty && route != 0 {
                                let (rlbl, rcol) = if route == 1 {
                                    ("L", pal.accent)
                                } else {
                                    ("R", pal.warn)
                                };
                                p.text(
                                    Pos2::new(box_rect.left() + 6.0, box_rect.top() + 8.0),
                                    Align2::LEFT_CENTER,
                                    rlbl,
                                    egui::FontId::proportional(9.5),
                                    rcol,
                                );
                            }

                            // Labels below node
                            let cat_tag = if is_empty {
                                "EMPTY"
                            } else if opengp150_core::is_amp_mix_effect(mod_state.effect_id, slot_idx) {
                                "MIX"
                            } else {
                                CATEGORY_SHORT_NAMES.get(cat).copied().unwrap_or("BLK")
                            };
                            drag_candidates.push((
                                pos_in_order,
                                Pos2::new(cx, cy),
                                box_rect,
                                cat_tag.to_string(),
                                base_col,
                            ));
                            p.text(
                                Pos2::new(cx, box_rect.bottom() + 10.0),
                                Align2::CENTER_CENTER,
                                cat_tag,
                                egui::FontId::new(12.0, egui::FontFamily::Name("Inter-Medium".into())),
                                if active || is_selected { pal.text } else { pal.muted },
                            );
                            p.text(
                                Pos2::new(cx, box_rect.bottom() + 24.0),
                                Align2::CENTER_CENTER,
                                truncate_label(&fx_name, 10),
                                egui::FontId::proportional(12.0),
                                if active || is_selected { pal.muted.lerp_to_gamma(pal.text, 0.7) } else { pal.muted },
                            );

                            if led_resp.is_some_and(|r| r.clicked()) || (!is_empty && node_resp.double_clicked()) {
                                toggle_power = Some((slot_idx, !mod_state.enabled));
                            } else if node_resp.clicked() {
                                select_slot = Some((slot_idx, is_empty));
                            }

                            let has_clip = self.clipboard_block.is_some();
                            node_resp.context_menu(|ui| {
                                if !is_empty
                                    && ui
                                        .button(if mod_state.enabled { "Bypass" } else { "Enable" })
                                        .clicked()
                                {
                                    toggle_power = Some((slot_idx, !mod_state.enabled));
                                    ui.close_menu();
                                }
                                if pos_in_order > 0 && ui.button("Move Left").clicked() {
                                    ctx_swap = Some((pos_in_order, pos_in_order - 1));
                                    ui.close_menu();
                                }
                                if pos_in_order + 1 < 12 && ui.button("Move Right").clicked() {
                                    ctx_swap = Some((pos_in_order, pos_in_order + 1));
                                    ui.close_menu();
                                }
                                if !is_empty && ui.button("Cycle Route (L+R / L / R)").clicked() {
                                    ctx_route = Some((slot_idx, (route + 1) % 3));
                                    ui.close_menu();
                                }
                                if !is_empty && ui.button("Reset Defaults").clicked() {
                                    ctx_defaults = Some(slot_idx);
                                    ui.close_menu();
                                }
                                if !is_empty && ui.button("Copy Block").clicked() {
                                    ctx_copy = Some(slot_idx);
                                    ui.close_menu();
                                }
                                if has_clip && ui.button("Paste Block").clicked() {
                                    ctx_paste = Some(slot_idx);
                                    ui.close_menu();
                                }
                                if !is_empty && ui.button("Set Empty").clicked() {
                                    ctx_clear = Some(slot_idx);
                                    ui.close_menu();
                                }
                            });
                        };

                        if !is_dual {
                            for (pos, &slot_idx) in layout.pre_slots.iter().enumerate() {
                                render_slot_node(slot_idx, pos, x_start + (pos as f32) * spacing, y_main);
                            }
                        } else {
                            let x_split = x_start + (pre_n as f32) * step_w;
                            let x_merge = x_split + 24.0 + lane_w + 26.0;
                            let mix_slot = layout.amp_mix_slot.unwrap_or(7);

                            for (pos, &slot_idx) in layout.pre_slots.iter().enumerate() {
                                render_slot_node(slot_idx, pos, x_start + (pos as f32) * step_w, y_main);
                            }
                            let mix_mod = &self.preset.modules[mix_slot];
                            let src_lbl = |sel_raw: f32| {
                                let idx = sel_raw.round().max(0.0) as usize;
                                if idx < 8 {
                                    opengp150_core::model_name(4, idx).0.to_string()
                                } else {
                                    self.nam_display_name(idx - 7)
                                }
                            };
                            let amp_a_lbl = src_lbl(mix_mod.params[0]);
                            let amp_b_lbl = src_lbl(mix_mod.params[6]);
                            let blend_pct = mix_mod.params[12].round() as i32;
                            let mix_selected = self.selected_slot_idx == mix_slot;

                            let draw_branch_node = |id_tag: &str, cy: f32, col: Color32, tag: &str, sub: &str| {
                                let cx = x_split + 24.0 + lane_w * 0.5;
                                let r = Rect::from_center_size(Pos2::new(cx, cy), Vec2::new(56.0, 56.0));
                                let resp = ui.interact(r, egui::Id::new((id_tag, mix_slot)), Sense::click());
                                p.rect_filled(
                                    r,
                                    8.0,
                                    if mix_selected { mix_color32(pal.bg, col, 0.22) } else { pal.bg },
                                );
                                if mix_selected {
                                    p.rect_stroke(r.expand(1.5), 9.0, Stroke::new(2.0_f32, pal.text), egui::StrokeKind::Outside);
                                }
                                p.rect_stroke(r, 8.0, Stroke::new(1.5_f32, col), egui::StrokeKind::Inside);
                                draw_block_icon(&p, r.center(), 24.0, opengp150_core::default_effect_id_for_category(4), 4, col, false, mix_selected);
                                p.text(Pos2::new(cx, r.bottom() + 9.0), Align2::CENTER_CENTER, tag, egui::FontId::proportional(10.0), col);
                                p.text(Pos2::new(cx, r.bottom() + 21.0), Align2::CENTER_CENTER, truncate_label(sub, 12), egui::FontId::proportional(10.5), pal.text);
                                resp
                            };
                            let mut mix_select_tab: Option<u8> = None;
                            if draw_branch_node("path_a_amp", y_top, pal.accent, "AMP A", &amp_a_lbl).clicked() {
                                mix_select_tab = Some(0);
                            }
                            if draw_branch_node("path_b_amp", y_bot, pal.amp_mix, "AMP B", &amp_b_lbl).clicked() {
                                mix_select_tab = Some(1);
                            }

                            // Circular Mix Merge node
                            let mix_center = Pos2::new(x_merge, y_main);
                            let mix_rect = Rect::from_center_size(mix_center, Vec2::new(34.0, 34.0));
                            let mix_resp = ui.interact(mix_rect, egui::Id::new(("mix_merge", mix_slot)), Sense::click());
                            draw_mix_merge_icon(&p, mix_center, mix_selected, blend_pct, pal);
                            if mix_resp.clicked() {
                                mix_select_tab = Some(2);
                            }

                            let post_x0 = x_merge + 54.0;
                            let base_pos = pre_n + 1;
                            for (i, &slot_idx) in layout.post_slots.iter().enumerate() {
                                render_slot_node(slot_idx, base_pos + i, post_x0 + (i as f32) * step_w, y_main);
                            }
                            if let Some(tab) = mix_select_tab {
                                self.amp_mix_tab = tab;
                                select_slot = Some((mix_slot, false));
                            }
                        }

                        if let Some(p) = drag_started_pos {
                            self.drag_chain_pos = Some(p);
                        }
                        if let Some(from_pos) = self.drag_chain_pos {
                            let (esc, still_down, ptr_pos) = ui.ctx().input(|i| {
                                (
                                    i.key_pressed(egui::Key::Escape),
                                    i.pointer.primary_down(),
                                    i.pointer.interact_pos(),
                                )
                            });
                            if let Some(pt) = ptr_pos
                                && let Some(&(to_pos, _c, trect, _, _)) = drag_candidates.iter().min_by(|a, b| {
                                    let da = (a.1.x - pt.x).hypot((a.1.y - pt.y) * 0.5);
                                    let db = (b.1.x - pt.x).hypot((b.1.y - pt.y) * 0.5);
                                    da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                                })
                            {
                                if canvas_rect.expand(28.0).contains(pt) && to_pos != from_pos {
                                    let ins_x = if to_pos > from_pos {
                                        trect.right() + 6.0
                                    } else {
                                        trect.left() - 6.0
                                    };
                                    p.line_segment(
                                        [Pos2::new(ins_x, trect.top() - 8.0), Pos2::new(ins_x, trect.bottom() + 8.0)],
                                        Stroke::new(3.0_f32, pal.accent),
                                    );
                                }
                                if let Some((_, _, _, tag, bcol)) =
                                    drag_candidates.iter().find(|c| c.0 == from_pos)
                                {
                                    let fg = ui.ctx().layer_painter(egui::LayerId::new(
                                        egui::Order::Foreground,
                                        egui::Id::new("chain_drag_ghost"),
                                    ));
                                    let gr = Rect::from_center_size(pt, Vec2::new(54.0, 54.0));
                                    fg.rect_filled(gr, 8.0, pal.card.linear_multiply(0.95));
                                    fg.rect_stroke(gr, 8.0, Stroke::new(2.0_f32, *bcol), egui::StrokeKind::Inside);
                                    fg.text(
                                        gr.center(),
                                        Align2::CENTER_CENTER,
                                        tag,
                                        egui::FontId::proportional(11.0),
                                        pal.text,
                                    );
                                }
                                if esc {
                                    self.drag_chain_pos = None;
                                } else if !still_down {
                                    self.drag_chain_pos = None;
                                    if canvas_rect.expand(28.0).contains(pt) && to_pos != from_pos {
                                        drag_move = Some((from_pos, to_pos));
                                    }
                                }
                            } else if esc || !still_down {
                                self.drag_chain_pos = None;
                            }
                        }
                    });

                if let Some((from_pos, to_pos)) = drag_move {
                    self.push_undo();
                    if opengp150_core::move_block_in_order(&mut self.preset.order, from_pos, to_pos) {
                        self.send_chain_order();
                    }
                }
                if let Some((slot_idx, is_empty)) = select_slot {
                    self.selected_slot_idx = slot_idx;
                    self.fx_search.clear();
                    self.empty_picker_slot = if is_empty { Some(slot_idx) } else { None };
                }
                if let Some((slot_idx, enabled)) = toggle_power {
                    self.send_fx_power(slot_idx, enabled);
                }
                if let Some((a, b)) = ctx_swap {
                    self.push_undo();
                    self.preset.order.swap(a, b);
                    self.send_chain_order();
                }
                if let Some((slot_idx, next_route)) = ctx_route {
                    self.push_undo();
                    self.preset.routes[slot_idx] = next_route;
                    self.send_slot_routes();
                }
                if let Some(slot_idx) = ctx_defaults {
                    let fx_id = self.preset.modules[slot_idx].effect_id;
                    let cat = effect_category_from_id(fx_id, slot_idx);
                    if let Some((_, fx)) = self.db.locate(Some(cat), fx_id).map(|(c, f)| (c, f.clone())) {
                        self.push_undo();
                        let defs = default_params_for(&fx);
                        for p in &fx.params {
                            self.send_fx_param(slot_idx, p.index, defs[p.index as usize]);
                        }
                    }
                }
                if let Some(slot_idx) = ctx_copy {
                    self.clipboard_block = Some((
                        self.preset.modules[slot_idx].clone(),
                        self.preset.routes[slot_idx],
                    ));
                    self.status_msg = format!("Copied Slot {} to clipboard.", slot_idx + 1);
                }
                if let Some(slot_idx) = ctx_paste {
                    self.paste_block_into(slot_idx);
                }
                if let Some(slot_idx) = ctx_clear {
                    self.clear_slot_to_empty(slot_idx);
                }
            });
    }

    fn render_module_deck(&mut self, ui: &mut Ui, pal: Palette) {
        let slot_idx = self.selected_slot_idx.min(11);
        let mod_state = self.preset.modules[slot_idx].clone();
        let is_empty = opengp150_core::is_effect_empty(mod_state.effect_id);
        let cat = effect_category_from_id(mod_state.effect_id, slot_idx);
        let slot_col = block_color(mod_state.effect_id, slot_idx);
        let current_fx = if is_empty {
            None
        } else {
            self.db
                .locate(Some(cat), mod_state.effect_id)
                .map(|(_, fx)| fx.clone())
        };
        let group_fx = self.db.groups.get(cat).cloned().unwrap_or_default();

        Frame::new()
            .fill(pal.bg)
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::same(12))
            .stroke(Stroke::new(1.0_f32, pal.border))
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                let mut clear_requested = false;

                // Zone 4 Header Strip — clean anodized hierarchy (no neon bordered pills)
                ui.horizontal_wrapped(|ui| {
                    let (bar_r, _) = ui.allocate_exact_size(Vec2::new(3.0, 20.0), Sense::hover());
                    ui.painter().rect_filled(bar_r, CornerRadius::same(1), slot_col);
                    let badge_txt = if is_empty {
                        format!("Slot {} · Empty", slot_idx + 1)
                    } else {
                        format!(
                            "Slot {} · {}",
                            slot_idx + 1,
                            CATEGORY_SHORT_NAMES.get(cat).copied().unwrap_or("BLK")
                        )
                    };
                    ui.label(
                        RichText::new(badge_txt)
                            .font(egui::FontId::new(15.0, egui::FontFamily::Name("Inter-SemiBold".into())))
                            .color(pal.text),
                    );
                    ui.separator();

                    // Category selector
                    let mut picked_cat: Option<usize> = None;
                    let mut picked_empty = false;
                    egui::ComboBox::from_id_salt(("fx_cat_combo", slot_idx))
                        .selected_text(if is_empty {
                            "Empty"
                        } else {
                            CATEGORY_SHORT_NAMES.get(cat).copied().unwrap_or("BLK")
                        })
                        .width(84.0)
                        .show_ui(ui, |ui| {
                            if ui.selectable_label(is_empty, "Empty (None)").clicked() {
                                picked_empty = true;
                            }
                            ui.separator();
                            for (c_idx, &short) in CATEGORY_SHORT_NAMES.iter().enumerate() {
                                if !self.can_select_category(slot_idx, c_idx) {
                                    continue;
                                }
                                if ui
                                    .selectable_label(!is_empty && c_idx == cat, format!("{short} · {}", category_group_title(c_idx)))
                                    .clicked()
                                {
                                    picked_cat = Some(c_idx);
                                }
                            }
                        });
                    if picked_empty && !is_empty {
                        clear_requested = true;
                    } else if let Some(new_cat) = picked_cat
                        && (is_empty || new_cat != cat)
                        && let Some(group) = self.db.groups.get(new_cat)
                        && let Some(fx) = group
                            .iter()
                            .find(|e| (e.id & 0xFFFF) != 0)
                            .or_else(|| group.first())
                            .cloned()
                    {
                        self.fx_search.clear();
                        self.empty_picker_slot = None;
                        self.send_fx_select(slot_idx, &fx);
                        if is_empty {
                            self.send_fx_power(slot_idx, true);
                        }
                    }

                    if !is_empty {
                        if let Some(ufx_slot) = opengp150_core::user_fx_slot_from_id(mod_state.effect_id) {
                            let info = self.user_fx_slots.get(ufx_slot);
                            let ufx_nm = info
                                .filter(|s| s.occupied)
                                .map(|s| s.name_str().to_string())
                                .unwrap_or_else(|| format!("Custom FX #{}", ufx_slot + 1));
                            let ufx_badge = info
                                .filter(|s| s.occupied)
                                .map(|s| format!("[OGFX #{} · {}]", ufx_slot + 1, opengp150_core::user_fx_cat_short_name(s.category)))
                                .unwrap_or_else(|| format!("[OGFX #{}]", ufx_slot + 1));
                            Frame::new()
                                .fill(pal.card)
                                .corner_radius(CornerRadius::same(4))
                                .inner_margin(Margin::symmetric(8, 4))
                                .stroke(Stroke::new(1.0_f32, slot_col.gamma_multiply(0.65)))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(ufx_badge).small().strong().color(slot_col));
                                        ui.label(RichText::new(ufx_nm).strong().color(pal.text));
                                    });
                                });
                        } else if cat == 3 {
                            // Show real loaded `.nam` display name + [NAM #N] badge (`1..=NAM_BANK`)
                            let ns = (mod_state.params[opengp150_core::NAM_SLOT_PARAM_IDX]
                                .clamp(1.0, NAM_BANK as f32)
                                + 0.5) as usize;
                            let nam_nm = self.nam_display_name(ns);
                            let slot_badge = format!("[NAM #{ns}]");
                            Frame::new()
                                .fill(pal.card)
                                .corner_radius(CornerRadius::same(5))
                                .inner_margin(Margin::symmetric(8, 4))
                                .stroke(Stroke::new(1.0_f32, pal.border))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(slot_badge).size(12.0).color(pal.muted));
                                        ui.label(RichText::new(&nam_nm).size(13.0).color(pal.text));
                                    });
                                });
                        } else {
                            // Searchable Model Dropdown
                            let current_name = if cat == 6 {
                                self.cab_block_display_name(&mod_state)
                            } else {
                                current_fx
                                    .as_ref()
                                    .map(|f| f.name.clone())
                                    .unwrap_or_else(|| "Unknown".to_string())
                            };
                            let mut picked_fx: Option<EffectDef> = None;
                            egui::ComboBox::from_id_salt(("fx_model_combo", slot_idx, mod_state.effect_id))
                                .selected_text(current_name)
                                .width(220.0)
                                .show_ui(ui, |ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.fx_search)
                                            .hint_text("Search model..."),
                                    );
                                    ui.separator();
                                    let needle = self.fx_search.to_lowercase();
                                    if cat == 4 {
                                        const CATS: [AmpCategory; 5] = [
                                            AmpCategory::Clean,
                                            AmpCategory::Crunch,
                                            AmpCategory::HighGain,
                                            AmpCategory::Bass,
                                            AmpCategory::Acoustic,
                                        ];
                                        for ac in CATS {
                                            let matches: Vec<&EffectDef> = group_fx
                                                .iter()
                                                .filter(|fx| {
                                                    let m_idx = effect_model_from_id(fx.id, slot_idx);
                                                    amp_category(m_idx) == ac
                                                        && (needle.is_empty()
                                                            || fx.name.to_lowercase().contains(&needle))
                                                })
                                                .collect();
                                            if !matches.is_empty() {
                                                ui.label(
                                                    RichText::new(amp_category_label(ac))
                                                        .small()
                                                        .strong()
                                                        .color(pal.muted),
                                                );
                                                for fx in matches {
                                                    if ui
                                                        .selectable_label(fx.id == mod_state.effect_id, &fx.name)
                                                        .clicked()
                                                    {
                                                        picked_fx = Some(fx.clone());
                                                    }
                                                }
                                                ui.add_space(3.0);
                                            }
                                        }
                                        ui.separator();
                                        let custom_active = self.whitebox.enabled;
                                        if ui
                                            .selectable_label(custom_active, "Custom Whitebox (.amp)")
                                            .clicked()
                                        {
                                            self.whitebox.enabled = true;
                                            self.whitebox_inspect_choice = BUILTIN_AMP_COUNT;
                                            self.workspace_view = WorkspaceView::Inspector;
                                        }
                                    } else {
                                        for fx in &group_fx {
                                            if !needle.is_empty()
                                                && !fx.name.to_lowercase().contains(&needle)
                                            {
                                                continue;
                                            }
                                            if ui
                                                .selectable_label(fx.id == mod_state.effect_id, &fx.name)
                                                .clicked()
                                            {
                                                picked_fx = Some(fx.clone());
                                            }
                                        }
                                    }
                                });
                            if let Some(fx) = picked_fx {
                                self.send_fx_select(slot_idx, &fx);
                            }
                        }

                        // Connected segmented ON / BYP control (unified interactive accent)
                        let mut on_val = mod_state.enabled;
                        if segmented_control(
                            ui,
                            ("mod_pwr", slot_idx),
                            &mut on_val,
                            &[(true, "On"), (false, "Bypass")],
                            pal.accent,
                            pal,
                            true,
                        ) {
                            self.send_fx_power(slot_idx, on_val);
                        }

                        // Connected segmented Route control (L+R | L | R)
                        let loop_block = cat == opengp150_core::CAT_USB_FX_LOOP;
                        let mut cur_route = if loop_block { 0 } else { self.preset.routes[slot_idx].min(2) };
                        ui.add_enabled_ui(!loop_block, |ui| {
                            if segmented_control(
                                ui,
                                ("mod_route", slot_idx),
                                &mut cur_route,
                                &[(0u8, "L+R"), (1u8, "L"), (2u8, "R")],
                                pal.accent,
                                pal,
                                true,
                            ) {
                                self.push_undo();
                                self.preset.routes[slot_idx] = cur_route;
                                self.send_slot_routes();
                            }
                        });

                        if let Some(fx) = &current_fx
                            && ui.button("Defaults").clicked()
                        {
                            self.push_undo();
                            let defs = default_params_for(fx);
                            for p in &fx.params {
                                self.send_fx_param(slot_idx, p.index, defs[p.index as usize]);
                            }
                        }

                        if ui.button("Set Empty").clicked() {
                            clear_requested = true;
                        }
                    }

                    if let Some(fx) = &current_fx {
                        ui.colored_label(
                            pal.muted,
                            RichText::new(format!("Est. {:.0}% DSP", fx.weight)).small(),
                        );
                    }
                    if !is_empty && (cat == 3 || cat == 6) {
                        let label = if cat == 6 { "Import IR / .nam..." } else { "Import NAM (.nam)..." };
                        if ui.button(label).clicked() {
                            self.import_block_asset(slot_idx, cat);
                        }
                    } else if !is_empty && cat == 4 {
                        if ui
                            .button(RichText::new("Inspect Circuit >").color(pal.accent).strong())
                            .clicked()
                        {
                            self.whitebox_inspect_choice = if self.whitebox.enabled {
                                BUILTIN_AMP_COUNT
                            } else {
                                effect_model_from_id(mod_state.effect_id, slot_idx)
                                    .min(BUILTIN_AMP_COUNT - 1)
                            };
                            self.workspace_view = WorkspaceView::Inspector;
                        }
                    }
                });

                if clear_requested {
                    self.clear_slot_to_empty(slot_idx);
                    return;
                }

                ui.separator();
                ui.add_space(6.0);

                egui::ScrollArea::vertical()
                    .id_salt("module_deck_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                if is_empty {
                    ui.colored_label(
                        pal.muted,
                        "Empty slot (0% DSP) — click any category below to insert a block:",
                    );
                    ui.add_space(6.0);
                    let mut insert_cat: Option<usize> = None;
                    ui.horizontal_wrapped(|ui| {
                        for (c_idx, &short) in CATEGORY_SHORT_NAMES.iter().enumerate() {
                            if !self.can_select_category(slot_idx, c_idx) {
                                continue;
                            }
                            let cat_id = default_cat_id_preview(c_idx);
                            let ccol = block_color(cat_id, c_idx);
                            let btn = egui::Button::new(
                                RichText::new(format!("{short} · {}", category_group_title(c_idx)))
                                    .strong()
                                    .color(ccol),
                            )
                            .fill(pal.card)
                            .stroke(Stroke::new(1.0_f32, ccol.gamma_multiply(0.55)));
                            if ui.add_sized([148.0, 32.0], btn).clicked() {
                                insert_cat = Some(c_idx);
                            }
                        }
                    });
                    if let Some(c_idx) = insert_cat
                        && let Some(group) = self.db.groups.get(c_idx)
                        && let Some(fx) = group
                            .iter()
                            .find(|e| (e.id & 0xFFFF) != 0)
                            .or_else(|| group.first())
                            .cloned()
                    {
                        self.empty_picker_slot = None;
                        self.send_fx_select(slot_idx, &fx);
                        self.send_fx_power(slot_idx, true);
                    }
                } else if let Some(fx) = current_fx {
                    let mut pending_updates: Vec<(u8, f32)> = Vec::new();
                    let mut live_drag_updates: Vec<(u8, f32)> = Vec::new();
                    let mut any_param_changed = false;
                    let mut learn_req: Option<u8> = None;
                    ui.scope(|ui| {
                            if let MidiLearnState::ArmedParam { block_slot, param_idx, .. } = self.midi_learn {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "MIDI LEARN ARMED for {} param #{param_idx} — twist any hardware MIDI CC knob!",
                                            SLOT_SHORT_NAMES.get(block_slot as usize).copied().unwrap_or("BLK")
                                        ))
                                        .small()
                                        .strong()
                                        .color(pal.warn),
                                    );
                                    if ui.small_button("Cancel").clicked() {
                                        if let Some(link) = self.link.as_mut()
                                            && let Ok((learn, maps)) = link.cancel_midi_learn()
                                        {
                                            self.midi_learn = learn;
                                            self.midi_cfg.cc_maps = maps;
                                        } else {
                                            self.midi_learn = MidiLearnState::Idle;
                                        }
                                    }
                                });
                            }
                            let (cols, card_w) = compute_param_grid_layout(ui.available_width());
                            let model_idx = opengp150_core::effect_model_from_id(mod_state.effect_id, slot_idx);
                            let nam_names: Vec<String> =
                                (1..=NAM_BANK).map(|i| self.nam_display_name(i)).collect();
                            let cab_names: Vec<String> =
                                (0..=CAB_IR_BANK).map(|i| self.cab_display_name(i)).collect();
                            let ampmix_models: Vec<String> = opengp150_core::MODELS[4]
                                .iter()
                                .map(|(_, nm)| (*nm).to_string())
                                .chain(
                                    (1..=NAM_BANK)
                                        .map(|i| format!("[NAM #{i}] {}", self.nam_display_name(i))),
                                )
                                .collect();
                            let active_cab_amp = self.preset.modules.iter().enumerate().find_map(|(i, m)| {
                                if !m.enabled || opengp150_core::is_effect_empty(m.effect_id) {
                                    return None;
                                }
                                if effect_category_from_id(m.effect_id, i) == 4 {
                                    let mm = effect_model_from_id(m.effect_id, i);
                                    let amp = opengp150_core::whitebox::BuiltinAmpId::from_usize(mm);
                                    let cm = opengp150_core::amp_cab_match_param_idx(mm);
                                    Some((amp, opengp150_core::whitebox::cab_load_for_match_param(amp, m.params[cm])))
                                } else {
                                    None
                                }
                            });

                            let mut amix_tab = self.amp_mix_tab;
                            let mut cmic_tab = self.cab_mic_tab;
                            let mut peq_tab = self.peq_band_tab;
                            let mut cab_drag_mic = self.cab_drag_mic;
                            let fine_step = self.global.fine_param_step;
                            let show_all_learn = self.global_midi_learn_mode;
                            let midi_learn_ref = &self.midi_learn;
                            let cc_maps_ref = &self.midi_cfg.cc_maps;
                            let mod_params = &mut self.preset.modules[slot_idx].params;
                            let grid_avail_w = ui.available_width().max(card_w);
                            let card_row_h = 132.0_f32;
                            macro_rules! emit_cards {
                                ($ui:expr, $params_slice:expr) => {
                                    emit_slot_param_rows(
                                        $ui,
                                        $params_slice,
                                        cols,
                                        card_w,
                                        grid_avail_w,
                                        card_row_h,
                                        slot_idx,
                                        cat,
                                        model_idx,
                                        slot_col,
                                        pal,
                                        fine_step,
                                        show_all_learn,
                                        midi_learn_ref,
                                        cc_maps_ref,
                                        &cab_names,
                                        &nam_names,
                                        &ampmix_models,
                                        mod_params,
                                        &mut any_param_changed,
                                        &mut live_drag_updates,
                                        &mut pending_updates,
                                        &mut learn_req,
                                    );
                                };
                            }

                            // Live USB FX Loop Send & Return Metering + peak-hold CLIP badges
                            if cat == opengp150_core::CAT_USB_FX_LOOP {
                                let (send_pk, ret_pk, send_clip, ret_clip) = self
                                    .custom_telemetry
                                    .map(|t| {
                                        (
                                            opengp150_core::dsp::sanitize_meter_peak(t.usb_loop_send_peak),
                                            opengp150_core::dsp::sanitize_meter_peak(t.usb_loop_return_peak),
                                            t.usb_loop_send_clip,
                                            t.usb_loop_return_clip,
                                        )
                                    })
                                    .unwrap_or((0.0, 0.0, false, false));
                                let pk_to_db_str = |pk: f32| -> String {
                                    if pk < 0.001 {
                                        "-inf dB".to_string()
                                    } else {
                                        let db = 20.0 * pk.log10();
                                        format!("{db:+5.1} dB")
                                    }
                                };
                                let pk_to_frac = |pk: f32| -> f32 {
                                    if pk < 0.001 {
                                        0.0
                                    } else {
                                        ((20.0 * pk.log10() + 60.0) / 60.0).clamp(0.0, 1.0)
                                    }
                                };
                                Frame::new()
                                    .fill(pal.card_alt)
                                    .corner_radius(CornerRadius::same(6))
                                    .stroke(Stroke::new(1.0_f32, pal.border))
                                    .inner_margin(Margin::symmetric(10, 8))
                                    .show(ui, |ui| {
                                        for (label, pk, clip) in [
                                            ("SEND LEVEL", send_pk, send_clip),
                                            ("RETURN LEVEL", ret_pk, ret_clip),
                                        ] {
                                            ui.horizontal(|ui| {
                                                ui.add_sized(
                                                    [88.0, 16.0],
                                                    egui::Label::new(
                                                        RichText::new(label).strong().small().color(pal.muted),
                                                    ),
                                                );
                                                let bar_w = (ui.available_width() - 122.0).max(80.0);
                                                let (bar_rect, _) = ui.allocate_exact_size(
                                                    Vec2::new(bar_w, 12.0),
                                                    Sense::hover(),
                                                );
                                                let bp = ui.painter_at(bar_rect);
                                                bp.rect_filled(bar_rect, 3.0, pal.canvas);
                                                bp.rect_stroke(
                                                    bar_rect,
                                                    3.0,
                                                    Stroke::new(1.0_f32, pal.border),
                                                    egui::StrokeKind::Inside,
                                                );
                                                let frac = pk_to_frac(pk);
                                                let fill_w = (bar_rect.width() - 4.0) * frac;
                                                if fill_w > 0.5 {
                                                    let col = if clip || frac >= 0.90 {
                                                        pal.danger
                                                    } else if frac >= 0.72 {
                                                        pal.warn
                                                    } else {
                                                        pal.accent
                                                    };
                                                    bp.rect_filled(
                                                        Rect::from_min_size(
                                                            Pos2::new(bar_rect.left() + 2.0, bar_rect.top() + 2.0),
                                                            Vec2::new(fill_w, bar_rect.height() - 4.0),
                                                        ),
                                                        2.0,
                                                        col,
                                                    );
                                                }
                                                let clip_fill = if clip { pal.danger } else { pal.canvas };
                                                let clip_fg = if clip { Color32::WHITE } else { pal.muted };
                                                Frame::new()
                                                    .fill(clip_fill)
                                                    .corner_radius(CornerRadius::same(3))
                                                    .stroke(Stroke::new(1.0_f32, if clip { pal.danger } else { pal.border }))
                                                    .inner_margin(Margin::symmetric(6, 1))
                                                    .show(ui, |ui| {
                                                        ui.label(RichText::new("CLIP").strong().size(12.0).color(clip_fg));
                                                    });
                                                ui.add_sized(
                                                    [62.0, 16.0],
                                                    egui::Label::new(
                                                        RichText::new(pk_to_db_str(pk))
                                                            .monospace()
                                                            .small()
                                                            .color(if clip { pal.danger } else { pal.text }),
                                                    ),
                                                );
                                            });
                                            if label == "SEND LEVEL" {
                                                ui.add_space(4.0);
                                            }
                                        }
                                    });
                                ui.add_space(6.0);
                            }

                            // Live Dynamics Gain Reduction meter — ONLY shown while editing Comp/NR blocks!
                            if opengp150_core::is_dynamics_effect(mod_state.effect_id, slot_idx) {
                                let gr_db = self
                                    .custom_telemetry
                                    .map(|t| if t.gr_db.is_finite() { t.gr_db.clamp(-30.0, 0.0) } else { 0.0 })
                                    .unwrap_or(0.0);
                                let gr_mag = (-gr_db).clamp(0.0, 30.0);
                                Frame::new()
                                    .fill(pal.card_alt)
                                    .corner_radius(CornerRadius::same(6))
                                    .stroke(Stroke::new(1.0_f32, pal.border))
                                    .inner_margin(Margin::symmetric(10, 6))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new("GAIN REDUCTION")
                                                    .strong()
                                                    .small()
                                                    .color(pal.warn),
                                            );
                                            let bar_w = (ui.available_width() - 74.0).max(80.0);
                                            let (gr_rect, _) = ui.allocate_exact_size(
                                                Vec2::new(bar_w, 12.0),
                                                Sense::hover(),
                                            );
                                            let gp = ui.painter_at(gr_rect);
                                            gp.rect_filled(gr_rect, 3.0, pal.canvas);
                                            gp.rect_stroke(
                                                gr_rect,
                                                3.0,
                                                Stroke::new(1.0_f32, pal.border),
                                                egui::StrokeKind::Inside,
                                            );
                                            let fill_w = (gr_rect.width() - 4.0) * (gr_mag / 30.0);
                                            if fill_w > 0.5 {
                                                let col = if gr_mag >= 18.0 { pal.danger } else { pal.warn };
                                                gp.rect_filled(
                                                    Rect::from_min_size(
                                                        Pos2::new(
                                                            gr_rect.right() - 2.0 - fill_w,
                                                            gr_rect.top() + 2.0,
                                                        ),
                                                        Vec2::new(fill_w, gr_rect.height() - 4.0),
                                                    ),
                                                    2.0,
                                                    col,
                                                );
                                            }
                                            ui.label(
                                                RichText::new(format!("-{gr_mag:4.1} dB"))
                                                    .monospace()
                                                    .strong()
                                                    .small()
                                                    .color(if gr_mag > 0.1 { pal.warn } else { pal.muted }),
                                            );
                                        });
                                    });
                                ui.add_space(6.0);
                            }

                            let eq_model = opengp150_core::EqModel::from_usize(model_idx);
                            if cat == opengp150_core::CAT_EQ
                                && matches!(
                                    eq_model,
                                    opengp150_core::EqModel::Gtr7Band | opengp150_core::EqModel::Bass7Band
                                )
                            {
                                Frame::new()
                                    .fill(pal.card_alt)
                                    .corner_radius(CornerRadius::same(8))
                                    .stroke(Stroke::new(1.0_f32, pal.border))
                                    .inner_margin(Margin::same(10))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(if eq_model == opengp150_core::EqModel::Bass7Band {
                                                    "LOWSCULPT 7B — BASS 7-BAND GRAPHIC EQ (50 Hz – 10 kHz)"
                                                } else {
                                                    "SCULPT 7G — GUITAR 7-BAND GRAPHIC EQ (100 Hz – 6.4 kHz)"
                                                })
                                                .strong()
                                                .color(slot_col),
                                            );
                                            if ui.small_button("Flat (0 dB)").clicked() {
                                                for b in 0..8 {
                                                    mod_params[b] = 0.0;
                                                    pending_updates.push((b as u8, 0.0));
                                                }
                                                any_param_changed = true;
                                            }
                                        });
                                        ui.add_space(6.0);
                                        egui::ScrollArea::horizontal()
                                            .id_salt(("eq_sliders_scroll", slot_idx))
                                            .auto_shrink([false, true])
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    for p in fx.params.iter().take(8) {
                                                        let idx = p.index as usize;
                                                        let prev_val = mod_params[idx];
                                                        ui.vertical(|ui| {
                                                            ui.set_width(54.0);
                                                            ui.label(
                                                                RichText::new(&p.name)
                                                                    .small()
                                                                    .strong()
                                                                    .color(pal.muted),
                                                            );
                                                            let vref = &mut mod_params[idx];
                                                            let resp = ui.add(
                                                                egui::Slider::new(vref, -15.0..=15.0)
                                                                    .vertical()
                                                                    .step_by(0.1)
                                                                    .show_value(false),
                                                            );
                                                            let nv = *vref;
                                                            if (nv - prev_val).abs() > 1e-4 {
                                                                any_param_changed = true;
                                                                if !resp.dragged() {
                                                                    pending_updates.push((p.index, nv));
                                                                } else {
                                                                    live_drag_updates.push((p.index, nv));
                                                                }
                                                            }
                                                            if resp.drag_stopped() {
                                                                pending_updates.push((p.index, nv));
                                                            }
                                                            ui.label(
                                                                RichText::new(format!("{nv:+.1}"))
                                                                    .small()
                                                                    .color(if idx == 7 {
                                                                        pal.accent
                                                                    } else {
                                                                        slot_col
                                                                    }),
                                                            );
                                                        });
                                                    }
                                                });
                                            });
                                    });
                                ui.add_space(8.0);
                            } else if cat == opengp150_core::CAT_EQ
                                && eq_model == opengp150_core::EqModel::Para5Band
                            {
                                // Interactive Studio 5-Band Parametric EQ Curve Visualizer (20 Hz - 20 kHz)
                                Frame::new()
                                    .fill(pal.card_alt)
                                    .corner_radius(CornerRadius::same(8))
                                    .stroke(Stroke::new(1.0_f32, pal.border))
                                    .inner_margin(Margin::same(10))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new("5-BAND PARAMETRIC EQ RESPONSE (20 Hz – 20 kHz)")
                                                    .strong()
                                                    .color(slot_col),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if ui.small_button("Flat (0 dB)").clicked() {
                                                        for (pi, defv) in [
                                                            (0u8, 20.0f32),
                                                            (2, 0.0),
                                                            (5, 0.0),
                                                            (8, 0.0),
                                                            (11, 0.0),
                                                            (14, 0.0),
                                                            (16, 20000.0),
                                                            (17, 0.0),
                                                        ] {
                                                            mod_params[pi as usize] = defv;
                                                            pending_updates.push((pi, defv));
                                                        }
                                                        any_param_changed = true;
                                                    }
                                                    ui.colored_label(
                                                        pal.muted,
                                                        RichText::new("Drag B1..B5 nodes: Freq/Gain · Wheel: Q").small(),
                                                    );
                                                },
                                            );
                                        });
                                        ui.add_space(6.0);
                                        let plot_w = ui.available_width().max(320.0);
                                        let (plot_rect, _) = ui.allocate_exact_size(
                                            Vec2::new(plot_w, 168.0),
                                            Sense::hover(),
                                        );
                                        let painter = ui.painter_at(plot_rect);
                                        painter.rect_filled(plot_rect, 6.0, pal.canvas);
                                        painter.rect_stroke(
                                            plot_rect,
                                            6.0,
                                            Stroke::new(1.0_f32, pal.border),
                                            egui::StrokeKind::Inside,
                                        );
                                        let inner = plot_rect.shrink2(Vec2::new(10.0, 12.0));
                                        let db_to_y = |db: f32| -> f32 {
                                            let t = ((15.0 - db.clamp(-15.0, 15.0)) / 30.0)
                                                .clamp(0.0, 1.0);
                                            inner.top() + t * inner.height()
                                        };
                                        let freq_to_x = |hz: f32| -> f32 {
                                            let t = ((hz.max(20.0).log10() - 20.0_f32.log10())
                                                / (20000.0_f32.log10() - 20.0_f32.log10()))
                                            .clamp(0.0, 1.0);
                                            inner.left() + t * inner.width()
                                        };
                                        for grid_db in [-10.0f32, -5.0, 0.0, 5.0, 10.0] {
                                            let gy = db_to_y(grid_db);
                                            let stroke = if grid_db.abs() < 0.1 {
                                                Stroke::new(1.1_f32, pal.wire.gamma_multiply(0.55))
                                            } else {
                                                Stroke::new(1.0_f32, pal.border.gamma_multiply(0.7))
                                            };
                                            painter.line_segment(
                                                [Pos2::new(inner.left(), gy), Pos2::new(inner.right(), gy)],
                                                stroke,
                                            );
                                        }
                                        for (gf, lbl) in [
                                            (50.0f32, "50"),
                                            (100.0, "100"),
                                            (250.0, "250"),
                                            (500.0, "500"),
                                            (1000.0, "1k"),
                                            (2000.0, "2k"),
                                            (4000.0, "4k"),
                                            (8000.0, "8k"),
                                            (16000.0, "16k"),
                                        ] {
                                            let gx = freq_to_x(gf);
                                            painter.line_segment(
                                                [Pos2::new(gx, inner.top()), Pos2::new(gx, inner.bottom())],
                                                Stroke::new(1.0_f32, pal.border.gamma_multiply(0.55)),
                                            );
                                            painter.text(
                                                Pos2::new(gx, inner.bottom() + 6.0),
                                                Align2::CENTER_CENTER,
                                                lbl,
                                                egui::FontId::monospace(8.5),
                                                pal.muted,
                                            );
                                        }
                                        let eq_col = if mod_state.enabled { slot_col } else { pal.muted };
                                        let steps = 128usize;
                                        let mut pts = Vec::with_capacity(steps);
                                        for i in 0..steps {
                                            let t = i as f32 / (steps - 1) as f32;
                                            let hz = 20.0 * 1000.0_f32.powf(t);
                                            let db = opengp150_core::dsp::peq5_response_db(
                                                mod_params,
                                                hz,
                                                48_000.0,
                                            );
                                            pts.push(Pos2::new(inner.left() + t * inner.width(), db_to_y(db)));
                                        }
                                        painter.add(egui::Shape::line(pts, Stroke::new(2.2_f32, eq_col)));

                                        let band_colors: [Color32; 5] = [
                                            pal.warn,
                                            pal.ok,
                                            pal.accent,
                                            pal.amp_mix,
                                            pal.danger,
                                        ];
                                        const BAND_TAGS: [&str; 5] = ["B1", "B2", "B3", "B4", "B5"];
                                        const BAND_RANGES: [(f32, f32); 5] = [
                                            (30.0, 400.0),
                                            (100.0, 1200.0),
                                            (250.0, 4000.0),
                                            (800.0, 8000.0),
                                            (2000.0, 16000.0),
                                        ];
                                        for bi in 0..5usize {
                                            let f_idx = (1 + bi * 3) as u8;
                                            let g_idx = (2 + bi * 3) as u8;
                                            let q_idx = (3 + bi * 3) as u8;
                                            let (flo, fhi) = BAND_RANGES[bi];
                                            let fhz = mod_params[f_idx as usize].clamp(flo, fhi);
                                            let gdb = mod_params[g_idx as usize].clamp(-15.0, 15.0);
                                            let cx = freq_to_x(fhz);
                                            let cy = db_to_y(gdb);
                                            let hrect = Rect::from_center_size(
                                                Pos2::new(cx, cy),
                                                Vec2::splat(22.0),
                                            );
                                            let resp = ui.interact(
                                                hrect,
                                                ui.id().with(("peq5_node", slot_idx, bi)),
                                                Sense::click_and_drag(),
                                            );
                                            if resp.clicked() || resp.drag_started() {
                                                peq_tab = bi as u8;
                                            }
                                            if resp.dragged()
                                                && let Some(pos) = resp.interact_pointer_pos()
                                            {
                                                peq_tab = bi as u8;
                                                let tx = ((pos.x - inner.left()) / inner.width())
                                                    .clamp(0.0, 1.0);
                                                let ty = ((pos.y - inner.top()) / inner.height())
                                                    .clamp(0.0, 1.0);
                                                let nf = (20.0_f32 * (1000.0_f32).powf(tx))
                                                    .round()
                                                    .clamp(flo, fhi);
                                                let ng = (((15.0 - ty * 30.0) * 10.0).round() * 0.1)
                                                    .clamp(-15.0, 15.0);
                                                mod_params[f_idx as usize] = nf;
                                                mod_params[g_idx as usize] = ng;
                                                any_param_changed = true;
                                                live_drag_updates.push((f_idx, nf));
                                                live_drag_updates.push((g_idx, ng));
                                            }
                                            if resp.drag_stopped() {
                                                pending_updates.push((f_idx, mod_params[f_idx as usize]));
                                                pending_updates.push((g_idx, mod_params[g_idx as usize]));
                                                any_param_changed = true;
                                            }
                                            if resp.hovered() {
                                                let sy = ui.input(|i| i.smooth_scroll_delta.y);
                                                if sy.abs() > 0.2 {
                                                    let cur_q = mod_params[q_idx as usize];
                                                    let nq = ((cur_q + sy.signum() * 0.1) * 10.0)
                                                        .round()
                                                        / 10.0;
                                                    let nq = nq.clamp(0.3, 10.0);
                                                    if (nq - cur_q).abs() > 1e-4 {
                                                        mod_params[q_idx as usize] = nq;
                                                        pending_updates.push((q_idx, nq));
                                                        any_param_changed = true;
                                                    }
                                                }
                                            }
                                            let is_sel_b = peq_tab as usize == bi;
                                            let col = if mod_state.enabled {
                                                band_colors[bi]
                                            } else {
                                                pal.muted
                                            };
                                            let nr = if is_sel_b { 7.5 } else { 6.0 };
                                            painter.circle_filled(Pos2::new(cx, cy), nr, pal.bg);
                                            painter.circle_stroke(
                                                Pos2::new(cx, cy),
                                                nr,
                                                Stroke::new(if is_sel_b { 2.4_f32 } else { 1.8_f32 }, col),
                                            );
                                            painter.circle_filled(Pos2::new(cx, cy), 2.5, col);
                                            painter.text(
                                                Pos2::new(cx, cy - 12.0),
                                                Align2::CENTER_CENTER,
                                                BAND_TAGS[bi],
                                                egui::FontId::monospace(9.5),
                                                col,
                                            );
                                        }
                                    });
                                ui.add_space(6.0);
                                // Structured non-staircase band selector + fixed-grid parameter deck
                                ui.horizontal_wrapped(|ui| {
                                    for (ti, lbl) in [
                                        (0u8, "Band 1 (Low)"),
                                        (1, "Band 2 (Lo-Mid)"),
                                        (2, "Band 3 (Mid)"),
                                        (3, "Band 4 (Hi-Mid)"),
                                        (4, "Band 5 (High)"),
                                        (5, "Cuts & Level"),
                                    ] {
                                        if ui.selectable_label(peq_tab == ti, lbl).clicked() {
                                            peq_tab = ti;
                                        }
                                    }
                                });
                                ui.add_space(6.0);
                                let tab_idxs: Vec<u8> = match peq_tab {
                                    0 => vec![1, 2, 3],
                                    1 => vec![4, 5, 6],
                                    2 => vec![7, 8, 9],
                                    3 => vec![10, 11, 12],
                                    4 => vec![13, 14, 15],
                                    _ => vec![0, 16, 17],
                                };
                                let peq_cards: Vec<&ParamDef> = tab_idxs
                                    .iter()
                                    .filter_map(|&pi| fx.params.iter().find(|p| p.index == pi))
                                    .collect();
                                emit_cards!(ui, &peq_cards);
                                ui.add_space(4.0);
                            } else if cat == 0 && model_idx == 8 {
                                // EXP Pitch Sweep & 1-click range presets
                                let prev_sw = mod_params[0];
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new("EXP Pitch Sweep")
                                            .small()
                                            .strong()
                                            .color(pal.accent),
                                    );
                                    let vref = &mut mod_params[0];
                                    let resp = ui.add(
                                        egui::Slider::new(vref, 0.0..=100.0)
                                            .suffix("%")
                                            .text("Heel -> Toe"),
                                    );
                                    if (resp.changed() || resp.drag_stopped())
                                        && (*vref - prev_sw).abs() > 1e-4
                                    {
                                        any_param_changed = true;
                                        if resp.dragged() {
                                            live_drag_updates.push((0, *vref));
                                        } else {
                                            pending_updates.push((0, *vref));
                                        }
                                    }
                                    ui.separator();
                                    for (pid, lbl, heel, toe) in [
                                        (1.0_f32, "0->+12", 0.0_f32, 12.0_f32),
                                        (2.0, "0->+24", 0.0, 24.0),
                                        (3.0, "0->-12", 0.0, -12.0),
                                        (4.0, "0->-24", 0.0, -24.0),
                                        (5.0, "0->+7", 0.0, 7.0),
                                    ] {
                                        let active = (mod_params[3] - pid).abs() < 0.25;
                                        let b = egui::Button::new(
                                            RichText::new(lbl).small().color(if active {
                                                wcag_contrast_fg(pal.accent)
                                            } else {
                                                pal.text
                                            }),
                                        )
                                        .fill(if active { pal.accent } else { pal.card_alt })
                                        .corner_radius(CornerRadius::same(5));
                                        if ui.add(b).clicked() {
                                            mod_params[1] = heel;
                                            mod_params[2] = toe;
                                            mod_params[3] = pid;
                                            any_param_changed = true;
                                            pending_updates.push((1, heel));
                                            pending_updates.push((2, toe));
                                            pending_updates.push((3, pid));
                                        }
                                    }
                                });
                                ui.add_space(6.0);
                            } else if cat == 8 && model_idx == 7 {
                                let prev_p = mod_params[1];
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("RED BEND TREADLE:")
                                            .strong()
                                            .color(pal.danger),
                                    );
                                    let vref = &mut mod_params[1];
                                    let resp = ui.add(
                                        egui::Slider::new(vref, 0.0..=100.0)
                                            .suffix("%")
                                            .text("Heel -> Toe"),
                                    );
                                    if (resp.changed() || resp.drag_stopped())
                                        && (*vref - prev_p).abs() > 1e-4
                                    {
                                        any_param_changed = true;
                                        if resp.dragged() {
                                            live_drag_updates.push((1, *vref));
                                        } else {
                                            pending_updates.push((1, *vref));
                                        }
                                    }
                                });
                                ui.add_space(6.0);
                            }

                            if cat == opengp150_core::CAT_EQ
                                && (eq_model == opengp150_core::EqModel::Para5Band
                                    || eq_model == opengp150_core::EqModel::Gtr7Band
                                    || eq_model == opengp150_core::EqModel::Bass7Band)
                            {
                                // Graphics/tabbed deck above already rendered parameters; emit nothing duplicate.
                            } else if cat == opengp150_core::CAT_AMP_MIX {
                                Frame::new()
                                    .fill(pal.card_alt)
                                    .corner_radius(CornerRadius::same(8))
                                    .stroke(Stroke::new(1.0_f32, pal.border))
                                    .inner_margin(Margin::same(10))
                                    .show(ui, |ui| {
                                        let max_amix_src = (opengp150_core::MODELS[4].len() + NAM_BANK)
                                            .saturating_sub(1) as f32;
                                        let src_a_idx = mod_params[0].round().clamp(0.0, max_amix_src) as usize;
                                        let src_b_idx = mod_params[6].round().clamp(0.0, max_amix_src) as usize;
                                        let src_a_lbl = ampmix_models.get(src_a_idx).map(|s| s.as_str()).unwrap_or("Amp A");
                                        let src_b_lbl = ampmix_models.get(src_b_idx).map(|s| s.as_str()).unwrap_or("Amp B");
                                        let flags_u8 = (mod_params[14].clamp(0.0, 3.0) + 0.5) as u8;
                                        let phase_b_inv = (flags_u8 & 1) != 0;
                                        let stereo_pan = (flags_u8 & 2) != 0;

                                        ui.horizontal_wrapped(|ui| {
                                            for (t_idx, t_lbl, t_col) in [
                                                (0u8, "Amp A", pal.accent),
                                                (1u8, "Amp B", pal.amp_mix),
                                                (2u8, "Mix", slot_col),
                                            ] {
                                                let sel = amix_tab == t_idx;
                                                let btn = egui::Button::new(
                                                    RichText::new(t_lbl).strong().color(if sel { pal.canvas } else { t_col }),
                                                )
                                                .fill(if sel { t_col } else { pal.card });
                                                if ui.add(btn).clicked() {
                                                    amix_tab = t_idx;
                                                }
                                            }
                                            ui.add_space(10.0);
                                            ui.label(
                                                RichText::new(format!(
                                                    "{src_a_lbl}  +  {src_b_lbl} · Mix {:.1}% · Align {:.2}ms · {}",
                                                    mod_params[12],
                                                    mod_params[13],
                                                    if stereo_pan { "Stereo Pan A/B" } else { "Mono Sum" },
                                                ))
                                                .small()
                                                .color(pal.muted),
                                            );
                                        });
                                        ui.add_space(8.0);
                                        if amix_tab < 2 {
                                            let idxs: [u8; 6] = if amix_tab == 0 {
                                                [0, 1, 2, 3, 4, 5]
                                            } else {
                                                [6, 7, 8, 9, 10, 11]
                                            };
                                            let tab_params: Vec<&ParamDef> = idxs
                                                .iter()
                                                .filter_map(|&pi| fx.params.iter().find(|p| p.index == pi))
                                                .collect();
                                            emit_cards!(ui, &tab_params);
                                        } else {
                                            let mix_params: Vec<&ParamDef> = [12u8, 13]
                                                .iter()
                                                .filter_map(|&pi| fx.params.iter().find(|p| p.index == pi))
                                                .collect();
                                            emit_cards!(ui, &mix_params);
                                            ui.horizontal_wrapped(|ui| {
                                                ui.label(RichText::new("Phase B:").small().strong().color(pal.muted));
                                                for (inv, lbl) in [(false, "0° Normal"), (true, "180° Invert")] {
                                                    let act = phase_b_inv == inv;
                                                    if ui.add(
                                                        egui::Button::new(RichText::new(lbl).small().color(if act { pal.canvas } else { pal.text }))
                                                            .fill(if act { pal.amp_mix } else { pal.card }),
                                                    ).clicked() && !act {
                                                        let nf = ((flags_u8 & !1) | u8::from(inv)) as f32;
                                                        mod_params[14] = nf;
                                                        any_param_changed = true;
                                                        pending_updates.push((14, nf));
                                                    }
                                                }
                                                ui.add_space(12.0);
                                                ui.label(RichText::new("Routing:").small().strong().color(pal.muted));
                                                for (pan, lbl) in [(false, "Mono Sum"), (true, "Stereo Pan A/B")] {
                                                    let act = stereo_pan == pan;
                                                    if ui.add(
                                                        egui::Button::new(RichText::new(lbl).small().color(if act { pal.canvas } else { pal.text }))
                                                            .fill(if act { slot_col } else { pal.card }),
                                                    ).clicked() && !act {
                                                        let nf = ((flags_u8 & !2) | (u8::from(pan) << 1)) as f32;
                                                        mod_params[14] = nf;
                                                        any_param_changed = true;
                                                        pending_updates.push((14, nf));
                                                    }
                                                }
                                            });
                                        }
                                    });
                            } else if cat == 6 {
                                let top_params: Vec<&ParamDef> = [
                                    3u8,
                                    opengp150_core::CAB_MODE_PARAM_IDX as u8,
                                    6,
                                    0,
                                    1,
                                    2,
                                ]
                                .iter()
                                .filter_map(|&pi| fx.params.iter().find(|p| p.index == pi))
                                .collect();
                                emit_cards!(ui, &top_params);
                                let ir_active = mod_params[opengp150_core::CAB_IR_SLOT_PARAM_IDX] >= 0.5;
                                Frame::new()
                                    .fill(pal.card_alt)
                                    .corner_radius(CornerRadius::same(8))
                                    .stroke(Stroke::new(1.0_f32, pal.border))
                                    .inner_margin(Margin::same(10))
                                    .show(ui, |ui| {
                                        if ir_active {
                                            ui.label(
                                                RichText::new("Built-in Dual-Mic & Room N/A (User IR active — params 4..14 bypassed)")
                                                    .small()
                                                    .strong()
                                                    .color(pal.warn),
                                            );
                                        }
                                        ui.add_enabled_ui(!ir_active, |ui| {
                                            render_cab_dual_mic_panel(
                                                ui,
                                                mod_params,
                                                active_cab_amp,
                                                &mut cmic_tab,
                                                &mut cab_drag_mic,
                                                pal,
                                                pal.accent,
                                                &mut any_param_changed,
                                                &mut live_drag_updates,
                                                &mut pending_updates,
                                            );
                                            ui.add_space(10.0);
                                            let mic_a_cards: Vec<&ParamDef> = [7u8, 4, 8, 9]
                                                .iter()
                                                .filter_map(|&pi| fx.params.iter().find(|p| p.index == pi))
                                                .collect();
                                            let mic_b_cards: Vec<&ParamDef> = [10u8, 5, 11, 12]
                                                .iter()
                                                .filter_map(|&pi| fx.params.iter().find(|p| p.index == pi))
                                                .collect();
                                            let mic_area_w = ui.available_width();
                                            let mut render_mic_col = |ui: &mut Ui, title: &str, cards: &[&ParamDef]| {
                                                Frame::new()
                                                    .fill(pal.card)
                                                    .corner_radius(CornerRadius::same(8))
                                                    .stroke(Stroke::new(1.0_f32, pal.border))
                                                    .inner_margin(Margin::same(10))
                                                    .show(ui, |ui| {
                                                        ui.label(
                                                            RichText::new(title)
                                                                .font(egui::FontId::new(13.0, egui::FontFamily::Name("Inter-SemiBold".into())))
                                                                .color(pal.text),
                                                        );
                                                        ui.add_space(4.0);
                                                        let cw = ui.available_width().max(150.0);
                                                        let (mc, mw) = compute_param_grid_layout(cw);
                                                        emit_slot_param_rows(
                                                            ui,
                                                            cards,
                                                            mc.min(2),
                                                            if mc >= 2 { ((cw - 22.0) * 0.5).floor().max(140.0) } else { mw },
                                                            cw,
                                                            card_row_h,
                                                            slot_idx,
                                                            cat,
                                                            model_idx,
                                                            pal.accent,
                                                            pal,
                                                            fine_step,
                                                            show_all_learn,
                                                            midi_learn_ref,
                                                            cc_maps_ref,
                                                            &cab_names,
                                                            &nam_names,
                                                            &ampmix_models,
                                                            mod_params,
                                                            &mut any_param_changed,
                                                            &mut live_drag_updates,
                                                            &mut pending_updates,
                                                            &mut learn_req,
                                                        );
                                                    });
                                            };
                                            if mic_area_w >= 760.0 {
                                                ui.columns(2, |cols| {
                                                    render_mic_col(&mut cols[0], "Mic A", &mic_a_cards);
                                                    render_mic_col(&mut cols[1], "Mic B + Room", &mic_b_cards);
                                                });
                                            } else {
                                                render_mic_col(ui, "Mic A", &mic_a_cards);
                                                ui.add_space(8.0);
                                                render_mic_col(ui, "Mic B + Room", &mic_b_cards);
                                            }
                                        });
                                    });
                            } else if cat == 3 {
                                let main_params: Vec<&ParamDef> = fx
                                    .params
                                    .iter()
                                    .filter(|p| !matches!(p.index, 7 | 9))
                                    .collect();
                                let cal_params: Vec<&ParamDef> = fx
                                    .params
                                    .iter()
                                    .filter(|p| matches!(p.index, 9 | 7))
                                    .collect();
                                emit_cards!(ui, &main_params);
                                Frame::new()
                                    .fill(pal.card_alt)
                                    .corner_radius(CornerRadius::same(8))
                                    .stroke(Stroke::new(1.0_f32, pal.border))
                                    .inner_margin(Margin::same(10))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new("HARDWARE CALIBRATION (Matches Interface Voltage to Capture dBu — Not Tone Gain)")
                                                .small()
                                                .strong()
                                                .color(pal.warn),
                                        );
                                        ui.add_space(6.0);
                                        let cal_avail = ui.available_width().max(card_w);
                                        let (cal_cols, cal_w) = compute_param_grid_layout(cal_avail);
                                        emit_slot_param_rows(
                                            ui,
                                            &cal_params,
                                            cal_cols,
                                            cal_w,
                                            cal_avail,
                                            card_row_h,
                                            slot_idx,
                                            cat,
                                            model_idx,
                                            slot_col,
                                            pal,
                                            fine_step,
                                            show_all_learn,
                                            midi_learn_ref,
                                            cc_maps_ref,
                                            &cab_names,
                                            &nam_names,
                                            &ampmix_models,
                                            mod_params,
                                            &mut any_param_changed,
                                            &mut live_drag_updates,
                                            &mut pending_updates,
                                            &mut learn_req,
                                        );
                                    });
                            } else {
                                let is_switch_param = |p: &&ParamDef| -> bool {
                                    !p.labels.is_empty()
                                        || p.unit == crate::model::ParamUnit::Toggle
                                        || (p.low == 0.0 && p.high == 1.0 && p.step >= 1.0)
                                };
                                let knobs: Vec<&ParamDef> = fx.params.iter().filter(|p| !is_switch_param(p)).collect();
                                let switches: Vec<&ParamDef> = fx.params.iter().filter(is_switch_param).collect();
                                if !knobs.is_empty() {
                                    emit_cards!(ui, &knobs);
                                }
                                if !switches.is_empty() {
                                    ui.add_space(4.0);
                                    ui.separator();
                                    ui.add_space(4.0);
                                    ui.label(
                                        RichText::new("Switches & options")
                                            .size(12.0)
                                            .color(pal.muted),
                                    );
                                    ui.add_space(4.0);
                                    emit_cards!(ui, &switches);
                                }
                            }
                            self.amp_mix_tab = amix_tab;
                            self.cab_mic_tab = cmic_tab;
                            self.peq_band_tab = peq_tab;
                            self.cab_drag_mic = cab_drag_mic;
                        });
                    if cat == 4 && any_param_changed {
                        self.sync_local_cab_match(slot_idx);
                    }
                    if let Some(param_idx) = learn_req {
                        self.arm_param_midi_learn(slot_idx as u8, param_idx);
                    }
                    if any_param_changed {
                        self.last_ui_edit_at = Some(std::time::Instant::now());
                        self.preset_dirty = true;
                    }
                    if !live_drag_updates.is_empty() {
                        if self
                            .last_drag_send_at
                            .is_none_or(|t| t.elapsed() >= std::time::Duration::from_millis(45))
                        {
                            self.last_drag_send_at = Some(std::time::Instant::now());
                            for (p_idx, v) in &live_drag_updates {
                                self.deferred_drag_updates
                                    .retain(|&(s, p, _)| !(s == slot_idx && p == *p_idx));
                                self.send_fx_param(slot_idx, *p_idx, *v);
                            }
                        } else {
                            for (p_idx, v) in live_drag_updates {
                                if let Some(entry) = self
                                    .deferred_drag_updates
                                    .iter_mut()
                                    .find(|e| e.0 == slot_idx && e.1 == p_idx)
                                {
                                    entry.2 = v;
                                } else {
                                    self.deferred_drag_updates.push((slot_idx, p_idx, v));
                                }
                            }
                            ui.ctx()
                                .request_repaint_after(std::time::Duration::from_millis(45));
                        }
                    }
                    for (p_idx, v) in pending_updates {
                        self.deferred_drag_updates
                            .retain(|&(s, p, _)| !(s == slot_idx && p == p_idx));
                        self.send_fx_param(slot_idx, p_idx, v);
                    }
                }
                });
            });
    }

    fn arm_param_midi_learn(&mut self, block_slot: u8, param_idx: u8) {
        let map_idx = self
            .midi_cfg
            .cc_maps
            .iter()
            .position(|m| m.enabled && m.block_slot == block_slot && m.param_idx == param_idx)
            .or_else(|| self.midi_cfg.cc_maps.iter().position(|m| !m.enabled))
            .unwrap_or(0) as u8;
        if let Some(link) = self.link.as_mut() {
            match link.arm_midi_learn_param(map_idx, block_slot, param_idx) {
                Ok((learn, maps)) => {
                    self.midi_learn = learn;
                    self.midi_cfg.cc_maps = maps;
                    self.status_msg = format!(
                        "MIDI Learn armed (Map #{} -> param #{param_idx}): move a hardware MIDI CC knob...",
                        map_idx + 1
                    );
                }
                Err(e) => self.status_msg = format!("MIDI Learn failed: {e}"),
            }
        } else {
            self.midi_learn = MidiLearnState::ArmedParam {
                map_idx,
                block_slot,
                param_idx,
            };
        }
    }

    fn render_midi_learn_banner(&mut self, ui: &mut Ui, pal: Palette) {
        match self.midi_learn {
            MidiLearnState::Idle => {}
            MidiLearnState::ArmedStomp { slot } => {
                Frame::new()
                    .fill(pal.warn.linear_multiply(0.16))
                    .corner_radius(CornerRadius::same(6))
                    .stroke(Stroke::new(1.2_f32, pal.warn))
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "MIDI LEARN ARMED for Stomp #{}: Press an external MIDI CC switch (>=64) or Note On!",
                                    slot + 1
                                ))
                                .strong()
                                .color(pal.warn),
                            );
                            if ui.button("Cancel Learn").clicked() {
                                if let Some(link) = self.link.as_mut()
                                    && let Ok((learn, maps)) = link.cancel_midi_learn()
                                {
                                    self.midi_learn = learn;
                                    self.midi_cfg.cc_maps = maps;
                                } else {
                                    self.midi_learn = MidiLearnState::Idle;
                                }
                            }
                        });
                    });
            }
            MidiLearnState::ArmedParam {
                map_idx,
                block_slot,
                param_idx,
            } => {
                Frame::new()
                    .fill(pal.warn.linear_multiply(0.16))
                    .corner_radius(CornerRadius::same(6))
                    .stroke(Stroke::new(1.2_f32, pal.warn))
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let blk = match block_slot {
                                MidiCcParamMap::SLOT_GLOBAL_PARAM => "Global Param",
                                MidiCcParamMap::SLOT_LOOPER_LEVEL => "Looper Level",
                                MidiCcParamMap::SLOT_SCENE_SELECT => "Scene S1-S4",
                                MidiCcParamMap::SLOT_GLOBAL_VOL => "Global Vol",
                                MidiCcParamMap::SLOT_GLOBAL_INPUT => "Input Gain",
                                s => SLOT_SHORT_NAMES.get(s as usize).copied().unwrap_or("Block"),
                            };
                            ui.label(
                                RichText::new(format!(
                                    "MIDI LEARN ARMED for Map #{} ({blk} P#{param_idx}) — Move any hardware MIDI knob/slider!",
                                    map_idx + 1
                                ))
                                .strong()
                                .color(pal.warn),
                            );
                            if ui.button("Cancel Learn").clicked() {
                                if let Some(link) = self.link.as_mut()
                                    && let Ok((learn, maps)) = link.cancel_midi_learn()
                                {
                                    self.midi_learn = learn;
                                    self.midi_cfg.cc_maps = maps;
                                } else {
                                    self.midi_learn = MidiLearnState::Idle;
                                }
                            }
                        });
                    });
            }
            MidiLearnState::Captured {
                mode,
                ch,
                num,
                is_note,
                ..
            } => {
                Frame::new()
                    .fill(pal.ok.linear_multiply(0.15))
                    .corner_radius(CornerRadius::same(6))
                    .stroke(Stroke::new(1.0_f32, pal.ok))
                    .inner_margin(Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let what = if mode == 1 { "Stomp" } else { "Parameter" };
                            let kind = if is_note { "Note" } else { "CC" };
                            ui.label(
                                RichText::new(format!(
                                    "Captured {what}: Ch {ch} {kind} #{num}"
                                ))
                                .strong()
                                .color(pal.ok),
                            );
                            if ui.small_button("Dismiss").clicked() {
                                if let Some(link) = self.link.as_mut()
                                    && let Ok((learn, maps)) = link.cancel_midi_learn()
                                {
                                    self.midi_learn = learn;
                                    self.midi_cfg.cc_maps = maps;
                                } else {
                                    self.midi_learn = MidiLearnState::Idle;
                                }
                            }
                        });
                    });
            }
        }
    }

    fn render_quick_midi_test_strip(&mut self, ui: &mut Ui, pal: Palette) {
        let mut raw_to_send: Option<[u8; 3]> = None;
        let mut pc_to_send: Option<u8> = None;
        Frame::new()
            .fill(pal.card)
            .corner_radius(CornerRadius::same(6))
            .stroke(Stroke::new(1.0_f32, pal.border))
            .inner_margin(Margin::same(6))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Test MIDI TX:").small().strong().color(pal.muted));
                    let cur_slot = self.preset.slot.clamp(1, 99) as u8;
                    if ui.small_button("Prev PC").clicked() {
                        pc_to_send = Some(cur_slot.saturating_sub(2));
                    }
                    if ui.small_button("Next PC").clicked() {
                        pc_to_send = Some(cur_slot.min(98));
                    }
                    for (lbl, cc) in [
                        ("CC21 DST", 21u8),
                        ("CC24 DLY", 24),
                        ("CC26 Tap", 26),
                        ("CC27 Tuner", 27),
                    ] {
                        if ui.small_button(lbl).clicked() {
                            let ch0 = self.midi_test_ch.saturating_sub(1) & 0x0F;
                            raw_to_send = Some([0xB0 | ch0, cc, 127]);
                        }
                    }
                    ui.separator();
                    ui.label("Ch");
                    ui.add(egui::DragValue::new(&mut self.midi_test_ch).range(1..=16));
                    ui.label("CC");
                    ui.add(egui::DragValue::new(&mut self.midi_test_cc).range(0..=127));
                    ui.label("Val");
                    ui.add(egui::DragValue::new(&mut self.midi_test_val).range(0..=127));
                    if ui.small_button("Send CC").clicked() {
                        let ch0 = self.midi_test_ch.saturating_sub(1) & 0x0F;
                        raw_to_send =
                            Some([0xB0 | ch0, self.midi_test_cc & 0x7F, self.midi_test_val & 0x7F]);
                    }
                });
            });
        if let Some(pc) = pc_to_send
            && let Some(link) = self.link.as_mut()
        {
            let ch0 = self.midi_test_ch.saturating_sub(1) & 0x0F;
            match link.send_raw_midi(&[0xC0 | ch0, pc & 0x7F]) {
                Ok(()) => {
                    if let Ok(md) = link.get_midi_diag() {
                        self.midi_diag = md;
                    }
                    self.status_msg = format!("Sent MIDI PC {} -> P{:03}.", pc, pc + 1);
                }
                Err(e) => self.status_msg = format!("MIDI TX error: {e}"),
            }
        } else if let Some(msg) = raw_to_send
            && let Some(link) = self.link.as_mut()
        {
            match link.send_raw_midi(&msg) {
                Ok(()) => {
                    if let Ok(md) = link.get_midi_diag() {
                        self.midi_diag = md;
                    }
                    self.status_msg = format!(
                        "Sent MIDI {:02X} {:02X} {:02X}.",
                        msg[0], msg[1], msg[2]
                    );
                }
                Err(e) => self.status_msg = format!("MIDI TX error: {e}"),
            }
        }
    }

    fn draw_stomp_target_icon(
        &self,
        p: &egui::Painter,
        center: Pos2,
        size: f32,
        st: &StompAssign,
        col: Color32,
    ) {
        let kind = StompTargetKind::from_u8(st.targets[0].kind);
        let st_stroke = Stroke::new(1.4_f32, col);
        let r = size * 0.42;
        match kind {
            StompTargetKind::BlockBypass
            | StompTargetKind::MultiBlockBypass
            | StompTargetKind::AmpMixAB
            | StompTargetKind::AmpModeSwitch
            | StompTargetKind::SlotABSwap => {
                let s = (st.targets[0].slot as usize).min(11);
                let eid = self.preset.modules[s].effect_id;
                draw_block_icon(
                    p,
                    center,
                    size,
                    eid,
                    s,
                    col,
                    opengp150_core::is_effect_empty(eid),
                    false,
                );
            }
            StompTargetKind::TapTempo => {
                p.circle_stroke(center, r, st_stroke);
                p.line_segment([center, Pos2::new(center.x, center.y - r * 0.65)], st_stroke);
                p.line_segment([center, Pos2::new(center.x + r * 0.5, center.y + r * 0.25)], st_stroke);
            }
            StompTargetKind::Tuner => {
                p.circle_stroke(Pos2::new(center.x, center.y + r * 0.1), r * 0.85, st_stroke);
                p.line_segment(
                    [Pos2::new(center.x, center.y + r * 0.1), Pos2::new(center.x + r * 0.45, center.y - r * 0.7)],
                    st_stroke,
                );
            }
            StompTargetKind::DrumToggle => {
                p.rect_stroke(
                    Rect::from_center_size(center, Vec2::new(r * 1.6, r * 1.2)),
                    2.0,
                    st_stroke,
                    egui::StrokeKind::Inside,
                );
                p.line_segment(
                    [Pos2::new(center.x - r * 0.7, center.y), Pos2::new(center.x + r * 0.7, center.y)],
                    st_stroke,
                );
            }
            _ => {
                p.circle_stroke(center, r * 0.75, st_stroke);
                p.circle_filled(center, r * 0.28, col);
            }
        }
    }

    fn stomp_tile_color(&self, st: &StompAssign, pal: Palette) -> Color32 {
        match st.led_color {
            1 => pal.danger,
            2 => pal.ok,
            3 => pal.warn,
            4 => pal.accent,
            5 => pal.amp_mix,
            6 => pal.accent.linear_multiply(0.85).gamma_multiply(1.12),
            7 => pal.text,
            _ => match StompTargetKind::from_u8(st.targets[0].kind) {
                StompTargetKind::BlockBypass
                | StompTargetKind::AmpMixAB
                | StompTargetKind::AmpModeSwitch => {
                    let s = (st.targets[0].slot as usize).min(11);
                    block_color(self.preset.modules[s].effect_id, s)
                }
                StompTargetKind::TapTempo | StompTargetKind::DrumToggle => pal.ok,
                StompTargetKind::Tuner => pal.warn,
                _ => pal.accent,
            },
        }
    }

    fn start_bt_bridge_scan(&mut self) {
        if self.bt_bridge_scan_rx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.bt_bridge_scan_rx = Some(rx);
        self.status_msg = "Scanning external BT MIDI foot controllers (03B80E5A)...".to_string();
        std::thread::spawn(move || {
            let _ = tx.send(scan_ble_controllers(std::time::Duration::from_millis(2400)));
        });
    }

    fn connect_bt_bridge(&mut self) {
        if self.bt_bridge_connect_rx.is_some() {
            return;
        }
        self.bt_bridge = None;
        self.bt_bridge_msg_rx = None;
        let filter = self.bt_bridge_selected.clone();
        let (tx, rx) = mpsc::channel();
        self.bt_bridge_connect_rx = Some(rx);
        self.status_msg = "Connecting BT MIDI Controller Bridge...".to_string();
        std::thread::spawn(move || {
            let (msg_tx, msg_rx) = mpsc::channel();
            let res = BleMidiBridge::connect(filter.as_deref(), msg_tx).map(|b| (b, msg_rx));
            let _ = tx.send(res);
        });
    }

    fn render_bt_bridge_controls(&mut self, ui: &mut Ui, pal: Palette) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("BT MIDI Bridge:").small().strong().color(pal.muted));
            let scanning = self.bt_bridge_scan_rx.is_some();
            if ui
                .add_enabled(!scanning, egui::Button::new(if scanning { "Scanning..." } else { "Scan Pedals" }).small())
                .clicked()
            {
                self.start_bt_bridge_scan();
            }
            if !self.bt_bridge_devices.is_empty() {
                let sel_lbl = self
                    .bt_bridge_selected
                    .clone()
                    .unwrap_or_else(|| "Select Controller".to_string());
                egui::ComboBox::from_id_salt("bt_bridge_sel")
                    .width(145.0)
                    .selected_text(truncate_label(&sel_lbl, 20))
                    .show_ui(ui, |ui| {
                        for d in &self.bt_bridge_devices {
                            ui.selectable_value(&mut self.bt_bridge_selected, Some(d.name.clone()), &d.name);
                        }
                    });
            }
            if let Some(br) = self.bt_bridge.as_ref() {
                ui.label(
                    RichText::new(format!("{} (Fwd {})", truncate_label(&br.device_name, 14), self.bt_bridge_fwd_count))
                        .small()
                        .strong()
                        .color(pal.ok),
                );
                if ui.small_button("Disconnect").clicked() {
                    self.bt_bridge = None;
                    self.bt_bridge_msg_rx = None;
                }
            } else if ui
                .add_enabled(
                    self.bt_bridge_connect_rx.is_none(),
                    egui::Button::new("Connect Controller").small(),
                )
                .clicked()
            {
                self.connect_bt_bridge();
            }
        });
    }

    fn push_stomp_update(&mut self, idx: usize, st: StompAssign) {
        self.midi_cfg.stomps[idx] = st;
        self.preset_dirty = true;
        if let Some(link) = self.link.as_mut()
            && let Ok((fm, stomps)) = link.set_stomp_slot(idx, &st)
        {
            self.global.footswitch_mode = fm;
            self.midi_cfg.stomps = stomps;
        }
    }

    fn sync_all_stomps_to_hw(&mut self) {
        if let Some(link) = self.link.as_mut() {
            for (i, st) in self.midi_cfg.stomps.iter().enumerate() {
                if let Ok((fm, _)) = link.set_stomp_slot(i, st) {
                    self.global.footswitch_mode = fm;
                }
            }
        }
    }

    fn slot_display_name(&self, slot: usize) -> String {
        let s = slot.min(11);
        let eids: [u32; opengp150_core::BLOCK_COUNT] =
            std::array::from_fn(|i| self.preset.modules[i].effect_id);
        let (buf, len) = opengp150_core::slot_display_label(&eids, s);
        std::str::from_utf8(&buf[..len])
            .unwrap_or(SLOT_SHORT_NAMES.get(s).copied().unwrap_or("BLK"))
            .to_string()
    }

    fn slot_glyph(&self, slot: usize) -> (&'static str, String) {
        let eid = self.preset.modules[slot].effect_id;
        if opengp150_core::is_amp_mix_effect(eid, slot) {
            return ("MIX", self.slot_display_name(slot));
        }
        let cat = if opengp150_core::is_effect_empty(eid) {
            slot
        } else {
            effect_category_from_id(eid, slot)
        };
        let glyph = match cat {
            0 => "PRE",
            1 => "WAH",
            2 => "DST",
            3 => "NAM",
            4 => "AMP",
            5 => "NR",
            6 => "CAB",
            7 => "EQ",
            8 => "MOD",
            9 => "DLY",
            10 => "RVB",
            11 => "VOL",
            _ => "MIX",
        };
        let lbl = format!("#{} {}", slot + 1, self.slot_display_name(slot));
        (glyph, lbl)
    }

    fn stomp_target_summary(&self, st: &StompAssign) -> String {
        if !st.enabled {
            return "Disabled".to_string();
        }
        let mut parts = Vec::new();
        for (ti, t) in st.targets.iter().enumerate() {
            let k = StompTargetKind::from_u8(t.kind);
            if k == StompTargetKind::None {
                continue;
            }
            let s = match k {
                StompTargetKind::BlockBypass => format!(
                    "{}{}",
                    self.slot_display_name(t.slot as usize),
                    if t.invert { " (Inv)" } else { "" }
                ),
                StompTargetKind::MultiBlockBypass => {
                    let mask = if ti == 0 && st.block_mask != 0 {
                        st.block_mask
                    } else {
                        1u16 << (t.slot as usize).min(11)
                    };
                    let mut names = Vec::new();
                    for s_i in 0..12 {
                        if ((mask >> s_i) & 1) != 0 {
                            names.push(self.slot_display_name(s_i));
                        }
                    }
                    if names.is_empty() {
                        "Multi-Block".to_string()
                    } else {
                        names.join(" · ")
                    }
                }
                StompTargetKind::SlotABSwap => format!(
                    "{} <-> {}",
                    self.slot_display_name(t.slot as usize),
                    self.slot_display_name(t.param as usize)
                ),
                StompTargetKind::AmpMixAB => "Amp Mix A/B".to_string(),
                StompTargetKind::AmpModeSwitch => {
                    format!("{} Mode", self.slot_display_name(t.slot as usize))
                }
                StompTargetKind::SceneSelect => format!("S{}", (t.param % 4) + 1),
                _ => k.label().to_string(),
            };
            parts.push(s);
        }
        if parts.is_empty() {
            "No Targets".to_string()
        } else {
            parts.join(" + ")
        }
    }

    fn render_stomps_view(&mut self, ui: &mut Ui, pal: Palette) {
        Frame::new()
            .fill(pal.bg)
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::same(14))
            .stroke(Stroke::new(1.0_f32, pal.border))
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("STOMP / MIDI CONTROLLER DECK")
                            .strong()
                            .size(14.0)
                            .color(pal.text),
                    );
                    ui.add_space(10.0);
                    for (vis, lbl) in [(true, "Visual"), (false, "List")] {
                        if ui.selectable_label(self.midi_view_visual == vis, lbl).clicked() {
                            self.midi_view_visual = vis;
                        }
                    }
                    ui.separator();
                    let mut mode_req = None;
                    for (mode_id, mode_lbl) in [
                        (0u8, "Patch"),
                        (1u8, "Stomp"),
                        (2u8, "Scenes"),
                        (3u8, "Hybrid"),
                        (4u8, "Setlist"),
                    ] {
                        if ui
                            .selectable_label(self.global.footswitch_mode == mode_id, mode_lbl)
                            .clicked()
                        {
                            mode_req = Some(mode_id);
                        }
                    }
                    if let Some(m) = mode_req {
                        self.global.footswitch_mode = m;
                        if let Some(link) = self.link.as_mut() {
                            if let Ok((fm, stomps)) = link.set_footswitch_mode(m) {
                                self.global.footswitch_mode = fm;
                                self.midi_cfg.stomps = stomps;
                            }
                            let _ = link.set_global(&self.global);
                        }
                    }
                    ui.separator();
                    if ui
                        .button("Quick Setup: 4-Switch MIDI (A-D)")
                        .on_hover_text("SW A=Tuner CC20, SW B=Tap CC21, SW C=AMP<->NAM CC22, SW D=DLY+RVB CC23 (TRS+USB+BT)")
                        .clicked()
                    {
                        self.midi_cfg.apply_four_switch_template();
                        self.selected_stomp_idx = 2;
                        self.preset_dirty = true;
                        self.sync_all_stomps_to_hw();
                        self.status_msg = "Applied 4-Switch MIDI (A-D) quick template.".to_string();
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let bpm_txt = if self.midi_diag.clock_locked {
                            format!("CLK: {} BPM", self.midi_diag.clock_bpm)
                        } else {
                            "CLK: --".to_string()
                        };
                        ui.label(
                            RichText::new(bpm_txt)
                                .small()
                                .color(if self.midi_diag.clock_locked { pal.ok } else { pal.muted }),
                        );
                        ui.add_space(8.0);
                        let flash = self
                            .midi_rx_flash_until
                            .is_some_and(|u| std::time::Instant::now() < u);
                        let rx_dot_col = if flash { pal.accent } else { pal.empty };
                        let (dot_r, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                        ui.painter().circle_filled(dot_r.center(), 4.5, rx_dot_col);
                        let src_lbl = match self.global.midi_in_source {
                            0 => "TRS",
                            1 => "USB",
                            2 => "BT",
                            _ => "TRS+USB+BT",
                        };
                        let last_evt = if self.midi_diag.last_status != 0 {
                            let tr = match self.midi_diag.last_transport {
                                1 => "BT",
                                2 => "TRS",
                                _ => "USB",
                            };
                            format!("{src_lbl} · Last {tr} {:02X} #{:02}", self.midi_diag.last_status, self.midi_diag.last_d1)
                        } else {
                            src_lbl.to_string()
                        };
                        ui.label(RichText::new(last_evt).small().color(if flash { pal.text } else { pal.muted }));
                    });
                });
                ui.add_space(4.0);
                self.render_bt_bridge_controls(ui, pal);
                ui.add_space(4.0);
                self.render_midi_learn_banner(ui, pal);
                ui.add_space(4.0);
                self.render_quick_midi_test_strip(ui, pal);
                ui.add_space(6.0);

                if self.midi_view_visual {
                    self.render_visual_midi_workspace(ui, pal);
                } else {
                    self.render_list_stomps_workspace(ui, pal);
                }
            });
    }

    fn render_visual_midi_workspace(&mut self, ui: &mut Ui, pal: Palette) {
        let avail_w = ui.available_width().max(300.0);
        let side_by_side = avail_w >= 860.0;
        let s_idx = self.selected_stomp_idx.min(STOMP_SLOT_COUNT - 1);

        let switch_label = |idx: usize| -> &'static str {
            match idx {
                0 => "FS A",
                1 => "FS B",
                2 => "SW A",
                3 => "SW B",
                4 => "SW C",
                5 => "SW D",
                6 => "M7",
                7 => "M8",
                8 => "M9",
                9 => "M10",
                10 => "M11",
                _ => "M12",
            }
        };

        let render_left_panel = |this: &mut Self, ui: &mut Ui| {
            // 1. Hardware GP-150 (FS A / FS B) + External Switch Strip (SW A..D + M7..M12)
            Frame::new()
                .fill(pal.card)
                .corner_radius(CornerRadius::same(8))
                .stroke(Stroke::new(1.0_f32, pal.border))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.label(RichText::new("GP-150 HARDWARE + EXTERNAL MIDI FOOTSWITCHES").small().strong().color(pal.accent));
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        for idx in 0..STOMP_SLOT_COUNT {
                            let st = this.midi_cfg.stomps[idx];
                            let active = st.enabled && ((this.midi_diag.stomp_active_mask >> idx) & 1) != 0;
                            let sel = this.selected_stomp_idx == idx;
                            let led_col = this.stomp_tile_color(&st, pal);
                            let card_w = if idx < 2 { 114.0 } else { 98.0 };
                            let (rect, resp) = ui.allocate_exact_size(Vec2::new(card_w, 72.0), Sense::click());
                            let fill = if sel {
                                mix_color32(pal.card, led_col, 0.22)
                            } else if active {
                                mix_color32(pal.card, led_col, 0.28)
                            } else {
                                pal.bg
                            };
                            let tile_fg = if active || sel {
                                wcag_contrast_fg(fill)
                            } else {
                                pal.text
                            };
                            let tile_muted = mix_color32(fill, tile_fg, 0.72);
                            let stroke_col = if sel {
                                pal.accent
                            } else if active {
                                led_col
                            } else {
                                pal.border
                            };
                            ui.painter().rect(rect, CornerRadius::same(7), fill, Stroke::new(if sel { 2.0_f32 } else { 1.0_f32 }, stroke_col), egui::StrokeKind::Inside);

                            // LED ring indicator
                            let led_center = Pos2::new(rect.left() + 14.0, rect.top() + 15.0);
                            if st.enabled && active {
                                ui.painter().circle_filled(led_center, 5.5, led_col);
                                ui.painter().circle_stroke(led_center, 5.5, Stroke::new(1.0_f32, tile_fg.gamma_multiply(0.45)));
                            } else {
                                ui.painter().circle_stroke(led_center, 5.0, Stroke::new(1.5_f32, if st.enabled { led_col } else { pal.empty }));
                            }
                            ui.painter().text(
                                Pos2::new(rect.left() + 24.0, rect.top() + 9.0),
                                Align2::LEFT_TOP,
                                switch_label(idx),
                                egui::FontId::proportional(12.5),
                                if idx < 2 && !active && !sel { pal.warn } else { tile_fg },
                            );
                            let trig_badge = if st.trigger_kind == 0 && idx < 2 {
                                "HW FS".to_string()
                            } else if st.trigger_kind == 2 {
                                format!("N#{}", st.trigger_num)
                            } else if idx == 2 || idx == 3 {
                                format!("CC#{}·TRS", st.trigger_num)
                            } else {
                                format!("CC#{}", st.trigger_num)
                            };
                            ui.painter().text(
                                Pos2::new(rect.left() + 8.0, rect.top() + 28.0),
                                Align2::LEFT_TOP,
                                trig_badge,
                                egui::FontId::proportional(10.5),
                                tile_muted,
                            );
                            let pill = truncate_label(&this.stomp_target_summary(&st), 14);
                            this.draw_stomp_target_icon(
                                ui.painter(),
                                Pos2::new(rect.right() - 16.0, rect.top() + 20.0),
                                18.0,
                                &st,
                                if st.enabled && active { tile_fg } else if st.enabled { pal.muted } else { pal.empty },
                            );
                            ui.painter().text(
                                Pos2::new(rect.left() + 8.0, rect.top() + 47.0),
                                Align2::LEFT_TOP,
                                pill,
                                egui::FontId::proportional(11.0),
                                if st.enabled { tile_fg } else { pal.empty },
                            );
                            if resp.clicked() {
                                this.selected_stomp_idx = idx;
                                let k = StompTargetKind::from_u8(st.targets[0].kind);
                                this.visual_action_cat = match k {
                                    StompTargetKind::BlockBypass | StompTargetKind::MultiBlockBypass | StompTargetKind::AmpModeSwitch => 0,
                                    StompTargetKind::SlotABSwap | StompTargetKind::AmpMixAB => 1,
                                    _ if k != StompTargetKind::None => 2,
                                    _ => this.visual_action_cat,
                                };
                            }
                        }
                    });
                });

            ui.add_space(8.0);

            // 2. Selected Switch Controls + One-Tap MIDI Learn + Trigger Mode Bar
            let mut st = this.midi_cfg.stomps[s_idx];
            let orig = st;
            let mut arm_learn = false;
            let mut test_trig = false;
            Frame::new()
                .fill(pal.card)
                .corner_radius(CornerRadius::same(8))
                .stroke(Stroke::new(1.0_f32, pal.border))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!("{} (Slot #{})", switch_label(s_idx), s_idx + 1))
                                .strong()
                                .size(13.0)
                                .color(pal.accent),
                        );
                        ui.checkbox(&mut st.enabled, "Enabled");
                        if ui.button("MIDI Learn").on_hover_text("Press any TRS, USB, or BT MIDI switch to bind").clicked() {
                            arm_learn = true;
                        }
                        if ui.add_enabled(st.enabled, egui::Button::new("Test Fire")).clicked() {
                            test_trig = true;
                        }
                    });
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Trigger:");
                        egui::ComboBox::from_id_salt(("vis_trig", s_idx))
                            .selected_text(match st.trigger_kind {
                                0 => "HW Footswitch",
                                2 => "MIDI Note",
                                _ => "MIDI CC",
                            })
                            .show_ui(ui, |ui| {
                                if s_idx < 2 {
                                    ui.selectable_value(&mut st.trigger_kind, 0, "HW Footswitch");
                                }
                                ui.selectable_value(&mut st.trigger_kind, 1, "MIDI CC");
                                ui.selectable_value(&mut st.trigger_kind, 2, "MIDI Note");
                            });
                        if st.trigger_kind != 0 {
                            ui.label("CC/Note #:");
                            ui.add(egui::DragValue::new(&mut st.trigger_num).range(0..=127));
                            ui.label("Ch (0=Omni):");
                            ui.add(egui::DragValue::new(&mut st.midi_ch).range(0..=16));
                        } else if s_idx == 2 || s_idx == 3 {
                            ui.label(RichText::new("Also accepts Ext TRS FS").small().color(pal.muted));
                        }
                    });
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Trigger Mode:").small().strong().color(pal.muted));
                        for (b_id, b_lbl) in [
                            (0u8, "Toggle on Press"),
                            (2u8, "Follow CC (0/127)"),
                            (1u8, "Momentary"),
                        ] {
                            if ui.selectable_label(st.behavior == b_id, b_lbl).clicked() {
                                st.behavior = b_id;
                            }
                        }
                    });
                });

            if st != orig {
                this.push_stomp_update(s_idx, st);
            }
            if arm_learn {
                if let Some(link) = this.link.as_mut() {
                    if let Ok((learn, maps)) = link.arm_midi_learn_stomp(s_idx as u8) {
                        this.midi_learn = learn;
                        this.midi_cfg.cc_maps = maps;
                    }
                } else {
                    this.midi_learn = MidiLearnState::ArmedStomp { slot: s_idx as u8 };
                }
            }
            if test_trig {
                if let Some(link) = this.link.as_mut() {
                    if let Ok((fm, stomps)) = link.trigger_stomp(s_idx, true) {
                        this.global.footswitch_mode = fm;
                        this.midi_cfg.stomps = stomps;
                        if let Ok(md) = link.get_midi_diag() {
                            this.midi_diag = md;
                        }
                        if let Ok(p) = link.read_preset(None) {
                            this.preset = p;
                        }
                    }
                } else {
                    this.midi_diag.stomp_active_mask ^= 1u16 << s_idx;
                }
            }
        };

        let render_right_panel = |this: &mut Self, ui: &mut Ui| {
            Frame::new()
                .fill(pal.card)
                .corner_radius(CornerRadius::same(8))
                .stroke(Stroke::new(1.0_f32, pal.border))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (cat_id, cat_lbl) in [
                            (0u8, "FX Multi-Toggle"),
                            (1u8, "A/B Swap"),
                            (2u8, "System"),
                            (3u8, "Param CC"),
                        ] {
                            if ui.selectable_label(this.visual_action_cat == cat_id, cat_lbl).clicked() {
                                this.visual_action_cat = cat_id;
                            }
                        }
                    });
                    ui.add_space(8.0);

                    let mut st = this.midi_cfg.stomps[s_idx];
                    let orig = st;
                    match this.visual_action_cat {
                        0 | 1 => {
                            let is_ab = this.visual_action_cat == 1;
                            if is_ab {
                                let sa = (st.targets[0].slot as usize).min(11);
                                let sb = (st.targets[0].param as usize).min(11);
                                let (_, na) = this.slot_glyph(sa);
                                let (_, nb) = this.slot_glyph(sb);
                                ui.horizontal_wrapped(|ui| {
                                    if ui.selectable_label(!this.visual_ab_pick_b, format!("Source A: {na} (Slot #{})", sa + 1)).clicked() {
                                        this.visual_ab_pick_b = false;
                                    }
                                    ui.label(RichText::new("  <->  ").strong().color(pal.accent));
                                    if ui.selectable_label(this.visual_ab_pick_b, format!("Source B: {nb} (Slot #{})", sb + 1)).clicked() {
                                        this.visual_ab_pick_b = true;
                                    }
                                });
                                ui.label(RichText::new("Tap a module below to assign the active side of the exclusive A/B swap (click-free 5 ms ramp):").small().color(pal.muted));
                            } else {
                                ui.label(RichText::new("Tap FX modules to toggle multiple slots at once (e.g. DLY + RVB or PRE + DLY + RVB):").small().color(pal.muted));
                            }
                            ui.add_space(6.0);

                            // 2x6 Visual FX Module Icon Grid
                            let cur_mask = if st.block_mask != 0 {
                                st.block_mask
                            } else if st.targets[0].kind == StompTargetKind::BlockBypass as u8
                                || st.targets[0].kind == StompTargetKind::MultiBlockBypass as u8
                            {
                                1u16 << (st.targets[0].slot as usize).min(11)
                            } else {
                                0
                            };
                            let sa = (st.targets[0].slot as usize).min(11);
                            let sb = (st.targets[0].param as usize).min(11);

                            let grid_w = ui.available_width().max(260.0);
                            let cols = if grid_w >= 480.0 { 6 } else if grid_w >= 320.0 { 4 } else { 3 };
                            let tile_w = ((grid_w - (cols as f32 - 1.0) * 6.0) / cols as f32).clamp(64.0, 120.0);
                            for row in (0..12usize).collect::<Vec<_>>().chunks(cols) {
                                ui.horizontal(|ui| {
                                    for &slot in row {
                                        let eid = this.preset.modules[slot].effect_id;
                                        let cat_col = block_color(eid, slot);
                                        let (glyph, sname) = this.slot_glyph(slot);
                                        let selected = if is_ab {
                                            (st.targets[0].kind == StompTargetKind::SlotABSwap as u8) && (slot == sa || slot == sb)
                                        } else {
                                            ((cur_mask >> slot) & 1) != 0
                                        };
                                        let badge = if is_ab {
                                            if st.targets[0].kind == StompTargetKind::SlotABSwap as u8 && slot == sa {
                                                Some("A")
                                            } else if st.targets[0].kind == StompTargetKind::SlotABSwap as u8 && slot == sb {
                                                Some("B")
                                            } else {
                                                None
                                            }
                                        } else if selected {
                                            Some("✓")
                                        } else {
                                            None
                                        };
                                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(tile_w, 54.0), Sense::click());
                                        let cyan = pal.accent;
                                        let fill = if selected { mix_color32(pal.bg, cat_col, 0.24) } else { pal.bg };
                                        let t_fg = if selected { wcag_contrast_fg(fill) } else { pal.text };
                                        let t_muted = if selected { mix_color32(fill, t_fg, 0.72) } else { pal.muted };
                                        let bcol = if selected { cyan } else { pal.border };
                                        ui.painter().rect(rect, CornerRadius::same(6), fill, Stroke::new(if selected { 1.8_f32 } else { 1.0_f32 }, bcol), egui::StrokeKind::Inside);
                                        // Top category accent bar
                                        let accent_bar = Rect::from_min_max(rect.min + Vec2::new(4.0, 3.0), Pos2::new(rect.right() - 4.0, rect.top() + 6.0));
                                        ui.painter().rect_filled(accent_bar, CornerRadius::same(2), cat_col);
                                        // Module glyph & slot label
                                        ui.painter().text(
                                            Pos2::new(rect.left() + 8.0, rect.top() + 14.0),
                                            Align2::LEFT_TOP,
                                            glyph,
                                            egui::FontId::proportional(13.5),
                                            t_fg,
                                        );
                                        ui.painter().text(
                                            Pos2::new(rect.left() + 8.0, rect.top() + 33.0),
                                            Align2::LEFT_TOP,
                                            truncate_label(&sname, 10),
                                            egui::FontId::proportional(10.5),
                                            t_muted,
                                        );
                                        if let Some(b_txt) = badge {
                                            let b_rect = Rect::from_min_size(Pos2::new(rect.right() - 20.0, rect.top() + 8.0), Vec2::splat(15.0));
                                            ui.painter().rect_filled(b_rect, CornerRadius::same(4), cyan);
                                            ui.painter().text(
                                                b_rect.center(),
                                                Align2::CENTER_CENTER,
                                                b_txt,
                                                egui::FontId::proportional(10.5),
                                                wcag_contrast_fg(cyan),
                                            );
                                        }
                                        if resp.clicked() {
                                            st.enabled = true;
                                            if is_ab {
                                                let cur_a = if st.targets[0].kind == StompTargetKind::SlotABSwap as u8 { sa } else { 4 };
                                                let cur_b = if st.targets[0].kind == StompTargetKind::SlotABSwap as u8 { sb } else { 3 };
                                                let (na, nb) = if !this.visual_ab_pick_b { (slot, cur_b) } else { (cur_a, slot) };
                                                st.block_mask = 0;
                                                st.targets[0] = StompTarget {
                                                    kind: StompTargetKind::SlotABSwap as u8,
                                                    slot: na as u8,
                                                    param: nb as u8,
                                                    invert: st.targets[0].invert,
                                                };
                                                this.visual_ab_pick_b = !this.visual_ab_pick_b;
                                            } else {
                                                let next_mask = (cur_mask ^ (1u16 << slot)) & 0x0FFF;
                                                st.block_mask = next_mask;
                                                let first_slot = (0..12u8).find(|&i| ((next_mask >> i) & 1) != 0).unwrap_or(slot as u8);
                                                st.targets[0] = if next_mask == 0 {
                                                    StompTarget::empty()
                                                } else {
                                                    StompTarget {
                                                        kind: StompTargetKind::MultiBlockBypass as u8,
                                                        slot: first_slot,
                                                        param: 0,
                                                        invert: st.targets[0].invert,
                                                    }
                                                };
                                            }
                                        }
                                    }
                                });
                                ui.add_space(4.0);
                            }
                        }
                        2 => {
                            ui.label(RichText::new("Tap any System Action to bind directly to the selected switch:").small().color(pal.muted));
                            ui.add_space(6.0);
                            let sys_actions: [(&str, u8, u8); 12] = [
                                ("Tuner Toggle", StompTargetKind::Tuner as u8, 0),
                                ("Tap Tempo", StompTargetKind::TapTempo as u8, 0),
                                ("Scene S1", StompTargetKind::SceneSelect as u8, 0),
                                ("Scene S2", StompTargetKind::SceneSelect as u8, 1),
                                ("Scene S3", StompTargetKind::SceneSelect as u8, 2),
                                ("Scene S4", StompTargetKind::SceneSelect as u8, 3),
                                ("Preset -", StompTargetKind::PresetDown as u8, 0),
                                ("Preset +", StompTargetKind::PresetUp as u8, 0),
                                ("Looper Rec/Play", StompTargetKind::LooperRecPlay as u8, 0),
                                ("Looper Stop", StompTargetKind::LooperStop as u8, 0),
                                ("Looper Clear", StompTargetKind::LooperUndoClear as u8, 0),
                                ("Drum On/Off", StompTargetKind::DrumToggle as u8, 0),
                            ];
                            ui.horizontal_wrapped(|ui| {
                                for (lbl, kind, param) in sys_actions {
                                    let active = st.targets[0].kind == kind && (kind != StompTargetKind::SceneSelect as u8 || st.targets[0].param == param);
                                    if ui.selectable_label(active, lbl).clicked() {
                                        st.enabled = true;
                                        st.block_mask = 0;
                                        st.targets[0] = StompTarget { kind, slot: 8, param, invert: false };
                                    }
                                }
                            });
                        }
                        _ => {
                            let m_idx = this.visual_cc_map_idx.min(MIDI_CC_MAP_COUNT - 1);
                            ui.horizontal_wrapped(|ui| {
                                ui.label("CC Map Slot:");
                                for i in 0..MIDI_CC_MAP_COUNT {
                                    if ui.selectable_label(m_idx == i, format!("#{}", i + 1)).clicked() {
                                        this.visual_cc_map_idx = i;
                                    }
                                }
                            });
                            let mut m = this.midi_cfg.cc_maps[m_idx];
                            let m_orig = m;
                            let mut arm_p = false;
                            ui.horizontal_wrapped(|ui| {
                                ui.checkbox(&mut m.enabled, "Enabled");
                                ui.label("CC#:");
                                ui.add(egui::DragValue::new(&mut m.cc_num).range(0..=127));
                                ui.label("Ch (0=Omni):");
                                ui.add(egui::DragValue::new(&mut m.midi_ch).range(0..=16));
                                ui.label("Block:");
                                let vis_cc_lbls: [String; 12] = std::array::from_fn(|si| this.slot_display_name(si));
                                egui::ComboBox::from_id_salt(("vis_cc_blk", m_idx))
                                    .selected_text(vis_cc_lbls.get(m.block_slot as usize).map(|s| s.as_str()).unwrap_or("Global"))
                                    .show_ui(ui, |ui| {
                                        for (si, sn) in vis_cc_lbls.iter().enumerate() {
                                            ui.selectable_value(&mut m.block_slot, si as u8, sn.as_str());
                                        }
                                        ui.selectable_value(&mut m.block_slot, MidiCcParamMap::SLOT_GLOBAL_VOL, "Master Vol");
                                        ui.selectable_value(&mut m.block_slot, MidiCcParamMap::SLOT_GLOBAL_INPUT, "Input Gain");
                                    });
                                ui.label("Param#:");
                                ui.add(egui::DragValue::new(&mut m.param_idx).range(0..=17));
                                if ui.button("Learn Knob").clicked() {
                                    arm_p = true;
                                }
                            });
                            if m != m_orig {
                                this.midi_cfg.cc_maps[m_idx] = m;
                                this.preset_dirty = true;
                                if let Some(link) = this.link.as_mut()
                                    && let Ok((learn, maps)) = link.set_cc_map(m_idx, &m)
                                {
                                    this.midi_learn = learn;
                                    this.midi_cfg.cc_maps = maps;
                                }
                            }
                            if arm_p {
                                if let Some(link) = this.link.as_mut()
                                    && let Ok((learn, maps)) = link.arm_midi_learn_param(m_idx as u8, m.block_slot, m.param_idx)
                                {
                                    this.midi_learn = learn;
                                    this.midi_cfg.cc_maps = maps;
                                } else {
                                    this.midi_learn = MidiLearnState::ArmedParam {
                                        map_idx: m_idx as u8,
                                        block_slot: m.block_slot,
                                        param_idx: m.param_idx,
                                    };
                                }
                            }
                        }
                    }

                    if st != orig {
                        this.push_stomp_update(s_idx, st);
                    }
                });
        };

        egui::ScrollArea::vertical().id_salt("visual_stomp_scroll").show(ui, |ui| {
            if side_by_side {
                ui.columns(2, |cols| {
                    render_left_panel(self, &mut cols[0]);
                    render_right_panel(self, &mut cols[1]);
                });
            } else {
                render_left_panel(self, ui);
                ui.add_space(8.0);
                render_right_panel(self, ui);
            }
        });
    }

    fn render_list_stomps_workspace(&mut self, ui: &mut Ui, pal: Palette) {
                // Responsive Studio Grid stomp tile grid (4 / 3 / 2 columns, zero right-edge clip or overlap)
                let avail_w = ui.available_width().max(300.0);
                let (cols, card_w) = compute_stomp_grid_layout(avail_w);
                let tile_h = 104.0_f32;
                let mut trigger_idx: Option<usize> = None;

                for chunk in (0..STOMP_SLOT_COUNT).collect::<Vec<_>>().chunks(cols) {
                    let (row_rect, _) =
                        ui.allocate_exact_size(Vec2::new(avail_w, tile_h), Sense::hover());
                    let cell_rects =
                        compute_param_row_rects(row_rect, chunk.len(), cols, card_w, 10.0);
                    for (&idx, cell_rect) in chunk.iter().zip(cell_rects.iter()) {
                        let st = self.midi_cfg.stomps[idx];
                        let active = st.enabled && ((self.midi_diag.stomp_active_mask >> idx) & 1) != 0;
                        let selected = self.selected_stomp_idx == idx;
                        let led_col = self.stomp_tile_color(&st, pal);
                        let bar_col = if !st.enabled {
                            pal.empty
                        } else if active {
                            led_col
                        } else {
                            led_col.linear_multiply(0.32)
                        };
                        let border_col = if selected {
                            pal.text
                        } else if active {
                            led_col
                        } else {
                            pal.border
                        };

                        ui.scope_builder(
                            egui::UiBuilder::new()
                                .max_rect(*cell_rect)
                                .layout(egui::Layout::top_down(egui::Align::Min)),
                            |ui| {
                                let resp = Frame::new()
                                    .fill(if active { pal.card } else { pal.canvas })
                                    .corner_radius(CornerRadius::same(8))
                                    .stroke(Stroke::new(if selected { 2.0_f32 } else { 1.1_f32 }, border_col))
                                    .inner_margin(Margin::same(8))
                                    .show(ui, |ui| {
                                        let inner_w = (cell_rect.width() - 16.0).max(80.0);
                                        ui.set_width(inner_w);
                                        ui.set_min_height((tile_h - 16.0).max(76.0));
                                        let (bar_r, _) = ui.allocate_exact_size(
                                            Vec2::new(inner_w, 5.0),
                                            Sense::hover(),
                                        );
                                        ui.painter_at(bar_r).rect_filled(bar_r, 3.0, bar_col);
                                        ui.add_space(4.0);
                                        ui.horizontal(|ui| {
                                            ui.set_width(inner_w);
                                            let slot_tag = match idx {
                                                0 => "FS A".to_string(),
                                                1 => "FS B".to_string(),
                                                n => format!("MIDI M{:02}", n + 1),
                                            };
                                            ui.label(
                                                RichText::new(slot_tag)
                                                    .strong()
                                                    .color(if selected { pal.accent } else { pal.warn }),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    let status_txt = if !st.enabled {
                                                        "OFF"
                                                    } else if active {
                                                        "ON"
                                                    } else {
                                                        "BYP"
                                                    };
                                                    let sw_btn = egui::Button::new(
                                                        RichText::new(status_txt)
                                                            .small()
                                                            .strong()
                                                            .color(if active { wcag_contrast_fg(led_col) } else { pal.muted }),
                                                    )
                                                    .fill(if active { led_col } else { pal.card_alt });
                                                    if ui
                                                        .add_enabled(st.enabled, sw_btn.min_size(Vec2::new(46.0, 22.0)))
                                                        .clicked()
                                                    {
                                                        trigger_idx = Some(idx);
                                                    }
                                                },
                                            );
                                        });
                                        ui.add_space(2.0);
                                        ui.horizontal(|ui| {
                                            let (ic_r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                                            self.draw_stomp_target_icon(
                                                ui.painter(),
                                                ic_r.center(),
                                                15.0,
                                                &st,
                                                if active { led_col } else if st.enabled { pal.muted } else { pal.empty },
                                            );
                                            ui.label(
                                                RichText::new(truncate_label(&self.stomp_target_summary(&st), 18))
                                                    .strong()
                                                    .color(if active { pal.text } else { pal.muted }),
                                            );
                                        });
                                        let trig_txt = if st.trigger_kind == 0 && idx < 2 {
                                            "HW Sw".to_string()
                                        } else if st.trigger_kind == 2 {
                                            format!("Note #{}", st.trigger_num)
                                        } else {
                                            format!("CC #{}", st.trigger_num)
                                        };
                                        let bhv = match st.behavior {
                                            1 => "Mom",
                                            2 => "Thresh",
                                            _ => "Latch",
                                        };
                                        ui.label(
                                            RichText::new(format!("{trig_txt} · {bhv}"))
                                                .small()
                                                .color(pal.muted),
                                        );
                                    })
                                    .response
                                    .interact(Sense::click());
                                if resp.clicked() {
                                    self.selected_stomp_idx = idx;
                                }
                            },
                        );
                    }
                    ui.add_space(8.0);
                }

                if let Some(t_idx) = trigger_idx {
                    if let Some(link) = self.link.as_mut() {
                        match link.trigger_stomp(t_idx, true) {
                            Ok((fm, stomps)) => {
                                self.global.footswitch_mode = fm;
                                self.midi_cfg.stomps = stomps;
                                if let Ok(md) = link.get_midi_diag() {
                                    self.midi_diag = md;
                                }
                                if let Ok(p) = link.read_preset(None) {
                                    self.preset = p;
                                }
                            }
                            Err(e) => self.status_msg = format!("Stomp trigger error: {e}"),
                        }
                    } else {
                        self.midi_diag.stomp_active_mask ^= 1u16 << t_idx;
                    }
                }

                ui.add_space(6.0);
                // Bottom Selected Stomp Inspector
                let s_idx = self.selected_stomp_idx.min(STOMP_SLOT_COUNT - 1);
                let mut st = self.midi_cfg.stomps[s_idx];
                let orig = st;
                let mut arm_learn_stomp = false;

                Frame::new()
                    .fill(pal.card)
                    .corner_radius(CornerRadius::same(8))
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            let name = match s_idx {
                                0 => "Edit Onboard FS A",
                                1 => "Edit Onboard FS B",
                                _ => "Edit External MIDI Stomp",
                            };
                            ui.label(
                                RichText::new(format!("{name} (Slot #{})", s_idx + 1))
                                    .strong()
                                    .color(pal.accent),
                            );
                            ui.checkbox(&mut st.enabled, "Enabled");
                            if ui.button("MIDI Learn Trigger").clicked() {
                                arm_learn_stomp = true;
                            }
                        });
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.label("Trigger:");
                            egui::ComboBox::from_id_salt(("stomp_trig", s_idx))
                                .selected_text(match st.trigger_kind {
                                    0 => "HW Footswitch",
                                    2 => "MIDI Note",
                                    _ => "MIDI CC",
                                })
                                .show_ui(ui, |ui| {
                                    if s_idx < 2 {
                                        ui.selectable_value(&mut st.trigger_kind, 0, "HW Footswitch");
                                    }
                                    ui.selectable_value(&mut st.trigger_kind, 1, "MIDI CC");
                                    ui.selectable_value(&mut st.trigger_kind, 2, "MIDI Note");
                                });
                            if st.trigger_kind != 0 {
                                ui.label("Ch (0=Omni):");
                                ui.add(egui::DragValue::new(&mut st.midi_ch).range(0..=16));
                                ui.label(if st.trigger_kind == 2 { "Note#:" } else { "CC#:" });
                                ui.add(egui::DragValue::new(&mut st.trigger_num).range(0..=127));
                            }
                            ui.label("Behavior:");
                            egui::ComboBox::from_id_salt(("stomp_bhv", s_idx))
                                .selected_text(match st.behavior {
                                    1 => "Momentary Hold",
                                    2 => "CC Threshold (>=64 ON)",
                                    _ => "Latch Toggle",
                                })
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut st.behavior, 0, "Latch Toggle");
                                    ui.selectable_value(&mut st.behavior, 1, "Momentary Hold");
                                    ui.selectable_value(&mut st.behavior, 2, "CC Threshold (>=64 ON)");
                                });
                            ui.label("LED:");
                            const COLORS: [&str; 8] =
                                ["Auto Cat", "Red", "Green", "Amber", "Blue", "Magenta", "Cyan", "White"];
                            egui::ComboBox::from_id_salt(("stomp_col", s_idx))
                                .selected_text(COLORS[(st.led_color as usize).min(opengp150_core::FS_LED_MAX as usize)])
                                .show_ui(ui, |ui| {
                                    for (ci, clbl) in COLORS.iter().enumerate() {
                                        ui.selectable_value(&mut st.led_color, ci as u8, *clbl);
                                    }
                                });
                        });
                        ui.add_space(6.0);
                        for (ti, tgt) in st.targets.iter_mut().enumerate() {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(format!("Target {}:", ti + 1)).strong().color(pal.muted));
                                let kind_now = StompTargetKind::from_u8(tgt.kind);
                                egui::ComboBox::from_id_salt(("stomp_tgt_kind", s_idx, ti))
                                    .selected_text(kind_now.label())
                                    .show_ui(ui, |ui| {
                                        for kv in 0..=17u8 {
                                            ui.selectable_value(
                                                &mut tgt.kind,
                                                kv,
                                                StompTargetKind::from_u8(kv).label(),
                                            );
                                        }
                                    });
                                if matches!(tgt.kind, 1 | 2 | 3 | 15 | 16) {
                                    ui.label(if tgt.kind == 16 { "Block A:" } else { "Block:" });
                                    let slot_lbls: [String; 12] = std::array::from_fn(|si| {
                                        format!("#{} {}", si + 1, self.slot_display_name(si))
                                    });
                                    egui::ComboBox::from_id_salt(("stomp_tgt_slot", s_idx, ti))
                                        .selected_text(&slot_lbls[(tgt.slot as usize).min(11)])
                                        .show_ui(ui, |ui| {
                                            for (si, slbl) in slot_lbls.iter().enumerate() {
                                                ui.selectable_value(&mut tgt.slot, si as u8, slbl);
                                            }
                                        });
                                }
                                if tgt.kind == 16 {
                                    ui.label("Block B:");
                                    let slot_lbls: [String; 12] = std::array::from_fn(|si| {
                                        format!("#{} {}", si + 1, self.slot_display_name(si))
                                    });
                                    egui::ComboBox::from_id_salt(("stomp_tgt_slotb", s_idx, ti))
                                        .selected_text(&slot_lbls[(tgt.param as usize).min(11)])
                                        .show_ui(ui, |ui| {
                                            for (si, slbl) in slot_lbls.iter().enumerate() {
                                                ui.selectable_value(&mut tgt.param, si as u8, slbl);
                                            }
                                        });
                                } else if tgt.kind == 3 {
                                    ui.label("Param#:");
                                    ui.add(egui::DragValue::new(&mut tgt.param).range(0..=17));
                                } else if tgt.kind == 10 {
                                    let sc_now = tgt.param.min(3);
                                    ui.label("Scene:");
                                    egui::ComboBox::from_id_salt(("stomp_tgt_scn", s_idx, ti))
                                        .selected_text(format!("S{}", sc_now + 1))
                                        .show_ui(ui, |ui| {
                                            for sv in 0..4u8 {
                                                ui.selectable_value(
                                                    &mut tgt.param,
                                                    sv,
                                                    format!("Scene S{}", sv + 1),
                                                );
                                            }
                                        });
                                }
                                if tgt.kind != 0 {
                                    ui.checkbox(&mut tgt.invert, "Invert Polarity");
                                }
                            });
                        }
                    });

                if st != orig {
                    self.midi_cfg.stomps[s_idx] = st;
                    self.preset_dirty = true;
                    if let Some(link) = self.link.as_mut()
                        && let Ok((fm, stomps)) = link.set_stomp_slot(s_idx, &st)
                    {
                        self.global.footswitch_mode = fm;
                        self.midi_cfg.stomps = stomps;
                    }
                }
                if arm_learn_stomp {
                    if let Some(link) = self.link.as_mut() {
                        if let Ok((learn, maps)) = link.arm_midi_learn_stomp(s_idx as u8) {
                            self.midi_learn = learn;
                            self.midi_cfg.cc_maps = maps;
                        }
                    } else {
                        self.midi_learn = MidiLearnState::ArmedStomp { slot: s_idx as u8 };
                    }
                }
    }

    fn render_midi_map_view(&mut self, ui: &mut Ui, pal: Palette) {
        Frame::new()
            .fill(pal.bg)
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::same(14))
            .stroke(Stroke::new(1.0_f32, pal.border))
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("MIDI MAPPER")
                            .strong()
                            .size(15.0)
                            .color(pal.text),
                    );
                    ui.add_space(10.0);
                    segmented_control(
                        ui,
                        "midi_map_mode_seg",
                        &mut self.midi_map_advanced,
                        &[(false, "Easy Setup"), (true, "Advanced")],
                        pal.accent,
                        pal,
                        false,
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Refresh Monitor").clicked()
                            && let Some(link) = self.link.as_mut()
                        {
                            if let Ok(md) = link.get_midi_diag() {
                                self.midi_diag = md;
                            }
                            if let Ok((learn, maps)) = link.get_cc_maps() {
                                self.midi_learn = learn;
                                self.midi_cfg.cc_maps = maps;
                            }
                        }
                    });
                });
                ui.add_space(6.0);

                // Compact Live MIDI Monitor strip
                let md = self.midi_diag;
                Frame::new()
                    .fill(pal.card)
                    .corner_radius(CornerRadius::same(6))
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        let tr = if md.last_status == 0 {
                            "Idle"
                        } else {
                            match md.last_transport {
                                0 => "USB",
                                1 => "BLE",
                                2 => "TRS",
                                _ => "Idle",
                            }
                        };
                        let jack = match md.jack_mode {
                            0 => "Dual FS",
                            1 => "Ext EXP",
                            _ => "TRS MIDI",
                        };
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "USB {} · BLE {} · TRS {} · TX {}",
                                    md.usb_midi_rx, md.ble_midi_rx, md.trs_midi_rx, md.usb_midi_tx
                                ))
                                .strong()
                                .color(pal.accent),
                            );
                            ui.separator();
                            ui.label(format!(
                                "Last: {tr} [{:02X} {:02X} {:02X}]",
                                md.last_status, md.last_d1, md.last_d2
                            ));
                            ui.separator();
                            ui.label(
                                RichText::new(format!(
                                    "Jack: {jack} · Ch: {} · Clock: {}",
                                    if md.midi_ch == 0 {
                                        "Omni".to_string()
                                    } else {
                                        md.midi_ch.to_string()
                                    },
                                    if md.clock_locked {
                                        format!("{} BPM", md.clock_bpm)
                                    } else {
                                        "Idle".to_string()
                                    }
                                ))
                                .color(pal.muted),
                            );
                        });
                    });
                ui.add_space(6.0);
                self.render_midi_learn_banner(ui, pal);
                ui.add_space(4.0);

                let mut learn_req: Option<(u8, u8, u8)> = None;
                let mut changed_maps: Vec<(usize, MidiCcParamMap)> = Vec::new();
                let mut test_tx_cc: Option<(u8, u8, u8)> = None;
                let mut auto_enable_slot: Option<usize> = None;

                let list_cc_lbls: [String; 12] = std::array::from_fn(|si| self.slot_display_name(si));
                let module_eids: [u32; 12] = std::array::from_fn(|si| self.preset.modules[si].effect_id);
                let describe_map = |m: &MidiCcParamMap| -> String {
                    let tgt = match m.block_slot {
                        MidiCcParamMap::SLOT_GLOBAL_VOL => "Master Volume".to_string(),
                        MidiCcParamMap::SLOT_GLOBAL_INPUT => "Input Gain".to_string(),
                        MidiCcParamMap::SLOT_SCENE_SELECT => "Scene S1–S4".to_string(),
                        MidiCcParamMap::SLOT_LOOPER_LEVEL => "Looper Level".to_string(),
                        MidiCcParamMap::SLOT_GLOBAL_PARAM => {
                            const G_NAMES: [&str; 9] = [
                                "Master Vol", "Input Gain", "BT Vol", "USB Play",
                                "USB Rec", "Drum BPM", "Looper Lvl", "Looper FB", "Scene S1–S4",
                            ];
                            format!("Global · {}", G_NAMES.get(m.param_idx as usize).copied().unwrap_or("Param"))
                        }
                        s => {
                            let bslot = (s as usize).min(11);
                            let eid = module_eids[bslot];
                            let blk = list_cc_lbls.get(bslot).map(|x| x.as_str()).unwrap_or("BLK");
                            let descs = if opengp150_core::is_effect_empty(eid) {
                                &[][..]
                            } else {
                                effect_param_descs(eid, bslot)
                            };
                            let pname = descs
                                .iter()
                                .find(|d| d.param_idx == m.param_idx)
                                .map(|d| d.name)
                                .unwrap_or("Param");
                            format!("{blk} · {pname}")
                        }
                    };
                    format!("CC #{} -> {tgt} ({}–{}%)", m.cc_num, m.min_pct, m.max_pct)
                };

                let first_free_slot = |maps: &[MidiCcParamMap; MIDI_CC_MAP_COUNT]| -> usize {
                    maps.iter().position(|m| !m.enabled).unwrap_or(0)
                };

                if !self.midi_map_advanced {
                    egui::ScrollArea::vertical()
                        .id_salt("midi_cc_easy_scroll")
                        .show(ui, |ui| {
                            // 1-Click Quick Templates
                            Frame::new()
                                .fill(pal.card)
                                .corner_radius(CornerRadius::same(8))
                                .stroke(Stroke::new(1.0_f32, pal.border))
                                .inner_margin(Margin::same(12))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new("QUICK TEMPLATES (1-CLICK)")
                                            .small()
                                            .strong()
                                            .color(pal.accent),
                                    );
                                    ui.add_space(6.0);
                                    let find_cat = |target_cat: usize, fallback: usize| -> usize {
                                        (0..12usize)
                                            .find(|&si| {
                                                let eid = self.preset.modules[si].effect_id;
                                                !opengp150_core::is_effect_empty(eid)
                                                    && effect_category_from_id(eid, si) == target_cat
                                            })
                                            .unwrap_or(fallback)
                                    };
                                    let wah_slot = find_cat(1, 1);
                                    let amp_slot = find_cat(4, 4);
                                    let dly_slot = find_cat(9, 9);
                                    ui.horizontal_wrapped(|ui| {
                                        let mk_btn = |ui: &mut Ui, title: &str, sub: &str| -> bool {
                                            let r = ui.add(
                                                egui::Button::new(
                                                    RichText::new(format!("{title}\n{sub}")).small(),
                                                )
                                                .fill(pal.card_alt)
                                                .stroke(Stroke::new(1.0_f32, pal.border))
                                                .corner_radius(CornerRadius::same(6))
                                                .min_size(Vec2::new(160.0, 42.0)),
                                            );
                                            r.clicked()
                                        };
                                        if mk_btn(ui, "Expression -> Wah", "CC #11 · Treadle") {
                                            let idx = first_free_slot(&self.midi_cfg.cc_maps);
                                            let m = MidiCcParamMap {
                                                enabled: true, cc_num: 11, cc_lsb: 0xFF, midi_ch: 0,
                                                block_slot: wah_slot as u8, param_idx: 0,
                                                min_pct: 0, max_pct: 100, curve: 0, invert: false, mode: 0,
                                            };
                                            changed_maps.push((idx, m));
                                            self.midi_easy_slot = idx;
                                            auto_enable_slot = Some(wah_slot);
                                        }
                                        if mk_btn(ui, "Expression -> Volume", "CC #7 · Master Out") {
                                            let idx = first_free_slot(&self.midi_cfg.cc_maps);
                                            let m = MidiCcParamMap {
                                                enabled: true, cc_num: 7, cc_lsb: 0xFF, midi_ch: 0,
                                                block_slot: MidiCcParamMap::SLOT_GLOBAL_VOL, param_idx: 0,
                                                min_pct: 0, max_pct: 100, curve: 1, invert: false, mode: 0,
                                            };
                                            changed_maps.push((idx, m));
                                            self.midi_easy_slot = idx;
                                        }
                                        if mk_btn(ui, "Ext Switch -> Tap Tempo", "Stomp SW B · CC #21") {
                                            let mut st = self.midi_cfg.stomps[3];
                                            st.enabled = true;
                                            st.trigger_kind = 1;
                                            st.trigger_num = 21;
                                            st.targets[0] = StompTarget {
                                                kind: StompTargetKind::TapTempo as u8,
                                                slot: 8, param: 0, invert: false,
                                            };
                                            self.push_stomp_update(3, st);
                                            self.status_msg = "Mapped Ext Switch (CC #21) -> Tap Tempo.".to_string();
                                        }
                                        if mk_btn(ui, "Ext Switch -> Tuner", "Stomp SW A · CC #20") {
                                            let mut st = self.midi_cfg.stomps[2];
                                            st.enabled = true;
                                            st.trigger_kind = 1;
                                            st.trigger_num = 20;
                                            st.targets[0] = StompTarget {
                                                kind: StompTargetKind::Tuner as u8,
                                                slot: 8, param: 0, invert: false,
                                            };
                                            self.push_stomp_update(2, st);
                                            self.status_msg = "Mapped Ext Switch (CC #20) -> Tuner.".to_string();
                                        }
                                        if mk_btn(ui, "Ext Switch -> Next Scene", "CC #24 · S1-S4 Sweep") {
                                            let idx = first_free_slot(&self.midi_cfg.cc_maps);
                                            let m = MidiCcParamMap {
                                                enabled: true, cc_num: 24, cc_lsb: 0xFF, midi_ch: 0,
                                                block_slot: MidiCcParamMap::SLOT_SCENE_SELECT, param_idx: 0,
                                                min_pct: 0, max_pct: 100, curve: 0, invert: false, mode: 0,
                                            };
                                            changed_maps.push((idx, m));
                                            self.midi_easy_slot = idx;
                                        }
                                        if mk_btn(ui, "MIDI Knob -> Amp Gain", "CC #16 · Drive/Gain") {
                                            let idx = first_free_slot(&self.midi_cfg.cc_maps);
                                            let m = MidiCcParamMap {
                                                enabled: true, cc_num: 16, cc_lsb: 0xFF, midi_ch: 0,
                                                block_slot: amp_slot as u8, param_idx: 0,
                                                min_pct: 0, max_pct: 100, curve: 0, invert: false, mode: 0,
                                            };
                                            changed_maps.push((idx, m));
                                            self.midi_easy_slot = idx;
                                            auto_enable_slot = Some(amp_slot);
                                        }
                                        if mk_btn(ui, "MIDI Knob -> Delay Mix", "CC #17 · Wet/Dry") {
                                            let idx = first_free_slot(&self.midi_cfg.cc_maps);
                                            let m = MidiCcParamMap {
                                                enabled: true, cc_num: 17, cc_lsb: 0xFF, midi_ch: 0,
                                                block_slot: dly_slot as u8, param_idx: 0,
                                                min_pct: 0, max_pct: 100, curve: 0, invert: false, mode: 0,
                                            };
                                            changed_maps.push((idx, m));
                                            self.midi_easy_slot = idx;
                                            auto_enable_slot = Some(dly_slot);
                                        }
                                    });
                                });

                            ui.add_space(10.0);

                            // Guided 3-Step Card Flow
                            let ei = self.midi_easy_slot.min(MIDI_CC_MAP_COUNT - 1);
                            let mut em = self.midi_cfg.cc_maps[ei];
                            let em_orig = em;
                            ui.columns(3, |cols| {
                                // Step 1: Listen & Move Pedal
                                Frame::new()
                                    .fill(pal.card)
                                    .corner_radius(CornerRadius::same(8))
                                    .stroke(Stroke::new(1.0_f32, pal.border))
                                    .inner_margin(Margin::same(12))
                                    .show(&mut cols[0], |ui| {
                                        ui.set_min_height(132.0);
                                        ui.label(
                                            RichText::new("1. LISTEN & MOVE PEDAL")
                                                .small()
                                                .strong()
                                                .color(pal.accent),
                                        );
                                        ui.add_space(4.0);
                                        ui.label(
                                            RichText::new("Press Listen, then move any knob, pedal, or switch.")
                                                .small()
                                                .color(pal.muted),
                                        );
                                        ui.add_space(8.0);
                                        let learn_btn = egui::Button::new(
                                            RichText::new("Listen & Move Pedal")
                                                .strong()
                                                .color(wcag_contrast_fg(pal.accent)),
                                        )
                                        .fill(pal.accent)
                                        .min_size(Vec2::new(ui.available_width(), 30.0))
                                        .corner_radius(CornerRadius::same(6));
                                        if ui.add(learn_btn).clicked() {
                                            learn_req = Some((ei as u8, em.block_slot, em.param_idx));
                                        }
                                        ui.add_space(8.0);
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new("Slot").small().color(pal.muted));
                                            egui::ComboBox::from_id_salt("easy_map_slot")
                                                .width(64.0)
                                                .selected_text(format!("#{}", ei + 1))
                                                .show_ui(ui, |ui| {
                                                    for si in 0..MIDI_CC_MAP_COUNT {
                                                        ui.selectable_value(&mut self.midi_easy_slot, si, format!("#{}", si + 1));
                                                    }
                                                });
                                            ui.label(RichText::new("CC#").small().color(pal.muted));
                                            if ui.add(egui::DragValue::new(&mut em.cc_num).range(0..=127)).changed() {
                                                em.enabled = true;
                                            }
                                            ui.label(RichText::new("Ch").small().color(pal.muted));
                                            ui.add(egui::DragValue::new(&mut em.midi_ch).range(0..=16));
                                        });
                                    });

                                // Step 2: Target FX Block & Parameter (auto-enables slot!)
                                Frame::new()
                                    .fill(pal.card)
                                    .corner_radius(CornerRadius::same(8))
                                    .stroke(Stroke::new(1.0_f32, pal.border))
                                    .inner_margin(Margin::same(12))
                                    .show(&mut cols[1], |ui| {
                                        ui.set_min_height(132.0);
                                        ui.label(
                                            RichText::new("2. TARGET FX & PARAMETER")
                                                .small()
                                                .strong()
                                                .color(pal.accent),
                                        );
                                        ui.add_space(4.0);
                                        ui.label(
                                            RichText::new("Auto-enables the chosen FX block in your chain.")
                                                .small()
                                                .color(pal.muted),
                                        );
                                        ui.add_space(8.0);
                                        let blk_name = match em.block_slot {
                                            MidiCcParamMap::SLOT_GLOBAL_VOL => "Global · Master Volume",
                                            MidiCcParamMap::SLOT_GLOBAL_INPUT => "Global · Input Gain",
                                            MidiCcParamMap::SLOT_SCENE_SELECT => "Global · Scene S1–S4",
                                            MidiCcParamMap::SLOT_LOOPER_LEVEL => "Global · Looper Level",
                                            MidiCcParamMap::SLOT_GLOBAL_PARAM => "Global · Parameter",
                                            s => list_cc_lbls.get(s as usize).map(|x| x.as_str()).unwrap_or("Block"),
                                        };
                                        let prev_blk = em.block_slot;
                                        egui::ComboBox::from_id_salt("easy_cc_blk")
                                            .width(ui.available_width())
                                            .selected_text(blk_name)
                                            .show_ui(ui, |ui| {
                                                ui.label(RichText::new("Signal Chain Blocks").small().strong().color(pal.muted));
                                                for (si, sn) in list_cc_lbls.iter().enumerate() {
                                                    ui.selectable_value(&mut em.block_slot, si as u8, sn.as_str());
                                                }
                                                ui.separator();
                                                ui.label(RichText::new("Global Controls").small().strong().color(pal.muted));
                                                ui.selectable_value(&mut em.block_slot, MidiCcParamMap::SLOT_GLOBAL_VOL, "Master Volume");
                                                ui.selectable_value(&mut em.block_slot, MidiCcParamMap::SLOT_GLOBAL_INPUT, "Input Gain");
                                                ui.selectable_value(&mut em.block_slot, MidiCcParamMap::SLOT_SCENE_SELECT, "Scene S1–S4");
                                                ui.selectable_value(&mut em.block_slot, MidiCcParamMap::SLOT_LOOPER_LEVEL, "Looper Level");
                                                ui.selectable_value(&mut em.block_slot, MidiCcParamMap::SLOT_GLOBAL_PARAM, "Global Parameter");
                                            });
                                        if em.block_slot != prev_blk {
                                            em.enabled = true;
                                            if (em.block_slot as usize) < 12 {
                                                auto_enable_slot = Some(em.block_slot as usize);
                                            }
                                        }
                                        ui.add_space(6.0);
                                        if (em.block_slot as usize) < 12 {
                                            let bslot = em.block_slot as usize;
                                            let eid = self.preset.modules[bslot].effect_id;
                                            let descs = if opengp150_core::is_effect_empty(eid) {
                                                &[][..]
                                            } else {
                                                effect_param_descs(eid, bslot)
                                            };
                                            let p_lbl = descs
                                                .iter()
                                                .find(|d| d.param_idx == em.param_idx)
                                                .map(|d| d.name.to_string())
                                                .unwrap_or_else(|| format!("Param {}", em.param_idx));
                                            egui::ComboBox::from_id_salt("easy_cc_prm")
                                                .width(ui.available_width())
                                                .selected_text(p_lbl)
                                                .show_ui(ui, |ui| {
                                                    if descs.is_empty() {
                                                        for pi in 0..16u8 {
                                                            ui.selectable_value(&mut em.param_idx, pi, format!("Param {pi}"));
                                                        }
                                                    } else {
                                                        for d in descs {
                                                            ui.selectable_value(&mut em.param_idx, d.param_idx, d.name);
                                                        }
                                                    }
                                                });
                                        } else {
                                            ui.label(RichText::new("Direct global target selected.").small().color(pal.ok));
                                        }
                                    });

                                // Step 3: Min -> Max Range & Test
                                Frame::new()
                                    .fill(pal.card)
                                    .corner_radius(CornerRadius::same(8))
                                    .stroke(Stroke::new(1.0_f32, pal.border))
                                    .inner_margin(Margin::same(12))
                                    .show(&mut cols[2], |ui| {
                                        ui.set_min_height(132.0);
                                        ui.label(
                                            RichText::new("3. RANGE & TEST")
                                                .small()
                                                .strong()
                                                .color(pal.accent),
                                        );
                                        ui.add_space(6.0);
                                        ui.spacing_mut().slider_width = (ui.available_width() - 96.0).max(60.0);
                                        let prev_bg = ui.visuals().widgets.inactive.bg_fill;
                                        ui.visuals_mut().widgets.inactive.bg_fill = pal.canvas;
                                        ui.add(egui::Slider::new(&mut em.min_pct, 0..=100).text("Min").suffix("%"));
                                        ui.add(egui::Slider::new(&mut em.max_pct, 0..=100).text("Max").suffix("%"));
                                        ui.visuals_mut().widgets.inactive.bg_fill = prev_bg;
                                        ui.add_space(6.0);
                                        ui.horizontal(|ui| {
                                            ui.checkbox(&mut em.enabled, "Active");
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                if ui.button("Test").on_hover_text("Send MIDI CC value 127 to test mapping").clicked() {
                                                    let ch0 = if em.midi_ch == 0 { 0 } else { em.midi_ch.saturating_sub(1) & 0x0F };
                                                    test_tx_cc = Some((ch0, em.cc_num, 127));
                                                }
                                            });
                                        });
                                    });
                            });
                            if em != em_orig {
                                changed_maps.push((ei, em));
                            }

                            ui.add_space(12.0);

                            // Active Mappings as clean readable cards
                            ui.label(
                                RichText::new("ACTIVE MAPPINGS")
                                    .small()
                                    .strong()
                                    .color(pal.muted),
                            );
                            ui.add_space(6.0);
                            let active_indices: Vec<usize> = (0..MIDI_CC_MAP_COUNT)
                                .filter(|&i| self.midi_cfg.cc_maps[i].enabled)
                                .collect();
                            if active_indices.is_empty() {
                                Frame::new()
                                    .fill(pal.card)
                                    .corner_radius(CornerRadius::same(8))
                                    .stroke(Stroke::new(1.0_f32, pal.border))
                                    .inner_margin(Margin::same(14))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new("No active CC mappings yet. Pick a Quick Template above or press Listen & Move Pedal.")
                                                .color(pal.muted),
                                        );
                                    });
                            } else {
                                for i in active_indices {
                                    let m = self.midi_cfg.cc_maps[i];
                                    let is_sel = i == ei;
                                    Frame::new()
                                        .fill(if is_sel { mix_color32(pal.card, pal.accent, 0.14) } else { pal.card })
                                        .corner_radius(CornerRadius::same(6))
                                        .stroke(Stroke::new(1.0_f32, if is_sel { pal.accent } else { pal.border }))
                                        .inner_margin(Margin::symmetric(12, 8))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                let ch_tag = if m.midi_ch == 0 {
                                                    "Omni".to_string()
                                                } else {
                                                    format!("Ch {}", m.midi_ch)
                                                };
                                                ui.label(
                                                    RichText::new(describe_map(&m))
                                                        .strong()
                                                        .color(pal.text),
                                                );
                                                ui.label(RichText::new(ch_tag).small().color(pal.muted));
                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                    if ui.small_button("×").on_hover_text("Delete mapping").clicked() {
                                                        changed_maps.push((i, MidiCcParamMap::zeroed()));
                                                    }
                                                    if ui.small_button("Test").clicked() {
                                                        let ch0 = if m.midi_ch == 0 { 0 } else { m.midi_ch.saturating_sub(1) & 0x0F };
                                                        test_tx_cc = Some((ch0, m.cc_num, 127));
                                                    }
                                                    if ui.small_button("Edit").clicked() {
                                                        self.midi_easy_slot = i;
                                                    }
                                                });
                                            });
                                        });
                                    ui.add_space(4.0);
                                }
                            }
                        });
                } else {
                    self.render_quick_midi_test_strip(ui, pal);
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical()
                        .id_salt("midi_cc_mapper_scroll")
                        .show(ui, |ui| {
                            egui::Grid::new("midi_cc_maps_grid")
                                .striped(true)
                                .spacing([8.0, 6.0])
                                .show(ui, |ui| {
                                    for h in [
                                        "On", "Map", "CC#", "14b LSB", "Ch", "Target Block", "Param#",
                                        "Min%", "Max%", "Curve", "Inv", "Mode", "Test", "Learn", "Clr",
                                    ] {
                                        ui.label(RichText::new(h).small().strong().color(pal.muted));
                                    }
                                    ui.end_row();

                                    for i in 0..MIDI_CC_MAP_COUNT {
                                        let mut m = self.midi_cfg.cc_maps[i];
                                        let orig = m;
                                        ui.checkbox(&mut m.enabled, "");
                                        ui.label(format!("#{}", i + 1));
                                        ui.add(egui::DragValue::new(&mut m.cc_num).range(0..=127));
                                        let mut lsb_i16 = if m.cc_lsb == 0xFF { -1i16 } else { m.cc_lsb as i16 };
                                        if ui
                                            .add(
                                                egui::DragValue::new(&mut lsb_i16)
                                                    .range(-1..=127)
                                                    .custom_formatter(|v, _| {
                                                        if (v as i16) < 0 {
                                                            "Off".to_string()
                                                        } else {
                                                            format!("{}", v as i16)
                                                        }
                                                    }),
                                            )
                                            .changed()
                                        {
                                            m.cc_lsb = if lsb_i16 < 0 { 0xFF } else { lsb_i16 as u8 };
                                        }
                                        ui.add(egui::DragValue::new(&mut m.midi_ch).range(0..=16));
                                        let blk_name = match m.block_slot {
                                            MidiCcParamMap::SLOT_GLOBAL_PARAM => "Global Param",
                                            MidiCcParamMap::SLOT_LOOPER_LEVEL => "Looper Level",
                                            MidiCcParamMap::SLOT_SCENE_SELECT => "Scene S1-S4",
                                            MidiCcParamMap::SLOT_GLOBAL_VOL => "Global Vol",
                                            MidiCcParamMap::SLOT_GLOBAL_INPUT => "Input Gain",
                                            s => list_cc_lbls.get(s as usize).map(|x| x.as_str()).unwrap_or("BLK"),
                                        };
                                        egui::ComboBox::from_id_salt(("cc_blk", i))
                                            .width(96.0)
                                            .selected_text(blk_name)
                                            .show_ui(ui, |ui| {
                                                for (si, sn) in list_cc_lbls.iter().enumerate() {
                                                    ui.selectable_value(&mut m.block_slot, si as u8, sn.as_str());
                                                }
                                                ui.selectable_value(&mut m.block_slot, MidiCcParamMap::SLOT_SCENE_SELECT, "Scene S1-S4");
                                                ui.selectable_value(&mut m.block_slot, MidiCcParamMap::SLOT_LOOPER_LEVEL, "Looper Level");
                                                ui.selectable_value(&mut m.block_slot, MidiCcParamMap::SLOT_GLOBAL_PARAM, "Global Param");
                                                ui.selectable_value(&mut m.block_slot, MidiCcParamMap::SLOT_GLOBAL_VOL, "Global Vol");
                                                ui.selectable_value(&mut m.block_slot, MidiCcParamMap::SLOT_GLOBAL_INPUT, "Input Gain");
                                            });
                                        let is_fixed_target = matches!(
                                            m.block_slot,
                                            MidiCcParamMap::SLOT_GLOBAL_VOL
                                                | MidiCcParamMap::SLOT_GLOBAL_INPUT
                                                | MidiCcParamMap::SLOT_SCENE_SELECT
                                                | MidiCcParamMap::SLOT_LOOPER_LEVEL
                                        );
                                        if is_fixed_target {
                                            let g_lbl = match m.block_slot {
                                                MidiCcParamMap::SLOT_GLOBAL_VOL => "Master Vol",
                                                MidiCcParamMap::SLOT_GLOBAL_INPUT => "Input Gain",
                                                MidiCcParamMap::SLOT_SCENE_SELECT => "Scene S1-S4",
                                                _ => "Looper Level",
                                            };
                                            ui.label(RichText::new(g_lbl).small().color(pal.muted));
                                        } else if m.block_slot == MidiCcParamMap::SLOT_GLOBAL_PARAM {
                                            const G_NAMES: [&str; 9] = [
                                                "0: Master Vol", "1: Input Gain", "2: BT Vol", "3: USB Play",
                                                "4: USB Rec", "5: Drum BPM", "6: Looper Lvl", "7: Looper FB", "8: Scene S1-S4",
                                            ];
                                            let gp = (m.param_idx as usize).min(G_NAMES.len() - 1);
                                            egui::ComboBox::from_id_salt(("cc_gprm", i))
                                                .width(116.0)
                                                .selected_text(G_NAMES[gp])
                                                .show_ui(ui, |ui| {
                                                    for (gi, gn) in G_NAMES.iter().enumerate() {
                                                        ui.selectable_value(&mut m.param_idx, gi as u8, *gn);
                                                    }
                                                });
                                        } else {
                                            let bslot = (m.block_slot as usize).min(11);
                                            let eid = self.preset.modules[bslot].effect_id;
                                            let descs = if opengp150_core::is_effect_empty(eid) {
                                                &[][..]
                                            } else {
                                                effect_param_descs(eid, bslot)
                                            };
                                            let param_lbl = descs
                                                .iter()
                                                .find(|d| d.param_idx == m.param_idx)
                                                .map(|d| format!("{}: {}", d.param_idx, d.name))
                                                .unwrap_or_else(|| format!("Param {}", m.param_idx));
                                            egui::ComboBox::from_id_salt(("cc_prm", i))
                                                .width(116.0)
                                                .selected_text(param_lbl)
                                                .show_ui(ui, |ui| {
                                                    if descs.is_empty() {
                                                        for pi in 0..18u8 {
                                                            ui.selectable_value(&mut m.param_idx, pi, format!("Param {pi}"));
                                                        }
                                                    } else {
                                                        for d in descs {
                                                            ui.selectable_value(&mut m.param_idx, d.param_idx, format!("{}: {}", d.param_idx, d.name));
                                                        }
                                                    }
                                                });
                                        }
                                        ui.add(egui::DragValue::new(&mut m.min_pct).range(0..=100).suffix("%"));
                                        ui.add(egui::DragValue::new(&mut m.max_pct).range(0..=100).suffix("%"));
                                        egui::ComboBox::from_id_salt(("cc_crv", i))
                                            .width(64.0)
                                            .selected_text(match m.curve {
                                                1 => "Log",
                                                2 => "Exp",
                                                _ => "Linear",
                                            })
                                            .show_ui(ui, |ui| {
                                                ui.selectable_value(&mut m.curve, 0, "Linear");
                                                ui.selectable_value(&mut m.curve, 1, "Log");
                                                ui.selectable_value(&mut m.curve, 2, "Exp");
                                            });
                                        ui.checkbox(&mut m.invert, "");
                                        egui::ComboBox::from_id_salt(("cc_mode", i))
                                            .width(86.0)
                                            .selected_text(match m.mode {
                                                1 => "Rel 2sComp",
                                                2 => "Rel Off64",
                                                _ => "Absolute",
                                            })
                                            .show_ui(ui, |ui| {
                                                ui.selectable_value(&mut m.mode, 0, "Absolute");
                                                ui.selectable_value(&mut m.mode, 1, "Rel 2sComp");
                                                ui.selectable_value(&mut m.mode, 2, "Rel Off64");
                                            });
                                        if ui.small_button("Test").clicked() {
                                            let ch0 = if m.midi_ch == 0 { 0 } else { m.midi_ch.saturating_sub(1) & 0x0F };
                                            test_tx_cc = Some((ch0, m.cc_num, 127));
                                        }
                                        if ui.small_button("Learn").clicked() {
                                            learn_req = Some((i as u8, m.block_slot, m.param_idx));
                                        }
                                        if ui.small_button("Reset").clicked() {
                                            m = MidiCcParamMap::zeroed();
                                        }
                                        if m != orig {
                                            changed_maps.push((i, m));
                                        }
                                        ui.end_row();
                                    }
                                });
                        });
                }

                if let Some(slot_i) = auto_enable_slot
                    && slot_i < 12
                    && !opengp150_core::is_effect_empty(self.preset.modules[slot_i].effect_id)
                    && !self.preset.modules[slot_i].enabled
                {
                    self.send_fx_power(slot_i, true);
                }
                if let Some((ch0, cc, val)) = test_tx_cc {
                    if let Some(link) = self.link.as_mut() {
                        match link.send_raw_midi(&[0xB0 | ch0, cc & 0x7F, val & 0x7F]) {
                            Ok(()) => self.status_msg = format!("Sent test MIDI CC #{cc} = {val} (Ch {}).", ch0 + 1),
                            Err(e) => self.status_msg = format!("MIDI test TX failed: {e}"),
                        }
                    } else {
                        self.status_msg = format!("Demo: would send MIDI CC #{cc} = {val} (Ch {}).", ch0 + 1);
                    }
                }
                for (idx, m) in changed_maps {
                    self.midi_cfg.cc_maps[idx] = m;
                    self.preset_dirty = true;
                    if let Some(link) = self.link.as_mut()
                        && let Ok((learn, maps)) = link.set_cc_map(idx, &m)
                    {
                        self.midi_learn = learn;
                        self.midi_cfg.cc_maps = maps;
                    }
                }
                if let Some((mi, bs, pi)) = learn_req {
                    if let Some(link) = self.link.as_mut() {
                        if let Ok((learn, maps)) = link.arm_midi_learn_param(mi, bs, pi) {
                            self.midi_learn = learn;
                            self.midi_cfg.cc_maps = maps;
                        }
                    } else {
                        self.midi_learn = MidiLearnState::ArmedParam {
                            map_idx: mi,
                            block_slot: bs,
                            param_idx: pi,
                        };
                    }
                }
            });
    }

    fn render_library_tab(&mut self, ui: &mut Ui, pal: Palette) {
        let prev_kind = self.lib_kind;
        let mut read_slots_now = false;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.lib_kind, LibraryKind::CabIr, "Cabinet IR");
            ui.selectable_value(&mut self.lib_kind, LibraryKind::Nam, "NAM A2 Lite");
            ui.selectable_value(&mut self.lib_kind, LibraryKind::Alt, "Whitebox FX");
            if ui.button("Read Pedal Slots").clicked() {
                if self.link.is_some() {
                    read_slots_now = true;
                } else {
                    self.status_msg = "Connect GP-150 via USB-MIDI or Bluetooth LE to read hardware IR/NAM slots.".to_string();
                }
            }
        });
        if self.link.is_some() && (self.lib_kind != prev_kind || self.lib_slots.is_empty()) {
            read_slots_now = true;
        }
        if read_slots_now && let Some(link) = self.link.as_mut() {
            match link.read_library_slots(self.lib_kind) {
                Ok(entries) => {
                    self.lib_slots = entries;
                    self.status_msg = format!("Read {} slots.", self.lib_kind.label());
                }
                Err(e) => self.status_msg = format!("Slot read error: {e}"),
            }
        }

        let max_bank_slot: u16 = match self.lib_kind {
            LibraryKind::Nam => (NAM_BANK - 1) as u16,
            LibraryKind::CabIr => (CAB_IR_BANK - 1) as u16,
            LibraryKind::Alt => 19,
        };
        if self.upload_slot > max_bank_slot {
            self.upload_slot = max_bank_slot;
        }
        ui.separator();
        if self.link.is_none() {
            Frame::new()
                .fill(pal.card)
                .corner_radius(CornerRadius::same(6))
                .stroke(Stroke::new(1.0_f32, pal.border))
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Offline / Demo Vault:").small().strong().color(pal.accent));
                        ui.label(
                            RichText::new(
                                "Connect a GP-150 via USB-MIDI or BLE to read & flash hardware slots, or pick a local .wav / .nam / .amp file to validate and stage offline.",
                            )
                            .small()
                            .color(pal.muted),
                        );
                    });
                });
            ui.add_space(4.0);
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Slot:");
            ui.add(egui::DragValue::new(&mut self.upload_slot).range(0..=max_bank_slot));
            ui.colored_label(
                pal.muted,
                format!("(User {} / 0..={})", self.upload_slot + 1, max_bank_slot),
            );
            ui.label("Name:");
            ui.add(
                egui::TextEdit::singleline(&mut self.upload_name)
                    .desired_width(190.0)
                    .char_limit(opengp150_core::SLOT_LONG_NAME_LEN),
            );
        });
        ui.horizontal_wrapped(|ui| {
            if ui.button("Pick WAV / NAM / AMP / WBX...").clicked() {
                if let Some(path) = self
                    .file_dialog()
                    .add_filter("IR / NAM / Whitebox Netlist", &["wav", "nam", "amp", "txt", "wbx", "json"])
                    .pick_file()
                {
                    self.remember_dir(&path);
                    let stem = path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("Custom")
                        .chars()
                        .filter(|c| !c.is_control())
                        .take(opengp150_core::SLOT_LONG_NAME_LEN)
                        .collect::<String>();
                    let ext = path
                        .extension()
                        .and_then(|s| s.to_str())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    let target_rate = if self.audio_cfg.sample_rate == 44_100
                        || self.preset.cab_precision_is_44k()
                    {
                        44_100
                    } else {
                        48_000
                    };
                    self.pending_sequential = None;
                    let bytes = fs::read(&path);
                    match bytes {
                        Ok(raw) if ext == "wav" => match prepare_ir_wav(&raw, target_rate) {
                            Ok(ir_buf) => {
                                self.lib_kind = LibraryKind::CabIr;
                                self.upload_name = stem;
                                self.upload_file_path = Some(path);
                                let curve = compute_ir_preview_curve(&ir_buf);
                                let idx = (self.upload_slot as usize).min(CAB_IR_BANK - 1);
                                self.cab_ir_previews[idx] = Some(curve);
                                self.upload_payload = Some(ir_buf);
                                self.status_msg = format!(
                                    "Prepared minimum-phase 2048-sample Cab IR at {target_rate} Hz (active FW window: {}).",
                                    self.audio_cfg.ir_taps
                                );
                            }
                            Err(e) => self.status_msg = format!("WAV IR error: {e}"),
                        },
                        Ok(raw) if matches!(ext.as_str(), "wbx" | "json" | "amp" | "txt") => {
                            match prepare_whitebox_effect(&raw) {
                                Ok(wb_buf) => {
                                    self.lib_kind = LibraryKind::Alt;
                                    self.upload_name = stem;
                                    self.upload_file_path = Some(path);
                                    self.upload_payload = Some(wb_buf);
                                    self.status_msg = "Compiled Whitebox Netlist -> OWBX payload.".to_string();
                                }
                                Err(e) => self.status_msg = format!("Whitebox load error: {e}"),
                            }
                        }
                        Ok(raw) => match parse_sequential_nam(&raw, target_rate) {
                            Ok(Some(seq)) => {
                                let layers = seq.layer_count;
                                self.lib_kind = LibraryKind::Nam;
                                self.upload_name = stem;
                                self.upload_file_path = Some(path);
                                self.upload_payload = None;
                                self.pending_sequential = Some(seq);
                                self.status_msg = format!(
                                    "Sequential · {layers} Layers detected. Click Load Full Rig or Extract Layers."
                                );
                            }
                            Ok(None) => {
                                let is_linear = serde_json::from_slice::<serde_json::Value>(&raw)
                                    .ok()
                                    .and_then(|v| {
                                        v.get("architecture")
                                            .and_then(|a| a.as_str())
                                            .map(|s| s.eq_ignore_ascii_case("Linear"))
                                    })
                                    .unwrap_or(false);
                                if self.lib_kind == LibraryKind::CabIr || is_linear {
                                    match prepare_cab_nam(&raw, target_rate) {
                                        Ok((cab_buf, info)) => {
                                            self.lib_kind = LibraryKind::CabIr;
                                            self.upload_name = stem;
                                            self.upload_file_path = Some(path);
                                            if !info.is_opnm
                                                && info.out_channels == 1
                                                && cab_buf.len() >= 8192
                                            {
                                                let idx = (self.upload_slot as usize)
                                                    .min(CAB_IR_BANK - 1);
                                                self.cab_ir_previews[idx] =
                                                    Some(compute_ir_preview_curve(&cab_buf));
                                            }
                                            if info.out_channels == 2 {
                                                let cab_slot = self
                                                    .preset
                                                    .modules
                                                    .iter()
                                                    .enumerate()
                                                    .position(|(i, m)| {
                                                        !opengp150_core::is_effect_empty(m.effect_id)
                                                            && opengp150_core::effect_category_from_id(m.effect_id, i) == 6
                                                    })
                                                    .unwrap_or(6);
                                                self.send_fx_param(
                                                    cab_slot,
                                                    opengp150_core::CAB_MODE_PARAM_IDX as u8,
                                                    1.0,
                                                );
                                            }
                                            self.upload_payload = Some(cab_buf);
                                            self.status_msg = format!(
                                                "Prepared {} ({} ch, {} taps @ {} Hz) for CAB.",
                                                info.architecture,
                                                info.out_channels,
                                                info.taps,
                                                target_rate
                                            );
                                        }
                                        Err(e) => self.status_msg = format!("CAB .nam error: {e}"),
                                    }
                                } else {
                                    match prepare_nam_a2_lite(&raw) {
                                        Ok((opnm, info)) => {
                                            self.lib_kind = LibraryKind::Nam;
                                            self.upload_name = stem;
                                            self.upload_file_path = Some(path);
                                            self.upload_payload = Some(opnm);
                                            self.status_msg = format!(
                                                "Compiled {} [{}] -> OPNM ({}ch x {}L, {} B, ESR {:.4}, ~{:.1}% M7F CPU).",
                                                info.architecture,
                                                info.mode,
                                                info.channels,
                                                info.layers,
                                                info.payload_bytes,
                                                info.esr,
                                                info.estimated_cpu_pct
                                            );
                                        }
                                        Err(e) => self.status_msg = format!("NAM A2 Lite error: {e}"),
                                    }
                                }
                            }
                            Err(e) => self.status_msg = format!("Sequential .nam error: {e}"),
                        },
                        Err(e) => self.status_msg = format!("Read error: {e}"),
                    }
                }
            }

            let ready = self.upload_payload.is_some();
            ui.add_enabled_ui(ready, |ui| {
                if ui.button("Upload to Slot").clicked()
                    && let Some(payload) = self.upload_payload.clone()
                {
                    if self.link.is_some() {
                        self.start_lib_upload(
                            self.lib_kind,
                            self.upload_slot,
                            self.upload_name.clone(),
                            payload,
                            LibUploadPost::Panel,
                        );
                    } else {
                        if let Some(s) = self.lib_slots.get_mut(self.upload_slot as usize) {
                            s.occupied = true;
                            s.name = self.upload_name.clone();
                        }
                        self.status_msg = format!(
                            "Demo mode: staged '{}' ({} bytes) in slot {}.",
                            self.upload_name,
                            payload.len(),
                            self.upload_slot
                        );
                    }
                }
            });
        });

        if let Some(seq) = self.pending_sequential.clone() {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    pal.accent,
                    RichText::new(format!("Sequential · {} Layers", seq.layer_count)).strong(),
                );
                if ui.button("Load Full Rig").clicked() {
                    let nam_slot = (self.upload_slot as usize).min(NAM_BANK - 1) as u16;
                    let cab_idx = self
                        .preset
                        .modules
                        .iter()
                        .enumerate()
                        .position(|(i, m)| {
                            !opengp150_core::is_effect_empty(m.effect_id)
                                && opengp150_core::effect_category_from_id(m.effect_id, i) == 6
                        })
                        .unwrap_or(6);
                    let cab_slot = (self
                        .preset
                        .modules
                        .get(cab_idx)
                        .map(|m| m.params[opengp150_core::CAB_IR_SLOT_PARAM_IDX].round() as usize)
                        .and_then(|v| (1..=CAB_IR_BANK).contains(&v).then_some(v - 1))
                        .unwrap_or(0)) as u16;
                    let nam_nm = self.upload_name.clone();
                    let cab_nm = format!("{}_Cab", self.upload_name);
                    let is_stereo = seq.stage1_summary.out_channels == 2;
                    if self.link.is_some() {
                        self.pending_seq_cab =
                            Some((cab_slot, cab_nm, seq.stage1_cab.clone(), is_stereo));
                        self.start_lib_upload(
                            LibraryKind::Nam,
                            nam_slot,
                            nam_nm,
                            seq.stage0_opnm.clone(),
                            LibUploadPost::SequentialNam,
                        );
                    } else {
                        self.preset.modules[3].enabled = true;
                        self.preset.modules[3].params[opengp150_core::NAM_SLOT_PARAM_IDX] =
                            (nam_slot + 1) as f32;
                        self.preset.modules[6].enabled = true;
                        self.preset.modules[6].params[opengp150_core::CAB_IR_SLOT_PARAM_IDX] =
                            (cab_slot + 1) as f32;
                        if is_stereo {
                            self.preset.modules[6].params[opengp150_core::CAB_MODE_PARAM_IDX] = 1.0;
                        }
                        if let Some(s) = self.nam_slot_names.get_mut(nam_slot as usize) {
                            *s = (true, nam_nm);
                        }
                        if let Some(s) = self.cab_slot_names.get_mut(cab_slot as usize) {
                            *s = (true, cab_nm);
                        }
                        self.preset_dirty = true;
                        self.status_msg =
                            "Loaded Sequential Rig: A2-Lite -> NAM, Cab -> CAB (demo).".to_string();
                    }
                }
                if ui.button("Extract Layers").clicked()
                    && let Some(dir) = self.upload_file_path.as_ref().and_then(|p| p.parent())
                {
                    let stem = &self.upload_name;
                    let p0 = dir.join(format!("{stem}_stage0_amp.nam"));
                    let p1 = dir.join(format!("{stem}_stage1_cab.nam"));
                    match (fs::write(&p0, &seq.stage0_json), fs::write(&p1, &seq.stage1_json)) {
                        (Ok(()), Ok(())) => {
                            self.status_msg = format!(
                                "Extracted Sequential layers to {} & {}",
                                p0.display(),
                                p1.display()
                            );
                        }
                        (Err(e), _) | (_, Err(e)) => {
                            self.status_msg = format!("Layer extract failed: {e}");
                        }
                    }
                }
            });
        }

        ui.add_space(4.0);
        egui::ScrollArea::vertical().show(ui, |ui| {
            let show_count = (max_bank_slot as usize + 1).min(self.lib_slots.len());
            for s in &self.lib_slots[..show_count] {
                let long_disp = match self.lib_kind {
                    LibraryKind::Nam => self
                        .nam_slot_names
                        .get(s.index as usize)
                        .and_then(|(occ, n)| (*occ && !n.trim().is_empty()).then_some(n.as_str())),
                    LibraryKind::CabIr => self
                        .cab_slot_names
                        .get(s.index as usize)
                        .and_then(|(occ, n)| (*occ && !n.trim().is_empty()).then_some(n.as_str())),
                    LibraryKind::Alt => None,
                };
                let occ = s.occupied || long_disp.is_some();
                let disp_name = long_disp.unwrap_or(s.name.as_str());
                let selected = self.upload_slot == s.index;
                let badge = match self.lib_kind {
                    LibraryKind::CabIr => format!("IR #{:02}", s.index + 1),
                    LibraryKind::Nam => format!("NAM #{:02}", s.index + 1),
                    LibraryKind::Alt => format!("WBX #{:02}", s.index + 1),
                };
                let accent = match self.lib_kind {
                    LibraryKind::CabIr => pal.warn,
                    LibraryKind::Nam => pal.danger,
                    LibraryKind::Alt => pal.accent,
                };
                let row_resp = Frame::new()
                    .fill(if selected { pal.card_alt } else { pal.card })
                    .corner_radius(CornerRadius::same(6))
                    .stroke(Stroke::new(
                        1.0_f32,
                        if selected { pal.accent } else { pal.border },
                    ))
                    .inner_margin(Margin::symmetric(8, 5))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            Frame::new()
                                .fill(if occ {
                                    accent.linear_multiply(0.22)
                                } else {
                                    pal.bg
                                })
                                .corner_radius(CornerRadius::same(4))
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    if occ { accent } else { pal.empty },
                                ))
                                .inner_margin(Margin::symmetric(6, 2))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(&badge)
                                            .small()
                                            .strong()
                                            .color(if occ { accent } else { pal.muted }),
                                    );
                                });
                            ui.label(
                                RichText::new(if occ {
                                    truncate_label(disp_name, 34)
                                } else {
                                    "<Empty Slot>".to_string()
                                })
                                .color(if occ { pal.text } else { pal.muted })
                                .strong(),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if self.lib_kind == LibraryKind::CabIr && occ {
                                    let (rect, _) = ui.allocate_exact_size(
                                        Vec2::new(86.0, 22.0),
                                        Sense::hover(),
                                    );
                                    let p = ui.painter_at(rect);
                                    p.rect_filled(rect, 3.0, pal.canvas);
                                    p.rect_stroke(
                                        rect,
                                        3.0,
                                        Stroke::new(1.0_f32, pal.border),
                                        egui::StrokeKind::Inside,
                                    );
                                    let curve = self
                                        .cab_ir_previews
                                        .get(s.index as usize)
                                        .and_then(|c| c.as_deref());
                                    draw_mini_ir_curve(&p, rect, curve, s.index as usize, accent);
                                }
                            });
                        });
                    })
                    .response
                    .interact(Sense::click());
                if row_resp.clicked() {
                    self.upload_slot = s.index;
                }
                ui.add_space(3.0);
            }

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(6.0);
            self.render_user_fx_section(ui, pal);
        });
    }

    fn render_user_fx_section(&mut self, ui: &mut Ui, pal: Palette) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("CUSTOM C/C++ FX PLUGINS (.ogfx)").strong().color(pal.accent));
            if ui.button("Refresh FX").clicked()
                && let Some(link) = self.link.as_mut()
            {
                match link.list_user_fx() {
                    Ok(list) => {
                        self.user_fx_slots = list;
                        self.status_msg = "Refreshed 8 User FX slots.".to_string();
                    }
                    Err(e) => self.status_msg = format!("User FX list failed: {e}"),
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Slot:");
            egui::ComboBox::from_id_salt("ufx_up_slot")
                .selected_text(format!("FX #{}", self.user_fx_upload_slot + 1))
                .show_ui(ui, |ui| {
                    for s in 0..opengp150_core::USER_FX_SLOTS as u8 {
                        ui.selectable_value(&mut self.user_fx_upload_slot, s, format!("FX #{}", s + 1));
                    }
                });
            ui.label("Classify:");
            egui::ComboBox::from_id_salt("ufx_up_cat")
                .selected_text(opengp150_core::user_fx_cat_short_name(self.user_fx_upload_cat))
                .show_ui(ui, |ui| {
                    for &c in &opengp150_core::USER_FX_VALID_CATS {
                        ui.selectable_value(
                            &mut self.user_fx_upload_cat,
                            c,
                            opengp150_core::user_fx_cat_short_name(c),
                        );
                    }
                });
            ui.label("Chain:");
            egui::ComboBox::from_id_salt("ufx_assign_chain")
                .selected_text(format!("Slot {}", self.user_fx_assign_chain + 1))
                .show_ui(ui, |ui| {
                    for ch in 0..12u8 {
                        ui.selectable_value(&mut self.user_fx_assign_chain, ch, format!("Slot {}", ch + 1));
                    }
                });
            if ui.button("Upload .ogfx...").clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter("OpenGP150 Custom FX", &["ogfx"])
                    .pick_file()
            {
                match std::fs::read(&path) {
                    Ok(mut bytes) => {
                        let _ = crate::user_fx_pack::reclassify_ogfx_bytes(&mut bytes, self.user_fx_upload_cat);
                        if let Some(link) = self.link.as_mut() {
                            let s = self.user_fx_upload_slot;
                            match link.upload_user_fx(s as u16, &bytes, |_, _| {}) {
                                Ok(()) => {
                                    if let Ok(list) = link.list_user_fx() {
                                        self.user_fx_slots = list;
                                    }
                                    self.status_msg = format!(
                                        "Uploaded {} to User FX #{} [{}].",
                                        path.file_name().unwrap_or_default().to_string_lossy(),
                                        s + 1,
                                        opengp150_core::user_fx_cat_short_name(self.user_fx_upload_cat)
                                    );
                                }
                                Err(e) => self.status_msg = format!("Upload failed: {e}"),
                            }
                        } else {
                            self.status_msg = "Connect GP-150 (USB, BLE, or Virtual) to upload .ogfx.".to_string();
                        }
                    }
                    Err(e) => self.status_msg = format!("Read error: {e}"),
                }
            }
        });
        ui.add_space(4.0);
        let mut pending_classify: Option<(u8, u8)> = None;
        let mut pending_assign: Option<(u8, u8)> = None;
        let mut pending_delete: Option<u8> = None;
        let assign_ch = self.user_fx_assign_chain;
        for idx in 0..self.user_fx_slots.len() {
            let entry = self.user_fx_slots[idx];
            Frame::new()
                .fill(pal.card)
                .corner_radius(CornerRadius::same(6))
                .stroke(Stroke::new(1.0_f32, pal.border))
                .inner_margin(Margin::symmetric(8, 5))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let faulted = (entry.flags & opengp150_core::OGFX_STATUS_FLAG_FAULTED) != 0;
                        ui.label(
                            RichText::new(format!("FX #{}", idx + 1))
                                .small()
                                .strong()
                                .color(if entry.occupied { pal.accent } else { pal.muted }),
                        );
                        if entry.occupied {
                            let badge = opengp150_core::user_fx_cat_short_name(entry.category);
                            ui.label(RichText::new(format!("[{badge}]")).small().strong().color(pal.warn));
                            ui.label(RichText::new(entry.name_str()).strong().color(pal.text));
                            ui.colored_label(
                                if faulted { pal.danger } else { pal.muted },
                                if faulted {
                                    format!("{} B (FAULTED)", entry.code_len)
                                } else {
                                    format!("{} B", entry.code_len)
                                },
                            );
                            let mut cat = entry.category;
                            egui::ComboBox::from_id_salt(("ufx_row_cat", idx))
                                .width(70.0)
                                .selected_text(badge)
                                .show_ui(ui, |ui| {
                                    for &c in &opengp150_core::USER_FX_VALID_CATS {
                                        if ui
                                            .selectable_value(
                                                &mut cat,
                                                c,
                                                opengp150_core::user_fx_cat_short_name(c),
                                            )
                                            .clicked()
                                        {
                                            pending_classify = Some((idx as u8, c));
                                        }
                                    }
                                });
                            if ui.small_button(format!("Assign Ch {}", assign_ch + 1)).clicked() {
                                pending_assign = Some((idx as u8, assign_ch));
                            }
                            if ui.small_button("Delete").clicked() {
                                pending_delete = Some(idx as u8);
                            }
                        } else {
                            ui.colored_label(pal.muted, "<Empty Custom FX Slot>");
                        }
                    });
                });
            ui.add_space(2.0);
        }
        if let Some((slot, cat)) = pending_classify
            && let Some(link) = self.link.as_mut()
        {
            match link.classify_user_fx(slot, cat) {
                Ok(sum) => {
                    if let Some(dst) = self.user_fx_slots.get_mut(slot as usize) {
                        *dst = sum;
                    }
                    self.status_msg = format!(
                        "Re-classified FX #{} as {}.",
                        slot + 1,
                        opengp150_core::user_fx_cat_short_name(cat)
                    );
                }
                Err(e) => self.status_msg = format!("Classify failed: {e}"),
            }
        }
        if let Some((slot, ch)) = pending_assign
            && let Some(link) = self.link.as_mut()
        {
            match link.assign_user_fx(slot, ch) {
                Ok(_) => {
                    if let Ok(p) = link.read_preset(None) {
                        self.preset = p;
                    }
                    self.status_msg = format!("Assigned FX #{} to chain slot {}.", slot + 1, ch + 1);
                }
                Err(e) => self.status_msg = format!("Assign failed: {e}"),
            }
        }
        if let Some(slot) = pending_delete
            && let Some(link) = self.link.as_mut()
        {
            match link.delete_user_fx(slot) {
                Ok(sum) => {
                    if let Some(dst) = self.user_fx_slots.get_mut(slot as usize) {
                        *dst = sum;
                    }
                    self.status_msg = format!("Cleared User FX #{}.", slot + 1);
                }
                Err(e) => self.status_msg = format!("Delete failed: {e}"),
            }
        }
    }

    fn render_custom_fw_tab(&mut self, ui: &mut Ui, pal: Palette) {
        if self.link.is_none() {
            ui.colored_label(
                pal.muted,
                "Connect to USB-MIDI hardware flashed with OpenGP150-FW or click 'OpenGP150-FW (Virtual)' above.",
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("Launch Virtual OpenGP150-FW Now").clicked() {
                    self.connect_virtual_fw();
                }
                if ui.button("Launch Hardware Emulator").clicked()
                    && let Ok(exe) = std::env::current_exe()
                {
                    let _ = std::process::Command::new(exe).arg("--emulator").spawn();
                }
            });
            return;
        }

        if ui.button("Launch Hardware Emulator").clicked()
            && let Ok(exe) = std::env::current_exe()
        {
            let _ = std::process::Command::new(exe).arg("--emulator").spawn();
        }

        let Some(info) = self.custom_info.clone() else {
            ui.colored_label(
                pal.warn,
                "Target did not respond to OpenGP150-FW extension 0x330F0 (likely factory stock firmware).",
            );
            if ui.button("Retry OpenGP150-FW Handshake").clicked() {
                self.poll_custom_telemetry();
            }
            return;
        };

        let banner = decode_cstr(&info.banner);
        let arch = decode_cstr(&info.arch);
        ui.label(
            RichText::new(format!(
                "{banner} v{} ({arch})",
                crate::firmware::format_custom_fw_version(&info)
            ))
            .strong()
            .color(pal.ok),
        );
        ui.colored_label(
            pal.muted,
            format!(
                "GPL-3.0-only clean-room | {} Hz | {}t FIR Cab | {}-sample SAI1 TDM blocks",
                info.sample_rate, self.audio_cfg.ir_taps, info.block_samples
            ),
        );
        ui.separator();

        // Shared Cab IR Precision (44.1 kHz / 48.0 kHz) & persistent FIR Cab Length (512 / 1024 / 2048 samples)
        let is_44k_ir = self.audio_cfg.sample_rate < 46_000;
        let mut ir_taps_req: Option<u16> = None;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("IR Precision:").strong());
            if ui.selectable_label(is_44k_ir, "44.1 kHz").clicked() && !is_44k_ir {
                self.set_cab_ir_precision_44k(true);
            }
            if ui.selectable_label(!is_44k_ir, "48.0 kHz").clicked() && is_44k_ir {
                self.set_cab_ir_precision_44k(false);
            }
            ui.separator();
            ui.label(RichText::new("Cab IR Window:").strong());
            for taps in [512u16, 1024, 2048] {
                if ui
                    .selectable_label(self.audio_cfg.ir_taps == taps, format!("{taps} samples"))
                    .clicked()
                {
                    ir_taps_req = Some(taps);
                }
            }
        });
        if let Some(taps) = ir_taps_req {
            if self.set_cab_ir_taps(taps) {
                self.sync_global();
            }
        }
        ui.separator();

        ui.horizontal(|ui| {
            if ui.button("Poll Telemetry").clicked() {
                self.poll_custom_telemetry();
            }
            if ui.button("Run DSP Self-Test").clicked()
                && let Some(link) = self.link.as_mut()
            {
                match link.custom_dsp_test(None, 16) {
                    Ok(rep) => {
                        self.custom_dsp_report = Some(rep);
                        self.poll_custom_telemetry();
                        self.status_msg = format!(
                            "DSP test ran {} blocks ({} active): in RMS {:.3} -> out RMS {:.3}",
                            rep.blocks_processed, rep.active_blocks, rep.input_rms, rep.output_rms
                        );
                    }
                    Err(e) => self.status_msg = format!("DSP test failed: {e}"),
                }
            }
            let cur_bypass = self
                .custom_telemetry
                .as_ref()
                .is_some_and(|t| t.global_bypass);
            let bypass_lbl = if cur_bypass { "Global Bypass: ON" } else { "Global Bypass: OFF" };
            if ui.button(bypass_lbl).clicked()
                && let Some(link) = self.link.as_mut()
            {
                match link.custom_dsp_test(Some(!cur_bypass), 4) {
                    Ok(rep) => {
                        self.custom_dsp_report = Some(rep);
                        self.poll_custom_telemetry();
                    }
                    Err(e) => self.status_msg = format!("Bypass toggle failed: {e}"),
                }
            }
            if ui.button("8-Block Heavy DSP + NAM + Chorus + IR").clicked()
                && let Some(link) = self.link.as_mut()
            {
                for idx in [0u8, 2, 3, 5, 6, 7, 8, 9, 10] {
                    self.preset.modules[idx as usize].enabled = true;
                    let _ = link.set_fx_power(idx, true);
                }
                match link.custom_dsp_test(Some(false), 16) {
                    Ok(rep) => {
                        self.custom_dsp_report = Some(rep);
                        self.poll_custom_telemetry();
                        self.status_msg = format!(
                            "Heavy 9-block NAM + Stereo Chorus + 512t IR check passed ({} blocks).",
                            rep.blocks_processed
                        );
                    }
                    Err(e) => self.status_msg = format!("Heavy DSP test failed: {e}"),
                }
            }
            if self.custom_info.is_some()
                && self.link.as_ref().is_some_and(|l| !l.is_virtual())
                && ui.button("Reboot -> Bootloader (DFU)").clicked()
                && let Some(link) = self.link.as_mut()
            {
                match link.reboot_to_bootloader() {
                    Ok(()) => {
                        self.custom_info = None;
                        self.custom_telemetry = None;
                        self.workspace_view = WorkspaceView::System;
                        self.system_tab = SystemTab::Firmware;
                        self.status_msg = "GP-150 rebooted into USB Bootloader — ready to flash .bin.".to_string();
                    }
                    Err(e) => self.status_msg = format!("Bootloader reboot failed: {e}"),
                }
            }
        });

        if let Some(tel) = self.custom_telemetry {
            ui.add_space(6.0);
            egui::Grid::new("custom_fw_telemetry").striped(true).show(ui, |ui| {
                ui.label("SAI1 Audio Blocks");
                ui.monospace(format!("{}", tel.sai_blocks));
                ui.end_row();
                ui.label("DataXfer SPI1 TX / RX");
                ui.monospace(format!("{} / {}", tel.spi_tx_frames, tel.spi_rx_frames));
                ui.end_row();
                ui.label("MIDI SysEx RX / TX");
                ui.monospace(format!("{} / {}", tel.midi_rx_packets, tel.midi_tx_packets));
                ui.end_row();
                ui.label("Active Chain Blocks");
                ui.monospace(format!("{}/12 (mask 0x{:03x})", tel.active_blocks_mask.count_ones(), tel.active_blocks_mask));
                ui.end_row();
                ui.label("NAM / Whitebox / Cab IR");
                ui.monospace(format!(
                    "NAM: {} | WBX: {} | IR: {} samples @ {} Hz",
                    if tel.nam_active { "ON" } else { "Off" },
                    if tel.whitebox_active { "ON" } else { "Off" },
                    tel.ir_taps,
                    if tel.sample_rate_44k { "44.1k" } else { "48k" }
                ));
                ui.end_row();
                ui.label("Cortex-M7F CPU Load");
                let clk_info = self
                    .custom_nam_diag
                    .filter(|nd| nd.cpu_mhz > 0)
                    .map(|nd| {
                        let budget = ((nd.cpu_mhz as u64 * 1_000_000 * opengp150_core::AUDIO_BLOCK_SAMPLES as u64)
                            / opengp150_core::SAMPLE_RATE as u64) as u32;
                        format!(
                            " @ {} MHz ({}/{} cyc) | {}°C",
                            nd.cpu_mhz, nd.isr_cycles, budget, nd.die_temp_c
                        )
                    })
                    .unwrap_or_default();
                ui.add(
                    egui::ProgressBar::new((tel.dsp_load_pct / 100.0).clamp(0.0, 1.0)).text(format!(
                        "{:.1}% used ({:.1}% headroom){}",
                        tel.dsp_load_pct,
                        (100.0 - tel.dsp_load_pct).max(0.0),
                        clk_info
                    )),
                );
                ui.end_row();
                ui.label("Input Peak");
                ui.add(egui::ProgressBar::new(tel.input_peak.clamp(0.0, 1.0)).text(format!("{:.3}", tel.input_peak)));
                ui.end_row();
                ui.label("Output Peak");
                ui.add(egui::ProgressBar::new(tel.output_peak.clamp(0.0, 1.0)).text(format!("{:.3}", tel.output_peak)));
                ui.end_row();
                    if tel.battery_pct <= 100 {
                    ui.label("Battery");
                    ui.add(
                        egui::ProgressBar::new((tel.battery_pct as f32 / 100.0).clamp(0.0, 1.0))
                            .text(format!(
                                "{}%{}",
                                tel.battery_pct,
                                if tel.battery_charging { " (Charging)" } else { "" }
                            )),
                    );
                    ui.end_row();
                }
                if let Some(nd) = self.custom_nam_diag {
                    let eff_hz = if nd.cpu_mhz > 0 { nd.cpu_mhz as u64 * 1_000_000 } else { 600_000_000 };
                    let budget = ((eff_hz * opengp150_core::AUDIO_BLOCK_SAMPLES as u64)
                        / opengp150_core::SAMPLE_RATE as u64)
                        .max(1);
                    let pct = (nd.isr_cycles as f32 * 100.0) / (budget as f32);
                    ui.label("DWT Cycle Breakdown");
                    ui.monospace(format!(
                        "clk={}MHz total={}/{} ({pct:.1}%) pk={} skips={} | nam={} wb={} cab={} eq={} mod={} dly={} rvb={}",
                        nd.cpu_mhz,
                        nd.isr_cycles,
                        budget,
                        nd.isr_peak_cycles,
                        nd.overrun_skips,
                        nd.nam_cycles,
                        nd.wb_cycles,
                        nd.cab_cycles,
                        nd.eq_cycles,
                        nd.mod_cycles,
                        nd.delay_cycles,
                        nd.reverb_cycles,
                    ));
                    ui.end_row();
                }
            });
        }

        if let Some(rep) = self.custom_dsp_report {
            ui.add_space(6.0);
            ui.separator();
            ui.colored_label(
                pal.accent,
                format!(
                    "Last Stereo DSP Verify ({} blocks, {} FX active):",
                    rep.blocks_processed, rep.active_blocks
                ),
            );
            ui.monospace(format!(
                "IN  RMS={:.4}  PEAK={:.4}\nOUT L_RMS={:.4}  R_RMS={:.4}  PEAK={:.4}",
                rep.input_rms, rep.input_peak, rep.output_rms, rep.output_rms_r, rep.output_peak
            ));
        }
    }

    fn render_whitebox_tab(&mut self, ui: &mut Ui, pal: Palette) {
        let mut push_now = false;
        let mut sync_text_from_spec = false;
        let mut selected_builtin_fx: Option<u32> = None;

        let section_card = |ui: &mut Ui,
                            title: &str,
                            accent: Color32,
                            subtitle: Option<&str>,
                            add_body: &mut dyn FnMut(&mut Ui)| {
            Frame::new()
                .fill(pal.card)
                .corner_radius(CornerRadius::same(8))
                .stroke(Stroke::new(1.0_f32, pal.border))
                .inner_margin(Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        let (bar, _) = ui.allocate_exact_size(Vec2::new(4.0, 15.0), Sense::hover());
                        ui.painter().rect_filled(bar, CornerRadius::same(2), accent);
                        ui.label(RichText::new(title).strong().size(13.0).color(pal.text));
                        if let Some(sub) = subtitle {
                            ui.label(RichText::new(sub).small().color(pal.muted));
                        }
                    });
                    ui.add_space(6.0);
                    add_body(ui);
                });
        };

        let status_pill = |ui: &mut Ui, text: &str, fg: Color32, bg: Color32, stroke_col: Color32| {
            Frame::new()
                .fill(bg)
                .corner_radius(CornerRadius::same(10))
                .stroke(Stroke::new(1.0_f32, stroke_col))
                .inner_margin(Margin::symmetric(8, 3))
                .show(ui, |ui| {
                    ui.label(RichText::new(text).small().strong().color(fg));
                });
        };

        let active_builtin_idx = (self.whitebox.active_schematic_id as usize).min(BUILTIN_AMP_COUNT - 1);
        let active_meta = &BUILTIN_AMP_METAS[active_builtin_idx];

        // ── Card 1: Header & Amp Selector ───────────────────────────────────────
        section_card(
            ui,
            "Whitebox analog circuit modeler",
            pal.accent,
            Some("Physical multi-stage circuit modeling on AMP Slot 5"),
            &mut |ui| {
                ui.horizontal_wrapped(|ui| {
                    if self.whitebox.enabled {
                        let nm = if self.whitebox_name.trim().is_empty() {
                            "Custom Circuit"
                        } else {
                            self.whitebox_name.trim()
                        };
                        ui.label(
                            RichText::new(format!("Active on Slot 5: {nm} (Custom Whitebox)"))
                                .size(13.0)
                                .color(pal.accent),
                        );
                        ui.label(RichText::new("· Live custom DSP").size(12.0).color(pal.ok));
                    } else {
                        ui.label(
                            RichText::new(format!(
                                "Active on Slot 5: {} — {} (Built-in schematic)",
                                active_meta.short_name, active_meta.full_name
                            ))
                            .size(13.0)
                            .color(pal.text),
                        );
                        ui.label(
                            RichText::new("· Custom Whitebox bypassed")
                                .size(12.0)
                                .color(pal.muted),
                        );
                    }
                    if let Some(nd) = &self.custom_nam_diag {
                        ui.label(
                            RichText::new(format!("· Live FW: {} cyc/blk", nd.wb_cycles))
                                .size(12.0)
                                .color(pal.muted),
                        );
                    }
                });

                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .checkbox(&mut self.whitebox.enabled, "Enable on AMP (Slot 5)")
                        .changed()
                    {
                        if self.whitebox.enabled {
                            self.preset.modules[4].enabled = true;
                            self.whitebox_inspect_choice = BUILTIN_AMP_COUNT;
                        } else {
                            let idx = (self.whitebox.active_schematic_id as usize)
                                .min(BUILTIN_AMP_COUNT - 1);
                            self.whitebox_inspect_choice = idx;
                            let fx_id = effect_id_for_model(4, idx);
                            self.preset.modules[4].effect_id = fx_id;
                            self.preset.modules[4].enabled = true;
                            selected_builtin_fx = Some(fx_id);
                        }
                        push_now = true;
                        sync_text_from_spec = true;
                    }
                    ui.separator();
                    ui.label(RichText::new("Quick Seeds:").small().color(pal.muted));
                    for (idx, lbl) in [
                        (0u8, "Brit Gold 50"),
                        (1u8, "Vintage 5E3"),
                        (2u8, "Modern 4S"),
                        (3u8, "Asym OD"),
                        (4u8, "Ge Fuzz"),
                    ] {
                        if ui.button(lbl).clicked() {
                            let keep_en = self.whitebox.enabled;
                            let keep_schem = self.whitebox.active_schematic_id;
                            self.whitebox = WhiteboxSpec::preset(idx);
                            self.whitebox.enabled = keep_en;
                            self.whitebox.active_schematic_id = keep_schem;
                            self.whitebox_name = self.whitebox.name_str().to_string();
                            self.whitebox_inspect_choice = BUILTIN_AMP_COUNT;
                            push_now = true;
                            sync_text_from_spec = true;
                        }
                    }
                });

                ui.add_space(6.0);
                ui.label(
                    RichText::new("16 Built-In Schematic Amps (by Category):")
                        .small()
                        .strong()
                        .color(pal.muted),
                );
                ui.add_space(3.0);
                const WB_CATS: [AmpCategory; 5] = [
                    AmpCategory::Clean,
                    AmpCategory::Crunch,
                    AmpCategory::HighGain,
                    AmpCategory::Bass,
                    AmpCategory::Acoustic,
                ];
                for ac in WB_CATS {
                    ui.horizontal_wrapped(|ui| {
                        ui.allocate_ui_with_layout(
                            Vec2::new(72.0, 22.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.set_width(72.0);
                                ui.label(
                                    RichText::new(format!("{}:", amp_category_label(ac)))
                                        .small()
                                        .strong()
                                        .color(pal.muted),
                                );
                            },
                        );
                        for (idx, meta) in BUILTIN_AMP_METAS.iter().enumerate() {
                            if amp_category(idx) != ac {
                                continue;
                            }
                            let is_active_on_slot4 =
                                !self.whitebox.enabled && idx == active_builtin_idx;
                            let is_inspected = self.whitebox_inspect_choice == idx;
                            let (fill, stroke_col, txt_col) = if is_active_on_slot4 {
                                (pal.accent, pal.accent, wcag_contrast_fg(pal.accent))
                            } else if is_inspected {
                                (pal.card_alt, pal.accent, pal.accent)
                            } else {
                                (pal.card_alt, pal.border, pal.text)
                            };
                            let btn = egui::Button::new(
                                RichText::new(meta.short_name)
                                    .small()
                                    .strong()
                                    .color(txt_col),
                            )
                            .fill(fill)
                            .stroke(Stroke::new(
                                if is_active_on_slot4 || is_inspected { 1.5_f32 } else { 1.0_f32 },
                                stroke_col,
                            ))
                            .corner_radius(CornerRadius::same(6));
                            if ui
                                .add(btn)
                                .on_hover_text(format!(
                                    "{} — {} [{}] ({}x OS, ~{} cyc/blk)",
                                    meta.short_name,
                                    meta.full_name,
                                    amp_category_label(ac),
                                    meta.oversampling,
                                    meta.est_total_cycles_64
                                ))
                                .clicked()
                            {
                                self.status_msg = apply_whitebox_builtin_click(
                                    &mut self.whitebox,
                                    &mut self.whitebox_name,
                                    &mut self.whitebox_inspect_choice,
                                    &mut self.preset.modules[4],
                                    idx,
                                    self.whitebox_auto_seed,
                                );
                                if !self.whitebox_auto_seed {
                                    selected_builtin_fx = Some(self.preset.modules[4].effect_id);
                                }
                                push_now = true;
                                sync_text_from_spec = true;
                            }
                        }
                    });
                }
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let seed_btn = egui::Button::new(
                        RichText::new("Seed Custom from Inspected")
                            .small()
                            .strong()
                            .color(pal.accent),
                    )
                    .fill(pal.card_alt)
                    .stroke(Stroke::new(1.5_f32, pal.accent))
                    .corner_radius(CornerRadius::same(6));
                    if ui
                        .add(seed_btn)
                        .on_hover_text(
                            "Copy the selected schematic amp into Custom Whitebox sliders & enable live custom DSP on Slot 4.",
                        )
                        .clicked()
                    {
                        self.status_msg = apply_whitebox_seed_from_inspected(
                            &mut self.whitebox,
                            &mut self.whitebox_name,
                            &mut self.whitebox_inspect_choice,
                            &mut self.preset.modules[4],
                        );
                        push_now = true;
                        sync_text_from_spec = true;
                    }

                    ui.checkbox(&mut self.whitebox_auto_seed, "Auto-seed on click")
                        .on_hover_text(
                            "When enabled, clicking any of the 16 built-in schematic buttons immediately seeds Custom Whitebox sliders and activates custom mode.",
                        );
                });

                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Model Name:").color(pal.muted));
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut self.whitebox_name)
                                .desired_width(150.0)
                                .char_limit(15),
                        )
                        .changed()
                    {
                        self.whitebox.set_name(&self.whitebox_name);
                        sync_text_from_spec = true;
                    }
                    ui.add_space(8.0);
                    ui.label(RichText::new("Topology:").color(pal.muted));
                    let cur_topo = WhiteboxTopology::from_u8(self.whitebox.topology);
                    egui::ComboBox::from_id_salt("whitebox_topo_header")
                        .selected_text(cur_topo.label())
                        .show_ui(ui, |ui| {
                            for t in 0u8..5 {
                                let topo = WhiteboxTopology::from_u8(t);
                                if ui
                                    .selectable_value(&mut self.whitebox.topology, t, topo.label())
                                    .changed()
                                {
                                    push_now = true;
                                    sync_text_from_spec = true;
                                }
                            }
                        });
                });
            },
        );

        ui.add_space(10.0);

        // ── Card 2: Interactive Signal-Flow Diagram ─────────────────────────────
        section_card(
            ui,
            "INTERACTIVE SIGNAL-FLOW DIAGRAM",
            pal.amp_mix,
            Some("Reorder custom DSP stages live with ◀ / ▶ or pick a routing preset"),
            &mut |ui| {
                let cur_preset = self.whitebox.routing_preset();
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Routing Preset:").small().color(pal.muted));
                    for (preset, lbl, tip) in [
                        (
                            WhiteboxRoutingPreset::Classic,
                            "Classic",
                            "Pre -> Preamp -> Tone Stack -> Power/Tx",
                        ),
                        (
                            WhiteboxRoutingPreset::MidStack,
                            "Mid-Stack",
                            "Pre -> Gain Stage 1 -> Tone Stack -> Gain Stage 2 -> Power/Tx",
                        ),
                        (
                            WhiteboxRoutingPreset::PreStack,
                            "EQ -> Gain",
                            "Pre -> Tone Stack -> Preamp -> Power/Tx (pre-distortion tone shaping)",
                        ),
                        (
                            WhiteboxRoutingPreset::PostPreampEq,
                            "Gain -> EQ",
                            "Preamp -> Pre-EQ -> Tone Stack -> Power/Tx (post-gain shaping)",
                        ),
                    ] {
                        let active = cur_preset == preset;
                        let btn = egui::Button::new(
                            RichText::new(lbl)
                                .small()
                                .strong()
                                .color(if active { pal.canvas } else { pal.text }),
                        )
                        .fill(if active { pal.accent } else { pal.card_alt })
                        .stroke(Stroke::new(1.0_f32, if active { pal.accent } else { pal.border }))
                        .corner_radius(CornerRadius::same(6));
                        if ui.add(btn).on_hover_text(tip).clicked() {
                            self.whitebox.set_routing_preset(preset);
                            push_now = true;
                            sync_text_from_spec = true;
                        }
                    }
                    if cur_preset == WhiteboxRoutingPreset::Custom {
                        status_pill(ui, "Custom Order", pal.amp_mix, pal.card_alt, pal.amp_mix);
                    }
                    if self.whitebox.mid_stack_split {
                        status_pill(
                            ui,
                            "Split Gain: S1 -> Tone Stack -> S2",
                            pal.accent,
                            pal.card_alt,
                            pal.accent,
                        );
                    }
                });

                ui.add_space(8.0);
                let order = self.whitebox.routing_order;
                let mut swap_req: Option<(usize, usize)> = None;

                let draw_arrow = |ui: &mut Ui| {
                    let (ar, _) = ui.allocate_exact_size(Vec2::new(20.0, 62.0), Sense::hover());
                    let p = ui.painter_at(ar);
                    let mid_y = ar.center().y;
                    let st_wire = Stroke::new(1.6_f32, pal.wire);
                    p.line_segment(
                        [Pos2::new(ar.left() + 1.0, mid_y), Pos2::new(ar.right() - 2.0, mid_y)],
                        st_wire,
                    );
                    p.line_segment(
                        [Pos2::new(ar.right() - 6.0, mid_y - 4.0), Pos2::new(ar.right() - 2.0, mid_y)],
                        st_wire,
                    );
                    p.line_segment(
                        [Pos2::new(ar.right() - 6.0, mid_y + 4.0), Pos2::new(ar.right() - 2.0, mid_y)],
                        st_wire,
                    );
                };

                egui::ScrollArea::horizontal()
                    .id_salt("whitebox_routing_diagram_scroll")
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            Frame::new()
                                .fill(pal.card_alt)
                                .corner_radius(CornerRadius::same(6))
                                .stroke(Stroke::new(1.0_f32, pal.border))
                                .inner_margin(Margin::symmetric(10, 18))
                                .show(ui, |ui| {
                                    ui.label(RichText::new("INPUT").small().strong().color(pal.muted));
                                });
                            draw_arrow(ui);

                            for (pos, &stage_id) in order.iter().enumerate() {
                                let stage_accent = match stage_id {
                                    WB_STAGE_PRE => pal.ok,
                                    WB_STAGE_PREAMP => pal.danger,
                                    WB_STAGE_TONESTACK => pal.accent,
                                    WB_STAGE_POWER => pal.warn,
                                    _ => pal.accent,
                                };
                                let stage_summary = match stage_id {
                                    WB_STAGE_PRE => format!(
                                        "HPF {:.0}Hz | Brt {:+.1}dB",
                                        self.whitebox.pre_hpf_hz, self.whitebox.bright_db
                                    ),
                                    WB_STAGE_PREAMP => {
                                        let split_tag = if self.whitebox.mid_stack_split {
                                            " (Split)"
                                        } else {
                                            ""
                                        };
                                        format!(
                                            "Gain {:.1}dB | {:.1}x{split_tag}",
                                            self.whitebox.drive_db, self.whitebox.hardness
                                        )
                                    }
                                    WB_STAGE_TONESTACK => format!(
                                        "B{:.0} M{:.0} T{:.0} P{:.0}",
                                        self.whitebox.bass,
                                        self.whitebox.mid,
                                        self.whitebox.treble,
                                        self.whitebox.presence
                                    ),
                                    WB_STAGE_POWER => format!(
                                        "Sag {:.2} | Tx {:.2} | {:+.1}dB",
                                        self.whitebox.psu_sag,
                                        self.whitebox.tx_sat,
                                        self.whitebox.level_db
                                    ),
                                    _ => String::new(),
                                };

                                Frame::new()
                                    .fill(pal.card_alt)
                                    .corner_radius(CornerRadius::same(6))
                                    .stroke(Stroke::new(1.2_f32, stage_accent))
                                    .inner_margin(Margin::symmetric(9, 7))
                                    .show(ui, |ui| {
                                        ui.vertical(|ui| {
                                            ui.set_min_width(156.0);
                                            ui.set_max_width(184.0);
                                            let (top_bar, _) = ui.allocate_exact_size(
                                                Vec2::new(156.0, 3.0),
                                                Sense::hover(),
                                            );
                                            ui.painter().rect_filled(
                                                top_bar,
                                                CornerRadius::same(2),
                                                stage_accent,
                                            );
                                            ui.add_space(4.0);
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(format!("{}.", pos + 1))
                                                        .small()
                                                        .strong()
                                                        .color(stage_accent),
                                                );
                                                ui.label(
                                                    RichText::new(whitebox_stage_label(stage_id))
                                                        .small()
                                                        .strong()
                                                        .color(pal.text),
                                                );
                                            });
                                            ui.label(
                                                RichText::new(stage_summary)
                                                    .monospace()
                                                    .size(10.0)
                                                    .color(pal.muted),
                                            );
                                            ui.add_space(4.0);
                                            ui.horizontal(|ui| {
                                                if ui
                                                    .add_enabled(pos > 0, egui::Button::new("◀").small())
                                                    .on_hover_text("Move stage earlier in signal chain")
                                                    .clicked()
                                                {
                                                    swap_req = Some((pos, pos - 1));
                                                }
                                                if ui
                                                    .add_enabled(pos < 3, egui::Button::new("▶").small())
                                                    .on_hover_text("Move stage later in signal chain")
                                                    .clicked()
                                                {
                                                    swap_req = Some((pos, pos + 1));
                                                }
                                            });
                                        });
                                    });
                                draw_arrow(ui);
                            }

                            Frame::new()
                                .fill(pal.card_alt)
                                .corner_radius(CornerRadius::same(6))
                                .stroke(Stroke::new(1.0_f32, pal.border))
                                .inner_margin(Margin::symmetric(10, 18))
                                .show(ui, |ui| {
                                    ui.label(RichText::new("OUT").small().strong().color(pal.muted));
                                });
                        });
                    });

                if let Some((a, b)) = swap_req {
                    self.whitebox.swap_routing_stages(a, b);
                    push_now = true;
                    sync_text_from_spec = true;
                }
            },
        );

        ui.add_space(10.0);

        // ── Cards A–D: Responsive 2x2 Parameter Grid (wide >= 760px) or 1-Col Stack ──
        let avail_w = ui.available_width();
        let wide_2col = avail_w >= 760.0;

        let wb_def = WhiteboxSpec::preset(0);
        let render_card_a = |ui: &mut Ui,
                             spec: &mut WhiteboxSpec,
                             sync_flag: &mut bool,
                             push_flag: &mut bool| {
            section_card(
                ui,
                "A · PRE-EQ & INPUT CONDITIONING",
                pal.ok,
                Some("Input coupling filter & bright pre-emphasis (double-click slider to reset)"),
                &mut |ui| {
                    egui::Grid::new("wb_card_a_grid")
                        .num_columns(2)
                        .spacing(Vec2::new(10.0, 6.0))
                        .show(ui, |ui| {
                            ui.label(RichText::new("Input Tight HPF").color(pal.text));
                            let r1 = resettable_slider(
                                ui,
                                &mut spec.pre_hpf_hz,
                                20.0..=1200.0,
                                wb_def.pre_hpf_hz,
                                " Hz",
                            );
                            if r1.changed() {
                                *sync_flag = true;
                            }
                            if widget_committed(&r1) || r1.double_clicked() {
                                *push_flag = true;
                            }
                            ui.end_row();

                            ui.label(RichText::new("Bright Cap Pre-Emp").color(pal.text));
                            let r2 = resettable_slider(
                                ui,
                                &mut spec.bright_db,
                                -6.0..=12.0,
                                wb_def.bright_db,
                                " dB",
                            );
                            if r2.changed() {
                                *sync_flag = true;
                            }
                            if widget_committed(&r2) || r2.double_clicked() {
                                *push_flag = true;
                            }
                            ui.end_row();
                        });
                },
            );
        };

        let render_card_b = |ui: &mut Ui,
                             spec: &mut WhiteboxSpec,
                             sync_flag: &mut bool,
                             push_flag: &mut bool| {
            section_card(
                ui,
                "B · PREAMP GAIN & CLIPPING",
                pal.danger,
                Some("Nonlinear stage drive, bias symmetry & Miller LPF"),
                &mut |ui| {
                    egui::Grid::new("wb_card_b_grid")
                        .num_columns(2)
                        .spacing(Vec2::new(10.0, 6.0))
                        .show(ui, |ui| {
                            let mut row = |lbl: &str,
                                           v: &mut f32,
                                           rng: std::ops::RangeInclusive<f32>,
                                           def: f32,
                                           suf: &str| {
                                ui.label(RichText::new(lbl).color(pal.text));
                                let r = resettable_slider(ui, v, rng, def, suf);
                                if r.changed() {
                                    *sync_flag = true;
                                }
                                if widget_committed(&r) || r.double_clicked() {
                                    *push_flag = true;
                                }
                                ui.end_row();
                            };
                            row("Preamp Gain", &mut spec.drive_db, 0.0..=48.0, wb_def.drive_db, " dB");
                            row("Bias Asymmetry", &mut spec.bias_asym, -1.0..=1.0, wb_def.bias_asym, "");
                            row("Knee Hardness", &mut spec.hardness, 0.2..=4.0, wb_def.hardness, "x");
                            row(
                                "Miller Cap LPF",
                                &mut spec.miller_lpf_hz,
                                1200.0..=18000.0,
                                wb_def.miller_lpf_hz,
                                " Hz",
                            );

                            ui.label(RichText::new("Topology").color(pal.text));
                            let cur_topo = WhiteboxTopology::from_u8(spec.topology);
                            egui::ComboBox::from_id_salt("whitebox_topo_card_b")
                                .selected_text(cur_topo.label())
                                .show_ui(ui, |ui| {
                                    for t in 0u8..5 {
                                        let topo = WhiteboxTopology::from_u8(t);
                                        if ui
                                            .selectable_value(&mut spec.topology, t, topo.label())
                                            .changed()
                                        {
                                            *push_flag = true;
                                            *sync_flag = true;
                                        }
                                    }
                                });
                            ui.end_row();
                        });
                },
            );
        };

        let render_card_c = |ui: &mut Ui,
                             spec: &mut WhiteboxSpec,
                             sync_flag: &mut bool,
                             push_flag: &mut bool| {
            section_card(
                ui,
                "C · TONE STACK EQ",
                pal.accent,
                Some("3-band interactive passive network & presence"),
                &mut |ui| {
                    egui::Grid::new("wb_card_c_grid")
                        .num_columns(2)
                        .spacing(Vec2::new(10.0, 6.0))
                        .show(ui, |ui| {
                            let mut row = |lbl: &str, v: &mut f32, def: f32| {
                                ui.label(RichText::new(lbl).color(pal.text));
                                let r = resettable_slider(ui, v, 0.0..=100.0, def, "%");
                                if r.changed() {
                                    *sync_flag = true;
                                }
                                if widget_committed(&r) || r.double_clicked() {
                                    *push_flag = true;
                                }
                                ui.end_row();
                            };
                            row("Tone Bass", &mut spec.bass, wb_def.bass);
                            row("Tone Mid", &mut spec.mid, wb_def.mid);
                            row("Tone Treble", &mut spec.treble, wb_def.treble);
                            row("Tone Presence", &mut spec.presence, wb_def.presence);
                        });
                },
            );
        };

        let render_card_d = |ui: &mut Ui,
                             spec: &mut WhiteboxSpec,
                             sync_flag: &mut bool,
                             push_flag: &mut bool| {
            section_card(
                ui,
                "D · POWER AMP, SAG & OUTPUT",
                pal.warn,
                Some("Rectifier B+ sag, output transformer saturation & trim"),
                &mut |ui| {
                    egui::Grid::new("wb_card_d_grid")
                        .num_columns(2)
                        .spacing(Vec2::new(10.0, 6.0))
                        .show(ui, |ui| {
                            let mut row = |lbl: &str,
                                           v: &mut f32,
                                           rng: std::ops::RangeInclusive<f32>,
                                           def: f32,
                                           suf: &str| {
                                ui.label(RichText::new(lbl).color(pal.text));
                                let r = resettable_slider(ui, v, rng, def, suf);
                                if r.changed() {
                                    *sync_flag = true;
                                }
                                if widget_committed(&r) || r.double_clicked() {
                                    *push_flag = true;
                                }
                                ui.end_row();
                            };
                            row("PSU Rectifier Sag", &mut spec.psu_sag, 0.0..=1.0, wb_def.psu_sag, "");
                            row("Output Tx Sat", &mut spec.tx_sat, 0.0..=1.0, wb_def.tx_sat, "");
                            row("Dry / Wet Mix", &mut spec.mix, 0.0..=100.0, wb_def.mix, "%");
                            row("Output Trim", &mut spec.level_db, -24.0..=18.0, wb_def.level_db, " dB");
                        });
                },
            );
        };

        if wide_2col {
            ui.columns(2, |cols| {
                render_card_a(
                    &mut cols[0],
                    &mut self.whitebox,
                    &mut sync_text_from_spec,
                    &mut push_now,
                );
                render_card_b(
                    &mut cols[1],
                    &mut self.whitebox,
                    &mut sync_text_from_spec,
                    &mut push_now,
                );
            });
            ui.add_space(10.0);
            ui.columns(2, |cols| {
                render_card_c(
                    &mut cols[0],
                    &mut self.whitebox,
                    &mut sync_text_from_spec,
                    &mut push_now,
                );
                render_card_d(
                    &mut cols[1],
                    &mut self.whitebox,
                    &mut sync_text_from_spec,
                    &mut push_now,
                );
            });
        } else {
            render_card_a(ui, &mut self.whitebox, &mut sync_text_from_spec, &mut push_now);
            ui.add_space(8.0);
            render_card_b(ui, &mut self.whitebox, &mut sync_text_from_spec, &mut push_now);
            ui.add_space(8.0);
            render_card_c(ui, &mut self.whitebox, &mut sync_text_from_spec, &mut push_now);
            ui.add_space(8.0);
            render_card_d(ui, &mut self.whitebox, &mut sync_text_from_spec, &mut push_now);
        }

        if sync_text_from_spec {
            self.whitebox_text = export_whitebox_netlist_text(&self.whitebox);
            self.whitebox_text_err = None;
        }

        ui.add_space(10.0);

        // ── Card E: .amp Netlist Config ─────────────────────────────────────────
        section_card(
            ui,
            "E · WHITEBOX NETLIST CONFIG (.amp)",
            pal.accent,
            Some("Live-synced [routing], [amp], [preamp], [power], [tonestack], [output] INI"),
            &mut |ui| {
                ui.horizontal_wrapped(|ui| {
                    if let Some(err) = &self.whitebox_text_err {
                        ui.colored_label(pal.danger, err);
                    } else {
                        ui.colored_label(pal.ok, "Valid Whitebox Netlist syntax");
                    }
                });
                ui.add_space(4.0);
                let text_resp = ui.add(
                    egui::TextEdit::multiline(&mut self.whitebox_text)
                        .code_editor()
                        .desired_rows(12)
                        .desired_width(f32::INFINITY),
                );
                if text_resp.changed() {
                    self.whitebox_text_err = parse_whitebox_netlist_text(&self.whitebox_text).err();
                }

                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Apply Text -> Live FW").clicked() {
                        match parse_whitebox_netlist_text(&self.whitebox_text) {
                            Ok(spec) => {
                                self.whitebox_name = spec.name_str().to_string();
                                self.whitebox = spec;
                                self.whitebox_inspect_choice = if self.whitebox.enabled {
                                    BUILTIN_AMP_COUNT
                                } else {
                                    (self.whitebox.active_schematic_id as usize)
                                        .min(BUILTIN_AMP_COUNT - 1)
                                };
                                self.whitebox_text = export_whitebox_netlist_text(&self.whitebox);
                                self.whitebox_text_err = None;
                                push_now = true;
                                self.status_msg = format!(
                                    "Applied Whitebox text config '{}'.",
                                    self.whitebox_name
                                );
                            }
                            Err(e) => {
                                self.whitebox_text_err = Some(e.clone());
                                self.status_msg = format!("Whitebox text error: {e}");
                            }
                        }
                    }
                    if ui.button("Reset Text from Sliders").clicked() {
                        self.whitebox.set_name(&self.whitebox_name);
                        self.whitebox_text = export_whitebox_netlist_text(&self.whitebox);
                        self.whitebox_text_err = None;
                    }
                    if ui.button("Push Live to Firmware").clicked() {
                        push_now = true;
                    }
                    if ui.button("Save to Alt Slot").clicked() {
                        self.whitebox.set_name(&self.whitebox_name);
                        self.whitebox.enabled = true;
                        let mut payload = [0u8; OWBX_WIRE_LEN];
                        self.whitebox.encode(&mut payload);
                        if self.link.is_some() {
                            let name = self.whitebox_name.clone();
                            self.start_lib_upload(
                                LibraryKind::Alt,
                                self.upload_slot,
                                name,
                                payload.to_vec(),
                                LibUploadPost::Whitebox,
                            );
                        } else {
                            self.status_msg =
                                "Connect firmware or Virtual Engine to save Whitebox slot."
                                    .to_string();
                        }
                    }
                    if ui.button("Export .amp Text...").clicked()
                        && let Some(path) = rfd::FileDialog::new()
                            .set_file_name(format!(
                                "{}.amp",
                                self.whitebox_name.replace(' ', "_")
                            ))
                            .save_file()
                    {
                        let txt = export_whitebox_netlist_text(&self.whitebox);
                        match fs::write(&path, txt) {
                            Ok(()) => {
                                self.status_msg = format!(
                                    "Exported Whitebox Netlist config to {}",
                                    path.display()
                                )
                            }
                            Err(e) => self.status_msg = format!("Export failed: {e}"),
                        }
                    }
                    if ui.button("Export .json...").clicked()
                        && let Some(path) = rfd::FileDialog::new()
                            .set_file_name(format!(
                                "{}.wbx.json",
                                self.whitebox_name.replace(' ', "_")
                            ))
                            .save_file()
                    {
                        let json = export_whitebox_json(&self.whitebox);
                        match fs::write(&path, json) {
                            Ok(()) => {
                                self.status_msg =
                                    format!("Exported Whitebox model to {}", path.display())
                            }
                            Err(e) => self.status_msg = format!("Export failed: {e}"),
                        }
                    }
                    if ui.button("Import .amp/.txt/.json/.wbx...").clicked()
                        && let Some(path) = rfd::FileDialog::new()
                            .add_filter("Whitebox Netlist Model", &["amp", "txt", "json", "wbx"])
                            .pick_file()
                    {
                        match fs::read(&path)
                            .map_err(|e| e.to_string())
                            .and_then(|b| prepare_whitebox_effect(&b))
                            .and_then(|owbx| {
                                WhiteboxSpec::decode(&owbx)
                                    .ok_or_else(|| "decode failed".to_string())
                            })
                        {
                            Ok(spec) => {
                                self.whitebox_name = spec.name_str().to_string();
                                self.whitebox = spec;
                                self.whitebox_inspect_choice = if self.whitebox.enabled {
                                    BUILTIN_AMP_COUNT
                                } else {
                                    (self.whitebox.active_schematic_id as usize)
                                        .min(BUILTIN_AMP_COUNT - 1)
                                };
                                self.whitebox_text = export_whitebox_netlist_text(&self.whitebox);
                                self.whitebox_text_err = None;
                                push_now = true;
                                self.status_msg =
                                    format!("Loaded Whitebox '{}'.", self.whitebox_name);
                            }
                            Err(e) => self.status_msg = format!("Whitebox import failed: {e}"),
                        }
                    }
                });
            },
        );

        ui.add_space(10.0);

        // ── Card F: Whitebox Circuit Inspector (Netlist & M7F Cycles) ───────────
        section_card(
            ui,
            "F · WHITEBOX CIRCUIT INSPECTOR (NETLIST & M7F CYCLES)",
            pal.amp_mix,
            Some("Physical stage topology, derived RC/bias points & Cortex-M7F cycle estimates"),
            &mut |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (idx, meta) in BUILTIN_AMP_METAS.iter().enumerate() {
                        let selected = self.whitebox_inspect_choice == idx;
                        let btn = egui::Button::new(
                            RichText::new(meta.short_name)
                                .small()
                                .strong()
                                .color(if selected { pal.canvas } else { pal.text }),
                        )
                        .fill(if selected { pal.accent } else { pal.card_alt })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if selected { pal.accent } else { pal.border },
                        ))
                        .corner_radius(CornerRadius::same(6));
                        if ui.add(btn).clicked() {
                            self.whitebox_inspect_choice = idx;
                        }
                    }
                    let custom_selected = self.whitebox_inspect_choice >= BUILTIN_AMP_COUNT;
                    let custom_btn = egui::Button::new(
                        RichText::new("Custom .amp / Sliders")
                            .small()
                            .strong()
                            .color(if custom_selected { pal.canvas } else { pal.text }),
                    )
                    .fill(if custom_selected { pal.accent } else { pal.card_alt })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if custom_selected { pal.accent } else { pal.border },
                    ))
                    .corner_radius(CornerRadius::same(6));
                    if ui.add(custom_btn).clicked() {
                        self.whitebox_inspect_choice = BUILTIN_AMP_COUNT;
                    }
                });

                let report = if self.whitebox_inspect_choice < BUILTIN_AMP_COUNT {
                    inspect_builtin_whitebox(self.whitebox_inspect_choice)
                } else {
                    inspect_custom_whitebox(&self.whitebox)
                };

                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(
                        pal.text,
                        RichText::new(format!(
                            "{} | {}x OS | Est. {} cyc/blk ({:.1}% M7F @ 600MHz)",
                            report.title,
                            report.oversampling,
                            report.est_total_cycles_64,
                            report.est_cpu_pct
                        ))
                        .small()
                        .strong(),
                    );
                    if let Some(nd) = &self.custom_nam_diag {
                        ui.colored_label(
                            pal.ok,
                            RichText::new(format!("| Live M7F: {} cyc/blk", nd.wb_cycles)).small(),
                        );
                    }
                });
                ui.colored_label(
                    pal.muted,
                    RichText::new(format!("Topology: {}", report.topology)).small(),
                );
                ui.add_space(6.0);

                // Visual horizontal Stage-by-Stage Schematic Chain (100% dynamic pal tokens)
                egui::ScrollArea::horizontal()
                    .id_salt("whitebox_stage_chain_scroll")
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for (si, st) in report.stages.iter().enumerate() {
                                let stage_col = match si % 4 {
                                    0 => pal.accent,
                                    1 => pal.warn,
                                    2 => pal.danger,
                                    _ => pal.ok,
                                };
                                Frame::new()
                                    .fill(pal.card_alt)
                                    .corner_radius(CornerRadius::same(6))
                                    .stroke(Stroke::new(1.0_f32, stage_col))
                                    .inner_margin(Margin::symmetric(8, 6))
                                    .show(ui, |ui| {
                                        ui.vertical(|ui| {
                                            ui.set_min_width(146.0);
                                            ui.set_max_width(184.0);
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(format!("S{}", st.index))
                                                        .small()
                                                        .strong()
                                                        .color(stage_col),
                                                );
                                                ui.label(
                                                    RichText::new(truncate_label(&st.name, 17))
                                                        .small()
                                                        .strong()
                                                        .color(pal.text),
                                                );
                                            });
                                            ui.label(
                                                RichText::new(truncate_label(&st.components, 26))
                                                    .monospace()
                                                    .size(10.0)
                                                    .color(pal.muted),
                                            );
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(truncate_label(&st.fc_or_bias, 20))
                                                        .size(10.0)
                                                        .color(pal.ok),
                                                );
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(egui::Align::Center),
                                                    |ui| {
                                                        ui.label(
                                                            RichText::new(format!(
                                                                "{}c",
                                                                st.est_cycles_64
                                                            ))
                                                            .monospace()
                                                            .size(9.5)
                                                            .color(pal.muted),
                                                        );
                                                    },
                                                );
                                            });
                                        });
                                    });
                                if si + 1 < report.stages.len() {
                                    let (ar, _) = ui
                                        .allocate_exact_size(Vec2::new(18.0, 48.0), Sense::hover());
                                    let p = ui.painter_at(ar);
                                    let mid_y = ar.center().y;
                                    let st_wire = Stroke::new(1.5_f32, pal.wire);
                                    p.line_segment(
                                        [
                                            Pos2::new(ar.left() + 1.0, mid_y),
                                            Pos2::new(ar.right() - 2.0, mid_y),
                                        ],
                                        st_wire,
                                    );
                                    p.line_segment(
                                        [
                                            Pos2::new(ar.right() - 6.0, mid_y - 4.0),
                                            Pos2::new(ar.right() - 2.0, mid_y),
                                        ],
                                        st_wire,
                                    );
                                    p.line_segment(
                                        [
                                            Pos2::new(ar.right() - 6.0, mid_y + 4.0),
                                            Pos2::new(ar.right() - 2.0, mid_y),
                                        ],
                                        st_wire,
                                    );
                                }
                            }
                        });
                    });

                ui.add_space(8.0);
                // Full unclipped stage table (scrolls smoothly with the single outer page ScrollArea)
                egui::Grid::new("whitebox_inspector_grid")
                    .striped(true)
                    .spacing(Vec2::new(12.0, 5.0))
                    .show(ui, |ui| {
                        ui.label(RichText::new("#").strong().color(pal.accent));
                        ui.label(RichText::new("Stage").strong().color(pal.accent));
                        ui.label(RichText::new("Primitive").strong().color(pal.accent));
                        ui.label(RichText::new("Components").strong().color(pal.accent));
                        ui.label(RichText::new("Derived fc / Bias").strong().color(pal.accent));
                        ui.label(RichText::new("Cyc").strong().color(pal.accent));
                        ui.end_row();
                        for st in &report.stages {
                            ui.monospace(format!("{}", st.index));
                            ui.label(RichText::new(&st.name).color(pal.text));
                            ui.monospace(&st.primitive);
                            ui.monospace(&st.components);
                            ui.label(RichText::new(&st.fc_or_bias).color(pal.muted));
                            ui.monospace(format!("{}", st.est_cycles_64));
                            ui.end_row();
                        }
                    });
            },
        );

        ui.add_space(12.0);

        if let Some(amp_fx_id) = selected_builtin_fx
            && let Some(link) = self.link.as_mut()
        {
            let _ = link.select_fx(4, amp_fx_id);
            let _ = link.set_fx_power(4, true);
        }

        if push_now {
            self.whitebox.set_name(&self.whitebox_name);
            if let Some(link) = self.link.as_mut() {
                match link.set_whitebox(&self.whitebox) {
                    Ok(ack) => {
                        self.status_msg = apply_whitebox_fw_ack(
                            &mut self.whitebox,
                            &self.whitebox_name,
                            &mut self.preset.modules[4],
                            ack,
                        );
                        self.whitebox_text = export_whitebox_netlist_text(&self.whitebox);
                        self.whitebox_text_err = None;
                        self.poll_custom_telemetry();
                    }
                    Err(e) => self.status_msg = format!("Whitebox update failed: {e}"),
                }
            }
        }
    }

    fn installed_fw_version(&self) -> Option<String> {
        if self.link.is_none() {
            return None;
        }
        self.custom_info
            .as_ref()
            .map(crate::firmware::format_custom_fw_version)
    }

    fn sync_ota_state_with_cached_release(&mut self) {
        self.ota_release = None;
        self.ota_state = match self.installed_fw_version() {
            Some(ver) => {
                if let Some(rel) = self.ota_latest_release.clone() {
                    let (bid, gh) = self
                        .custom_info
                        .as_ref()
                        .map(|i| (i.build_id, i.git_hash_opt().map(|s| s.to_string())))
                        .unwrap_or((0, None));
                    let next = crate::ota::evaluate_ota_check_with_identity(
                        &ver,
                        bid,
                        gh.as_deref(),
                        Ok(rel),
                    );
                    if let crate::ota::OtaCheckState::UpdateAvailable { release, .. } = &next {
                        self.ota_release = Some(release.clone());
                    }
                    next
                } else {
                    crate::ota::OtaCheckState::Idle {
                        installed_version: ver,
                    }
                }
            }
            None => crate::ota::OtaCheckState::Disconnected,
        };
    }

    fn reset_ota_state(&mut self) {
        self.ota_rx = None;
        self.ota_check_silent = false;
        self.ota_progress = 0.0;
        self.ota_msg.clear();
        self.ota_auto_flash = false;
        self.ota_expected_version = None;
        self.ota_flash_error = None;
        self.sync_ota_state_with_cached_release();
    }

    fn start_ota_check(&mut self) {
        self.start_ota_check_with_mode(false);
    }

    fn start_ota_check_with_mode(&mut self, silent: bool) {
        if self.ota_rx.is_some() || self.fw_flash_rx.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.ota_rx = Some(rx);
        self.ota_release = None;
        self.ota_auto_flash = false;
        self.ota_check_silent = silent;
        self.ota_progress = 0.0;
        if let Some(installed) = self.installed_fw_version() {
            self.ota_msg = "Checking for updates...".to_string();
            self.ota_state = crate::ota::OtaCheckState::Checking {
                installed_version: installed,
            };
        } else {
            self.ota_msg = if silent {
                String::new()
            } else {
                "Checking for updates...".to_string()
            };
            self.ota_state = crate::ota::OtaCheckState::Disconnected;
        }
        std::thread::spawn(move || {
            let _ = tx.send(OtaEvent::Checked(crate::ota::check_latest_github_release()));
        });
    }

    fn suite_update_release(&self) -> Option<&crate::ota::OtaReleaseInfo> {
        self.ota_latest_release.as_ref().filter(|r| {
            crate::ota::is_update_available_with_identity(
                opengp150_core::FW_VERSION_STR,
                opengp150_core::FW_BUILD_ID,
                Some(opengp150_core::FW_GIT_HASH),
                r,
            )
        })
    }

    fn platform_suite_asset(rel: &crate::ota::OtaReleaseInfo) -> Option<(&'static str, &crate::ota::OtaAsset)> {
        #[cfg(target_os = "macos")]
        {
            return rel.macos_asset.as_ref().map(|a| ("Download macOS Suite", a));
        }
        #[cfg(target_os = "windows")]
        {
            return rel.windows_asset.as_ref().map(|a| ("Download Windows Suite", a));
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            let _ = rel;
            None
        }
    }

    fn start_ota_update(&mut self) {
        if self.ota_rx.is_some() || self.fw_flash_rx.is_some() {
            return;
        }
        let crate::ota::OtaCheckState::UpdateAvailable { release, .. } = &self.ota_state else {
            return;
        };
        let release = release.clone();
        let is_usb_hw = self
            .link
            .as_ref()
            .is_some_and(|l| matches!(l, TargetLink::Hardware(h) if !h.is_ble()));
        if !is_usb_hw
            && let Some(t) = &self.custom_telemetry
            && !t.battery_charging
            && t.battery_pct < 25
        {
            self.ota_msg = format!(
                "Battery too low ({}%). Connect USB power or charge GP-150 to >=25% before updating.",
                t.battery_pct
            );
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.ota_rx = Some(rx);
        self.ota_auto_flash = true;
        self.ota_expected_version = Some(release.version.clone());
        self.ota_flash_error = None;
        self.ota_progress = 0.0;
        self.ota_msg = format!("Downloading v{}...", release.version);
        std::thread::spawn(move || {
            let ptx = tx.clone();
            let res = crate::ota::download_release_firmware_with_progress(&release, |p, m| {
                let _ = ptx.send(OtaEvent::Progress(p, m.to_string()));
            });
            let _ = tx.send(OtaEvent::Downloaded(res));
        });
    }

    fn poll_ota(&mut self, ctx: &egui::Context) {
        let Some(rx) = self.ota_rx.as_ref() else {
            return;
        };
        let mut done = false;
        let mut events = Vec::new();
        loop {
            match rx.try_recv() {
                Ok(ev) => events.push(ev),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    done = true;
                    break;
                }
            }
        }
        let mut trigger_flash = false;
        for ev in events {
            match ev {
                OtaEvent::Progress(p, m) => {
                    self.ota_progress = p;
                    self.ota_msg = m;
                }
                OtaEvent::Checked(res) => {
                    done = true;
                    let silent = std::mem::take(&mut self.ota_check_silent);
                    if let Ok(ref rel) = res {
                        self.ota_latest_release = Some(rel.clone());
                    }
                    let installed = self.installed_fw_version().unwrap_or_else(|| match &self.ota_state {
                        crate::ota::OtaCheckState::Checking { installed_version }
                        | crate::ota::OtaCheckState::Idle { installed_version }
                        | crate::ota::OtaCheckState::UpToDate { installed_version, .. }
                        | crate::ota::OtaCheckState::UpdateAvailable { installed_version, .. }
                        | crate::ota::OtaCheckState::CheckError { installed_version, .. } => {
                            installed_version.clone()
                        }
                        crate::ota::OtaCheckState::Disconnected => String::new(),
                    });
                    if installed.is_empty() {
                        self.ota_state = crate::ota::OtaCheckState::Disconnected;
                        self.ota_release = None;
                        self.ota_progress = 0.0;
                        self.ota_msg = match res {
                            Err(reason) if !silent => format!("Could not check updates: {reason}"),
                            _ => String::new(),
                        };
                    } else if res.is_err() && silent {
                        self.ota_state = crate::ota::OtaCheckState::Idle {
                            installed_version: installed,
                        };
                        self.ota_release = None;
                        self.ota_progress = 0.0;
                        self.ota_msg.clear();
                    } else {
                        let (bid, gh) = self
                            .custom_info
                            .as_ref()
                            .map(|i| (i.build_id, i.git_hash_opt().map(|s| s.to_string())))
                            .unwrap_or((0, None));
                        let next_state = crate::ota::evaluate_ota_check_with_identity(
                            &installed,
                            bid,
                            gh.as_deref(),
                            res,
                        );
                        self.ota_release = match &next_state {
                            crate::ota::OtaCheckState::UpdateAvailable { release, .. } => {
                                Some(release.clone())
                            }
                            _ => None,
                        };
                        self.ota_progress = 0.0;
                        self.ota_msg.clear();
                        self.ota_state = next_state;
                    }
                }
                OtaEvent::Downloaded(res) => {
                    done = true;
                    let auto_flash = self.ota_auto_flash;
                    self.ota_auto_flash = false;
                    match res {
                        Ok((path, pkg)) => {
                            self.ota_progress = 1.0;
                            self.ota_msg = format!("Verified {}. Starting flash...", path.display());
                            self.status_msg = format!(
                                "OTA firmware {} {} verified.",
                                pkg.device_name, pkg.version
                            );
                            self.firmware = Some(pkg);
                            self.firmware_path = Some(path);
                            if auto_flash {
                                trigger_flash = true;
                            }
                        }
                        Err(e) => {
                            self.ota_progress = 0.0;
                            self.ota_msg = format!("OTA update failed: {e}");
                        }
                    }
                }
            }
        }
        if done {
            self.ota_rx = None;
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        if trigger_flash {
            self.flash_loaded_firmware();
        }
    }

    fn render_ota_card(&mut self, ui: &mut Ui, pal: Palette) {
        Frame::new()
            .fill(pal.card)
            .corner_radius(CornerRadius::same(8))
            .stroke(Stroke::new(1.0_f32, pal.border))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.label(RichText::new("OTA UPDATE (GitHub Releases)").strong().color(pal.accent));
                ui.colored_label(
                    pal.muted,
                    format!("Suite: v{}", opengp150_core::FW_VERSION_STR),
                );
                let busy = self.ota_rx.is_some()
                    || self.fw_flash_rx.is_some()
                    || self.ota_reconnect_rx.is_some();

                match self.ota_state.clone() {
                    crate::ota::OtaCheckState::Disconnected => {
                        if let Some(rel) = self.ota_latest_release.clone() {
                            if crate::ota::is_newer_version(
                                opengp150_core::FW_VERSION_STR,
                                &rel.version,
                            ) {
                                ui.colored_label(
                                    pal.warn,
                                    RichText::new(format!(
                                        "Suite update available: v{} -> v{}",
                                        opengp150_core::FW_VERSION_STR,
                                        rel.version
                                    ))
                                    .strong(),
                                );
                                ui.horizontal_wrapped(|ui| {
                                    if let Some((btn_lbl, asset)) = Self::platform_suite_asset(&rel)
                                    {
                                        if ui.button(btn_lbl).clicked() {
                                            ctx_open_url(ui, &asset.download_url);
                                        }
                                    } else if !rel.html_url.is_empty()
                                        && ui.button("Open Release Page").clicked()
                                    {
                                        ctx_open_url(ui, &rel.html_url);
                                    }
                                    if !rel.html_url.is_empty()
                                        && ui.button("Release notes").clicked()
                                    {
                                        ctx_open_url(ui, &rel.html_url);
                                    }
                                });
                            } else {
                                ui.colored_label(
                                    pal.ok,
                                    format!(
                                        "Suite is up to date (v{} | Latest: v{})",
                                        opengp150_core::FW_VERSION_STR,
                                        rel.version
                                    ),
                                );
                            }
                        }
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(!busy, egui::Button::new("Check for Updates"))
                                .clicked()
                            {
                                self.start_ota_check();
                            }
                            if self.ota_rx.is_some() {
                                ui.spinner();
                            }
                        });
                        ui.colored_label(
                            pal.muted,
                            "Connect GP-150 (USB or BLE) to check or flash device firmware.",
                        );
                    }
                    crate::ota::OtaCheckState::Idle { installed_version } => {
                        ui.label(format!("Installed Firmware: v{installed_version}"));
                        if ui
                            .add_enabled(!busy, egui::Button::new("Check for Updates"))
                            .clicked()
                        {
                            self.start_ota_check();
                        }
                    }
                    crate::ota::OtaCheckState::Checking { installed_version } => {
                        ui.label(format!("Installed Firmware: v{installed_version}"));
                        ui.horizontal(|ui| {
                            ui.add_enabled(false, egui::Button::new("Check for Updates"));
                            ui.spinner();
                            ui.colored_label(pal.muted, "Checking for updates...");
                        });
                    }
                    crate::ota::OtaCheckState::UpToDate {
                        installed_version,
                        latest_version,
                        installed_build_id,
                    } => {
                        let build_suffix = if installed_build_id > 0 {
                            format!(" · Build #{installed_build_id}")
                        } else {
                            String::new()
                        };
                        ui.colored_label(
                            pal.ok,
                            RichText::new(format!("Up to date (v{installed_version}{build_suffix})")).strong(),
                        );
                        ui.colored_label(
                            pal.muted,
                            format!("Installed: v{installed_version}{build_suffix} | Latest: v{latest_version}"),
                        );
                        if let Some(rel) = self.suite_update_release().cloned() {
                            ui.colored_label(
                                pal.warn,
                                RichText::new(format!(
                                    "Suite update available: v{} -> v{}",
                                    opengp150_core::FW_VERSION_STR,
                                    rel.version
                                ))
                                .strong(),
                            );
                            ui.horizontal_wrapped(|ui| {
                                if let Some((btn_lbl, asset)) = Self::platform_suite_asset(&rel) {
                                    if ui.button(btn_lbl).clicked() {
                                        ctx_open_url(ui, &asset.download_url);
                                    }
                                } else if !rel.html_url.is_empty()
                                    && ui.button("Open Release Page").clicked()
                                {
                                    ctx_open_url(ui, &rel.html_url);
                                }
                            });
                        }
                        if ui
                            .add_enabled(!busy, egui::Button::new("Check Again"))
                            .clicked()
                        {
                            self.start_ota_check();
                        }
                    }
                    crate::ota::OtaCheckState::UpdateAvailable {
                        installed_version,
                        release,
                    } => {
                        ui.colored_label(
                            pal.warn,
                            RichText::new(format!(
                                "Update available: v{installed_version} -> v{}",
                                release.version
                            ))
                            .strong(),
                        );
                        if !release.body.trim().is_empty() {
                            egui::Frame::new()
                                .fill(pal.bg)
                                .corner_radius(CornerRadius::same(4))
                                .inner_margin(Margin::same(6))
                                .show(ui, |ui| {
                                    egui::ScrollArea::vertical()
                                        .id_salt("ota_release_notes_scroll")
                                        .max_height(100.0)
                                        .show(ui, |ui| {
                                            ui.label(
                                                RichText::new(release.body.trim())
                                                    .small()
                                                    .color(pal.muted),
                                            );
                                        });
                                });
                        }
                        ui.horizontal_wrapped(|ui| {
                            if crate::ota::should_show_ota_update_button(&self.ota_state)
                                && ui
                                    .add_enabled(
                                        !busy,
                                        egui::Button::new(format!(
                                            "Update Firmware (v{})",
                                            release.version
                                        )),
                                    )
                                    .on_hover_text(
                                        "Downloads the release .bin, verifies SHA-256 & HTFW safety preflight, and flashes your GP-150.",
                                    )
                                    .clicked()
                            {
                                self.start_ota_update();
                            }
                            if !release.html_url.is_empty() && ui.button("Release notes").clicked() {
                                ctx_open_url(ui, &release.html_url);
                            }
                            if ui
                                .add_enabled(!busy, egui::Button::new("Check Again"))
                                .clicked()
                            {
                                self.start_ota_check();
                            }
                        });
                        if let Some(rel) = self.suite_update_release().cloned() {
                            ui.colored_label(
                                pal.warn,
                                RichText::new(format!(
                                    "Suite update available: v{} -> v{}",
                                    opengp150_core::FW_VERSION_STR,
                                    rel.version
                                ))
                                .strong(),
                            );
                            ui.horizontal_wrapped(|ui| {
                                if let Some((btn_lbl, asset)) = Self::platform_suite_asset(&rel) {
                                    if ui.button(btn_lbl).clicked() {
                                        ctx_open_url(ui, &asset.download_url);
                                    }
                                } else if !rel.html_url.is_empty()
                                    && ui.button("Open Release Page").clicked()
                                {
                                    ctx_open_url(ui, &rel.html_url);
                                }
                            });
                        }
                    }
                    crate::ota::OtaCheckState::CheckError {
                        installed_version,
                        reason,
                    } => {
                        ui.label(format!("Installed Firmware: v{installed_version}"));
                        ui.colored_label(
                            pal.warn,
                            format!("Could not check updates: {reason}"),
                        );
                        if ui
                            .add_enabled(!busy, egui::Button::new("Retry Check"))
                            .clicked()
                        {
                            self.start_ota_check();
                        }
                    }
                }

                if self.ota_rx.is_some()
                    && !matches!(self.ota_state, crate::ota::OtaCheckState::Checking { .. })
                {
                    ui.add(egui::ProgressBar::new(self.ota_progress).text(&self.ota_msg));
                } else if !self.ota_msg.is_empty()
                    && !matches!(self.ota_state, crate::ota::OtaCheckState::Checking { .. })
                {
                    ui.colored_label(pal.warn, &self.ota_msg);
                }
            });
        ui.add_space(6.0);
    }

    fn render_firmware_tab(&mut self, ui: &mut Ui, pal: Palette) {
        self.render_ota_card(ui, pal);

        if !self.fw_stage_msg.is_empty() || self.fw_status.is_some() || self.ota_flash_error.is_some() {
            ui.add_space(4.0);
            if self.fw_flash_rx.is_some() || self.ota_reconnect_rx.is_some() {
                ui.add(egui::ProgressBar::new(self.fw_progress).text(&self.fw_stage_msg));
            } else if let Some(err) = &self.ota_flash_error {
                ui.colored_label(pal.danger, RichText::new(err).strong());
            } else if !self.fw_stage_msg.is_empty() {
                let col = if self.fw_stage_msg.starts_with("OTA Update Succeeded") {
                    pal.ok
                } else {
                    pal.text
                };
                ui.colored_label(col, &self.fw_stage_msg);
            }
            if let Some(st) = &self.fw_status {
                let col = if self.ota_flash_error.is_some() {
                    pal.danger
                } else if st.ok {
                    pal.ok
                } else {
                    pal.warn
                };
                ui.colored_label(
                    col,
                    format!(
                        "HTFW target status: state={} regions={} rx={}/{} B crc16=0x{:04X} ok={}",
                        st.state, st.regions_done, st.received_len, st.expected_len, st.crc16, st.ok
                    ),
                );
            }
            ui.add_space(6.0);
        }

        egui::CollapsingHeader::new("Advanced: Flash Local .bin File")
            .default_open(false)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Open HTFW .bin...").clicked()
                        && let Some(path) = rfd::FileDialog::new()
                            .add_filter("HTFW Firmware", &["bin"])
                            .pick_file()
                    {
                        self.load_firmware_from_path(path);
                    }

                    if ui
                        .button("Load Original Firmware (V1.1.1)")
                        .on_hover_text(
                            "Locates and verifies stock GP-150 Firmware V1.1.1.bin so you can flash back to the factory firmware.",
                        )
                        .clicked()
                    {
                        let picked = find_stock_firmware_path().or_else(|| {
                            rfd::FileDialog::new()
                                .set_title("Locate Stock GP-150 Firmware V1.1.1 (.bin)")
                                .add_filter("HTFW Firmware", &["bin"])
                                .pick_file()
                        });
                        if let Some(path) = picked {
                            self.load_firmware_from_path(path);
                        }
                    }

                    if ui.button("Pack ARM ELF -> .bin...").clicked()
                        && let Some(elf_path) = rfd::FileDialog::new().pick_file()
                        && let Some(out_path) = {
                            rfd::FileDialog::new()
                                .set_file_name(format!(
                                    "OpenGP150-FW-{}.bin",
                                    opengp150_core::FW_VERSION_STR
                                ))
                                .save_file()
                        }
                    {
                        let ver = opengp150_core::FW_VERSION;
                        match fs::read(&elf_path)
                            .map_err(|e| e.to_string())
                            .and_then(|elf| FirmwarePackage::build_from_arm_elf(&elf, "GP-150", ver))
                            .and_then(|bin| {
                                fs::write(&out_path, &bin).map_err(|e| e.to_string())?;
                                FirmwarePackage::parse(&bin)
                            }) {
                            Ok(pkg) => {
                                self.status_msg = format!(
                                    "Built & verified {} ({} regions, {} bytes).",
                                    out_path.display(),
                                    pkg.regions.len(),
                                    pkg.actual_file_size
                                );
                                self.firmware = Some(pkg);
                                self.firmware_path = Some(out_path);
                            }
                            Err(e) => self.status_msg = format!("Pack failed: {e}"),
                        }
                    }

                    if let Some(pkg) = &self.firmware
                        && ui.button("Unpack Regions...").clicked()
                        && let Some(dir) = rfd::FileDialog::new().pick_folder()
                    {
                        match pkg.unpack_regions(&dir) {
                            Ok(n) => self.status_msg = format!("Unpacked {n} regions to {}", dir.display()),
                            Err(e) => self.status_msg = format!("Unpack failed: {e}"),
                        }
                    }

                    let has_hw_link = self.link.as_ref().is_some_and(|l| !l.is_virtual());
                    let flashing = self.fw_flash_rx.is_some();
                    if ui
                        .add_enabled(
                            has_hw_link && !flashing,
                            egui::Button::new("Reboot -> Stock Bootloader (DFU)"),
                        )
                        .on_hover_text(
                            "Detaches USB and reboots GP-150 into the Factory Bootloader (ready for OpenGP150 Suite).",
                        )
                        .clicked()
                        && let Some(link) = self.link.as_mut()
                    {
                        match link.reboot_to_bootloader() {
                            Ok(()) => {
                                self.custom_info = None;
                                self.custom_telemetry = None;
                                self.reset_ota_state();
                                self.status_msg =
                                    "GP-150 rebooted into Stock USB Bootloader (DFU) — ready to flash V1.1.1 or OpenGP150 .bin."
                                        .to_string();
                            }
                            Err(e) => self.status_msg = format!("Bootloader reboot failed: {e}"),
                        }
                    }

                    let preflight = self.firmware.as_ref().map(|pkg| pkg.preflight());
                    let hw_blocked = has_hw_link
                        && preflight
                            .as_ref()
                            .is_some_and(|rep| !rep.hardware_flash_allowed);
                    if self.firmware_path.is_some() && (self.link.is_some() || flashing) {
                        let flash_lbl = if flashing {
                            "Flashing Firmware..."
                        } else {
                            "Flash .bin -> Target"
                        };
                        if ui
                            .add_enabled(!hw_blocked && !flashing, egui::Button::new(flash_lbl))
                            .clicked()
                        {
                            self.flash_loaded_firmware();
                        }
                        if hw_blocked {
                            ui.colored_label(
                                pal.warn,
                                "Bricking guard: physical GP-150 flash is blocked (experimental / missing bare-metal drivers or invalid CRC).",
                            );
                        }
                    }

                    if ui
                        .button("Recover Bricked Pedal (SDP)")
                        .on_hover_text(
                            "Restores erased Sector 0 FCB when pedal is stuck in NXP ROM SE Blank RT (1FC9:0135) and reboots to Firmware Update mode.",
                        )
                        .clicked()
                    {
                        match crate::sdp::recover_fcb_via_sdp(None) {
                            Ok(rep) => {
                                self.status_msg = format!(
                                    "Recovered Sector 0 FCB ({} B uploaded via SDP, HAB {:02X?}). Pedal is rebooting into Firmware Update screen...",
                                    rep.payload_bytes, rep.hab_status
                                );
                                self.refresh_ports();
                            }
                            Err(e) => self.status_msg = format!("SDP recovery failed: {e}"),
                        }
                    }
                });
                ui.colored_label(
                    pal.muted,
                    "Restore factory firmware: click 'Load Original Firmware (V1.1.1)' + 'Flash .bin -> Target', OR enter DFU via Global Menu item 21.",
                );

                ui.separator();
                if let Some(pkg) = &self.firmware {
                    let report = pkg.preflight();
                    ui.label(
                        RichText::new(format!("{}  {}", pkg.device_name, pkg.version))
                            .strong()
                            .color(pal.accent),
                    );
                    let crc_col = if pkg.header_crc_ok { pal.ok } else { pal.warn };
                    ui.colored_label(
                        crc_col,
                        format!(
                            "Header CRC-16: 0x{:04x} (actual 0x{:04x}) | Raw: {} B | 5868USB SysEx frames: {} (19 B/chunk)",
                            pkg.header_crc_expected, pkg.header_crc_actual, pkg.decompressed_size, report.total_wire_frames
                        ),
                    );
                    let (verdict_col, verdict_text) = match report.verdict {
                        FlashSafetyVerdict::SafeForStockHardware => (
                            pal.ok,
                            "Preflight: Safe for stock GP-150 physical flash (all CRCs & partitions verified)",
                        ),
                        FlashSafetyVerdict::BlockedInvalidIntegrity => {
                            (pal.warn, "Preflight: BLOCKED — HTFW CRC integrity check failed")
                        }
                        FlashSafetyVerdict::BlockedExperimentalFirmware => (
                            pal.warn,
                            "Preflight: BLOCKED on physical GP-150 — Virtual target allowed",
                        ),
                    };
                    ui.colored_label(verdict_col, verdict_text);
                    if let Some(app) = &report.app_header {
                        ui.label(format!(
                            "App 0x62: tag='{}' SP={} Reset={} Active IRQs={}",
                            app.tag_ascii,
                            app.initial_sp
                                .map(|v| format!("0x{v:08x}"))
                                .unwrap_or_else(|| "?".into()),
                            app.reset_vector
                                .map(|v| format!("0x{v:08x}"))
                                .unwrap_or_else(|| "?".into()),
                            app.active_irq_handlers,
                        ));
                    }
                    for reason in &report.blocking_reasons {
                        ui.colored_label(pal.warn, format!("  • {reason}"));
                    }
                    for warn in &report.warnings {
                        ui.colored_label(pal.muted, format!("  ! {warn}"));
                    }
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        egui::Grid::new("fw_region_grid").striped(true).show(ui, |ui| {
                            ui.strong("#");
                            ui.strong("Kind");
                            ui.strong("Load Addr");
                            ui.strong("Size");
                            ui.strong("Partition Role");
                            ui.strong("CRC-16");
                            ui.end_row();

                            for (r, diag) in pkg.regions.iter().zip(&report.region_diagnostics) {
                                ui.label(format!("{}", r.index));
                                ui.label(format!("0x{:02x}", r.kind));
                                ui.label(format!("0x{:08x}", r.load_addr));
                                ui.label(format!("{}", r.payload_len));
                                ui.label(diag.expected_partition);
                                let ok_col = if r.crc_ok { pal.ok } else { pal.warn };
                                ui.colored_label(
                                    ok_col,
                                    format!(
                                        "0x{:04x} {}",
                                        r.crc16_expected,
                                        if r.crc_ok { "OK" } else { "BAD" }
                                    ),
                                );
                                ui.end_row();
                            }
                        });
                    });
                } else {
                    ui.colored_label(
                        pal.muted,
                        "Open a GP-150 HTFW .bin package to verify LZO1X decompression and CRC-16 checksums.",
                    );
                }
            });
    }

    fn load_firmware_from_path(&mut self, path: PathBuf) {
        match FirmwarePackage::load_file(&path) {
            Ok(pkg) => {
                self.status_msg = format!(
                    "Verified {} {} ({} regions).",
                    pkg.device_name,
                    pkg.version,
                    pkg.regions.len()
                );
                self.firmware = Some(pkg);
                self.firmware_path = Some(path);
            }
            Err(e) => self.status_msg = format!("Firmware parse failed: {e}"),
        }
    }

    /// Moves the link onto a worker thread so the UI keeps repainting a progress bar while a
    /// NAM / IR / Alt slot streams over USB or BLE. The link is handed back in `poll_lib_upload`.
    fn start_lib_upload(
        &mut self,
        kind: LibraryKind,
        slot: u16,
        name: String,
        payload: Vec<u8>,
        post: LibUploadPost,
    ) {
        if self.lib_upload.is_some() || self.fw_flash_rx.is_some() {
            return;
        }
        let Some(mut link) = self.link.take() else {
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        self.lib_upload = Some(LibUploadJob {
            rx,
            post,
            kind,
            slot,
            name: name.clone(),
            progress: 0.0,
            msg: format!("Starting {} upload...", kind.label()),
        });
        self.status_msg = format!("Uploading '{name}' in background...");
        std::thread::spawn(move || {
            let res = link.upload_library_slot_with_progress(kind, slot, &name, &payload, |pct, msg| {
                let _ = tx.send(LibUploadEvent::Progress(pct, msg.to_string()));
            });
            let _ = tx.send(LibUploadEvent::Done(Box::new(link), res));
        });
    }

    fn poll_lib_upload(&mut self, ctx: &egui::Context) {
        let Some(job) = self.lib_upload.as_mut() else {
            return;
        };
        let mut finished: Option<(Box<TargetLink>, Result<(), String>)> = None;
        loop {
            match job.rx.try_recv() {
                Ok(LibUploadEvent::Progress(pct, msg)) => {
                    job.progress = pct;
                    job.msg = msg;
                }
                Ok(LibUploadEvent::Done(link, res)) => finished = Some((link, res)),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    if finished.is_none() {
                        // Worker died without returning the link; drop the job so the UI recovers.
                        self.lib_upload = None;
                        self.status_msg = "Upload aborted: worker thread terminated.".to_string();
                        return;
                    }
                    break;
                }
            }
        }
        let (progress, msg) = (job.progress, job.msg.clone());
        // Overlay with a live progress bar; blocks interaction with the rest of the UI.
        egui::Modal::new(egui::Id::new("lib_upload_modal")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.heading("Uploading to pedal");
            ui.add_space(6.0);
            ui.add(
                egui::ProgressBar::new(progress.clamp(0.0, 1.0))
                    .show_percentage()
                    .animate(finished.is_none()),
            );
            ui.label(&msg);
            ui.small("Do not disconnect or power off the pedal.");
        });
        let Some((link, res)) = finished else {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
            return;
        };
        let Some(job) = self.lib_upload.take() else {
            return;
        };
        self.link = Some(*link);
        let LibUploadJob { post, kind, slot, name, .. } = job;
        if let Err(e) = res {
            self.status_msg = if post == LibUploadPost::Whitebox {
                format!("Whitebox slot save failed: {e}")
            } else {
                format!("Upload failed: {e}")
            };
            return;
        }
        self.lib_kind = kind;
        if let Some(link) = self.link.as_mut() {
            if post != LibUploadPost::Whitebox
                && matches!(kind, LibraryKind::Nam | LibraryKind::CabIr)
            {
                let kind_code = u8::from(kind == LibraryKind::CabIr);
                let _ = link.write_slot_long_name(kind_code, slot as u8, &name);
            }
            if post == LibUploadPost::SequentialCab {
                let cab_idx = self
                    .preset
                    .modules
                    .iter()
                    .enumerate()
                    .position(|(i, m)| {
                        !opengp150_core::is_effect_empty(m.effect_id)
                            && opengp150_core::effect_category_from_id(m.effect_id, i) == 6
                    })
                    .unwrap_or(6);
                let cab_eid = self.preset.modules[cab_idx].effect_id;
                let _ = link.set_fx_power(cab_idx as u8, true);
                let _ = link.set_fx_param(
                    cab_idx as u8,
                    cab_eid,
                    opengp150_core::CAB_IR_SLOT_PARAM_IDX as u8,
                    (slot + 1) as f32,
                );
                if self.pending_seq_cab.take().is_some_and(|(_, _, _, st)| st) {
                    let _ = link.set_fx_param(
                        cab_idx as u8,
                        cab_eid,
                        opengp150_core::CAB_MODE_PARAM_IDX as u8,
                        1.0,
                    );
                }
            }
            if post != LibUploadPost::Whitebox
                && let Ok(entries) = link.read_library_slots(kind)
            {
                self.lib_slots = entries;
            }
            if post != LibUploadPost::Whitebox
                && let Ok(p) = link.read_preset(None)
            {
                self.target_slot = normalize_preset_slot(p.slot);
                self.name_draft = p.name.clone();
                self.preset = p;
                if matches!(post, LibUploadPost::BlockImport | LibUploadPost::SequentialCab) {
                    self.cache_current_preset_name();
                }
            }
        }
        if post != LibUploadPost::Whitebox {
            self.refresh_slot_names();
        }
        self.poll_custom_telemetry();
        if let Some(s) = self.lib_slots.get_mut(slot as usize) {
            s.occupied = true;
            s.name = name.clone();
        }
        if post == LibUploadPost::SequentialNam
            && let Some((cab_slot, cab_nm, cab_payload, is_stereo)) = self.pending_seq_cab.clone()
        {
            self.pending_seq_cab = Some((cab_slot, cab_nm.clone(), Vec::new(), is_stereo));
            self.start_lib_upload(
                LibraryKind::CabIr,
                cab_slot,
                cab_nm,
                cab_payload,
                LibUploadPost::SequentialCab,
            );
            return;
        }
        self.status_msg = match post {
            LibUploadPost::BlockImport => format!(
                "Imported '{name}' -> {} slot {} and activated it.",
                kind.label(),
                slot + 1
            ),
            LibUploadPost::Panel => format!(
                "Uploaded '{name}' to {} slot {} (User {}).",
                kind.label(),
                slot,
                slot + 1
            ),
            LibUploadPost::Whitebox => format!("Saved Whitebox '{name}' to Alt slot {slot}."),
            LibUploadPost::SequentialNam | LibUploadPost::SequentialCab => {
                "Loaded Sequential Rig: A2-Lite -> NAM, Cab -> CAB".to_string()
            }
        };
    }

    fn start_ota_reconnect(&mut self, was_ble: bool, ble_filter: Option<String>) {
        let (tx, rx) = std::sync::mpsc::channel();
        self.ota_reconnect_rx = Some(rx);
        std::thread::spawn(move || {
            // Wait for GP-150 WDOG1/bootloader reset & normal-mode re-enumeration
            std::thread::sleep(std::time::Duration::from_millis(3200));
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            let mut last_err = "GP-150 did not return in normal firmware mode within 30 s".to_string();
            while std::time::Instant::now() < deadline {
                if crate::ble::is_shutting_down() {
                    return;
                }
                let attempt = if was_ble {
                    Link::connect_ble(ble_filter.as_deref())
                } else {
                    Link::connect(None)
                };
                match attempt {
                    Ok(link) if link.session_mode != Some(0) => {
                        let _ = tx.send(Ok(link));
                        return;
                    }
                    Ok(link) => {
                        drop(link);
                        last_err = "GP-150 rebooted into Firmware Update/bootloader mode instead of normal firmware".to_string();
                    }
                    Err(e) => last_err = e,
                }
                std::thread::sleep(std::time::Duration::from_millis(1200));
            }
            let _ = tx.send(Err(last_err));
        });
    }

    fn poll_ota_reconnect(&mut self, ctx: &egui::Context) {
        let Some(rx) = self.ota_reconnect_rx.as_ref() else {
            return;
        };
        match rx.try_recv() {
            Ok(Ok(link)) => {
                self.ota_reconnect_rx = None;
                let expected = self.ota_expected_version.take();
                self.activate_link(TargetLink::Hardware(link));
                match self.installed_fw_version() {
                    Some(live_ver) => {
                        let ver_ok = expected.as_ref().is_none_or(|exp| {
                            crate::ota::compare_semver(&live_ver, exp)
                                != std::cmp::Ordering::Less
                        });
                        if ver_ok {
                            self.ota_flash_error = None;
                            self.fw_progress = 1.0;
                            self.fw_stage_msg =
                                format!("OTA Update Succeeded — Now running v{live_ver}");
                            self.status_msg = self.fw_stage_msg.clone();
                        } else {
                            let exp_lbl = expected.as_deref().unwrap_or("?");
                            let msg = format!(
                                "Device did not boot into new firmware (running v{live_ver}, expected v{exp_lbl}) — recover via USB-C --flash-fw"
                            );
                            self.ota_flash_error = Some(msg.clone());
                            self.fw_stage_msg = msg.clone();
                            self.status_msg = msg;
                        }
                    }
                    None => {
                        let msg = "Device did not boot into new OpenGP150 firmware (updater/legacy response) — recover via USB-C --flash-fw".to_string();
                        self.ota_flash_error = Some(msg.clone());
                        self.fw_stage_msg = msg.clone();
                        self.status_msg = msg;
                    }
                }
            }
            Ok(Err(e)) => {
                self.ota_reconnect_rx = None;
                self.ota_expected_version = None;
                let msg = format!(
                    "Device did not boot into new firmware — recover via USB-C --flash-fw ({e})"
                );
                self.ota_flash_error = Some(msg.clone());
                self.fw_stage_msg = msg.clone();
                self.status_msg = msg;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(80));
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.ota_reconnect_rx = None;
            }
        }
    }

    fn poll_fw_flash(&mut self, ctx: &egui::Context) {
        let Some(rx) = self.fw_flash_rx.as_ref() else {
            return;
        };
        let mut finished: Option<(Box<TargetLink>, Result<FwUpdateStatus, String>)> = None;
        while let Ok(ev) = rx.try_recv() {
            match ev {
                FwFlashEvent::Progress(pct, msg) => {
                    self.fw_progress = pct;
                    self.fw_stage_msg = msg;
                }
                FwFlashEvent::Done(link, res) => {
                    finished = Some((link, res));
                }
            }
        }
        if let Some((link, res)) = finished {
            self.fw_flash_rx = None;
            let was_virtual = link.is_virtual();
            let was_ble = link.is_ble();
            let ble_filter = self.selected_ble.clone();
            match res {
                Ok(st) => {
                    self.fw_progress = 1.0;
                    self.fw_status = Some(st);
                    if was_virtual {
                        self.fw_stage_msg = "Flash complete".to_string();
                        self.link = Some(*link);
                        self.reset_ota_state();
                        self.status_msg = format!(
                            "HTFW transfer finished (rx={}/{} B crc=0x{:04X}).",
                            st.received_len, st.expected_len, st.crc16
                        );
                    } else {
                        // Physical GP-150 resets automatically into the newly flashed firmware.
                        let saved_exp = self.ota_expected_version.take();
                        drop(link);
                        self.link = None;
                        self.custom_info = None;
                        self.custom_telemetry = None;
                        self.custom_dsp_report = None;
                        self.demo_mode = true;
                        self.reset_ota_state();
                        self.ota_expected_version = saved_exp;
                        self.fw_progress = 0.99;
                        self.fw_stage_msg =
                            "Flashing verified firmware & rebooting GP-150...".to_string();
                        self.status_msg =
                            "Flashing verified firmware & rebooting GP-150...".to_string();
                        self.start_ota_reconnect(was_ble, ble_filter);
                    }
                }
                Err(e) => {
                    self.ota_expected_version = None;
                    self.ota_flash_error = Some(format!("Firmware update failed: {e}"));
                    self.link = Some(*link);
                    self.fw_stage_msg = format!("Failed: {e}");
                    self.status_msg = format!("Firmware update failed: {e}");
                }
            }
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
    }

    fn flash_loaded_firmware(&mut self) {
        if self.fw_flash_rx.is_some() {
            return;
        }
        let Some(path) = self.firmware_path.clone() else {
            return;
        };
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                self.status_msg = format!("Read firmware failed: {e}");
                return;
            }
        };
        if let Some(link) = self.link.as_ref()
            && !link.is_virtual()
            && self
                .firmware
                .as_ref()
                .is_some_and(|p| !p.preflight().hardware_flash_allowed)
        {
            self.status_msg =
                "Refused: preflight blocked physical GP-150 flash (experimental / unsafe package)."
                    .to_string();
            return;
        }
        let Some(mut link) = self.link.take() else {
            return;
        };
        if !link.is_virtual() {
            self.custom_info = None;
            self.custom_telemetry = None;
            self.custom_dsp_report = None;
        }
        self.ota_flash_error = None;
        self.fw_progress = 0.005;
        self.fw_stage_msg = "Starting firmware update...".to_string();
        self.fw_status = None;
        self.status_msg = "Flashing firmware in background...".to_string();
        let (tx, rx) = std::sync::mpsc::channel();
        self.fw_flash_rx = Some(rx);
        std::thread::spawn(move || {
            let res = link.flash_firmware_htfw(&bytes, |pct, msg| {
                let _ = tx.send(FwFlashEvent::Progress(pct, msg.to_string()));
            });
            let _ = tx.send(FwFlashEvent::Done(Box::new(link), res));
        });
    }

    fn sync_global(&mut self) {
        if let Some(link) = self.link.as_mut() {
            match link.set_global(&self.global) {
                Ok(g) => self.global = g,
                Err(e) => self.status_msg = format!("Global sync failed: {e}"),
            }
        }
    }

    fn sync_tuner(&mut self) {
        if let Some(link) = self.link.as_mut() {
            match link.set_tuner(&self.tuner) {
                Ok(t) => self.tuner = t,
                Err(e) => self.status_msg = format!("Tuner sync failed: {e}"),
            }
        }
    }

    fn sync_drum(&mut self) {
        if let Some(link) = self.link.as_mut() {
            match link.set_drum(&self.drum) {
                Ok(d) => self.drum = d,
                Err(e) => self.status_msg = format!("Drum sync failed: {e}"),
            }
        }
    }

    fn sync_ctrl_map(&mut self) {
        if let Some(link) = self.link.as_mut() {
            match link.set_ctrl_map(&self.ctrl_map) {
                Ok(m) => self.ctrl_map = m,
                Err(e) => self.status_msg = format!("EXP/CTRL sync failed: {e}"),
            }
        }
    }

    fn render_global_tab(&mut self, ui: &mut Ui, pal: Palette) {
        let prev_filter = self.global_filter_idx;
        let prev_collapsed = self.global_collapsed;
        let mut filter_idx = self.global_filter_idx.min(5);
        let mut collapsed = self.global_collapsed;

        // === Sticky Top Filter Pill Bar (pinned above ScrollArea) ===
        Frame::new()
            .fill(pal.card)
            .corner_radius(CornerRadius::same(8))
            .stroke(Stroke::new(1.0_f32, pal.border))
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    const FILTERS: [(u8, &str); 6] = [
                        (0, "All"),
                        (1, "Audio"),
                        (2, "Control"),
                        (3, "Engine"),
                        (4, "Looper"),
                        (5, "System"),
                    ];
                    for (idx, lbl) in FILTERS {
                        let active = filter_idx == idx;
                        let btn = egui::Button::new(
                            RichText::new(lbl)
                                .small()
                                .strong()
                                .color(if active { pal.canvas } else { pal.text }),
                        )
                        .fill(if active { pal.accent } else { pal.card_alt })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if active { pal.accent } else { pal.border },
                        ))
                        .corner_radius(CornerRadius::same(12));
                        if ui.add(btn).clicked() {
                            filter_idx = idx;
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let any_open = collapsed.iter().any(|&c| !c);
                        let toggle_lbl = if any_open { "Collapse All" } else { "Expand All" };
                        if ui.small_button(toggle_lbl).clicked() {
                            collapsed = [any_open; 6];
                        }
                    });
                });
            });

        ui.add_space(8.0);

        let mut changed = false;
        let mut drum_changed = false;
        let avail_w = ui.available_width();
        let use_two_col = filter_idx == 0 && avail_w >= 760.0;

        let mut sa = egui::ScrollArea::vertical().id_salt("global_6block_scroll");
        if self
            .qa_shots
            .as_ref()
            .is_some_and(|q| q.whitebox_scroll_to_bottom)
        {
            sa = sa.vertical_scroll_offset(680.0);
        }
        sa.show(ui, |ui| {
                if use_two_col {
                    // Row 1: Audio | Control
                    ui.columns(2, |cols| {
                        changed |= self.render_global_card_audio(&mut cols[0], pal, &mut collapsed[0]);
                        changed |= self.render_global_card_control(&mut cols[1], pal, &mut collapsed[1]);
                    });
                    ui.add_space(10.0);
                    // Row 2: Engine & Telemetry | Looper & Rhythm
                    ui.columns(2, |cols| {
                        changed |= self.render_global_card_engine(&mut cols[0], pal, &mut collapsed[2]);
                        let (c4, d4) = self.render_global_card_looper(&mut cols[1], pal, &mut collapsed[3]);
                        changed |= c4;
                        drum_changed |= d4;
                    });
                    ui.add_space(10.0);
                    // Row 3: Appearance & UI | Device & Firmware
                    ui.columns(2, |cols| {
                        changed |= self.render_global_card_appearance(&mut cols[0], pal, &mut collapsed[4]);
                        changed |= self.render_global_card_device(&mut cols[1], pal, &mut collapsed[5]);
                    });
                } else {
                    let show = |idx: u8| filter_idx == 0 || filter_idx == idx;
                    if show(1) {
                        changed |= self.render_global_card_audio(ui, pal, &mut collapsed[0]);
                        ui.add_space(8.0);
                    }
                    if show(2) {
                        changed |= self.render_global_card_control(ui, pal, &mut collapsed[1]);
                        ui.add_space(8.0);
                    }
                    if show(3) {
                        changed |= self.render_global_card_engine(ui, pal, &mut collapsed[2]);
                        ui.add_space(8.0);
                    }
                    if show(4) {
                        let (c4, d4) = self.render_global_card_looper(ui, pal, &mut collapsed[3]);
                        changed |= c4;
                        drum_changed |= d4;
                        ui.add_space(8.0);
                    }
                    if show(5) {
                        changed |= self.render_global_card_appearance(ui, pal, &mut collapsed[4]);
                        ui.add_space(8.0);
                        changed |= self.render_global_card_device(ui, pal, &mut collapsed[5]);
                    }
                }
                ui.add_space(6.0);
            });

        self.global_filter_idx = filter_idx;
        self.global_collapsed = collapsed;
        if filter_idx != prev_filter || collapsed != prev_collapsed {
            self.persist_prefs();
        }

        if changed {
            self.sync_global();
        }
        if drum_changed {
            self.sync_drum();
        }
    }

    fn global_swatch_color(idx: u8, pal: Palette) -> Color32 {
        match idx {
            1 => pal.danger,
            2 => pal.ok,
            3 => pal.warn,
            4 => pal.accent,
            5 => pal.amp_mix,
            6 => pal.accent.linear_multiply(0.8).gamma_multiply(1.15),
            7 => pal.text,
            _ => pal.muted,
        }
    }

    fn global_block_card(
        ui: &mut Ui,
        id_salt: &str,
        title: &str,
        badge: &str,
        collapsed: &mut bool,
        pal: Palette,
        add_body: impl FnOnce(&mut Ui),
    ) {
        Frame::new()
            .fill(pal.card)
            .corner_radius(CornerRadius::same(8))
            .stroke(Stroke::new(1.0_f32, pal.border))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width().max(200.0));
                let hdr_resp = ui
                    .horizontal(|ui| {
                        let (tri_r, _) =
                            ui.allocate_exact_size(Vec2::new(10.0, 12.0), Sense::hover());
                        let c = tri_r.center();
                        let tri_pts = if *collapsed {
                            vec![
                                Pos2::new(c.x - 2.5, c.y - 4.0),
                                Pos2::new(c.x + 3.5, c.y),
                                Pos2::new(c.x - 2.5, c.y + 4.0),
                            ]
                        } else {
                            vec![
                                Pos2::new(c.x - 4.0, c.y - 2.5),
                                Pos2::new(c.x + 4.0, c.y - 2.5),
                                Pos2::new(c.x, c.y + 3.5),
                            ]
                        };
                        ui.painter().add(egui::Shape::convex_polygon(
                            tri_pts,
                            pal.accent,
                            Stroke::NONE,
                        ));
                        ui.label(
                            RichText::new(title)
                                .strong()
                                .size(13.0)
                                .color(pal.accent),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if !badge.is_empty() {
                                ui.label(
                                    RichText::new(badge)
                                        .monospace()
                                        .size(10.5)
                                        .color(pal.muted),
                                );
                            }
                        });
                    })
                    .response;
                if ui
                    .interact(hdr_resp.rect, ui.id().with(("gblk_hdr", id_salt)), Sense::click())
                    .clicked()
                {
                    *collapsed = !*collapsed;
                }
                if !*collapsed {
                    ui.add_space(2.0);
                    add_body(ui);
                }
            });
    }

    fn global_sub_header(ui: &mut Ui, title: &str, pal: Palette) {
        ui.add_space(6.0);
        ui.label(RichText::new(title).size(10.0).strong().color(pal.muted));
        let (r, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width().max(40.0), 2.0), Sense::hover());
        ui.painter().line_segment(
            [Pos2::new(r.left(), r.center().y), Pos2::new(r.right(), r.center().y)],
            Stroke::new(1.0_f32, pal.border),
        );
        ui.add_space(4.0);
    }

    fn global_setting_row(
        ui: &mut Ui,
        label: &str,
        pal: Palette,
        add_right: impl FnOnce(&mut Ui),
    ) {
        let row_w = ui.available_width().max(180.0);
        let label_w = if row_w >= 340.0 { 138.0 } else { (row_w * 0.36).clamp(92.0, 128.0) };
        ui.horizontal_wrapped(|ui| {
            ui.add_sized(
                Vec2::new(label_w, 18.0),
                egui::Label::new(RichText::new(label).small().color(pal.text)).wrap(),
            );
            add_right(ui);
        });
        let (r, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width().max(40.0), 1.0), Sense::hover());
        ui.painter().line_segment(
            [Pos2::new(r.left(), r.top()), Pos2::new(r.right(), r.top())],
            Stroke::new(0.6_f32, pal.border.linear_multiply(0.5)),
        );
        ui.add_space(3.0);
    }

    fn global_dbfs_bar(ui: &mut Ui, label: &str, peak: f32, pal: Palette) {
        let pk = peak.max(0.0);
        let db = 20.0 * pk.max(1e-5).log10();
        let frac = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
        let clipping = db >= -0.5;
        let bar_col = if clipping {
            pal.danger
        } else if db >= -6.0 {
            pal.warn
        } else {
            pal.ok
        };
        ui.horizontal(|ui| {
            ui.add_sized(
                Vec2::new(92.0, 16.0),
                egui::Label::new(RichText::new(label).small().color(pal.muted)),
            );
            let bar_w = (ui.available_width() - 96.0).max(60.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(bar_w, 10.0), Sense::hover());
            let p = ui.painter_at(rect);
            p.rect_filled(rect, 3.0, pal.canvas);
            p.rect_stroke(rect, 3.0, Stroke::new(1.0_f32, pal.border), egui::StrokeKind::Inside);
            if frac > 0.002 {
                let fill_r =
                    Rect::from_min_size(rect.min, Vec2::new(rect.width() * frac, rect.height()));
                p.rect_filled(fill_r, 3.0, bar_col);
            }
            let db_txt = if pk < 0.001 {
                "<-60 dB".to_string()
            } else {
                format!("{db:+.1} dB")
            };
            ui.add_sized(
                Vec2::new(56.0, 16.0),
                egui::Label::new(
                    RichText::new(db_txt)
                        .monospace()
                        .small()
                        .color(if clipping { pal.danger } else { pal.text }),
                ),
            );
            let (led_r, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
            ui.painter().circle_filled(
                led_r.center(),
                4.2,
                if clipping { pal.danger } else { pal.card_alt },
            );
            ui.painter().circle_stroke(
                led_r.center(),
                4.2,
                Stroke::new(0.8_f32, if clipping { pal.danger } else { pal.border }),
            );
        });
    }

    fn render_global_io_diagram(&mut self, ui: &mut Ui, pal: Palette) -> bool {
        let mut changed = false;
        let avail_w = ui.available_width().max(260.0);
        if avail_w < 380.0 {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .selectable_label(
                        self.global.no_cab_left,
                        if self.global.no_cab_left { "L: NO-CAB" } else { "L: CAB ON" },
                    )
                    .clicked()
                {
                    self.global.no_cab_left = !self.global.no_cab_left;
                    changed = true;
                }
                if ui
                    .selectable_label(
                        self.global.no_cab_right,
                        if self.global.no_cab_right { "R: NO-CAB" } else { "R: CAB ON" },
                    )
                    .clicked()
                {
                    self.global.no_cab_right = !self.global.no_cab_right;
                    changed = true;
                }
                let eq_tag = if self.global.eq_enabled {
                    if self.global.eq_post { "EQ: POST" } else { "EQ: PRE" }
                } else {
                    "EQ: OFF"
                };
                if ui.selectable_label(self.global.eq_enabled, eq_tag).clicked() {
                    self.global.eq_enabled = !self.global.eq_enabled;
                    changed = true;
                }
            });
            return changed;
        }

        let (diag_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, 134.0), Sense::hover());
        let p = ui.painter_at(diag_rect);
        p.rect_filled(diag_rect, 6.0, pal.canvas);
        p.rect_stroke(
            diag_rect,
            6.0,
            Stroke::new(1.0_f32, pal.border),
            egui::StrokeKind::Inside,
        );

        let cy = diag_rect.center().y;
        let pad = 10.0;
        let x_in = diag_rect.left() + pad;
        let in_w = (avail_w * 0.17).clamp(72.0, 96.0);
        let dsp_w = (avail_w * 0.19).clamp(80.0, 108.0);
        let x_dsp = x_in + in_w + (avail_w * 0.03).clamp(10.0, 22.0);
        let x_split = x_dsp + dsp_w + (avail_w * 0.03).clamp(10.0, 22.0);
        let x_out = x_split + (avail_w * 0.03).clamp(10.0, 20.0);
        let out_w = (diag_rect.right() - x_out - pad).max(120.0);

        let in_rect = Rect::from_min_size(Pos2::new(x_in, cy - 22.0), Vec2::new(in_w, 44.0));
        let dsp_rect = Rect::from_min_size(Pos2::new(x_dsp, cy - 24.0), Vec2::new(dsp_w, 48.0));
        let row_h = 20.0;
        let row_gap = 4.0;
        let y0 = diag_rect.top() + 9.0;
        let out_l_rect = Rect::from_min_size(Pos2::new(x_out, y0), Vec2::new(out_w * 0.485, row_h));
        let out_r_rect = Rect::from_min_size(
            Pos2::new(x_out + out_w * 0.515, y0),
            Vec2::new(out_w * 0.485, row_h),
        );
        let main_out_rect =
            Rect::from_min_size(Pos2::new(x_out, y0 + row_h + row_gap), Vec2::new(out_w, row_h));
        let hp_rect =
            Rect::from_min_size(Pos2::new(x_out, y0 + (row_h + row_gap) * 2.0), Vec2::new(out_w, row_h));
        let usb_rect =
            Rect::from_min_size(Pos2::new(x_out, y0 + (row_h + row_gap) * 3.0), Vec2::new(out_w, row_h));
        let bt_rect =
            Rect::from_min_size(Pos2::new(x_out, y0 + (row_h + row_gap) * 4.0), Vec2::new(out_w, row_h));

        let wire_st = Stroke::new(1.3_f32, pal.wire);
        p.line_segment([Pos2::new(in_rect.right(), cy), Pos2::new(dsp_rect.left(), cy)], wire_st);
        p.line_segment([Pos2::new(dsp_rect.right(), cy), Pos2::new(x_split, cy)], wire_st);
        let bus_top = out_l_rect.center().y;
        let bus_bot = bt_rect.center().y;
        p.line_segment([Pos2::new(x_split, bus_top), Pos2::new(x_split, bus_bot)], wire_st);
        for ry in [
            bus_top,
            main_out_rect.center().y,
            hp_rect.center().y,
            usb_rect.center().y,
            bus_bot,
        ] {
            p.line_segment([Pos2::new(x_split, ry), Pos2::new(x_out, ry)], wire_st);
        }

        p.rect_filled(in_rect, 5.0, pal.card);
        p.rect_stroke(in_rect, 5.0, Stroke::new(1.1_f32, pal.accent), egui::StrokeKind::Inside);
        p.text(
            Pos2::new(in_rect.center().x, in_rect.top() + 13.0),
            Align2::CENTER_CENTER,
            "GUITAR IN",
            egui::FontId::proportional(9.5),
            pal.accent,
        );
        p.text(
            Pos2::new(in_rect.center().x, in_rect.top() + 29.0),
            Align2::CENTER_CENTER,
            format!("{:+} dB", self.global.input_level_db),
            egui::FontId::monospace(11.0),
            pal.text,
        );

        p.rect_filled(dsp_rect, 5.0, pal.card_alt);
        p.rect_stroke(dsp_rect, 5.0, Stroke::new(1.1_f32, pal.ok), egui::StrokeKind::Inside);
        p.text(
            Pos2::new(dsp_rect.center().x, dsp_rect.top() + 15.0),
            Align2::CENTER_CENTER,
            "12-BLOCK DSP",
            egui::FontId::proportional(9.5),
            pal.text,
        );
        let eq_tag = if self.global.eq_enabled {
            if self.global.eq_post { "EQ: POST" } else { "EQ: PRE" }
        } else {
            "EQ: OFF"
        };
        p.text(
            Pos2::new(dsp_rect.center().x, dsp_rect.top() + 32.0),
            Align2::CENTER_CENTER,
            eq_tag,
            egui::FontId::monospace(9.5),
            if self.global.eq_enabled { pal.accent } else { pal.muted },
        );

        let draw_pill = |r: Rect, label: &str, col: Color32, active: bool| {
            let fill = if active { col.linear_multiply(0.22) } else { pal.card };
            p.rect_filled(r, 4.0, fill);
            p.rect_stroke(
                r,
                4.0,
                Stroke::new(1.0_f32, if active { col } else { pal.border }),
                egui::StrokeKind::Inside,
            );
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional(9.5),
                if active { pal.text } else { pal.muted },
            );
        };

        let l_lbl = if self.global.no_cab_left { "L: NO-CAB" } else { "L: CAB" };
        let r_lbl = if self.global.no_cab_right { "R: NO-CAB" } else { "R: CAB" };
        draw_pill(out_l_rect, l_lbl, if self.global.no_cab_left { pal.warn } else { pal.ok }, true);
        draw_pill(out_r_rect, r_lbl, if self.global.no_cab_right { pal.warn } else { pal.ok }, true);

        let main_out_lbl = match self.global.main_out_mode {
            1 => "MAIN: Mono Sum",
            2 => "MAIN: Left Only",
            _ => "MAIN: Stereo",
        };
        draw_pill(
            main_out_rect,
            main_out_lbl,
            if self.global.main_out_mode == 0 { pal.ok } else { pal.accent },
            true,
        );
        let hp_lbl = if self.global.hp_mode == 0 { "HP: TRS" } else { "HP: TRRS" };
        draw_pill(hp_rect, hp_lbl, pal.accent, true);

        let usb_modes = if self.supports_usb_fx_loop() { 4u8 } else { 3u8 };
        const USB_MODES: [&str; 4] = ["Normal", "DryOut", "Re-Amp", "FX Loop"];
        let usb_lbl = format!(
            "USB: {} ({}%/{}%)",
            USB_MODES[(self.global.usb_mode as usize).min(USB_MODES.len() - 1)],
            self.global.usb_audio_vol,
            self.global.usb_rec_vol
        );
        draw_pill(usb_rect, &usb_lbl, pal.accent, true);

        let bt_state = if !self.bt_enabled {
            "OFF"
        } else {
            match (self.bt_audio_connected, self.ble_connected) {
                (true, true) => "Audio+BLE",
                (true, false) => "Audio",
                (false, true) => "BLE",
                (false, false) => "Ready",
            }
        };
        draw_pill(
            bt_rect,
            &format!("BT: {bt_state} ({}%)", self.global.bt_vol),
            pal.accent,
            self.bt_enabled,
        );

        if ui.interact(out_l_rect, ui.id().with("io_l"), Sense::click()).clicked() {
            self.global.no_cab_left = !self.global.no_cab_left;
            changed = true;
        }
        if ui.interact(out_r_rect, ui.id().with("io_r"), Sense::click()).clicked() {
            self.global.no_cab_right = !self.global.no_cab_right;
            changed = true;
        }
        if ui.interact(main_out_rect, ui.id().with("io_main_mode"), Sense::click()).clicked() {
            self.global.main_out_mode = (self.global.main_out_mode + 1) % 3;
            changed = true;
        }
        if ui.interact(hp_rect, ui.id().with("io_hp"), Sense::click()).clicked() {
            self.global.hp_mode = u8::from(self.global.hp_mode == 0);
            if self.global.hp_mode == 0 {
                self.global.trrs_mic_enabled = false;
            }
            changed = true;
        }
        if ui.interact(usb_rect, ui.id().with("io_usb"), Sense::click()).clicked() {
            self.global.usb_mode = (self.global.usb_mode + 1) % usb_modes;
            changed = true;
        }
        if ui.interact(bt_rect, ui.id().with("io_bt"), Sense::click()).clicked() {
            let next = !self.bt_enabled;
            let res = self.link.as_mut().map(|l| l.set_bt_enabled(next));
            match res {
                Some(Ok(bt)) => {
                    self.apply_bt_diag(&bt);
                    self.status_msg = format!(
                        "Bluetooth turned {}",
                        if self.bt_enabled { "ON" } else { "OFF" }
                    );
                }
                Some(Err(e)) => self.status_msg = format!("BT toggle failed: {e}"),
                None => self.bt_enabled = next,
            }
        }
        changed
    }

    fn render_global_card_audio(&mut self, ui: &mut Ui, pal: Palette, collapsed: &mut bool) -> bool {
        let mut changed = false;
        let out_badge = format!("{:+} dB | {}%", self.global.input_level_db, self.global.output_vol);
        Self::global_block_card(ui, "audio", "AUDIO", &out_badge, collapsed, pal, |ui| {
            Self::global_sub_header(ui, "I/O & ROUTING", pal);
            changed |= self.render_global_io_diagram(ui, pal);
            ui.add_space(6.0);

            Self::global_setting_row(ui, "Main Out Mode", pal, |ui| {
                changed |= segmented_control(
                    ui,
                    "g_main_out",
                    &mut self.global.main_out_mode,
                    &[(0u8, "Stereo"), (1, "Mono Sum"), (2, "Left Only")],
                    pal.accent,
                    pal,
                    true,
                );
            });
            Self::global_setting_row(ui, "Output Vol", pal, |ui| {
                changed |= widget_committed(
                    &ui.add(egui::Slider::new(&mut self.global.output_vol, 0..=100).suffix("%")),
                );
            });
            Self::global_setting_row(ui, "No-Cab L / R", pal, |ui| {
                changed |= ui.checkbox(&mut self.global.no_cab_left, "Left").changed();
                changed |= ui.checkbox(&mut self.global.no_cab_right, "Right").changed();
            });
            Self::global_setting_row(ui, "HP Out Mode", pal, |ui| {
                let mut hp_mode = self.global.hp_mode;
                if segmented_control(
                    ui,
                    "g_hp_mode",
                    &mut hp_mode,
                    &[(0u8, "TRS"), (1, "TRRS")],
                    pal.accent,
                    pal,
                    true,
                ) {
                    self.global.hp_mode = hp_mode;
                    if hp_mode == 0 {
                        self.global.trrs_mic_enabled = false;
                    }
                    changed = true;
                }
            });
            Self::global_setting_row(ui, "USB Routing", pal, |ui| {
                let show_fx_loop = self.supports_usb_fx_loop()
                    || self.global.usb_mode == opengp150_core::USB_MODE_FX_LOOP;
                if show_fx_loop {
                    changed |= segmented_control(
                        ui,
                        "g_usb_mode4",
                        &mut self.global.usb_mode,
                        &[
                            (0u8, "Normal"),
                            (1, "DryOut"),
                            (2, "Re-Amp"),
                            (opengp150_core::USB_MODE_FX_LOOP, "FX Loop"),
                        ],
                        pal.accent,
                        pal,
                        true,
                    );
                } else {
                    changed |= segmented_control(
                        ui,
                        "g_usb_mode3",
                        &mut self.global.usb_mode,
                        &[(0u8, "Normal"), (1, "DryOut"), (2, "Re-Amp")],
                        pal.accent,
                        pal,
                        true,
                    );
                }
            });
            if self.global.usb_mode == opengp150_core::USB_MODE_FX_LOOP {
                ui.label(
                    RichText::new("48 kHz HS USB: Ch 1–2 insert send/return · Ch 3–4 DI · Ch 5–6 post-FX record")
                        .size(9.5)
                        .color(pal.muted),
                );
                ui.add_space(2.0);
            }
            Self::global_setting_row(ui, "USB Play Vol", pal, |ui| {
                changed |= widget_committed(
                    &ui.add(egui::Slider::new(&mut self.global.usb_audio_vol, 0..=100).suffix("%")),
                );
            });
            Self::global_setting_row(ui, "USB Rec Vol", pal, |ui| {
                changed |= widget_committed(
                    &ui.add(egui::Slider::new(&mut self.global.usb_rec_vol, 0..=100).suffix("%")),
                );
            });
            Self::global_setting_row(ui, "Re-Amp Dry Monitor", pal, |ui| {
                changed |= ui.checkbox(&mut self.global.reamp_dry_monitor, "On").changed();
            });
            Self::global_setting_row(ui, "Global EQ", pal, |ui| {
                if ui
                    .selectable_label(
                        self.global.eq_enabled,
                        if self.global.eq_enabled { "On" } else { "Off" },
                    )
                    .clicked()
                {
                    self.global.eq_enabled = !self.global.eq_enabled;
                    changed = true;
                }
                ui.label(
                    RichText::new(if self.global.eq_post { "Post" } else { "Pre" })
                        .small()
                        .color(pal.muted),
                );
                if ui.small_button("Open Global EQ >").clicked() {
                    self.system_tab = SystemTab::GlobalEq;
                }
            });
            Self::global_setting_row(ui, "Preset Spillover", pal, |ui| {
                changed |= ui.checkbox(&mut self.global.preset_spillover, "Trails On").changed();
            });

            Self::global_sub_header(ui, "TRRS MIC INPUT", pal);
            Self::global_setting_row(ui, "TRRS Mic", pal, |ui| {
                let mut trrs_on = self.global.trrs_mic_enabled;
                if segmented_control(
                    ui,
                    "g_trrs_mic",
                    &mut trrs_on,
                    &[(false, "OFF"), (true, "ON")],
                    pal.accent,
                    pal,
                    true,
                ) {
                    self.global.trrs_mic_enabled = trrs_on;
                    if trrs_on {
                        self.global.hp_mode = 1;
                    }
                    changed = true;
                }
                if self.global.trrs_mic_enabled && self.global.hp_mode == 0 {
                    ui.label(
                        RichText::new("Requires HP Out = TRRS")
                            .size(9.5)
                            .color(pal.warn),
                    );
                }
            });
            Self::global_setting_row(ui, "Mic Volume", pal, |ui| {
                changed |= widget_committed(
                    &ui.add(egui::Slider::new(&mut self.global.trrs_mic_vol, 0..=100).suffix("%")),
                );
            });
            Self::global_setting_row(ui, "Mic Output", pal, |ui| {
                changed |= segmented_control(
                    ui,
                    "g_trrs_route",
                    &mut self.global.trrs_mic_route,
                    &[
                        (opengp150_core::TRRS_MIC_ROUTE_PHONE_CAM, "Phone/Cam"),
                        (opengp150_core::TRRS_MIC_ROUTE_MONITOR_LIVE, "Monitor"),
                        (opengp150_core::TRRS_MIC_ROUTE_USB_34, "USB 3–4"),
                    ],
                    pal.accent,
                    pal,
                    true,
                );
            });
            let trrs_caption = match self.global.trrs_mic_route {
                opengp150_core::TRRS_MIC_ROUTE_MONITOR_LIVE => {
                    "Mixes mic into live Headphones/Main Out + USB capture."
                }
                opengp150_core::TRRS_MIC_ROUTE_USB_34 => {
                    "Isolates mic onto USB Capture Ch 3–4 for DAW recording; zero live feedback, Ch 1–2 untouched."
                }
                _ => {
                    "Stock default: mixes mic + guitar into USB Ch 1–2 & 5–6 for phone/camera OTG apps, zero live speaker feedback."
                }
            };
            ui.label(RichText::new(trrs_caption).size(9.5).color(pal.muted));
            ui.add_space(2.0);

            Self::global_sub_header(ui, "INPUT CALIBRATION", pal);
            Self::global_setting_row(ui, "ADC Input Mode", pal, |ui| {
                if segmented_control(
                    ui,
                    "g_adc_input_mode",
                    &mut self.global.adc_input_mode,
                    &[
                        (opengp150_core::ADC_INPUT_MODE_DUAL_AUTO, "Dual Auto"),
                        (opengp150_core::ADC_INPUT_MODE_LEFT_0DB, "Left 0 dB"),
                        (opengp150_core::ADC_INPUT_MODE_RIGHT_20DB, "Right +20 dB"),
                    ],
                    pal.accent,
                    pal,
                    true,
                ) {
                    changed = true;
                }
            });
            let adc_caption = match self.global.adc_input_mode {
                opengp150_core::ADC_INPUT_MODE_LEFT_0DB => {
                    "Left ADC only (0 dB): maximum headroom, zero crossfade."
                }
                opengp150_core::ADC_INPUT_MODE_RIGHT_20DB => {
                    "Right ADC only (+20 dB, compensated -20 dB): higher sensitivity for quiet pickups."
                }
                _ => "Dual Auto crossfades Right (+20 dB) to Left (0 dB) based on signal envelope.",
            };
            ui.label(RichText::new(adc_caption).size(9.5).color(pal.muted));
            Self::global_setting_row(ui, "Input Trim / Pad", pal, |ui| {
                changed |= widget_committed(
                    &ui.add(
                        egui::Slider::new(&mut self.global.input_level_db, -12..=12)
                            .clamping(egui::SliderClamping::Never)
                            .suffix(" dB"),
                    )
                    .on_hover_text("Range: -12..+12 dB (preserves ±20 dB firmware calibration)"),
                );
                if ui.small_button("0.0 dB").clicked() {
                    self.global.input_level_db = 0;
                    changed = true;
                }
            });

            // 5-Second "Strum Hard" Gain Calibration wizard
            Frame::new()
                .fill(pal.bg)
                .corner_radius(CornerRadius::same(6))
                .stroke(Stroke::new(
                    1.0_f32,
                    if self.auto_trim_until.is_some() { pal.warn } else { pal.border },
                ))
                .inner_margin(Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("5s Gain Cal:").small().strong().color(pal.accent));
                        if let Some(deadline) = self.auto_trim_until {
                            let now = std::time::Instant::now();
                            if now >= deadline {
                                let pk = self.auto_trim_peak;
                                self.auto_trim_until = None;
                                if pk < 0.001 {
                                    self.auto_trim_msg = format!(
                                        "Signal too quiet (<-60 dBFS); kept {} dB.",
                                        self.global.input_level_db
                                    );
                                } else {
                                    let next_db = opengp150_core::recommend_gain_calibration_db(
                                        pk,
                                        self.global.input_level_db,
                                    );
                                    let pk_db = 20.0 * pk.max(1e-6).log10();
                                    self.global.input_level_db = next_db;
                                    self.auto_trim_msg = format!(
                                        "Raw peak {pk_db:.1} dBFS -> Applied {next_db:+} dB (target -6 dBFS)."
                                    );
                                    changed = true;
                                }
                            } else {
                                let rem = deadline.duration_since(now).as_secs_f32();
                                let live_db = 20.0 * self.auto_trim_live_peak.max(1e-5).log10();
                                let pk_db = 20.0 * self.auto_trim_peak.max(1e-5).log10();
                                let bar_frac = ((live_db + 60.0) / 60.0).clamp(0.0, 1.0);
                                ui.ctx().request_repaint();
                                ui.colored_label(
                                    pal.warn,
                                    format!("Strum hard! {rem:.1}s | Live {live_db:.0} | Pk {pk_db:.1} dBFS"),
                                );
                                ui.add_sized(Vec2::new(110.0, 10.0), egui::ProgressBar::new(bar_frac));
                                if ui.small_button("Cancel").clicked() {
                                    self.auto_trim_until = None;
                                    self.auto_trim_msg = "Gain Calibration cancelled.".to_string();
                                }
                            }
                        } else if ui.small_button("Start 5s Gain Calibration").clicked() {
                            self.auto_trim_until =
                                Some(std::time::Instant::now() + std::time::Duration::from_secs(5));
                            self.auto_trim_peak = 0.0;
                            self.auto_trim_live_peak = 0.0;
                            self.auto_trim_msg = "Strum your loudest chord for 5 seconds...".to_string();
                        }
                        if !self.auto_trim_msg.is_empty() && self.auto_trim_until.is_none() {
                            ui.colored_label(pal.ok, RichText::new(&self.auto_trim_msg).small());
                        }
                    });
                });

            ui.add_space(5.0);
            let raw_pk = self
                .custom_ext_diag
                .map(|e| e.raw_adc_peak)
                .or_else(|| self.custom_telemetry.map(|t| t.input_peak))
                .unwrap_or(0.0);
            let post_pk = self
                .custom_ext_diag
                .map(|e| e.post_dsp_peak)
                .or_else(|| self.custom_telemetry.map(|t| t.output_peak))
                .unwrap_or(0.0);
            Self::global_dbfs_bar(ui, "Raw ADC dBFS", raw_pk, pal);
            ui.add_space(2.0);
            Self::global_dbfs_bar(ui, "Post-DSP dBFS", post_pk, pal);
            ui.label(
                RichText::new("Clip LED trips at >= -0.5 dBFS")
                    .size(9.5)
                    .color(pal.muted),
            );
        });
        changed
    }

    fn render_global_card_control(&mut self, ui: &mut Ui, pal: Palette, collapsed: &mut bool) -> bool {
        let mut changed = false;
        const EXP_TARGETS: [&str; 8] = [
            "Preset", "Wah Pos", "Vol Block", "Out Vol", "Amp Gain", "Delay Mix", "Off", "Whammer",
        ];
        const FS_MODES: [(u8, &str); 5] = [
            (0, "Preset"),
            (1, "Stomp"),
            (2, "Scene"),
            (3, "Hybrid"),
            (4, "Setlist"),
        ];
        let badge = format!(
            "Ch {} | {}",
            if self.global.midi_channel == 0 {
                "Omni".to_string()
            } else {
                self.global.midi_channel.to_string()
            },
            FS_MODES[(self.global.footswitch_mode as usize).min(4)].1
        );
        Self::global_block_card(ui, "control", "CONTROL", &badge, collapsed, pal, |ui| {
            // --- MIDI ---
            Self::global_sub_header(ui, "MIDI", pal);
            Self::global_setting_row(ui, "MIDI Channel", pal, |ui| {
                changed |= widget_committed(
                    &ui.add(egui::DragValue::new(&mut self.global.midi_channel).range(0..=16)),
                );
                ui.label(RichText::new("(0 = Omni)").small().color(pal.muted));
            });
            Self::global_setting_row(ui, "MIDI Input Source", pal, |ui| {
                changed |= segmented_control(
                    ui,
                    "g_midi_src",
                    &mut self.global.midi_in_source,
                    &[(3u8, "All"), (0, "TRS"), (1, "USB"), (2, "BLE")],
                    pal.accent,
                    pal,
                    true,
                );
            });
            Self::global_setting_row(ui, "CC Profile", pal, |ui| {
                changed |= segmented_control(
                    ui,
                    "g_cc_profile",
                    &mut self.global.midi_cc_profile,
                    &[(0u8, "Factory CC"), (1, "Custom")],
                    pal.accent,
                    pal,
                    true,
                );
            });
            Self::global_setting_row(ui, "TX & Clock Sync", pal, |ui| {
                changed |= ui.checkbox(&mut self.global.midi_tx_feedback, "TX Feedback").changed();
                changed |= ui.checkbox(&mut self.global.midi_clock_sync, "Clock Sync").changed();
            });
            Self::global_setting_row(ui, "Global CCs", pal, |ui| {
                fn cc_opt_drag(ui: &mut Ui, label: &str, cc: &mut u8, pal: Palette) -> bool {
                    ui.label(RichText::new(label).small().color(pal.muted));
                    let mut v = if *cc == 0xFF { -1i16 } else { (*cc & 0x7F) as i16 };
                    let resp = ui.add(
                        egui::DragValue::new(&mut v).range(-1..=127).custom_formatter(|x, _| {
                            if (x as i16) < 0 {
                                "Off".to_string()
                            } else {
                                format!("CC{}", x as i16)
                            }
                        }),
                    );
                    if resp.changed() {
                        *cc = if v < 0 { 0xFF } else { (v as u8) & 0x7F };
                    }
                    widget_committed(&resp)
                }
                changed |= cc_opt_drag(ui, "Vol", &mut self.global.global_cc_vol, pal);
                changed |= cc_opt_drag(ui, "In", &mut self.global.global_cc_gain, pal);
                changed |= cc_opt_drag(ui, "Stomp", &mut self.global.global_cc_stomp_mode, pal);
            });
            self.render_bt_bridge_controls(ui, pal);
            ui.add_space(4.0);
            // Compact Live MIDI Monitor chips
            let md = self.midi_diag;
            let last_tr = if md.last_status == 0 {
                "--"
            } else {
                match md.last_transport {
                    1 => "BLE",
                    2 => "TRS",
                    _ => "USB",
                }
            };
            ui.horizontal_wrapped(|ui| {
                let last_txt = if md.last_status == 0 {
                    "--".to_string()
                } else {
                    format!("{last_tr} {:02X} {:02X} {:02X}", md.last_status, md.last_d1, md.last_d2)
                };
                ui.label(
                    RichText::new(format!(
                        "USB {} · BLE {} · TRS {} · TX {} · Last {last_txt}",
                        md.usb_midi_rx, md.ble_midi_rx, md.trs_midi_rx, md.usb_midi_tx
                    ))
                    .monospace()
                    .size(10.0)
                    .color(pal.muted),
                );
                if ui.small_button("Visual 2x6 MIDI/Stomp >").clicked() {
                    self.midi_view_visual = true;
                    self.workspace_view = WorkspaceView::Stomps;
                }
            });

            // --- EXPRESSION (EXP 1-A / 1-B) ---
            Self::global_sub_header(ui, "EXPRESSION (EXP 1-A / 1-B)", pal);
            Self::global_setting_row(ui, "EXP/FS 6.35mm Jack", pal, |ui| {
                let mut jack_m = self.global.ext_jack_mode;
                if segmented_control(
                    ui,
                    "g_ext_jack",
                    &mut jack_m,
                    &[(0u8, "Dual FS"), (1, "Ext EXP"), (2, "TRS MIDI")],
                    pal.accent,
                    pal,
                    true,
                ) {
                    self.global.ext_jack_mode = jack_m;
                    if jack_m != 1 {
                        self.global.exp_source = 0;
                    } else if self.global.exp_source == 0 {
                        self.global.exp_source = 2;
                    }
                    changed = true;
                }
                let exp1b = self.custom_telemetry.is_some_and(|t| t.exp1_b_active);
                let ped_col = if exp1b { pal.warn } else { pal.ok };
                ui.label(
                    RichText::new(if exp1b { "EXP 1-B" } else { "EXP 1-A" })
                        .size(10.0)
                        .strong()
                        .color(ped_col),
                );
            });
            Self::global_setting_row(ui, "EXP1-A Target / Cal", pal, |ui| {
                egui::ComboBox::from_id_salt("g6_exp1_tgt")
                    .width(86.0)
                    .selected_text(EXP_TARGETS[(self.global.exp_target as usize).min(7)])
                    .show_ui(ui, |ui| {
                        for (i, &lbl) in EXP_TARGETS.iter().enumerate() {
                            changed |= ui.selectable_value(&mut self.global.exp_target, i as u8, lbl).changed();
                        }
                    });
                changed |= widget_committed(&ui.add(egui::DragValue::new(&mut self.global.exp_cal_min).range(0..=4095)));
                ui.label(RichText::new("..").small().color(pal.muted));
                changed |= widget_committed(&ui.add(egui::DragValue::new(&mut self.global.exp_cal_max).range(0..=4095)));
            });
            Self::global_setting_row(ui, "EXP1-B Target", pal, |ui| {
                egui::ComboBox::from_id_salt("g6_exp1b_tgt")
                    .width(120.0)
                    .selected_text(EXP_TARGETS[(self.global.exp1_b_target as usize).min(7)])
                    .show_ui(ui, |ui| {
                        for (i, &lbl) in EXP_TARGETS.iter().enumerate() {
                            changed |= ui.selectable_value(&mut self.global.exp1_b_target, i as u8, lbl).changed();
                        }
                    });
            });
            Self::global_setting_row(ui, "EXP2 Target / Cal", pal, |ui| {
                egui::ComboBox::from_id_salt("g6_exp2_tgt")
                    .width(86.0)
                    .selected_text(EXP_TARGETS[(self.global.exp2_target as usize).min(7)])
                    .show_ui(ui, |ui| {
                        for (i, &lbl) in EXP_TARGETS.iter().enumerate() {
                            changed |= ui.selectable_value(&mut self.global.exp2_target, i as u8, lbl).changed();
                        }
                    });
                changed |= widget_committed(&ui.add(egui::DragValue::new(&mut self.global.exp2_cal_min).range(0..=4095)));
                ui.label(RichText::new("..").small().color(pal.muted));
                changed |= widget_committed(&ui.add(egui::DragValue::new(&mut self.global.exp2_cal_max).range(0..=4095)));
            });
            Self::global_setting_row(ui, "Curve / Invert", pal, |ui| {
                changed |= segmented_control(
                    ui,
                    "g_exp_curve",
                    &mut self.global.exp_curve,
                    &[(0u8, "Lin"), (1, "Log"), (2, "Exp"), (3, "S-Curve")],
                    pal.accent,
                    pal,
                    true,
                );
                changed |= ui.checkbox(&mut self.global.exp_invert, "Invert").changed();
            });
            Self::global_setting_row(ui, "Toe-Press Sens", pal, |ui| {
                changed |= widget_committed(
                    &ui.add(
                        egui::Slider::new(&mut self.global.exp1_toe_thresh, 0..=100).custom_formatter(
                            |v, _| if v < 0.5 { "Off".to_string() } else { format!("{v:.0}%") },
                        ),
                    )
                    .on_hover_text("Heavy toe-press sensitivity to toggle EXP 1-A <-> EXP 1-B (higher % = lighter press, 0 = Off)"),
                );
            });
            Self::global_setting_row(ui, "Hard-Press Cal", pal, |ui| {
                let hw_exp1 = self
                    .custom_ext_diag
                    .and_then(|d| (d.exp1_raw <= 4095).then_some(d.exp1_raw));
                changed |= widget_committed(
                    &ui.add(
                        egui::DragValue::new(&mut self.global.exp1_toe_cal_raw)
                            .range(0..=4095)
                            .custom_formatter(|v, _| {
                                if v < 0.5 {
                                    "Auto".to_string()
                                } else {
                                    format!("{v:.0}")
                                }
                            }),
                    )
                    .on_hover_text("Calibrated raw ADC value for EXP1 hard toe press (0 = Auto margin above EXP1 Max)"),
                );
                if ui
                    .add_enabled(hw_exp1.is_some(), egui::Button::new("Capture Live").small())
                    .on_hover_text("Press pedal firmly past 100% toe and click to record live ADC value")
                    .clicked()
                    && let Some(raw) = hw_exp1
                {
                    self.global.exp1_toe_cal_raw = raw;
                    changed = true;
                }
                if ui
                    .small_button("Auto")
                    .on_hover_text("Reset hard-press calibration to automatic margin")
                    .clicked()
                {
                    self.global.exp1_toe_cal_raw = 0;
                    changed = true;
                }
            });
            Self::global_setting_row(ui, "Auto-Engage Thr", pal, |ui| {
                ui.label(RichText::new("EXP1").small().color(pal.muted));
                changed |= widget_committed(
                    &ui.add(
                        egui::DragValue::new(&mut self.global.exp_auto_engage)
                            .range(0..=95)
                            .custom_formatter(|v, _| if v < 0.5 { "Off".to_string() } else { format!("{v:.0}%") }),
                    ),
                );
                ui.label(RichText::new("EXP2").small().color(pal.muted));
                changed |= widget_committed(
                    &ui.add(
                        egui::DragValue::new(&mut self.global.exp2_auto_engage)
                            .range(0..=95)
                            .custom_formatter(|v, _| if v < 0.5 { "Off".to_string() } else { format!("{v:.0}%") }),
                    ),
                );
            });
            Self::global_setting_row(ui, "EXP1 Pos Engage", pal, |ui| {
                changed |= segmented_control(
                    ui,
                    "g_exp1_pos",
                    &mut self.global.exp1_auto_engage_mode,
                    &[(0u8, "Off"), (1, "Heel-Off"), (2, "Toe-Off")],
                    pal.accent,
                    pal,
                    true,
                );
            });
            Self::global_setting_row(ui, "EXP2 Pos Engage", pal, |ui| {
                changed |= segmented_control(
                    ui,
                    "g_exp2_pos",
                    &mut self.global.exp2_auto_engage_mode,
                    &[(0u8, "Off"), (1, "Heel-Off"), (2, "Toe-Off")],
                    pal.accent,
                    pal,
                    true,
                );
            });
            Self::global_setting_row(ui, "Deadzone / Delay", pal, |ui| {
                ui.label(RichText::new("DZ").small().color(pal.muted));
                changed |= widget_committed(
                    &ui.add(egui::DragValue::new(&mut self.global.exp_auto_deadzone).range(2..=20).suffix("%")),
                );
                ui.label(RichText::new("Delay").small().color(pal.muted));
                let mut delay_ms = (self.global.exp_disengage_delay_10ms.clamp(25, 60) as u16) * 10;
                let resp = ui.add(egui::DragValue::new(&mut delay_ms).range(250..=600).suffix(" ms"));
                if resp.changed() {
                    self.global.exp_disengage_delay_10ms = ((delay_ms + 5) / 10).clamp(25, 60) as u8;
                }
                changed |= widget_committed(&resp);
            });
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("EXP / FS Assign >").clicked() {
                        self.system_tab = SystemTab::CtrlMap;
                    }
                });
            });

            // --- FOOTSWITCHES & LEDS ---
            Self::global_sub_header(ui, "FOOTSWITCHES & LEDS", pal);
            Self::global_setting_row(ui, "Footswitch Mode", pal, |ui| {
                let mut fs_m = self.global.footswitch_mode;
                if segmented_control(ui, "g_fs_mode", &mut fs_m, &FS_MODES, pal.accent, pal, true) {
                    self.global.footswitch_mode = fs_m;
                    if let Some(link) = self.link.as_mut()
                        && let Ok((fm, stomps)) = link.set_footswitch_mode(fs_m)
                    {
                        self.global.footswitch_mode = fm;
                        self.midi_cfg.stomps = stomps;
                    }
                    changed = true;
                }
            });
            Self::global_setting_row(ui, "Enabled Modes", pal, |ui| {
                let mut mask = self.global.enabled_fs_modes & opengp150_core::DEFAULT_ENABLED_FS_MODES;
                if mask == 0 {
                    mask = 0x01;
                }
                let on_count = mask.count_ones();
                for (bit, lbl) in [
                    (0u8, "Preset"),
                    (1, "Stomp"),
                    (2, "Scene"),
                    (3, "Hybrid"),
                    (4, "Setlist"),
                ] {
                    let is_on = (mask & (1u8 << bit)) != 0;
                    let can_toggle_off = on_count > 1;
                    let btn = egui::Button::new(
                        RichText::new(lbl).small().strong().color(if is_on {
                            wcag_contrast_fg(pal.accent)
                        } else {
                            pal.muted
                        }),
                    )
                    .fill(if is_on { pal.accent } else { pal.card_alt })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if is_on { pal.accent } else { pal.border },
                    ))
                    .corner_radius(CornerRadius::same(5));
                    let resp = ui.add_enabled(!is_on || can_toggle_off, btn).on_hover_text(
                        if is_on && !can_toggle_off {
                            "At least one footswitch mode must remain enabled"
                        } else {
                            "Include or hide this mode from Hold FS B / FS A+B cycling"
                        },
                    );
                    if resp.clicked() {
                        mask ^= 1u8 << bit;
                        if mask == 0 {
                            mask = 1u8 << bit;
                        }
                        self.global.enabled_fs_modes = mask;
                        self.global.setlist_in_cycle = (mask & (1u8 << 4)) != 0;
                        changed = true;
                    }
                }
            });
            Self::global_setting_row(ui, "Hybrid Layout", pal, |ui| {
                let mut hl = self.global.hybrid_layout.min(opengp150_core::HYBRID_LAYOUT_SCENE_PRESET);
                if segmented_control(
                    ui,
                    "g_hybrid_layout",
                    &mut hl,
                    &[
                        (opengp150_core::HYBRID_LAYOUT_CLASSIC, "Classic"),
                        (opengp150_core::HYBRID_LAYOUT_PRESET_FIRST, "Preset-First"),
                        (opengp150_core::HYBRID_LAYOUT_SCENE_PRESET, "Scene + Preset"),
                    ],
                    pal.accent,
                    pal,
                    true,
                ) {
                    self.global.hybrid_layout = hl;
                    changed = true;
                }
            });
            {
                let summary = match self.global.hybrid_layout {
                    opengp150_core::HYBRID_LAYOUT_PRESET_FIRST => {
                        "Tap A: Preset +  |  Hold A: Preset -  |  Tap B: Stomp/Scene  |  Hold B: Tap Tempo"
                    }
                    opengp150_core::HYBRID_LAYOUT_SCENE_PRESET => {
                        "Tap A: Scene -  |  Tap B: Scene +  |  Hold A: Preset -  |  Hold B: Preset +"
                    }
                    _ => {
                        "Tap A: Preset +  |  Tap B: Scene +  |  Hold A: Tap Tempo  |  Hold B: Cycle Modes"
                    }
                };
                ui.horizontal(|ui| {
                    ui.add_space(132.0);
                    ui.label(RichText::new(summary).small().color(pal.muted));
                });
                ui.add_space(2.0);
            }
            Self::global_setting_row(ui, "FS A+B Hold", pal, |ui| {
                changed |= segmented_control(
                    ui,
                    "g_fs_ab_hold",
                    &mut self.global.fs_ab_hold_mode,
                    &[
                        (opengp150_core::FS_AB_HOLD_DIRECT_LOOPER, "Direct Looper"),
                        (opengp150_core::FS_AB_HOLD_CYCLE_MODES, "Cycle Modes"),
                    ],
                    pal.accent,
                    pal,
                    true,
                );
            });
            const LED_NAMES: [&str; 8] =
                ["Auto", "Red", "Green", "Amber", "Blue", "Mag", "Cyan", "White"];
            let mut stomp_update: Option<(usize, StompAssign)> = None;
            for (idx, fs_lbl) in [(0usize, "FS A Hold & LED"), (1usize, "FS B Hold & LED")] {
                if let Some(st_copy) = self.midi_cfg.stomps.get(idx).copied() {
                    let mut st = st_copy;
                    let mut dirty = false;
                    Self::global_setting_row(ui, fs_lbl, pal, |ui| {
                        let is_hold = st.behavior == 1;
                        if ui
                            .selectable_label(is_hold, if is_hold { "Hold" } else { "Latch" })
                            .on_hover_text("Toggle Latch vs Momentary Hold behavior")
                            .clicked()
                        {
                            st.behavior = if is_hold { 0 } else { 1 };
                            dirty = true;
                        }
                        for ci in 0..=opengp150_core::FS_LED_MAX {
                            let col = Self::global_swatch_color(ci, pal);
                            let sel = st.led_color == ci;
                            let (r, resp) = ui.allocate_exact_size(Vec2::splat(13.0), Sense::click());
                            ui.painter().circle_filled(r.center(), 5.0, col);
                            ui.painter().circle_stroke(
                                r.center(),
                                5.5,
                                Stroke::new(
                                    if sel { 1.8_f32 } else { 0.8_f32 },
                                    if sel { pal.text } else { pal.border },
                                ),
                            );
                            if resp.on_hover_text(LED_NAMES[ci as usize]).clicked() {
                                st.led_color = ci;
                                dirty = true;
                            }
                        }
                    });
                    if dirty {
                        stomp_update = Some((idx, st));
                    }
                }
            }
            if let Some((idx, st)) = stomp_update {
                self.push_stomp_update(idx, st);
            }
            Self::global_setting_row(ui, "Scene LEDs (S1–S4)", pal, |ui| {
                for s_idx in 0..4usize {
                    let cur = self.global.scene_led_colors[s_idx].min(opengp150_core::FS_LED_MAX);
                    let col = Self::global_swatch_color(cur, pal);
                    let btn = egui::Button::new(
                        RichText::new(format!("S{}", s_idx + 1))
                            .small()
                            .strong()
                            .color(pal.canvas),
                    )
                    .fill(col)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(5));
                    if ui
                        .add(btn)
                        .on_hover_text(format!("S{}: {} (click to cycle)", s_idx + 1, LED_NAMES[cur as usize]))
                        .clicked()
                    {
                        self.global.scene_led_colors[s_idx] = (cur + 1) % (opengp150_core::FS_LED_MAX + 1);
                        changed = true;
                    }
                }
            });
        });
        changed
    }

    fn render_global_card_engine(&mut self, ui: &mut Ui, pal: Palette, collapsed: &mut bool) -> bool {
        let mut changed = false;
        let is_44k = self.audio_cfg.sample_rate < 46_000;
        let badge = if is_44k { "44.1 kHz" } else { "48.0 kHz" };
        Self::global_block_card(ui, "engine", "ENGINE & TELEMETRY", badge, collapsed, pal, |ui| {
            Self::global_sub_header(ui, "CPU & IR ENGINE", pal);
            Self::global_setting_row(ui, "CPU Mode", pal, |ui| {
                const CPU_MODES: [(u8, &str); 6] = [
                    (1, "ECO"),
                    (0, "AUTO"),
                    (2, "STOCK"),
                    (3, "BOOST"),
                    (4, "TURBO"),
                    (5, "EXTREME"),
                ];
                changed |= segmented_control(
                    ui,
                    "g_cpu_mode",
                    &mut self.global.cpu_mode,
                    &CPU_MODES,
                    pal.accent,
                    pal,
                    true,
                );
            });
            let temp_c = self.custom_nam_diag.map(|n| n.die_temp_c);
            let bat_pct = self
                .custom_telemetry
                .map(|t| t.battery_pct)
                .or_else(|| self.custom_ext_diag.map(|e| e.bat_pct))
                .unwrap_or(255);
            let guard_msg = if let Some(t) = temp_c && t >= 78 {
                ("Thermal Guard: Active (High Temp)", pal.danger)
            } else if bat_pct <= 15 {
                ("Battery Guard: Low Battery", pal.warn)
            } else {
                ("Thermal / Battery Guard: Nominal", pal.ok)
            };
            ui.label(RichText::new(guard_msg.0).small().color(guard_msg.1));
            ui.add_space(4.0);

            Self::global_setting_row(ui, "IR Resolution", pal, |ui| {
                let mut cur_taps = if matches!(self.audio_cfg.ir_taps, 512 | 1024 | 2048) {
                    self.audio_cfg.ir_taps
                } else {
                    match self.global.ir_taps_pref {
                        1 => 1024,
                        2 => 2048,
                        _ => 512,
                    }
                };
                if segmented_control(
                    ui,
                    "g_ir_taps",
                    &mut cur_taps,
                    &[(512u16, "512"), (1024, "1024"), (2048, "2048")],
                    pal.accent,
                    pal,
                    true,
                ) {
                    changed |= self.set_cab_ir_taps(cur_taps);
                }
            });

            // Unified IR Precision (exact shared handler with top-bar contextual menu & Engine tab)
            Self::global_setting_row(ui, "IR Precision", pal, |ui| {
                let mut next_44k = is_44k;
                if segmented_control(
                    ui,
                    "g_ir_prec",
                    &mut next_44k,
                    &[(true, "44.1 kHz"), (false, "48.0 kHz")],
                    pal.accent,
                    pal,
                    true,
                ) {
                    self.set_cab_ir_precision_44k(next_44k);
                }
            });
            Self::global_setting_row(ui, "Knob Step", pal, |ui| {
                changed |= ui.checkbox(&mut self.global.fine_param_step, "Fine 0.1").changed();
            });
            Self::global_setting_row(ui, "Auto-Save Preset", pal, |ui| {
                changed |= ui.checkbox(&mut self.global.auto_save_preset, "On Switch").changed();
            });

            // --- LIVE TELEMETRY ---
            Self::global_sub_header(ui, "LIVE TELEMETRY", pal);
            let tel = self.custom_telemetry;
            let nd = self.custom_nam_diag;
            let dsp_pct = tel.map(|t| t.dsp_load_pct).unwrap_or(0.0);
            let dsp_col = if dsp_pct >= 88.0 {
                pal.danger
            } else if dsp_pct >= 70.0 {
                pal.warn
            } else {
                pal.ok
            };
            let mhz = nd.map(|n| n.cpu_mhz).unwrap_or(0);
            let die_c = nd.map(|n| n.die_temp_c).unwrap_or(0);
            let temp_col = if die_c >= 80 {
                pal.danger
            } else if die_c >= 68 {
                pal.warn
            } else {
                pal.ok
            };
            let skips = nd.map(|n| n.overrun_skips).unwrap_or(0);
            let blocks = tel.map(|t| t.sai_blocks).unwrap_or(0);

            let tile_fn = |ui: &mut Ui, lbl: &str, val: String, col: Color32, bar: Option<f32>| {
                Frame::new()
                    .fill(pal.bg)
                    .corner_radius(CornerRadius::same(6))
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .inner_margin(Margin::symmetric(8, 6))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width().max(64.0));
                        ui.label(RichText::new(lbl).size(9.5).color(pal.muted));
                        ui.label(RichText::new(val).monospace().strong().size(13.0).color(col));
                        if let Some(frac) = bar {
                            let (r, _) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width().max(40.0), 5.0),
                                Sense::hover(),
                            );
                            let p = ui.painter_at(r);
                            p.rect_filled(r, 2.0, pal.canvas);
                            p.rect_filled(
                                Rect::from_min_size(
                                    r.min,
                                    Vec2::new(r.width() * frac.clamp(0.0, 1.0), r.height()),
                                ),
                                2.0,
                                col,
                            );
                        }
                    });
            };
            ui.columns(2, |cols| {
                tile_fn(&mut cols[0], "DSP %", format!("{dsp_pct:.1}%"), dsp_col, Some(dsp_pct / 100.0));
                tile_fn(
                    &mut cols[1],
                    "ACTIVE MHZ",
                    if mhz > 0 { format!("{mhz} MHz") } else { "--".to_string() },
                    pal.accent,
                    None,
                );
            });
            ui.add_space(4.0);
            ui.columns(2, |cols| {
                tile_fn(
                    &mut cols[0],
                    "DIE TEMP °C",
                    if mhz > 0 || die_c != 0 { format!("{die_c}°C") } else { "--".to_string() },
                    temp_col,
                    None,
                );
                tile_fn(
                    &mut cols[1],
                    "OVERRUNS X / Y",
                    format!("{skips} / {blocks}"),
                    if skips > 0 { pal.warn } else { pal.text },
                    None,
                );
            });

            if let Some(n) = nd {
                ui.add_space(6.0);
                let eff_hz = if n.cpu_mhz > 0 {
                    n.cpu_mhz as u64 * 1_000_000
                } else {
                    600_000_000
                };
                let budget = ((eff_hz * opengp150_core::AUDIO_BLOCK_SAMPLES as u64)
                    / opengp150_core::SAMPLE_RATE as u64)
                    .max(1) as f32;
                let nam_c = n.nam_cycles as f32;
                let cab_c = (n.cab_cycles + n.ir_b_cycles) as f32;
                let fx_c = (n.wb_cycles
                    + n.eq_cycles
                    + n.mod_cycles
                    + n.delay_cycles
                    + n.reverb_cycles
                    + n.other_fx_cycles) as f32;
                let tot_c = n.isr_cycles as f32;
                for (lbl, cyc, col) in [
                    ("NAM", nam_c, pal.amp_mix),
                    ("CAB", cab_c, pal.accent),
                    ("FX", fx_c, pal.ok),
                    ("Total cyc", tot_c, dsp_col),
                ] {
                    ui.horizontal(|ui| {
                        ui.add_sized(
                            Vec2::new(62.0, 14.0),
                            egui::Label::new(RichText::new(lbl).small().color(pal.muted)),
                        );
                        let bw = (ui.available_width() - 80.0).max(50.0);
                        let (r, _) = ui.allocate_exact_size(Vec2::new(bw, 7.0), Sense::hover());
                        let p = ui.painter_at(r);
                        p.rect_filled(r, 2.0, pal.canvas);
                        p.rect_filled(
                            Rect::from_min_size(
                                r.min,
                                Vec2::new(r.width() * (cyc / budget).clamp(0.0, 1.0), r.height()),
                            ),
                            2.0,
                            col,
                        );
                        ui.monospace(RichText::new(format!("{:.0}", cyc)).small().color(pal.text));
                    });
                }
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Engine Telemetry >").clicked() {
                        self.system_tab = SystemTab::CustomFw;
                    }
                });
            });
        });
        changed
    }

    fn render_global_card_looper(&mut self, ui: &mut Ui, pal: Palette, collapsed: &mut bool) -> (bool, bool) {
        let mut changed = false;
        let mut drum_changed = false;
        let badge = format!("{} BPM", self.drum.bpm);
        Self::global_block_card(ui, "looper", "LOOPER & RHYTHM", &badge, collapsed, pal, |ui| {
            Self::global_sub_header(ui, "LOOPER", pal);
            let lp = self.looper;
            let mut lp_dirty = false;
            let mut post_fx = lp.post_fx;
            let mut lvl = lp.level_pct;
            let mut fdbk = lp.feedback_pct;
            Self::global_setting_row(ui, "Placement", pal, |ui| {
                lp_dirty |= segmented_control(
                    ui,
                    "g_lp_place",
                    &mut post_fx,
                    &[(false, "Pre-FX"), (true, "Post-FX")],
                    pal.accent,
                    pal,
                    true,
                );
            });
            Self::global_setting_row(ui, "Sync Mode", pal, |ui| {
                changed |= segmented_control(
                    ui,
                    "g_lp_sync",
                    &mut self.global.looper_bar_sync,
                    &[(false, "Free"), (true, "Bar-Quantized")],
                    pal.accent,
                    pal,
                    true,
                );
            });
            Self::global_setting_row(ui, "Loop Level", pal, |ui| {
                lp_dirty |= widget_committed(&ui.add(egui::Slider::new(&mut lvl, 0..=100).suffix("%")));
            });
            Self::global_setting_row(ui, "Overdub Feedback", pal, |ui| {
                lp_dirty |= widget_committed(&ui.add(egui::Slider::new(&mut fdbk, 0..=100).suffix("%")));
            });
            if lp_dirty {
                if let Some(link) = self.link.as_mut() {
                    if let Ok(next_lp) = link.set_looper_config(lvl, fdbk, post_fx) {
                        self.looper = next_lp;
                    }
                } else {
                    self.looper.post_fx = post_fx;
                    self.looper.level_pct = lvl;
                    self.looper.feedback_pct = fdbk;
                }
            }

            Self::global_sub_header(ui, "DRUM / METRONOME", pal);
            Self::global_setting_row(ui, "Drum Play / Sync", pal, |ui| {
                drum_changed |= ui.checkbox(&mut self.drum.enabled, "Play").changed();
                drum_changed |= ui.checkbox(&mut self.drum.sync, "Tempo Sync").changed();
            });
            Self::global_setting_row(ui, "Groove", pal, |ui| {
                let cur_i = (self.drum.style as usize)
                    .min(opengp150_core::drums::DRUM_STYLE_NAMES.len() - 1);
                let cur_lbl = opengp150_core::drums::DRUM_STYLE_NAMES[cur_i];
                egui::ComboBox::from_id_salt("g6_drum_style")
                    .width(140.0)
                    .selected_text(cur_lbl)
                    .show_ui(ui, |ui| {
                        for (i, &lbl) in opengp150_core::drums::DRUM_STYLE_NAMES.iter().enumerate() {
                            let sig = opengp150_core::drums::style_time_sig(i as u8);
                            let full = if lbl.contains('/') {
                                lbl.to_string()
                            } else {
                                format!("{lbl} {sig}")
                            };
                            if ui.selectable_label(self.drum.style == i as u8, full).clicked() {
                                self.drum.style = i as u8;
                                drum_changed = true;
                            }
                        }
                    });
            });
            Self::global_setting_row(ui, "Division", pal, |ui| {
                for (i, &lbl) in opengp150_core::drums::DRUM_SUBDIV_NAMES.iter().enumerate() {
                    if ui.selectable_label(self.drum.subdivision == i as u8, lbl).clicked() {
                        self.drum.subdivision = i as u8;
                        drum_changed = true;
                    }
                }
            });
            Self::global_setting_row(ui, "BPM", pal, |ui| {
                drum_changed |= widget_committed(
                    &ui.add(egui::Slider::new(&mut self.drum.bpm, 40..=250).suffix(" bpm")),
                );
            });
            Self::global_setting_row(ui, "Drum Volume", pal, |ui| {
                drum_changed |= widget_committed(
                    &ui.add(egui::Slider::new(&mut self.drum.volume, 0..=100).suffix("%")),
                );
            });
            Self::global_setting_row(ui, "Drum Tone", pal, |ui| {
                changed |= widget_committed(
                    &ui.add(egui::Slider::new(&mut self.global.drum_tone, 0..=100).suffix("%")),
                );
            });
            Self::global_setting_row(ui, "Drum Route", pal, |ui| {
                changed |= segmented_control(
                    ui,
                    "g_drum_route",
                    &mut self.global.drum_phones_only,
                    &[(false, "Main + Phones"), (true, "Phones Only")],
                    pal.accent,
                    pal,
                    true,
                );
            });
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Tuner & Drum >").clicked() {
                        self.system_tab = SystemTab::TunerDrum;
                    }
                });
            });
        });
        (changed, drum_changed)
    }

    fn render_global_card_appearance(&mut self, ui: &mut Ui, pal: Palette, collapsed: &mut bool) -> bool {
        let mut changed = false;
        Self::global_block_card(ui, "appearance", "APPEARANCE & UI", self.theme.label(), collapsed, pal, |ui| {
            Self::global_sub_header(ui, "THEME & DISPLAY", pal);
            Self::global_setting_row(ui, "Live Theme", pal, |ui| {
                for tk in ThemeKind::ALL {
                    let sel = self.theme == tk;
                    let tk_pal = tk.palette();
                    let btn = egui::Button::new(
                        RichText::new(tk.label())
                            .small()
                            .color(if sel { pal.canvas } else { pal.text }),
                    )
                    .fill(if sel { pal.accent } else { pal.bg })
                    .stroke(Stroke::new(
                        1.2_f32,
                        if sel { pal.accent } else { tk_pal.accent.linear_multiply(0.8) },
                    ))
                    .corner_radius(CornerRadius::same(6));
                    if ui.add(btn).clicked() && self.theme != tk {
                        self.theme = tk;
                        self.persist_prefs();
                    }
                }
            });
            Self::global_setting_row(ui, "Screen Brightness", pal, |ui| {
                changed |= widget_committed(
                    &ui.add(egui::Slider::new(&mut self.global.lcd_brightness, 10..=100).suffix("%")),
                );
            });
            Self::global_setting_row(ui, "Stomp / MIDI View", pal, |ui| {
                if segmented_control(
                    ui,
                    "g_midi_view",
                    &mut self.midi_view_visual,
                    &[(true, "Visual"), (false, "List")],
                    pal.accent,
                    pal,
                    true,
                ) {
                    self.persist_prefs();
                }
            });
            Self::global_setting_row(ui, "UI Scaling", pal, |ui| {
                if ui.small_button("-").clicked() {
                    self.ui_scale = clamp_ui_scale(self.ui_scale - 0.1);
                    self.persist_prefs();
                }
                if ui.small_button(format!("{:.0}%", self.ui_scale * 100.0)).clicked() {
                    self.ui_scale = 1.0;
                    self.persist_prefs();
                }
                if ui.small_button("+").clicked() {
                    self.ui_scale = clamp_ui_scale(self.ui_scale + 0.1);
                    self.persist_prefs();
                }
            });
            Self::global_setting_row(ui, "Sidebar Panel", pal, |ui| {
                if ui.checkbox(&mut self.show_sidebar, "Show Sidebar").changed() {
                    self.persist_prefs();
                }
            });
        });
        changed
    }

    fn render_hw_knobs_controls(&mut self, ui: &mut Ui, id_prefix: &str, pal: Palette) -> bool {
        let mut changed = false;
        let _ = id_prefix;

        Self::global_setting_row(ui, "Default View", pal, |ui| {
            changed |= segmented_control(
                ui,
                "g_startup_view",
                &mut self.global.startup_view,
                &STARTUP_VIEW_OPTIONS,
                pal.accent,
                pal,
                true,
            );
            if ui.small_button("Open LCD GUI Maker >").clicked() {
                ui.ctx().data_mut(|d| {
                    d.insert_temp(egui::Id::new("opengp150_lcd_maker_open"), true);
                });
            }
        });

        Self::global_setting_row(ui, "Original Knobs", pal, |ui| {
            for i in 0..3usize {
                let id = self.global.home_quick_knobs[i];
                let (nm, val_s) = self.resolve_qk_display(id);
                let lbl = format!("K{}: {nm} · {val_s}", i + 1);
                let btn = egui::Button::new(RichText::new(lbl).small().color(pal.text))
                    .fill(pal.card_alt)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(5));
                if ui
                    .add(btn)
                    .on_hover_text("Click to choose any Global, Follow-Selected, or Slot parameter")
                    .clicked()
                {
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(
                            egui::Id::new("opengp150_param_picker_target"),
                            Some(ParamPickerTarget::HomeKnob(i)),
                        );
                    });
                }
            }
            if ui
                .small_button("Reset")
                .on_hover_text("Reset Original view quick knobs to Selected Param 1 / 2 / 3")
                .clicked()
            {
                self.global.home_quick_knobs = opengp150_core::DEFAULT_HOME_QUICK_KNOBS;
                changed = true;
            }
        });

        Self::global_setting_row(ui, "Simplified Knobs", pal, |ui| {
            for i in 0..3usize {
                let id = self.global.fssd_quick_knobs[i];
                let (nm, val_s) = self.resolve_qk_display(id);
                let lbl = format!("K{}: {nm} · {val_s}", i + 1);
                let btn = egui::Button::new(RichText::new(lbl).small().color(pal.text))
                    .fill(pal.card_alt)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(5));
                if ui
                    .add(btn)
                    .on_hover_text("Click to choose any Global, Follow-Selected, or Slot parameter")
                    .clicked()
                {
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(
                            egui::Id::new("opengp150_param_picker_target"),
                            Some(ParamPickerTarget::FssdKnob(i)),
                        );
                    });
                }
            }
            if ui
                .small_button("Reset")
                .on_hover_text("Reset Simplified View quick knobs to P-VOL / BPM / Gain")
                .clicked()
            {
                self.global.fssd_quick_knobs = opengp150_core::DEFAULT_FSSD_QUICK_KNOBS;
                changed = true;
            }
        });

        Self::global_setting_row(ui, "Custom View Knobs", pal, |ui| {
            for i in 0..3usize {
                let id = self.custom_lcd_screens[0].knob_targets[i];
                let (nm, val_s) = self.resolve_qk_display(id);
                let lbl = format!("K{}: {nm} · {val_s}", i + 1);
                let btn = egui::Button::new(RichText::new(lbl).small().color(pal.text))
                    .fill(pal.card_alt)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(5));
                if ui
                    .add(btn)
                    .on_hover_text("Click to choose Custom View knob target")
                    .clicked()
                {
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(
                            egui::Id::new("opengp150_param_picker_target"),
                            Some(ParamPickerTarget::CustomKnob(i)),
                        );
                    });
                }
            }
        });

        changed
    }

    fn render_global_card_device(&mut self, ui: &mut Ui, pal: Palette, collapsed: &mut bool) -> bool {
        let mut changed = false;
        let fw_badge = format!("v{}", opengp150_core::FW_VERSION_STR);
        Self::global_block_card(ui, "device", "DEVICE & FIRMWARE", &fw_badge, collapsed, pal, |ui| {
            // --- POWER & WIRELESS ---
            Self::global_sub_header(ui, "POWER & WIRELESS", pal);
            Frame::new()
                .fill(pal.bg)
                .corner_radius(CornerRadius::same(6))
                .stroke(Stroke::new(1.0_f32, pal.border))
                .inner_margin(Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    let ed = self.custom_ext_diag;
                    let telem = self.custom_telemetry;
                    let pct = telem
                        .map(|t| t.battery_pct)
                        .or_else(|| ed.map(|e| e.bat_pct))
                        .unwrap_or(255);
                    let chg_state = ed
                        .map(|e| PmuChargeState::from_u8(e.pmu_chg_state))
                        .unwrap_or(PmuChargeState::Discharging);
                    let show_plus = chg_state == PmuChargeState::ChargingCcCv;
                    let state_col = match chg_state {
                        PmuChargeState::ChargingCcCv => pal.accent,
                        PmuChargeState::ChargeDone => pal.ok,
                        PmuChargeState::ExternalIdle | PmuChargeState::ReverseOtg => pal.warn,
                        PmuChargeState::Calibrating => pal.muted,
                        PmuChargeState::Discharging => {
                            if pct <= 20 { pal.danger } else { pal.ok }
                        }
                    };
                    ui.horizontal_wrapped(|ui| {
                        let pct_txt = if pct <= 100 {
                            if show_plus { format!("BAT +{pct}%") } else { format!("BAT {pct}%") }
                        } else {
                            "BAT --% (Offline)".to_string()
                        };
                        ui.label(RichText::new(pct_txt).size(14.0).strong().color(state_col));
                        ui.separator();
                        ui.label(RichText::new(chg_state.label()).small().strong().color(state_col));
                        if let Some(e) = ed {
                            ui.separator();
                            let vbus = (e.pmu_flags & 0x01) != 0;
                            let chg_pin = (e.pmu_flags & 0x40) != 0;
                            ui.monospace(
                                RichText::new(format!(
                                    "{}mV (ocv {} / filt {}) raw={}% vbus={vbus} chg={chg_pin}",
                                    e.bat_mv, e.pmu_ocv_mv, e.pmu_filt_mv, e.pmu_raw_soc
                                ))
                                .small(),
                            );
                            if e.pmu_raw_len > 0 {
                                let hex: String = e.pmu_raw[..e.pmu_raw_len.min(8) as usize]
                                    .iter()
                                    .map(|b| format!("{b:02X}"))
                                    .collect::<Vec<_>>()
                                    .join(" ");
                                ui.colored_label(
                                    pal.muted,
                                    RichText::new(format!("CH641: [{hex}]")).monospace().small(),
                                );
                            }
                        }
                    });
                });
            ui.add_space(4.0);
            Self::global_setting_row(ui, "USB Charge", pal, |ui| {
                changed |= segmented_control(
                    ui,
                    "g_usb_charge",
                    &mut self.global.usb_charge,
                    &[(0u8, "Charge"), (1, "No Power"), (2, "Reverse")],
                    pal.accent,
                    pal,
                    true,
                );
            });
            Self::global_setting_row(ui, "Bluetooth Enable", pal, |ui| {
                let bt_lbl = if !self.bt_enabled {
                    "OFF"
                } else {
                    match (self.bt_audio_connected, self.ble_connected) {
                        (true, true) => "ON — Audio+BLE",
                        (true, false) => "ON — Audio",
                        (false, true) => "ON — BLE",
                        (false, false) => "ON — Ready",
                    }
                };
                if ui.selectable_label(self.bt_enabled, bt_lbl).clicked() {
                    let next = !self.bt_enabled;
                    let res = self.link.as_mut().map(|l| l.set_bt_enabled(next));
                    match res {
                        Some(Ok(bt)) => {
                            self.apply_bt_diag(&bt);
                            self.status_msg = format!(
                                "Bluetooth turned {}",
                                if self.bt_enabled { "ON" } else { "OFF" }
                            );
                        }
                        Some(Err(e)) => self.status_msg = format!("BT toggle failed: {e}"),
                        None => self.bt_enabled = next,
                    }
                }
            });
            Self::global_setting_row(ui, "BT Audio Vol", pal, |ui| {
                changed |= widget_committed(
                    &ui.add(egui::Slider::new(&mut self.global.bt_vol, 0..=100).suffix("%")),
                );
            });

            // --- DISPLAY & HARDWARE KNOBS ---
            Self::global_sub_header(ui, "DISPLAY & HARDWARE KNOBS", pal);
            changed |= self.render_hw_knobs_controls(ui, "g_dev_qk", pal);

            // --- FIRMWARE & UPDATES ---
            Self::global_sub_header(ui, "FIRMWARE & UPDATES", pal);
            Self::global_setting_row(ui, "Version / Build", pal, |ui| {
                Frame::new()
                    .fill(pal.bg)
                    .corner_radius(CornerRadius::same(5))
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .inner_margin(Margin::symmetric(6, 2))
                    .show(ui, |ui| {
                        ui.monospace(
                            RichText::new(format!(
                                "v{} · {} · {}",
                                opengp150_core::FW_VERSION_STR,
                                opengp150_core::FW_BUILD_ID,
                                opengp150_core::FW_GIT_HASH
                            ))
                            .small()
                            .color(pal.accent),
                        );
                    });
                if ui.small_button("Firmware (.bin) >").clicked() {
                    self.system_tab = SystemTab::Firmware;
                }
            });

            // --- BACKUP & TOOLS ---
            Self::global_sub_header(ui, "BACKUP & TOOLS", pal);
            ui.horizontal_wrapped(|ui| {
                if ui.small_button("Copy OGP1").clicked() {
                    let code = self.build_ogp_share_code();
                    ui.ctx().copy_text(code.clone());
                    self.ogp_share_code_buf = code;
                    self.status_msg = "Copied OGP1: share code to clipboard.".to_string();
                }
                if ui.small_button("Paste OGP1").clicked() {
                    self.ogp_share_code_open = !self.ogp_share_code_open;
                }
                if ui.small_button("Setlists >").clicked() {
                    self.system_tab = SystemTab::Setlists;
                }
                if ui.small_button("SysEx Trace >").clicked() {
                    self.system_tab = SystemTab::SysExLog;
                }
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                let has_hw = self.link.as_ref().is_some_and(|l| !l.is_virtual());
                if ui
                    .add_enabled(has_hw, egui::Button::new(RichText::new("Reboot Pedal").small()))
                    .on_hover_text("Cleanly restarts the GP-150 into App Mode.")
                    .clicked()
                    && let Some(link) = self.link.as_mut()
                {
                    match link.reboot_app() {
                        Ok(()) => {
                            self.custom_info = None;
                            self.custom_telemetry = None;
                            self.status_msg = "Reboot sent to GP-150 — wait ~4s for USB reconnect.".to_string();
                        }
                        Err(e) => self.status_msg = format!("Reboot failed: {e}"),
                    }
                }
                if ui
                    .add_enabled(has_hw, egui::Button::new(RichText::new("Read Fault Log").small()))
                    .clicked()
                    && let Some(link) = self.link.as_mut()
                {
                    match link.fault_diag() {
                        Ok(Some(f)) => {
                            let mut cfsr_buf = [0u8; 160];
                            let cfsr_desc = opengp150_core::FaultDumpRecord::write_cfsr_flags(
                                f.cfsr,
                                &mut cfsr_buf,
                            );
                            self.last_fault_status = Some(format!(
                                "VEC={} ({}) PC=0x{:08X} LR=0x{:08X} CFSR=0x{:08X} ({cfsr_desc}) loop={}",
                                f.vec,
                                opengp150_core::FaultDumpRecord::vector_name(f.vec),
                                f.pc,
                                f.lr,
                                f.cfsr,
                                f.boot_loop_count
                            ));
                        }
                        Ok(None) => self.last_fault_status = Some("No recorded fault.".to_string()),
                        Err(e) => self.last_fault_status = Some(format!("Read error: {e}")),
                    }
                }
                if ui
                    .add_enabled(has_hw, egui::Button::new(RichText::new("Clear Fault").small()))
                    .clicked()
                    && let Some(link) = self.link.as_mut()
                {
                    match link.clear_fault_diag() {
                        Ok(()) => {
                            self.last_fault_status = Some("Fault log cleared.".to_string());
                        }
                        Err(e) => self.last_fault_status = Some(format!("Clear error: {e}")),
                    }
                }
            });
            if let Some(msg) = &self.last_fault_status {
                ui.add_space(2.0);
                let col = if msg.starts_with("VEC=") { pal.danger } else { pal.muted };
                ui.label(RichText::new(msg).small().color(col));
            }
            if self.ogp_share_code_open {
                ui.add_space(4.0);
                ui.add(
                    egui::TextEdit::multiline(&mut self.ogp_share_code_buf)
                        .desired_rows(2)
                        .hint_text("Paste OGP1:... share code"),
                );
                if ui.small_button("Apply OGP1 Code").clicked() {
                    match crate::ogp_bundle::OgpSharePayload::decode_share_code(&self.ogp_share_code_buf) {
                        Ok(payload) => {
                            self.apply_ogp_payload(&payload);
                            self.ogp_share_code_open = false;
                            self.status_msg = "Applied OGP1: share code.".to_string();
                        }
                        Err(e) => self.status_msg = format!("OGP1 decode failed: {e}"),
                    }
                }
            }
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                for (scope, lbl) in [
                    (0u8, "Reset Global"),
                    (1, "Reset Patches"),
                    (2, "Full Factory Reset"),
                ] {
                    let btn = if scope == 2 {
                        egui::Button::new(RichText::new(lbl).small().color(pal.danger))
                    } else {
                        egui::Button::new(RichText::new(lbl).small())
                    };
                    if ui.add(btn).clicked() {
                        self.pending_factory_reset_scope = Some(scope);
                    }
                }
            });
            if let Some(scope) = self.pending_factory_reset_scope {
                let desc = match scope {
                    0 => "Reset all Global Settings to defaults?",
                    1 => "Reset all presets, scenes, MIDI/stomp maps & setlists?",
                    _ => "FULL FACTORY RESET: erase all globals, presets, scenes, MIDI/stomp maps, setlists, NAMs & IRs?",
                };
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(pal.warn, RichText::new(desc).small());
                    if ui.button(RichText::new("Confirm Reset").color(pal.danger)).clicked() {
                        self.pending_factory_reset_scope = None;
                        if let Some(link) = self.link.as_mut() {
                            match link.factory_reset(scope) {
                                Ok(()) => {
                                    if let Ok(g) = link.get_global() {
                                        self.global = g;
                                    }
                                    if let Ok(p) = link.read_preset(None) {
                                        self.preset = p;
                                    }
                                    if let Ok(sc) = link.get_scenes() {
                                        self.scenes = sc;
                                    }
                                    if let Ok(cm) = link.get_ctrl_map() {
                                        self.ctrl_map = cm;
                                    }
                                    if let Ok(d) = link.get_drum() {
                                        self.drum = d;
                                    }
                                    if scope >= 1 {
                                        self.setlist_bank = opengp150_core::setlist::SetlistBank::defaults();
                                    }
                                    if scope >= 2 {
                                        self.nam_slot_names =
                                            vec![(false, String::new()); opengp150_core::NAM_BANK];
                                        self.cab_slot_names =
                                            vec![(false, String::new()); opengp150_core::CAB_IR_BANK];
                                    }
                                    self.status_msg = format!("Factory reset (scope {scope}) complete.");
                                }
                                Err(e) => self.status_msg = format!("Factory reset error: {e}"),
                            }
                        } else {
                            if scope == 0 || scope >= 2 {
                                self.global = GlobalSettings::defaults();
                            }
                            if scope >= 1 {
                                self.setlist_bank = opengp150_core::setlist::SetlistBank::defaults();
                            }
                            self.status_msg = format!("Factory reset (scope {scope}) (Demo).");
                        }
                    }
                    if ui.button("Cancel").clicked() {
                        self.pending_factory_reset_scope = None;
                    }
                });
            }
            ui.add_space(6.0);
            ui.label(
                RichText::new("Independent GPLv3 community project — not affiliated with Valeton.")
                    .small()
                    .color(pal.muted),
            );
        });
        changed
    }

    fn build_ogp_share_code(&self) -> String {
        let p_raw = self.preset.to_bytes();
        let mut p_arr = [0u8; PRESET_LEN];
        if p_raw.len() == PRESET_LEN {
            p_arr.copy_from_slice(&p_raw);
        }
        let payload = crate::ogp_bundle::OgpSharePayload {
            version: crate::ogp_bundle::OGP_BUNDLE_VERSION,
            preset: p_arr,
            ctrl_map: self.ctrl_map,
            midi_cfg: self.midi_cfg,
            scenes: self.scenes,
            scene_led_colors: self.global.scene_led_colors,
        };
        payload.encode_share_code()
    }

    fn apply_ogp_payload(&mut self, payload: &crate::ogp_bundle::OgpSharePayload) {
        if let Ok(p) = Preset::parse(&payload.preset) {
            self.target_slot = normalize_preset_slot(p.slot);
            self.name_draft = p.name.clone();
            self.preset = p;
            self.cache_current_preset_name();
            self.preset_dirty = true;
        }
        self.ctrl_map = payload.ctrl_map;
        self.midi_cfg = payload.midi_cfg;
        self.scenes = payload.scenes;
        self.global.scene_led_colors = payload.scene_led_colors;
        if let Some(link) = self.link.as_mut() {
            let _ = link.set_chain_order(&self.preset.order);
            let _ = link.set_slot_routes(&self.preset.routes);
            for (s, m) in self.preset.modules.iter().enumerate() {
                let _ = link.select_fx(s as u8, m.effect_id);
                let _ = link.set_fx_power(s as u8, m.enabled);
                if !opengp150_core::is_effect_empty(m.effect_id) {
                    for (pi, &val) in m.params.iter().enumerate() {
                        let _ = link.set_fx_param(s as u8, m.effect_id, pi as u8, val);
                    }
                }
            }
            for i in 0..opengp150_core::midi::STOMP_SLOT_COUNT {
                let _ = link.set_stomp_slot(i, &self.midi_cfg.stomps[i]);
            }
            for i in 0..opengp150_core::midi::MIDI_CC_MAP_COUNT {
                let _ = link.set_cc_map(i, &self.midi_cfg.cc_maps[i]);
            }
            let _ = link.set_scenes(&self.scenes);
        }
        self.sync_ctrl_map();
        self.sync_global();
    }

    fn render_setlists_tab(&mut self, ui: &mut Ui, pal: Palette) {
        use opengp150_core::setlist::{SETLIST_COUNT, SETLIST_MAX_SONGS, SongEntry};
        let li = self.setlist_edit_idx.min(SETLIST_COUNT - 1);
        egui::ScrollArea::vertical().show(ui, |ui| {
            Frame::new()
                .fill(pal.card)
                .corner_radius(CornerRadius::same(8))
                .stroke(Stroke::new(1.0_f32, pal.border))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("SETLIST & SONG MODE").strong().color(pal.accent));
                        ui.separator();
                        for i in 0..SETLIST_COUNT {
                            if ui.selectable_label(li == i, format!("S{}", i + 1)).clicked() {
                                self.setlist_edit_idx = i;
                                self.setlist_name_draft = self.setlist_bank.lists[i].name_str().to_string();
                            }
                        }
                        if ui.checkbox(&mut self.global.setlist_in_cycle, "In Hold FS B").changed() {
                            self.sync_global();
                        }
                    });
                    ui.add_space(6.0);
                    if self.setlist_name_draft.is_empty() && self.setlist_bank.lists[li].name[0] != 0 {
                        self.setlist_name_draft = self.setlist_bank.lists[li].name_str().to_string();
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Name:");
                        let r = ui.add(egui::TextEdit::singleline(&mut self.setlist_name_draft).desired_width(150.0).char_limit(16));
                        if r.changed() {
                            self.setlist_bank.lists[li].set_name(&self.setlist_name_draft);
                        }
                        if ui.button("Load from Pedal").clicked() {
                            if let Some(link) = self.link.as_mut() {
                                match link.get_setlist(li as u8) {
                                    Ok(sl) => {
                                        self.setlist_name_draft = sl.name_str().to_string();
                                        self.setlist_bank.lists[li] = sl;
                                        self.status_msg = format!("Loaded Setlist {} ({} songs).", li + 1, sl.song_count);
                                    }
                                    Err(e) => self.status_msg = format!("Setlist load failed: {e}"),
                                }
                            }
                        }
                        if ui.button("Save to Pedal").clicked() {
                            let sl = self.setlist_bank.lists[li];
                            if let Some(link) = self.link.as_mut() {
                                match link.write_setlist(li as u8, &sl) {
                                    Ok(()) => self.status_msg = format!("Saved Setlist {} to pedal flash.", li + 1),
                                    Err(e) => self.status_msg = format!("Setlist save failed: {e}"),
                                }
                            } else {
                                self.status_msg = "Saved Setlist locally (Demo mode).".to_string();
                            }
                        }
                    });
                    ui.separator();
                    let sl = &mut self.setlist_bank.lists[li];
                    let cnt = (sl.song_count as usize).min(SETLIST_MAX_SONGS);
                    if cnt == 0 {
                        Frame::new()
                            .fill(pal.bg)
                            .corner_radius(CornerRadius::same(6))
                            .stroke(Stroke::new(1.0_f32, pal.border))
                            .inner_margin(Margin::symmetric(12, 10))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(
                                    RichText::new("No songs in this setlist yet.")
                                        .strong()
                                        .color(pal.text),
                                );
                                ui.label(
                                    RichText::new(
                                        "Add a song below with its target preset, scene, and BPM, or click Load from Pedal when connected.",
                                    )
                                    .small()
                                    .color(pal.muted),
                                );
                            });
                    }
                    let mut swap_req: Option<(usize, usize)> = None;
                    let mut del_req: Option<usize> = None;
                    let mut jump_req: Option<usize> = None;
                    for si in 0..cnt {
                        let s = sl.songs[si];
                        ui.horizontal(|ui| {
                            ui.monospace(format!("{:02}.", si + 1));
                            ui.label(RichText::new(s.name_str()).strong());
                            ui.colored_label(pal.muted, format!("P{:03}  S{}  {}", s.preset_idx, s.default_scene + 1, if s.bpm_tenths == 0 { "Preset BPM".to_string() } else { format!("{:.1} BPM", s.bpm_tenths as f32 * 0.1) }));
                            if ui.small_button("Jump").clicked() {
                                jump_req = Some(si);
                            }
                            if si > 0 && ui.small_button("Up").clicked() {
                                swap_req = Some((si, si - 1));
                            }
                            if si + 1 < cnt && ui.small_button("Dn").clicked() {
                                swap_req = Some((si, si + 1));
                            }
                            if ui.small_button("Del").clicked() {
                                del_req = Some(si);
                            }
                        });
                    }
                    if let Some((a, b)) = swap_req {
                        sl.songs.swap(a, b);
                    }
                    if let Some(d) = del_req {
                        for k in d..cnt.saturating_sub(1) {
                            sl.songs[k] = sl.songs[k + 1];
                        }
                        sl.song_count = (cnt.saturating_sub(1)) as u8;
                    }
                    if let Some(j) = jump_req {
                        self.global.active_setlist_idx = li as u8;
                        self.global.active_song_idx = j as u8;
                        if let Some(link) = self.link.as_mut() {
                            if let Err(e) = link.select_setlist_song(li as u8, j as u8) {
                                self.status_msg = format!("Jump failed: {e}");
                            }
                        }
                    }
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Add Song:");
                        ui.add(egui::TextEdit::singleline(&mut self.new_song_name).desired_width(120.0).char_limit(16).hint_text("Song Name"));
                        ui.label("P");
                        ui.add(egui::DragValue::new(&mut self.new_song_preset).range(1..=99));
                        ui.label("Scn");
                        let mut sc_disp = self.new_song_scene + 1;
                        if ui.add(egui::DragValue::new(&mut sc_disp).range(1..=4)).changed() {
                            self.new_song_scene = sc_disp.saturating_sub(1);
                        }
                        ui.label("BPM");
                        ui.add(egui::DragValue::new(&mut self.new_song_bpm).range(0..=300));
                        if ui.button("+ Add").clicked() && (sl.song_count as usize) < SETLIST_MAX_SONGS {
                            let idx = sl.song_count as usize;
                            let nm = if self.new_song_name.trim().is_empty() {
                                format!("Song {}", idx + 1)
                            } else {
                                self.new_song_name.trim().to_string()
                            };
                            let bpm_t = if self.new_song_bpm == 0 { 0 } else { (self.new_song_bpm.clamp(40, 300)) * 10 };
                            sl.songs[idx] = SongEntry::from_parts(&nm, self.new_song_preset, self.new_song_scene, bpm_t);
                            sl.song_count = (idx + 1) as u8;
                            self.new_song_name.clear();
                        }
                    });
                });
        });
    }

    fn render_global_eq_tab(&mut self, ui: &mut Ui, pal: Palette) {
        let mut changed = false;
        egui::ScrollArea::vertical().show(ui, |ui| {
            Frame::new()
                .fill(pal.card)
                .corner_radius(CornerRadius::same(8))
                .stroke(Stroke::new(1.0_f32, pal.border))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("Global parametric EQ (20 Hz – 20 kHz)")
                                .font(egui::FontId::new(15.0, egui::FontFamily::Name("Inter-SemiBold".into())))
                                .color(pal.text),
                        );
                        ui.add_space(8.0);
                        let en_btn = egui::Button::new(
                            RichText::new(if self.global.eq_enabled {
                                "EQ active"
                            } else {
                                "EQ bypassed"
                            })
                            .color(if self.global.eq_enabled { wcag_contrast_fg(pal.accent) } else { pal.text }),
                        )
                        .fill(if self.global.eq_enabled { pal.accent } else { pal.card_alt });
                        if ui.add(en_btn).clicked() {
                            self.global.eq_enabled = !self.global.eq_enabled;
                            changed = true;
                        }
                        if ui.selectable_label(!self.global.eq_post, "Pre-Chain").clicked() {
                            self.global.eq_post = false;
                            changed = true;
                        }
                        if ui.selectable_label(self.global.eq_post, "Post-Chain").clicked() {
                            self.global.eq_post = true;
                            changed = true;
                        }
                        if ui.small_button("Reset Flat").clicked() {
                            self.global.eq_low_cut_hz = 0;
                            self.global.eq_high_cut_hz = 0;
                            self.global.eq_band_types = 0;
                            self.global.eq_bands = opengp150_core::GlobalEqBand::default_bands();
                            changed = true;
                        }
                    });
                    ui.add_space(6.0);

                    let plot_w = ui.available_width().max(440.0);
                    let (plot_rect, _) =
                        ui.allocate_exact_size(Vec2::new(plot_w, 168.0), Sense::hover());
                    let eq_col = if self.global.eq_enabled {
                        pal.accent
                    } else {
                        pal.muted
                    };
                    let inner = draw_eq_response_bg_and_curve(
                        &ui.painter_at(plot_rect),
                        plot_rect,
                        pal,
                        &self.global,
                        eq_col,
                    );
                    let p = ui.painter_at(plot_rect);
                    let db_to_y = |db: f32| -> f32 {
                        let t = ((12.0 - db.clamp(-12.0, 12.0)) / 24.0).clamp(0.0, 1.0);
                        inner.top() + t * inner.height()
                    };
                    let freq_to_x = |hz: f32| -> f32 {
                        let t = ((hz.max(20.0).log10() - 20.0_f32.log10())
                            / (20000.0_f32.log10() - 20.0_f32.log10()))
                        .clamp(0.0, 1.0);
                        inner.left() + t * inner.width()
                    };

                    let band_colors: [Color32; 4] = [pal.warn, pal.ok, pal.accent, pal.danger];
                    for bi in 0..4usize {
                        let b = self.global.eq_bands[bi];
                        let cx = freq_to_x(b.freq_hz as f32);
                        let cy = db_to_y(b.gain_db10 as f32 * 0.1);
                        let hrect = Rect::from_center_size(Pos2::new(cx, cy), Vec2::splat(22.0));
                        let resp = ui.interact(hrect, ui.id().with(("gpeq_node", bi)), Sense::drag());
                        if resp.dragged()
                            && let Some(pos) = resp.interact_pointer_pos()
                        {
                            let tx = ((pos.x - inner.left()) / inner.width()).clamp(0.0, 1.0);
                            let ty = ((pos.y - inner.top()) / inner.height()).clamp(0.0, 1.0);
                            self.global.eq_bands[bi].freq_hz =
                                (20.0_f32 * (1000.0_f32).powf(tx)).round().clamp(20.0, 20000.0) as u16;
                            self.global.eq_bands[bi].gain_db10 =
                                ((12.0 - ty * 24.0) * 10.0).round().clamp(-120.0, 120.0) as i16;
                        }
                        if resp.drag_stopped() {
                            changed = true;
                        }
                        let col = if self.global.eq_enabled { band_colors[bi] } else { pal.muted };
                        p.circle_filled(Pos2::new(cx, cy), 6.5, pal.bg);
                        p.circle_stroke(Pos2::new(cx, cy), 6.5, Stroke::new(2.0_f32, col));
                        p.circle_filled(Pos2::new(cx, cy), 2.5, col);
                        p.text(
                            Pos2::new(cx, cy - 12.0),
                            Align2::CENTER_CENTER,
                            format!("B{}", bi + 1),
                            egui::FontId::monospace(9.5),
                            col,
                        );
                    }

                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        let mut lcut_on = self.global.eq_low_cut_hz >= 20;
                        let lc_btn = egui::Button::new(
                            RichText::new(if lcut_on { "Low Cut: ON" } else { "Low Cut: OFF" })
                                .small()
                                .strong()
                                .color(if lcut_on { wcag_contrast_fg(pal.accent) } else { pal.muted }),
                        )
                        .fill(if lcut_on { pal.accent } else { pal.card_alt })
                        .corner_radius(CornerRadius::same(5));
                        if ui.add(lc_btn).clicked() {
                            lcut_on = !lcut_on;
                            self.global.eq_low_cut_hz = if lcut_on { 80 } else { 0 };
                            changed = true;
                        }
                        if self.global.eq_low_cut_hz >= 20 {
                            ui.spacing_mut().slider_width = 140.0;
                            let prev_bg = ui.visuals().widgets.inactive.bg_fill;
                            ui.visuals_mut().widgets.inactive.bg_fill = pal.canvas;
                            changed |= widget_committed(
                                &ui.add(
                                    egui::Slider::new(&mut self.global.eq_low_cut_hz, 20..=500)
                                        .logarithmic(true)
                                        .suffix(" Hz"),
                                ),
                            );
                            ui.visuals_mut().widgets.inactive.bg_fill = prev_bg;
                        }
                        ui.add_space(16.0);
                        let mut hcut_on = self.global.eq_high_cut_hz >= 2000;
                        let hc_btn = egui::Button::new(
                            RichText::new(if hcut_on { "High Cut: ON" } else { "High Cut: OFF" })
                                .small()
                                .strong()
                                .color(if hcut_on { wcag_contrast_fg(pal.accent) } else { pal.muted }),
                        )
                        .fill(if hcut_on { pal.accent } else { pal.card_alt })
                        .corner_radius(CornerRadius::same(5));
                        if ui.add(hc_btn).clicked() {
                            hcut_on = !hcut_on;
                            self.global.eq_high_cut_hz = if hcut_on { 12000 } else { 0 };
                            changed = true;
                        }
                        if self.global.eq_high_cut_hz >= 2000 {
                            ui.spacing_mut().slider_width = 140.0;
                            let prev_bg = ui.visuals().widgets.inactive.bg_fill;
                            ui.visuals_mut().widgets.inactive.bg_fill = pal.canvas;
                            changed |= widget_committed(
                                &ui.add(
                                    egui::Slider::new(&mut self.global.eq_high_cut_hz, 2000..=20000)
                                        .logarithmic(true)
                                        .suffix(" Hz"),
                                ),
                            );
                            ui.visuals_mut().widgets.inactive.bg_fill = prev_bg;
                        }
                    });
                    ui.add_space(10.0);
                    let default_freqs = [100.0_f32, 400.0, 1600.0, 5000.0];
                    let default_qs = [1.0_f32, 1.4, 1.4, 1.0];
                    ui.columns(4, |cols| {
                        for bi in 0..4usize {
                            let ui = &mut cols[bi];
                            Frame::new()
                                .fill(pal.card_alt)
                                .corner_radius(CornerRadius::same(8))
                                .stroke(Stroke::new(1.0_f32, pal.border))
                                .inner_margin(Margin::same(10))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(format!("Band {}", bi + 1))
                                                .strong()
                                                .color(band_colors[bi]),
                                        );
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            if bi == 0 {
                                                let is_pk = (self.global.eq_band_types & 1) != 0;
                                                if ui.small_button(if is_pk { "Peak" } else { "LowShelf" }).clicked() {
                                                    self.global.eq_band_types ^= 1;
                                                    changed = true;
                                                }
                                            } else if bi == 3 {
                                                let is_pk = (self.global.eq_band_types & 2) != 0;
                                                if ui.small_button(if is_pk { "Peak" } else { "HighShelf" }).clicked() {
                                                    self.global.eq_band_types ^= 2;
                                                    changed = true;
                                                }
                                            } else {
                                                ui.label(RichText::new("Peak").small().color(pal.muted));
                                            }
                                        });
                                    });
                                    ui.add_space(8.0);
                                    let b = &mut self.global.eq_bands[bi];
                                    let col_accent = if self.global.eq_enabled { pal.accent } else { pal.muted };
                                    ui.columns(3, |kcols| {
                                        // Freq knob
                                        kcols[0].vertical_centered(|ui| {
                                            ui.label(RichText::new("Freq").small().color(pal.muted));
                                            let p_freq = ParamDef {
                                                index: (bi * 3) as u8,
                                                name: "Freq".to_string(),
                                                low: 20.0,
                                                high: 20000.0,
                                                step: 1.0,
                                                default: default_freqs[bi],
                                                unit: ParamUnit::Hz,
                                                taper: opengp150_core::ParamTaper::Log,
                                                labels: Vec::new(),
                                            };
                                            let mut fv = b.freq_hz as f32;
                                            let prev = fv;
                                            let c = rotary_knob(ui, &p_freq, &mut fv, col_accent, pal, false);
                                            if (fv - prev).abs() > 0.5 || c {
                                                b.freq_hz = fv.round().clamp(20.0, 20000.0) as u16;
                                                if c {
                                                    changed = true;
                                                }
                                            }
                                        });
                                        // Gain knob
                                        kcols[1].vertical_centered(|ui| {
                                            ui.label(RichText::new("Gain").small().color(pal.muted));
                                            let p_gain = ParamDef {
                                                index: (bi * 3 + 1) as u8,
                                                name: "Gain".to_string(),
                                                low: -12.0,
                                                high: 12.0,
                                                step: 0.5,
                                                default: 0.0,
                                                unit: ParamUnit::Db,
                                                taper: opengp150_core::ParamTaper::Linear,
                                                labels: Vec::new(),
                                            };
                                            let mut gv = (b.gain_db10 as f32) * 0.1;
                                            let prev = gv;
                                            let c = rotary_knob(ui, &p_gain, &mut gv, col_accent, pal, false);
                                            if (gv - prev).abs() > 0.05 || c {
                                                b.gain_db10 = (gv * 10.0).round().clamp(-120.0, 120.0) as i16;
                                                if c {
                                                    changed = true;
                                                }
                                            }
                                        });
                                        // Q knob
                                        kcols[2].vertical_centered(|ui| {
                                            ui.label(RichText::new("Q").small().color(pal.muted));
                                            let p_q = ParamDef {
                                                index: (bi * 3 + 2) as u8,
                                                name: "Q".to_string(),
                                                low: 0.3,
                                                high: 10.0,
                                                step: 0.1,
                                                default: default_qs[bi],
                                                unit: ParamUnit::Plain,
                                                taper: opengp150_core::ParamTaper::Log,
                                                labels: Vec::new(),
                                            };
                                            let mut qv = (b.q_x10 as f32) * 0.1;
                                            let prev = qv;
                                            let c = rotary_knob(ui, &p_q, &mut qv, col_accent, pal, false);
                                            if (qv - prev).abs() > 0.02 || c {
                                                b.q_x10 = (qv * 10.0).round().clamp(3.0, 100.0) as u8;
                                                if c {
                                                    changed = true;
                                                }
                                            }
                                        });
                                    });
                                });
                        }
                    });
                });
        });
        if changed {
            self.sync_global();
        }
    }

    fn render_tuner_drum_tab(&mut self, ui: &mut Ui, pal: Palette) {
        let mut tuner_changed = false;
        let mut drum_changed = false;
        egui::ScrollArea::vertical().show(ui, |ui| {
            Frame::new()
                .fill(pal.card)
                .corner_radius(CornerRadius::same(8))
                .stroke(Stroke::new(1.0_f32, pal.border))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("PRECISION STROBE TUNER").strong().color(pal.accent));
                        ui.add_space(8.0);
                        tuner_changed |= ui.checkbox(&mut self.tuner.enabled, "Active").changed();
                        const MODES: [&str; 3] = ["Bypass", "Thru", "Mute"];
                        for (i, &lbl) in MODES.iter().enumerate() {
                            if ui.selectable_label(self.tuner.mode == i as u8, lbl).clicked() {
                                self.tuner.mode = i as u8;
                                tuner_changed = true;
                            }
                        }
                        ui.separator();
                        ui.label("A4:");
                        tuner_changed |= widget_committed(
                            &ui.add(
                                egui::DragValue::new(&mut self.tuner.a4_hz)
                                    .range(435..=445)
                                    .suffix(" Hz"),
                            ),
                        );
                        if ui.button("Measure Test Tone").clicked()
                            && let Some(link) = self.link.as_mut()
                        {
                            let _ = link.custom_dsp_test(Some(false), 16);
                            match link.get_tuner() {
                                Ok(t) => self.tuner = t,
                                Err(e) => self.status_msg = format!("Tuner read error: {e}"),
                            }
                        }
                    });
                    ui.add_space(8.0);

                    const NOTE_NAMES: [&str; 12] = [
                        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
                    ];
                    let has_note = (self.tuner.note_idx as usize) < 12;
                    let in_tune = has_note && self.tuner.cents.abs() <= 4;
                    let note_col = if !has_note {
                        pal.muted
                    } else if in_tune {
                        pal.ok
                    } else {
                        pal.accent
                    };

                    let avail_w = ui.available_width().max(420.0);
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, 122.0), Sense::hover());
                    let p = ui.painter_at(rect);
                    p.rect_filled(rect, 6.0, pal.canvas);
                    p.rect_stroke(
                        rect,
                        6.0,
                        Stroke::new(1.2_f32, if in_tune { pal.ok } else { pal.border }),
                        egui::StrokeKind::Inside,
                    );

                    // Left note + Hz readout
                    let note_lbl = if has_note {
                        format!("{}{}", NOTE_NAMES[self.tuner.note_idx as usize], self.tuner.octave)
                    } else {
                        "--".to_string()
                    };
                    p.text(
                        Pos2::new(rect.left() + 56.0, rect.top() + 48.0),
                        Align2::CENTER_CENTER,
                        &note_lbl,
                        egui::FontId::proportional(38.0),
                        note_col,
                    );
                    p.text(
                        Pos2::new(rect.left() + 56.0, rect.top() + 92.0),
                        Align2::CENTER_CENTER,
                        if has_note {
                            format!("{:+} ct | {:.1} Hz", self.tuner.cents, self.tuner.freq_hz)
                        } else {
                            "No signal".to_string()
                        },
                        egui::FontId::monospace(11.0),
                        pal.muted,
                    );

                    // Right Strobe Ribbon + Precision Center-Zero Needle
                    let bar = Rect::from_min_max(
                        Pos2::new(rect.left() + 122.0, rect.top() + 24.0),
                        Pos2::new(rect.right() - 18.0, rect.bottom() - 22.0),
                    );
                    let cx = bar.center().x;
                    let cy = bar.center().y;
                    let half_w = bar.width() * 0.46;

                    // Strobe tick ribbons (top & bottom)
                    let strobe_col = if !has_note {
                        pal.border
                    } else if in_tune {
                        pal.ok
                    } else {
                        pal.accent
                    };
                    let phase = if has_note {
                        (self.tuner.cents as f32 * 0.45).rem_euclid(18.0)
                    } else {
                        0.0
                    };
                    let mut tx = bar.left() + phase;
                    while tx + 9.0 <= bar.right() {
                        p.rect_filled(
                            Rect::from_min_size(Pos2::new(tx, bar.top()), Vec2::new(9.0, 8.0)),
                            2.0,
                            strobe_col.linear_multiply(0.85),
                        );
                        p.rect_filled(
                            Rect::from_min_size(
                                Pos2::new(tx, bar.bottom() - 8.0),
                                Vec2::new(9.0, 8.0),
                            ),
                            2.0,
                            strobe_col.linear_multiply(0.85),
                        );
                        tx += 18.0;
                    }

                    // Scale track + tick marks (-50..+50 cents)
                    p.rect_filled(
                        Rect::from_min_max(
                            Pos2::new(bar.left(), cy - 10.0),
                            Pos2::new(bar.right(), cy + 10.0),
                        ),
                        4.0,
                        pal.card,
                    );
                    for c in [-50, -25, -10, 0, 10, 25, 50] {
                        let x = cx + (c as f32 / 50.0) * half_w;
                        let h = if c == 0 { 16.0 } else { 8.0 };
                        p.line_segment(
                            [Pos2::new(x, cy - h), Pos2::new(x, cy + h)],
                            Stroke::new(
                                if c == 0 { 2.0_f32 } else { 1.0_f32 },
                                if c == 0 { pal.text } else { pal.muted },
                            ),
                        );
                    }
                    let cents_norm = (self.tuner.cents as f32 / 50.0).clamp(-1.0, 1.0);
                    let nx = cx + if has_note { cents_norm * half_w } else { 0.0 };
                    let needle_col = if !has_note {
                        pal.muted
                    } else if in_tune {
                        pal.ok
                    } else {
                        pal.warn
                    };
                    p.rect_filled(
                        Rect::from_center_size(Pos2::new(nx, cy), Vec2::new(8.0, 26.0)),
                        3.0,
                        needle_col,
                    );
                });

            ui.add_space(10.0);
            Frame::new()
                .fill(pal.card)
                .corner_radius(CornerRadius::same(8))
                .stroke(Stroke::new(1.0_f32, pal.border))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new("DRUM MACHINE").strong().color(pal.ok));
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        drum_changed |= ui.checkbox(&mut self.drum.enabled, "Play").changed();
                        drum_changed |= ui.checkbox(&mut self.drum.sync, "Tempo Sync").changed();
                        ui.separator();
                        for (i, &lbl) in opengp150_core::drums::DRUM_STYLE_NAMES.iter().enumerate() {
                            let sig = opengp150_core::drums::style_time_sig(i as u8);
                            let full = if lbl.contains('/') { lbl.to_string() } else { format!("{lbl} {sig}") };
                            if ui.selectable_label(self.drum.style == i as u8, full).clicked() {
                                self.drum.style = i as u8;
                                drum_changed = true;
                            }
                        }
                    });
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label("BPM:");
                        drum_changed |= widget_committed(
                            &ui.add(egui::Slider::new(&mut self.drum.bpm, 40..=250).suffix(" bpm")),
                        );
                        ui.label("Volume:");
                        drum_changed |= widget_committed(
                            &ui.add(egui::Slider::new(&mut self.drum.volume, 0..=100).suffix("%")),
                        );
                        ui.label("Tone:");
                        if widget_committed(
                            &ui.add(egui::Slider::new(&mut self.global.drum_tone, 0..=100).suffix("%")),
                        ) {
                            self.sync_global();
                        }
                    });
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Drum Route:");
                        if ui.selectable_label(!self.global.drum_phones_only, "Main + Phones").clicked() {
                            self.global.drum_phones_only = false;
                            self.sync_global();
                        }
                        if ui.selectable_label(self.global.drum_phones_only, "Phones Only").clicked() {
                            self.global.drum_phones_only = true;
                            self.sync_global();
                        }
                        ui.separator();
                        ui.label("Looper Sync:");
                        if ui.selectable_label(!self.global.looper_bar_sync, "Free").clicked() {
                            self.global.looper_bar_sync = false;
                            self.sync_global();
                        }
                        if ui.selectable_label(self.global.looper_bar_sync, "Bar-Quantized").clicked() {
                            self.global.looper_bar_sync = true;
                            self.sync_global();
                        }
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label("Division:");
                        for (i, &lbl) in opengp150_core::drums::DRUM_SUBDIV_NAMES.iter().enumerate() {
                            if ui.selectable_label(self.drum.subdivision == i as u8, lbl).clicked() {
                                self.drum.subdivision = i as u8;
                                drum_changed = true;
                            }
                        }
                    });
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Kit: Virtuosity Drums (CC0) & Salamander Drumkit Kick (CC-BY 3.0)")
                            .size(10.5)
                            .color(pal.muted),
                    );
                });
        });
        if tuner_changed {
            self.sync_tuner();
        }
        if drum_changed {
            self.sync_drum();
        }
    }

    fn render_ctrl_map_tab(&mut self, ui: &mut Ui, pal: Palette) {
        let mut ctrl_changed = false;
        let mut global_changed = false;
        const EXP_TARGETS: [&str; 8] = [
            "Preset",
            "Wah Pos",
            "Vol Block",
            "Out Vol",
            "Amp Gain",
            "Delay Mix",
            "Off",
            "Whammer",
        ];

        egui::ScrollArea::vertical().show(ui, |ui| {
            // === Card 1: Visual EXP Hardware Source & Jack Mode ===
            Frame::new()
                .fill(pal.card)
                .corner_radius(CornerRadius::same(8))
                .stroke(Stroke::new(1.0_f32, pal.border))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("EXPRESSION PEDAL & EXP/FS IN JACK")
                            .strong()
                            .color(pal.accent),
                    );
                    ui.add_space(6.0);
                    let mode_avail_w = ui.available_width().max(240.0);
                    let (mode_cols, mode_tile_w) = compute_exp_mode_grid_layout(mode_avail_w);
                    let modes: [(u8, u8, &str, &str); 5] = [
                        (0, 0, "Built-In Optical + Ext FS", "EXP1 internal + external dual footswitch"),
                        (0, 1, "Built-In Optical Only", "EXP1 internal optical pedal"),
                        (1, 1, "External TRS (EXP/FS IN)", "External TRS expression pedal only"),
                        (2, 1, "Dual (Built-In + Ext TRS)", "Run EXP1 + EXP2 simultaneously"),
                        (0, 2, "TRS MIDI IN (LPUART1)", "6.35mm EXP/FS jack -> 31,250 baud TRS MIDI"),
                    ];
                    let tile_h = 54.0_f32;
                    for chunk in modes.chunks(mode_cols) {
                        let (row_rect, _) =
                            ui.allocate_exact_size(Vec2::new(mode_avail_w, tile_h), Sense::hover());
                        let cell_rects = compute_param_row_rects(
                            row_rect,
                            chunk.len(),
                            mode_cols,
                            mode_tile_w,
                            8.0,
                        );
                        for (&(src, jack, title, sub), cell_rect) in chunk.iter().zip(cell_rects.iter()) {
                            let active = self.global.exp_source == src && self.global.ext_jack_mode == jack;
                            ui.scope_builder(
                                egui::UiBuilder::new()
                                    .max_rect(*cell_rect)
                                    .layout(egui::Layout::top_down(egui::Align::Min)),
                                |ui| {
                                    let resp = Frame::new()
                                        .fill(if active {
                                            pal.accent.linear_multiply(0.18)
                                        } else {
                                            pal.bg
                                        })
                                        .corner_radius(CornerRadius::same(6))
                                        .stroke(Stroke::new(
                                            1.2_f32,
                                            if active { pal.accent } else { pal.border },
                                        ))
                                        .inner_margin(Margin::symmetric(10, 6))
                                        .show(ui, |ui| {
                                            ui.set_width((cell_rect.width() - 20.0).max(120.0));
                                            ui.set_min_height((tile_h - 12.0).max(40.0));
                                            ui.label(
                                                RichText::new(title)
                                                    .strong()
                                                    .color(if active { pal.text } else { pal.muted }),
                                            );
                                            ui.label(RichText::new(sub).small().color(pal.muted));
                                        })
                                        .response
                                        .interact(Sense::click());
                                    if resp.clicked() {
                                        self.global.exp_source = src;
                                        self.global.ext_jack_mode = jack;
                                        global_changed = true;
                                    }
                                },
                            );
                        }
                        ui.add_space(6.0);
                    }
                });

            ui.add_space(8.0);

            // === Card 2: Interactive X/Y Response Curve Graph & Guided Calibration Wizard ===
            Frame::new()
                .fill(pal.card)
                .corner_radius(CornerRadius::same(8))
                .stroke(Stroke::new(1.0_f32, pal.border))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("RESPONSE CURVE, AUTO-ENGAGE & GUIDED CALIBRATION")
                            .strong()
                            .color(pal.accent),
                    );
                    ui.add_space(6.0);
                    let card2_w = ui.available_width().max(240.0);
                    if card2_w >= 640.0 {
                        let (row_rect, _) =
                            ui.allocate_exact_size(Vec2::new(card2_w, 186.0), Sense::hover());
                        let left_rect = Rect::from_min_size(row_rect.min, Vec2::new(220.0, 186.0));
                        let right_rect = Rect::from_min_max(
                            Pos2::new(row_rect.left() + 232.0, row_rect.top()),
                            row_rect.max,
                        );
                        ui.scope_builder(
                            egui::UiBuilder::new()
                                .max_rect(left_rect)
                                .layout(egui::Layout::top_down(egui::Align::Min)),
                            |ui| self.render_exp_curve_graph(ui, 220.0, pal),
                        );
                        ui.scope_builder(
                            egui::UiBuilder::new()
                                .max_rect(right_rect)
                                .layout(egui::Layout::top_down(egui::Align::Min)),
                            |ui| {
                                ui.set_width(right_rect.width().max(320.0));
                                global_changed |= self.render_exp_curve_controls(ui, pal, &EXP_TARGETS);
                            },
                        );
                    } else {
                        self.render_exp_curve_graph(ui, card2_w.min(360.0), pal);
                        ui.add_space(8.0);
                        global_changed |= self.render_exp_curve_controls(ui, pal, &EXP_TARGETS);
                    }
                });

            ui.add_space(8.0);

            // === Card 3: Preset EXP 1-A / 1-B / 2, CTRL Footswitches & Quick Knobs ===
            Frame::new()
                .fill(pal.card)
                .corner_radius(CornerRadius::same(8))
                .stroke(Stroke::new(1.0_f32, pal.border))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("PRESET ASSIGNMENTS (EXP 1-A / 1-B / EXP 2 · CTRL · QUICK KNOBS)")
                                .strong()
                                .color(pal.text),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .small_button("Quick: VOL <-> WAH")
                                .on_hover_text("Sets EXP 1-A = VOL Pedal, EXP 1-B = WAH Auto-Engage on heavy toe-press")
                                .clicked()
                            {
                                let vol_slot = self.preset.modules.iter().enumerate().position(|(i, m)| {
                                    !opengp150_core::is_effect_empty(m.effect_id)
                                        && opengp150_core::effect_category_from_id(m.effect_id, i) == 11
                                }).unwrap_or(11) as u8;
                                let wah_slot = self.preset.modules.iter().enumerate().position(|(i, m)| {
                                    !opengp150_core::is_effect_empty(m.effect_id)
                                        && opengp150_core::effect_category_from_id(m.effect_id, i) == 1
                                }).unwrap_or(1) as u8;
                                self.ctrl_map.exp[0] = opengp150_core::ExpAssign { slot: vol_slot, param: 0, min_val: 0, max_val: 100 };
                                self.ctrl_map.exp[1] = opengp150_core::ExpAssign { slot: wah_slot, param: 0, min_val: 0, max_val: 100 };
                                self.ctrl_map.exp1_b_auto_action = 0;
                                self.global.exp_target = 0;
                                global_changed = true;
                                ctrl_changed = true;
                            }
                        });
                    });
                    ui.add_space(6.0);
                    let exp_slot_lbls: [String; 12] = std::array::from_fn(|si| {
                        format!("#{} {}", si + 1, self.slot_display_name(si))
                    });
                    for (i, label) in ["EXP 1-A", "EXP 1-B", "EXP 2"].iter().enumerate() {
                        let e = &mut self.ctrl_map.exp[i];
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(*label).strong().color(pal.accent));
                            egui::ComboBox::from_id_salt(("exp_slot", i))
                                .selected_text(&exp_slot_lbls[(e.slot as usize).min(11)])
                                .width(86.0)
                                .show_ui(ui, |ui| {
                                    for (s, slbl) in exp_slot_lbls.iter().enumerate() {
                                        ctrl_changed |=
                                            ui.selectable_value(&mut e.slot, s as u8, slbl).changed();
                                    }
                                });
                            ui.label("Param");
                            ctrl_changed |=
                                ui.add(egui::DragValue::new(&mut e.param).range(0..=17)).changed();
                            ui.label("Min");
                            ctrl_changed |= ui
                                .add(egui::DragValue::new(&mut e.min_val).range(0..=100).suffix("%"))
                                .changed();
                            ui.label("Max");
                            ctrl_changed |= ui
                                .add(egui::DragValue::new(&mut e.max_val).range(0..=100).suffix("%"))
                                .changed();
                        });
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.label("EXP 1-B Toe-Switch Action:");
                        for (act, lbl) in [
                            (0u8, "Toggle EXP 1-B Slot"),
                            (1, "Toggle Custom Mask"),
                            (2, "Sweep Only (No Toggle)"),
                        ] {
                            if ui.selectable_label(self.ctrl_map.exp1_b_auto_action == act, lbl).clicked() {
                                self.ctrl_map.exp1_b_auto_action = act;
                                ctrl_changed = true;
                            }
                        }
                    });
                    if self.ctrl_map.exp1_b_auto_action == 1 {
                        ui.horizontal_wrapped(|ui| {
                            ui.label("EXP 1-B Toggle Slots:");
                            for (si, slbl) in exp_slot_lbls.iter().enumerate() {
                                let mut on = ((self.ctrl_map.exp1_b_toggle_mask >> si) & 1) != 0;
                                if ui.checkbox(&mut on, slbl).changed() {
                                    if on {
                                        self.ctrl_map.exp1_b_toggle_mask |= 1u16 << si;
                                    } else {
                                        self.ctrl_map.exp1_b_toggle_mask &= !(1u16 << si);
                                    }
                                    ctrl_changed = true;
                                }
                            }
                        });
                    }
                    ui.separator();
                    ui.label(RichText::new("MULTI-TARGET EXP MORPH (4 Targets Each)").small().strong().color(pal.accent));
                    for is_b in [false, true] {
                        let lbl = if is_b { "EXP 1-B" } else { "EXP 1-A" };
                        let arr = if is_b { &mut self.ctrl_map.exp1b_morph } else { &mut self.ctrl_map.exp1a_morph };
                        for (ti, t) in arr.iter_mut().enumerate() {
                            ui.horizontal_wrapped(|ui| {
                                ctrl_changed |= ui.checkbox(&mut t.enabled, format!("{lbl} T{}", ti + 1)).changed();
                                egui::ComboBox::from_id_salt(("exp_morph_slot", is_b, ti))
                                    .selected_text(&exp_slot_lbls[(t.slot as usize).min(11)])
                                    .width(80.0)
                                    .show_ui(ui, |ui| {
                                        for (s, slbl) in exp_slot_lbls.iter().enumerate() {
                                            ctrl_changed |= ui.selectable_value(&mut t.slot, s as u8, slbl).changed();
                                        }
                                    });
                                ui.label("P");
                                ctrl_changed |= ui.add(egui::DragValue::new(&mut t.param).range(0..=17)).changed();
                                let mut min_pct = (t.min_tenths as f32) * 0.1;
                                let mut max_pct = (t.max_tenths as f32) * 0.1;
                                if ui.add(egui::DragValue::new(&mut min_pct).range(0.0..=100.0).speed(0.5).suffix("%")).changed() {
                                    t.min_tenths = (min_pct * 10.0).round().clamp(0.0, 1000.0) as u16;
                                    ctrl_changed = true;
                                }
                                ui.label("->");
                                if ui.add(egui::DragValue::new(&mut max_pct).range(0.0..=100.0).speed(0.5).suffix("%")).changed() {
                                    t.max_tenths = (max_pct * 10.0).round().clamp(0.0, 1000.0) as u16;
                                    ctrl_changed = true;
                                }
                                for (ci, clbl) in [(0u8, "Lin"), (1, "Log"), (2, "Exp")] {
                                    if ui.selectable_label(t.curve == ci, clbl).clicked() {
                                        t.curve = ci;
                                        ctrl_changed = true;
                                    }
                                }
                            });
                        }
                    }
                    ui.separator();
                    const CTRL_MODES: [&str; 6] =
                        ["Off", "Stomp", "Tap Tempo", "Tuner", "Drum", "Preset+"];
                    ui.horizontal_wrapped(|ui| {
                        let ctrl_lbls: [String; 12] = std::array::from_fn(|si| self.slot_display_name(si));
                        for (i, label) in ["CTRL A (FS1)", "CTRL B (FS2)", "CTRL C (EXT)"].iter().enumerate() {
                            let c = &mut self.ctrl_map.ctrl[i];
                            Frame::new()
                                .fill(pal.bg)
                                .corner_radius(CornerRadius::same(6))
                                .stroke(Stroke::new(1.0_f32, pal.border))
                                .inner_margin(Margin::symmetric(8, 6))
                                .show(ui, |ui| {
                                    ui.label(RichText::new(*label).small().strong().color(pal.ok));
                                    ui.horizontal(|ui| {
                                        egui::ComboBox::from_id_salt(("ctrl_mode", i))
                                            .width(86.0)
                                            .selected_text(CTRL_MODES[(c.mode as usize).min(5)])
                                            .show_ui(ui, |ui| {
                                                for (m, &lbl) in CTRL_MODES.iter().enumerate() {
                                                    ctrl_changed |= ui
                                                        .selectable_value(&mut c.mode, m as u8, lbl)
                                                        .changed();
                                                }
                                            });
                                        egui::ComboBox::from_id_salt(("ctrl_slot", i))
                                            .selected_text(
                                                ctrl_lbls[(c.target_slot as usize).min(11)].as_str(),
                                            )
                                            .width(68.0)
                                            .show_ui(ui, |ui| {
                                                for (s, sn) in ctrl_lbls.iter().enumerate() {
                                                    ctrl_changed |= ui
                                                        .selectable_value(
                                                            &mut c.target_slot,
                                                            s as u8,
                                                            sn.as_str(),
                                                        )
                                                        .changed();
                                                }
                                            });
                                    });
                                });
                        }
                    });
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Quick Knobs (Para 1/2/3):").strong());
                        let qk_lbls: [String; 12] = std::array::from_fn(|si| self.slot_display_name(si));
                        for i in 0..3 {
                            egui::ComboBox::from_id_salt(("qk", i))
                                .selected_text(
                                    qk_lbls[(self.ctrl_map.quick_knobs[i] as usize).min(11)].as_str(),
                                )
                                .width(72.0)
                                .show_ui(ui, |ui| {
                                    for (s, sn) in qk_lbls.iter().enumerate() {
                                        ctrl_changed |= ui
                                            .selectable_value(
                                                &mut self.ctrl_map.quick_knobs[i],
                                                s as u8,
                                                sn.as_str(),
                                            )
                                            .changed();
                                    }
                                });
                        }
                    });
                });
        });

        if global_changed {
            self.last_ui_edit_at = Some(std::time::Instant::now());
            self.sync_global();
        }
        if ctrl_changed {
            self.last_ui_edit_at = Some(std::time::Instant::now());
            self.sync_ctrl_map();
        }
    }

    fn render_exp_curve_graph(&mut self, ui: &mut Ui, graph_w: f32, pal: Palette) {
        let (grect, gresp) =
            ui.allocate_exact_size(Vec2::new(graph_w, 168.0), Sense::click_and_drag());
        if (gresp.dragged() || gresp.clicked())
            && let Some(pos) = gresp.interact_pointer_pos()
        {
            self.exp_preview_pos =
                ((pos.x - (grect.left() + 18.0)) / (grect.width() - 30.0)).clamp(0.0, 1.0);
        }
        let p = ui.painter_at(grect);
        p.rect_filled(grect, 6.0, pal.canvas);
        p.rect_stroke(grect, 6.0, Stroke::new(1.0_f32, pal.border), egui::StrokeKind::Inside);
        let inner = Rect::from_min_max(
            Pos2::new(grect.left() + 18.0, grect.top() + 12.0),
            Pos2::new(grect.right() - 12.0, grect.bottom() - 20.0),
        );
        let e0 = self.ctrl_map.exp[0];
        let lo = (e0.min_val.min(100) as f32) * 0.01;
        let hi = (e0.max_val.min(100) as f32) * 0.01;
        let y_lo = inner.bottom() - lo.min(hi) * inner.height();
        let y_hi = inner.bottom() - lo.max(hi) * inner.height();
        p.rect_filled(
            Rect::from_min_max(Pos2::new(inner.left(), y_hi), Pos2::new(inner.right(), y_lo)),
            0.0,
            pal.accent.linear_multiply(0.09),
        );
        for k in 1..4 {
            let f = k as f32 * 0.25;
            let gx = inner.left() + f * inner.width();
            let gy = inner.top() + f * inner.height();
            p.line_segment([Pos2::new(gx, inner.top()), Pos2::new(gx, inner.bottom())], Stroke::new(0.7_f32, pal.border));
            p.line_segment([Pos2::new(inner.left(), gy), Pos2::new(inner.right(), gy)], Stroke::new(0.7_f32, pal.border));
        }
        let show_exp2 = self.exp_cal_target != 0 || self.global.exp_source == 1;
        let graph_ae = if show_exp2 {
            self.global.exp2_auto_engage
        } else {
            self.global.exp_auto_engage
        };
        if graph_ae > 0 {
            let tx = inner.left() + (graph_ae.min(100) as f32 * 0.01) * inner.width();
            let mut dy = inner.top();
            while dy < inner.bottom() {
                p.line_segment([Pos2::new(tx, dy), Pos2::new(tx, (dy + 5.0).min(inner.bottom()))], Stroke::new(1.2_f32, pal.ok));
                dy += 9.0;
            }
            p.text(Pos2::new((tx + 3.0).min(inner.right() - 28.0), inner.top() + 8.0), Align2::LEFT_CENTER, format!("AE {}%", graph_ae), egui::FontId::monospace(9.0), pal.ok);
        }
        let mut pts = Vec::with_capacity(64);
        for i in 0..64 {
            let xn = i as f32 / 63.0;
            let yn = apply_exp_curve(xn, self.global.exp_curve, self.global.exp_invert);
            pts.push(Pos2::new(inner.left() + xn * inner.width(), inner.bottom() - yn * inner.height()));
        }
        p.add(egui::Shape::line(pts, Stroke::new(2.2_f32, pal.accent)));
        let ext_diag_adc = self.custom_ext_diag.and_then(|d| {
            let r = if show_exp2 && d.exp2_raw <= 4095 { d.exp2_raw } else { d.exp1_raw };
            (r <= 4095).then_some((r, show_exp2 && d.exp2_raw <= 4095))
        });
        let live_x = if let Some((raw, is_exp2)) = ext_diag_adc {
            let (c_min, c_max) = if is_exp2 { (self.global.exp2_cal_min, self.global.exp2_cal_max) } else { (self.global.exp_cal_min, self.global.exp_cal_max) };
            if c_min <= c_max {
                let span = (c_max.saturating_sub(c_min)).max(1) as f32;
                ((raw.saturating_sub(c_min)) as f32 / span).clamp(0.0, 1.0)
            } else {
                let span = (c_min - c_max).max(1) as f32;
                ((c_min.saturating_sub(raw)) as f32 / span).clamp(0.0, 1.0)
            }
        } else {
            self.exp_preview_pos.clamp(0.0, 1.0)
        };
        let live_y = apply_exp_curve(live_x, self.global.exp_curve, self.global.exp_invert);
        let dot = Pos2::new(inner.left() + live_x * inner.width(), inner.bottom() - live_y * inner.height());
        p.circle_filled(dot, 8.0, pal.warn.linear_multiply(0.25));
        p.circle_filled(dot, 4.0, pal.warn);
        p.text(Pos2::new(inner.left(), grect.bottom() - 8.0), Align2::LEFT_CENTER, "HEEL", egui::FontId::monospace(9.0), pal.muted);
        p.text(Pos2::new(inner.right(), grect.bottom() - 8.0), Align2::RIGHT_CENTER, "TOE", egui::FontId::monospace(9.0), pal.muted);
        p.text(Pos2::new(inner.center().x, grect.bottom() - 8.0), Align2::CENTER_CENTER, format!("{:.0}% -> {:.0}%", live_x * 100.0, live_y * 100.0), egui::FontId::monospace(9.5), pal.text);
    }

    fn render_exp_curve_controls(&mut self, ui: &mut Ui, pal: Palette, exp_targets: &[&str; 8]) -> bool {
        let mut global_changed = false;
        ui.horizontal_wrapped(|ui| {
            ui.label("Curve:");
            for (ci, lbl) in [(0u8, "Linear"), (1, "Log"), (2, "Exp"), (3, "S-Curve")] {
                if ui.selectable_label(self.global.exp_curve == ci, lbl).clicked() {
                    self.global.exp_curve = ci;
                    global_changed = true;
                }
            }
            ui.separator();
            if ui.selectable_label(self.global.exp_invert, "Invert Polarity").clicked() {
                self.global.exp_invert = !self.global.exp_invert;
                global_changed = true;
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("EXP1 Auto-Engage:")
                .on_hover_text("Heel-off auto-activation threshold for EXP1 Wah/Pitch (0% = Off)");
            global_changed |= widget_committed(
                &ui.add(
                    egui::Slider::new(&mut self.global.exp_auto_engage, 0..=95)
                        .custom_formatter(|v, _| if v < 0.5 { "Off".to_string() } else { format!("{:.0}%", v) }),
                ),
            );
            ui.label("EXP2 Auto-Engage:")
                .on_hover_text("Heel-off auto-activation threshold for External EXP2 Wah/Pitch (5% default)");
            global_changed |= widget_committed(
                &ui.add(
                    egui::Slider::new(&mut self.global.exp2_auto_engage, 0..=95)
                        .custom_formatter(|v, _| if v < 0.5 { "Off".to_string() } else { format!("{:.0}%", v) }),
                ),
            );
            ui.label("EXP1 Toe-Switch:")
                .on_hover_text("Heavy toe-press sensitivity for EXP 1-A <-> EXP 1-B switch (0 = Off)");
            global_changed |= widget_committed(
                &ui.add(
                    egui::Slider::new(&mut self.global.exp1_toe_thresh, 0..=100)
                        .custom_formatter(|v, _| if v < 0.5 { "Off".to_string() } else { format!("{:.0}%", v) }),
                ),
            );
            ui.label("Hard-Press Cal:")
                .on_hover_text("Calibrated raw ADC value for EXP1 hard toe press (0 = Auto margin above EXP1 Max)");
            global_changed |= widget_committed(
                &ui.add(
                    egui::DragValue::new(&mut self.global.exp1_toe_cal_raw)
                        .range(0..=4095)
                        .custom_formatter(|v, _| if v < 0.5 { "Auto".to_string() } else { format!("{v:.0}") }),
                ),
            );
            let hw_exp1_toe = self
                .custom_ext_diag
                .and_then(|d| (d.exp1_raw <= 4095).then_some(d.exp1_raw));
            if ui
                .add_enabled(hw_exp1_toe.is_some(), egui::Button::new("Capture Live").small())
                .clicked()
                && let Some(raw) = hw_exp1_toe
            {
                self.global.exp1_toe_cal_raw = raw;
                global_changed = true;
            }
            if ui.small_button("Auto").clicked() {
                self.global.exp1_toe_cal_raw = 0;
                global_changed = true;
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("EXP1 Pos Auto-Engage:");
            for (m, lbl) in [(0u8, "Off"), (1, "Heel-Off"), (2, "Toe-Off")] {
                if ui.selectable_label(self.global.exp1_auto_engage_mode == m, lbl).clicked() {
                    self.global.exp1_auto_engage_mode = m;
                    global_changed = true;
                }
            }
            ui.separator();
            ui.label("EXP2 Pos Auto-Engage:");
            for (m, lbl) in [(0u8, "Off"), (1, "Heel-Off"), (2, "Toe-Off")] {
                if ui.selectable_label(self.global.exp2_auto_engage_mode == m, lbl).clicked() {
                    self.global.exp2_auto_engage_mode = m;
                    global_changed = true;
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Deadzone:");
            global_changed |= widget_committed(
                &ui.add(egui::Slider::new(&mut self.global.exp_auto_deadzone, 2..=20).suffix("%")),
            );
            ui.label("Disengage Delay:");
            let mut delay_ms = (self.global.exp_disengage_delay_10ms.clamp(25, 60) as u16) * 10;
            let resp = ui.add(egui::Slider::new(&mut delay_ms, 250..=600).suffix(" ms"));
            if resp.changed() {
                self.global.exp_disengage_delay_10ms = ((delay_ms + 5) / 10).clamp(25, 60) as u8;
            }
            global_changed |= widget_committed(&resp);
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("EXP1-A Target:");
            egui::ComboBox::from_id_salt("c_exp_target")
                .selected_text(exp_targets[(self.global.exp_target as usize).min(7)])
                .show_ui(ui, |ui| {
                    for (i, &lbl) in exp_targets.iter().enumerate() {
                        global_changed |= ui.selectable_value(&mut self.global.exp_target, i as u8, lbl).changed();
                    }
                });
            ui.label("EXP1-B Target:");
            egui::ComboBox::from_id_salt("c_exp1b_target")
                .selected_text(exp_targets[(self.global.exp1_b_target as usize).min(7)])
                .show_ui(ui, |ui| {
                    for (i, &lbl) in exp_targets.iter().enumerate() {
                        global_changed |= ui.selectable_value(&mut self.global.exp1_b_target, i as u8, lbl).changed();
                    }
                });
            ui.label("Min/Max:");
            global_changed |= widget_committed(&ui.add(egui::DragValue::new(&mut self.global.exp_cal_min).range(0..=4095)));
            global_changed |= widget_committed(&ui.add(egui::DragValue::new(&mut self.global.exp_cal_max).range(0..=4095)));
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("EXP2 Target:");
            egui::ComboBox::from_id_salt("c_exp2_target")
                .selected_text(exp_targets[(self.global.exp2_target as usize).min(7)])
                .show_ui(ui, |ui| {
                    for (i, &lbl) in exp_targets.iter().enumerate() {
                        global_changed |= ui.selectable_value(&mut self.global.exp2_target, i as u8, lbl).changed();
                    }
                });
            ui.label("Min/Max:");
            global_changed |= widget_committed(&ui.add(egui::DragValue::new(&mut self.global.exp2_cal_min).range(0..=4095)));
            global_changed |= widget_committed(&ui.add(egui::DragValue::new(&mut self.global.exp2_cal_max).range(0..=4095)));
        });
        ui.add_space(4.0);
        Frame::new()
            .fill(pal.bg)
            .corner_radius(CornerRadius::same(6))
            .stroke(Stroke::new(1.0_f32, if self.exp_cal_step != 0 { pal.warn } else { pal.border }))
            .inner_margin(Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Guided Calibration:").strong().color(pal.warn));
                    ui.selectable_value(&mut self.exp_cal_target, 0, "EXP1 Built-In");
                    ui.selectable_value(&mut self.exp_cal_target, 1, "EXP2 Ext TRS");
                    let hw_adc = self.custom_ext_diag.and_then(|d| {
                        let r = if self.exp_cal_target == 0 { d.exp1_raw } else { d.exp2_raw };
                        (r <= 4095).then_some(r)
                    });
                    let cur_adc = hw_adc.unwrap_or_else(|| (self.exp_preview_pos * 4095.0).round() as u16);
                    if let Some(raw) = hw_adc {
                        ui.colored_label(pal.ok, format!("Live ADC: {raw}"));
                    } else {
                        ui.colored_label(pal.muted, format!("Sim ADC: {cur_adc}"));
                    }
                    match self.exp_cal_step {
                        0 => {
                            if ui.button("Start Wizard").clicked() {
                                self.exp_cal_step = 1;
                            }
                        }
                        1 => {
                            let step_lbl = if self.exp_cal_target == 0 {
                                "Step 1/3: Rock pedal HEEL DOWN"
                            } else {
                                "Step 1/2: Rock pedal HEEL DOWN"
                            };
                            ui.colored_label(pal.warn, step_lbl);
                            if ui.button("Capture Heel").clicked() {
                                if self.exp_cal_target == 0 {
                                    self.global.exp_cal_min = cur_adc;
                                } else {
                                    self.global.exp2_cal_min = cur_adc;
                                }
                                self.exp_cal_step = 2;
                            }
                            if ui.small_button("Cancel").clicked() {
                                self.exp_cal_step = 0;
                            }
                        }
                        2 => {
                            let step_lbl = if self.exp_cal_target == 0 {
                                "Step 2/3: Rock pedal to NORMAL 100% TOE"
                            } else {
                                "Step 2/2: Rock pedal TOE FORWARD"
                            };
                            ui.colored_label(pal.accent, step_lbl);
                            let btn_lbl = if self.exp_cal_target == 0 {
                                "Capture Normal Toe"
                            } else {
                                "Capture Toe & Save"
                            };
                            if ui.button(btn_lbl).clicked() {
                                if self.exp_cal_target == 0 {
                                    let min_v = self.global.exp_cal_min;
                                    self.global.exp_cal_max = if cur_adc.abs_diff(min_v) < 16 {
                                        if min_v <= 4079 { min_v + 16 } else { min_v - 16 }
                                    } else {
                                        cur_adc
                                    };
                                    self.exp_cal_step = 3;
                                } else {
                                    let min_v = self.global.exp2_cal_min;
                                    self.global.exp2_cal_max = if cur_adc.abs_diff(min_v) < 16 {
                                        if min_v <= 4079 { min_v + 16 } else { min_v - 16 }
                                    } else {
                                        cur_adc
                                    };
                                    self.exp_cal_step = 4;
                                }
                                global_changed = true;
                            }
                            if ui.small_button("Cancel").clicked() {
                                self.exp_cal_step = 0;
                            }
                        }
                        3 => {
                            ui.colored_label(pal.warn, "Step 3/3: PRESS TOE FIRMLY (1-A <-> 1-B)");
                            if ui.button("Capture Hard Press").clicked() {
                                self.global.exp1_toe_cal_raw = cur_adc.min(4095);
                                self.exp_cal_step = 4;
                                global_changed = true;
                            }
                            if ui.small_button("Skip (Auto)").clicked() {
                                self.exp_cal_step = 4;
                            }
                            if ui.small_button("Cancel").clicked() {
                                self.exp_cal_step = 0;
                            }
                        }
                        _ => {
                            ui.colored_label(pal.ok, "Calibration saved!");
                            if ui.small_button("Re-Calibrate").clicked() {
                                self.exp_cal_step = 1;
                            }
                        }
                    }
                });
            });
        global_changed
    }

    fn render_log_tab(&mut self, ui: &mut Ui, pal: Palette) {
        ui.horizontal(|ui| {
            ui.colored_label(pal.muted, "Live MIDI SysEx packet trace:");
            if ui.button("Clear").clicked() {
                self.logs.clear();
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
            for entry in &self.logs {
                ui.horizontal(|ui| {
                    ui.colored_label(pal.accent, entry.dir);
                    ui.label(&entry.summary);
                });
                ui.colored_label(pal.muted, RichText::new(&entry.hex_preview).monospace().small());
            }
        });
    }
}

fn truncate_label(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn compute_ir_preview_curve(ir_bytes: &[u8]) -> Vec<f32> {
    let mut taps = Vec::with_capacity(256);
    for ch in ir_bytes.chunks_exact(4).take(512) {
        let v = f32::from_le_bytes([ch[0], ch[1], ch[2], ch[3]]);
        if v.is_finite() {
            taps.push(v);
        }
    }
    let bins = 40usize;
    let mut out = Vec::with_capacity(bins);
    if taps.is_empty() {
        return out;
    }
    let n = taps.len().min(256);
    let mut max_m = 1e-6_f32;
    for b in 0..bins {
        let f_norm = 0.002_f32 * (200.0_f32).powf(b as f32 / (bins - 1) as f32);
        let w = 2.0 * PI * f_norm;
        let mut re = 0.0_f32;
        let mut im = 0.0_f32;
        for (k, &h) in taps[..n].iter().enumerate() {
            let ph = w * k as f32;
            re += h * ph.cos();
            im -= h * ph.sin();
        }
        let mag = (re * re + im * im).sqrt();
        if mag > max_m {
            max_m = mag;
        }
        out.push(mag);
    }
    for v in &mut out {
        let db = 20.0 * (*v / max_m).max(1e-3).log10();
        *v = ((db + 28.0) / 28.0).clamp(0.05, 1.0);
    }
    out
}

fn draw_mini_ir_curve(
    p: &egui::Painter,
    rect: Rect,
    curve: Option<&[f32]>,
    slot_idx: usize,
    col: Color32,
) {
    let inner = rect.shrink2(Vec2::new(3.0, 3.0));
    let mut pts = Vec::with_capacity(40);
    if let Some(c) = curve
        && c.len() >= 2
    {
        for (i, &v) in c.iter().enumerate() {
            let t = i as f32 / (c.len() - 1) as f32;
            pts.push(Pos2::new(
                inner.left() + t * inner.width(),
                inner.bottom() - v.clamp(0.05, 1.0) * inner.height(),
            ));
        }
    } else {
        // Stylized speaker cab response silhouette for hardware-resident IR slots
        let res = 0.14 + (slot_idx % 4) as f32 * 0.04;
        let mid_dip = 0.48 + (slot_idx % 3) as f32 * 0.07;
        for i in 0..32 {
            let t = i as f32 / 31.0;
            let hp = (t / 0.12).min(1.0);
            let lp = (1.0 - ((t - 0.72).max(0.0) / 0.28)).clamp(0.08, 1.0);
            let bump = 0.25 * (-((t - res) * 9.0).powi(2)).exp();
            let dip = -0.18 * (-((t - mid_dip) * 7.0).powi(2)).exp();
            let v = (0.62 * hp * lp + bump + dip).clamp(0.08, 0.96);
            pts.push(Pos2::new(
                inner.left() + t * inner.width(),
                inner.bottom() - v * inner.height(),
            ));
        }
    }
    p.add(egui::Shape::line(pts, Stroke::new(1.5_f32, col)));
}

fn default_cat_id_preview(cat: usize) -> u32 {
    opengp150_core::default_effect_id_for_category(cat)
}

fn draw_io_icon(p: &egui::Painter, center: Pos2, is_input: bool, pal: Palette) {
    let col = if is_input { pal.accent } else { pal.ok };
    p.circle_filled(center, 15.0, pal.bg);
    p.circle_stroke(center, 15.0, Stroke::new(1.5_f32, col));
    let st = Stroke::new(1.6_f32, col);
    if is_input {
        p.circle_stroke(Pos2::new(center.x - 3.0, center.y), 4.0, st);
        p.line_segment(
            [Pos2::new(center.x + 1.0, center.y), Pos2::new(center.x + 7.0, center.y)],
            st,
        );
        p.circle_filled(Pos2::new(center.x + 7.5, center.y), 1.8, col);
        p.text(
            Pos2::new(center.x, center.y + 24.0),
            Align2::CENTER_CENTER,
            "IN",
            egui::FontId::proportional(10.0),
            pal.muted,
        );
    } else {
        p.line_segment(
            [Pos2::new(center.x - 7.0, center.y), Pos2::new(center.x + 5.5, center.y)],
            st,
        );
        p.line_segment(
            [Pos2::new(center.x + 1.5, center.y - 4.0), Pos2::new(center.x + 6.0, center.y)],
            st,
        );
        p.line_segment(
            [Pos2::new(center.x + 1.5, center.y + 4.0), Pos2::new(center.x + 6.0, center.y)],
            st,
        );
        p.text(
            Pos2::new(center.x, center.y + 24.0),
            Align2::CENTER_CENTER,
            "OUT",
            egui::FontId::proportional(10.0),
            pal.muted,
        );
    }
}

fn draw_mix_merge_icon(
    p: &egui::Painter,
    center: Pos2,
    selected: bool,
    blend_pct: i32,
    pal: Palette,
) {
    p.circle_filled(
        center,
        16.0,
        if selected { pal.amp_mix.linear_multiply(0.22) } else { pal.bg },
    );
    if selected {
        p.circle_stroke(center, 17.5, Stroke::new(2.0_f32, Color32::WHITE));
    }
    p.circle_stroke(center, 16.0, Stroke::new(1.5_f32, pal.amp_mix));
    let st = Stroke::new(1.6_f32, pal.amp_mix);
    p.line_segment(
        [Pos2::new(center.x - 7.0, center.y - 5.0), Pos2::new(center.x - 1.0, center.y)],
        st,
    );
    p.line_segment(
        [Pos2::new(center.x - 7.0, center.y + 5.0), Pos2::new(center.x - 1.0, center.y)],
        st,
    );
    p.line_segment(
        [Pos2::new(center.x - 1.0, center.y), Pos2::new(center.x + 7.5, center.y)],
        st,
    );
    p.text(
        Pos2::new(center.x, center.y + 25.0),
        Align2::CENTER_CENTER,
        "MIX",
        egui::FontId::proportional(10.0),
        pal.amp_mix,
    );
    p.text(
        Pos2::new(center.x, center.y + 37.0),
        Align2::CENTER_CENTER,
        format!("{blend_pct}%"),
        egui::FontId::proportional(10.5),
        pal.text,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_block_icon(
    p: &egui::Painter,
    c: Pos2,
    size: f32,
    effect_id: u32,
    slot_idx: usize,
    col: Color32,
    is_empty: bool,
    active_hint: bool,
) {
    let r = size * 0.44;
    let st = Stroke::new(1.6_f32, col);
    if is_empty {
        if active_hint {
            p.line_segment([Pos2::new(c.x - 5.0, c.y), Pos2::new(c.x + 5.0, c.y)], st);
            p.line_segment([Pos2::new(c.x, c.y - 5.0), Pos2::new(c.x, c.y + 5.0)], st);
        } else {
            p.circle_filled(c, 2.5, col);
        }
        return;
    }

    if opengp150_core::is_amp_mix_effect(effect_id, slot_idx) {
        p.line_segment([Pos2::new(c.x - r, c.y), Pos2::new(c.x - r * 0.45, c.y)], st);
        p.line_segment([Pos2::new(c.x - r * 0.45, c.y), Pos2::new(c.x - r * 0.1, c.y - r * 0.55)], st);
        p.line_segment([Pos2::new(c.x - r * 0.1, c.y - r * 0.55), Pos2::new(c.x + r * 0.4, c.y - r * 0.55)], st);
        p.line_segment([Pos2::new(c.x + r * 0.4, c.y - r * 0.55), Pos2::new(c.x + r * 0.65, c.y)], st);
        p.line_segment([Pos2::new(c.x - r * 0.45, c.y), Pos2::new(c.x - r * 0.1, c.y + r * 0.55)], st);
        p.line_segment([Pos2::new(c.x - r * 0.1, c.y + r * 0.55), Pos2::new(c.x + r * 0.4, c.y + r * 0.55)], st);
        p.line_segment([Pos2::new(c.x + r * 0.4, c.y + r * 0.55), Pos2::new(c.x + r * 0.65, c.y)], st);
        p.line_segment([Pos2::new(c.x + r * 0.65, c.y), Pos2::new(c.x + r, c.y)], st);
        p.circle_filled(Pos2::new(c.x + r * 0.15, c.y - r * 0.55), 2.0, col);
        p.circle_filled(Pos2::new(c.x + r * 0.15, c.y + r * 0.55), 2.0, col);
        return;
    }

    match effect_category_from_id(effect_id, slot_idx) {
        0 | 1 | 5 => {
            // Dynamics / Wah / Gate compression knee
            p.line_segment(
                [Pos2::new(c.x - r, c.y + r * 0.75), Pos2::new(c.x + r, c.y - r * 0.75)],
                Stroke::new(1.0_f32, col.linear_multiply(0.35)),
            );
            p.add(egui::Shape::line(
                vec![
                    Pos2::new(c.x - r, c.y + r * 0.75),
                    Pos2::new(c.x - r * 0.05, c.y - r * 0.15),
                    Pos2::new(c.x + r, c.y - r * 0.45),
                ],
                st,
            ));
        }
        2 => {
            // Stomp Drive + clipped square wave
            let stomp = Rect::from_center_size(c, Vec2::new(r * 1.55, r * 2.0));
            p.rect_stroke(stomp, 2.5, st, egui::StrokeKind::Inside);
            p.add(egui::Shape::line(
                vec![
                    Pos2::new(c.x - r * 0.52, c.y),
                    Pos2::new(c.x - r * 0.52, c.y - r * 0.45),
                    Pos2::new(c.x, c.y - r * 0.45),
                    Pos2::new(c.x, c.y + r * 0.15),
                    Pos2::new(c.x + r * 0.52, c.y + r * 0.15),
                    Pos2::new(c.x + r * 0.52, c.y - r * 0.25),
                ],
                Stroke::new(1.4_f32, col),
            ));
            p.circle_filled(Pos2::new(c.x, c.y + r * 0.58), 2.0, col);
        }
        cat @ (3 | 4) => {
            // Classic Amp Head / NAM silhouette with knobs & grille
            let head = Rect::from_center_size(c, Vec2::new(r * 2.0, r * 1.55));
            p.rect_stroke(head, 2.0, st, egui::StrokeKind::Inside);
            p.line_segment(
                [Pos2::new(head.left() + 1.0, c.y - r * 0.12), Pos2::new(head.right() - 1.0, c.y - r * 0.12)],
                Stroke::new(1.2_f32, col),
            );
            for dx in [-0.50_f32, 0.0, 0.50] {
                p.circle_filled(Pos2::new(c.x + r * dx, c.y - r * 0.44), 1.4, col);
            }
            if cat == 3 {
                p.circle_filled(Pos2::new(c.x, c.y + r * 0.34), 2.4, col);
            } else {
                p.line_segment(
                    [Pos2::new(c.x - r * 0.65, c.y + r * 0.25), Pos2::new(c.x + r * 0.65, c.y + r * 0.25)],
                    Stroke::new(1.1_f32, col.linear_multiply(0.7)),
                );
                p.line_segment(
                    [Pos2::new(c.x - r * 0.65, c.y + r * 0.52), Pos2::new(c.x + r * 0.65, c.y + r * 0.52)],
                    Stroke::new(1.1_f32, col.linear_multiply(0.7)),
                );
            }
        }
        6 => {
            // Cab / Speaker Cone
            let cab = Rect::from_center_size(c, Vec2::new(r * 1.85, r * 1.85));
            p.rect_stroke(cab, 2.0, st, egui::StrokeKind::Inside);
            p.circle_stroke(c, r * 0.60, st);
            p.circle_stroke(c, r * 0.22, Stroke::new(1.3_f32, col));
        }
        7 => {
            // EQ 3-band vertical faders
            let xs = [-0.55_f32, 0.0, 0.55];
            let ys = [-0.28_f32, 0.32, -0.10];
            for (&dx, &dy) in xs.iter().zip(ys.iter()) {
                let x = c.x + r * dx;
                p.line_segment(
                    [Pos2::new(x, c.y - r * 0.78), Pos2::new(x, c.y + r * 0.78)],
                    Stroke::new(1.2_f32, col.linear_multiply(0.55)),
                );
                p.line_segment(
                    [Pos2::new(x - 2.6, c.y + r * dy), Pos2::new(x + 2.6, c.y + r * dy)],
                    Stroke::new(2.2_f32, col),
                );
            }
        }
        8 => {
            // Modulation sine wave
            let steps = 16;
            let pts: Vec<Pos2> = (0..=steps)
                .map(|i| {
                    let t = i as f32 / steps as f32;
                    let x = c.x - r + t * (2.0 * r);
                    let y = c.y - (t * 2.0 * PI).sin() * (r * 0.62);
                    Pos2::new(x, y)
                })
                .collect();
            p.add(egui::Shape::line(pts, st));
        }
        9 => {
            // Delay overlapping echo circles
            p.circle_stroke(Pos2::new(c.x - r * 0.42, c.y), r * 0.48, st);
            p.circle_stroke(
                Pos2::new(c.x + r * 0.05, c.y),
                r * 0.40,
                Stroke::new(1.4_f32, col.linear_multiply(0.68)),
            );
            p.circle_stroke(
                Pos2::new(c.x + r * 0.48, c.y),
                r * 0.30,
                Stroke::new(1.2_f32, col.linear_multiply(0.40)),
            );
        }
        10 => {
            // Reverb 3D wireframe room cube
            let f = Rect::from_center_size(Pos2::new(c.x - r * 0.18, c.y + r * 0.18), Vec2::splat(r * 1.15));
            let b = f.translate(Vec2::new(r * 0.42, -r * 0.42));
            p.rect_stroke(b, 0.0, Stroke::new(1.1_f32, col.linear_multiply(0.55)), egui::StrokeKind::Inside);
            p.rect_stroke(f, 0.0, st, egui::StrokeKind::Inside);
            let dim = Stroke::new(1.1_f32, col.linear_multiply(0.72));
            p.line_segment([f.left_top(), b.left_top()], dim);
            p.line_segment([f.right_top(), b.right_top()], dim);
            p.line_segment([f.left_bottom(), b.left_bottom()], dim);
            p.line_segment([f.right_bottom(), b.right_bottom()], dim);
        }
        _ => {
            // Volume wedge ramp
            p.add(egui::Shape::line(
                vec![
                    Pos2::new(c.x - r * 0.85, c.y + r * 0.55),
                    Pos2::new(c.x + r * 0.85, c.y + r * 0.55),
                    Pos2::new(c.x + r * 0.85, c.y - r * 0.55),
                    Pos2::new(c.x - r * 0.85, c.y + r * 0.55),
                ],
                st,
            ));
        }
    }
}

fn draw_eq_response_bg_and_curve(
    p: &egui::Painter,
    plot_rect: Rect,
    pal: Palette,
    eq_g: &GlobalSettings,
    eq_col: Color32,
) -> Rect {
    p.rect_filled(plot_rect, 6.0, pal.canvas);
    p.rect_stroke(
        plot_rect,
        6.0,
        Stroke::new(1.0_f32, pal.border),
        egui::StrokeKind::Inside,
    );
    let inner = Rect::from_min_max(
        Pos2::new(plot_rect.left() + 36.0, plot_rect.top() + 12.0),
        Pos2::new(plot_rect.right() - 12.0, plot_rect.bottom() - 22.0),
    );
    let db_to_y = |db: f32| -> f32 {
        let t = ((12.0 - db.clamp(-12.0, 12.0)) / 24.0).clamp(0.0, 1.0);
        inner.top() + t * inner.height()
    };
    let freq_to_x = |hz: f32| -> f32 {
        let t = ((hz.max(20.0).log10() - 20.0_f32.log10())
            / (20000.0_f32.log10() - 20.0_f32.log10()))
        .clamp(0.0, 1.0);
        inner.left() + t * inner.width()
    };
    for db in [-12, -6, 0, 6, 12] {
        let y = db_to_y(db as f32);
        let col = if db == 0 { pal.wire.linear_multiply(0.7) } else { pal.border };
        p.line_segment(
            [Pos2::new(inner.left(), y), Pos2::new(inner.right(), y)],
            Stroke::new(if db == 0 { 1.1_f32 } else { 0.8_f32 }, col),
        );
        p.text(
            Pos2::new(inner.left() - 6.0, y),
            Align2::RIGHT_CENTER,
            format!("{db:+}"),
            egui::FontId::monospace(9.5),
            pal.muted,
        );
    }
    for (hz, lbl) in [
        (20.0_f32, "20"),
        (50.0, "50"),
        (100.0, "100"),
        (250.0, "250"),
        (500.0, "500"),
        (1000.0, "1k"),
        (2000.0, "2k"),
        (5000.0, "5k"),
        (10000.0, "10k"),
        (20000.0, "20k"),
    ] {
        let x = freq_to_x(hz);
        p.line_segment(
            [Pos2::new(x, inner.top()), Pos2::new(x, inner.bottom())],
            Stroke::new(0.8_f32, pal.border.linear_multiply(0.7)),
        );
        p.text(
            Pos2::new(x, inner.bottom() + 9.0),
            Align2::CENTER_CENTER,
            lbl,
            egui::FontId::monospace(9.0),
            pal.muted,
        );
    }
    let y0 = db_to_y(0.0);
    let mut pts = Vec::with_capacity(128);
    for i in 0..128 {
        let t = i as f32 / 127.0;
        let hz = 20.0_f32 * (1000.0_f32).powf(t);
        let db = opengp150_core::dsp::eval_global_eq_mag_db(eq_g, hz, 48_000.0).clamp(-12.0, 12.0);
        pts.push(Pos2::new(inner.left() + t * inner.width(), db_to_y(db)));
    }
    for w in pts.windows(2) {
        p.add(egui::Shape::convex_polygon(
            vec![Pos2::new(w[0].x, y0), w[0], w[1], Pos2::new(w[1].x, y0)],
            eq_col.linear_multiply(0.18),
            Stroke::NONE,
        ));
    }
    p.add(egui::Shape::line(pts, Stroke::new(2.2_f32, eq_col)));
    inner
}

fn render_param_control(
    ui: &mut Ui,
    param: &ParamDef,
    value: &mut f32,
    _accent: Color32,
    pal: Palette,
    card_w: f32,
    fine_step_mode: bool,
) -> bool {
    let mut changed = false;

    let inner_w = (card_w - 12.0).max(88.0);
    let is_bool_switch = param.labels.is_empty()
        && (param.unit == crate::model::ParamUnit::Toggle
            || (param.low == 0.0 && param.high == 1.0 && param.step >= 1.0));

    // Matte open layout (zero card-in-card border or background box clutter).
    Frame::new()
        .fill(Color32::TRANSPARENT)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(6, 7))
        .stroke(Stroke::NONE)
        .show(ui, |ui| {
            ui.set_width(inner_w);
            ui.set_min_height(96.0);
            ui.vertical_centered(|ui| {
                // Tier 2 type hierarchy: 12px sentence-case parameter label
                ui.label(
                    RichText::new(truncate_label(&param.name, 16))
                        .size(12.0)
                        .color(pal.muted),
                );
                ui.add_space(4.0);

                let owned_labels: Vec<String> = if !param.labels.is_empty() {
                    param.labels.clone()
                } else {
                    match param.unit {
                        crate::model::ParamUnit::PitchTrack => vec!["Mono".to_string(), "Poly".to_string()],
                        crate::model::ParamUnit::HarmKey => [
                            "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
                        ]
                        .iter()
                        .map(|s| (*s).to_string())
                        .collect(),
                        crate::model::ParamUnit::HarmScale => [
                            "Major", "Minor", "Dorian", "Mixo", "HMin", "Penta",
                        ]
                        .iter()
                        .map(|s| (*s).to_string())
                        .collect(),
                        crate::model::ParamUnit::HarmInterval => [
                            "-Oct", "-6th", "-5th", "-4th", "-3rd", "+3rd", "+4th", "+5th", "+6th", "+Oct",
                        ]
                        .iter()
                        .map(|s| (*s).to_string())
                        .collect(),
                        crate::model::ParamUnit::ExpPitchPreset => [
                            "Custom", "0->+12", "0->+24", "0->-12", "0->-24", "0->+7",
                        ]
                        .iter()
                        .map(|s| (*s).to_string())
                        .collect(),
                        crate::model::ParamUnit::AmpPlexInput => [
                            "JUMPR", "BRIGHT", "NORM",
                        ]
                        .iter()
                        .map(|s| (*s).to_string())
                        .collect(),
                        crate::model::ParamUnit::AmpBassMidShift => [
                            "220Hz", "450Hz", "800Hz", "1.6kHz", "3.0kHz",
                        ]
                        .iter()
                        .map(|s| (*s).to_string())
                        .collect(),
                        crate::model::ParamUnit::AmpOdsMode => [
                            "Clean", "OD",
                        ]
                        .iter()
                        .map(|s| (*s).to_string())
                        .collect(),
                        crate::model::ParamUnit::AmpDomChan => [
                            "Norm", "TopBst",
                        ]
                        .iter()
                        .map(|s| (*s).to_string())
                        .collect(),
                        crate::model::ParamUnit::AmpTweedIn => [
                            "Bright", "Norm",
                        ]
                        .iter()
                        .map(|s| (*s).to_string())
                        .collect(),
                        crate::model::ParamUnit::AmpTweedRect => [
                            "Tube", "Diode",
                        ]
                        .iter()
                        .map(|s| (*s).to_string())
                        .collect(),
                        _ => Vec::new(),
                    }
                };
                let seg_font = egui::FontId::proportional(12.0);
                let labels_fit_seg = !owned_labels.is_empty()
                    && (2..=4).contains(&owned_labels.len())
                    && {
                        let est_w: f32 = owned_labels
                            .iter()
                            .map(|lbl| {
                                ui.painter()
                                    .layout_no_wrap(lbl.clone(), seg_font.clone(), pal.text)
                                    .size()
                                    .x
                                    + 18.0
                            })
                            .sum();
                        est_w <= inner_w
                    };
                if labels_fit_seg {
                    let (lo, _) = safe_param_bounds(param.low, param.high);
                    let step = if param.step.is_finite() { param.step.max(0.001) } else { 1.0 };
                    let mut cur_idx =
                        ((*value - lo) / step).round().max(0.0) as usize;
                    cur_idx = cur_idx.min(owned_labels.len() - 1);
                    let items: Vec<(usize, &str)> = owned_labels
                        .iter()
                        .enumerate()
                        .map(|(i, s)| (i, s.as_str()))
                        .collect();
                    ui.add_space(16.0);
                    if segmented_control(
                        ui,
                        ("param_seg", param.index, &param.name),
                        &mut cur_idx,
                        &items,
                        pal.accent,
                        pal,
                        true,
                    ) {
                        *value = lo + (cur_idx as f32) * step;
                        changed = true;
                    }
                    ui.add_space(16.0);
                } else if !owned_labels.is_empty() {
                    let (lo, _) = safe_param_bounds(param.low, param.high);
                    let step = if param.step.is_finite() { param.step.max(0.001) } else { 1.0 };
                    let idx = (((*value - lo) / step).round().max(0.0) as usize)
                        .min(owned_labels.len() - 1);
                    let cur_lbl = owned_labels.get(idx).map(|s| s.as_str()).unwrap_or("?");
                    ui.add_space(24.0);
                    egui::ComboBox::from_id_salt(("param_lbl", param.index, &param.name))
                        .selected_text(cur_lbl)
                        .width((inner_w - 4.0).max(112.0))
                        .show_ui(ui, |ui| {
                            for (i, lbl) in owned_labels.iter().enumerate() {
                                let v = lo + (i as f32) * step;
                                if ui.selectable_label(i == idx, lbl).clicked() {
                                    *value = v;
                                    changed = true;
                                }
                            }
                        });
                    ui.add_space(10.0);
                } else if is_bool_switch {
                    let mut on = *value >= 0.5;
                    ui.add_space(16.0);
                    if segmented_control(
                        ui,
                        ("param_bool", param.index, &param.name),
                        &mut on,
                        &[(false, "Off"), (true, "On")],
                        pal.accent,
                        pal,
                        true,
                    ) {
                        *value = if on { 1.0 } else { 0.0 };
                        changed = true;
                    }
                    ui.add_space(16.0);
                } else {
                    changed |= rotary_knob(ui, param, value, pal.accent, pal, fine_step_mode);
                }
            });
        });

    changed
}

fn widget_committed(resp: &egui::Response) -> bool {
    resp.drag_stopped() || (resp.changed() && !resp.dragged())
}

fn safe_param_bounds(low: f32, high: f32) -> (f32, f32) {
    let lo = if low.is_finite() { low } else { 0.0 };
    let hi = if high.is_finite() { high } else { 1.0 };
    if lo <= hi { (lo, hi) } else { (hi, lo) }
}

fn snap_knob_param(param: &ParamDef, next: f32, fine_step_mode: bool) -> f32 {
    let (lo, hi) = safe_param_bounds(param.low, param.high);
    if (hi - lo).abs() < 1e-6 || !next.is_finite() {
        return lo;
    }
    let desc = opengp150_core::BlockParamDesc {
        param_idx: param.index,
        name: "",
        min: lo,
        max: hi,
        step: if param.step.is_finite() { param.step.max(0.0) } else { 0.0 },
        default: if param.default.is_finite() { param.default.clamp(lo, hi) } else { lo },
        unit: param.unit,
        taper: param.taper,
    };
    let step = if fine_step_mode {
        opengp150_core::fine_param_step(&desc)
    } else if matches!(
        param.unit,
        crate::model::ParamUnit::Decimal1
            | crate::model::ParamUnit::Q
            | crate::model::ParamUnit::Ratio
    ) {
        desc.step.max(0.1)
    } else if matches!(
        param.unit,
        crate::model::ParamUnit::Plain
            | crate::model::ParamUnit::Percent
            | crate::model::ParamUnit::Db
            | crate::model::ParamUnit::Dbu
    ) {
        1.0
    } else {
        desc.step.max(1.0)
    };
    let snapped = if param.taper == crate::model::ParamTaper::Linear && step > 0.0 {
        lo + ((next - lo) / step).round() * step
    } else if param.unit == crate::model::ParamUnit::Ms && next >= 100.0 {
        (next / 5.0).round() * 5.0
    } else if param.unit == crate::model::ParamUnit::Hz && next >= 1000.0 {
        (next / 50.0).round() * 50.0
    } else if param.unit == crate::model::ParamUnit::Hz && next >= 100.0 {
        (next / 5.0).round() * 5.0
    } else if param.unit == crate::model::ParamUnit::Q
        || (param.unit == crate::model::ParamUnit::Hz && hi <= 25.0)
    {
        (next * 20.0).round() / 20.0
    } else if step > 0.0 {
        (next / step).round() * step
    } else {
        next
    };
    if snapped.is_finite() {
        snapped.clamp(lo, hi)
    } else {
        lo
    }
}

/// Accumulates continuous normalized knob drag delta across high-Hz mouse frames (supports vertical + horizontal drag).
pub fn accumulate_knob_drag_norm(cur_norm: f32, drag_delta: Vec2, fine: bool) -> f32 {
    let base = if cur_norm.is_finite() { cur_norm.clamp(0.0, 1.0) } else { 0.0 };
    let dx = if drag_delta.x.is_finite() { drag_delta.x } else { 0.0 };
    let dy = if drag_delta.y.is_finite() { drag_delta.y } else { 0.0 };
    let sens = if fine { 520.0 } else { 150.0 };
    let delta = (-dy + dx * 0.45) / sens;
    let next = base + delta;
    if next.is_finite() { next.clamp(0.0, 1.0) } else { base }
}

/// Parses typed knob input (including optional unit suffixes like `dB`, `k`/`kHz`, `s`, `ms`, `%`, `:1`) and clamps to `[low, high]`.
pub fn parse_knob_input(text: &str, low: f32, high: f32, unit: ParamUnit) -> Option<f32> {
    let (lo, hi) = safe_param_bounds(low, high);
    let mut s = text.trim().to_ascii_lowercase();
    if s.is_empty() {
        return None;
    }
    let mut mult = 1.0_f32;
    if let Some(rest) = s.strip_suffix(":1") {
        s = rest.trim().to_string();
    } else if let Some(rest) = s.strip_suffix("dbu") {
        s = rest.trim().to_string();
    } else if let Some(rest) = s.strip_suffix("db") {
        s = rest.trim().to_string();
    } else if let Some(rest) = s.strip_suffix("khz") {
        s = rest.trim().to_string();
        mult = 1000.0;
    } else if let Some(rest) = s.strip_suffix("hz") {
        s = rest.trim().to_string();
    } else if let Some(rest) = s.strip_suffix("ms") {
        s = rest.trim().to_string();
    } else if let Some(rest) = s.strip_suffix('%') {
        s = rest.trim().to_string();
    } else if let Some(rest) = s.strip_suffix('k') {
        s = rest.trim().to_string();
        mult = 1000.0;
    } else if let Some(rest) = s.strip_suffix('s') {
        s = rest.trim().to_string();
        if unit == ParamUnit::Ms {
            mult = 1000.0;
        }
    }
    let parsed: f32 = s.parse().ok()?;
    let scaled = parsed * mult;
    if !scaled.is_finite() {
        return None;
    }
    Some(scaled.clamp(lo, hi))
}

fn format_knob_edit_seed(value: f32) -> String {
    if !value.is_finite() {
        return "0".to_string();
    }
    if (value - value.round()).abs() < 1e-4 {
        let r = value.round();
        let r = if r == 0.0 { 0.0 } else { r };
        format!("{r:.0}")
    } else {
        format!("{value:.2}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string()
    }
}

fn rotary_knob(
    ui: &mut Ui,
    param: &ParamDef,
    value: &mut f32,
    accent: Color32,
    pal: Palette,
    fine_step_mode: bool,
) -> bool {
    let size = Vec2::new(56.0, 56.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let mut committed = false;

    let (lo, hi) = safe_param_bounds(param.low, param.high);
    let safe_default = if param.default.is_finite() { param.default.clamp(lo, hi) } else { lo };
    if !value.is_finite() {
        *value = safe_default;
    } else {
        *value = (*value).clamp(lo, hi);
    }
    let has_span = (hi - lo).abs() >= 1e-6;
    let desc = opengp150_core::BlockParamDesc {
        param_idx: param.index,
        name: "",
        min: lo,
        max: hi,
        step: if param.step.is_finite() { param.step.max(0.0) } else { 0.0 },
        default: safe_default,
        unit: param.unit,
        taper: param.taper,
    };

    let drag_id = resp.id.with("drag_norm");
    let scroll_id = resp.id.with("scroll_acc");
    let edit_id = resp.id.with("edit_buf");
    let edit_init_id = resp.id.with("edit_init");
    let text_edit_id = resp.id.with("text_input");

    if has_span && resp.drag_started() {
        let seed_n = opengp150_core::param_to_norm(&desc, *value);
        ui.data_mut(|d| d.insert_temp(drag_id, seed_n));
    }
    if has_span && resp.dragged() {
        let fine = ui.input(|i| i.modifiers.shift);
        let cur_n = ui
            .data(|d| d.get_temp::<f32>(drag_id))
            .unwrap_or_else(|| opengp150_core::param_to_norm(&desc, *value));
        let next_n = accumulate_knob_drag_norm(cur_n, resp.drag_delta(), fine);
        ui.data_mut(|d| d.insert_temp(drag_id, next_n));
        let next = opengp150_core::norm_to_param(&desc, next_n);
        let stepped = snap_knob_param(param, next, fine_step_mode || fine);
        if (stepped - *value).abs() > 1e-6 {
            *value = stepped;
        }
    }
    if resp.drag_stopped() {
        ui.data_mut(|d| d.remove::<f32>(drag_id));
        if has_span {
            committed = true;
        }
    }

    let is_editing_text = ui.data(|d| d.get_temp::<String>(edit_id).is_some());
    if resp.hovered() && !is_editing_text {
        let (raw_y, smooth_y, shift) =
            ui.input(|i| (i.raw_scroll_delta.y, i.smooth_scroll_delta.y, i.modifiers.shift));
        let scroll_y = if raw_y.abs() > 0.01 { raw_y } else { smooth_y };
        if scroll_y.abs() > 0.1 {
            let mut acc = ui.data(|d| d.get_temp::<f32>(scroll_id)).unwrap_or(0.0);
            acc += scroll_y;
            let mut steps = (acc / 12.0).trunc() as i32;
            if steps == 0 && raw_y.abs() >= 1.0 && acc.abs() >= 1.0 {
                steps = if raw_y > 0.0 { 1 } else { -1 };
                acc = 0.0;
            } else {
                acc -= (steps as f32) * 12.0;
            }
            ui.data_mut(|d| d.insert_temp(scroll_id, acc));
            if steps != 0 {
                let fine = fine_step_mode || shift;
                let dir: i8 = if steps > 0 { 1 } else { -1 };
                let mut cur = *value;
                for _ in 0..steps.abs().min(8) {
                    cur = opengp150_core::step_param_value_with_mode(&desc, cur, dir, fine);
                }
                if (cur - *value).abs() > 1e-6 {
                    *value = cur;
                    committed = true;
                }
            }
            ui.ctx().input_mut(|i| {
                i.smooth_scroll_delta.y = 0.0;
                i.raw_scroll_delta.y = 0.0;
            });
        }
    } else if !resp.hovered() {
        ui.data_mut(|d| d.remove::<f32>(scroll_id));
    }

    let reset_clicked = resp.double_clicked()
        || resp.secondary_clicked()
        || (resp.clicked() && ui.input(|i| i.modifiers.alt || i.modifiers.command));
    if reset_clicked {
        *value = safe_default;
        ui.data_mut(|d| d.remove::<String>(edit_id));
        committed = true;
    }

    if resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    } else if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }

    let norm = if has_span {
        let n = opengp150_core::param_to_norm(&desc, *value);
        if n.is_finite() { n.clamp(0.0, 1.0) } else { 0.0 }
    } else {
        0.0
    };
    let anim_id = resp.id.with("knob_anim");
    let display_norm = if resp.dragged() {
        // CRITICAL: read `ui.input(...)` OUTSIDE `data_mut(...)` to avoid non-reentrant RwLock self-deadlock!
        let now_time = ui.input(|i| i.time);
        ui.ctx().data_mut(|d| {
            d.insert_temp(anim_id, (norm, norm, now_time));
        });
        norm
    } else {
        animate_eased_f32(ui.ctx(), anim_id, norm, UI_TRANSITION_SECS)
    };

    let painter = ui.painter();
    let center = rect.center();
    let radius = 21.5_f32;
    let active_ring = resp.hovered() || resp.dragged() || is_editing_text;
    let track_thickness = 4.0_f32;
    let arc_thickness = if active_ring { 4.4_f32 } else { 4.0_f32 };

    // Subtle matte circular center disc (zero inner square, zero double-ring outline)
    let disc_col = if resp.dragged() || is_editing_text {
        pal.card_alt
    } else if resp.hovered() {
        pal.card
    } else {
        pal.canvas
    };
    let disc_radius = radius - 5.0;
    painter.circle_filled(center, disc_radius, disc_col);

    // 270° anti-aliased track (7:30 -> 4:30) with circular rounded caps
    let start_ang = 0.75 * PI;
    let total_sweep = 1.5 * PI;
    let track_col = if active_ring {
        pal.wire.linear_multiply(0.70)
    } else {
        pal.border.linear_multiply(0.82)
    };
    draw_arc_rounded(
        painter,
        center,
        radius,
        start_ang,
        start_ang + total_sweep,
        track_thickness,
        track_col,
    );

    // Single deliberate accent progress arc (contrast-only focus: full accent when active, slightly muted at rest)
    let arc_col = if active_ring {
        accent
    } else {
        accent.linear_multiply(0.82)
    };
    if display_norm > 0.004 {
        draw_arc_rounded(
            painter,
            center,
            radius,
            start_ang,
            start_ang + total_sweep * display_norm,
            arc_thickness,
            arc_col,
        );
    }

    // Minimal anti-aliased radial indicator dot matching arc angle (replaces jagged stick needle)
    let ang = start_ang + total_sweep * display_norm;
    let dot_r = disc_radius - 5.2;
    let dot_pos = Pos2::new(center.x + ang.cos() * dot_r, center.y + ang.sin() * dot_r);
    let dot_col = if active_ring { pal.text } else { pal.muted.lerp_to_gamma(pal.text, 0.55) };
    painter.circle_filled(dot_pos, if active_ring { 2.7 } else { 2.2 }, dot_col);

    if let Some(mut buf) = ui.data(|d| d.get_temp::<String>(edit_id)) {
        let needs_init = ui.data(|d| d.get_temp::<bool>(edit_init_id)).unwrap_or(false);
        let mut out = egui::TextEdit::singleline(&mut buf)
            .id(text_edit_id)
            .desired_width(64.0)
            .horizontal_align(egui::Align::Center)
            .font(egui::FontId::monospace(12.5))
            .show(ui);
        if needs_init {
            out.response.request_focus();
            let char_len = buf.chars().count();
            out.state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(char_len),
            )));
            out.state.store(ui.ctx(), out.response.id);
            ui.data_mut(|d| d.remove::<bool>(edit_init_id));
        }
        let enter_pressed = out.response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let esc_pressed = ui.input(|i| i.key_pressed(egui::Key::Escape));
        if esc_pressed {
            ui.data_mut(|d| d.remove::<String>(edit_id));
        } else if enter_pressed || (!needs_init && out.response.lost_focus()) {
            if let Some(parsed) = parse_knob_input(&buf, param.low, param.high, param.unit) {
                let stepped = snap_knob_param(param, parsed, true);
                if (stepped - *value).abs() > 1e-6 {
                    *value = stepped;
                    committed = true;
                }
            }
            ui.data_mut(|d| d.remove::<String>(edit_id));
        } else {
            ui.data_mut(|d| d.insert_temp(edit_id, buf));
        }
    } else {
        // Tier 1 type hierarchy: crisp tabular monospace value readout (no heavy nested border box)
        let mut fmt_buf = [0u8; 16];
        let n = opengp150_core::format_param_value(&desc, *value, 0, &mut fmt_buf);
        let val_txt = std::str::from_utf8(&fmt_buf[..n]).unwrap_or("");
        let (val_rect, val_resp) = ui.allocate_exact_size(Vec2::new(68.0, 18.0), Sense::click());
        let val_col = if active_ring || val_resp.hovered() {
            pal.text
        } else {
            pal.muted.lerp_to_gamma(pal.text, 0.78)
        };
        ui.painter().text(
            val_rect.center(),
            Align2::CENTER_CENTER,
            val_txt,
            egui::FontId::new(13.0, egui::FontFamily::Name("Inter-Medium".into())),
            val_col,
        );
        if val_resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
            ui.painter().line_segment(
                [
                    Pos2::new(val_rect.left() + 12.0, val_rect.bottom() - 1.0),
                    Pos2::new(val_rect.right() - 12.0, val_rect.bottom() - 1.0),
                ],
                Stroke::new(1.0_f32, accent.linear_multiply(0.8)),
            );
        }
        if val_resp.clicked() {
            ui.data_mut(|d| {
                d.insert_temp(edit_id, format_knob_edit_seed(*value));
                d.insert_temp(edit_init_id, true);
            });
        }
        val_resp.on_hover_text("Click to type value");
    }

    resp.on_hover_text(
        "Drag (up/down or left/right): adjust  |  Shift: fine  |  Wheel: step\nDouble-click / Right-click / Alt+click: reset  |  Click value: type exact",
    );
    committed
}

/// Default eased UI transition duration (`180 ms`, within the `140–220 ms` studio range).
pub const UI_TRANSITION_SECS: f32 = 0.18;

/// Exact CSS `cubic-bezier(0.22, 1.0, 0.36, 1.0)` easing curve solved with Newton-Raphson.
/// Maps normalized progress `t in [0.0, 1.0]` -> smooth fast-out, gentle-settle response.
pub fn ease_out_cubic_bezier(t: f32) -> f32 {
    if !t.is_finite() {
        return 1.0;
    }
    let target_x = t.clamp(0.0, 1.0);
    if target_x <= 0.0 {
        return 0.0;
    }
    if target_x >= 1.0 {
        return 1.0;
    }
    const P1X: f32 = 0.22;
    const P1Y: f32 = 1.00;
    const P2X: f32 = 0.36;
    const P2Y: f32 = 1.00;

    let sample_x = |u: f32| -> f32 {
        let inv = 1.0 - u;
        3.0 * inv * inv * u * P1X + 3.0 * inv * u * u * P2X + u * u * u
    };
    let sample_dx = |u: f32| -> f32 {
        let inv = 1.0 - u;
        3.0 * inv * inv * P1X + 6.0 * inv * u * (P2X - P1X) + 3.0 * u * u * (1.0 - P2X)
    };
    let sample_y = |u: f32| -> f32 {
        let inv = 1.0 - u;
        3.0 * inv * inv * u * P1Y + 3.0 * inv * u * u * P2Y + u * u * u
    };

    let mut u = target_x;
    for _ in 0..6 {
        let err = sample_x(u) - target_x;
        let dx = sample_dx(u);
        if err.abs() < 1e-5 || dx.abs() < 1e-5 {
            break;
        }
        u = (u - err / dx).clamp(0.0, 1.0);
    }
    sample_y(u).clamp(0.0, 1.0)
}

/// Respects reduced-motion preference (`OPENGP150_REDUCED_MOTION=1` or `animation_time <= 0`).
pub fn ui_motion_enabled(ctx: &egui::Context) -> bool {
    if let Ok(v) = std::env::var("OPENGP150_REDUCED_MOTION") {
        let low = v.trim().to_ascii_lowercase();
        if matches!(low.as_str(), "1" | "true" | "yes" | "on") {
            return false;
        }
    }
    ctx.style().animation_time > 0.0
}

fn animate_eased_f32(ctx: &egui::Context, id: egui::Id, target: f32, duration_sec: f32) -> f32 {
    if !ui_motion_enabled(ctx) || duration_sec <= 0.0 {
        ctx.data_mut(|d| d.insert_temp(id, (target, target, 0.0_f64)));
        return target;
    }
    let now = ctx.input(|i| i.time);
    let stored = ctx.data(|d| d.get_temp::<(f32, f32, f64)>(id));
    let (start_val, goal_val, start_time) = match stored {
        Some((sv, gv, st)) if (gv - target).abs() < 1e-4 => (sv, gv, st),
        Some((sv, gv, st)) => {
            let p = ((now - st) as f32 / duration_sec).clamp(0.0, 1.0);
            let cur = sv + (gv - sv) * ease_out_cubic_bezier(p);
            ctx.data_mut(|d| d.insert_temp(id, (cur, target, now)));
            ctx.request_repaint();
            return cur;
        }
        None => {
            ctx.data_mut(|d| d.insert_temp(id, (target, target, now)));
            return target;
        }
    };
    let elapsed = (now - start_time) as f32;
    if elapsed >= duration_sec || (goal_val - start_val).abs() < 1e-4 {
        return goal_val;
    }
    let eased = ease_out_cubic_bezier(elapsed / duration_sec);
    ctx.request_repaint();
    start_val + (goal_val - start_val) * eased
}

/// Connected segmented control with hairline dividers and an eased sliding active pill.
fn segmented_control<T: Copy + PartialEq>(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    value: &mut T,
    items: &[(T, &str)],
    accent: Color32,
    pal: Palette,
    compact: bool,
) -> bool {
    if items.is_empty() {
        return false;
    }
    let font = egui::FontId::proportional(12.0);
    let pad_x = if compact { 9.0_f32 } else { 12.0_f32 };
    let height = if compact { 24.0_f32 } else { 28.0_f32 };
    let mut widths: Vec<f32> = Vec::with_capacity(items.len());
    let mut total_w = 0.0_f32;
    for &(_, lbl) in items {
        let galley = ui.painter().layout_no_wrap(lbl.to_string(), font.clone(), pal.text);
        let w = (galley.size().x + pad_x * 2.0).max(if compact { 30.0 } else { 40.0 });
        widths.push(w);
        total_w += w;
    }

    let id = ui.make_persistent_id(id_salt);
    let (outer_rect, _) = ui.allocate_exact_size(Vec2::new(total_w, height), Sense::hover());
    let p = ui.painter_at(outer_rect);

    // Outer connected track
    let radius = CornerRadius::same(6);
    p.rect_filled(outer_rect, radius, pal.canvas);
    p.rect_stroke(
        outer_rect,
        radius,
        Stroke::new(1.0_f32, pal.border),
        egui::StrokeKind::Inside,
    );

    let sel_idx = items.iter().position(|(v, _)| v == value).unwrap_or(0);
    let mut seg_xs = Vec::with_capacity(items.len());
    let mut cursor_x = outer_rect.left();
    for &w in &widths {
        seg_xs.push((cursor_x, w));
        cursor_x += w;
    }
    let (tgt_x, tgt_w) = seg_xs[sel_idx];
    let anim_x = animate_eased_f32(
        ui.ctx(),
        id.with("seg_x"),
        tgt_x - outer_rect.left(),
        UI_TRANSITION_SECS,
    );
    let anim_w = animate_eased_f32(ui.ctx(), id.with("seg_w"), tgt_w, UI_TRANSITION_SECS);

    // Hairline dividers between unselected segments
    for i in 1..items.len() {
        if i == sel_idx || i == sel_idx + 1 {
            continue;
        }
        let x = seg_xs[i].0;
        p.line_segment(
            [
                Pos2::new(x, outer_rect.top() + 5.0),
                Pos2::new(x, outer_rect.bottom() - 5.0),
            ],
            Stroke::new(1.0_f32, pal.border.linear_multiply(0.65)),
        );
    }

    // Eased sliding active pill inside the connected track
    let pill_rect = Rect::from_min_size(
        Pos2::new(outer_rect.left() + anim_x + 2.0, outer_rect.top() + 2.0),
        Vec2::new((anim_w - 4.0).max(6.0), (height - 4.0).max(8.0)),
    );
    p.rect_filled(pill_rect, CornerRadius::same(4), accent);

    let mut changed = false;
    for (i, &(val, lbl)) in items.iter().enumerate() {
        let (sx, sw) = seg_xs[i];
        let seg_rect = Rect::from_min_size(Pos2::new(sx, outer_rect.top()), Vec2::new(sw, height));
        let resp = ui.interact(seg_rect, id.with(("seg_item", i)), Sense::click());
        let is_sel = i == sel_idx;
        if resp.hovered() && !is_sel {
            p.rect_filled(
                seg_rect.shrink(2.0),
                CornerRadius::same(4),
                pal.card_alt.linear_multiply(0.55),
            );
        }
        let txt_col = if is_sel {
            wcag_contrast_fg(accent)
        } else if resp.hovered() {
            pal.text
        } else {
            pal.muted
        };
        p.text(
            seg_rect.center(),
            Align2::CENTER_CENTER,
            lbl,
            font.clone(),
            txt_col,
        );
        if resp.clicked() && *value != val {
            *value = val;
            changed = true;
        }
    }
    changed
}

/// Smooth anti-aliased circular arc with rounded end caps.
fn draw_arc_rounded(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    start_angle: f32,
    end_angle: f32,
    thickness: f32,
    color: Color32,
) {
    let sweep = end_angle - start_angle;
    if sweep.abs() < 1e-4 {
        return;
    }
    let steps = ((sweep.abs() / (1.5 * PI)) * 48.0).round().clamp(6.0, 56.0) as usize;
    let pts: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let t = (i as f32) / (steps as f32);
            let a = start_angle + sweep * t;
            Pos2::new(center.x + a.cos() * radius, center.y + a.sin() * radius)
        })
        .collect();
    painter.add(egui::Shape::line(pts, Stroke::new(thickness, color)));
    let cap_r = thickness * 0.5;
    let p0 = Pos2::new(center.x + start_angle.cos() * radius, center.y + start_angle.sin() * radius);
    let p1 = Pos2::new(center.x + end_angle.cos() * radius, center.y + end_angle.sin() * radius);
    painter.circle_filled(p0, cap_r, color);
    painter.circle_filled(p1, cap_r, color);
}

fn find_stock_firmware_path() -> Option<PathBuf> {
    let candidates = [
        "GP-150 Firmware V1.1.1/GP-150 Firmware V1.1.1.bin",
        "GP-150 Firmware V1.1.1.bin",
        "Contents/Resources/GP-150 Firmware V1.1.1.bin",
    ];
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        for anc in cwd.ancestors().take(6) {
            roots.push(anc.to_path_buf());
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        for anc in exe.ancestors().take(6) {
            roots.push(anc.to_path_buf());
        }
    }
    for root in roots {
        for rel in &candidates {
            let path = root.join(rel);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

/// Self-contained geometric UI vector icons rendered via `egui::Painter` so icons NEVER
/// render as missing-glyph tofu boxes (`□`) on macOS, Windows, or Linux regardless of OS fonts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UiIcon {
    Sidebar,
    Save,
    Undo,
    Redo,
    StarFilled,
    StarOutline,
    Dot,
}

fn draw_ui_icon(painter: &egui::Painter, rect: Rect, icon: UiIcon, color: Color32) {
    let c = rect.center();
    let s = rect.width().min(rect.height()) * 0.42;
    let stroke = Stroke::new(1.6_f32, color);
    match icon {
        UiIcon::Sidebar => {
            for dy in [-0.62_f32, 0.0, 0.62] {
                let y = c.y + dy * s;
                painter.line_segment(
                    [Pos2::new(c.x - s, y), Pos2::new(c.x + s, y)],
                    stroke,
                );
            }
        }
        UiIcon::Save => {
            let r = Rect::from_center_size(c, Vec2::splat(s * 1.9));
            painter.rect_stroke(r, 1.5, stroke, egui::StrokeKind::Inside);
            let top = Rect::from_min_max(
                Pos2::new(r.left() + r.width() * 0.22, r.top() + 1.5),
                Pos2::new(r.right() - r.width() * 0.22, r.top() + r.height() * 0.42),
            );
            painter.rect_filled(top, 0.5, color);
            let bot = Rect::from_min_max(
                Pos2::new(r.left() + r.width() * 0.20, r.top() + r.height() * 0.58),
                Pos2::new(r.right() - r.width() * 0.20, r.bottom() - 1.5),
            );
            painter.rect_stroke(bot, 0.5, Stroke::new(1.1_f32, color), egui::StrokeKind::Inside);
        }
        UiIcon::Undo => {
            let tip = Pos2::new(c.x - s * 0.85, c.y - s * 0.15);
            painter.line_segment([tip, Pos2::new(tip.x + s * 0.52, tip.y - s * 0.48)], stroke);
            painter.line_segment([tip, Pos2::new(tip.x + s * 0.52, tip.y + s * 0.48)], stroke);
            painter.add(egui::Shape::line(
                vec![
                    Pos2::new(tip.x + s * 0.15, tip.y),
                    Pos2::new(c.x + s * 0.45, tip.y),
                    Pos2::new(c.x + s * 0.80, c.y + s * 0.25),
                    Pos2::new(c.x + s * 0.45, c.y + s * 0.72),
                    Pos2::new(c.x - s * 0.20, c.y + s * 0.72),
                ],
                stroke,
            ));
        }
        UiIcon::Redo => {
            let tip = Pos2::new(c.x + s * 0.85, c.y - s * 0.15);
            painter.line_segment([tip, Pos2::new(tip.x - s * 0.52, tip.y - s * 0.48)], stroke);
            painter.line_segment([tip, Pos2::new(tip.x - s * 0.52, tip.y + s * 0.48)], stroke);
            painter.add(egui::Shape::line(
                vec![
                    Pos2::new(tip.x - s * 0.15, tip.y),
                    Pos2::new(c.x - s * 0.45, tip.y),
                    Pos2::new(c.x - s * 0.80, c.y + s * 0.25),
                    Pos2::new(c.x - s * 0.45, c.y + s * 0.72),
                    Pos2::new(c.x + s * 0.20, c.y + s * 0.72),
                ],
                stroke,
            ));
        }
        UiIcon::StarFilled | UiIcon::StarOutline => {
            let mut pts = Vec::with_capacity(10);
            for i in 0..10 {
                let ang = -std::f32::consts::FRAC_PI_2 + (i as f32) * std::f32::consts::PI / 5.0;
                let r = if i % 2 == 0 { s } else { s * 0.44 };
                pts.push(Pos2::new(c.x + r * ang.cos(), c.y + r * ang.sin()));
            }
            if matches!(icon, UiIcon::StarFilled) {
                painter.add(egui::Shape::convex_polygon(pts.clone(), color, Stroke::NONE));
            }
            painter.add(egui::Shape::closed_line(pts, Stroke::new(1.2_f32, color)));
        }
        UiIcon::Dot => {
            painter.circle_filled(c, (s * 0.75).max(3.0), color);
        }
    }
}

fn icon_button(
    ui: &mut Ui,
    icon: UiIcon,
    size: Vec2,
    fg: Color32,
    bg: Color32,
    enabled: bool,
    tooltip: &str,
) -> egui::Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
        let fill = if !enabled {
            bg.gamma_multiply(0.6)
        } else if resp.hovered() {
            bg.gamma_multiply(1.35)
        } else {
            bg
        };
        ui.painter().rect_filled(rect, 5.0, fill);
        ui.painter().rect_stroke(
            rect,
            5.0,
            Stroke::new(1.0_f32, if resp.hovered() && enabled { fg } else { fg.gamma_multiply(0.28) }),
            egui::StrokeKind::Inside,
        );
    draw_ui_icon(ui.painter(), rect.shrink(4.0), icon, if enabled { fg } else { fg.gamma_multiply(0.45) });
    resp.on_hover_text(tooltip)
}

fn icon_text_button(
    ui: &mut Ui,
    icon: UiIcon,
    label: &str,
    fg: Color32,
    bg: Color32,
    tooltip: &str,
) -> egui::Response {
    let text_w = (label.len() as f32 * 7.2).max(30.0);
    let size = Vec2::new(22.0 + text_w + 10.0, 24.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let fill = if resp.hovered() {
        bg.gamma_multiply(1.35)
    } else {
        bg
    };
    ui.painter().rect_filled(rect, 5.0, fill);
    ui.painter().rect_stroke(
        rect,
        5.0,
        Stroke::new(1.0_f32, if resp.hovered() { fg } else { fg.gamma_multiply(0.28) }),
        egui::StrokeKind::Inside,
    );
    let icon_rect = Rect::from_min_size(Pos2::new(rect.left() + 4.0, rect.top() + 4.0), Vec2::splat(16.0));
    draw_ui_icon(ui.painter(), icon_rect, icon, fg);
    ui.painter().text(
        Pos2::new(icon_rect.right() + 5.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(12.5),
        fg,
    );
    resp.on_hover_text(tooltip)
}

/// Adds an `egui::Slider` that resets cleanly to `default_val` when double-clicked or Alt/Right-clicked.
fn resettable_slider(
    ui: &mut Ui,
    val: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    default_val: f32,
    suffix: &str,
) -> egui::Response {
    let lo = *range.start();
    let hi = *range.end();
    let mut resp = ui
        .add(egui::Slider::new(val, range).suffix(suffix))
        .on_hover_text(format!("Double-click to reset to default ({default_val:.1}{suffix})"));
    if resp.double_clicked() || resp.secondary_clicked() {
        *val = default_val.clamp(lo, hi);
        resp.mark_changed();
    }
    resp
}

/// Clamps persistent UI zoom scale cleanly to `[0.80, 1.50]`.
pub fn clamp_ui_scale(scale: f32) -> f32 {
    if scale.is_finite() {
        scale.clamp(0.80, 1.50)
    } else {
        1.0
    }
}

fn ui_prefs_json_path() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            return Some(PathBuf::from(local).join("OpenGP150").join("ui_prefs.json"));
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(home) = std::env::var("HOME") {
            return Some(PathBuf::from(home).join(".config").join("opengp150").join("ui_prefs.json"));
        }
    }
    None
}

fn ui_prefs_path() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            return Some(PathBuf::from(local).join("OpenGP150").join("ui_prefs.txt"));
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(home) = std::env::var("HOME") {
            return Some(PathBuf::from(home).join(".config").join("opengp150").join("ui_prefs.txt"));
        }
    }
    None
}

fn load_desktop_prefs() -> DesktopPrefs {
    if let Some(json_path) = ui_prefs_json_path()
        && json_path.exists()
    {
        return DesktopPrefs::load_from_path(&json_path);
    }
    // Seamless migration from legacy 2-line ui_prefs.txt
    let mut prefs = DesktopPrefs::default();
    if let Some(txt_path) = ui_prefs_path()
        && let Ok(txt) = std::fs::read_to_string(txt_path)
    {
        if let Some(sc) = txt.lines().next().and_then(|l| l.trim().parse::<f32>().ok()) {
            prefs.ui_scale = clamp_ui_scale(sc);
        }
        for line in txt.lines() {
            if let Some(val) = line.strip_prefix("theme=") {
                prefs.theme = ThemeKind::from_id(val).id().to_string();
            }
        }
    }
    prefs.sanitized()
}

fn save_desktop_prefs(prefs: &DesktopPrefs) {
    if let Some(json_path) = ui_prefs_json_path() {
        let _ = prefs.save_to_path(&json_path);
    }
}

/// Installs the bundled SIL OFL 1.1 **Inter** font family (`Regular`, `Medium`, `SemiBold`)
/// into `egui` with crisp proportional UI typography (keeping monospace strictly for `.amp` netlist / code).
pub fn configure_studio_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "Inter-Regular".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
            "../assets/fonts/Inter-Regular.ttf"
        ))),
    );
    fonts.font_data.insert(
        "Inter-Medium".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
            "../assets/fonts/Inter-Medium.ttf"
        ))),
    );
    fonts.font_data.insert(
        "Inter-SemiBold".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
            "../assets/fonts/Inter-SemiBold.ttf"
        ))),
    );
    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .insert(0, "Inter-Regular".to_owned());
    fonts
        .families
        .entry(egui::FontFamily::Name("Inter-Medium".into()))
        .or_default()
        .push("Inter-Medium".to_owned());
    fonts
        .families
        .entry(egui::FontFamily::Name("Inter-SemiBold".into()))
        .or_default()
        .push("Inter-SemiBold".to_owned());
    ctx.set_fonts(fonts);
}

fn load_app_icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(&include_bytes!("../assets/icon-window-256.png")[..])
        .expect("embedded OpenGP150 icon-window-256.png must be valid PNG")
}

#[cfg(target_os = "windows")]
/// Builds eframe wgpu options whose adapter selector prefers a real GPU but falls back to a
/// software rasterizer (WARP on Windows, llvmpipe/lavapipe on Linux) when no hardware adapter
/// can drive the surface. This lets the Suite start on VMs, headless boxes and machines that
/// only expose the Microsoft Basic Display Adapter, where wgpu's default adapter request fails
/// with "no adapter found".
fn wgpu_options_with_software_fallback() -> eframe::egui_wgpu::WgpuConfiguration {
    use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup};
    use std::sync::Arc;

    let mut cfg = WgpuConfiguration::default();
    let mut setup = match WgpuSetup::default() {
        WgpuSetup::CreateNew(c) => c,
        _ => return cfg,
    };
    setup.native_adapter_selector = Some(Arc::new(|adapters, surface| {
        let compatible = |a: &eframe::wgpu::Adapter| {
            surface.is_none_or(|s| a.is_surface_supported(s))
        };
        let score = |a: &eframe::wgpu::Adapter| -> u8 {
            match a.get_info().device_type {
                eframe::wgpu::DeviceType::DiscreteGpu => 4,
                eframe::wgpu::DeviceType::IntegratedGpu => 3,
                eframe::wgpu::DeviceType::VirtualGpu => 2,
                eframe::wgpu::DeviceType::Cpu => 1,
                eframe::wgpu::DeviceType::Other => 0,
            }
        };
        let mut pick: Option<&eframe::wgpu::Adapter> = None;
        for a in adapters.iter().filter(|a| compatible(a)) {
            if pick.is_none_or(|p| score(a) > score(p)) {
                pick = Some(a);
            }
        }
        pick.cloned().ok_or_else(|| {
            let names: Vec<String> = adapters
                .iter()
                .map(|a| a.get_info().name.clone())
                .collect();
            format!(
                "no surface-compatible wgpu adapter found ({} adapters enumerated: {})",
                adapters.len(),
                names.join(", ")
            )
        })
    }));
    cfg.wgpu_setup = WgpuSetup::CreateNew(setup);
    cfg
}

/// Launches the desktop OpenGP150 Suite GUI window.
///
/// On Windows, defaults to DirectX 12 (`Renderer::Wgpu`) for universal compatibility across
/// laptops and VMs lacking OpenGL ICD drivers, with automatic fallback to `Renderer::Glow`.
pub fn launch_suite_gui() -> Result<(), String> {
    crate::ble::reset_shutdown();
    let title = format!(
        "OpenGP150 Suite v{} — Custom GP-150 Controller (GPL-3.0)",
        opengp150_core::FW_VERSION_STR
    );
    let make_opts = || eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1120.0, 720.0])
            .with_min_inner_size([860.0, 600.0])
            .with_icon(load_app_icon())
            .with_title(title.clone()),
        ..Default::default()
    };

    #[cfg(target_os = "windows")]
    {
        let forced = std::env::var("OPENGP150_RENDERER").ok();
        let use_glow = matches!(forced.as_deref(), Some("glow") | Some("gl") | Some("opengl"));
        let mut opts = make_opts();
        if use_glow {
            opts.renderer = eframe::Renderer::Glow;
        } else {
            opts.renderer = eframe::Renderer::Wgpu;
            opts.wgpu_options = wgpu_options_with_software_fallback();
        }
        return eframe::run_native(
            "OpenGP150",
            opts,
            Box::new(|cc| {
                configure_studio_fonts(&cc.egui_ctx);
                Ok(Box::new(OpenGp150App::default()))
            }),
        )
        .map_err(|e| {
            if use_glow {
                format!("OpenGL (glow) renderer failed: {e}")
            } else {
                format!("WGPU_INIT_FAILED: {e}")
            }
        });
    }

    #[cfg(not(target_os = "windows"))]
    eframe::run_native(
        "OpenGP150",
        make_opts(),
        Box::new(|cc| {
            configure_studio_fonts(&cc.egui_ctx);
            Ok(Box::new(OpenGp150App::default()))
        }),
    )
    .map_err(|e| e.to_string())
}

/// Launches the desktop OpenGP150 Suite in automated QA screenshot capture mode,
/// saving baseline/after PNGs across viewports and themes to `out_dir` then exiting cleanly.
pub fn launch_suite_gui_with_qa_shots(out_dir: &str) -> Result<(), String> {
    crate::ble::reset_shutdown();
    let out = PathBuf::from(out_dir);
    let opts = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([800.0, 560.0])
            .with_title("OpenGP150 QA Capture"),
        ..Default::default()
    };
    eframe::run_native(
        "OpenGP150 QA Capture",
        opts,
        Box::new(move |cc| {
            configure_studio_fonts(&cc.egui_ctx);
            let mut app = OpenGp150App::default();
            app.ota_startup_checked = true;
            app.sidebar_auto_checked = true;
            app.qa_shots = Some(DesktopQaShotRunner::new(out));
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| e.to_string())
}

fn ctx_open_url(ui: &Ui, url: &str) {
    ui.ctx().open_url(egui::OpenUrl::new_tab(url));
}

#[allow(clippy::too_many_arguments)]
fn emit_slot_param_rows(
    ui: &mut Ui,
    params: &[&ParamDef],
    cols: usize,
    card_w: f32,
    grid_avail_w: f32,
    card_row_h: f32,
    slot_idx: usize,
    cat: usize,
    model_idx: usize,
    slot_col: Color32,
    pal: Palette,
    fine_step: bool,
    show_all_learn: bool,
    midi_learn: &MidiLearnState,
    cc_maps: &[MidiCcParamMap],
    cab_names: &[String],
    nam_names: &[String],
    ampmix_models: &[String],
    mod_params: &mut [f32; opengp150_core::MAX_SLOT_PARAMS],
    any_param_changed: &mut bool,
    live_drag_updates: &mut Vec<(u8, f32)>,
    pending_updates: &mut Vec<(u8, f32)>,
    learn_req: &mut Option<u8>,
) {
    for row in params.chunks(cols) {
        let (row_rect, _) = ui.allocate_exact_size(
            Vec2::new(grid_avail_w, card_row_h),
            Sense::hover(),
        );
        let cell_rects = compute_param_row_rects(row_rect, row.len(), cols, card_w, 8.0);
        for (p, cell_rect) in row.iter().zip(cell_rects.iter()) {
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(*cell_rect)
                    .layout(egui::Layout::top_down(egui::Align::Center)),
                |ui| {
                    let idx = p.index as usize;
                    if idx >= opengp150_core::MAX_SLOT_PARAMS {
                        return;
                    }
                    let mut dyn_param: Option<ParamDef> = None;
                    if matches!(p.unit, ParamUnit::SlotIndex | ParamUnit::AmpMixModel) {
                        let mut dp = (*p).clone();
                        dp.labels = match p.unit {
                            ParamUnit::SlotIndex if cat == 6 => cab_names.to_vec(),
                            ParamUnit::SlotIndex => nam_names.to_vec(),
                            ParamUnit::AmpMixModel => ampmix_models.to_vec(),
                            _ => dp.labels,
                        };
                        dyn_param = Some(dp);
                    }
                    let p_eff = dyn_param.as_ref().unwrap_or(p);
                    let prev_val = mod_params[idx];
                    let is_learning = matches!(
                        midi_learn,
                        MidiLearnState::ArmedParam { block_slot, param_idx, .. }
                        if *block_slot == slot_idx as u8 && *param_idx == p.index
                    );
                    let bound_cc = cc_maps
                        .iter()
                        .find(|m| {
                            m.enabled && m.block_slot == slot_idx as u8 && m.param_idx == p.index
                        })
                        .map(|m| m.cc_num);
                    let cab_ir_val = mod_params[opengp150_core::CAB_IR_SLOT_PARAM_IDX];
                    let nam_pwr_val = mod_params[opengp150_core::NAM_PWR_AMP_PARAM_IDX];
                    let disabled_for_ir = opengp150_core::is_cab_param_disabled_for_ir(
                        cat, p.index, cab_ir_val,
                    );
                    let disabled_for_nam_pwr = opengp150_core::is_nam_power_param_disabled(
                        cat, p.index, nam_pwr_val,
                    );
                    let param_disabled = disabled_for_ir || disabled_for_nam_pwr;
                    ui.add_enabled_ui(!param_disabled, |ui| {
                        ui.allocate_ui_with_layout(
                            Vec2::new(card_w, 0.0),
                            egui::Layout::top_down(egui::Align::Center),
                            |ui| {
                                let val_ref = &mut mod_params[idx];
                                let committed = render_param_control(
                                    ui,
                                    p_eff,
                                    val_ref,
                                    slot_col,
                                    pal,
                                    card_w,
                                    fine_step,
                                );
                                if disabled_for_ir {
                                    ui.label(RichText::new("N/A (User IR)").size(9.5).color(pal.muted));
                                } else if disabled_for_nam_pwr {
                                    ui.label(RichText::new("N/A (Power Off)").size(9.5).color(pal.muted));
                                }
                                let new_val = *val_ref;
                                if !param_disabled && (new_val - prev_val).abs() > 1e-4 {
                                    *any_param_changed = true;
                                    if cat == 8 && model_idx == 7 && idx == 2 {
                                        let m = (new_val.clamp(0.0, 15.0) + 0.5) as usize;
                                        let auto_mix = if m >= 10 { 50.0 } else { 100.0 };
                                        mod_params[0] = auto_mix;
                                        pending_updates.push((0, auto_mix));
                                    }
                                    if !committed {
                                        live_drag_updates.push((p.index, new_val));
                                    }
                                }
                                if !param_disabled && committed {
                                    pending_updates.push((p.index, new_val));
                                }
                                if show_all_learn || is_learning || bound_cc.is_some() {
                                    let lrn_lbl = if is_learning {
                                        "Learning...".to_string()
                                    } else if let Some(cc) = bound_cc {
                                        format!("CC #{cc}")
                                    } else {
                                        "MIDI Learn".to_string()
                                    };
                                    let lrn_bg = if is_learning {
                                        pal.warn
                                    } else if bound_cc.is_some() {
                                        mix_color32(pal.card, pal.accent, 0.22)
                                    } else {
                                        Color32::TRANSPARENT
                                    };
                                    let lrn_fg = if is_learning {
                                        wcag_contrast_fg(pal.warn)
                                    } else if bound_cc.is_some() {
                                        wcag_contrast_fg(lrn_bg)
                                    } else {
                                        pal.muted
                                    };
                                    let lrn_btn = egui::Button::new(RichText::new(lrn_lbl).size(12.0).color(lrn_fg))
                                        .fill(lrn_bg)
                                        .frame(is_learning || bound_cc.is_some())
                                        .corner_radius(CornerRadius::same(4));
                                    if ui.add_sized([card_w, 20.0], lrn_btn).clicked() {
                                        *learn_req = Some(p.index);
                                    }
                                }
                            },
                        );
                    });
                },
            );
        }
        ui.add_space(8.0);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_cab_dual_mic_panel(
    ui: &mut Ui,
    mod_params: &mut [f32; opengp150_core::MAX_SLOT_PARAMS],
    active_amp: Option<(
        opengp150_core::whitebox::BuiltinAmpId,
        opengp150_core::whitebox::ReactiveCabLoad,
    )>,
    cab_mic_tab: &mut u8,
    cab_drag_mic: &mut Option<u8>,
    pal: Palette,
    slot_col: Color32,
    any_param_changed: &mut bool,
    live_drag_updates: &mut Vec<(u8, f32)>,
    pending_updates: &mut Vec<(u8, f32)>,
) {
    use opengp150_core::cab_sim::{CabMicModel, DualMicCabConfig, WhiteboxCabId, eval_dual_mic_cab_mag_db};

    let cab_raw = if mod_params[6].is_finite() { (mod_params[6].max(0.0) + 0.5) as u8 } else { 0 };
    let mic_a = CabMicModel::from_u8(if mod_params[7].is_finite() { (mod_params[7].max(0.0) + 0.5) as u8 } else { 0 });
    let mic_b = CabMicModel::from_u8(if mod_params[10].is_finite() { (mod_params[10].max(0.0) + 0.5) as u8 } else { 1 });
    let flags = if mod_params[13].is_finite() { (mod_params[13].clamp(0.0, 7.0) + 0.5) as u8 } else { 0 };
    let vol_a = mod_params[4].clamp(0.0, 100.0);
    let vol_b = mod_params[5].clamp(0.0, 100.0);
    let pos_a = mod_params[8].clamp(0.0, 100.0);
    let dst_a = mod_params[9].clamp(0.0, 100.0);
    let pos_b = mod_params[11].clamp(0.0, 100.0);
    let dst_b = mod_params[12].clamp(0.0, 100.0);
    let resolved_cab = WhiteboxCabId::from_u8(cab_raw).resolve(active_amp);

    let cfg = DualMicCabConfig {
        cab: resolved_cab,
        mic_a,
        vol_a: vol_a * 0.01,
        pos_a: pos_a * 0.01,
        dist_a: dst_a * 0.01,
        off_axis_a: (flags & 1) != 0,
        mic_b,
        vol_b: vol_b * 0.01,
        pos_b: pos_b * 0.01,
        dist_b: dst_b * 0.01,
        off_axis_b: (flags & 2) != 0,
        phase_b_inv: (flags & 4) != 0,
    };
    let lo_hz = mod_params[1].clamp(20.0, 2000.0);
    let hi_hz = mod_params[2].clamp(2000.0, 20000.0);

    ui.horizontal(|ui| {
        // 1) Interactive Dual-Mic Speaker Cone (168x168)
        let (cone_rect, cone_resp) = ui.allocate_exact_size(Vec2::splat(168.0), Sense::click_and_drag());
        let p = ui.painter_at(cone_rect);
        p.rect_filled(cone_rect, 8.0, pal.canvas);
        p.rect_stroke(cone_rect, 8.0, Stroke::new(1.0_f32, pal.border), egui::StrokeKind::Inside);
        let c = cone_rect.center();
        let r_cone = 68.0_f32;
        p.circle_stroke(c, r_cone, Stroke::new(2.0_f32, pal.muted.gamma_multiply(0.55)));
        p.circle_stroke(c, r_cone * 0.66, Stroke::new(1.0_f32, pal.border));
        p.circle_filled(c, r_cone * 0.24, pal.border.gamma_multiply(0.5));
        p.line_segment([Pos2::new(c.x - r_cone, c.y), Pos2::new(c.x + r_cone, c.y)], Stroke::new(1.0_f32, pal.border));
        p.line_segment([Pos2::new(c.x, c.y - r_cone), Pos2::new(c.x, c.y + r_cone)], Stroke::new(1.0_f32, pal.border));

        let reticle_pos = |is_a: bool, pos_pct: f32, dst_pct: f32| -> Pos2 {
            let x_off = (pos_pct * 0.01) * (r_cone - 6.0);
            let y_off = ((dst_pct - 50.0) * 0.01) * (r_cone * 0.9);
            if is_a {
                Pos2::new(c.x + x_off, c.y - y_off)
            } else {
                Pos2::new(c.x - x_off, c.y + y_off)
            }
        };
        let pa = reticle_pos(true, pos_a, dst_a);
        let pb = reticle_pos(false, pos_b, dst_b);

        if cone_resp.drag_started() || cone_resp.clicked() {
            if let Some(ptr) = cone_resp.interact_pointer_pos() {
                *cab_drag_mic = Some(if ptr.distance(pa) <= ptr.distance(pb) { 0 } else { 1 });
            }
        }
        if cone_resp.dragged() || cone_resp.clicked() {
            if let Some(ptr) = cone_resp.interact_pointer_pos() {
                let target = cab_drag_mic.unwrap_or(0);
                *cab_mic_tab = target;
                let (new_pos, new_dst) = if target == 0 {
                    (
                        (((ptr.x - c.x) / (r_cone - 6.0)) * 100.0).clamp(0.0, 100.0),
                        (50.0 - ((ptr.y - c.y) / (r_cone * 0.9)) * 100.0).clamp(0.0, 100.0),
                    )
                } else {
                    (
                        (((c.x - ptr.x) / (r_cone - 6.0)) * 100.0).clamp(0.0, 100.0),
                        (50.0 + ((ptr.y - c.y) / (r_cone * 0.9)) * 100.0).clamp(0.0, 100.0),
                    )
                };
                let (pi_p, pi_d) = if target == 0 { (8u8, 9u8) } else { (11u8, 12u8) };
                mod_params[pi_p as usize] = (new_pos * 10.0).round() * 0.1;
                mod_params[pi_d as usize] = (new_dst * 10.0).round() * 0.1;
                *any_param_changed = true;
                if cone_resp.dragged() {
                    live_drag_updates.push((pi_p, mod_params[pi_p as usize]));
                    live_drag_updates.push((pi_d, mod_params[pi_d as usize]));
                } else {
                    pending_updates.push((pi_p, mod_params[pi_p as usize]));
                    pending_updates.push((pi_d, mod_params[pi_d as usize]));
                }
            }
        }
        if cone_resp.drag_stopped() {
            if let Some(target) = cab_drag_mic.take() {
                let (pi_p, pi_d) = if target == 0 { (8u8, 9u8) } else { (11u8, 12u8) };
                pending_updates.push((pi_p, mod_params[pi_p as usize]));
                pending_updates.push((pi_d, mod_params[pi_d as usize]));
            }
        }

        let draw_reticle = |pt: Pos2, col: Color32, muted: bool, tag: &str| {
            let draw_col = if muted { pal.muted.gamma_multiply(0.45) } else { col };
            p.circle_filled(pt, 10.0, draw_col.gamma_multiply(0.22));
            p.circle_stroke(pt, 10.0, Stroke::new(1.8_f32, draw_col));
            p.circle_filled(pt, 3.0, draw_col);
            p.text(
                Pos2::new(pt.x, pt.y - 16.0),
                Align2::CENTER_CENTER,
                tag,
                egui::FontId::monospace(10.0),
                draw_col,
            );
        };
        draw_reticle(pa, pal.accent, vol_a <= 0.1, &format!("A·{}", mic_a.num_tag()));
        draw_reticle(pb, pal.warn, vol_b <= 0.1, &format!("B·{}", mic_b.num_tag()));

        // 2) Live Dual-Mic + Composite Frequency Response Curve (`20 Hz - 20 kHz`)
        let curve_w = (ui.available_width() - 4.0).max(220.0);
        let (curve_rect, _) = ui.allocate_exact_size(Vec2::new(curve_w, 168.0), Sense::hover());
        let cp = ui.painter_at(curve_rect);
        cp.rect_filled(curve_rect, 8.0, pal.canvas);
        cp.rect_stroke(curve_rect, 8.0, Stroke::new(1.0_f32, pal.border), egui::StrokeKind::Inside);
        let pad_x = 12.0;
        let pad_y = 18.0;
        let inner = curve_rect.shrink2(Vec2::new(pad_x, pad_y));
        let zero_y = inner.center().y - (6.0 / 24.0) * inner.height(); // plot [-24..+12 dB]
        let db_to_y = |db: f32| -> f32 {
            let t = ((db.clamp(-24.0, 12.0) + 24.0) / 36.0).clamp(0.0, 1.0);
            inner.bottom() - t * inner.height()
        };
        let z_y = db_to_y(0.0);
        cp.line_segment([Pos2::new(inner.left(), z_y), Pos2::new(inner.right(), z_y)], Stroke::new(1.0_f32, pal.border));
        let _ = zero_y;
        cp.text(
            Pos2::new(inner.left() + 2.0, curve_rect.top() + 8.0),
            Align2::LEFT_CENTER,
            format!("CAB RESPONSE · {} ({} + {})", resolved_cab.label(), mic_a.label(), mic_b.label()),
            egui::FontId::proportional(10.0),
            slot_col,
        );

        let n_pts = 72usize;
        let mut pts_sum = Vec::with_capacity(n_pts);
        let mut pts_a = Vec::with_capacity(n_pts);
        let mut pts_b = Vec::with_capacity(n_pts);
        for i in 0..n_pts {
            let t = i as f32 / (n_pts - 1) as f32;
            let hz = 20.0 * 1000.0_f32.powf(t);
            let (db_sum, db_a, db_b) = eval_dual_mic_cab_mag_db(&cfg, lo_hz, hi_hz, hz, 48_000.0);
            let x = inner.left() + t * inner.width();
            pts_sum.push(Pos2::new(x, db_to_y(db_sum)));
            pts_a.push(Pos2::new(x, db_to_y(db_a)));
            pts_b.push(Pos2::new(x, db_to_y(db_b)));
        }
        if vol_a > 0.1 {
            cp.add(egui::Shape::line(pts_a, Stroke::new(1.2_f32, pal.accent.gamma_multiply(0.60))));
        }
        if vol_b > 0.1 {
            cp.add(egui::Shape::line(pts_b, Stroke::new(1.2_f32, pal.warn.gamma_multiply(0.60))));
        }
        cp.add(egui::Shape::line(pts_sum, Stroke::new(2.2_f32, pal.text)));
    });

    ui.add_space(8.0);
    // 3) Dual-Mic Mixer Strip (Vol A, Vol B, Mute/Solo, Room Mix) + Sub-Tab Inspector Header
    ui.horizontal_wrapped(|ui| {
        for (idx_m, v_pi, other_pi, tag, mic_lbl, col) in [
            (0usize, 4usize, 5usize, "MIC A", mic_a.label(), pal.accent),
            (1usize, 5usize, 4usize, "MIC B", mic_b.label(), pal.warn),
        ] {
            let cur_v = mod_params[v_pi].clamp(0.0, 100.0);
            let mut v = cur_v;
            Frame::new()
                .fill(pal.card)
                .corner_radius(CornerRadius::same(6))
                .stroke(Stroke::new(1.0_f32, if cur_v <= 0.1 { pal.border } else { col.gamma_multiply(0.6) }))
                .inner_margin(Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let tab_act = *cab_mic_tab as usize == idx_m;
                        if ui.add(
                            egui::Button::new(RichText::new(format!("{tag} · {mic_lbl}")).small().strong().color(if tab_act { pal.canvas } else { col }))
                                .fill(if tab_act { col } else { pal.card_alt }),
                        ).clicked() {
                            *cab_mic_tab = idx_m as u8;
                        }
                        let resp = ui.add(
                            egui::Slider::new(&mut v, 0.0..=100.0)
                                .step_by(0.1)
                                .suffix("%")
                                .show_value(true),
                        );
                        if (v - cur_v).abs() > 1e-4 {
                            mod_params[v_pi] = v;
                            *any_param_changed = true;
                            if resp.dragged() {
                                live_drag_updates.push((v_pi as u8, v));
                            } else {
                                pending_updates.push((v_pi as u8, v));
                            }
                        }
                        if resp.drag_stopped() {
                            pending_updates.push((v_pi as u8, mod_params[v_pi]));
                        }
                        let muted = mod_params[v_pi] <= 0.1;
                        if ui.add(egui::Button::new(RichText::new("M").small()).fill(if muted { pal.danger } else { pal.card_alt })).clicked() {
                            let nv = if muted { if idx_m == 0 { 80.0 } else { 50.0 } } else { 0.0 };
                            mod_params[v_pi] = nv;
                            *any_param_changed = true;
                            pending_updates.push((v_pi as u8, nv));
                        }
                        if ui.add(egui::Button::new(RichText::new("S").small()).fill(pal.card_alt)).clicked() {
                            if mod_params[v_pi] <= 0.1 {
                                let nv = if idx_m == 0 { 80.0 } else { 50.0 };
                                mod_params[v_pi] = nv;
                                pending_updates.push((v_pi as u8, nv));
                            }
                            mod_params[other_pi] = 0.0;
                            *any_param_changed = true;
                            pending_updates.push((other_pi as u8, 0.0));
                        }
                    });
                });
        }
        // Room Mix slider
        let prev_rm = mod_params[14].clamp(0.0, 100.0);
        let mut rm = prev_rm;
        Frame::new()
            .fill(pal.card)
            .corner_radius(CornerRadius::same(6))
            .stroke(Stroke::new(1.0_f32, pal.border))
            .inner_margin(Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Room Mix").small().strong().color(pal.muted));
                    let resp = ui.add(egui::Slider::new(&mut rm, 0.0..=100.0).step_by(1.0).suffix("%"));
                    if (rm - prev_rm).abs() > 1e-4 {
                        mod_params[14] = rm;
                        *any_param_changed = true;
                        if resp.dragged() {
                            live_drag_updates.push((14, rm));
                        } else {
                            pending_updates.push((14, rm));
                        }
                    }
                    if resp.drag_stopped() {
                        pending_updates.push((14, mod_params[14]));
                    }
                });
            });
    });

    ui.add_space(6.0);
    // 4) Unified Mic A / Mic B Axis & Phase B segmented controls (zero neon clash)
    ui.horizontal_wrapped(|ui| {
        let mut a_axis = (flags & 1) != 0;
        ui.label(RichText::new("Mic A axis").size(12.0).color(pal.muted));
        if segmented_control(
            ui,
            "cab_mic_a_axis",
            &mut a_axis,
            &[(false, "0° On-Axis"), (true, "45° Off-Axis")],
            pal.accent,
            pal,
            true,
        ) {
            let nf = if a_axis { flags | 1 } else { flags & !1 };
            mod_params[13] = nf as f32;
            *any_param_changed = true;
            pending_updates.push((13, nf as f32));
        }
        ui.add_space(12.0);
        let mut b_axis = (flags & 2) != 0;
        ui.label(RichText::new("Mic B axis").size(12.0).color(pal.muted));
        if segmented_control(
            ui,
            "cab_mic_b_axis",
            &mut b_axis,
            &[(false, "0° On-Axis"), (true, "45° Off-Axis")],
            pal.accent,
            pal,
            true,
        ) {
            let nf = if b_axis { flags | 2 } else { flags & !2 };
            mod_params[13] = nf as f32;
            *any_param_changed = true;
            pending_updates.push((13, nf as f32));
        }
        ui.add_space(12.0);
        let mut ph_b = (flags & 4) != 0;
        ui.label(RichText::new("Mic B phase").size(12.0).color(pal.muted));
        if segmented_control(
            ui,
            "cab_mic_b_phase",
            &mut ph_b,
            &[(false, "0° Normal"), (true, "180° Invert")],
            pal.accent,
            pal,
            true,
        ) {
            let nf = if ph_b { flags | 4 } else { flags & !4 };
            mod_params[13] = nf as f32;
            *any_param_changed = true;
            pending_updates.push((13, nf as f32));
        }
    });
}

pub const LCD_MAKER_TEMPLATE_LABELS: [&str; opengp150_core::CUSTOM_LCD_TEMPLATE_COUNT] =
    opengp150_core::CUSTOM_LCD_TEMPLATE_NAMES;

/// Serializes a multi-screen `CustomLcdLayout` (`OGL2`) to portable JSON for Import/Export.
pub fn export_custom_lcd_json(layout: &CustomLcdLayout) -> String {
    let banner = String::from_utf8_lossy(&layout.custom_banner)
        .trim_end_matches('\0')
        .to_string();
    let count = (layout.widget_count as usize).min(opengp150_core::CUSTOM_LCD_MAX_WIDGETS);
    let widgets: Vec<serde_json::Value> = layout.widgets[..count]
        .iter()
        .map(|w| {
            serde_json::json!({
                "kind": w.kind,
                "x": w.x,
                "y": w.y,
                "w": w.w,
                "h": w.h,
                "arg0": w.arg0,
                "arg1": w.arg1,
                "arg2": w.arg2,
                "z_order": w.z_order,
            })
        })
        .collect();
    serde_json::to_string_pretty(&serde_json::json!({
        "format": "opengp150-custom-lcd-v2",
        "screen_id": layout.screen_id,
        "flags": layout.flags,
        "bg_rgb565": layout.bg_rgb565,
        "accent_rgb565": layout.accent_rgb565,
        "knob_targets": layout.knob_targets,
        "banner": banner,
        "widgets": widgets,
    }))
    .unwrap_or_default()
}

/// Parses a `CustomLcdLayout` (`OGL2`) JSON string exported by Desktop/Android Custom LCD GUI Maker.
pub fn import_custom_lcd_json(json: &str) -> Result<CustomLcdLayout, String> {
    let v: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("invalid Custom LCD JSON: {e}"))?;
    let screen_id = v
        .get("screen_id")
        .and_then(|x| x.as_u64())
        .unwrap_or(0)
        .min((opengp150_core::CUSTOM_LCD_SCREEN_COUNT - 1) as u64) as u8;
    let mut layout = CustomLcdLayout::default_for_screen(screen_id);
    if let Some(flags) = v.get("flags").and_then(|x| x.as_u64()) {
        layout.flags = flags as u8;
    }
    if let Some(bg) = v.get("bg_rgb565").and_then(|x| x.as_u64()) {
        layout.bg_rgb565 = bg as u16;
    }
    if let Some(acc) = v.get("accent_rgb565").and_then(|x| x.as_u64()) {
        layout.accent_rgb565 = acc as u16;
    }
    if let Some(knobs) = v.get("knob_targets").and_then(|x| x.as_array()) {
        for (i, item) in knobs.iter().take(3).enumerate() {
            if let Some(k) = item.as_u64() {
                layout.knob_targets[i] = k as u8;
            }
        }
    }
    if let Some(banner) = v.get("banner").and_then(|x| x.as_str()) {
        let mut buf = [0u8; 16];
        let bytes = banner.as_bytes();
        let n = bytes.len().min(16);
        buf[..n].copy_from_slice(&bytes[..n]);
        layout.custom_banner = buf;
    }
    if let Some(arr) = v.get("widgets").and_then(|x| x.as_array()) {
        layout.widgets = [LcdWidget::empty(); opengp150_core::CUSTOM_LCD_MAX_WIDGETS];
        let count = arr.len().min(opengp150_core::CUSTOM_LCD_MAX_WIDGETS);
        for (i, item) in arr.iter().take(count).enumerate() {
            let kind_u8 = item.get("kind").and_then(|x| x.as_u64()).unwrap_or(0) as u8;
            let kind = LcdWidgetKind::from_u8(kind_u8).unwrap_or(LcdWidgetKind::CustomText);
            let x = item.get("x").and_then(|x| x.as_u64()).unwrap_or(0).min(319) as u16;
            let y = item.get("y").and_then(|x| x.as_u64()).unwrap_or(0).min(239) as u16;
            let w = item.get("w").and_then(|x| x.as_u64()).unwrap_or(80).clamp(4, 320) as u16;
            let h = item.get("h").and_then(|x| x.as_u64()).unwrap_or(24).clamp(4, 240) as u16;
            let arg0 = item.get("arg0").and_then(|x| x.as_u64()).unwrap_or(0) as u8;
            let arg1 = item.get("arg1").and_then(|x| x.as_u64()).unwrap_or(0x80) as u8;
            let arg2 = item.get("arg2").and_then(|x| x.as_u64()).unwrap_or(0) as u8;
            let z_order = item.get("z_order").and_then(|x| x.as_u64()).unwrap_or(i as u64) as u8;
            layout.widgets[i] = LcdWidget::new(kind, x, y, w, h, arg0, arg1).with_ext(arg2, z_order);
        }
        layout.widget_count = count as u8;
    }
    Ok(layout)
}

/// Computes clamped `(default_size, max_size)` for the Custom LCD GUI Maker window so its
/// title bar, close button, 320×240 preview pane, and right inspector always fit inside the
/// active viewport with zero overflow.
pub fn compute_lcd_maker_window_size(viewport: Vec2) -> (Vec2, Vec2) {
    let max_w = (viewport.x - 32.0).max(560.0);
    let max_h = (viewport.y - 48.0).max(420.0);
    let def_w = 920.0_f32.min(max_w);
    let def_h = 620.0_f32.min(max_h);
    (Vec2::new(def_w, def_h), Vec2::new(max_w, max_h))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParamPickerTarget {
    HomeKnob(usize),
    FssdKnob(usize),
    CustomKnob(usize),
    WidgetSingleParam(usize),
}

struct UiLcdPreviewSink {
    pixels: Vec<u16>,
}

impl UiLcdPreviewSink {
    fn new() -> Self {
        Self { pixels: vec![0u16; (opengp150_core::lcd_ui::LCD_WIDTH as usize) * (opengp150_core::lcd_ui::LCD_HEIGHT as usize)] }
    }

    fn to_color_image(&self) -> egui::ColorImage {
        let w = opengp150_core::lcd_ui::LCD_WIDTH as usize;
        let h = opengp150_core::lcd_ui::LCD_HEIGHT as usize;
        let mut rgba = vec![255u8; w * h * 4];
        for (i, &px) in self.pixels.iter().enumerate() {
            let r = (((px >> 11) & 0x1F) * 255 / 31) as u8;
            let g = (((px >> 5) & 0x3F) * 255 / 63) as u8;
            let b = ((px & 0x1F) * 255 / 31) as u8;
            rgba[i * 4] = r;
            rgba[i * 4 + 1] = g;
            rgba[i * 4 + 2] = b;
            rgba[i * 4 + 3] = 255;
        }
        egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba)
    }
}

impl opengp150_core::lcd_ui::LcdSink for UiLcdPreviewSink {
    fn fill_solid(&mut self, x0: u16, y0: u16, x1: u16, y1: u16, color: u16) {
        let w = opengp150_core::lcd_ui::LCD_WIDTH as usize;
        let h = opengp150_core::lcd_ui::LCD_HEIGHT as usize;
        let max_x = (x1 as usize).min(w - 1);
        let max_y = (y1 as usize).min(h - 1);
        let min_x = (x0 as usize).min(max_x);
        let min_y = (y0 as usize).min(max_y);
        for y in min_y..=max_y {
            let row = y * w;
            for x in min_x..=max_x {
                self.pixels[row + x] = color;
            }
        }
    }
}

impl OpenGp150App {
    fn format_slot_param_val(&self, slot: usize, param_idx: usize) -> (String, String) {
        let m = &self.preset.modules[slot.min(11)];
        let short = SLOT_SHORT_NAMES[slot.min(11)];
        if opengp150_core::is_effect_empty(m.effect_id) {
            return (format!("{short}: Empty"), "--".to_string());
        }
        let cat = effect_category_from_id(m.effect_id, slot);
        let descs = opengp150_core::effect_param_descs(m.effect_id, cat);
        if let Some(d) = descs.get(param_idx) {
            let raw = m.params.get(d.param_idx as usize).copied().unwrap_or(d.default);
            let val_s = match d.unit {
                ParamUnit::Percent | ParamUnit::Db | ParamUnit::Ms | ParamUnit::Hz => {
                    format!("{raw:.0}")
                }
                _ => format!("{raw:.1}"),
            };
            let cat_short = CATEGORY_SHORT_NAMES.get(cat).copied().unwrap_or(short);
            (format!("{cat_short}: {}", d.name), val_s)
        } else {
            (format!("{short}: P{}", param_idx + 1), "--".to_string())
        }
    }

    fn resolve_qk_display(&self, id: u8) -> (String, String) {
        if let Some((slot, pi)) = qk_decode_slot_param(id) {
            return self.format_slot_param_val(slot, pi);
        }
        match id {
            opengp150_core::QK_PVOL => ("Preset Vol".to_string(), format!("{}%", self.global.output_vol)),
            opengp150_core::QK_BPM => ("Global BPM".to_string(), format!("{}", self.drum.bpm)),
            opengp150_core::QK_INPUT_DB => ("Input Trim".to_string(), format!("{:+} dB", self.global.input_level_db)),
            opengp150_core::QK_GAIN => {
                if let Some((s, _)) = self.preset.modules.iter().enumerate().find(|(si, m)| {
                    !opengp150_core::is_effect_empty(m.effect_id)
                        && matches!(effect_category_from_id(m.effect_id, *si), 3 | 4 | 2)
                }) {
                    let (nm, v) = self.format_slot_param_val(s, 0);
                    (format!("Gain ({nm})"), v)
                } else {
                    ("Gain (In dB)".to_string(), format!("{:+} dB", self.global.input_level_db))
                }
            }
            14..=19 => {
                let pi = (id - 14) as usize;
                let s = self.selected_slot_idx.min(11);
                let (nm, v) = self.format_slot_param_val(s, pi);
                (format!("Selected: {}", nm.split(": ").nth(1).unwrap_or(&nm)), v)
            }
            _ => {
                let idx = (id as usize).min(opengp150_core::QUICK_KNOB_NAMES.len() - 1);
                (opengp150_core::QUICK_KNOB_NAMES[idx].to_string(), "Live".to_string())
            }
        }
    }

    fn apply_param_picker_selection(&mut self, target: ParamPickerTarget, id: u8) {
        match target {
            ParamPickerTarget::HomeKnob(i) => {
                self.global.home_quick_knobs[i.min(2)] = id;
                self.sync_global();
            }
            ParamPickerTarget::FssdKnob(i) => {
                self.global.fssd_quick_knobs[i.min(2)] = id;
                self.sync_global();
            }
            ParamPickerTarget::CustomKnob(i) => {
                let sid = self
                    .custom_lcd_active_screen
                    .min(opengp150_core::CUSTOM_LCD_SCREEN_COUNT - 1);
                self.custom_lcd_screens[sid].knob_targets[i.min(2)] = id;
            }
            ParamPickerTarget::WidgetSingleParam(wi) => {
                let sid = self
                    .custom_lcd_active_screen
                    .min(opengp150_core::CUSTOM_LCD_SCREEN_COUNT - 1);
                let layout = &mut self.custom_lcd_screens[sid];
                if wi < (layout.widget_count as usize).min(opengp150_core::CUSTOM_LCD_MAX_WIDGETS) {
                    layout.widgets[wi].arg0 = id;
                }
            }
        }
    }

    fn render_param_picker_window(&mut self, ctx: &egui::Context, pal: Palette) {
        let tgt_id = egui::Id::new("opengp150_param_picker_target");
        let search_id = egui::Id::new("opengp150_param_picker_search");
        let Some(target) = ctx.data(|d| d.get_temp::<Option<ParamPickerTarget>>(tgt_id).flatten()) else {
            return;
        };
        let mut search = ctx.data(|d| d.get_temp::<String>(search_id).unwrap_or_default());
        let mut open = true;
        let mut chosen: Option<u8> = None;

        egui::Window::new("Select Parameter")
            .open(&mut open)
            .resizable(true)
            .default_width(420.0)
            .default_height(460.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Filter:").small().color(pal.muted));
                    ui.add(egui::TextEdit::singleline(&mut search).desired_width(240.0).hint_text("Type name (Gain, Mix, BPM, ...)") );
                    if !search.is_empty() && ui.small_button("Clear").clicked() {
                        search.clear();
                    }
                });
                ui.separator();
                let q = search.trim().to_ascii_lowercase();
                let matches = |s: &str| q.is_empty() || s.to_ascii_lowercase().contains(&q);

                egui::ScrollArea::vertical().id_salt("param_picker_scroll").show(ui, |ui| {
                    // 1) Global
                    Self::global_sub_header(ui, "GLOBAL", pal);
                    ui.horizontal_wrapped(|ui| {
                        for id in 0..=13u8 {
                            let (nm, v) = self.resolve_qk_display(id);
                            if !matches(&nm) {
                                continue;
                            }
                            if ui.selectable_label(false, format!("{nm} ({v})")).clicked() {
                                chosen = Some(id);
                            }
                        }
                    });

                    // 2) Follow Selected Block
                    Self::global_sub_header(ui, "FOLLOW SELECTED BLOCK", pal);
                    ui.horizontal_wrapped(|ui| {
                        for id in 14..=19u8 {
                            let (nm, v) = self.resolve_qk_display(id);
                            if !matches(&nm) {
                                continue;
                            }
                            if ui.selectable_label(false, format!("{nm} ({v})")).clicked() {
                                chosen = Some(id);
                            }
                        }
                    });

                    // 3) Specific Block in Current Rig (Slots 1-12)
                    Self::global_sub_header(ui, "SPECIFIC BLOCK IN CURRENT RIG (SLOTS 1–12)", pal);
                    for s in 0..12usize {
                        let m = &self.preset.modules[s];
                        if opengp150_core::is_effect_empty(m.effect_id) {
                            continue;
                        }
                        let cat = effect_category_from_id(m.effect_id, s);
                        let cat_short = CATEGORY_SHORT_NAMES.get(cat).copied().unwrap_or("BLK");
                        let descs = opengp150_core::effect_param_descs(m.effect_id, cat);
                        let items: Vec<(u8, String)> = descs
                            .iter()
                            .enumerate()
                            .take(opengp150_core::MAX_SLOT_PARAMS)
                            .filter_map(|(pi, d)| {
                                if d.unit == ParamUnit::ModelIndex {
                                    return None;
                                }
                                let (nm, v) = self.format_slot_param_val(s, pi);
                                let full = format!("S{} {nm} ({v})", s + 1);
                                matches(&full).then_some((qk_encode_slot_param(s, pi), full))
                            })
                            .collect();
                        if items.is_empty() {
                            continue;
                        }
                        ui.label(
                            RichText::new(format!("Slot {} · {cat_short}", s + 1))
                                .small()
                                .strong()
                                .color(pal.accent),
                        );
                        ui.horizontal_wrapped(|ui| {
                            for (id, label) in items {
                                if ui.small_button(label).clicked() {
                                    chosen = Some(id);
                                }
                            }
                        });
                    }
                });
            });

        if let Some(id) = chosen {
            self.apply_param_picker_selection(target, id);
            open = false;
        }
        ctx.data_mut(|d| {
            d.insert_temp(search_id, search);
            d.insert_temp(tgt_id, if open { Some(target) } else { None });
        });
    }

    fn render_custom_lcd_preview_texture(&mut self, ctx: &egui::Context) -> egui::TextureHandle {
        let sid = self
            .custom_lcd_active_screen
            .min(opengp150_core::CUSTOM_LCD_SCREEN_COUNT - 1);
        let active_layout = &self.custom_lcd_screens[sid];
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mix_u64 = |h: &mut u64, v: u64| {
            *h ^= v;
            *h = h.wrapping_mul(0x0000_0100_0000_01b3);
        };
        mix_u64(&mut h, sid as u64);
        mix_u64(&mut h, active_layout.content_hash() as u64);
        mix_u64(&mut h, self.custom_lcd_preview_page as u64);
        mix_u64(&mut h, self.preset.slot as u64);
        mix_u64(&mut h, u64::from(self.preset_dirty));
        for &b in self.preset.name.as_bytes() {
            mix_u64(&mut h, b as u64);
        }
        let sel = self.selected_slot_idx.min(11);
        mix_u64(&mut h, sel as u64);
        mix_u64(&mut h, self.preset.modules[sel].effect_id as u64);
        mix_u64(&mut h, self.scenes.active_scene as u64);
        mix_u64(&mut h, u64::from(self.link.is_some()));
        mix_u64(&mut h, u64::from(self.bt_enabled));
        mix_u64(&mut h, self.drum.bpm as u64);
        mix_u64(&mut h, self.global.output_vol as u64);
        mix_u64(&mut h, self.global.input_level_db as u8 as u64);
        mix_u64(&mut h, self.midi_diag.stomp_active_mask as u64);
        mix_u64(
            &mut h,
            u64::from(self.custom_telemetry.is_some_and(|t| t.exp1_b_active)),
        );
        for m in &self.preset.modules {
            mix_u64(&mut h, m.effect_id as u64);
            mix_u64(&mut h, u64::from(m.enabled));
            for &p in &m.params[..6] {
                mix_u64(&mut h, p.to_bits() as u64);
            }
        }
        if let Some((prev_h, ref tex)) = self.custom_lcd_preview_cache
            && prev_h == h
        {
            return tex.clone();
        }

        let mut sink = UiLcdPreviewSink::new();
        let mut cache = opengp150_core::lcd_ui::UiRenderCache::new();
        let active_layout = &self.custom_lcd_screens[sid];
        let mut active_mask = 0u16;
        let mut empty_mask = 0u16;
        let mut amp_mix_mask = 0u16;
        let mut block_categories = [0u8; 12];
        let mut custom_eids = [0u32; 12];
        let mut custom_params = [[0.0f32; opengp150_core::MAX_SLOT_PARAMS]; 12];
        for (i, m) in self.preset.modules.iter().enumerate() {
            custom_eids[i] = m.effect_id;
            custom_params[i] = m.params;
            if opengp150_core::is_effect_empty(m.effect_id) {
                empty_mask |= 1 << i;
            } else {
                if m.enabled {
                    active_mask |= 1 << i;
                }
                let cat = effect_category_from_id(m.effect_id, i);
                block_categories[i] = cat as u8;
                if cat == opengp150_core::CAT_AMP_MIX {
                    amp_mix_mask |= 1 << i;
                }
            }
        }
        let sel = self.selected_slot_idx.min(11);
        let sel_m = &self.preset.modules[sel];
        let mut model_lbl = [b' '; 24];
        let mn = self.slot_display_name(sel);
        let mbytes = mn.as_bytes();
        let mlen = mbytes.len().min(24);
        model_lbl[..mlen].copy_from_slice(&mbytes[..mlen]);

        let knobs = opengp150_core::lcd_ui::build_custom_quick_knobs(
            active_layout.knob_targets,
            self.global.output_vol,
            self.drum.bpm as u16,
            self.global.input_level_db,
            &custom_eids,
            &custom_params,
            sel,
            0xFF,
        );
        let mut preview_global = self.global;
        preview_global.startup_view = opengp150_core::STARTUP_VIEW_CUSTOM;
        let preview_page = match sid as u8 {
            opengp150_core::CUSTOM_LCD_SCREEN_FX_EDIT => opengp150_core::lcd_ui::UiPage::BlockParams,
            opengp150_core::CUSTOM_LCD_SCREEN_STOMP => opengp150_core::lcd_ui::UiPage::StompGig,
            _ => opengp150_core::lcd_ui::UiPage::CustomMain,
        };
        let p_name = self.preset.name.as_bytes();
        let save_name = [b' '; 16];
        let state = opengp150_core::lcd_ui::LcdUiState {
            slot: self.preset.slot,
            preset_name: p_name,
            active_mask,
            empty_mask,
            amp_mix_mask,
            amp_mix_active: amp_mix_mask != 0,
            order: &self.preset.order,
            block_categories: &block_categories,
            block_routes: &self.preset.routes,
            sample_rate: self.audio_cfg.sample_rate,
            usb_configured: self.link.is_some(),
            cpu_pct: self.custom_telemetry.map(|t| t.dsp_load_pct as u8).unwrap_or(42),
            dsp_warn: 0,
            tuner_enabled: false,
            tuner_mode: self.tuner.mode,
            tuner_midi_note: self.tuner.note_idx,
            tuner_octave: self.tuner.octave,
            tuner_cents: self.tuner.cents,
            tuner_a4_hz: self.tuner.a4_hz,
            tuner_input_src: self.tuner.input_src,
            tuner_offset_cents: self.tuner.offset_cents,
            tuner_flat_semitones: self.tuner.flat_semitones,
            tuner_page: 0,
            drum_enabled: self.drum.enabled,
            drum_bpm: self.drum.bpm.clamp(40, 250) as u8,
            drum_style: self.drum.style,
            drum_subdivision: self.drum.subdivision,
            drum_volume: self.drum.volume,
            drum_sync: self.drum.sync,
            drum_cursor: 0,
            bootloader_mode: false,
            page: preview_page,
            selected_block: sel as u8,
            selected_effect_id: sel_m.effect_id,
            selected_model_label: &model_lbl,
            block_params: &sel_m.params,
            param_cursor: 0,
            param_scroll: self.custom_lcd_preview_page,
            param_editing: false,
            global: &preview_global,
            usb_loop_status: 0,
            usb_loop_diag: (0, 0),
            usb_loop_send_level: 0,
            usb_loop_send_clip: false,
            usb_loop_return_level: 0,
            usb_loop_return_clip: false,
            ext_host: opengp150_core::ext_host::HostView::EMPTY,
            ext_host_cursor: 0,
            global_subpage: None,
            global_cursor: 0,
            global_eq_cursor: 0,
            exp_cursor: 0,
            exp_pct: 50,
            exp_raw: 2048,
            exp2_pct: 0,
            exp2_raw: 0,
            exp_cal_step: 0,
            exp_cal_target: 0,
            exp_draft_dirty: false,
            save_banner: false,
            bt_active: self.bt_enabled,
            save_name: &save_name,
            save_cursor: 0,
            meter_level: 14,
            meter_clip: false,
            input_meter_level: 10,
            input_meter_peak: 14,
            input_meter_clip: false,
            output_meter_peak: 18,
            fssd_knobs: knobs,
            active_knob_flash: 0xFF,
            custom_lcd: active_layout,
            custom_eids: Some(&custom_eids),
            custom_params: Some(&custom_params),
            preset_dirty: self.preset_dirty,
            gr_db_x10: 0,
            battery_pct: self.custom_telemetry.map(|t| t.battery_pct).unwrap_or(86),
            battery_charging: self.custom_telemetry.is_some_and(|t| t.battery_charging),
            stomp_active_mask: self.midi_diag.stomp_active_mask,
            midi_learn_active: false,
            clock_bpm: self.drum.bpm,
            midi_cfg: &self.midi_cfg,
            ota_pct: None,
            active_scene: self.scenes.active_scene,
            looper: self.looper,
            cpu_guard_banner: false,
            stomp_help_open: false,
            help_page: 0,
            mode_toast: None,
            tap_tempo_active: false,
            tap_blink_on: false,
            exp1_b_active: self.custom_telemetry.is_some_and(|t| t.exp1_b_active),
            setlist_name: b"MAIN",
            setlist_song_idx: 0,
            setlist_song_count: 1,
            setlist_now_name: b"SONG 1",
            setlist_next_name: b"",
            setlist_preset_idx: self.preset.slot,
            setlist_scene_idx: self.scenes.active_scene,
            auto_trim_rem_ms: 0,
            auto_trim_peak: 0.0,
            auto_trim_live_peak: 0.0,
            auto_trim_rec_db: 0,
            factory_reset_arm: false,
        };
        opengp150_core::lcd_ui::render_ui_frame(&mut sink, &mut cache, &state, true);
        let img = sink.to_color_image();
        let tex = ctx.load_texture("opengp150_custom_lcd_preview", img, egui::TextureOptions::NEAREST);
        self.custom_lcd_preview_cache = Some((h, tex.clone()));
        tex
    }

    fn render_custom_lcd_maker_window(&mut self, ctx: &egui::Context, pal: Palette) {
        let open_id = egui::Id::new("opengp150_lcd_maker_open");
        let sel_id = egui::Id::new("opengp150_lcd_maker_sel");
        let drag_mode_id = egui::Id::new("opengp150_lcd_maker_drag_resize");
        let mut open = ctx.data(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
        if !open {
            return;
        }
        let mut sel_idx = ctx.data(|d| d.get_temp::<usize>(sel_id).unwrap_or(0));
        let mut drag_resize = ctx.data(|d| d.get_temp::<bool>(drag_mode_id).unwrap_or(false));
        let tex = self.render_custom_lcd_preview_texture(ctx);
        let (def_sz, max_sz) = compute_lcd_maker_window_size(ctx.screen_rect().size());

        let mut close_now = false;
        egui::Window::new("Custom LCD GUI Maker (320×240 · Multi-Screen OGL2)")
            .open(&mut open)
            .default_size(def_sz)
            .max_size(max_sz)
            .constrain(true)
            .resizable(true)
            .collapsible(false)
            .show(ctx, |ui| {
                // Row 1: Target Screen Selector + Screen Enable + Preview Page + Default View
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Screen:").small().strong().color(pal.muted));
                    let mut sc_sel = self.custom_lcd_active_screen;
                    if segmented_control(
                        ui,
                        "lcdm_screen",
                        &mut sc_sel,
                        &[(0usize, "Home"), (1, "FX Edit"), (2, "Stomp / FSSD")],
                        pal.accent,
                        pal,
                        true,
                    ) {
                        self.custom_lcd_active_screen = sc_sel;
                        sel_idx = 0;
                    }
                    let sid_now = self
                        .custom_lcd_active_screen
                        .min(opengp150_core::CUSTOM_LCD_SCREEN_COUNT - 1);
                    let mut scr_en = self.custom_lcd_screens[sid_now].screen_enabled();
                    if ui
                        .checkbox(&mut scr_en, "Custom Enabled")
                        .on_hover_text("Enable custom OGL2 rendering for this screen when Default View is Custom")
                        .changed()
                    {
                        if scr_en {
                            self.custom_lcd_screens[sid_now].flags |= opengp150_core::CUSTOM_LCD_FLAG_ENABLED;
                        } else {
                            self.custom_lcd_screens[sid_now].flags &= !opengp150_core::CUSTOM_LCD_FLAG_ENABLED;
                        }
                    }
                    ui.separator();
                    ui.label(RichText::new("Page:").small().color(pal.muted));
                    segmented_control(
                        ui,
                        "lcdm_page",
                        &mut self.custom_lcd_preview_page,
                        &[(0u8, "P1"), (1, "P2"), (2, "P3"), (3, "P4")],
                        pal.accent,
                        pal,
                        true,
                    );
                    ui.separator();
                    ui.label(RichText::new("Default View:").small().strong().color(pal.muted));
                    if segmented_control(
                        ui,
                        "lcdm_def_view",
                        &mut self.global.startup_view,
                        &STARTUP_VIEW_OPTIONS,
                        pal.accent,
                        pal,
                        true,
                    ) {
                        self.sync_global();
                    }
                });

                // Row 2: 7 Neutral Trademark-Free Starter Templates
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Templates:").small().strong().color(pal.muted));
                    for (idx, &tname) in LCD_MAKER_TEMPLATE_LABELS.iter().enumerate() {
                        if ui.small_button(tname).clicked() {
                            let target_sid = self
                                .custom_lcd_active_screen
                                .min(opengp150_core::CUSTOM_LCD_SCREEN_COUNT - 1);
                            self.custom_lcd_screens[target_sid] =
                                CustomLcdLayout::factory_template_for_screen(
                                    idx as u8,
                                    target_sid as u8,
                                );
                            sel_idx = 0;
                        }
                    }
                });
                // Row 3: Custom Mode Hardware Button Mapping (OGL3 btn_map[0..4])
                {
                    let map_sid = self
                        .custom_lcd_active_screen
                        .min(opengp150_core::CUSTOM_LCD_SCREEN_COUNT - 1);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("HW Buttons (Custom):")
                                .small()
                                .strong()
                                .color(pal.muted),
                        );
                        for (bi, blbl) in [
                            (0usize, "EDIT"),
                            (1usize, "PARA Press"),
                            (2usize, "BACK"),
                            (3usize, "GLOBAL"),
                        ] {
                            let cur_v = self.custom_lcd_screens[map_sid].btn_map[bi];
                            let cur_act = opengp150_core::CustomBtnAction::from_u8(cur_v);
                            ui.label(RichText::new(blbl).small().color(pal.text));
                            egui::ComboBox::from_id_salt(("lcdm_btn_map", map_sid, bi))
                                .width(126.0)
                                .selected_text(cur_act.name())
                                .show_ui(ui, |ui| {
                                    for av in 0..(opengp150_core::CustomBtnAction::COUNT as u8) {
                                        let act = opengp150_core::CustomBtnAction::from_u8(av);
                                        if ui
                                            .selectable_value(
                                                &mut self.custom_lcd_screens[map_sid].btn_map[bi],
                                                av,
                                                act.name(),
                                            )
                                            .clicked()
                                        {
                                            // Keep btn_map synced seamlessly across all 3 screens via CustomLcdLayout save/push
                                        }
                                    }
                                });
                        }
                    });
                }
                ui.separator();

                let sid = self
                    .custom_lcd_active_screen
                    .min(opengp150_core::CUSTOM_LCD_SCREEN_COUNT - 1);
                let count = (self.custom_lcd_screens[sid].widget_count as usize)
                    .min(opengp150_core::CUSTOM_LCD_MAX_WIDGETS);
                if sel_idx >= count && count > 0 {
                    sel_idx = count - 1;
                }

                let avail_w = ui.available_width().max(680.0);
                let body_h = ui.available_height().max(320.0);
                let left_w = 344.0_f32;
                let right_w = (avail_w - left_w - 16.0).max(320.0);

                ui.horizontal_top(|ui| {
                    // Left: explicit fixed-width 344 px bezel with crisp 1:1 320x240 preview
                    ui.allocate_ui_with_layout(
                        Vec2::new(left_w, body_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(left_w);
                            ui.set_min_width(left_w);
                            Frame::new()
                                .fill(pal.canvas)
                                .corner_radius(CornerRadius::same(8))
                                .stroke(Stroke::new(1.0_f32, pal.border))
                                .inner_margin(Margin::same(11))
                                .show(ui, |ui| {
                                    let scale = 1.0_f32;
                                    let canvas_sz = Vec2::new(320.0 * scale, 240.0 * scale);
                                    let (rect, resp) =
                                        ui.allocate_exact_size(canvas_sz, Sense::click_and_drag());
                                    ui.painter().image(
                                        tex.id(),
                                        rect,
                                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                        Color32::WHITE,
                                    );
                                    ui.painter().rect_stroke(
                                        rect,
                                        0.0,
                                        Stroke::new(1.0_f32, pal.border),
                                        egui::StrokeKind::Outside,
                                    );

                                    // Widget outlines & selected resize handle
                                    for i in 0..count {
                                        let w = self.custom_lcd_screens[sid].widgets[i];
                                        if !w.is_visible()
                                            || !w.visible_on_page(self.custom_lcd_preview_page)
                                        {
                                            continue;
                                        }
                                        let wr = Rect::from_min_size(
                                            Pos2::new(
                                                rect.left() + w.x as f32 * scale,
                                                rect.top() + w.y as f32 * scale,
                                            ),
                                            Vec2::new(w.w as f32 * scale, w.h as f32 * scale),
                                        );
                                        if i == sel_idx {
                                            ui.painter().rect_stroke(
                                                wr,
                                                0.0,
                                                Stroke::new(1.5_f32, pal.accent),
                                                egui::StrokeKind::Inside,
                                            );
                                            let hr = Rect::from_center_size(
                                                wr.right_bottom(),
                                                Vec2::splat(8.0),
                                            );
                                            ui.painter().rect_filled(hr, 1.5, pal.accent);
                                        }
                                    }

                                    if resp.clicked() || resp.drag_started() {
                                        if let Some(pos) = resp.interact_pointer_pos() {
                                            let lx = ((pos.x - rect.left()) / scale).clamp(0.0, 319.0);
                                            let ly = ((pos.y - rect.top()) / scale).clamp(0.0, 239.0);
                                            drag_resize = false;
                                            if sel_idx < count {
                                                let sw = self.custom_lcd_screens[sid].widgets[sel_idx];
                                                let rx = (sw.x + sw.w) as f32;
                                                let ry = (sw.y + sw.h) as f32;
                                                if (lx - rx).abs() <= 8.0 && (ly - ry).abs() <= 8.0 {
                                                    drag_resize = true;
                                                }
                                            }
                                            if !drag_resize {
                                                for i in (0..count).rev() {
                                                    let w = self.custom_lcd_screens[sid].widgets[i];
                                                    if !w.is_visible()
                                                        || !w.visible_on_page(
                                                            self.custom_lcd_preview_page,
                                                        )
                                                    {
                                                        continue;
                                                    }
                                                    if lx >= w.x as f32
                                                        && lx <= (w.x + w.w) as f32
                                                        && ly >= w.y as f32
                                                        && ly <= (w.y + w.h) as f32
                                                    {
                                                        sel_idx = i;
                                                        break;
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    if resp.dragged() && sel_idx < count {
                                        if let Some(pos) = resp.interact_pointer_pos() {
                                            let lx = ((pos.x - rect.left()) / scale).clamp(0.0, 320.0);
                                            let ly = ((pos.y - rect.top()) / scale).clamp(0.0, 240.0);
                                            let snap = |v: f32| (((v / 4.0).round() * 4.0).max(0.0)) as u16;
                                            let w = &mut self.custom_lcd_screens[sid].widgets[sel_idx];
                                            if drag_resize {
                                                w.w = snap(lx - w.x as f32)
                                                    .clamp(8, 320u16.saturating_sub(w.x));
                                                w.h = snap(ly - w.y as f32)
                                                    .clamp(4, 240u16.saturating_sub(w.y));
                                            } else {
                                                let max_x = 320u16.saturating_sub(w.w);
                                                let max_y = 240u16.saturating_sub(w.h);
                                                w.x = snap(lx - w.w as f32 * 0.5).min(max_x);
                                                w.y = snap(ly - w.h as f32 * 0.5).min(max_y);
                                            }
                                        }
                                    }
                                });
                            ui.add_space(6.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(
                                        "Click widget to select · Drag body to move (4 px snap) · Drag corner square to resize",
                                    )
                                    .small()
                                    .color(pal.muted),
                                )
                                .wrap(),
                            );
                        },
                    );

                    ui.add_space(12.0);

                    // Right: explicit remaining width inside ScrollArea so controls never wrap 1-char/line
                    ui.allocate_ui_with_layout(
                        Vec2::new(right_w, body_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(right_w);
                            ui.set_min_width(right_w);
                            egui::ScrollArea::vertical()
                                .id_salt("lcd_maker_inspector")
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.set_width((right_w - 14.0).max(300.0));
                                    Self::global_sub_header(ui, "CUSTOM SCREEN QUICK KNOBS", pal);
                                    for i in 0..3usize {
                                        let id = self.custom_lcd_screens[sid].knob_targets[i];
                                        let (nm, v) = self.resolve_qk_display(id);
                                        if ui.button(format!("K{}: {nm} · {v}", i + 1)).clicked() {
                                            ctx.data_mut(|d| {
                                                d.insert_temp(
                                                    egui::Id::new("opengp150_param_picker_target"),
                                                    Some(ParamPickerTarget::CustomKnob(i)),
                                                );
                                            });
                                        }
                                    }

                                    Self::global_sub_header(ui, "WIDGETS (0..17)", pal);
                                    ui.horizontal_wrapped(|ui| {
                                        ui.menu_button("+ Add Widget", |ui| {
                                            for ki in 0..LcdWidgetKind::COUNT {
                                                if let Some(kind) = LcdWidgetKind::from_u8(ki as u8) {
                                                    if ui
                                                        .add_enabled(
                                                            count
                                                                < opengp150_core::CUSTOM_LCD_MAX_WIDGETS,
                                                            egui::Button::new(kind.name()),
                                                        )
                                                        .clicked()
                                                    {
                                                        let wi = self.custom_lcd_screens[sid]
                                                            .widget_count
                                                            as usize;
                                                        if wi
                                                            < opengp150_core::CUSTOM_LCD_MAX_WIDGETS
                                                        {
                                                            let (dw, dh) = match kind {
                                                                LcdWidgetKind::RotaryKnob => (72, 76),
                                                                LcdWidgetKind::SignalChain => (304, 52),
                                                                LcdWidgetKind::ShapePrim => (120, 24),
                                                                _ => (140, 28),
                                                            };
                                                            self.custom_lcd_screens[sid].widgets
                                                                [wi] = LcdWidget::new(
                                                                kind, 16, 40, dw, dh, 0, 0xC0,
                                                            )
                                                            .with_ext(0, wi as u8);
                                                            self.custom_lcd_screens[sid]
                                                                .widget_count += 1;
                                                            sel_idx = wi;
                                                        }
                                                        ui.close_menu();
                                                    }
                                                }
                                            }
                                        });
                                        if ui.small_button("Reset Screen").clicked() {
                                            self.custom_lcd_screens[sid] =
                                                CustomLcdLayout::default_for_screen(sid as u8);
                                            sel_idx = 0;
                                        }
                                        if ui.small_button("Export JSON...").clicked() {
                                            let json =
                                                export_custom_lcd_json(&self.custom_lcd_screens[sid]);
                                            if let Some(path) = rfd::FileDialog::new()
                                                .set_file_name(format!("custom_lcd_screen{sid}.json"))
                                                .save_file()
                                            {
                                                match fs::write(&path, &json) {
                                                    Ok(()) => {
                                                        self.status_msg = format!(
                                                            "Exported Custom LCD JSON to {}",
                                                            path.display()
                                                        );
                                                    }
                                                    Err(e) => {
                                                        self.status_msg =
                                                            format!("Export JSON failed: {e}");
                                                    }
                                                }
                                            } else {
                                                ui.ctx().copy_text(json);
                                                self.status_msg =
                                                    "Copied Custom LCD JSON to clipboard."
                                                        .to_string();
                                            }
                                        }
                                        if ui.small_button("Import JSON...").clicked()
                                            && let Some(path) = rfd::FileDialog::new()
                                                .add_filter("Custom LCD JSON", &["json"])
                                                .pick_file()
                                        {
                                            match fs::read_to_string(&path)
                                                .map_err(|e| e.to_string())
                                                .and_then(|s| import_custom_lcd_json(&s))
                                            {
                                                Ok(mut layout) => {
                                                    layout.screen_id = sid as u8;
                                                    self.custom_lcd_screens[sid] = layout;
                                                    sel_idx = 0;
                                                    self.status_msg = format!(
                                                        "Imported Custom LCD screen {sid} from {}",
                                                        path.display()
                                                    );
                                                }
                                                Err(e) => {
                                                    self.status_msg =
                                                        format!("Import JSON failed: {e}");
                                                }
                                            }
                                        }
                                    });

                                    let count_now = (self.custom_lcd_screens[sid].widget_count
                                        as usize)
                                        .min(opengp150_core::CUSTOM_LCD_MAX_WIDGETS);
                                    ui.horizontal_wrapped(|ui| {
                                        for i in 0..count_now {
                                            let wi = self.custom_lcd_screens[sid].widgets[i];
                                            let kname = LcdWidgetKind::from_u8(wi.kind)
                                                .map(|k| k.name())
                                                .unwrap_or("Widget");
                                            let vis_tag = if wi.is_visible() { "" } else { " (off)" };
                                            if ui
                                                .selectable_label(
                                                    i == sel_idx,
                                                    format!("{i}: {kname}{vis_tag}"),
                                                )
                                                .clicked()
                                            {
                                                sel_idx = i;
                                            }
                                        }
                                    });

                                    if sel_idx < count_now {
                                        Self::global_sub_header(ui, "SELECTED WIDGET INSPECTOR", pal);
                                        let mut del_req = false;
                                        let mut move_delta: i32 = 0;
                                        let w = &mut self.custom_lcd_screens[sid].widgets[sel_idx];
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label("Kind:");
                                            let cur_k = LcdWidgetKind::from_u8(w.kind)
                                                .unwrap_or(LcdWidgetKind::CustomText);
                                            egui::ComboBox::from_id_salt("lcd_w_kind")
                                                .selected_text(cur_k.name())
                                                .show_ui(ui, |ui| {
                                                    for ki in 0..LcdWidgetKind::COUNT {
                                                        if let Some(k) =
                                                            LcdWidgetKind::from_u8(ki as u8)
                                                        {
                                                            ui.selectable_value(
                                                                &mut w.kind,
                                                                k as u8,
                                                                k.name(),
                                                            );
                                                        }
                                                    }
                                                });
                                            let mut vis = w.is_visible();
                                            if ui.checkbox(&mut vis, "Visible").changed() {
                                                w.set_visible(vis);
                                            }
                                        });
                                        ui.horizontal(|ui| {
                                            ui.label("X:");
                                            ui.add(egui::DragValue::new(&mut w.x).range(0..=316).speed(1.0));
                                            ui.label("Y:");
                                            ui.add(egui::DragValue::new(&mut w.y).range(0..=236).speed(1.0));
                                            ui.label("W:");
                                            ui.add(egui::DragValue::new(&mut w.w).range(4..=320).speed(1.0));
                                            ui.label("H:");
                                            ui.add(egui::DragValue::new(&mut w.h).range(4..=240).speed(1.0));
                                        });
                                        ui.horizontal_wrapped(|ui| {
                                            let mut color_idx = w.color_idx();
                                            ui.label("Color:");
                                            if ui
                                                .add(egui::DragValue::new(&mut color_idx).range(0..=15))
                                                .changed()
                                            {
                                                w.set_color_idx(color_idx);
                                            }
                                            let mut fill = w.has_fill();
                                            if ui.checkbox(&mut fill, "Fill").changed() {
                                                w.set_fill(fill);
                                            }
                                            let mut border = w.has_border();
                                            if ui.checkbox(&mut border, "Border").changed() {
                                                w.set_border(border);
                                            }
                                            let mut rad = w.radius();
                                            ui.label("Radius:");
                                            if ui
                                                .add(egui::DragValue::new(&mut rad).range(0..=3))
                                                .changed()
                                            {
                                                w.set_radius(rad);
                                            }
                                        });
                                        ui.horizontal_wrapped(|ui| {
                                            let mut fscale = w.font_scale();
                                            ui.label("Font:");
                                            if segmented_control(
                                                ui,
                                                "lcdm_fscale",
                                                &mut fscale,
                                                &[(0u8, "Auto"), (1, "1x"), (2, "2x"), (3, "3x")],
                                                pal.accent,
                                                pal,
                                                true,
                                            ) {
                                                w.set_font_scale(fscale);
                                            }
                                            let mut align = w.align();
                                            ui.label("Align:");
                                            if segmented_control(
                                                ui,
                                                "lcdm_align",
                                                &mut align,
                                                &[(0u8, "L"), (1, "C"), (2, "R")],
                                                pal.accent,
                                                pal,
                                                true,
                                            ) {
                                                w.set_align(align);
                                            }
                                        });
                                        ui.horizontal_wrapped(|ui| {
                                            let mut page = w.page();
                                            ui.label("Page:");
                                            egui::ComboBox::from_id_salt("lcd_w_page")
                                                .width(74.0)
                                                .selected_text(if page == 0 {
                                                    "All".to_string()
                                                } else {
                                                    format!("Page {page}")
                                                })
                                                .show_ui(ui, |ui| {
                                                    if ui.selectable_value(&mut page, 0, "All").changed() {
                                                        w.set_page(page);
                                                    }
                                                    for pv in 1u8..=7 {
                                                        if ui
                                                            .selectable_value(
                                                                &mut page,
                                                                pv,
                                                                format!("Page {pv}"),
                                                            )
                                                            .changed()
                                                        {
                                                            w.set_page(page);
                                                        }
                                                    }
                                                });
                                            ui.label("Z:");
                                            ui.add(egui::DragValue::new(&mut w.z_order).range(0..=255));
                                        });

                                        match LcdWidgetKind::from_u8(w.kind) {
                                            Some(LcdWidgetKind::PresetTitle) => {
                                                ui.horizontal(|ui| {
                                                    ui.label("Scale:");
                                                    ui.add(egui::DragValue::new(&mut w.arg0).range(1..=3));
                                                });
                                            }
                                            Some(LcdWidgetKind::SignalChain) => {
                                                ui.horizontal(|ui| {
                                                    ui.label("Layout:");
                                                    segmented_control(
                                                        ui,
                                                        "lcdm_chain_lay",
                                                        &mut w.arg0,
                                                        &[(0u8, "Strip"), (1, "2×6 Grid")],
                                                        pal.accent,
                                                        pal,
                                                        true,
                                                    );
                                                });
                                            }
                                            Some(LcdWidgetKind::QuickKnobDock) => {
                                                ui.horizontal(|ui| {
                                                    ui.label("Style:");
                                                    segmented_control(
                                                        ui,
                                                        "lcdm_dock_sty",
                                                        &mut w.arg0,
                                                        &[(0u8, "Bars"), (1, "Text"), (2, "Rotary")],
                                                        pal.accent,
                                                        pal,
                                                        true,
                                                    );
                                                });
                                            }
                                            Some(LcdWidgetKind::ShapePrim) => {
                                                ui.horizontal(|ui| {
                                                    ui.label("Shape:");
                                                    segmented_control(
                                                        ui,
                                                        "lcdm_shape",
                                                        &mut w.arg0,
                                                        &[(0u8, "Rect"), (1, "Divider"), (2, "Icon")],
                                                        pal.accent,
                                                        pal,
                                                        true,
                                                    );
                                                });
                                            }
                                            Some(LcdWidgetKind::SingleParam)
                                            | Some(LcdWidgetKind::RotaryKnob) => {
                                                let p_id = w.arg0;
                                                let (nm, v) = self.resolve_qk_display(p_id);
                                                if ui.button(format!("Target: {nm} · {v}")).clicked() {
                                                    ctx.data_mut(|d| {
                                                        d.insert_temp(
                                                            egui::Id::new(
                                                                "opengp150_param_picker_target",
                                                            ),
                                                            Some(ParamPickerTarget::WidgetSingleParam(
                                                                sel_idx,
                                                            )),
                                                        );
                                                    });
                                                }
                                            }
                                            Some(LcdWidgetKind::CustomText) => {
                                                let mut banner = String::from_utf8_lossy(
                                                    &self.custom_lcd_screens[sid].custom_banner,
                                                )
                                                .trim_end_matches('\0')
                                                .to_string();
                                                ui.horizontal(|ui| {
                                                    ui.label("Banner:");
                                                    if ui
                                                        .add(
                                                            egui::TextEdit::singleline(&mut banner)
                                                                .char_limit(16)
                                                                .desired_width(170.0),
                                                        )
                                                        .changed()
                                                    {
                                                        let mut buf = [0u8; 16];
                                                        let b = banner.as_bytes();
                                                        let n = b.len().min(16);
                                                        buf[..n].copy_from_slice(&b[..n]);
                                                        self.custom_lcd_screens[sid].custom_banner =
                                                            buf;
                                                    }
                                                });
                                            }
                                            _ => {
                                                ui.horizontal(|ui| {
                                                    ui.label("arg0:");
                                                    ui.add(egui::DragValue::new(&mut w.arg0).range(0..=255));
                                                });
                                            }
                                        }
                                        ui.horizontal(|ui| {
                                            if ui
                                                .add_enabled(sel_idx > 0, egui::Button::new("Move Down"))
                                                .clicked()
                                            {
                                                move_delta = -1;
                                            }
                                            if ui
                                                .add_enabled(
                                                    sel_idx + 1 < count_now,
                                                    egui::Button::new("Move Up"),
                                                )
                                                .clicked()
                                            {
                                                move_delta = 1;
                                            }
                                            if ui.button(RichText::new("Delete").color(pal.danger)).clicked() {
                                                del_req = true;
                                            }
                                        });
                                        if move_delta == -1 && sel_idx > 0 {
                                            self.custom_lcd_screens[sid]
                                                .widgets
                                                .swap(sel_idx, sel_idx - 1);
                                            sel_idx -= 1;
                                        } else if move_delta == 1 && sel_idx + 1 < count_now {
                                            self.custom_lcd_screens[sid]
                                                .widgets
                                                .swap(sel_idx, sel_idx + 1);
                                            sel_idx += 1;
                                        } else if del_req {
                                            for j in sel_idx..count_now.saturating_sub(1) {
                                                self.custom_lcd_screens[sid].widgets[j] =
                                                    self.custom_lcd_screens[sid].widgets[j + 1];
                                            }
                                            self.custom_lcd_screens[sid].widgets
                                                [count_now.saturating_sub(1)] = LcdWidget::empty();
                                            self.custom_lcd_screens[sid].widget_count =
                                                count_now.saturating_sub(1) as u8;
                                            sel_idx = sel_idx.min(
                                                self.custom_lcd_screens[sid]
                                                    .widget_count
                                                    .saturating_sub(1)
                                                    as usize,
                                            );
                                        }
                                    }

                                    ui.add_space(10.0);
                                    ui.separator();
                                    ui.horizontal_wrapped(|ui| {
                                        if ui
                                            .button(
                                                RichText::new("Apply & Save to GP-150")
                                                    .strong()
                                                    .color(pal.accent),
                                            )
                                            .clicked()
                                        {
                                            // Always activate Custom view and enable the edited screen so GP-150 applies & persists immediately.
                                            self.global.startup_view =
                                                opengp150_core::STARTUP_VIEW_CUSTOM;
                                            self.custom_lcd_screens[sid].flags |=
                                                opengp150_core::CUSTOM_LCD_FLAG_ENABLED;
                                            if let Some(link) = self.link.as_mut() {
                                                let mut save_err: Option<String> = None;
                                                for s_i in 0..opengp150_core::CUSTOM_LCD_SCREEN_COUNT {
                                                    let mut pkt = self.custom_lcd_screens[s_i];
                                                    pkt.screen_id = s_i as u8;
                                                    if s_i == sid {
                                                        pkt.flags |= opengp150_core::CUSTOM_LCD_FLAG_ENABLED
                                                            | opengp150_core::CUSTOM_LCD_FLAG_ACTIVATE_VIEW;
                                                    } else {
                                                        pkt.flags &= !opengp150_core::CUSTOM_LCD_FLAG_ACTIVATE_VIEW;
                                                    }
                                                    match link.set_custom_lcd_layout(&pkt) {
                                                        Ok(ack) => {
                                                            self.custom_lcd_screens[s_i] = ack;
                                                        }
                                                        Err(e) => {
                                                            save_err = Some(format!(
                                                                "Screen {s_i} save failed: {e}"
                                                            ));
                                                            break;
                                                        }
                                                    }
                                                }
                                                if let Some(err) = save_err {
                                                    self.status_msg = format!("LCD layout {err}");
                                                } else {
                                                    match link.set_global(&self.global) {
                                                        Ok(g) => {
                                                            self.global = g;
                                                            self.status_msg = "Saved 3 Custom LCD screens to GP-150 flash & switched to Custom View.".to_string();
                                                        }
                                                        Err(e) => {
                                                            self.status_msg = format!(
                                                                "Saved Custom LCD screens, but Global sync failed: {e}"
                                                            );
                                                        }
                                                    }
                                                }
                                            } else {
                                                self.status_msg = "Staged Custom LCD screens locally & selected Custom View (Demo mode).".to_string();
                                            }
                                        }
                                        if ui.button("Reload from Pedal").clicked() {
                                            if let Some(link) = self.link.as_mut() {
                                                let mut ok_cnt = 0usize;
                                                let mut last_err = None;
                                                for s_i in 0..opengp150_core::CUSTOM_LCD_SCREEN_COUNT {
                                                    match link.get_custom_lcd_layout_screen(s_i as u8) {
                                                        Ok(l) => {
                                                            self.custom_lcd_screens[s_i] = l;
                                                            ok_cnt += 1;
                                                        }
                                                        Err(e) => last_err = Some(e),
                                                    }
                                                }
                                                if let Some(e) = last_err {
                                                    self.status_msg = format!("LCD layout reload failed: {e}");
                                                } else {
                                                    self.status_msg = format!(
                                                        "Reloaded {ok_cnt} Custom LCD screens from GP-150."
                                                    );
                                                }
                                            }
                                        }
                                        if ui.button("Close").clicked() {
                                            close_now = true;
                                        }
                                    });
                                });
                        },
                    );
                });
            });

        if close_now {
            open = false;
        }
        ctx.data_mut(|d| {
            d.insert_temp(open_id, open);
            d.insert_temp(sel_id, sel_idx);
            d.insert_temp(drag_mode_id, drag_resize);
        });
    }
}

#[cfg(test)]
mod scene_sync_tests {
    use super::*;
    use opengp150_core::SceneParamOverride;

    fn make_test_app() -> OpenGp150App {
        let mut app = OpenGp150App::default();
        app.preset.slot = 1;
        for (i, m) in app.preset.modules.iter_mut().enumerate() {
            m.enabled = (i % 2) == 0;
            m.params[0] = 50.0;
        }
        app.scenes.active_scene = 0;
        app
    }

    #[test]
    fn remote_scene_sync_s1_s2_s3_updates_blocks_and_never_echoes() {
        let mut app = make_test_app();
        // Keep link None so any attempted echo write would panic or mutate status_msg/undo_stack.
        app.link = None;
        app.status_msg.clear();
        let initial_undo = app.undo_stack.len();

        let cases: [(u8, u16, u8, u8, i16); 3] = [
            (0, 0b0000_0001_0101, 4, 0, 325), // S1: slots 0,2,4 ON, param 32.5
            (1, 0b0000_1100_1010, 4, 0, 680), // S2: slots 1,3,6,7 ON, param 68.0
            (2, 0b0010_0011_0001, 4, 0, 815), // S3: slots 0,4,5,9 ON, param 81.5
        ];

        for (scene_idx, mask, slot_idx, param_idx, value_tenths) in cases {
            let mut ev = SceneSyncEvent::zeroed();
            ev.active_scene = scene_idx;
            ev.active_slot = 1;
            ev.bypass_mask = mask;
            ev.override_count = 1;
            ev.overrides[0] = SceneParamOverride {
                slot_idx,
                param_idx,
                value_tenths,
            };

            let (ui_changed, refresh_preset) = app.apply_remote_scene_sync(&ev);
            assert!(ui_changed, "scene S{} should report UI change", scene_idx + 1);
            assert!(!refresh_preset, "no model override or slot change");
            assert_eq!(app.scenes.active_scene, scene_idx);
            for s in 0..12 {
                let expected = ((mask >> s) & 1) != 0;
                assert_eq!(
                    app.preset.modules[s].enabled, expected,
                    "S{} slot {} enabled mismatch",
                    scene_idx + 1,
                    s
                );
            }
            assert!(
                (app.preset.modules[slot_idx as usize].params[param_idx as usize]
                    - (value_tenths as f32 * 0.1))
                    .abs()
                    < 1e-3
            );
            // Zero echo-back side effects (no undo push, no status/TX write).
            assert_eq!(app.undo_stack.len(), initial_undo);
            assert!(app.status_msg.is_empty());
        }

        // Verify overrides_truncated flag triggers preset refresh and new-user default is Simplified.
        let mut trunc_ev = SceneSyncEvent::zeroed();
        trunc_ev.active_slot = 1;
        trunc_ev.overrides_truncated = true;
        let (_, refresh_preset) = app.apply_remote_scene_sync(&trunc_ev);
        assert!(refresh_preset, "overrides_truncated must request preset refresh");
        assert_eq!(
            GlobalSettings::defaults().startup_view,
            opengp150_core::STARTUP_VIEW_SIMPLIFIED
        );
        assert_eq!(
            make_test_app().global.startup_view,
            opengp150_core::STARTUP_VIEW_SIMPLIFIED
        );
    }

    #[test]
    fn telemetry_v40_updates_scene_and_bypass_mask_without_echo() {
        let mut app = make_test_app();
        let initial_undo = app.undo_stack.len();
        let mut tel = CustomTelemetry::default();
        tel.active_slot = 1;
        tel.active_scene = 2;
        tel.scene_valid = true;
        tel.active_blocks_mask = 0b0101_0101_0101;

        // Even during a recent local edit window, an authoritative scene change applies immediately.
        assert!(app.apply_remote_telemetry_scene(&tel, true));
        assert_eq!(app.scenes.active_scene, 2);
        for s in 0..12 {
            assert_eq!(app.preset.modules[s].enabled, (s % 2) == 0);
        }

        // Same scene, local edit in progress: do NOT clobber user toggle inside 600ms window.
        tel.active_blocks_mask = 0b1010_1010_1010;
        assert!(!app.apply_remote_telemetry_scene(&tel, true));
        assert!(app.preset.modules[0].enabled);

        // Once idle, authoritative mask applies cleanly.
        assert!(app.apply_remote_telemetry_scene(&tel, false));
        assert!(!app.preset.modules[0].enabled);
        assert!(app.preset.modules[1].enabled);
        assert_eq!(app.undo_stack.len(), initial_undo);
    }

    #[test]
    fn virtual_firmware_scene_switch_emits_scene_sync_event() {
        let mut vfw = VirtualFirmware::default();
        let mut scenes = vfw.node.active_scenes;
        scenes.scenes[0].bypass_mask = 0b0000_0000_0011;
        scenes.scenes[1].bypass_mask = 0b0000_0000_1100;
        scenes.scenes[2].bypass_mask = 0b0000_0011_0000;
        vfw.node.active_scenes = scenes;

        for (sc, expected_mask) in [(0u8, 0x003u16), (1, 0x00C), (2, 0x030)] {
            vfw.node.select_scene_rt(sc);
            let evs = vfw.drain_scene_sync_events();
            assert!(!evs.is_empty(), "expected SceneSyncEvent for S{}", sc + 1);
            let last = evs.last().unwrap();
            assert_eq!(last.active_scene, sc);
            assert_eq!(last.bypass_mask & 0x003F, expected_mask);
        }
    }

    #[test]
    fn nam_display_name_maps_15_slots_without_slot_0_1_duplication() {
        let mut app = make_test_app();
        app.nam_slot_names = (0..NAM_BANK)
            .map(|i| (true, format!("Model_{:02}", i + 1)))
            .collect();
        app.nam_slot_names[0] = (true, "dom_chan1_breakup".to_string());
        app.nam_slot_names[1] = (true, "opt_comp_2a".to_string());
        app.nam_slot_names[2] = (true, "app_5153".to_string());

        assert_eq!(app.nam_display_name(0), "Built-In Clean");
        assert_eq!(app.nam_display_name(1), "dom_chan1_breakup");
        assert_eq!(app.nam_display_name(2), "opt_comp_2a");
        assert_eq!(app.nam_display_name(3), "app_5153");
        // Dropdown table for param 1..=NAM_BANK must have exactly 15 unique entries.
        let dropdown: Vec<String> = (1..=NAM_BANK).map(|i| app.nam_display_name(i)).collect();
        assert_eq!(dropdown.len(), 15);
        assert_ne!(dropdown[0], dropdown[1]);
        assert_eq!(dropdown[1], "opt_comp_2a");
        assert_eq!(dropdown[2], "app_5153");
        for label in &dropdown {
            assert!(!label.contains("NAM: Base"), "unexpected legacy label: {label}");
        }
    }

    #[test]
    fn ir_length_persists_across_preset_switch_and_precision_shares_state() {
        let mut app = make_test_app();
        app.set_cab_ir_taps(1024);
        assert_eq!(app.audio_cfg.ir_taps, 1024);
        assert_eq!(app.global.ir_taps_pref, 1);

        app.load_preset_slot(2);
        app.load_preset_slot(5);
        assert_eq!(app.audio_cfg.ir_taps, 1024);
        assert_eq!(app.global.ir_taps_pref, 1);

        app.set_cab_ir_taps(2048);
        assert_eq!(app.audio_cfg.ir_taps, 2048);
        assert_eq!(app.global.ir_taps_pref, 2);
        app.load_preset_slot(1);
        assert_eq!(app.audio_cfg.ir_taps, 2048);
        assert_eq!(app.global.ir_taps_pref, 2);

        app.set_cab_ir_precision_44k(true);
        assert_eq!(app.audio_cfg.sample_rate, 44_100);
        assert_eq!(app.audio_cfg.ir_taps, 2048);
        app.set_cab_ir_precision_44k(false);
        assert_eq!(app.audio_cfg.sample_rate, 48_000);
        assert_eq!(app.audio_cfg.ir_taps, 2048);
    }
}
