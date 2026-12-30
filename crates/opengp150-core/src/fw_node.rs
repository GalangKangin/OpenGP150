// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-Core — Clean-room no_std custom firmware SysEx & DataXfer handler.

use crate::dataxfer::{ByteRing, RMT_DSP, RMT_MIDI};
use crate::dsp::DspEngine;
use crate::looper::{HardwareLooper, LooperState, LooperStatus, LOOPER_MAX_SAMPLES};
use crate::midi::{
    MIDI_CC_MAP_COUNT, MidiCcParamMap, MidiDiagSnapshot, MidiLearnState, MidiMessage, MidiRouter,
    MidiTransport, PresetMidiConfig, STOMP_SLOT_COUNT, StompAssign, StompTargetKind,
    bank_pc_to_preset_slot, channel_matches, is_discrete_unit, transport_allowed,
};
use crate::whitebox::{OWBX_WIRE_LEN, WhiteboxSpec};
use crate::{
    AudioEngineConfig, BLOCK_COUNT, BULK_ASSET_MAX_LEN, BULK_OP_ABORT, BULK_OP_CHUNK,
    BULK_OP_COMMIT, BULK_OP_REBOOT, BULK_OP_START, BULK_OP_STATUS, BulkError, BulkState,
    BulkStatus, BulkTarget, BulkTransferEngine, CMD_CHAIN_ORDER, CMD_CUSTOM_AUDIO_CFG,
    CMD_CUSTOM_AUDIO_DIAG, CMD_CUSTOM_BT_DIAG, CMD_CUSTOM_BULK_XFER, CMD_CUSTOM_CTRL_MAP,
    CMD_CUSTOM_DRUM, CMD_CUSTOM_DSP_TEST, CMD_CUSTOM_EXT_DIAG, CMD_CUSTOM_FACTORY_RESET,
    CMD_CUSTOM_FL_INSPECT, CMD_CUSTOM_FW_STATUS, CMD_CUSTOM_GLOBAL, CMD_CUSTOM_INFO,
    CMD_CUSTOM_LCD_LAYOUT, CMD_CUSTOM_LOOPER, CMD_CUSTOM_MIDI_CC_MAP, CMD_CUSTOM_MIDI_DIAG,
    CMD_CUSTOM_MIDI_STOMP,
    CMD_CUSTOM_NAM_DIAG, CMD_CUSTOM_PRESET_NAMES, CMD_CUSTOM_SCENES, CMD_CUSTOM_SCENE_SYNC,
    CMD_CUSTOM_SETLIST, CMD_CUSTOM_SLOT_NAMES, CMD_CUSTOM_SLOT_ROUTES, CMD_CUSTOM_TELEMETRY,
    CMD_CUSTOM_TUNER, CMD_CUSTOM_USER_FX, CMD_CUSTOM_WHITEBOX, CMD_DEVICE_INFO, CMD_FW_UPDATE_END,
    CMD_FW_UPDATE_REGION, CMD_FW_UPDATE_START, CMD_FX_PARAM, CMD_FX_POWER, CMD_FX_SELECT,
    CMD_PRESET_READ, CMD_PRESET_RENAME, CMD_PRESET_SAVE, CMD_SESSION_OPEN, CMD_SLOTS_ALT,
    CMD_SLOTS_CAB, CMD_SLOTS_NAM, CMD_SUITE_FW_HEAD, CMD_UPLOAD_ALT, CMD_UPLOAD_CAB,
    CMD_UPLOAD_NAM, CUSTOM_LCD_WIRE_LEN, CustomExtDiag, CustomFwInfo, CustomLcdLayout,
    CustomNamDiag, CustomTelemetry, DEVICE_ID_GP150,
    DrumState, FwUpdateStatus, GlobalSettings, MAX_SLOT_PARAMS, MODEL_SELECT_PARAM_IDX,
    PRESET_BPM_OFFSET, PRESET_EXT_PARAMS_OFFSET, PRESET_LEN,
    PRESET_SCHEMA_OFFSET, PRESET_SCHEMA_V3, PRESET_SCHEMA_V9, PRESET_SLOT_COUNT, PRESET_SLOT_MAX,
    PRESET_SLOT_MIN, PresetControlMap, PresetScenes, SCENE_COUNT, SLOT_LONG_NAME_LEN,
    SLOT_NAMES_WIRE_LEN, SceneSyncEvent, TunerState, crc8,
    decode_cstr, sanitize_model_display_name, step_param_value, CAB_IR_BANK, CAB_IR_BANK_TAPS,
    CAB_IR_SLOT_PARAM_IDX, MODEL_PARAM_IDX, NAM_BANK, NAM_GAIN_PARAM_IDX, NAM_IN_CAL_PARAM_IDX,
    NAM_SLOT_PARAM_IDX,
    default_params_for_effect, effect_category_from_id, effect_id_for_model, effect_model_from_id,
    effect_param_descs, is_model_select_param, migrate_legacy_preset_bytes, norm_to_param,
    normalize_preset_slot, preset_param_offset,
};
use crate::nam::OPNM_WIRE_LEN;

const BANK_CACHE_SLOTS: usize = 100;
const LIB_SLOTS: usize = 20;

const DSP_CMD_POWER: u16 = 0x0031;
const DSP_CMD_SELECT: u16 = 0x0032;
const DSP_CMD_PARAM: u16 = 0x0033;
const DSP_CMD_ORDER: u16 = 0x0034;

#[cfg(target_os = "none")]
struct SdramCustomLcdExtra(core::cell::UnsafeCell<[CustomLcdLayout; 2]>);
#[cfg(target_os = "none")]
unsafe impl Sync for SdramCustomLcdExtra {}
#[cfg(target_os = "none")]
#[unsafe(link_section = ".sdram_bss")]
static SDRAM_CUSTOM_LCD_EXTRA: SdramCustomLcdExtra = SdramCustomLcdExtra(
    core::cell::UnsafeCell::new([CustomLcdLayout::zeroed(), CustomLcdLayout::zeroed()]),
);

#[derive(Clone, Copy)]
pub struct LibSlotMeta {
    pub occupied: bool,
    pub name: [u8; 16],
}

impl LibSlotMeta {
    pub const fn empty() -> Self {
        Self {
            occupied: false,
            name: [0u8; 16],
        }
    }
}

#[cfg(target_os = "none")]
struct SdramBankPresets(core::cell::UnsafeCell<[[u8; PRESET_LEN]; BANK_CACHE_SLOTS]>);
#[cfg(target_os = "none")]
unsafe impl Sync for SdramBankPresets {}
#[cfg(target_os = "none")]
#[unsafe(link_section = ".sdram_bss")]
static SDRAM_BANK_PRESETS: SdramBankPresets =
    SdramBankPresets(core::cell::UnsafeCell::new([[0u8; PRESET_LEN]; BANK_CACHE_SLOTS]));

#[cfg(target_os = "none")]
struct SdramCabIrBank(core::cell::UnsafeCell<[[i16; CAB_IR_BANK_TAPS]; CAB_IR_BANK]>);
#[cfg(target_os = "none")]
unsafe impl Sync for SdramCabIrBank {}
#[cfg(target_os = "none")]
#[unsafe(link_section = ".sdram_bss")]
static SDRAM_CAB_IR_BANK: SdramCabIrBank =
    SdramCabIrBank(core::cell::UnsafeCell::new([[0i16; CAB_IR_BANK_TAPS]; CAB_IR_BANK]));

#[cfg(target_os = "none")]
struct SdramCabIrBankR(core::cell::UnsafeCell<[[i16; crate::CAB_STEREO_IR_TAPS]; CAB_IR_BANK]>);
#[cfg(target_os = "none")]
unsafe impl Sync for SdramCabIrBankR {}
#[cfg(target_os = "none")]
#[unsafe(link_section = ".sdram_bss")]
static SDRAM_CAB_IR_BANK_R: SdramCabIrBankR =
    SdramCabIrBankR(core::cell::UnsafeCell::new([[0i16; crate::CAB_STEREO_IR_TAPS]; CAB_IR_BANK]));

#[cfg(target_os = "none")]
struct SdramNamBank(core::cell::UnsafeCell<[[u8; OPNM_WIRE_LEN]; NAM_BANK]>);
#[cfg(target_os = "none")]
unsafe impl Sync for SdramNamBank {}
#[cfg(target_os = "none")]
#[unsafe(link_section = ".sdram_bss")]
static SDRAM_NAM_BANK: SdramNamBank =
    SdramNamBank(core::cell::UnsafeCell::new([[0u8; OPNM_WIRE_LEN]; NAM_BANK]));

#[cfg(target_os = "none")]
struct SdramSlotMetaBank(core::cell::UnsafeCell<[LibSlotMeta; LIB_SLOTS]>);
#[cfg(target_os = "none")]
unsafe impl Sync for SdramSlotMetaBank {}
#[cfg(target_os = "none")]
#[unsafe(link_section = ".sdram_bss")]
static SDRAM_CAB_SLOTS: SdramSlotMetaBank =
    SdramSlotMetaBank(core::cell::UnsafeCell::new([LibSlotMeta::empty(); LIB_SLOTS]));
#[cfg(target_os = "none")]
#[unsafe(link_section = ".sdram_bss")]
static SDRAM_NAM_SLOTS: SdramSlotMetaBank =
    SdramSlotMetaBank(core::cell::UnsafeCell::new([LibSlotMeta::empty(); LIB_SLOTS]));
#[cfg(target_os = "none")]
#[unsafe(link_section = ".sdram_bss")]
static SDRAM_ALT_SLOTS: SdramSlotMetaBank =
    SdramSlotMetaBank(core::cell::UnsafeCell::new([LibSlotMeta::empty(); LIB_SLOTS]));

#[cfg(target_os = "none")]
struct SdramNamLongNames(core::cell::UnsafeCell<[[u8; SLOT_LONG_NAME_LEN]; NAM_BANK]>);
#[cfg(target_os = "none")]
unsafe impl Sync for SdramNamLongNames {}
#[cfg(target_os = "none")]
#[unsafe(link_section = ".sdram_bss")]
static SDRAM_NAM_LONG_NAMES: SdramNamLongNames =
    SdramNamLongNames(core::cell::UnsafeCell::new([[0u8; SLOT_LONG_NAME_LEN]; NAM_BANK]));

#[cfg(target_os = "none")]
struct SdramCabLongNames(core::cell::UnsafeCell<[[u8; SLOT_LONG_NAME_LEN]; CAB_IR_BANK]>);
#[cfg(target_os = "none")]
unsafe impl Sync for SdramCabLongNames {}
#[cfg(target_os = "none")]
#[unsafe(link_section = ".sdram_bss")]
static SDRAM_CAB_LONG_NAMES: SdramCabLongNames =
    SdramCabLongNames(core::cell::UnsafeCell::new([[0u8; SLOT_LONG_NAME_LEN]; CAB_IR_BANK]));

#[cfg(target_os = "none")]
struct SdramBankMidiCfg(core::cell::UnsafeCell<[PresetMidiConfig; BANK_CACHE_SLOTS]>);
#[cfg(target_os = "none")]
unsafe impl Sync for SdramBankMidiCfg {}
#[cfg(target_os = "none")]
#[unsafe(link_section = ".sdram_bss")]
static SDRAM_BANK_MIDI_CFG: SdramBankMidiCfg =
    SdramBankMidiCfg(core::cell::UnsafeCell::new([PresetMidiConfig::zeroed(); BANK_CACHE_SLOTS]));

#[cfg(target_os = "none")]
struct SdramBankCtrlMaps(core::cell::UnsafeCell<[PresetControlMap; BANK_CACHE_SLOTS]>);
#[cfg(target_os = "none")]
unsafe impl Sync for SdramBankCtrlMaps {}
#[cfg(target_os = "none")]
#[unsafe(link_section = ".sdram_bss")]
static SDRAM_BANK_CTRL_MAPS: SdramBankCtrlMaps =
    SdramBankCtrlMaps(core::cell::UnsafeCell::new([PresetControlMap::zeroed(); BANK_CACHE_SLOTS]));

#[cfg(target_os = "none")]
struct SdramBankScenes(core::cell::UnsafeCell<[PresetScenes; BANK_CACHE_SLOTS]>);
#[cfg(target_os = "none")]
unsafe impl Sync for SdramBankScenes {}
#[cfg(target_os = "none")]
#[unsafe(link_section = ".sdram_bss")]
static SDRAM_BANK_SCENES: SdramBankScenes =
    SdramBankScenes(core::cell::UnsafeCell::new([PresetScenes::zeroed(); BANK_CACHE_SLOTS]));

#[cfg(target_os = "none")]
struct SdramBulkAssetBuf(core::cell::UnsafeCell<[u8; BULK_ASSET_MAX_LEN]>);
#[cfg(target_os = "none")]
unsafe impl Sync for SdramBulkAssetBuf {}
#[cfg(target_os = "none")]
#[unsafe(link_section = ".sdram_bss")]
static SDRAM_BULK_ASSET_BUF: SdramBulkAssetBuf =
    SdramBulkAssetBuf(core::cell::UnsafeCell::new([0u8; BULK_ASSET_MAX_LEN]));

#[cfg(target_os = "none")]
struct SdramBulkUserFxBuf(core::cell::UnsafeCell<[u8; crate::USER_FX_MAX_BYTES]>);
#[cfg(target_os = "none")]
unsafe impl Sync for SdramBulkUserFxBuf {}
#[cfg(target_os = "none")]
#[unsafe(link_section = ".sdram_bss")]
static SDRAM_BULK_USER_FX_BUF: SdramBulkUserFxBuf =
    SdramBulkUserFxBuf(core::cell::UnsafeCell::new([0u8; crate::USER_FX_MAX_BYTES]));

#[cfg(target_os = "none")]
struct SdramCabNamOpnm(core::cell::UnsafeCell<[u8; OPNM_WIRE_LEN]>);
#[cfg(target_os = "none")]
unsafe impl Sync for SdramCabNamOpnm {}
#[cfg(target_os = "none")]
#[unsafe(link_section = ".sdram_bss")]
static SDRAM_CAB_NAM_OPNM: SdramCabNamOpnm =
    SdramCabNamOpnm(core::cell::UnsafeCell::new([0u8; OPNM_WIRE_LEN]));

/// Pre-staged SDRAM NAM engine slot for gapless `S1..S4` scene switching (zero flash read / prewarm stall).
pub struct SceneNamSlot {
    pub valid: bool,
    pub nam_bank_idx: u8,
    pub weight_crc32: u32,
    pub engine: crate::nam::NamA2LiteEngine,
}

impl SceneNamSlot {
    pub const fn zeroed() -> Self {
        Self {
            valid: false,
            nam_bank_idx: 0xFF,
            weight_crc32: 0,
            engine: crate::nam::NamA2LiteEngine::zeroed(),
        }
    }
}

#[cfg(target_os = "none")]
struct SdramSceneNamCache(core::cell::UnsafeCell<[SceneNamSlot; SCENE_COUNT]>);
#[cfg(target_os = "none")]
unsafe impl Sync for SdramSceneNamCache {}
#[cfg(target_os = "none")]
#[unsafe(link_section = ".sdram_bss")]
static SDRAM_SCENE_NAM_CACHE: SdramSceneNamCache = SdramSceneNamCache(core::cell::UnsafeCell::new([
    SceneNamSlot::zeroed(),
    SceneNamSlot::zeroed(),
    SceneNamSlot::zeroed(),
    SceneNamSlot::zeroed(),
]));

/// Outcome summary produced by `FwNode::process_midi_message`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MidiProcessOutcome {
    pub handled: bool,
    pub switched_preset: bool,
    pub dirty_preset: bool,
    pub dirty_global: bool,
    pub need_ui_redraw: bool,
    pub feedback_len: u8,
    pub feedback: [u8; 3],
}

/// Complete fixed-memory custom GP-150 firmware state machine (`FwNode`).
///
/// Shared identically by the bare-metal ARM Cortex-M7F firmware binary (`opengp150-fw`)
/// and the desktop `opengp150` virtual custom-firmware link.
pub struct FwNode {
    pub dsp: DspEngine,
    pub spi_tx_ring: ByteRing,
    pub spi_rx_ring: ByteRing,
    pub spi_tx_frames: u32,
    pub spi_rx_frames: u32,
    pub midi_rx_packets: u32,
    pub midi_tx_packets: u32,

    pub active_slot: u16,
    pub active_preset: [u8; PRESET_LEN],
    #[cfg(not(target_os = "none"))]
    bank_presets: [[u8; PRESET_LEN]; BANK_CACHE_SLOTS],

    #[cfg(not(target_os = "none"))]
    pub cab_slots: [LibSlotMeta; LIB_SLOTS],
    #[cfg(not(target_os = "none"))]
    pub nam_slots: [LibSlotMeta; LIB_SLOTS],
    #[cfg(not(target_os = "none"))]
    pub alt_slots: [LibSlotMeta; LIB_SLOTS],
    #[cfg(not(target_os = "none"))]
    pub nam_long_names: [[u8; SLOT_LONG_NAME_LEN]; NAM_BANK],
    #[cfg(not(target_os = "none"))]
    pub cab_long_names: [[u8; SLOT_LONG_NAME_LEN]; CAB_IR_BANK],
    /// User Cab IR bank (24-bit WAV taps stored as Q15 `i16`), selectable from the CAB / Amp Mix block.
    #[cfg(not(target_os = "none"))]
    cab_ir_bank: [[i16; CAB_IR_BANK_TAPS]; CAB_IR_BANK],
    #[cfg(not(target_os = "none"))]
    cab_ir_bank_r: [[i16; crate::CAB_STEREO_IR_TAPS]; CAB_IR_BANK],
    cab_ir_len: [u16; CAB_IR_BANK],
    cab_ir_stereo: [bool; CAB_IR_BANK],
    cab_nam_slot: Option<usize>,
    #[cfg(not(target_os = "none"))]
    cab_nam_opnm: Option<alloc::boxed::Box<[u8; OPNM_WIRE_LEN]>>,
    pub pending_scene_asset_sync: bool,
    /// User NAM A2 Lite model bank (`OPNM` wire images), selectable from the NAM / Amp Mix block.
    #[cfg(not(target_os = "none"))]
    nam_bank: [[u8; OPNM_WIRE_LEN]; NAM_BANK],
    nam_bank_ok: [bool; NAM_BANK],
    loaded_cab_slot: Option<usize>,
    loaded_nam_slot: Option<usize>,
    loaded_nam_b_slot: Option<usize>,
    pub dirty_cab_mask: u16,
    pub dirty_nam_mask: u16,
    pub dirty_save_slot: Option<u16>,
    pub flash_diag: [u8; 16],
    pub boot_diag: [u8; 16],
    pub last_fault: [u8; crate::FAULT_DUMP_WIRE_LEN],
    pub clear_fault_requested: bool,
    pub audio_diag: [u8; 32],
    pub bt_diag: [u8; 32],
    pub bt_corr: [i8; 3],
    pub bt_corr_valid: bool,
    pub bt_enabled_req: Option<bool>,
    pub pmu_raw: [u8; 8],
    pub pmu_raw_len: u8,
    pub pmu_status: u8,
    pub pmu_flags: u8,
    pub pmu_aux: u16,
    pub pmu_tx: u16,
    pub pmu_ack: u16,
    pub bat_adc_raw: u16,
    pub bat_mv: u16,
    pub pmu_chg_state: u8,
    pub pmu_raw_soc: u8,
    pub pmu_ocv_mv: u16,
    pub pmu_filt_mv: u16,
    pub pmu_chg_ma: i16,
    pub exp1_raw: u16,
    pub exp2_raw: u16,
    pub exp1_b_active: bool,
    pub exp1_last_pct: u8,
    pub exp1_a_frozen_pct: u8,
    pub exp1_disengage_blocks: u16,
    pub exp2_disengage_blocks: u16,
    pub pending_exp_disengage_mask: u16,
    pub dirty_factory_reset: Option<u8>,
    /// When `true`, factory-default initialization seeds `P001` with the `Punky` opening preset (set by device firmware).
    pub seed_opening_preset: bool,
    pub dirty_setlist_save: Option<u8>,
    pub dirty_user_fx_mask: u8,
    pub erase_user_fx_mask: u8,
    pub user_fx_cache_flush: Option<unsafe fn(usize, usize)>,
    #[cfg(target_os = "none")]
    setlist_bank_ptr: usize,
    #[cfg(not(target_os = "none"))]
    pub setlist_bank: crate::SetlistBank,

    pub global: GlobalSettings,
    pub custom_lcd: CustomLcdLayout,
    #[cfg(not(target_os = "none"))]
    custom_lcd_extra: [CustomLcdLayout; 2],
    pub pending_lcd_layout_save: bool,
    pub pending_lcd_view_activate: bool,
    pub tuner: TunerState,
    pub drum: DrumState,
    pub ctrl_map: PresetControlMap,
    #[cfg(not(target_os = "none"))]
    bank_ctrl_maps: [PresetControlMap; BANK_CACHE_SLOTS],
    pub midi_cfg: PresetMidiConfig,
    #[cfg(not(target_os = "none"))]
    bank_midi_cfgs: [PresetMidiConfig; BANK_CACHE_SLOTS],
    pub active_scenes: PresetScenes,
    #[cfg(not(target_os = "none"))]
    bank_scenes: [PresetScenes; BANK_CACHE_SLOTS],
    /// Set by `select_scene_rt()` whenever the active scene changes so firmware can push an
    /// unsolicited `CMD_CUSTOM_SCENE_SYNC` (`0x330E1`) notification over USB & BLE.
    scene_sync_pending: bool,
    pub looper: HardwareLooper,
    looper_buf_l_ptr: usize,
    looper_buf_l_len: usize,
    looper_buf_r_ptr: usize,
    looper_buf_r_len: usize,
    looper_undo_l_ptr: usize,
    looper_undo_l_len: usize,
    looper_undo_r_ptr: usize,
    looper_undo_r_len: usize,
    #[cfg(not(target_os = "none"))]
    looper_host_buf_l: alloc::vec::Vec<i16>,
    #[cfg(not(target_os = "none"))]
    looper_host_undo_l: alloc::vec::Vec<i16>,
    pub midi_router: MidiRouter,
    pub last_tap_ms: u32,
    tap_active: bool,
    tap_intervals_ms: [u16; 3],
    tap_count: u8,
    pub fw_status: FwUpdateStatus,
    pub battery_pct: u8,
    pub battery_charging: bool,
    pub codec_regs: [u8; 4],
    pub mute_gpio_state: u8,
    pub defer_nam_prewarm: bool,
    /// Edit-screen GR meter slot requested by Host Suite (`0` = inactive, `1..=12` = block slot + 1).
    pub host_gr_slot_p1: u8,
    /// Edit-screen GR meter slot active on GP-150 LCD (`0` = inactive, `1..=12` = block slot + 1).
    pub lcd_gr_slot_p1: u8,
    /// CRC-16 digest of the active preset when last loaded or explicitly saved.
    saved_preset_hash: u16,
    saved_preset_valid: bool,
    fw_crc16_acc: u16,
    fw_wire_prefix_left: u8,
    fw_wire_prefix_bad: bool,
    pub bulk: BulkTransferEngine,
    #[cfg(not(target_os = "none"))]
    pub bulk_asset_buf: [u8; BULK_ASSET_MAX_LEN],
    #[cfg(not(target_os = "none"))]
    pub bulk_user_fx_buf: alloc::vec::Vec<u8>,
    pub bulk_commit_pending: bool,
    pub bulk_reboot_requested: bool,
    pub hw_deferred_bulk_flash: bool,
    #[cfg(target_os = "none")]
    ota_stage_ptr: usize,
    #[cfg(target_os = "none")]
    ota_stage_len: usize,
    #[cfg(not(target_os = "none"))]
    ota_stage_host: alloc::vec::Vec<u8>,
    #[cfg(not(target_os = "none"))]
    scene_nam_cache: Option<alloc::boxed::Box<[SceneNamSlot; SCENE_COUNT]>>,
}

impl Default for FwNode {
    fn default() -> Self {
        let mut node = Self::new();
        node.init_defaults();
        node
    }
}

impl FwNode {
    /// Zero-initialized `const` constructor so static bare-metal instances sit strictly in `.bss`.
    pub const fn new() -> Self {
        Self {
            dsp: DspEngine::zeroed(),
            spi_tx_ring: ByteRing::new(),
            spi_rx_ring: ByteRing::new(),
            spi_tx_frames: 0,
            spi_rx_frames: 0,
            midi_rx_packets: 0,
            midi_tx_packets: 0,
            active_slot: PRESET_SLOT_MIN,
            active_preset: [0u8; PRESET_LEN],
            #[cfg(not(target_os = "none"))]
            bank_presets: [[0u8; PRESET_LEN]; BANK_CACHE_SLOTS],
            #[cfg(not(target_os = "none"))]
            cab_slots: [LibSlotMeta::empty(); LIB_SLOTS],
            #[cfg(not(target_os = "none"))]
            nam_slots: [LibSlotMeta::empty(); LIB_SLOTS],
            #[cfg(not(target_os = "none"))]
            alt_slots: [LibSlotMeta::empty(); LIB_SLOTS],
            #[cfg(not(target_os = "none"))]
            nam_long_names: [[0u8; SLOT_LONG_NAME_LEN]; NAM_BANK],
            #[cfg(not(target_os = "none"))]
            cab_long_names: [[0u8; SLOT_LONG_NAME_LEN]; CAB_IR_BANK],
            #[cfg(not(target_os = "none"))]
            cab_ir_bank: [[0i16; CAB_IR_BANK_TAPS]; CAB_IR_BANK],
            #[cfg(not(target_os = "none"))]
            cab_ir_bank_r: [[0i16; crate::CAB_STEREO_IR_TAPS]; CAB_IR_BANK],
            cab_ir_len: [0u16; CAB_IR_BANK],
            cab_ir_stereo: [false; CAB_IR_BANK],
            cab_nam_slot: None,
            #[cfg(not(target_os = "none"))]
            cab_nam_opnm: None,
            pending_scene_asset_sync: false,
            #[cfg(not(target_os = "none"))]
            nam_bank: [[0u8; OPNM_WIRE_LEN]; NAM_BANK],
            nam_bank_ok: [false; NAM_BANK],
            loaded_cab_slot: None,
            loaded_nam_slot: None,
            loaded_nam_b_slot: None,
            dirty_cab_mask: 0,
            dirty_nam_mask: 0,
            dirty_save_slot: None,
            flash_diag: [0u8; 16],
            boot_diag: [0u8; 16],
            last_fault: [0u8; crate::FAULT_DUMP_WIRE_LEN],
            clear_fault_requested: false,
            audio_diag: [0u8; 32],
            bt_diag: [0u8; 32],
            bt_corr: [0; 3],
            bt_corr_valid: false,
            bt_enabled_req: None,
            pmu_raw: [0; 8],
            pmu_raw_len: 0,
            pmu_status: 0,
            pmu_flags: 0,
            pmu_aux: 0,
            pmu_tx: 0,
            pmu_ack: 0,
            bat_adc_raw: 0,
            bat_mv: 0,
            pmu_chg_state: 0,
            pmu_raw_soc: 255,
            pmu_ocv_mv: 0,
            pmu_filt_mv: 0,
            pmu_chg_ma: crate::pmu::CHG_MA_UNAVAILABLE,
            exp1_raw: 0xFFFF,
            exp2_raw: 0xFFFF,
            exp1_b_active: false,
            exp1_last_pct: 100,
            exp1_a_frozen_pct: 100,
            exp1_disengage_blocks: 0,
            exp2_disengage_blocks: 0,
            pending_exp_disengage_mask: 0,
            dirty_factory_reset: None,
            seed_opening_preset: false,
            dirty_setlist_save: None,
            dirty_user_fx_mask: 0,
            erase_user_fx_mask: 0,
            user_fx_cache_flush: None,
            #[cfg(target_os = "none")]
            setlist_bank_ptr: 0,
            #[cfg(not(target_os = "none"))]
            setlist_bank: crate::SetlistBank::empty(),
            global: GlobalSettings::zeroed(),
            custom_lcd: CustomLcdLayout::zeroed(),
            #[cfg(not(target_os = "none"))]
            custom_lcd_extra: [CustomLcdLayout::zeroed(), CustomLcdLayout::zeroed()],
            pending_lcd_layout_save: false,
            pending_lcd_view_activate: false,
            tuner: TunerState::zeroed(),
            drum: DrumState::zeroed(),
            ctrl_map: PresetControlMap::zeroed(),
            #[cfg(not(target_os = "none"))]
            bank_ctrl_maps: [PresetControlMap::zeroed(); BANK_CACHE_SLOTS],
            midi_cfg: PresetMidiConfig::zeroed(),
            #[cfg(not(target_os = "none"))]
            bank_midi_cfgs: [PresetMidiConfig::zeroed(); BANK_CACHE_SLOTS],
            active_scenes: PresetScenes::zeroed(),
            #[cfg(not(target_os = "none"))]
            bank_scenes: [PresetScenes::zeroed(); BANK_CACHE_SLOTS],
            scene_sync_pending: false,
            looper: HardwareLooper::new(),
            looper_buf_l_ptr: 0,
            looper_buf_l_len: 0,
            looper_buf_r_ptr: 0,
            looper_buf_r_len: 0,
            looper_undo_l_ptr: 0,
            looper_undo_l_len: 0,
            looper_undo_r_ptr: 0,
            looper_undo_r_len: 0,
            #[cfg(not(target_os = "none"))]
            looper_host_buf_l: alloc::vec::Vec::new(),
            #[cfg(not(target_os = "none"))]
            looper_host_undo_l: alloc::vec::Vec::new(),
            midi_router: MidiRouter::new(),
            last_tap_ms: 0,
            tap_active: false,
            tap_intervals_ms: [0; 3],
            tap_count: 0,
            fw_status: FwUpdateStatus::zeroed(),
            battery_pct: 255,
            battery_charging: false,
            codec_regs: [0xFF; 4],
            mute_gpio_state: 0,
            defer_nam_prewarm: false,
            host_gr_slot_p1: 0,
            lcd_gr_slot_p1: 0,
            saved_preset_hash: 0,
            saved_preset_valid: false,
            fw_crc16_acc: 0,
            fw_wire_prefix_left: 0,
            fw_wire_prefix_bad: false,
            bulk: BulkTransferEngine::new(),
            #[cfg(not(target_os = "none"))]
            bulk_asset_buf: [0u8; BULK_ASSET_MAX_LEN],
            #[cfg(not(target_os = "none"))]
            bulk_user_fx_buf: alloc::vec::Vec::new(),
            bulk_commit_pending: false,
            bulk_reboot_requested: false,
            hw_deferred_bulk_flash: false,
            #[cfg(target_os = "none")]
            ota_stage_ptr: 0,
            #[cfg(target_os = "none")]
            ota_stage_len: 0,
            #[cfg(not(target_os = "none"))]
            ota_stage_host: alloc::vec::Vec::new(),
            #[cfg(not(target_os = "none"))]
            scene_nam_cache: None,
        }
    }

    #[cfg(target_os = "none")]
    pub unsafe fn attach_ota_stage_buf(&mut self, buf: &'static mut [u8]) {
        self.ota_stage_ptr = buf.as_mut_ptr() as usize;
        self.ota_stage_len = buf.len();
    }

    pub fn ota_stage_slice(&self) -> &[u8] {
        let len = self.bulk.total_len as usize;
        #[cfg(target_os = "none")]
        {
            if self.ota_stage_ptr == 0 || len > self.ota_stage_len {
                &[]
            } else {
                unsafe { core::slice::from_raw_parts(self.ota_stage_ptr as *const u8, len) }
            }
        }
        #[cfg(not(target_os = "none"))]
        {
            if len <= self.ota_stage_host.len() {
                &self.ota_stage_host[..len]
            } else {
                &[]
            }
        }
    }

    fn ota_stage_cap(&self) -> usize {
        #[cfg(target_os = "none")]
        {
            self.ota_stage_len
        }
        #[cfg(not(target_os = "none"))]
        {
            crate::BULK_OTA_MAX_LEN
        }
    }

    pub fn init_defaults(&mut self) {
        self.dsp.reset_defaults();
        self.global = GlobalSettings::defaults();
        self.tuner = TunerState::default();
        self.drum = DrumState::default();
        self.ctrl_map = PresetControlMap::default();
        for cm in self.bank_ctrl_maps_mut().iter_mut() {
            *cm = PresetControlMap::default();
        }
        self.midi_cfg = PresetMidiConfig::defaults();
        for cfg in self.bank_midi_cfgs_mut().iter_mut() {
            *cfg = PresetMidiConfig::defaults();
        }
        self.midi_router = MidiRouter::new();
        self.last_tap_ms = 0;
        self.tap_active = false;
        self.tap_intervals_ms = [0; 3];
        self.tap_count = 0;
        self.fw_status = FwUpdateStatus::zeroed();
        // Real hardware starts at 255 (Calibrating) until BatterySocTracker settles; host demo/virtual stays 100%.
        self.battery_pct = if cfg!(target_os = "none") { 255 } else { 100 };
        self.battery_charging = false;
        self.host_gr_slot_p1 = 0;
        self.lcd_gr_slot_p1 = 0;
        crate::dsp::set_gr_meter_active(false);
        self.fw_crc16_acc = 0xFFFF;
        self.fw_wire_prefix_left = 0;
        self.fw_wire_prefix_bad = false;
        self.bulk.abort();
        self.bulk_commit_pending = false;
        self.bulk_reboot_requested = false;
        *self.cab_slots_mut() = [LibSlotMeta::empty(); LIB_SLOTS];
        *self.nam_slots_mut() = [LibSlotMeta::empty(); LIB_SLOTS];
        *self.alt_slots_mut() = [LibSlotMeta::empty(); LIB_SLOTS];
        *self.nam_long_names_mut() = [[0u8; SLOT_LONG_NAME_LEN]; NAM_BANK];
        *self.cab_long_names_mut() = [[0u8; SLOT_LONG_NAME_LEN]; CAB_IR_BANK];
        self.exp1_b_active = false;
        self.exp1_last_pct = 100;
        self.exp1_a_frozen_pct = 100;
        self.exp1_disengage_blocks = 0;
        self.exp2_disengage_blocks = 0;
        self.pending_exp_disengage_mask = 0;
        self.cab_ir_len.fill(0);
        self.cab_ir_stereo.fill(false);
        self.cab_nam_slot = None;
        #[cfg(not(target_os = "none"))]
        {
            self.cab_nam_opnm = None;
        }
        self.pending_scene_asset_sync = false;
        self.exp1_raw = 0xFFFF;
        self.exp2_raw = 0xFFFF;
        self.codec_regs = [0xFF; 4];
        self.pmu_raw_soc = 255;
        self.pmu_chg_ma = crate::pmu::CHG_MA_UNAVAILABLE;
        self.invalidate_scene_nam_cache();
        self.nam_bank_ok.fill(false);
        self.loaded_cab_slot = None;
        self.loaded_nam_slot = None;
        self.loaded_nam_b_slot = None;
        self.dirty_cab_mask = 0;
        self.dirty_nam_mask = 0;
        self.dirty_save_slot = None;
        self.dirty_factory_reset = None;
        self.dirty_setlist_save = None;
        self.dirty_user_fx_mask = 0;
        self.erase_user_fx_mask = 0;
        #[cfg(not(target_os = "none"))]
        {
            self.setlist_bank = crate::SetlistBank::defaults();
        }
        self.bt_enabled_req = None;
        self.custom_lcd = CustomLcdLayout::default_for_screen(crate::CUSTOM_LCD_SCREEN_HOME);
        *self.custom_lcd_screen_mut(crate::CUSTOM_LCD_SCREEN_FX_EDIT) =
            CustomLcdLayout::default_for_screen(crate::CUSTOM_LCD_SCREEN_FX_EDIT);
        *self.custom_lcd_screen_mut(crate::CUSTOM_LCD_SCREEN_STOMP) =
            CustomLcdLayout::default_for_screen(crate::CUSTOM_LCD_SCREEN_STOMP);
        self.pending_lcd_layout_save = false;
        self.pending_lcd_view_activate = false;
        self.write_preset_snapshot(PRESET_SLOT_MIN, b"OpenGP150 Clean");
        let base_scenes = PresetScenes::from_preset_bytes(&self.active_preset);
        self.active_scenes = base_scenes;
        let active_copy = self.active_preset;
        let bank_presets = self.bank_presets_mut();
        for i in (PRESET_SLOT_MIN as usize)..=(PRESET_SLOT_MAX as usize) {
            let mut tmp = active_copy;
            tmp[4..6].copy_from_slice(&(i as u16).to_le_bytes());
            tmp[0x2c..0x3c].fill(0);
            let label = b"OpenGP150 Bank";
            tmp[0x2c..0x2c + label.len()].copy_from_slice(label);
            if i == PRESET_SLOT_MIN as usize {
                tmp = active_copy;
            }
            bank_presets[i] = tmp;
        }
        for bs in self.bank_scenes_mut().iter_mut() {
            *bs = base_scenes;
        }
        if self.seed_opening_preset {
            self.apply_factory_opening_preset();
        }
        self.looper.init_defaults();
        self.sync_dsp_from_active();
        self.mark_preset_saved();
    }

    /// Factory opening preset (`P001`, "Punky"): parallel dual-amp rhythm tone (Brit Stack 800 + Dual Tread Ch3)
    /// with gate, built-in dual-mic 4x12 (Dyn 57 + Rib 121), tight studio EQ and compact room.
    /// Only seeded when presets are initialized from factory defaults (blank flash or explicit factory reset);
    /// presets restored from flash always win, so a user's own saved P001 is never replaced.
    pub fn apply_factory_opening_preset(&mut self) {
        fn put(dsp: &mut crate::dsp::DspEngine, slot: usize, id: u32, on: bool, p: &[(usize, f32)]) {
            let s = &mut dsp.slots[slot];
            s.effect_id = id;
            s.params = crate::default_params_for_effect(id, slot);
            for &(i, v) in p {
                s.params[i] = v;
            }
            s.enabled = on;
        }
        for s in self.dsp.slots.iter_mut() {
            s.enabled = false;
        }
        put(&mut self.dsp, 2, 0xE402_000B, false, &[(0, 0.0), (1, 62.0), (2, 72.0)]);
        put(
            &mut self.dsp,
            4,
            0xE40C_0001,
            true,
            &[
                (0, 2.0), (1, 66.0), (2, 58.0), (3, 64.0), (4, 72.0), (5, 62.0),
                (6, 7.0), (7, 70.0), (8, 58.0), (9, 68.0), (10, 48.0), (11, 64.0),
                (12, 50.0), (13, 0.0), (14, 0.0), (15, 0.0),
            ],
        );
        put(
            &mut self.dsp,
            5,
            0xE405_0001,
            true,
            &[(0, -50.0), (1, 45.0), (2, 4.0), (3, 0.0), (4, -60.0)],
        );
        put(
            &mut self.dsp,
            6,
            0xE406_0001,
            true,
            &[
                (0, 58.0), (1, 72.0), (2, 9500.0), (3, 0.0), (4, 88.0), (5, 68.0), (6, 3.0),
                (7, 0.0), (8, 22.0), (9, 12.0), (10, 1.0), (11, 32.0), (12, 18.0), (13, 0.0),
                (14, 14.0), (15, 0.0),
            ],
        );
        put(
            &mut self.dsp,
            7,
            0xE407_0001,
            true,
            &[
                (0, 70.0), (1, 140.0), (2, 1.4), (3, 1.0), (4, 380.0), (5, -0.8), (6, 1.3),
                (7, 1650.0), (8, 1.6), (9, 1.1), (10, 3600.0), (11, 0.8), (12, 1.4),
                (13, 7800.0), (14, -1.2), (15, 0.9), (16, 11000.0), (17, 0.0),
            ],
        );
        put(&mut self.dsp, 8, 0xE408_0001, false, &[(0, 38.0), (1, 0.85), (2, 52.0)]);
        put(
            &mut self.dsp,
            9,
            0xE409_0001,
            false,
            &[(0, 22.0), (1, 28.0), (2, 340.0), (4, 150.0), (5, 5500.0)],
        );
        put(
            &mut self.dsp,
            10,
            0xE40A_0001,
            true,
            &[(0, 8.0), (1, 520.0), (2, 12.0), (3, 5200.0), (7, 180.0), (8, 6800.0), (15, 1.0)],
        );
        put(&mut self.dsp, 11, 0xE40B_0000, true, &[(0, 78.0)]);
        self.dsp.order = [5, 0, 1, 2, 3, 4, 6, 7, 8, 9, 10, 11];
        self.write_preset_snapshot(PRESET_SLOT_MIN, b"Punky");
        let p1 = self.active_preset;
        self.bank_presets_mut()[PRESET_SLOT_MIN as usize] = p1;
        let p1_scenes = PresetScenes::from_preset_bytes(&p1);
        self.active_scenes = p1_scenes;
        self.bank_scenes_mut()[PRESET_SLOT_MIN as usize] = p1_scenes;
    }

    fn write_preset_snapshot(&mut self, slot: u16, name: &[u8]) {
        self.active_slot = slot;
        self.active_preset.fill(0);
        self.active_preset[0..2].copy_from_slice(&0x3011u16.to_le_bytes());
        self.active_preset[4..6].copy_from_slice(&slot.to_le_bytes());
        self.active_preset[8..10].copy_from_slice(&0x3010u16.to_le_bytes());
        self.active_preset[12..14].copy_from_slice(&DEVICE_ID_GP150.to_le_bytes());
        self.active_preset[PRESET_SCHEMA_OFFSET..PRESET_SCHEMA_OFFSET + 2]
            .copy_from_slice(&PRESET_SCHEMA_V9.to_le_bytes());
        self.active_preset[PRESET_BPM_OFFSET..PRESET_BPM_OFFSET + 2]
            .copy_from_slice(&self.dsp.tempo_bpm.to_le_bytes());
        let n = name.len().min(16);
        self.active_preset[0x2c..0x2c + n].copy_from_slice(&name[..n]);
        for (dst, &r) in self.active_preset[0x6c..0x78].iter_mut().zip(self.dsp.routes.iter()) {
            *dst = r.min(2);
        }
        self.active_preset[0x78..0x84].copy_from_slice(&self.dsp.order);

        for (i, s) in self.dsp.slots.iter().enumerate() {
            let base = 0x84 + i * 0x44;
            self.active_preset[base] = u8::from(s.enabled);
            self.active_preset[base + 4..base + 8].copy_from_slice(&s.effect_id.to_le_bytes());
            for (p_idx, &val) in s.params.iter().enumerate() {
                let off = preset_param_offset(i, p_idx);
                self.active_preset[off..off + 4].copy_from_slice(&val.to_le_bytes());
            }
        }
    }

    fn preset_saved_bpm(&self) -> u16 {
        let p_bpm = u16::from_le_bytes([
            self.active_preset[PRESET_BPM_OFFSET],
            self.active_preset[PRESET_BPM_OFFSET + 1],
        ]);
        if (40..=250).contains(&p_bpm) {
            p_bpm
        } else {
            120
        }
    }

    #[inline]
    pub fn cab_slots_ref(&self) -> &[LibSlotMeta; LIB_SLOTS] {
        #[cfg(target_os = "none")]
        unsafe { &*SDRAM_CAB_SLOTS.0.get() }
        #[cfg(not(target_os = "none"))]
        { &self.cab_slots }
    }
    #[inline]
    pub fn cab_slots_mut(&mut self) -> &mut [LibSlotMeta; LIB_SLOTS] {
        #[cfg(target_os = "none")]
        unsafe { &mut *SDRAM_CAB_SLOTS.0.get() }
        #[cfg(not(target_os = "none"))]
        { &mut self.cab_slots }
    }
    #[inline]
    pub fn nam_slots_ref(&self) -> &[LibSlotMeta; LIB_SLOTS] {
        #[cfg(target_os = "none")]
        unsafe { &*SDRAM_NAM_SLOTS.0.get() }
        #[cfg(not(target_os = "none"))]
        { &self.nam_slots }
    }
    #[inline]
    pub fn nam_slots_mut(&mut self) -> &mut [LibSlotMeta; LIB_SLOTS] {
        #[cfg(target_os = "none")]
        unsafe { &mut *SDRAM_NAM_SLOTS.0.get() }
        #[cfg(not(target_os = "none"))]
        { &mut self.nam_slots }
    }
    #[inline]
    pub fn alt_slots_mut(&mut self) -> &mut [LibSlotMeta; LIB_SLOTS] {
        #[cfg(target_os = "none")]
        unsafe { &mut *SDRAM_ALT_SLOTS.0.get() }
        #[cfg(not(target_os = "none"))]
        { &mut self.alt_slots }
    }
    #[inline]
    pub fn alt_slots_ref(&self) -> &[LibSlotMeta; LIB_SLOTS] {
        #[cfg(target_os = "none")]
        unsafe { &*SDRAM_ALT_SLOTS.0.get() }
        #[cfg(not(target_os = "none"))]
        { &self.alt_slots }
    }
    #[inline]
    pub fn nam_long_names_ref(&self) -> &[[u8; SLOT_LONG_NAME_LEN]; NAM_BANK] {
        #[cfg(target_os = "none")]
        unsafe { &*SDRAM_NAM_LONG_NAMES.0.get() }
        #[cfg(not(target_os = "none"))]
        { &self.nam_long_names }
    }
    #[inline]
    pub fn nam_long_names_mut(&mut self) -> &mut [[u8; SLOT_LONG_NAME_LEN]; NAM_BANK] {
        #[cfg(target_os = "none")]
        unsafe { &mut *SDRAM_NAM_LONG_NAMES.0.get() }
        #[cfg(not(target_os = "none"))]
        { &mut self.nam_long_names }
    }
    #[inline]
    pub fn cab_long_names_ref(&self) -> &[[u8; SLOT_LONG_NAME_LEN]; CAB_IR_BANK] {
        #[cfg(target_os = "none")]
        unsafe { &*SDRAM_CAB_LONG_NAMES.0.get() }
        #[cfg(not(target_os = "none"))]
        { &self.cab_long_names }
    }
    #[inline]
    pub fn cab_long_names_mut(&mut self) -> &mut [[u8; SLOT_LONG_NAME_LEN]; CAB_IR_BANK] {
        #[cfg(target_os = "none")]
        unsafe { &mut *SDRAM_CAB_LONG_NAMES.0.get() }
        #[cfg(not(target_os = "none"))]
        { &mut self.cab_long_names }
    }

    pub fn sync_dsp_from_active(&mut self) {
        let legacy_schema = u16::from_le_bytes([
            self.active_preset[PRESET_SCHEMA_OFFSET],
            self.active_preset[PRESET_SCHEMA_OFFSET + 1],
        ]) < PRESET_SCHEMA_V3;
        let _ = migrate_legacy_preset_bytes(&mut self.active_preset);
        self.dsp.tempo_bpm = if self.drum.enabled && self.drum.sync {
            self.drum.bpm.clamp(40, 250)
        } else {
            self.preset_saved_bpm()
        };
        for (dst, &src) in self.dsp.routes.iter_mut().zip(self.active_preset[0x6c..0x78].iter()) {
            *dst = src.min(2);
        }
        // Validate & heal corrupt flash chain order (must be a permutation of 0..BLOCK_COUNT).
        let mut seen = 0u16;
        let mut order_valid = true;
        for &b in &self.active_preset[0x78..0x84] {
            let s = b as usize;
            if s >= BLOCK_COUNT || ((seen >> s) & 1) != 0 {
                order_valid = false;
                break;
            }
            seen |= 1u16 << s;
        }
        if order_valid {
            self.dsp.order.copy_from_slice(&self.active_preset[0x78..0x84]);
        } else {
            let def_order: [u8; BLOCK_COUNT] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
            self.dsp.order = def_order;
            self.active_preset[0x78..0x84].copy_from_slice(&def_order);
        }
        for i in 0..BLOCK_COUNT {
            let base = 0x84 + i * 0x44;
            self.dsp.slots[i].effect_id = u32::from_le_bytes([
                self.active_preset[base + 4],
                self.active_preset[base + 5],
                self.active_preset[base + 6],
                self.active_preset[base + 7],
            ]);
            if crate::is_effect_empty(self.dsp.slots[i].effect_id) {
                self.dsp.slots[i].enabled = false;
                self.active_preset[base] = 0;
                self.active_preset[base + 1] = 0;
            } else {
                self.dsp.slots[i].enabled =
                    self.active_preset[base] != 0 || self.active_preset[base + 1] != 0;
            }
            let defs = default_params_for_effect(self.dsp.slots[i].effect_id, i);
            for p in 0..MAX_SLOT_PARAMS {
                let off = preset_param_offset(i, p);
                let raw = f32::from_le_bytes([
                    self.active_preset[off],
                    self.active_preset[off + 1],
                    self.active_preset[off + 2],
                    self.active_preset[off + 3],
                ]);
                let val = if raw.is_finite() {
                    raw
                } else {
                    let d = defs[p];
                    self.active_preset[off..off + 4].copy_from_slice(&d.to_le_bytes());
                    d
                };
                self.dsp.slots[i].params[p] = val;
            }
        }
        // Heal legacy saved presets where slot 3 (`NAM`) was overwritten with a duplicate `0xE404` AMP ID.
        if legacy_schema
            && (self.dsp.slots[3].effect_id >> 16) == 0xE404
            && (self.dsp.slots[4].effect_id >> 16) == 0xE404
        {
            self.dsp.slots[3].effect_id = 0xE403_0001;
            let base3 = 0x84 + 3 * 0x44;
            self.active_preset[base3 + 4..base3 + 8]
                .copy_from_slice(&0xE403_0001u32.to_le_bytes());
            if self.dsp.slots[3].enabled && self.dsp.slots[4].enabled {
                self.dsp.slots[4].enabled = false;
                let base4 = 0x84 + 4 * 0x44;
                self.active_preset[base4] = 0;
                self.active_preset[base4 + 1] = 0;
            }
        }
        self.sync_active_nam_and_cab_assets();
    }

    /// Synchronizes active `NAM` (`cat == 3`, up to 2 distinct chain slots for Dual NAM Series),
    /// `CAB` (`cat == 6`), and `AMP MIX` (`cat == 12`) DSP engines from preset slots.
    pub fn sync_active_nam_and_cab_assets(&mut self) {
        let mut nam_chain_slots: [Option<usize>; 2] = [None, None];
        let mut nam_found = 0usize;
        let mut enabled_cab_idx: Option<usize> = None;
        let mut any_cab_idx: Option<usize> = None;
        for pos in 0..BLOCK_COUNT {
            let i = (self.dsp.order[pos] as usize).min(BLOCK_COUNT - 1);
            if crate::is_effect_empty(self.dsp.slots[i].effect_id) {
                continue;
            }
            let cat = effect_category_from_id(self.dsp.slots[i].effect_id, i);
            let en = self.dsp.slots[i].enabled;
            if cat == 3 {
                let raw_slot = self.dsp.slots[i].params[NAM_SLOT_PARAM_IDX];
                if !raw_slot.is_finite() || raw_slot < 1.0 || raw_slot > NAM_BANK as f32 {
                    let clamped = if !raw_slot.is_finite() || raw_slot < 1.0 {
                        1.0
                    } else {
                        NAM_BANK as f32
                    };
                    self.dsp.slots[i].params[NAM_SLOT_PARAM_IDX] = clamped;
                    let off = 0x84 + i * 0x44 + 8 + NAM_SLOT_PARAM_IDX * 4;
                    self.active_preset[off..off + 4].copy_from_slice(&clamped.to_le_bytes());
                }
                let idx = (self.dsp.slots[i].params[NAM_SLOT_PARAM_IDX]
                    .clamp(1.0, NAM_BANK as f32)
                    + 0.5) as usize;
                if nam_found < 2 {
                    nam_chain_slots[nam_found] = Some(idx);
                    nam_found += 1;
                }
            } else if cat == 6 {
                let raw_slot = self.dsp.slots[i].params[CAB_IR_SLOT_PARAM_IDX];
                if !raw_slot.is_finite() || raw_slot < 0.0 || raw_slot > CAB_IR_BANK as f32 {
                    self.dsp.slots[i].params[CAB_IR_SLOT_PARAM_IDX] = 0.0;
                    let off = 0x84 + i * 0x44 + 8 + CAB_IR_SLOT_PARAM_IDX * 4;
                    self.active_preset[off..off + 4].copy_from_slice(&0.0f32.to_le_bytes());
                }
                let idx = (self.dsp.slots[i].params[CAB_IR_SLOT_PARAM_IDX]
                    .clamp(0.0, CAB_IR_BANK as f32)
                    + 0.5) as usize;
                if en && enabled_cab_idx.is_none() {
                    enabled_cab_idx = Some(idx);
                }
                if any_cab_idx.is_none() {
                    any_cab_idx = Some(idx);
                }
            }
        }
        let nam_a_idx = nam_chain_slots[0].unwrap_or(0);
        let cab_idx = enabled_cab_idx.or(any_cab_idx).unwrap_or(0);
        // Preserve global persistent IR length preference across preset loads (never clobber back to 512).
        let target_taps = crate::ir_res_index_to_taps(self.global.ir_taps_pref as f32);
        if self.dsp.ir_taps != target_taps {
            self.dsp.set_ir_taps(target_taps);
        }
        let pref_f = self.global.ir_taps_pref.min(2) as f32;
        for cab_pos in 0..BLOCK_COUNT {
            if !crate::is_effect_empty(self.dsp.slots[cab_pos].effect_id)
                && effect_category_from_id(self.dsp.slots[cab_pos].effect_id, cab_pos) == 6
            {
                self.dsp.slots[cab_pos].params[crate::CAB_IR_RES_PARAM_IDX] = pref_f;
                let off = preset_param_offset(cab_pos, crate::CAB_IR_RES_PARAM_IDX);
                self.active_preset[off..off + 4].copy_from_slice(&pref_f.to_le_bytes());
            }
        }
        self.select_nam_model(nam_a_idx);
        if let Some(nam_b_idx) = nam_chain_slots[1] {
            self.select_nam_b_model(nam_b_idx);
        }
        self.select_cab_ir(cab_idx);
        self.sync_amp_mix_assets();
        self.prestage_scene_nams();
    }

    #[inline]
    fn scene_nam_cache_mut(&mut self) -> &mut [SceneNamSlot; SCENE_COUNT] {
        #[cfg(target_os = "none")]
        unsafe {
            &mut *SDRAM_SCENE_NAM_CACHE.0.get()
        }
        #[cfg(not(target_os = "none"))]
        {
            self.scene_nam_cache.get_or_insert_with(|| {
                alloc::boxed::Box::new([
                    SceneNamSlot::zeroed(),
                    SceneNamSlot::zeroed(),
                    SceneNamSlot::zeroed(),
                    SceneNamSlot::zeroed(),
                ])
            })
        }
    }

    #[inline]
    pub fn invalidate_scene_nam_cache(&mut self) {
        self.dsp.set_active_scene_nam_ptr(None);
        for slot in self.scene_nam_cache_mut().iter_mut() {
            slot.valid = false;
            slot.nam_bank_idx = 0xFF;
            slot.weight_crc32 = 0;
        }
    }

    /// Pre-loads all distinct NAM captures referenced by Scenes `S1..S4` into the 4-slot SDRAM
    /// cache and runs receptive-field prewarm once outside the audio ISR for gapless switching.
    #[inline(never)]
    pub fn prestage_scene_nams(&mut self) {
        let Some(nam_chain_slot) = (0..BLOCK_COUNT).find(|&i| {
            !crate::is_effect_empty(self.dsp.slots[i].effect_id)
                && effect_category_from_id(self.dsp.slots[i].effect_id, i) == 3
        }) else {
            return;
        };
        let off = preset_param_offset(nam_chain_slot, NAM_SLOT_PARAM_IDX);
        let base_f = f32::from_le_bytes([
            self.active_preset[off],
            self.active_preset[off + 1],
            self.active_preset[off + 2],
            self.active_preset[off + 3],
        ]);
        let base_idx = if base_f.is_finite() {
            (base_f.clamp(1.0, NAM_BANK as f32) + 0.5) as u8
        } else {
            1
        };
        let mut wanted = [0u8; SCENE_COUNT];
        for i in 0..SCENE_COUNT {
            wanted[i] = self.active_scenes.scenes[i]
                .nam_slot_idx(nam_chain_slot)
                .unwrap_or(base_idx);
        }
        let nam_bank_ok = self.nam_bank_ok;
        for sc_i in 0..SCENE_COUNT {
            let raw_idx = wanted[sc_i] as usize;
            let has_user = (1..=NAM_BANK).contains(&raw_idx) && nam_bank_ok[raw_idx - 1];
            let eff_idx = if has_user { raw_idx as u8 } else { 0u8 };
            let expected_crc = if has_user {
                #[cfg(target_os = "none")]
                let img = unsafe { &(&*SDRAM_NAM_BANK.0.get())[raw_idx - 1] };
                #[cfg(not(target_os = "none"))]
                let img = &self.nam_bank[raw_idx - 1];
                crate::crc32_ieee(img)
            } else {
                0
            };
            let already_ok = {
                let c = &self.scene_nam_cache_mut()[sc_i];
                c.valid && c.nam_bank_idx == eff_idx && c.weight_crc32 == expected_crc
            };
            if already_ok {
                continue;
            }
            if has_user {
                #[cfg(target_os = "none")]
                let res = {
                    let img = unsafe { &(&*SDRAM_NAM_BANK.0.get())[raw_idx - 1] };
                    let cache = unsafe { &mut *SDRAM_SCENE_NAM_CACHE.0.get() };
                    cache[sc_i].engine.decode_opnm(img)
                };
                #[cfg(not(target_os = "none"))]
                let res = {
                    let img = self.nam_bank[raw_idx - 1];
                    let cache = self.scene_nam_cache_mut();
                    cache[sc_i].engine.decode_opnm(&img)
                };
                let c = &mut self.scene_nam_cache_mut()[sc_i];
                if res.is_ok() {
                    if !c.engine.prewarmed {
                        c.engine.prewarm_a2_lite_instant();
                    }
                    c.valid = true;
                    c.nam_bank_idx = eff_idx;
                    c.weight_crc32 = expected_crc;
                } else {
                    c.engine.loaded = false;
                    c.valid = false;
                    c.nam_bank_idx = 0;
                    c.weight_crc32 = 0;
                }
            } else {
                let c = &mut self.scene_nam_cache_mut()[sc_i];
                c.engine.loaded = false;
                c.valid = false;
                c.nam_bank_idx = 0;
                c.weight_crc32 = 0;
            }
        }
    }

    #[inline]
    pub fn sync_gr_meter_gate(&self) {
        let active = (self.host_gr_slot_p1 >= 1 && (self.host_gr_slot_p1 as usize) <= BLOCK_COUNT)
            || (self.lcd_gr_slot_p1 >= 1 && (self.lcd_gr_slot_p1 as usize) <= BLOCK_COUNT);
        crate::dsp::set_gr_meter_active(active);
    }

    #[inline]
    pub fn set_lcd_gr_slot(&mut self, slot: Option<usize>) {
        self.lcd_gr_slot_p1 = match slot {
            Some(s) if s < BLOCK_COUNT => (s as u8) + 1,
            _ => 0,
        };
        self.sync_gr_meter_gate();
    }

    #[inline]
    pub fn set_host_gr_slot(&mut self, slot: Option<usize>) {
        self.host_gr_slot_p1 = match slot {
            Some(s) if s < BLOCK_COUNT => (s as u8) + 1,
            _ => 0,
        };
        self.sync_gr_meter_gate();
    }

    /// Records the current `active_preset` bytes as clean/saved.
    #[inline]
    pub fn mark_preset_saved(&mut self) {
        self.saved_preset_hash = crate::crc16_modbus(&self.active_preset);
        self.saved_preset_valid = true;
    }

    /// Returns true if the active working preset differs from the last loaded or saved state.
    pub fn preset_dirty(&self) -> bool {
        self.saved_preset_valid && crate::crc16_modbus(&self.active_preset) != self.saved_preset_hash
    }

    /// Returns the active Gain Reduction in dB (`-30.0..=0.0`) for the edited dynamics slot (`0.0` when inactive).
    pub fn active_gr_db(&self) -> f32 {
        let slot_p1 = if self.host_gr_slot_p1 >= 1 && (self.host_gr_slot_p1 as usize) <= BLOCK_COUNT {
            self.host_gr_slot_p1
        } else if self.lcd_gr_slot_p1 >= 1 && (self.lcd_gr_slot_p1 as usize) <= BLOCK_COUNT {
            self.lcd_gr_slot_p1
        } else {
            return 0.0;
        };
        let slot = (slot_p1 - 1) as usize;
        let v = self.dsp.dynamics_gr_db[slot];
        if v.is_finite() { v.clamp(-30.0, 0.0) } else { 0.0 }
    }

    pub fn telemetry(&self) -> CustomTelemetry {
        let nam_slot_en = self
            .dsp
            .slots
            .iter()
            .enumerate()
            .any(|(i, s)| s.enabled && effect_category_from_id(s.effect_id, i) == 3);
        let wb_slot_en = self
            .dsp
            .slots
            .iter()
            .enumerate()
            .any(|(i, s)| s.enabled && effect_category_from_id(s.effect_id, i) == 4);
        CustomTelemetry {
            sai_blocks: self.dsp.blocks_processed,
            spi_tx_frames: self.spi_tx_frames,
            spi_rx_frames: self.spi_rx_frames,
            midi_rx_packets: self.midi_rx_packets,
            midi_tx_packets: self.midi_tx_packets,
            active_slot: normalize_preset_slot(self.active_slot),
            active_blocks_mask: self.dsp.active_mask(),
            global_bypass: self.dsp.global_bypass,
            sample_rate_44k: self.dsp.sample_rate == 44_100,
            whitebox_active: self.dsp.whitebox.spec.enabled && wb_slot_en,
            nam_active: self.dsp.nam.loaded && nam_slot_en,
            ir_taps: self.dsp.ir_taps,
            dsp_load_pct: if self.dsp.measured_cpu_pct > 0.0 {
                self.dsp.measured_cpu_pct
            } else {
                self.dsp.estimated_cpu_pct()
            },
            input_peak: crate::dsp::sanitize_meter_peak(self.dsp.input_peak),
            output_peak: crate::dsp::sanitize_meter_peak(self.dsp.output_peak),
            battery_pct: self.battery_pct,
            battery_charging: self.battery_charging,
            gr_db: self.active_gr_db(),
            preset_dirty: self.preset_dirty(),
            output_clip: self.dsp.output_clip,
            exp1_b_active: self.exp1_b_active,
            active_scene: self.active_scenes.active_scene.min((SCENE_COUNT - 1) as u8),
            scene_valid: true,
            usb_loop_send_peak: crate::dsp::sanitize_meter_peak(self.dsp.usb_loop_send_peak),
            usb_loop_return_peak: crate::dsp::sanitize_meter_peak(self.dsp.usb_loop_return_peak),
            usb_loop_send_clip: self.dsp.usb_loop_send_clip(),
            usb_loop_return_clip: self.dsp.usb_loop_return_clip(),
        }
    }

    pub fn nam_diag(&self) -> CustomNamDiag {
        let (slot_enabled, nam_route, nam_slot) = if let Some((nam_idx, s)) = self
            .dsp
            .slots
            .iter()
            .enumerate()
            .find(|&(i, s)| {
                !crate::is_effect_empty(s.effect_id)
                    && effect_category_from_id(s.effect_id, i) == 3
            }) {
            (
                s.enabled,
                self.dsp.routes[nam_idx].min(2),
                (s.params[NAM_SLOT_PARAM_IDX].clamp(1.0, NAM_BANK as f32) + 0.5) as u8,
            )
        } else {
            (false, 0, 0)
        };
        #[cfg(target_os = "none")]
        let fpscr_fz = {
            let fpscr: u32;
            unsafe { core::arch::asm!("vmrs {}, fpscr", out(reg) fpscr, options(nomem, nostack)) };
            (fpscr & (1 << 24)) != 0
        };
        #[cfg(not(target_os = "none"))]
        let fpscr_fz = false;
        let flags = u8::from(fpscr_fz)
            | (u8::from(slot_enabled) << 1)
            | (u8::from(self.dsp.cab_last_deduped) << 2);
        CustomNamDiag {
            nam_loaded: self.dsp.nam.loaded,
            nam_active: self.dsp.nam.loaded && slot_enabled,
            nam_slot,
            nam_channels: self.dsp.nam.active_channels,
            nam_layers: self.dsp.nam.active_layers,
            nam_route,
            overrun_skips: self.dsp.overrun_skips,
            nam_frames: self.dsp.nam_frames,
            nam_peak_l: self.dsp.nam_peak_l,
            nam_peak_r: self.dsp.nam_peak_r,
            nam_cycles: self.dsp.nam_cycles,
            cab_cycles: self.dsp.cab_cycles,
            isr_cycles: self.dsp.isr_cycles,
            nam_activation: self.dsp.nam.activation,
            flags,
            cpu_mhz: self.dsp.cpu_mhz,
            die_temp_c: self.dsp.die_temp_c,
            weight_crc32: self.dsp.nam.weight_crc32,
            dc_offset: self.dsp.nam.dc_offset_estimate,
            bt_corr: self.bt_corr,
            bt_corr_valid: u8::from(self.bt_corr_valid),
            wb_cycles: self.dsp.wb_cycles,
            ir_b_cycles: self.dsp.ir_b_cycles,
            reverb_cycles: self.dsp.reverb_cycles,
            delay_cycles: self.dsp.delay_cycles,
            mod_cycles: self.dsp.mod_cycles,
            other_fx_cycles: self.dsp.other_fx_cycles,
            isr_peak_cycles: self.dsp.isr_peak_cycles,
            eq_cycles: self.dsp.eq_cycles,
        }
    }

    pub fn ext_diag(&self) -> CustomExtDiag {
        CustomExtDiag {
            pmu_raw: self.pmu_raw,
            pmu_raw_len: self.pmu_raw_len,
            pmu_status: self.pmu_status,
            pmu_flags: self.pmu_flags,
            bat_pct: self.battery_pct,
            pmu_aux: self.pmu_aux,
            pmu_tx: self.pmu_tx,
            pmu_ack: self.pmu_ack,
            bat_adc_raw: self.bat_adc_raw,
            bat_mv: self.bat_mv,
            guitar_in_peak: self.dsp.input_peak,
            guitar_in_rms: self.dsp.input_rms,
            amp_in_peak: self.dsp.amp_in_peak,
            amp_stage_peaks: self.dsp.amp_stage_peaks,
            amp_out_peak: self.dsp.amp_out_peak,
            pmu_chg_state: self.pmu_chg_state,
            pmu_raw_soc: self.pmu_raw_soc,
            pmu_ocv_mv: self.pmu_ocv_mv,
            pmu_filt_mv: self.pmu_filt_mv,
            pmu_chg_ma: self.pmu_chg_ma,
            exp1_raw: self.exp1_raw,
            exp2_raw: self.exp2_raw,
            raw_adc_peak: self.dsp.raw_adc_peak_hold_host.max(self.dsp.raw_adc_peak),
            post_dsp_peak: self.dsp.output_peak,
            input_trim_db: self.global.input_level_db,
            codec_regs: self.codec_regs,
            mute_gpio_state: self.mute_gpio_state,
            main_out_mode: self.global.main_out_mode.min(2),
        }
    }

    /// Processes a single audio block and drains pending CPU->DSP `DataXfer` frames.
    pub fn service_audio_block(&mut self, samples: &mut [f32]) {
        self.drain_spi_bridge();
        let prev_bypass = self.dsp.global_bypass;
        if self.tuner.enabled && (self.tuner.mode == 0 || self.tuner.mode == 2) {
            self.dsp.global_bypass = true;
        }
        self.dsp.process_block(samples);
        self.dsp.global_bypass = prev_bypass;
        if self.tuner.enabled {
            if (self.dsp.blocks_processed & 15) == 0
                && let Some((freq, note, oct, cents)) = self.dsp.detect_tuner_pitch(self.tuner.a4_hz)
            {
                self.tuner.freq_hz = freq;
                self.tuner.note_idx = note;
                self.tuner.octave = oct;
                self.tuner.cents = cents;
            }
            if self.tuner.mode == 2 {
                samples.fill(0.0);
            }
        }
        self.dsp.apply_global_io(samples, &self.global);
        // Record output meter & clip strictly from guitar/FX bus BEFORE summing Drum Machine.
        self.dsp.record_final_output_peak(samples, &[]);
        if self.drum.enabled && self.drum.volume > 0 {
            let mut drum_buf = [0.0f32; 64];
            let n = samples.len().min(64);
            self.dsp.mix_drum_block(&mut drum_buf[..n], &self.drum);
            let out_trim = (self.global.output_vol.min(100) as f32) / 80.0;
            for i in 0..n {
                samples[i] = (samples[i] + drum_buf[i] * out_trim).clamp(-1.0, 1.0);
            }
        }
    }

    /// Processes a stereo audio block (`left`/`right` up to 64 samples each) and drains SPI frames.
    pub fn service_stereo_audio_block(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.service_stereo_audio_block_with_usb_loop(left, right, None);
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    pub fn service_stereo_audio_block_with_usb_loop(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        usb_loop: Option<&mut crate::dsp::UsbFxLoopBlock<'_>>,
    ) {
        self.drain_spi_bridge();
        self.dsp.spillover_enabled = self.global.preset_spillover;
        if self.exp1_disengage_blocks != 0 || self.exp2_disengage_blocks != 0 {
            self.tick_exp_auto_engage_block();
        }
        let n = left.len().min(right.len()).min(64);
        let left = &mut left[..n];
        let right = &mut right[..n];
        #[cfg(not(target_os = "none"))]
        {
            let mut raw_blk_pk = 0.0f32;
            for i in 0..n {
                let a = left[i].abs().max(right[i].abs());
                if a.is_finite() && a > raw_blk_pk {
                    raw_blk_pk = a;
                }
            }
            let bpk = crate::dsp::sanitize_meter_peak(raw_blk_pk);
            self.dsp.raw_adc_peak = bpk.max(self.dsp.raw_adc_peak * 0.995);
            if bpk > self.dsp.raw_adc_peak_hold_ui {
                self.dsp.raw_adc_peak_hold_ui = bpk;
            }
            if bpk > self.dsp.raw_adc_peak_hold_host {
                self.dsp.raw_adc_peak_hold_host = bpk;
            }
        }
        self.dsp.apply_input_gain(left, right, &self.global);
        if !self.looper.post_fx && !matches!(self.looper.state, LooperState::Empty | LooperState::Stopped) {
            self.looper_process_audio_block(left, right);
        }
        if !self.global.eq_post && self.global.eq_enabled {
            self.dsp.apply_global_pre_eq_stereo(left, right, &self.global);
        }
        let prev_bypass = self.dsp.global_bypass;
        if self.tuner.enabled && (self.tuner.mode == 0 || self.tuner.mode == 2) {
            self.dsp.global_bypass = true;
        }
        self.dsp.process_stereo_block_with_usb_loop(left, right, usb_loop);
        self.dsp.global_bypass = prev_bypass;
        if self.looper.post_fx && !matches!(self.looper.state, LooperState::Empty | LooperState::Stopped) {
            self.looper_process_audio_block(left, right);
        }
        if self.tuner.enabled {
            #[cfg(not(target_os = "none"))]
            if (self.dsp.blocks_processed & 15) == 0 {
                let mut dec = [0.0f32; crate::dsp::TUNER_DEC4_LEN];
                self.dsp.snapshot_tuner_decimated4(&mut dec);
                if let Some((freq, note, oct, cents)) = crate::dsp::DspEngine::detect_pitch_decimated4_ext(
                    &dec,
                    self.dsp.sample_rate,
                    self.tuner.a4_hz,
                    self.tuner.offset_cents,
                    self.tuner.flat_semitones,
                ) {
                    self.tuner.freq_hz = freq;
                    self.tuner.note_idx = note;
                    self.tuner.octave = oct;
                    self.tuner.cents = cents;
                }
            }
            if self.tuner.mode == 2 {
                left.fill(0.0);
                right.fill(0.0);
            }
        }
        self.dsp.apply_global_io_stereo(left, right, &self.global);
        // Record output meter & clip strictly from guitar/FX bus BEFORE summing Drum Machine.
        self.dsp.record_final_output_peak(left, right);
        #[cfg(not(target_os = "none"))]
        if self.drum.enabled && self.drum.volume > 0 {
            let mut drum_l = [0.0f32; 64];
            let mut drum_r = [0.0f32; 64];
            self.dsp.mix_drum_block_stereo(&mut drum_l[..n], &mut drum_r[..n], &self.drum);
            let out_trim = (self.global.output_vol.min(100) as f32) / 80.0;
            for i in 0..n {
                let dl = left[i] + drum_l[i] * out_trim;
                let dr = right[i] + drum_r[i] * out_trim;
                left[i] = dl.clamp(-1.0, 1.0);
                right[i] = dr.clamp(-1.0, 1.0);
            }
        }
    }

    pub const fn bank_slot_count() -> usize {
        BANK_CACHE_SLOTS
    }

    #[inline]
    pub fn bank_presets_ref(&self) -> &[[u8; PRESET_LEN]; BANK_CACHE_SLOTS] {
        #[cfg(target_os = "none")]
        unsafe {
            &*SDRAM_BANK_PRESETS.0.get()
        }
        #[cfg(not(target_os = "none"))]
        {
            &self.bank_presets
        }
    }

    #[inline]
    pub fn bank_presets_mut(&mut self) -> &mut [[u8; PRESET_LEN]; BANK_CACHE_SLOTS] {
        #[cfg(target_os = "none")]
        unsafe {
            &mut *SDRAM_BANK_PRESETS.0.get()
        }
        #[cfg(not(target_os = "none"))]
        {
            &mut self.bank_presets
        }
    }

    #[inline]
    pub fn bank_midi_cfgs_mut(&mut self) -> &mut [PresetMidiConfig; BANK_CACHE_SLOTS] {
        #[cfg(target_os = "none")]
        unsafe {
            &mut *SDRAM_BANK_MIDI_CFG.0.get()
        }
        #[cfg(not(target_os = "none"))]
        {
            &mut self.bank_midi_cfgs
        }
    }

    #[inline]
    pub fn bank_ctrl_maps_mut(&mut self) -> &mut [PresetControlMap; BANK_CACHE_SLOTS] {
        #[cfg(target_os = "none")]
        unsafe {
            &mut *SDRAM_BANK_CTRL_MAPS.0.get()
        }
        #[cfg(not(target_os = "none"))]
        {
            &mut self.bank_ctrl_maps
        }
    }

    #[inline]
    pub fn bank_scenes_ref(&self) -> &[PresetScenes; BANK_CACHE_SLOTS] {
        #[cfg(target_os = "none")]
        unsafe {
            &*SDRAM_BANK_SCENES.0.get()
        }
        #[cfg(not(target_os = "none"))]
        {
            &self.bank_scenes
        }
    }

    #[inline]
    pub fn bank_scenes_mut(&mut self) -> &mut [PresetScenes; BANK_CACHE_SLOTS] {
        #[cfg(target_os = "none")]
        unsafe {
            &mut *SDRAM_BANK_SCENES.0.get()
        }
        #[cfg(not(target_os = "none"))]
        {
            &mut self.bank_scenes
        }
    }

    /// Attaches external SDRAM (or test) backing slices for the 3-minute hardware looper.
    pub unsafe fn attach_looper_buffers(
        &mut self,
        buf_l: &'static mut [i16],
        buf_r: Option<&'static mut [i16]>,
        undo_l: Option<&'static mut [i16]>,
        undo_r: Option<&'static mut [i16]>,
    ) {
        self.looper_buf_l_ptr = buf_l.as_mut_ptr() as usize;
        self.looper_buf_l_len = buf_l.len().min(LOOPER_MAX_SAMPLES);
        if let Some(br) = buf_r {
            self.looper_buf_r_ptr = br.as_mut_ptr() as usize;
            self.looper_buf_r_len = br.len().min(LOOPER_MAX_SAMPLES);
            self.looper.stereo_hw = self.looper_buf_r_len >= self.looper_buf_l_len;
        } else {
            self.looper_buf_r_ptr = 0;
            self.looper_buf_r_len = 0;
            self.looper.stereo_hw = false;
        }
        if let Some(ul) = undo_l {
            self.looper_undo_l_ptr = ul.as_mut_ptr() as usize;
            self.looper_undo_l_len = ul.len().min(LOOPER_MAX_SAMPLES);
        } else {
            self.looper_undo_l_ptr = 0;
            self.looper_undo_l_len = 0;
        }
        if let Some(ur) = undo_r {
            self.looper_undo_r_ptr = ur.as_mut_ptr() as usize;
            self.looper_undo_r_len = ur.len().min(LOOPER_MAX_SAMPLES);
        } else {
            self.looper_undo_r_ptr = 0;
            self.looper_undo_r_len = 0;
        }
    }

    #[cfg(not(target_os = "none"))]
    pub fn ensure_host_looper_buf(&mut self, samples: usize) {
        let cap = samples.clamp(48_000, LOOPER_MAX_SAMPLES);
        if self.looper_buf_l_ptr == 0 && self.looper_host_buf_l.len() < cap {
            self.looper_host_buf_l.resize(cap, 0);
            self.looper_host_undo_l.resize(cap.min(45 * 48_000), 0);
        }
    }

    fn looper_with_slices<R>(
        &mut self,
        f: impl FnOnce(
            &mut HardwareLooper,
            &mut [i16],
            Option<&mut [i16]>,
            Option<&mut [i16]>,
            Option<&mut [i16]>,
        ) -> R,
    ) -> Option<R> {
        if self.looper_buf_l_ptr != 0 && self.looper_buf_l_len > 0 {
            unsafe {
                let bl = core::slice::from_raw_parts_mut(
                    self.looper_buf_l_ptr as *mut i16,
                    self.looper_buf_l_len,
                );
                let br = if self.looper_buf_r_ptr != 0 && self.looper_buf_r_len > 0 {
                    Some(core::slice::from_raw_parts_mut(
                        self.looper_buf_r_ptr as *mut i16,
                        self.looper_buf_r_len,
                    ))
                } else {
                    None
                };
                let ul = if self.looper_undo_l_ptr != 0 && self.looper_undo_l_len > 0 {
                    Some(core::slice::from_raw_parts_mut(
                        self.looper_undo_l_ptr as *mut i16,
                        self.looper_undo_l_len,
                    ))
                } else {
                    None
                };
                let ur = if self.looper_undo_r_ptr != 0 && self.looper_undo_r_len > 0 {
                    Some(core::slice::from_raw_parts_mut(
                        self.looper_undo_r_ptr as *mut i16,
                        self.looper_undo_r_len,
                    ))
                } else {
                    None
                };
                Some(f(&mut self.looper, bl, br, ul, ur))
            }
        } else {
            #[cfg(not(target_os = "none"))]
            {
                if self.looper_host_buf_l.is_empty() {
                    return None;
                }
                let bl = &mut self.looper_host_buf_l[..];
                let ul = if self.looper_host_undo_l.is_empty() {
                    None
                } else {
                    Some(&mut self.looper_host_undo_l[..])
                };
                Some(f(&mut self.looper, bl, None, ul, None))
            }
            #[cfg(target_os = "none")]
            {
                None
            }
        }
    }

    #[inline(never)]
    pub fn looper_process_audio_block(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.looper_with_slices(|lp, bl, br, _, _| lp.process_block(left, right, bl, br));
    }

    /// Triggers bar-quantized looper Rec/Play transitions on the drum engine bar downbeat.
    #[inline(never)]
    pub fn looper_on_drum_bar_downbeat(&mut self) {
        self.looper_with_slices(|lp, bl, br, ul, ur| lp.on_drum_bar_downbeat(bl, br, ul, ur));
    }

    /// Executes a hardware looper action: `0=Rec/Play/Odub, 1=Stop, 2=Undo, 3=Clear, 4=Play, 5=Rec, 6=Odub`.
    pub fn looper_action(&mut self, op: u8) {
        #[cfg(not(target_os = "none"))]
        if op == 0 || op == 5 {
            self.ensure_host_looper_buf(LOOPER_MAX_SAMPLES);
        }
        let bar_sync = self.global.looper_bar_sync && self.drum.enabled;
        let _ = self.looper_with_slices(|lp, bl, br, ul, ur| match op {
            0 => {
                if bar_sync {
                    lp.trigger_rec_play_synced(true, true, bl, br, ul, ur)
                } else {
                    lp.trigger_rec_play_odub(bl, br, ul, ur)
                }
            }
            1 => lp.stop(bl, br),
            2 => {
                let ul_ref = ul.as_deref();
                let ur_ref = ur.as_deref();
                let _ = lp.undo(bl, br, ul_ref, ur_ref);
            }
            3 => lp.clear(),
            4 => {
                if lp.loop_len > 0 {
                    lp.pos = 0;
                    lp.state = LooperState::Playing;
                }
            }
            5 => {
                lp.pos = 0;
                lp.loop_len = 0;
                lp.undo_valid = false;
                lp.undo_len = 0;
                lp.state = LooperState::Recording;
            }
            6 => {
                if lp.loop_len > 0 && lp.state != LooperState::Recording {
                    lp.state = LooperState::Overdubbing;
                }
            }
            _ => {}
        });
    }

    pub fn looper_status(&self) -> LooperStatus {
        let cap = if self.looper_buf_l_len > 0 {
            self.looper_buf_l_len
        } else {
            LOOPER_MAX_SAMPLES
        };
        self.looper.status(self.dsp.sample_rate.max(48_000), cap)
    }

    #[inline]
    fn record_scene_power(&mut self, s: usize, enabled: bool) {
        let sc_idx = self.active_scenes.active_scene.min((SCENE_COUNT - 1) as u8) as usize;
        if enabled {
            self.active_scenes.scenes[sc_idx].bypass_mask |= 1u16 << s;
        } else {
            self.active_scenes.scenes[sc_idx].bypass_mask &= !(1u16 << s);
        }
    }

    #[inline]
    fn record_scene_param(&mut self, s: usize, p: usize, val: f32) {
        let sc_idx = self.active_scenes.active_scene.min((SCENE_COUNT - 1) as u8) as usize;
        if sc_idx > 0 {
            self.active_scenes.scenes[sc_idx].set_param_override(s as u8, p as u8, val);
        }
    }

    /// Real-time safe atomic scene switch (`<= 1` block, `2.5 ms` linear ramp, preserves Delay/Reverb tails).
    /// Returns `true` ONLY when a different NAM/IR/AMP_MIX asset slot must be loaded outside the audio ISR.
    #[inline(never)]
    pub fn select_scene_rt(&mut self, scene_idx: u8) -> bool {
        let idx = scene_idx.min((SCENE_COUNT - 1) as u8);
        self.active_scenes.active_scene = idx;
        let sc = self.active_scenes.scenes[idx as usize];
        self.dsp.trigger_scene_ramp();

        let mut need_asset_sync = false;
        let ov_cnt = (sc.override_count as usize).min(crate::SCENE_MAX_OVERRIDES);
        for s in 0..BLOCK_COUNT {
            let base = 0x84 + s * 0x44;
            let base_eid = u32::from_le_bytes([
                self.active_preset[base + 4],
                self.active_preset[base + 5],
                self.active_preset[base + 6],
                self.active_preset[base + 7],
            ]);
            if crate::is_effect_empty(base_eid) {
                self.dsp.slots[s].enabled = false;
                continue;
            }
            let cat = effect_category_from_id(base_eid, s);
            let target_eid = if sc.slot_model_overrides[s] != 0xFF {
                effect_id_for_model(cat, sc.slot_model_overrides[s] as usize)
            } else {
                base_eid
            };
            if self.dsp.slots[s].effect_id != target_eid {
                self.dsp.slots[s].effect_id = target_eid;
                let new_m = effect_model_from_id(target_eid, s);
                if !is_model_select_param(cat, new_m, MODEL_SELECT_PARAM_IDX) {
                    self.dsp.slots[s].params[MODEL_PARAM_IDX] = new_m as f32;
                }
                if matches!(cat, 3 | 6 | crate::CAT_AMP_MIX) {
                    need_asset_sync = true;
                }
            }

            // Never trigger NAM/IR reload or reset solely for a bypass toggle.
            let target_en = (sc.bypass_mask & (1u16 << s)) != 0;
            self.dsp.slots[s].enabled = target_en;

            let descs = effect_param_descs(target_eid, s);
            for p in 0..MAX_SLOT_PARAMS {
                if cat == 6 && p == crate::CAB_IR_RES_PARAM_IDX {
                    // Global persistent IR resolution stays authoritative across scene switches.
                    let pref_f = self.global.ir_taps_pref.min(2) as f32;
                    self.dsp.slots[s].params[p] = pref_f;
                    continue;
                }
                let off = preset_param_offset(s, p);
                let base_v = f32::from_le_bytes([
                    self.active_preset[off],
                    self.active_preset[off + 1],
                    self.active_preset[off + 2],
                    self.active_preset[off + 3],
                ]);
                let mut val = base_v;
                for ov in &sc.overrides[..ov_cnt] {
                    if ov.slot_idx as usize == s && ov.param_idx as usize == p {
                        val = (ov.value_tenths as f32) * 0.1;
                    }
                }
                if cat == 3 && p == NAM_SLOT_PARAM_IDX {
                    val = if val.is_finite() {
                        val.clamp(1.0, NAM_BANK as f32)
                    } else {
                        1.0
                    };
                }
                if val.is_finite() && (self.dsp.slots[s].params[p] - val).abs() > 1e-4 {
                    let is_disc = descs
                        .iter()
                        .find(|d| d.param_idx as usize == p)
                        .is_some_and(|d| crate::midi::is_discrete_unit(d.unit));
                    self.dsp.queue_midi_smooth_param(s, p, val, is_disc);
                    if cat == 3 && p == NAM_SLOT_PARAM_IDX {
                        let raw_t = (val.max(0.0) + 0.5) as usize;
                        let target_slot = if (1..=NAM_BANK).contains(&raw_t) && self.nam_bank_ok[raw_t - 1] {
                            raw_t
                        } else {
                            0
                        };
                        if self.loaded_nam_slot != Some(target_slot) {
                            let cached_ptr = {
                                let cache = self.scene_nam_cache_mut();
                                let mut found: Option<*mut crate::nam::NamA2LiteEngine> = None;
                                if cache[idx as usize].valid && cache[idx as usize].nam_bank_idx as usize == target_slot {
                                    found = Some(&mut cache[idx as usize].engine as *mut _);
                                } else {
                                    for cs in cache.iter_mut() {
                                        if cs.valid && cs.nam_bank_idx as usize == target_slot {
                                            found = Some(&mut cs.engine as *mut _);
                                            break;
                                        }
                                    }
                                }
                                found
                            };
                            if let Some(ptr) = cached_ptr {
                                self.dsp.set_active_scene_nam_ptr(Some(ptr));
                                self.loaded_nam_slot = Some(target_slot);
                            } else {
                                need_asset_sync = true;
                            }
                        }
                    } else if cat == 6 && p == CAB_IR_SLOT_PARAM_IDX {
                        let target_slot = (val.max(0.0) + 0.5) as usize;
                        if self.loaded_cab_slot != Some(target_slot) {
                            need_asset_sync = true;
                        }
                    } else if cat == crate::CAT_AMP_MIX && (p == 0 || p == 6) {
                        need_asset_sync = true;
                    }
                }
            }
        }
        let bank_idx = normalize_preset_slot(self.active_slot) as usize;
        self.bank_scenes_mut()[bank_idx].active_scene = idx;
        self.scene_sync_pending = true;
        need_asset_sync
    }

    #[inline]
    pub fn has_pending_scene_sync(&self) -> bool {
        self.scene_sync_pending
    }

    /// Builds an authoritative snapshot of the active scene, live 12-bit block mask, and the
    /// union of all scene-modulated `(slot, param)` keys across `S1..S4` with each key's effective
    /// value for the newly active scene (so switching `S2 -> S1` or `S2 -> S3` reverts overridden
    /// parameters cleanly on Desktop & Android).
    #[inline(never)]
    pub fn build_scene_sync_event(&self) -> SceneSyncEvent {
        let idx = self.active_scenes.active_scene.min((SCENE_COUNT - 1) as u8);
        let sc = self.active_scenes.scenes[idx as usize];
        let has_model_overrides = self
            .active_scenes
            .scenes
            .iter()
            .any(|s| s.slot_model_overrides.iter().any(|&m| m != 0xFF));

        let mut out_overrides = [crate::SceneParamOverride::empty(); crate::SCENE_MAX_OVERRIDES];
        let mut out_cnt = 0usize;
        let mut truncated = false;

        let is_global_ir_res = |s: usize, p: usize| -> bool {
            s < BLOCK_COUNT
                && p == crate::CAB_IR_RES_PARAM_IDX
                && !crate::is_effect_empty(self.dsp.slots[s].effect_id)
                && effect_category_from_id(self.dsp.slots[s].effect_id, s) == 6
        };

        // 1. Emit active scene's explicit overrides first.
        let act_cnt = (sc.override_count as usize).min(crate::SCENE_MAX_OVERRIDES);
        for ov in &sc.overrides[..act_cnt] {
            let s = ov.slot_idx as usize;
            let p = ov.param_idx as usize;
            if s >= BLOCK_COUNT || p >= MAX_SLOT_PARAMS || is_global_ir_res(s, p) {
                continue;
            }
            if out_cnt < crate::SCENE_MAX_OVERRIDES {
                out_overrides[out_cnt] = *ov;
                out_cnt += 1;
            } else {
                truncated = true;
            }
        }

        // 2. Include any `(slot, param)` overridden by OTHER scenes (`S1..S4`) with its effective
        //    base-preset value for the active scene so hosts revert parameters when leaving S2..S4.
        for (other_i, other_sc) in self.active_scenes.scenes.iter().enumerate() {
            if other_i == idx as usize {
                continue;
            }
            let ocnt = (other_sc.override_count as usize).min(crate::SCENE_MAX_OVERRIDES);
            for ov in &other_sc.overrides[..ocnt] {
                let s = ov.slot_idx as usize;
                let p = ov.param_idx as usize;
                if s >= BLOCK_COUNT || p >= MAX_SLOT_PARAMS || is_global_ir_res(s, p) {
                    continue;
                }
                let already = out_overrides[..out_cnt]
                    .iter()
                    .any(|e| e.slot_idx == ov.slot_idx && e.param_idx == ov.param_idx);
                if already {
                    continue;
                }
                if out_cnt < crate::SCENE_MAX_OVERRIDES {
                    let off = preset_param_offset(s, p);
                    let base_v = f32::from_le_bytes([
                        self.active_preset[off],
                        self.active_preset[off + 1],
                        self.active_preset[off + 2],
                        self.active_preset[off + 3],
                    ]);
                    let scaled = base_v * 10.0;
                    let tenths = if scaled.is_finite() {
                        (scaled + if scaled >= 0.0 { 0.5 } else { -0.5 })
                            .clamp(i16::MIN as f32, i16::MAX as f32) as i16
                    } else {
                        0
                    };
                    out_overrides[out_cnt] = crate::SceneParamOverride {
                        slot_idx: ov.slot_idx,
                        param_idx: ov.param_idx,
                        value_tenths: tenths,
                    };
                    out_cnt += 1;
                } else {
                    truncated = true;
                }
            }
        }

        SceneSyncEvent {
            active_scene: idx,
            active_slot: normalize_preset_slot(self.active_slot),
            bypass_mask: self.dsp.active_mask(),
            has_model_overrides,
            preset_dirty: self.preset_dirty(),
            overrides_truncated: truncated,
            override_count: out_cnt as u8,
            overrides: out_overrides,
        }
    }

    /// Atomically clears the pending scene-sync flag and returns the event to emit over USB & BLE.
    pub fn take_pending_scene_sync(&mut self) -> Option<SceneSyncEvent> {
        if !self.scene_sync_pending {
            return None;
        }
        self.scene_sync_pending = false;
        Some(self.build_scene_sync_event())
    }

    /// Encodes and emits an unsolicited `CMD_CUSTOM_SCENE_SYNC` (`0x330E1`, `sub=3, tag=0`) SysEx frame.
    pub fn emit_scene_sync_event<F>(&mut self, ev: &SceneSyncEvent, mut emit_sysex: F)
    where
        F: FnMut(&[u8]),
    {
        let mut wire = [0u8; SceneSyncEvent::MAX_WIRE_LEN];
        let len = ev.encode(&mut wire);
        if len > 0 {
            self.emit_packet(3, CMD_CUSTOM_SCENE_SYNC, &wire[..len], 0, &mut emit_sysex);
        }
    }

    /// Convenience helper: if a scene change is pending, emits its `CMD_CUSTOM_SCENE_SYNC` frame.
    pub fn flush_pending_scene_sync<F>(&mut self, emit_sysex: F) -> bool
    where
        F: FnMut(&[u8]),
    {
        if let Some(ev) = self.take_pending_scene_sync() {
            self.emit_scene_sync_event(&ev, emit_sysex);
            true
        } else {
            false
        }
    }

    /// Performs a scoped factory reset (`0` = globals, `1` = patches/scenes/MIDI/setlists, `2` = full).
    pub fn perform_factory_reset(&mut self, scope: u8) {
        let scope = scope.min(2);
        match scope {
            0 => {
                self.global = GlobalSettings::defaults();
                self.custom_lcd = CustomLcdLayout::default_for_screen(crate::CUSTOM_LCD_SCREEN_HOME);
                *self.custom_lcd_screen_mut(crate::CUSTOM_LCD_SCREEN_FX_EDIT) =
                    CustomLcdLayout::default_for_screen(crate::CUSTOM_LCD_SCREEN_FX_EDIT);
                *self.custom_lcd_screen_mut(crate::CUSTOM_LCD_SCREEN_STOMP) =
                    CustomLcdLayout::default_for_screen(crate::CUSTOM_LCD_SCREEN_STOMP);
                self.pending_lcd_layout_save = true;
                self.dsp.no_cab_left = self.global.no_cab_left;
                self.dsp.no_cab_right = self.global.no_cab_right;
                let taps = crate::ir_res_index_to_taps(self.global.ir_taps_pref as f32);
                self.dsp.set_ir_taps(taps);
                self.dsp.spillover_enabled = self.global.preset_spillover;
            }
            1 => {
                self.dsp.reset_defaults();
                self.loaded_nam_slot = None;
                self.loaded_nam_b_slot = None;
                self.loaded_cab_slot = None;
                self.ctrl_map = PresetControlMap::default();
                for cm in self.bank_ctrl_maps_mut().iter_mut() {
                    *cm = PresetControlMap::default();
                }
                self.midi_cfg = PresetMidiConfig::defaults();
                for cfg in self.bank_midi_cfgs_mut().iter_mut() {
                    *cfg = PresetMidiConfig::defaults();
                }
                if let Some(sb) = self.setlist_bank_mut_opt() {
                    sb.reset_defaults();
                }
                self.invalidate_scene_nam_cache();
                self.write_preset_snapshot(PRESET_SLOT_MIN, b"OpenGP150 Clean");
                let base_scenes = PresetScenes::from_preset_bytes(&self.active_preset);
                self.active_scenes = base_scenes;
                let active_copy = self.active_preset;
                let bank_presets = self.bank_presets_mut();
                for i in (PRESET_SLOT_MIN as usize)..=(PRESET_SLOT_MAX as usize) {
                    let mut tmp = active_copy;
                    tmp[4..6].copy_from_slice(&(i as u16).to_le_bytes());
                    if i != PRESET_SLOT_MIN as usize {
                        tmp[0x2c..0x3c].fill(0);
                        let label = b"OpenGP150 Bank";
                        tmp[0x2c..0x2c + label.len()].copy_from_slice(label);
                    }
                    bank_presets[i] = tmp;
                }
                for bs in self.bank_scenes_mut().iter_mut() {
                    *bs = base_scenes;
                }
                if self.seed_opening_preset {
                    self.apply_factory_opening_preset();
                }
                self.sync_dsp_from_active();
                self.mark_preset_saved();
            }
            _ => {
                self.init_defaults();
                if let Some(sb) = self.setlist_bank_mut_opt() {
                    sb.reset_defaults();
                }
                self.dsp.whitebox.spec = crate::whitebox::WhiteboxSpec::default();
                self.dsp.clear_fx_states();
                self.clear_asset_banks();
                if let Some(ub) = self.dsp.user_fx_bank_mut() {
                    ub.clear_all();
                }
                self.dirty_user_fx_mask = 0;
                self.erase_user_fx_mask = 0xFF;
            }
        }
        self.dirty_factory_reset = Some(scope);
    }

    /// Clears all in-memory user NAM and Cab IR bank buffers (used during full factory reset).
    pub fn clear_asset_banks(&mut self) {
        #[cfg(target_os = "none")]
        unsafe {
            for slot in (*SDRAM_NAM_BANK.0.get()).iter_mut() {
                slot.fill(0);
            }
            for slot in (*SDRAM_CAB_IR_BANK.0.get()).iter_mut() {
                slot.fill(0);
            }
            for slot in (*SDRAM_CAB_IR_BANK_R.0.get()).iter_mut() {
                slot.fill(0);
            }
            (*SDRAM_CAB_NAM_OPNM.0.get()).fill(0);
        }
        #[cfg(not(target_os = "none"))]
        {
            for slot in self.nam_bank.iter_mut() {
                slot.fill(0);
            }
            for slot in self.cab_ir_bank.iter_mut() {
                slot.fill(0);
            }
            for slot in self.cab_ir_bank_r.iter_mut() {
                slot.fill(0);
            }
            self.cab_nam_opnm = None;
        }
    }

    /// Attaches the external `.sdram_bss` `SetlistBank` storage on bare-metal firmware.
    #[cfg(target_os = "none")]
    pub unsafe fn attach_setlist_bank(&mut self, bank: &mut crate::SetlistBank) {
        self.setlist_bank_ptr = (bank as *mut crate::SetlistBank) as usize;
    }

    pub fn setlist_bank_ref(&self) -> Option<&crate::SetlistBank> {
        #[cfg(target_os = "none")]
        {
            if self.setlist_bank_ptr == 0 {
                None
            } else {
                Some(unsafe { &*(self.setlist_bank_ptr as *const crate::SetlistBank) })
            }
        }
        #[cfg(not(target_os = "none"))]
        {
            Some(&self.setlist_bank)
        }
    }

    pub fn setlist_bank_mut_opt(&mut self) -> Option<&mut crate::SetlistBank> {
        #[cfg(target_os = "none")]
        {
            if self.setlist_bank_ptr == 0 {
                None
            } else {
                Some(unsafe { &mut *(self.setlist_bank_ptr as *mut crate::SetlistBank) })
            }
        }
        #[cfg(not(target_os = "none"))]
        {
            Some(&mut self.setlist_bank)
        }
    }

    /// Activates `(list_idx, song_idx)` from the Setlist bank: loads preset, selects default scene,
    /// and applies optional song BPM override.
    pub fn select_setlist_song(&mut self, list_idx: u8, song_idx: u8) -> bool {
        let li = (list_idx as usize).min(crate::SETLIST_COUNT - 1);
        let Some((si, song)) = self.setlist_bank_ref().and_then(|b| {
            let sl = &b.lists[li];
            let cnt = sl.song_count.min(crate::SETLIST_MAX_SONGS as u8);
            if cnt == 0 {
                None
            } else {
                let si = song_idx.min(cnt - 1);
                Some((si, sl.songs[si as usize]))
            }
        }) else {
            return false;
        };
        self.global.active_setlist_idx = li as u8;
        self.global.active_song_idx = si;
        if self.global.preset_spillover {
            self.dsp.trigger_spillover(0.55);
        }
        self.load_bank_slot(song.preset_idx as u16);
        let _ = self.select_scene(song.default_scene);
        if song.bpm_tenths >= 400 {
            let bpm = ((song.bpm_tenths as u32 + 5) / 10).clamp(40, 300) as u16;
            self.drum.bpm = bpm;
            self.sync_bpm_to_delays(bpm);
        }
        true
    }

    /// Steps backward/forward inside the currently active Setlist (`FS A` = -1, `FS B` = +1).
    pub fn step_setlist_song(&mut self, delta: i32) -> bool {
        let li = (self.global.active_setlist_idx as usize).min(crate::SETLIST_COUNT - 1);
        let cur = self.global.active_song_idx;
        let next = self
            .setlist_bank_ref()
            .map(|b| b.lists[li].step_song(cur, delta));
        if let Some(next_idx) = next {
            self.select_setlist_song(li as u8, next_idx)
        } else {
            false
        }
    }

    /// Switches instantaneously (`<= 1` block, `2.5 ms` crossfade ramp, preserving Delay/Reverb tails)
    /// to scene `scene_idx` (`0=S1..3=S4`), syncing NAM/Cab assets only if the loaded slot actually changed.
    pub fn select_scene(&mut self, scene_idx: u8) -> bool {
        let need_asset_sync = self.select_scene_rt(scene_idx);
        if need_asset_sync {
            if self.defer_nam_prewarm {
                self.pending_scene_asset_sync = true;
            } else {
                self.sync_active_nam_and_cab_assets();
            }
        }
        true
    }

    pub fn copy_scene(&mut self, src_idx: u8, dst_idx: u8) {
        let s = (src_idx as usize).min(SCENE_COUNT - 1);
        let d = (dst_idx as usize).min(SCENE_COUNT - 1);
        self.active_scenes.scenes[d] = self.active_scenes.scenes[s];
        if d == self.active_scenes.active_scene as usize {
            let _ = self.select_scene(d as u8);
        }
    }

    pub fn reset_scene(&mut self, idx: u8) {
        let d = (idx as usize).min(SCENE_COUNT - 1);
        let base = PresetScenes::from_preset_bytes(&self.active_preset);
        self.active_scenes.scenes[d] = base.scenes[0];
        if d == self.active_scenes.active_scene as usize {
            let _ = self.select_scene(d as u8);
        }
    }

    pub fn bank_slot_mut(&mut self, idx: usize) -> Option<(&mut [u8; PRESET_LEN], &mut PresetControlMap)> {
        if idx < BANK_CACHE_SLOTS {
            #[cfg(target_os = "none")]
            let preset_ref = unsafe { &mut (*SDRAM_BANK_PRESETS.0.get())[idx] };
            #[cfg(not(target_os = "none"))]
            let preset_ref = &mut self.bank_presets[idx];
            #[cfg(target_os = "none")]
            let ctrl_ref = unsafe { &mut (*SDRAM_BANK_CTRL_MAPS.0.get())[idx] };
            #[cfg(not(target_os = "none"))]
            let ctrl_ref = &mut self.bank_ctrl_maps[idx];
            Some((preset_ref, ctrl_ref))
        } else {
            None
        }
    }

    pub fn switch_preset(&mut self, slot: u16) {
        self.dsp.spillover_enabled = self.global.preset_spillover;
        if self.global.preset_spillover {
            self.dsp.trigger_spillover(0.55);
        }
        self.load_bank_slot(slot);
    }

    pub fn step_preset(&mut self, delta: i8) {
        let cur = normalize_preset_slot(self.active_slot) as i16 - PRESET_SLOT_MIN as i16;
        let next = ((cur + delta as i16).rem_euclid(PRESET_SLOT_COUNT as i16)
            + PRESET_SLOT_MIN as i16) as u16;
        self.switch_preset(next);
    }

    pub fn toggle_slot_power(&mut self, slot_idx: usize) {
        let s = slot_idx.min(BLOCK_COUNT - 1);
        let en = !crate::is_effect_empty(self.dsp.slots[s].effect_id) && !self.dsp.slots[s].enabled;
        self.set_slot_power(s, en);
    }

    pub fn set_slot_param(&mut self, slot_idx: usize, param_idx: usize, val: f32) {
        let s = slot_idx.min(BLOCK_COUNT - 1);
        if crate::is_effect_empty(self.dsp.slots[s].effect_id) {
            return;
        }
        let cat = effect_category_from_id(self.dsp.slots[s].effect_id, s);
        let cur_model = effect_model_from_id(self.dsp.slots[s].effect_id, s);
        let safe_val = if val.is_finite() { val } else { 0.0 };
        let sc_idx = self.active_scenes.active_scene.min((SCENE_COUNT - 1) as u8) as usize;
        if is_model_select_param(cat, cur_model, param_idx) {
            if crate::model_count(cat) > 1 {
                let id = effect_id_for_model(cat, (safe_val.max(0.0) + 0.5) as usize);
                if sc_idx == 0 {
                    self.set_slot_effect_id(s, id);
                } else {
                    self.dsp.slots[s].effect_id = id;
                    let new_m = effect_model_from_id(id, s);
                    self.active_scenes.scenes[sc_idx].slot_model_overrides[s] = new_m as u8;
                    if !is_model_select_param(cat, new_m, MODEL_SELECT_PARAM_IDX) {
                        self.dsp.slots[s].params[MODEL_PARAM_IDX] = new_m as f32;
                    }
                    if matches!(cat, 3 | 6 | crate::CAT_AMP_MIX) {
                        self.sync_active_nam_and_cab_assets();
                    }
                }
                let new_m = effect_model_from_id(id, s);
                if sc_idx == 0 && !is_model_select_param(cat, new_m, MODEL_SELECT_PARAM_IDX) {
                    self.dsp.slots[s].params[MODEL_PARAM_IDX] = new_m as f32;
                    let off = preset_param_offset(s, MODEL_PARAM_IDX);
                    self.active_preset[off..off + 4].copy_from_slice(&(new_m as f32).to_le_bytes());
                }
            }
            if cat == 4 {
                self.sync_cab_match_for_amp(s);
            }
            return;
        }
        let p = param_idx.min(MAX_SLOT_PARAMS - 1);
        let eff_val = if cat == 3 && p == NAM_SLOT_PARAM_IDX {
            safe_val.clamp(1.0, NAM_BANK as f32)
        } else {
            safe_val
        };
        self.dsp.slots[s].params[p] = eff_val;
        if cat == 6 && p == crate::CAB_IR_RES_PARAM_IDX {
            // Global persistent IR length preference: update global + active preset and clear any
            // stale per-scene override so preset/scene switches never revert to 512.
            let taps = crate::ir_res_index_to_taps(eff_val);
            let pref = match taps {
                512 => 0u8,
                2048 => 2u8,
                _ => 1u8,
            };
            self.global.ir_taps_pref = pref;
            let pref_f = pref as f32;
            self.dsp.slots[s].params[p] = pref_f;
            let off = preset_param_offset(s, p);
            self.active_preset[off..off + 4].copy_from_slice(&pref_f.to_le_bytes());
            for sc in &mut self.active_scenes.scenes {
                sc.remove_param_override(s as u8, p as u8);
            }
            self.dsp.set_ir_taps(taps);
            self.dsp.ensure_ir_partitions_ready();
            return;
        }
        if sc_idx == 0 {
            let off = preset_param_offset(s, p);
            self.active_preset[off..off + 4].copy_from_slice(&eff_val.to_le_bytes());
        } else {
            self.record_scene_param(s, p, eff_val);
        }
        if cat == 6 && p == CAB_IR_SLOT_PARAM_IDX {
            self.select_cab_ir((eff_val.max(0.0) + 0.5) as usize);
        } else if cat == 3 && p == NAM_SLOT_PARAM_IDX {
            let nam_ord = (0..BLOCK_COUNT)
                .filter_map(|pos| {
                    let si = (self.dsp.order[pos] as usize).min(BLOCK_COUNT - 1);
                    let eid = self.dsp.slots[si].effect_id;
                    (!crate::is_effect_empty(eid) && effect_category_from_id(eid, si) == 3).then_some(si)
                })
                .position(|si| si == s)
                .unwrap_or(0);
            let slot_idx_1 = (eff_val.clamp(1.0, NAM_BANK as f32) + 0.5) as usize;
            if nam_ord == 0 {
                self.select_nam_model(slot_idx_1);
            } else {
                self.select_nam_b_model(slot_idx_1);
            }
        } else if cat == crate::CAT_AMP_MIX && (p == 0 || p == 6) {
            self.sync_amp_mix_assets();
        } else if cat == 4 {
            let model = effect_model_from_id(self.dsp.slots[s].effect_id, s);
            if p == crate::amp_cab_match_param_idx(model) {
                self.sync_cab_match_for_amp(s);
            }
        } else if cat == 8
            && effect_model_from_id(self.dsp.slots[s].effect_id, s) == 7
            && p == 2
        {
            // Auto Mix: 100% for PitchBend/DiveBomb (0..=9), 50% for Harmony/Detune (10..=15)
            let mode = (safe_val.clamp(0.0, 15.0) + 0.5) as usize;
            let auto_mix = if mode >= 10 { 50.0 } else { 100.0 };
            self.dsp.slots[s].params[0] = auto_mix;
            let off0 = preset_param_offset(s, 0);
            self.active_preset[off0..off0 + 4].copy_from_slice(&auto_mix.to_le_bytes());
        }
    }

    /// When `Cab Match` (`On`) is active on Whitebox `AMP` slot `amp_slot`, syncs the Built-In
    /// `CAB` slot's cab selection (`p[6]`) to match the amp without overwriting any User IR (`IR Slot >= 1`).
    pub fn sync_cab_match_for_amp(&mut self, amp_slot: usize) {
        let s = amp_slot.min(BLOCK_COUNT - 1);
        let eid = self.dsp.slots[s].effect_id;
        if crate::is_effect_empty(eid) || effect_category_from_id(eid, s) != 4 {
            return;
        }
        let model = effect_model_from_id(eid, s);
        let match_idx = crate::amp_cab_match_param_idx(model);
        if self.dsp.slots[s].params[match_idx] < 0.5 {
            return;
        }
        let matched = crate::cab_sim::WhiteboxCabId::matched_for_amp(
            crate::whitebox::BuiltinAmpId::from_usize(model),
        ) as u8 as f32;
        for c_idx in 0..BLOCK_COUNT {
            let c_eid = self.dsp.slots[c_idx].effect_id;
            if crate::is_effect_empty(c_eid) || effect_category_from_id(c_eid, c_idx) != 6 {
                continue;
            }
            if self.dsp.slots[c_idx].params[CAB_IR_SLOT_PARAM_IDX] >= 0.5 {
                continue;
            }
            self.dsp.slots[c_idx].params[6] = matched;
            let off = 0x84 + c_idx * 0x44 + 8 + 6 * 4;
            self.active_preset[off..off + 4].copy_from_slice(&matched.to_le_bytes());
        }
    }

    /// Syncs Dual-Source `AMP MIX` (`CAT_AMP_MIX`) NAM captures for Branch A (`Src A = 8..=17`)
    /// and dedicated SDRAM Branch B (`Src B = 8..=17`).
    #[inline(never)]
    pub fn sync_amp_mix_assets(&mut self) {
        let mut amp_mix_idx: Option<usize> = None;
        let mut enabled_nam_count = 0usize;
        for i in 0..BLOCK_COUNT {
            let eid = self.dsp.slots[i].effect_id;
            if crate::is_effect_empty(eid) {
                continue;
            }
            let cat = effect_category_from_id(eid, i);
            if cat == 3 && self.dsp.slots[i].enabled {
                enabled_nam_count += 1;
            }
            if cat == crate::CAT_AMP_MIX && amp_mix_idx.is_none() {
                amp_mix_idx = Some(i);
            }
        }
        let Some(slot_i) = amp_mix_idx else {
            return;
        };
        if !self.dsp.slots[slot_i].enabled {
            return;
        }
        if enabled_nam_count == 0 {
            let src_a_p = self.dsp.slots[slot_i].params[0];
            let src_a = if src_a_p.is_finite() {
                (src_a_p.clamp(0.0, (7 + NAM_BANK) as f32) + 0.5) as usize
            } else {
                0
            };
            if src_a >= 8 {
                let nam_slot = (src_a - 7).clamp(1, NAM_BANK);
                self.dsp.set_active_scene_nam_ptr(None);
                self.select_nam_model(nam_slot);
            }
        }
        if enabled_nam_count < 2 {
            let src_b_p = self.dsp.slots[slot_i].params[6];
            let src_b = if src_b_p.is_finite() {
                (src_b_p.clamp(0.0, (7 + NAM_BANK) as f32) + 0.5) as usize
            } else {
                2
            };
            if src_b >= 8 {
                let nam_slot = (src_b - 7).clamp(1, NAM_BANK);
                self.select_nam_b_model(nam_slot);
            }
        }
    }

    #[inline]
    pub fn cab_ir_bank(&self) -> &[[i16; CAB_IR_BANK_TAPS]; CAB_IR_BANK] {
        #[cfg(target_os = "none")]
        unsafe {
            &*SDRAM_CAB_IR_BANK.0.get()
        }
        #[cfg(not(target_os = "none"))]
        {
            &self.cab_ir_bank
        }
    }

    #[inline]
    pub fn cab_ir_bank_mut(&mut self) -> &mut [[i16; CAB_IR_BANK_TAPS]; CAB_IR_BANK] {
        #[cfg(target_os = "none")]
        unsafe {
            &mut *SDRAM_CAB_IR_BANK.0.get()
        }
        #[cfg(not(target_os = "none"))]
        {
            &mut self.cab_ir_bank
        }
    }

    #[inline]
    pub fn cab_ir_bank_r(&self) -> &[[i16; crate::CAB_STEREO_IR_TAPS]; CAB_IR_BANK] {
        #[cfg(target_os = "none")]
        unsafe {
            &*SDRAM_CAB_IR_BANK_R.0.get()
        }
        #[cfg(not(target_os = "none"))]
        {
            &self.cab_ir_bank_r
        }
    }

    #[inline]
    pub fn cab_ir_bank_r_mut(&mut self) -> &mut [[i16; crate::CAB_STEREO_IR_TAPS]; CAB_IR_BANK] {
        #[cfg(target_os = "none")]
        unsafe {
            &mut *SDRAM_CAB_IR_BANK_R.0.get()
        }
        #[cfg(not(target_os = "none"))]
        {
            &mut self.cab_ir_bank_r
        }
    }

    #[inline]
    pub fn nam_bank(&self) -> &[[u8; OPNM_WIRE_LEN]; NAM_BANK] {
        #[cfg(target_os = "none")]
        unsafe {
            &*SDRAM_NAM_BANK.0.get()
        }
        #[cfg(not(target_os = "none"))]
        {
            &self.nam_bank
        }
    }

    #[inline]
    pub fn nam_bank_mut(&mut self) -> &mut [[u8; OPNM_WIRE_LEN]; NAM_BANK] {
        #[cfg(target_os = "none")]
        unsafe {
            &mut *SDRAM_NAM_BANK.0.get()
        }
        #[cfg(not(target_os = "none"))]
        {
            &mut self.nam_bank
        }
    }

    /// Loads IR slot `idx` (`0` = built-in synthesized cab, `1..=CAB_IR_BANK` = user upload).
    #[inline(never)]
    pub fn select_cab_ir(&mut self, idx: usize) {
        if (1..=CAB_IR_BANK).contains(&idx) && self.cab_nam_slot == Some(idx - 1) {
            if !self.dsp.cab_is_nam {
                #[cfg(target_os = "none")]
                let res = {
                    let img = unsafe { &*SDRAM_CAB_NAM_OPNM.0.get() };
                    self.dsp.load_cab_nam_opnm(img, self.defer_nam_prewarm)
                };
                #[cfg(not(target_os = "none"))]
                let res = match self.cab_nam_opnm.as_deref() {
                    Some(img) => self.dsp.load_cab_nam_opnm(img, self.defer_nam_prewarm),
                    None => Err("no saved cab nam"),
                };
                if res.is_ok() {
                    self.loaded_cab_slot = Some(idx);
                    return;
                }
            } else {
                self.loaded_cab_slot = Some(idx);
                return;
            }
        }
        let has_user = (1..=CAB_IR_BANK).contains(&idx) && self.cab_ir_len[idx - 1] > 0;
        let eff_idx = if has_user { idx } else { 0 };
        if self.loaded_cab_slot == Some(eff_idx) {
            return;
        }
        if has_user {
            let slot = idx - 1;
            if self.cab_ir_stereo[slot] {
                let n = (self.cab_ir_len[slot] as usize).min(crate::CAB_STEREO_IR_TAPS);
                #[cfg(target_os = "none")]
                {
                    let tl = unsafe { &(&*SDRAM_CAB_IR_BANK.0.get())[slot][..n] };
                    let tr = unsafe { &(&*SDRAM_CAB_IR_BANK_R.0.get())[slot][..n] };
                    self.dsp.load_cab_ir_stereo_i16(tl, tr);
                }
                #[cfg(not(target_os = "none"))]
                {
                    self.dsp.load_cab_ir_stereo_i16(
                        &self.cab_ir_bank[slot][..n],
                        &self.cab_ir_bank_r[slot][..n],
                    );
                }
            } else {
                let n = (self.cab_ir_len[slot] as usize).min(CAB_IR_BANK_TAPS);
                #[cfg(target_os = "none")]
                {
                    let taps = unsafe { &(&*SDRAM_CAB_IR_BANK.0.get())[slot][..n] };
                    self.dsp.load_cab_ir_i16(taps);
                }
                #[cfg(not(target_os = "none"))]
                {
                    self.dsp.load_cab_ir_i16(&self.cab_ir_bank[slot][..n]);
                }
            }
        } else {
            self.dsp.load_default_ir();
        }
        self.loaded_cab_slot = Some(eff_idx);
    }

    /// Returns combined pre-NAM `(input_db, output_db)` of the active NAM slot (`(0.0, 0.0)` fallback).
    pub fn active_nam_knobs(&self) -> (f32, f32) {
        for i in 0..BLOCK_COUNT {
            if !crate::is_effect_empty(self.dsp.slots[i].effect_id)
                && effect_category_from_id(self.dsp.slots[i].effect_id, i) == 3
            {
                let p = &self.dsp.slots[i].params;
                let gain_v = if p[NAM_GAIN_PARAM_IDX].is_finite() {
                    p[NAM_GAIN_PARAM_IDX].clamp(0.0, 10.0)
                } else {
                    5.0
                };
                let gain_lin = crate::dsp::nam_gain_knob_to_linear(gain_v);
                let gain_db = if gain_lin <= 1e-6 {
                    -96.0
                } else {
                    crate::dsp::fast_log2(gain_lin) * 6.020_6
                };
                let in_cal = if p[NAM_IN_CAL_PARAM_IDX].is_finite() {
                    p[NAM_IN_CAL_PARAM_IDX].clamp(-20.0, 24.0)
                } else {
                    12.0
                };
                let tot_in = gain_db + (in_cal - 12.0);
                let l = if p[1].is_finite() {
                    if p[1] <= -23.95 { -96.0 } else { p[1].clamp(-24.0, 12.0) }
                } else {
                    0.0
                };
                return (tot_in, l);
            }
        }
        (0.0, 0.0)
    }

    /// Loads user NAM slot `idx` (`1..=NAM_BANK`). Empty/invalid slots mark the engine unloaded
    /// (clean unity passthrough — no fake placeholder model).
    /// Borrows directly from `.sdram_bss` / `self.nam_bank` with zero stack copy!
    #[inline(never)]
    pub fn select_nam_model(&mut self, idx: usize) {
        self.dsp.set_active_scene_nam_ptr(None);
        let has_user = (1..=NAM_BANK).contains(&idx) && self.nam_bank_ok[idx - 1];
        if !has_user {
            self.dsp.nam.loaded = false;
            self.dsp.nam.is_a2_lite = false;
            self.dsp.nam.weight_crc32 = 0;
            self.loaded_nam_slot = None;
            return;
        }
        if self.loaded_nam_slot == Some(idx)
            && self.dsp.nam.loaded
            && self.dsp.nam.weight_crc32 != 0
        {
            return;
        }
        #[cfg(target_os = "none")]
        let res = {
            let img = unsafe { &(&*SDRAM_NAM_BANK.0.get())[idx - 1] };
            if self.defer_nam_prewarm {
                self.dsp.nam.decode_opnm_deferred(img)
            } else {
                self.dsp.nam.decode_opnm(img)
            }
        };
        #[cfg(not(target_os = "none"))]
        let res = {
            let img = &self.nam_bank[idx - 1];
            if self.defer_nam_prewarm {
                self.dsp.nam.decode_opnm_deferred(img)
            } else {
                self.dsp.nam.decode_opnm(img)
            }
        };
        if res.is_ok() {
            self.loaded_nam_slot = Some(idx);
        } else {
            self.dsp.nam.loaded = false;
            self.dsp.nam.is_a2_lite = false;
            self.dsp.nam.weight_crc32 = 0;
            self.loaded_nam_slot = None;
        }
    }

    /// Loads user NAM slot `idx` (`1..=NAM_BANK`) into dedicated Branch B engine (`nam_b`, OCRAM-backed).
    #[inline(never)]
    pub fn select_nam_b_model(&mut self, idx: usize) {
        let has_user = (1..=NAM_BANK).contains(&idx) && self.nam_bank_ok[idx - 1];
        if !has_user {
            let b = self.dsp.nam_b_mut();
            b.loaded = false;
            b.is_a2_lite = false;
            b.weight_crc32 = 0;
            self.loaded_nam_b_slot = None;
            return;
        }
        let b_ok = {
            let b = self.dsp.nam_b_mut();
            b.loaded && b.weight_crc32 != 0
        };
        if self.loaded_nam_b_slot == Some(idx) && b_ok {
            return;
        }
        let defer = self.defer_nam_prewarm;
        #[cfg(target_os = "none")]
        let res = {
            let img = unsafe { &(&*SDRAM_NAM_BANK.0.get())[idx - 1] };
            if defer {
                self.dsp.nam_b_mut().decode_opnm_deferred(img)
            } else {
                self.dsp.nam_b_mut().decode_opnm(img)
            }
        };
        #[cfg(not(target_os = "none"))]
        let res = {
            let img = self.nam_bank[idx - 1];
            if defer {
                self.dsp.nam_b_mut().decode_opnm_deferred(&img)
            } else {
                self.dsp.nam_b_mut().decode_opnm(&img)
            }
        };
        if res.is_ok() {
            self.loaded_nam_b_slot = Some(idx);
        } else {
            let b = self.dsp.nam_b_mut();
            b.loaded = false;
            b.is_a2_lite = false;
            b.weight_crc32 = 0;
            self.loaded_nam_b_slot = None;
        }
    }

    /// Reads user Cab IR bank slot `bank_idx` (`0..CAB_IR_BANK`) for NOR flash persistence.
    pub fn cab_bank_slot_data(&self, bank_idx: usize) -> Option<(&LibSlotMeta, &[i16])> {
        if bank_idx < CAB_IR_BANK {
            let n = (self.cab_ir_len[bank_idx] as usize).min(CAB_IR_BANK_TAPS);
            Some((&self.cab_slots_ref()[bank_idx], &self.cab_ir_bank()[bank_idx][..n]))
        } else {
            None
        }
    }

    /// Reads user Cab IR bank slot `bank_idx` with optional stereo right channel taps for flash persistence.
    pub fn cab_bank_slot_data_stereo(
        &self,
        bank_idx: usize,
    ) -> Option<(&LibSlotMeta, &[i16], Option<&[i16]>)> {
        if bank_idx < CAB_IR_BANK {
            let n = (self.cab_ir_len[bank_idx] as usize).min(CAB_IR_BANK_TAPS);
            let r = if self.cab_ir_stereo[bank_idx] {
                let rn = n.min(crate::CAB_STEREO_IR_TAPS);
                Some(&self.cab_ir_bank_r()[bank_idx][..rn])
            } else {
                None
            };
            Some((&self.cab_slots_ref()[bank_idx], &self.cab_ir_bank()[bank_idx][..n], r))
        } else {
            None
        }
    }

    /// Restores user Cab IR bank slot `bank_idx` (`0..CAB_IR_BANK`) from NOR flash.
    pub fn restore_cab_bank_slot(&mut self, bank_idx: usize, name: &[u8; 16], taps: &[i16]) {
        let mut long_name = [0u8; SLOT_LONG_NAME_LEN];
        sanitize_model_display_name(name, &mut long_name);
        self.restore_cab_bank_slot_long(bank_idx, name, &long_name, taps);
    }

    pub fn restore_cab_bank_slot_long(
        &mut self,
        bank_idx: usize,
        name: &[u8; 16],
        long_name: &[u8; SLOT_LONG_NAME_LEN],
        taps: &[i16],
    ) {
        if bank_idx >= CAB_IR_BANK || taps.is_empty() {
            return;
        }
        let n = taps.len().min(CAB_IR_BANK_TAPS);
        self.cab_slots_mut()[bank_idx].occupied = true;
        self.cab_slots_mut()[bank_idx].name = *name;
        self.cab_long_names_mut()[bank_idx] = *long_name;
        self.cab_ir_bank_mut()[bank_idx][..n].copy_from_slice(&taps[..n]);
        self.cab_ir_len[bank_idx] = n as u16;
        self.loaded_cab_slot = None;
    }

    /// Reads user NAM bank slot `bank_idx` (`0..NAM_BANK`) for NOR flash persistence.
    pub fn nam_bank_slot_data(&self, bank_idx: usize) -> Option<(&LibSlotMeta, bool, &[u8; OPNM_WIRE_LEN])> {
        if bank_idx < NAM_BANK {
            Some((&self.nam_slots_ref()[bank_idx], self.nam_bank_ok[bank_idx], &self.nam_bank()[bank_idx]))
        } else {
            None
        }
    }

    /// Restores user NAM bank slot `bank_idx` (`0..NAM_BANK`) from NOR flash.
    pub fn restore_nam_bank_slot(&mut self, bank_idx: usize, name: &[u8; 16], opnm: &[u8; OPNM_WIRE_LEN]) {
        let mut long_name = [0u8; SLOT_LONG_NAME_LEN];
        sanitize_model_display_name(name, &mut long_name);
        self.restore_nam_bank_slot_long(bank_idx, name, &long_name, opnm);
    }

    /// Commits a Cab IR slot already read in-place into `cab_ir_bank_mut()[bank_idx]` (zero stack copy).
    pub fn commit_restored_cab_slot_in_place(
        &mut self,
        bank_idx: usize,
        name: &[u8; 16],
        long_name: &[u8; SLOT_LONG_NAME_LEN],
        tap_count: usize,
    ) {
        self.commit_restored_cab_slot_in_place_stereo(bank_idx, name, long_name, tap_count, false);
    }

    /// Commits a mono or stereo Cab IR slot read in-place from NOR flash.
    pub fn commit_restored_cab_slot_in_place_stereo(
        &mut self,
        bank_idx: usize,
        name: &[u8; 16],
        long_name: &[u8; SLOT_LONG_NAME_LEN],
        tap_count: usize,
        is_stereo: bool,
    ) {
        if bank_idx >= CAB_IR_BANK || tap_count == 0 {
            return;
        }
        self.cab_slots_mut()[bank_idx].occupied = true;
        self.cab_slots_mut()[bank_idx].name = *name;
        self.cab_long_names_mut()[bank_idx] = *long_name;
        self.cab_ir_len[bank_idx] = tap_count.min(CAB_IR_BANK_TAPS) as u16;
        self.cab_ir_stereo[bank_idx] = is_stereo;
        self.loaded_cab_slot = None;
    }

    /// Commits a NAM slot already read in-place into `nam_bank_mut()[bank_idx]` (zero stack copy).
    pub fn commit_restored_nam_slot_in_place(
        &mut self,
        bank_idx: usize,
        name: &[u8; 16],
        long_name: &[u8; SLOT_LONG_NAME_LEN],
    ) {
        if bank_idx >= NAM_BANK {
            return;
        }
        self.nam_slots_mut()[bank_idx].occupied = true;
        self.nam_slots_mut()[bank_idx].name = *name;
        self.nam_long_names_mut()[bank_idx] = *long_name;
        self.nam_bank_ok[bank_idx] = true;
        self.loaded_nam_slot = None;
        self.loaded_nam_b_slot = None;
        self.invalidate_scene_nam_cache();
    }

    pub fn restore_nam_bank_slot_long(
        &mut self,
        bank_idx: usize,
        name: &[u8; 16],
        long_name: &[u8; SLOT_LONG_NAME_LEN],
        opnm: &[u8; OPNM_WIRE_LEN],
    ) {
        if bank_idx >= NAM_BANK {
            return;
        }
        self.nam_slots_mut()[bank_idx].occupied = true;
        self.nam_slots_mut()[bank_idx].name = *name;
        self.nam_long_names_mut()[bank_idx] = *long_name;
        self.nam_bank_mut()[bank_idx] = *opnm;
        self.nam_bank_ok[bank_idx] = true;
        self.loaded_nam_slot = None;
        self.loaded_nam_b_slot = None;
        self.invalidate_scene_nam_cache();
    }

    /// Returns the human-readable display name for NAM slot param `1..=NAM_BANK`.
    pub fn nam_slot_display_name(&self, slot_param: usize) -> &str {
        let idx = if slot_param == 0 { 0 } else { slot_param - 1 };
        if idx < NAM_BANK {
            if self.nam_slots_ref()[idx].occupied {
                let s = decode_cstr(&self.nam_long_names_ref()[idx]).trim();
                if !s.is_empty() {
                    return s;
                }
                let s16 = decode_cstr(&self.nam_slots_ref()[idx].name).trim();
                if !s16.is_empty() {
                    return s16;
                }
            }
            const EMPTY_LABELS: [&str; NAM_BANK] = [
                "NAM Slot 1 (Empty)",
                "NAM Slot 2 (Empty)",
                "NAM Slot 3 (Empty)",
                "NAM Slot 4 (Empty)",
                "NAM Slot 5 (Empty)",
                "NAM Slot 6 (Empty)",
                "NAM Slot 7 (Empty)",
                "NAM Slot 8 (Empty)",
                "NAM Slot 9 (Empty)",
                "NAM Slot 10 (Empty)",
                "NAM Slot 11 (Empty)",
                "NAM Slot 12 (Empty)",
                "NAM Slot 13 (Empty)",
                "NAM Slot 14 (Empty)",
                "NAM Slot 15 (Empty)",
            ];
            return EMPTY_LABELS[idx];
        }
        "NAM Slot 1 (Empty)"
    }

    /// Returns the human-readable display name for CAB slot param `0` (Whitebox Cab) or `1..=CAB_IR_BANK`.
    pub fn cab_slot_display_name(&self, slot_param: usize) -> &str {
        if slot_param == 0 {
            return "Whitebox Cab";
        }
        let idx = slot_param - 1;
        if idx < CAB_IR_BANK {
            if self.cab_slots_ref()[idx].occupied {
                let s = decode_cstr(&self.cab_long_names_ref()[idx]).trim();
                if !s.is_empty() {
                    return s;
                }
                let s16 = decode_cstr(&self.cab_slots_ref()[idx].name).trim();
                if !s16.is_empty() {
                    return s16;
                }
            }
            const EMPTY_IR_LABELS: [&str; CAB_IR_BANK] = [
                "IR Slot 1 (Empty)",
                "IR Slot 2 (Empty)",
                "IR Slot 3 (Empty)",
                "IR Slot 4 (Empty)",
                "IR Slot 5 (Empty)",
                "IR Slot 6 (Empty)",
                "IR Slot 7 (Empty)",
                "IR Slot 8 (Empty)",
                "IR Slot 9 (Empty)",
                "IR Slot 10 (Empty)",
            ];
            return EMPTY_IR_LABELS[idx];
        }
        "Whitebox Cab"
    }

    /// Stores an uploaded IR (mono 24-bit `i32` taps or `STIR` stereo `1 -> 2` IR) into `bank_idx`.
    fn store_cab_ir(&mut self, bank_idx: usize, payload: &[u8]) -> bool {
        if bank_idx >= CAB_IR_BANK {
            return false;
        }
        if payload.len() >= 16 && payload[0..4] == crate::STIR_MAGIC {
            let raw_taps = u16::from_le_bytes([payload[6], payload[7]]) as usize;
            let max_fit = ((payload.len() - 16) / 8).min(crate::CAB_STEREO_IR_TAPS);
            let n = raw_taps.min(max_fit);
            if n == 0 {
                return false;
            }
            let r_base = 16 + n * 4;
            {
                let bank_l = self.cab_ir_bank_mut();
                bank_l[bank_idx].fill(0);
                for i in 0..n {
                    let o = 16 + i * 4;
                    let s = i32::from_le_bytes([payload[o], payload[o + 1], payload[o + 2], payload[o + 3]]);
                    bank_l[bank_idx][i] = (s >> 8).clamp(-32768, 32767) as i16;
                }
            }
            {
                let bank_r = self.cab_ir_bank_r_mut();
                bank_r[bank_idx].fill(0);
                for i in 0..n {
                    let o = r_base + i * 4;
                    let s = i32::from_le_bytes([payload[o], payload[o + 1], payload[o + 2], payload[o + 3]]);
                    bank_r[bank_idx][i] = (s >> 8).clamp(-32768, 32767) as i16;
                }
            }
            self.cab_ir_len[bank_idx] = n as u16;
            self.cab_ir_stereo[bank_idx] = true;
            return true;
        }
        let n = (payload.len() / 4).min(CAB_IR_BANK_TAPS);
        {
            let bank = self.cab_ir_bank_mut();
            bank[bank_idx].fill(0);
            for i in 0..n {
                let o = i * 4;
                let s = i32::from_le_bytes([payload[o], payload[o + 1], payload[o + 2], payload[o + 3]]);
                bank[bank_idx][i] = (s >> 8).clamp(-32768, 32767) as i16;
            }
        }
        self.cab_ir_len[bank_idx] = n as u16;
        self.cab_ir_stereo[bank_idx] = false;
        n > 0
    }

    /// Points every CAB / NAM block at the given slot param value (used after an app upload).
    fn point_blocks_at(&mut self, cat: usize, p_idx: usize, v: f32) {
        for s in 0..BLOCK_COUNT {
            if !crate::is_effect_empty(self.dsp.slots[s].effect_id)
                && effect_category_from_id(self.dsp.slots[s].effect_id, s) == cat
            {
                self.dsp.slots[s].params[p_idx] = v;
                let off = 0x84 + s * 0x44 + 8 + p_idx * 4;
                self.active_preset[off..off + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
    }

    pub fn set_slot_route(&mut self, slot_idx: usize, route: u8) {
        let s = slot_idx.min(BLOCK_COUNT - 1);
        let r = route.min(2);
        self.dsp.routes[s] = r;
        self.active_preset[0x6c + s] = r;
    }

    pub fn can_set_slot_effect(&self, slot_idx: usize, effect_id: u32) -> bool {
        crate::is_effect_empty(effect_id)
            || effect_category_from_id(effect_id, slot_idx) != crate::CAT_USB_FX_LOOP
            || !self.dsp.slots.iter().enumerate().any(|(slot, fx)| {
                slot != slot_idx
                    && !crate::is_effect_empty(fx.effect_id)
                    && effect_category_from_id(fx.effect_id, slot) == crate::CAT_USB_FX_LOOP
            })
    }

    pub fn set_slot_effect_id(&mut self, slot_idx: usize, effect_id: u32) {
        let s = slot_idx.min(BLOCK_COUNT - 1);
        let base = 0x84 + s * 0x44;
        if crate::is_effect_empty(effect_id) {
            let old_id = self.dsp.slots[s].effect_id;
            let was_nam = !crate::is_effect_empty(old_id)
                && effect_category_from_id(old_id, s) == 3;
            self.dsp.slots[s].enabled = false;
            self.dsp.slots[s].effect_id = crate::EFFECT_ID_EMPTY;
            self.dsp.slots[s].params = [0.0; MAX_SLOT_PARAMS];
            self.dsp.clear_slot_state(s);
            self.active_preset[base] = 0;
            self.active_preset[base + 1] = 0;
            self.active_preset[base + 4..base + 8].copy_from_slice(&crate::EFFECT_ID_EMPTY.to_le_bytes());
            self.active_preset[base + 8..base + 8 + 15 * 4].fill(0);
            self.active_preset[PRESET_EXT_PARAMS_OFFSET + s * 12..PRESET_EXT_PARAMS_OFFSET + s * 12 + 12].fill(0);
            if was_nam {
                self.sync_active_nam_and_cab_assets();
            }
            return;
        }
        let old_id = self.dsp.slots[s].effect_id;
        let old_cat = if crate::is_effect_empty(old_id) {
            255
        } else {
            effect_category_from_id(old_id, s)
        };
        if old_id != effect_id {
            let old_empty = crate::is_effect_empty(old_id);
            let old_m = effect_model_from_id(old_id, s);
            let new_cat = effect_category_from_id(effect_id, s);
            let new_m = effect_model_from_id(effect_id, s);
            let old_p = self.dsp.slots[s].params;
            self.dsp.slots[s].effect_id = effect_id;
            self.dsp.clear_slot_state(s);
            if s == 4 && new_cat == 4 {
                self.dsp.whitebox.spec.active_schematic_id =
                    (new_m as u8).min((crate::whitebox::BUILTIN_AMP_COUNT - 1) as u8);
            }

            let layout_differs = old_empty
                || old_cat != new_cat
                || (new_cat == 0 && (old_m == 0) != (new_m == 0))
                || (new_cat == 4 && old_m != new_m)
                || (new_cat == crate::CAT_EQ && old_m != new_m && !(matches!(old_m, 3 | 4) && matches!(new_m, 3 | 4)))
                || new_cat == 8;
            if layout_differs {
                let mut next_p = default_params_for_effect(effect_id, s);
                if new_cat == 3 && next_p[NAM_SLOT_PARAM_IDX] < 0.5 {
                    if let Some(first_ok) = self.nam_bank_ok.iter().position(|&ok| ok) {
                        next_p[NAM_SLOT_PARAM_IDX] = (first_ok + 1) as f32;
                    }
                } else if !old_empty && old_cat == new_cat && new_cat == 4 {
                    // Preserve common Gain..Presence knobs (0..=5); reset model-specific switches/channels (6..14).
                    next_p[0..=5].copy_from_slice(&old_p[0..=5]);
                } else if !old_empty && old_cat == new_cat && new_cat == 8 {
                    // Preserve common modulation Rate, Depth, Tone, Spread across models; keep model-specific Mix/Options.
                    next_p[1] = old_p[1].clamp(0.05, 10.0);
                    next_p[2] = old_p[2].clamp(0.0, 100.0);
                    if old_p[5] >= 800.0 {
                        next_p[5] = old_p[5].clamp(800.0, 20000.0);
                    }
                    next_p[6] = old_p[6].clamp(0.0, 180.0);
                }
                self.dsp.slots[s].params = next_p;
                for (idx, &v) in next_p.iter().enumerate() {
                    let off = preset_param_offset(s, idx);
                    self.active_preset[off..off + 4].copy_from_slice(&v.to_le_bytes());
                }
            }
        }
        self.active_preset[base + 4..base + 8].copy_from_slice(&effect_id.to_le_bytes());
        let final_cat = effect_category_from_id(effect_id, s);
        if matches!(old_cat, 3 | 6 | crate::CAT_AMP_MIX)
            || matches!(final_cat, 3 | 6 | crate::CAT_AMP_MIX)
        {
            self.sync_active_nam_and_cab_assets();
        } else if final_cat == 4 {
            self.sync_cab_match_for_amp(s);
        }
    }

    pub fn sync_bpm_to_delays(&mut self, bpm: u16) {
        let clamped_bpm = bpm.clamp(40, 250);
        self.dsp.tempo_bpm = clamped_bpm;
        self.drum.bpm = clamped_bpm;
    }

    pub fn set_drum_bpm(&mut self, bpm: u16) {
        let clamped = bpm.clamp(40, 250);
        self.drum.bpm = clamped;
        if self.drum.sync {
            self.dsp.tempo_bpm = clamped;
        }
    }

    pub fn set_drum_sync(&mut self, sync: bool) {
        self.drum.sync = sync;
        self.dsp.tempo_bpm = if sync {
            self.drum.bpm.clamp(40, 250)
        } else {
            self.preset_saved_bpm()
        };
    }

    pub fn apply_drum_tap_tempo(&mut self, now_ms: u32) {
        let dt = now_ms.saturating_sub(self.last_tap_ms);
        self.last_tap_ms = now_ms;
        if (240..=1500).contains(&dt) {
            let bpm = ((60_000u32 + dt / 2) / dt).clamp(40, 250) as u16;
            self.set_drum_bpm(bpm);
        }
    }

    /// Computes Delay/Global BPM using a running average of the last 3 intervals (up to 4 taps)
    /// with a `2.5 s` timeout, syncing delays and drum tempo whenever active.
    pub fn apply_tap_tempo(&mut self, _target_slot: usize, now_ms: u32) {
        if !self.tap_active {
            self.tap_active = true;
            self.last_tap_ms = now_ms;
            self.tap_count = 0;
            return;
        }
        let dt = now_ms.wrapping_sub(self.last_tap_ms);
        if dt > 2500 {
            self.last_tap_ms = now_ms;
            self.tap_count = 0;
            return;
        }
        if dt < 240 {
            return;
        }
        self.last_tap_ms = now_ms;
        let idx = (self.tap_count as usize).min(2);
        if (self.tap_count as usize) < 3 {
            self.tap_intervals_ms[idx] = dt as u16;
            self.tap_count += 1;
        } else {
            self.tap_intervals_ms[0] = self.tap_intervals_ms[1];
            self.tap_intervals_ms[1] = self.tap_intervals_ms[2];
            self.tap_intervals_ms[2] = dt as u16;
        }
        let cnt = self.tap_count.max(1) as u32;
        let sum: u32 = self.tap_intervals_ms[..cnt as usize]
            .iter()
            .map(|&v| v as u32)
            .sum();
        let avg = (sum + cnt / 2) / cnt;
        if avg >= 240 {
            let bpm = ((60_000u32 + avg / 2) / avg).clamp(40, 250) as u16;
            self.sync_bpm_to_delays(bpm);
        }
    }

    pub fn set_slot_power(&mut self, slot_idx: usize, enabled: bool) {
        let s = slot_idx.min(BLOCK_COUNT - 1);
        if crate::is_effect_empty(self.dsp.slots[s].effect_id) {
            self.dsp.slots[s].enabled = false;
            self.active_preset[0x84 + s * 0x44] = 0;
            self.active_preset[0x84 + s * 0x44 + 1] = 0;
            self.record_scene_power(s, false);
            return;
        }
        self.dsp.slots[s].enabled = enabled;
        self.record_scene_power(s, enabled);
        if self.active_scenes.active_scene == 0 {
            self.active_preset[0x84 + s * 0x44] = u8::from(enabled);
        }
        let cat = effect_category_from_id(self.dsp.slots[s].effect_id, s);
        if !enabled {
            let trails = (cat == 9 && self.dsp.slots[s].params[10] >= 0.5)
                || (cat == 10 && self.dsp.slots[s].params[9] >= 0.5);
            if !trails {
                self.dsp.clear_slot_state(s);
            }
        }
        if matches!(cat, 3 | 6 | crate::CAT_AMP_MIX) {
            self.sync_active_nam_and_cab_assets();
        }
    }

    /// Computes live 12-bit stomp tile illumination bitmask reflecting actual block/state polarity.
    pub fn stomp_active_mask(&self) -> u16 {
        let mut mask = 0u16;
        for (i, st) in self.midi_cfg.stomps.iter().enumerate() {
            if !st.enabled {
                continue;
            }
            let t0 = st.targets[0];
            let on = match StompTargetKind::from_u8(t0.kind) {
                StompTargetKind::BlockBypass => {
                    let s = (t0.slot as usize).min(BLOCK_COUNT - 1);
                    let en = !crate::is_effect_empty(self.dsp.slots[s].effect_id)
                        && self.dsp.slots[s].enabled;
                    en ^ t0.invert
                }
                StompTargetKind::AmpMixAB => {
                    let mix_slot = self.find_amp_mix_slot().unwrap_or(t0.slot as usize);
                    let b_on = self.dsp.slots[mix_slot].params[12] >= 50.0;
                    b_on ^ t0.invert
                }
                StompTargetKind::MultiBlockBypass => {
                    let mask = if st.block_mask != 0 {
                        st.block_mask
                    } else {
                        1u16 << (t0.slot as usize).min(BLOCK_COUNT - 1)
                    };
                    let mut any_on = false;
                    for s in 0..BLOCK_COUNT {
                        if ((mask >> s) & 1) != 0
                            && !crate::is_effect_empty(self.dsp.slots[s].effect_id)
                            && self.dsp.slots[s].enabled
                        {
                            any_on = true;
                            break;
                        }
                    }
                    any_on ^ t0.invert
                }
                StompTargetKind::SlotABSwap => {
                    let sb = (t0.param as usize).min(BLOCK_COUNT - 1);
                    let b_on = !crate::is_effect_empty(self.dsp.slots[sb].effect_id)
                        && self.dsp.slots[sb].enabled;
                    b_on ^ t0.invert
                }
                StompTargetKind::Tuner => self.tuner.enabled ^ t0.invert,
                StompTargetKind::DrumToggle => self.drum.enabled ^ t0.invert,
                StompTargetKind::TogglePatchStompMode => (self.global.footswitch_mode == 1) ^ t0.invert,
                StompTargetKind::SceneSelect => {
                    (self.active_scenes.active_scene == t0.param.min((crate::SCENE_COUNT - 1) as u8))
                        ^ t0.invert
                }
                StompTargetKind::LooperRecPlay => {
                    matches!(
                        self.looper.state,
                        crate::looper::LooperState::Recording
                            | crate::looper::LooperState::Playing
                            | crate::looper::LooperState::Overdubbing
                    ) ^ t0.invert
                }
                _ => ((self.midi_router.stomp_latched >> i) & 1) != 0,
            };
            if on {
                mask |= 1u16 << i;
            }
        }
        mask
    }

    fn find_amp_mix_slot(&self) -> Option<usize> {
        for i in 0..BLOCK_COUNT {
            if crate::is_amp_mix_effect(self.dsp.slots[i].effect_id, i) {
                return Some(i);
            }
        }
        None
    }

    /// Executes Stomp slot `idx` (`0..12`). Returns `MidiProcessOutcome` including optional MIDI TX feedback.
    pub fn trigger_stomp_slot(
        &mut self,
        idx: usize,
        pressed: bool,
        explicit_state: Option<bool>,
        now_ms: u32,
    ) -> MidiProcessOutcome {
        let mut out = MidiProcessOutcome::default();
        if idx >= STOMP_SLOT_COUNT {
            return out;
        }
        let stomp = self.midi_cfg.stomps[idx];
        if !stomp.enabled {
            return out;
        }
        // Behavior 0 = LatchToggle: ignore release events; flip current logical state on press.
        // Behavior 1 = MomentaryHold: press = ON, release = OFF.
        // Behavior 2 = CcThreshold: >=64 = ON, <64 = OFF.
        let want_active = match stomp.behavior {
            1 => pressed,
            2 => explicit_state.unwrap_or(pressed),
            _ => {
                if !pressed {
                    return out;
                }
                let cur_mask = self.stomp_active_mask();
                ((cur_mask >> idx) & 1) == 0
            }
        };
        if want_active {
            self.midi_router.stomp_latched |= 1u16 << idx;
        } else {
            self.midi_router.stomp_latched &= !(1u16 << idx);
        }

        out.handled = true;
        out.need_ui_redraw = true;

        for t in stomp.targets {
            match StompTargetKind::from_u8(t.kind) {
                StompTargetKind::None => {}
                StompTargetKind::BlockBypass => {
                    self.set_slot_power(t.slot as usize, want_active ^ t.invert);
                    out.dirty_preset = true;
                }
                StompTargetKind::AmpMixAB => {
                    if let Some(s) = self.find_amp_mix_slot() {
                        let b_sel = want_active ^ t.invert;
                        let blend = if b_sel { 100.0 } else { 0.0 };
                        self.dsp.slots[s].enabled = true;
                        self.active_preset[0x84 + s * 0x44] = 1;
                        self.dsp.queue_midi_smooth_param(s, 12, blend, false);
                        let off = preset_param_offset(s, 12);
                        self.active_preset[off..off + 4].copy_from_slice(&blend.to_le_bytes());
                        out.dirty_preset = true;
                    }
                }
                StompTargetKind::AmpModeSwitch => {
                    if !pressed && stomp.behavior == 1 && !want_active {
                        continue;
                    }
                    let s = (t.slot as usize).min(BLOCK_COUNT - 1);
                    let eid = self.dsp.slots[s].effect_id;
                    if !crate::is_effect_empty(eid) {
                        let descs = effect_param_descs(eid, s);
                        if let Some(desc) = descs.iter().find(|d| d.param_idx == t.param) {
                            let p = desc.param_idx as usize;
                            let cur = self.dsp.slots[s].params[p];
                            let next = if cur + 0.5 >= desc.max {
                                desc.min
                            } else {
                                step_param_value(desc, cur, 1)
                            };
                            self.set_slot_param(s, p, next);
                            out.dirty_preset = true;
                        }
                    }
                }
                StompTargetKind::TapTempo => {
                    if pressed {
                        self.apply_tap_tempo(t.slot as usize, now_ms);
                        out.dirty_preset = true;
                    }
                }
                StompTargetKind::Tuner => {
                    self.tuner.enabled = want_active ^ t.invert;
                }
                StompTargetKind::TogglePatchStompMode => {
                    if pressed || stomp.behavior != 0 {
                        self.global.footswitch_mode = u8::from(want_active ^ t.invert);
                        out.dirty_global = true;
                    }
                }
                StompTargetKind::PresetUp => {
                    if pressed {
                        self.step_preset(1);
                        out.switched_preset = true;
                    }
                }
                StompTargetKind::PresetDown => {
                    if pressed {
                        self.step_preset(-1);
                        out.switched_preset = true;
                    }
                }
                StompTargetKind::DrumToggle => {
                    self.drum.enabled = want_active ^ t.invert;
                }
                StompTargetKind::SceneSelect => {
                    if pressed || stomp.behavior != 0 {
                        let _ = self.select_scene(t.param.min((crate::SCENE_COUNT - 1) as u8));
                        out.dirty_preset = true;
                    }
                }
                StompTargetKind::SceneNext => {
                    if pressed {
                        let next = (self.active_scenes.active_scene + 1) % (crate::SCENE_COUNT as u8);
                        let _ = self.select_scene(next);
                        out.dirty_preset = true;
                    }
                }
                StompTargetKind::ScenePrev => {
                    if pressed {
                        let cnt = crate::SCENE_COUNT as u8;
                        let prev = (self.active_scenes.active_scene + cnt - 1) % cnt;
                        let _ = self.select_scene(prev);
                        out.dirty_preset = true;
                    }
                }
                StompTargetKind::LooperRecPlay => {
                    if pressed {
                        self.looper_action(0);
                    }
                }
                StompTargetKind::LooperStop => {
                    if pressed {
                        self.looper_action(1);
                    }
                }
                StompTargetKind::MultiBlockBypass => {
                    let mask = if stomp.block_mask != 0 {
                        stomp.block_mask
                    } else {
                        1u16 << (t.slot as usize).min(BLOCK_COUNT - 1)
                    };
                    self.dsp.trigger_scene_ramp();
                    let target_on = want_active ^ t.invert;
                    for s in 0..BLOCK_COUNT {
                        if ((mask >> s) & 1) != 0 {
                            self.set_slot_power(s, target_on);
                        }
                    }
                    out.dirty_preset = true;
                }
                StompTargetKind::SlotABSwap => {
                    let sa = (t.slot as usize).min(BLOCK_COUNT - 1);
                    let sb = (t.param as usize).min(BLOCK_COUNT - 1);
                    let state_b = want_active ^ t.invert;
                    self.dsp.trigger_scene_ramp();
                    if sa != sb {
                        self.set_slot_power(sa, !state_b);
                        self.set_slot_power(sb, state_b);
                    } else {
                        self.set_slot_power(sa, state_b);
                    }
                    out.dirty_preset = true;
                }
                StompTargetKind::LooperUndoClear => {
                    if pressed {
                        self.looper_action(3);
                    }
                }
            }
        }

        if out.dirty_preset {
            self.save_active_to_bank_if_auto();
        }
        if self.global.midi_tx_feedback && stomp.trigger_kind == 1 {
            let ch = if stomp.midi_ch > 0 {
                (stomp.midi_ch - 1) & 0x0F
            } else if self.global.midi_channel > 0 {
                (self.global.midi_channel - 1) & 0x0F
            } else {
                0
            };
            out.feedback_len = 3;
            out.feedback = [0xB0 | ch, stomp.trigger_num & 0x7F, if want_active { 127 } else { 0 }];
            self.midi_router.usb_tx_cnt = self.midi_router.usb_tx_cnt.wrapping_add(1);
        }
        out
    }

    pub fn midi_diag(&self) -> MidiDiagSnapshot {
        let mut learn_wire = [0u8; 8];
        self.midi_router.learn.encode(&mut learn_wire);
        MidiDiagSnapshot {
            usb_midi_rx: self.midi_router.usb_rx_cnt,
            ble_midi_rx: self.midi_router.ble_rx_cnt,
            trs_midi_rx: self.midi_router.trs_rx_cnt,
            usb_midi_tx: self.midi_router.usb_tx_cnt,
            last_transport: self.midi_router.last_transport,
            last_status: self.midi_router.last_status,
            last_d1: self.midi_router.last_d1,
            last_d2: self.midi_router.last_d2,
            midi_ch: self.global.midi_channel,
            midi_in_source: self.global.midi_in_source,
            jack_mode: self.global.ext_jack_mode,
            footswitch_mode: self.global.footswitch_mode,
            stomp_active_mask: self.stomp_active_mask(),
            clock_bpm: self.midi_router.clock.locked_bpm,
            clock_locked: self.midi_router.clock.active,
            bank_msb: self.midi_router.bank_msb,
            learn_wire,
        }
    }

    /// Unified router fed concurrently by USB-MIDI, BLE-MIDI, and 6.35mm TRS MIDI IN.
    pub fn process_midi_message(
        &mut self,
        transport: MidiTransport,
        msg: MidiMessage,
        now_ms: u32,
    ) -> MidiProcessOutcome {
        let mut out = MidiProcessOutcome::default();
        self.midi_router.record_rx(transport, msg);

        if matches!(msg, MidiMessage::Clock) {
            if self.global.midi_clock_sync
                && let Some(bpm) = self.midi_router.clock.on_clock(now_ms)
            {
                let prev_bpm = self.dsp.tempo_bpm;
                self.sync_bpm_to_delays(bpm);
                out.handled = true;
                out.need_ui_redraw = prev_bpm != bpm;
            }
            return out;
        }
        if matches!(msg, MidiMessage::Start | MidiMessage::Continue | MidiMessage::Stop) {
            if self.global.midi_clock_sync {
                let want = !matches!(msg, MidiMessage::Stop);
                if self.drum.enabled != want {
                    self.drum.enabled = want;
                    out.need_ui_redraw = true;
                }
                out.handled = true;
            }
            return out;
        }
        if !transport_allowed(self.global.midi_in_source, transport) {
            return out;
        }

        // One-tap MIDI Learn capture runs before normal routing so twisting any knob or
        // pressing any external footswitch binds cleanly regardless of active channel filter.
        match self.midi_router.learn {
            MidiLearnState::ArmedStomp { slot } => {
                let captured = match msg {
                    MidiMessage::ControlChange { ch, cc, val } if val >= 64 => {
                        Some((ch, cc, false))
                    }
                    MidiMessage::NoteOn { ch, note, vel } if vel > 0 => Some((ch, note, true)),
                    _ => None,
                };
                if let Some((ch0, num, is_note)) = captured {
                    let s = (slot as usize).min(STOMP_SLOT_COUNT - 1);
                    let ch1 = (ch0 & 0x0F) + 1;
                    self.midi_cfg.stomps[s].enabled = true;
                    self.midi_cfg.stomps[s].trigger_kind = if is_note { 2 } else { 1 };
                    self.midi_cfg.stomps[s].midi_ch = ch1;
                    self.midi_cfg.stomps[s].trigger_num = num & 0x7F;
                    self.save_active_to_bank();
                    self.midi_router.learn = MidiLearnState::Captured {
                        mode: 1,
                        slot_or_map: s as u8,
                        block_slot: 0,
                        param_idx: 0,
                        transport,
                        ch: ch1,
                        num: num & 0x7F,
                        is_note,
                    };
                    out.handled = true;
                    out.dirty_preset = true;
                    out.need_ui_redraw = true;
                    return out;
                }
            }
            MidiLearnState::ArmedParam {
                map_idx,
                block_slot,
                param_idx,
            } => {
                if let MidiMessage::ControlChange { ch, cc, .. } = msg {
                    let m = (map_idx as usize).min(MIDI_CC_MAP_COUNT - 1);
                    let ch1 = (ch & 0x0F) + 1;
                    self.midi_cfg.cc_maps[m] = MidiCcParamMap {
                        enabled: true,
                        cc_num: cc & 0x7F,
                        cc_lsb: 0xFF,
                        midi_ch: ch1,
                        block_slot,
                        param_idx: param_idx.min((MAX_SLOT_PARAMS - 1) as u8),
                        min_pct: 0,
                        max_pct: 100,
                        curve: 0,
                        invert: false,
                        mode: 0,
                    };
                    self.save_active_to_bank();
                    self.midi_router.learn = MidiLearnState::Captured {
                        mode: 2,
                        slot_or_map: m as u8,
                        block_slot,
                        param_idx: param_idx.min((MAX_SLOT_PARAMS - 1) as u8),
                        transport,
                        ch: ch1,
                        num: cc & 0x7F,
                        is_note: false,
                    };
                    out.handled = true;
                    out.dirty_preset = true;
                    out.need_ui_redraw = true;
                    return out;
                }
            }
            MidiLearnState::Idle | MidiLearnState::Captured { .. } => {}
        }

        let Some(ch0) = msg.channel() else {
            return out;
        };

        // 1) Process per-preset MIDI Stomps (`0..12`) that may listen on their own channel (`0=Omni, 1..=16`).
        let mut any_stomp_or_map_handled = false;
        match msg {
            MidiMessage::ControlChange { ch, cc, val } => {
                for i in 0..STOMP_SLOT_COUNT {
                    let st = self.midi_cfg.stomps[i];
                    if st.enabled
                        && st.trigger_kind == 1
                        && st.trigger_num == (cc & 0x7F)
                        && channel_matches(st.midi_ch, ch)
                    {
                        let r = self.trigger_stomp_slot(i, val >= 64, Some(val >= 64), now_ms);
                        out.handled |= r.handled;
                        out.switched_preset |= r.switched_preset;
                        out.dirty_preset |= r.dirty_preset;
                        out.dirty_global |= r.dirty_global;
                        out.need_ui_redraw |= r.need_ui_redraw;
                        if r.feedback_len > 0 {
                            out.feedback_len = r.feedback_len;
                            out.feedback = r.feedback;
                        }
                        any_stomp_or_map_handled = true;
                    }
                }
                // Cache CC 0..31 MSBs for optional 14-bit CC pairs (`cc_lsb` = 32..63)
                if (cc as usize) < 32 {
                    self.midi_router.cc_msb_cache[cc as usize] = val & 0x7F;
                }
                for m_idx in 0..MIDI_CC_MAP_COUNT {
                    let map = self.midi_cfg.cc_maps[m_idx];
                    if !map.enabled || !channel_matches(map.midi_ch, ch) {
                        continue;
                    }
                    let is_14bit = map.cc_lsb != 0xFF
                        && ((cc & 0x7F) == map.cc_num || (cc & 0x7F) == map.cc_lsb);
                    if !is_14bit && (cc & 0x7F) != map.cc_num {
                        continue;
                    }
                    let val14: u16 = if is_14bit {
                        let msb = if (cc & 0x7F) == map.cc_num {
                            val & 0x7F
                        } else if (map.cc_num as usize) < 32 {
                            self.midi_router.cc_msb_cache[map.cc_num as usize]
                        } else {
                            0
                        };
                        let lsb = if (cc & 0x7F) == map.cc_lsb {
                            val & 0x7F
                        } else {
                            0
                        };
                        ((msb as u16) << 7) | (lsb as u16)
                    } else {
                        (val & 0x7F) as u16
                    };
                    if map.block_slot == MidiCcParamMap::SLOT_GLOBAL_VOL {
                        let norm = map.shape_norm(if is_14bit {
                            val14 as f32 / 16383.0
                        } else {
                            (val & 0x7F) as f32 / 127.0
                        });
                        self.global.output_vol = (norm * 100.0 + 0.5) as u8;
                        out.handled = true;
                        out.dirty_global = true;
                        out.need_ui_redraw = true;
                        any_stomp_or_map_handled = true;
                    } else if map.block_slot == MidiCcParamMap::SLOT_GLOBAL_INPUT {
                        let norm = map.shape_norm(if is_14bit {
                            val14 as f32 / 16383.0
                        } else {
                            (val & 0x7F) as f32 / 127.0
                        });
                        self.global.input_level_db =
                            (-20.0 + norm * 40.0).clamp(-20.0, 20.0) as i8;
                        out.handled = true;
                        out.dirty_global = true;
                        out.need_ui_redraw = true;
                        any_stomp_or_map_handled = true;
                    } else if map.block_slot == MidiCcParamMap::SLOT_SCENE_SELECT {
                        let sc = if !is_14bit && val <= 3 && !map.invert && map.min_pct == 0 && map.max_pct == 100 {
                            val.min((SCENE_COUNT - 1) as u8)
                        } else {
                            let norm = map.shape_norm(if is_14bit {
                                val14 as f32 / 16383.0
                            } else {
                                (val & 0x7F) as f32 / 127.0
                            });
                            ((norm * ((SCENE_COUNT - 1) as f32) + 0.5) as u8).min((SCENE_COUNT - 1) as u8)
                        };
                        let _ = self.select_scene(sc);
                        out.handled = true;
                        out.dirty_preset = true;
                        out.need_ui_redraw = true;
                        any_stomp_or_map_handled = true;
                    } else if map.block_slot == MidiCcParamMap::SLOT_LOOPER_LEVEL {
                        let norm = map.shape_norm(if is_14bit {
                            val14 as f32 / 16383.0
                        } else {
                            (val & 0x7F) as f32 / 127.0
                        });
                        self.looper.level_pct = (norm * 100.0 + 0.5) as u8;
                        out.handled = true;
                        out.need_ui_redraw = true;
                        any_stomp_or_map_handled = true;
                    } else if map.block_slot == MidiCcParamMap::SLOT_GLOBAL_PARAM {
                        let norm = map.shape_norm(if is_14bit {
                            val14 as f32 / 16383.0
                        } else {
                            (val & 0x7F) as f32 / 127.0
                        });
                        match map.param_idx {
                            0 => {
                                self.global.output_vol = (norm * 100.0 + 0.5) as u8;
                                out.dirty_global = true;
                            }
                            1 => {
                                self.global.input_level_db =
                                    (-20.0 + norm * 40.0).clamp(-20.0, 20.0) as i8;
                                out.dirty_global = true;
                            }
                            2 => {
                                self.global.bt_vol = (norm * 100.0 + 0.5) as u8;
                                out.dirty_global = true;
                            }
                            3 => {
                                self.global.usb_audio_vol = (norm * 100.0 + 0.5) as u8;
                                out.dirty_global = true;
                            }
                            4 => {
                                self.global.usb_rec_vol = (norm * 100.0 + 0.5) as u8;
                                out.dirty_global = true;
                            }
                            5 => {
                                self.drum.bpm = (40.0 + norm * 200.0 + 0.5).clamp(40.0, 240.0) as u16;
                            }
                            6 => {
                                self.looper.level_pct = (norm * 100.0 + 0.5) as u8;
                            }
                            7 => {
                                self.looper.feedback_pct = (norm * 100.0 + 0.5) as u8;
                            }
                            _ => {
                                let sc = ((norm * ((SCENE_COUNT - 1) as f32) + 0.5) as u8)
                                    .min((SCENE_COUNT - 1) as u8);
                                let _ = self.select_scene(sc);
                                out.dirty_preset = true;
                            }
                        }
                        out.handled = true;
                        out.need_ui_redraw = true;
                        any_stomp_or_map_handled = true;
                    } else {
                        let s = (map.block_slot as usize).min(BLOCK_COUNT - 1);
                        let eid = self.dsp.slots[s].effect_id;
                        if !crate::is_effect_empty(eid) {
                            let descs = effect_param_descs(eid, s);
                            if let Some(desc) = descs.iter().find(|d| d.param_idx == map.param_idx) {
                                let p = desc.param_idx as usize;
                                let target = if map.mode == 0 {
                                    map.eval_absolute(desc, val14, is_14bit)
                                } else {
                                    map.eval_relative(desc, self.dsp.slots[s].params[p], val)
                                };
                                let discrete = is_discrete_unit(desc.unit);
                                let cat = effect_category_from_id(eid, s);
                                let cur_m = effect_model_from_id(eid, s);
                                if is_model_select_param(cat, cur_m, p) {
                                    self.set_slot_param(s, p, target);
                                } else if p < MAX_SLOT_PARAMS {
                                    self.dsp.queue_midi_smooth_param(s, p, target, discrete);
                                    let off = preset_param_offset(s, p);
                                    self.active_preset[off..off + 4]
                                        .copy_from_slice(&target.to_le_bytes());
                                }
                                out.handled = true;
                                out.dirty_preset = true;
                                out.need_ui_redraw = true;
                                any_stomp_or_map_handled = true;
                            }
                        }
                    }
                }
            }
            MidiMessage::NoteOn { ch, note, vel } => {
                for i in 0..STOMP_SLOT_COUNT {
                    let st = self.midi_cfg.stomps[i];
                    if st.enabled
                        && st.trigger_kind == 2
                        && st.trigger_num == (note & 0x7F)
                        && channel_matches(st.midi_ch, ch)
                    {
                        let r = self.trigger_stomp_slot(i, vel > 0, Some(vel > 0), now_ms);
                        out.handled |= r.handled;
                        out.switched_preset |= r.switched_preset;
                        out.dirty_preset |= r.dirty_preset;
                        out.dirty_global |= r.dirty_global;
                        out.need_ui_redraw |= r.need_ui_redraw;
                        any_stomp_or_map_handled = true;
                    }
                }
            }
            MidiMessage::NoteOff { ch, note, .. } => {
                for i in 0..STOMP_SLOT_COUNT {
                    let st = self.midi_cfg.stomps[i];
                    if st.enabled
                        && st.trigger_kind == 2
                        && st.behavior == 1
                        && st.trigger_num == (note & 0x7F)
                        && channel_matches(st.midi_ch, ch)
                    {
                        let r = self.trigger_stomp_slot(i, false, Some(false), now_ms);
                        out.handled |= r.handled;
                        out.dirty_preset |= r.dirty_preset;
                        out.need_ui_redraw |= r.need_ui_redraw;
                        any_stomp_or_map_handled = true;
                    }
                }
            }
            _ => {}
        }

        // 2) Device MIDI channel (`global.midi_channel`: 0 = Omni, 1..=16) governs PC, Bank, Global & legacy CCs.
        if !channel_matches(self.global.midi_channel, ch0) {
            if out.dirty_preset {
                self.save_active_to_bank_if_auto();
            }
            return out;
        }

        match msg {
            MidiMessage::ProgramChange { ch, pgm } => {
                let slot = bank_pc_to_preset_slot(self.midi_router.bank_msb, pgm);
                self.switch_preset(slot);
                out.handled = true;
                out.switched_preset = true;
                out.need_ui_redraw = true;
                if self.global.midi_tx_feedback && out.feedback_len == 0 {
                    out.feedback_len = 2;
                    out.feedback = [0xC0 | (ch & 0x0F), ((slot - 1) as u8) & 0x7F, 0];
                    self.midi_router.usb_tx_cnt = self.midi_router.usb_tx_cnt.wrapping_add(1);
                }
            }
            MidiMessage::ControlChange { cc, val, .. } => {
                let c = cc & 0x7F;
                if c == 0 {
                    self.midi_router.bank_msb = val & 0x7F;
                    out.handled = true;
                } else if c == 32 && !any_stomp_or_map_handled {
                    self.midi_router.bank_lsb = val & 0x7F;
                    out.handled = true;
                }
                if self.global.global_cc_vol != 0xFF && c == self.global.global_cc_vol {
                    self.global.output_vol = ((val as u16) * 100 / 127) as u8;
                    out.handled = true;
                    out.dirty_global = true;
                    out.need_ui_redraw = true;
                } else if self.global.global_cc_gain != 0xFF && c == self.global.global_cc_gain {
                    self.global.input_level_db =
                        (-20.0 + ((val as f32) / 127.0) * 40.0).clamp(-20.0, 20.0) as i8;
                    out.handled = true;
                    out.dirty_global = true;
                    out.need_ui_redraw = true;
                } else if self.global.global_cc_stomp_mode != 0xFF
                    && c == self.global.global_cc_stomp_mode
                    && val >= 64
                {
                    self.global.footswitch_mode =
                        crate::fs_ctrl::FootswitchCtrl::next_enabled_mode(
                            self.global.footswitch_mode,
                            self.global.enabled_fs_modes,
                        );
                    out.handled = true;
                    out.dirty_global = true;
                    out.need_ui_redraw = true;
                } else if !any_stomp_or_map_handled {
                    if self.global.midi_cc_profile == 0 {
                        // Exact GP-150 V1.1.1 Factory CC Map (`itcm.bin @ 0x03387C..0x0339DC`).
                        // Note: CC#48 maps to NR (slot 5), NOT slot 0.
                        match c {
                            7 => {
                                self.global.output_vol = ((val as u16) * 100 / 127) as u8;
                                out.handled = true;
                                out.dirty_global = true;
                                out.need_ui_redraw = true;
                            }
                            11 => {
                                let pct = ((val as u16) * 100 / 127) as u8;
                                self.apply_exp_pedal(0, pct);
                                out.handled = true;
                                out.need_ui_redraw = true;
                            }
                            12 => {
                                let pct = ((val as u16) * 100 / 127) as u8;
                                self.apply_exp_pedal(1, pct);
                                out.handled = true;
                                out.need_ui_redraw = true;
                            }
                            24 if val >= 64 => {
                                self.step_preset(-1);
                                out.handled = true;
                                out.switched_preset = true;
                                out.need_ui_redraw = true;
                            }
                            25 if val >= 64 => {
                                self.step_preset(1);
                                out.handled = true;
                                out.switched_preset = true;
                                out.need_ui_redraw = true;
                            }
                            28 => {
                                self.dsp.global_bypass = val >= 64;
                                out.handled = true;
                                out.need_ui_redraw = true;
                            }
                            48..=59 => {
                                let s = match c {
                                    48 => 5usize, // NR
                                    49 => 0,      // PRE
                                    50 => 1,      // WAH
                                    51 => 2,      // DST
                                    52 => 3,      // NAM
                                    53 => 4,      // AMP
                                    54 => 6,      // CAB
                                    55 => 7,      // EQ
                                    56 => 8,      // MOD
                                    57 => 9,      // DLY
                                    58 => 10,     // RVB
                                    _ => 11,      // VOL
                                };
                                self.set_slot_power(s, val >= 64);
                                self.save_active_to_bank_if_auto();
                                out.handled = true;
                                out.dirty_preset = true;
                                out.need_ui_redraw = true;
                            }
                            60 | 62 if val >= 64 => {
                                self.looper_action(0);
                                out.handled = true;
                                out.need_ui_redraw = true;
                            }
                            61 if val >= 64 => {
                                self.tuner.enabled = !self.tuner.enabled;
                                out.handled = true;
                                out.need_ui_redraw = true;
                            }
                            63 | 66 | 67 => {
                                self.looper.level_pct = ((val as u16) * 100 / 127).min(100) as u8;
                                out.handled = true;
                                out.need_ui_redraw = true;
                            }
                            64 => {
                                self.looper_action(if val >= 64 { 0 } else { 1 });
                                out.handled = true;
                                out.need_ui_redraw = true;
                            }
                            65 if val >= 64 => {
                                self.looper_action(3);
                                out.handled = true;
                                out.need_ui_redraw = true;
                            }
                            68 => {
                                self.looper.post_fx = val < 64;
                                out.handled = true;
                                out.need_ui_redraw = true;
                            }
                            69 => {
                                let sc = val.min((SCENE_COUNT - 1) as u8);
                                let _ = self.select_scene(sc);
                                out.handled = true;
                                out.need_ui_redraw = true;
                            }
                            73 | 74 => {
                                self.dsp.tempo_bpm = (val as u16).clamp(40, 300);
                                out.handled = true;
                                out.need_ui_redraw = true;
                            }
                            75 if val >= 64 => {
                                self.apply_tap_tempo(9, now_ms);
                                out.handled = true;
                                out.need_ui_redraw = true;
                            }
                            80..=82 if val >= 64 => {
                                let prev = self.active_slot;
                                self.trigger_ctrl_footswitch((c - 80) as usize);
                                let sw = self.active_slot != prev;
                                if !sw {
                                    self.save_active_to_bank_if_auto();
                                }
                                out.handled = true;
                                out.switched_preset = sw;
                                out.dirty_preset = !sw;
                                out.need_ui_redraw = true;
                            }
                            93 => {
                                self.drum.enabled = val >= 64;
                                out.handled = true;
                                out.need_ui_redraw = true;
                            }
                            95 => {
                                self.drum.style = val.min(99);
                                out.handled = true;
                                out.need_ui_redraw = true;
                            }
                            96 => {
                                self.drum.volume = ((val as u16) * 100 / 127) as u8;
                                out.handled = true;
                                out.need_ui_redraw = true;
                            }
                            _ => {}
                        }
                    } else if c == 69 {
                        // Custom profile: only Scenes CC#69 (plus Bank CC#0/32 above) run without explicit mapping.
                        let sc = val.min((SCENE_COUNT - 1) as u8);
                        let _ = self.select_scene(sc);
                        out.handled = true;
                        out.need_ui_redraw = true;
                    }
                }
            }
            _ => {}
        }

        if out.dirty_preset {
            self.save_active_to_bank_if_auto();
        }
        out
    }

    #[inline]
    pub fn save_active_to_bank_if_auto(&mut self) {
        if self.global.auto_save_preset {
            self.save_active_to_bank();
        }
    }

    pub fn save_active_to_bank(&mut self) {
        let slot = normalize_preset_slot(self.active_slot);
        self.active_slot = slot;
        self.active_preset[4..6].copy_from_slice(&slot.to_le_bytes());
        self.active_preset[PRESET_SCHEMA_OFFSET..PRESET_SCHEMA_OFFSET + 2]
            .copy_from_slice(&PRESET_SCHEMA_V9.to_le_bytes());
        self.active_preset[PRESET_BPM_OFFSET..PRESET_BPM_OFFSET + 2]
            .copy_from_slice(&self.dsp.tempo_bpm.to_le_bytes());
        let preset_copy = self.active_preset;
        self.bank_presets_mut()[slot as usize] = preset_copy;
        let ctrl_copy = self.ctrl_map;
        self.bank_ctrl_maps_mut()[slot as usize] = ctrl_copy;
        let midi_copy = self.midi_cfg;
        self.bank_midi_cfgs_mut()[slot as usize] = midi_copy;
        let scenes_copy = self.active_scenes;
        self.bank_scenes_mut()[slot as usize] = scenes_copy;
    }

    fn find_slot_by_category(&self, cat: usize) -> Option<usize> {
        self.dsp
            .slots
            .iter()
            .enumerate()
            .find(|&(i, s)| {
                !crate::is_effect_empty(s.effect_id)
                    && s.enabled
                    && effect_category_from_id(s.effect_id, i) == cat
            })
            .or_else(|| {
                self.dsp.slots.iter().enumerate().find(|&(i, s)| {
                    !crate::is_effect_empty(s.effect_id)
                        && effect_category_from_id(s.effect_id, i) == cat
                })
            })
            .map(|(i, _)| i)
    }

    /// Applies an expression pedal position. Pedal movement is live performance, not an edit,
    /// so it never turns a clean preset into an unsaved (`*`) one.
    pub fn apply_exp_pedal(&mut self, exp_idx: usize, norm_0_to_100: u8) {
        let was_clean = self.saved_preset_valid && !self.preset_dirty();
        self.apply_exp_pedal_inner(exp_idx, norm_0_to_100);
        if was_clean {
            self.mark_preset_saved();
        }
    }

    /// Toggles virtual expression pedal between `EXP 1-A` and `EXP 1-B` (heavy toe-press).
    /// - `1-A -> 1-B`: freezes `EXP 1-A` at its current toe value (e.g. `VOL = 100%`), engages the
    ///   linked `EXP 1-B` slot(s) cleanly, and hands sweep control to `EXP 1-B`.
    /// - `1-B -> 1-A`: bypasses the linked `EXP 1-B` slot(s) cleanly and returns sweep control to
    ///   `EXP 1-A` with smooth ramping.
    pub fn toggle_exp1_ab(&mut self) -> bool {
        let mut mask: u16 = match self.ctrl_map.exp1_b_auto_action {
            0 => 1u16 << (self.ctrl_map.exp[1].slot as usize).min(BLOCK_COUNT - 1),
            1 => self.ctrl_map.exp1_b_toggle_mask & 0x0FFF,
            _ => 0,
        };
        // Also auto-engage/bypass the quick target block when EXP 1-B uses a direct effect target.
        let b_tgt_slot: Option<usize> = match self.global.exp1_b_target {
            1 => self.find_slot_by_category(1),
            4 => self.find_slot_by_category(4).or_else(|| self.find_slot_by_category(3)),
            5 => self.find_slot_by_category(9),
            7 => self
                .dsp
                .slots
                .iter()
                .enumerate()
                .find(|&(i, sl)| {
                    !crate::is_effect_empty(sl.effect_id)
                        && effect_category_from_id(sl.effect_id, i) == 8
                        && effect_model_from_id(sl.effect_id, i) == 7
                })
                .map(|(i, _)| i)
                .or_else(|| self.find_slot_by_category(8)),
            _ => None,
        };
        if let Some(s) = b_tgt_slot {
            if self.ctrl_map.exp1_b_auto_action != 2 {
                mask |= 1u16 << s;
            }
        }
        if !self.exp1_b_active {
            self.exp1_a_frozen_pct = self.exp1_last_pct;
            self.dsp.trigger_scene_ramp();
            for s in 0..BLOCK_COUNT {
                if ((mask >> s) & 1) != 0 && !crate::is_effect_empty(self.dsp.slots[s].effect_id) {
                    self.set_slot_power(s, true);
                }
            }
            self.exp1_b_active = true;
        } else {
            self.dsp.trigger_scene_ramp();
            for s in 0..BLOCK_COUNT {
                if ((mask >> s) & 1) != 0 && !crate::is_effect_empty(self.dsp.slots[s].effect_id) {
                    self.set_slot_power(s, false);
                }
            }
            self.exp1_b_active = false;
            // Smoothly restore EXP 1-A target parameter to its held position with zero jump.
            let assign = self.ctrl_map.exp[0];
            let s = (assign.slot as usize).min(BLOCK_COUNT - 1);
            if !crate::is_effect_empty(self.dsp.slots[s].effect_id) {
                let p = (assign.param as usize).min(MAX_SLOT_PARAMS - 1);
                let shaped = crate::apply_exp_curve(
                    (self.exp1_a_frozen_pct as f32) * 0.01,
                    self.global.exp_curve,
                    self.global.exp_invert,
                );
                let lo = assign.min_val.min(100) as f32;
                let hi = assign.max_val.min(100) as f32;
                let norm_pct = (lo + (hi - lo) * shaped) / 100.0;
                let val = if let Some(desc) =
                    crate::effect_param_descs(self.dsp.slots[s].effect_id, s)
                        .iter()
                        .find(|d| d.param_idx as usize == p)
                {
                    crate::norm_to_param(desc, norm_pct)
                } else {
                    lo + (hi - lo) * shaped
                };
                self.dsp.queue_midi_smooth_param(s, p, val, false);
            }
        }
        self.exp1_b_active
    }

    /// Ticks EXP 1/2 Position Auto-Engage disengage countdown timers inside the audio ISR.
    /// Never calls `set_slot_power()` directly in IRQ context; defers to `pending_exp_disengage_mask`.
    pub fn tick_exp_auto_engage_block(&mut self) {
        if self.exp1_disengage_blocks > 0 {
            self.exp1_disengage_blocks -= 1;
            if self.exp1_disengage_blocks == 0 {
                let bank = if self.exp1_b_active {
                    self.ctrl_map.exp1b_morph
                } else {
                    self.ctrl_map.exp1a_morph
                };
                for t in bank {
                    if t.enabled
                        && (t.slot as usize) < BLOCK_COUNT
                        && !crate::is_effect_empty(self.dsp.slots[t.slot as usize].effect_id)
                        && effect_category_from_id(self.dsp.slots[t.slot as usize].effect_id, t.slot as usize) != 11
                    {
                        self.pending_exp_disengage_mask |= 1u16 << (t.slot as usize);
                    }
                }
            }
        }
        if self.exp2_disengage_blocks > 0 {
            self.exp2_disengage_blocks -= 1;
            if self.exp2_disengage_blocks == 0 {
                let s = (self.ctrl_map.exp[2].slot as usize).min(BLOCK_COUNT - 1);
                if !crate::is_effect_empty(self.dsp.slots[s].effect_id)
                    && effect_category_from_id(self.dsp.slots[s].effect_id, s) != 11
                {
                    self.pending_exp_disengage_mask |= 1u16 << s;
                }
            }
        }
        #[cfg(not(target_os = "none"))]
        if self.pending_exp_disengage_mask != 0 {
            self.drain_pending_exp_disengage();
        }
    }

    /// Applies deferred EXP auto-disengage slot bypasses outside the real-time audio ISR,
    /// preserving preset dirty state so clean presets are never marked `*`.
    pub fn drain_pending_exp_disengage(&mut self) {
        let mask = self.pending_exp_disengage_mask;
        if mask == 0 {
            return;
        }
        self.pending_exp_disengage_mask = 0;
        let was_clean = self.saved_preset_valid && !self.preset_dirty();
        for s in 0..BLOCK_COUNT {
            if ((mask >> s) & 1) != 0 {
                self.set_slot_power(s, false);
            }
        }
        if was_clean {
            self.mark_preset_saved();
        }
    }

    fn apply_exp_pedal_inner(&mut self, exp_idx: usize, norm_0_to_100: u8) {
        let raw_pct = norm_0_to_100.min(100);
        if exp_idx == 0 {
            self.exp1_last_pct = raw_pct;
        }
        let shaped_norm = crate::apply_exp_curve(
            (raw_pct as f32) * 0.01,
            self.global.exp_curve,
            self.global.exp_invert,
        );
        let pct_f = (shaped_norm * 100.0).clamp(0.0, 100.0);
        let pct = (pct_f + 0.5) as u8;
        let auto_thr = match exp_idx {
            2 => self.global.exp2_auto_engage.min(100),
            _ => self.global.exp_auto_engage.min(100),
        };
        let auto_engage_check = |slot: usize, this: &mut Self| {
            if auto_thr > 0
                && slot < BLOCK_COUNT
                && !crate::is_effect_empty(this.dsp.slots[slot].effect_id)
                && effect_category_from_id(this.dsp.slots[slot].effect_id, slot) != 11
            {
                let want_on = if this.dsp.slots[slot].enabled {
                    pct >= auto_thr.saturating_sub(2)
                } else {
                    pct >= auto_thr
                };
                if this.dsp.slots[slot].enabled != want_on {
                    this.dsp.slots[slot].enabled = want_on;
                    this.active_preset[0x84 + slot * 0x44] = u8::from(want_on);
                    if !want_on {
                        let cat = effect_category_from_id(this.dsp.slots[slot].effect_id, slot);
                        let trails = (cat == 9 && this.dsp.slots[slot].params[10] >= 0.5)
                            || (cat == 10 && this.dsp.slots[slot].params[9] >= 0.5);
                        if !trails {
                            this.dsp.clear_slot_state(slot);
                        }
                    }
                }
            }
        };
        let quick_target = match exp_idx {
            0 => Some(if self.exp1_b_active {
                self.global.exp1_b_target
            } else {
                self.global.exp_target
            }),
            2 => Some(self.global.exp2_target),
            _ => None,
        };
        if let Some(tgt) = quick_target {
            match tgt {
                1 => {
                    if let Some(s) = self.find_slot_by_category(1) {
                        auto_engage_check(s, self);
                        let v = pct_f;
                        self.dsp.slots[s].params[0] = v;
                        let off = 0x84 + s * 0x44 + 8;
                        self.active_preset[off..off + 4].copy_from_slice(&v.to_le_bytes());
                    }
                    return;
                }
                2 => {
                    if let Some(s) = self.find_slot_by_category(11) {
                        let v = pct_f;
                        self.dsp.slots[s].params[0] = v;
                        let off = 0x84 + s * 0x44 + 8;
                        self.active_preset[off..off + 4].copy_from_slice(&v.to_le_bytes());
                    }
                    return;
                }
                3 => {
                    self.global.output_vol = pct;
                    return;
                }
                4 => {
                    let target = self
                        .dsp
                        .slots
                        .iter()
                        .enumerate()
                        .find(|&(i, s)| {
                            !crate::is_effect_empty(s.effect_id)
                                && s.enabled
                                && effect_category_from_id(s.effect_id, i) == 4
                        })
                        .or_else(|| {
                            self.dsp.slots.iter().enumerate().find(|&(i, s)| {
                                !crate::is_effect_empty(s.effect_id)
                                    && s.enabled
                                    && effect_category_from_id(s.effect_id, i) == 3
                            })
                        })
                        .map(|(i, _)| i)
                        .or_else(|| self.find_slot_by_category(4))
                        .or_else(|| self.find_slot_by_category(3));
                    if let Some(s) = target {
                        let eid = self.dsp.slots[s].effect_id;
                        let cat = effect_category_from_id(eid, s);
                        let descs = effect_param_descs(eid, s);
                        let desc = if cat == 3 {
                            descs.iter().find(|d| d.param_idx as usize == NAM_GAIN_PARAM_IDX)
                        } else {
                            descs.first()
                        };
                        let p_idx = desc.map(|d| d.param_idx as usize).unwrap_or(0);
                        let v = desc
                            .map(|d| norm_to_param(d, shaped_norm))
                            .unwrap_or(pct_f);
                        self.dsp.slots[s].params[p_idx] = v;
                        let off = 0x84 + s * 0x44 + 8 + p_idx * 4;
                        self.active_preset[off..off + 4].copy_from_slice(&v.to_le_bytes());
                    }
                    return;
                }
                5 => {
                    if let Some(s) = self.find_slot_by_category(9) {
                        auto_engage_check(s, self);
                        let v = pct_f;
                        self.dsp.slots[s].params[0] = v;
                        let off = 0x84 + s * 0x44 + 8;
                        self.active_preset[off..off + 4].copy_from_slice(&v.to_le_bytes());
                    }
                    return;
                }
                6 => return, // Off
                7 => {
                    // Pitch Bend Pedal target: sweeps `EXPPCH` (PRE model 8, param 0 = Sweep) whenever
                    // present, preserving `WHAMMR` (MOD model 7, param 1) binding; falls back to MOD slot.
                    let mut hit_any = false;
                    if let Some(s) = self
                        .dsp
                        .slots
                        .iter()
                        .enumerate()
                        .find(|&(i, sl)| {
                            !crate::is_effect_empty(sl.effect_id)
                                && effect_category_from_id(sl.effect_id, i) == 0
                                && effect_model_from_id(sl.effect_id, i) == 8
                        })
                        .map(|(i, _)| i)
                    {
                        auto_engage_check(s, self);
                        self.dsp.slots[s].params[0] = pct_f;
                        let off = crate::preset_param_offset(s, 0);
                        self.active_preset[off..off + 4].copy_from_slice(&pct_f.to_le_bytes());
                        hit_any = true;
                    }
                    if let Some(s) = self
                        .dsp
                        .slots
                        .iter()
                        .enumerate()
                        .find(|&(i, sl)| {
                            !crate::is_effect_empty(sl.effect_id)
                                && effect_category_from_id(sl.effect_id, i) == 8
                                && effect_model_from_id(sl.effect_id, i) == 7
                        })
                        .map(|(i, _)| i)
                    {
                        auto_engage_check(s, self);
                        self.dsp.slots[s].params[1] = pct_f;
                        let off = crate::preset_param_offset(s, 1);
                        self.active_preset[off..off + 4].copy_from_slice(&pct_f.to_le_bytes());
                        hit_any = true;
                    }
                    if !hit_any
                        && let Some(s) = self.find_slot_by_category(8)
                    {
                        auto_engage_check(s, self);
                        self.dsp.slots[s].params[2] = pct_f;
                        let off = crate::preset_param_offset(s, 2);
                        self.active_preset[off..off + 4].copy_from_slice(&pct_f.to_le_bytes());
                    }
                    return;
                }
                _ => {}      // 0 = Preset assignment
            }
        }
        let eff_exp_idx = if exp_idx == 0 && self.exp1_b_active {
            1
        } else {
            exp_idx
        };
        let pos_mode = if exp_idx == 2 {
            self.global.exp2_auto_engage_mode
        } else {
            self.global.exp1_auto_engage_mode
        };
        let dz = self.global.exp_auto_deadzone.clamp(2, 20);
        let delay_blocks = ((self.global.exp_disengage_delay_10ms.clamp(25, 60) as u32) * 15 / 2)
            .clamp(188, 450) as u16;
        if exp_idx == 0 {
            let bank = if self.exp1_b_active {
                self.ctrl_map.exp1b_morph
            } else {
                self.ctrl_map.exp1a_morph
            };
            let norm_01 = (raw_pct as f32) * 0.01;
            let in_park = match pos_mode {
                1 => raw_pct <= dz,
                2 => raw_pct >= 100u8.saturating_sub(dz),
                _ => false,
            };
            if pos_mode != 0 {
                if in_park {
                    if self.exp1_disengage_blocks == 0 {
                        self.exp1_disengage_blocks = delay_blocks;
                    }
                } else {
                    self.exp1_disengage_blocks = 0;
                    for t in bank {
                        if t.enabled
                            && (t.slot as usize) < BLOCK_COUNT
                            && !crate::is_effect_empty(self.dsp.slots[t.slot as usize].effect_id)
                            && effect_category_from_id(self.dsp.slots[t.slot as usize].effect_id, t.slot as usize) != 11
                            && !self.dsp.slots[t.slot as usize].enabled
                        {
                            self.set_slot_power(t.slot as usize, true);
                        }
                    }
                }
            }
            for t in bank {
                if !t.enabled {
                    continue;
                }
                let s = (t.slot as usize).min(BLOCK_COUNT - 1);
                if crate::is_effect_empty(self.dsp.slots[s].effect_id) {
                    continue;
                }
                if pos_mode == 0 && !self.exp1_b_active {
                    auto_engage_check(s, self);
                }
                let p = (t.param as usize).min(MAX_SLOT_PARAMS - 1);
                let val_0_100 = t.evaluate_value(norm_01, self.global.exp_invert);
                let val = if let Some(desc) =
                    crate::effect_param_descs(self.dsp.slots[s].effect_id, s)
                        .iter()
                        .find(|d| d.param_idx as usize == p)
                {
                    crate::norm_to_param(desc, (val_0_100 * 0.01).clamp(0.0, 1.0))
                } else {
                    val_0_100
                };
                self.dsp.queue_midi_smooth_param(s, p, val, false);
                let off = preset_param_offset(s, p);
                self.active_preset[off..off + 4].copy_from_slice(&val.to_le_bytes());
            }
            return;
        }
        let Some(assign) = self.ctrl_map.exp.get(eff_exp_idx).copied() else {
            return;
        };
        let s = (assign.slot as usize).min(BLOCK_COUNT - 1);
        if crate::is_effect_empty(self.dsp.slots[s].effect_id) {
            return;
        }
        if pos_mode != 0 && effect_category_from_id(self.dsp.slots[s].effect_id, s) != 11 {
            let in_park = match pos_mode {
                1 => raw_pct <= dz,
                2 => raw_pct >= 100u8.saturating_sub(dz),
                _ => false,
            };
            if in_park {
                if self.exp2_disengage_blocks == 0 {
                    self.exp2_disengage_blocks = delay_blocks;
                }
            } else {
                self.exp2_disengage_blocks = 0;
                if !self.dsp.slots[s].enabled {
                    self.set_slot_power(s, true);
                }
            }
        } else if !self.exp1_b_active {
            auto_engage_check(s, self);
        }
        let p = (assign.param as usize).min(MAX_SLOT_PARAMS - 1);
        let lo = assign.min_val.min(100) as f32;
        let hi = assign.max_val.min(100) as f32;
        let norm_pct = (lo + (hi - lo) * shaped_norm) / 100.0;
        let val = if let Some(desc) = crate::effect_param_descs(self.dsp.slots[s].effect_id, s)
            .iter()
            .find(|d| d.param_idx as usize == p)
        {
            crate::norm_to_param(desc, norm_pct)
        } else {
            lo + (hi - lo) * shaped_norm
        };
        self.dsp.queue_midi_smooth_param(s, p, val, false);
        let off = preset_param_offset(s, p);
        self.active_preset[off..off + 4].copy_from_slice(&val.to_le_bytes());
    }

    pub fn trigger_ctrl_footswitch(&mut self, ctrl_idx: usize) {
        let Some(assign) = self.ctrl_map.ctrl.get(ctrl_idx).copied() else {
            return;
        };
        match assign.mode {
            1 => self.toggle_slot_power(assign.target_slot as usize),
            2 => {
                // Tap tempo adjusts Delay Time (`params[2]` in real ms: 1..2000 ms) without touching Feedback (`params[1]`).
                let s = (assign.target_slot as usize).min(BLOCK_COUNT - 1);
                let cur_ms = self.dsp.slots[s].params[2].clamp(1.0, 2000.0);
                let next_ms = if cur_ms < 180.0 {
                    420.0
                } else {
                    (cur_ms * 0.85).clamp(80.0, 1800.0)
                };
                self.dsp.slots[s].params[2] = next_ms;
                let off = 0x84 + s * 0x44 + 8 + 2 * 4;
                self.active_preset[off..off + 4].copy_from_slice(&next_ms.to_le_bytes());
            }
            3 => self.tuner.enabled = !self.tuner.enabled,
            4 => self.drum.enabled = !self.drum.enabled,
            5 => {
                self.step_preset(1);
            }
            6 => {
                let next = (self.active_scenes.active_scene + 1) % (SCENE_COUNT as u8);
                let _ = self.select_scene(next);
            }
            7 => {
                let cnt = SCENE_COUNT as u8;
                let prev = (self.active_scenes.active_scene + cnt - 1) % cnt;
                let _ = self.select_scene(prev);
            }
            8 => {
                self.looper_action(0);
            }
            _ => {}
        }
    }

    /// Bridges TX DataXfer frames across the simulated SPI1 ring so both sides account cleanly.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    pub fn drain_spi_bridge(&mut self) {
        let mut transfer = [0u8; 256];
        while let Some(pkt) = self.spi_tx_ring.recv_frame(&mut transfer) {
            self.spi_tx_frames = self.spi_tx_frames.wrapping_add(1);
            let _ = self
                .spi_rx_ring
                .send_packet(pkt.channel, pkt.cmd, pkt.payload);
        }
        let mut rx_buf = [0u8; 256];
        while let Some(pkt) = self.spi_rx_ring.recv_frame(&mut rx_buf) {
            self.spi_rx_frames = self.spi_rx_frames.wrapping_add(1);
            if pkt.channel == RMT_DSP {
                self.apply_dsp_rmt_packet(pkt.cmd, pkt.payload);
            }
        }
    }

    fn apply_dsp_rmt_packet(&mut self, cmd: u16, payload: &[u8]) {
        match cmd {
            DSP_CMD_POWER if payload.len() >= 2 => {
                let s = (payload[0] as usize).min(BLOCK_COUNT - 1);
                self.dsp.slots[s].enabled = payload[1] != 0;
            }
            DSP_CMD_SELECT if payload.len() >= 5 => {
                let s = (payload[0] as usize).min(BLOCK_COUNT - 1);
                self.dsp.slots[s].effect_id =
                    u32::from_le_bytes([payload[1], payload[2], payload[3], payload[4]]);
            }
            DSP_CMD_PARAM if payload.len() >= 6 => {
                let s = (payload[0] as usize).min(BLOCK_COUNT - 1);
                let p = (payload[1] as usize).min(14);
                self.dsp.slots[s].params[p] =
                    f32::from_le_bytes([payload[2], payload[3], payload[4], payload[5]]);
            }
            DSP_CMD_ORDER if payload.len() >= BLOCK_COUNT => {
                self.dsp.order.copy_from_slice(&payload[..BLOCK_COUNT]);
            }
            _ => {}
        }
    }

    pub fn apply_import_record_body(&mut self, cmd: u32, body: &[u8]) -> bool {
        if body.len() < 28 {
            return false;
        }
        let slot = u16::from_le_bytes([body[4], body[5]]) as usize;
        let cab_is_opnm = cmd == CMD_UPLOAD_CAB
            && body.len() >= 28 + OPNM_WIRE_LEN
            && body[28..32] == crate::nam::OPNM_MAGIC;
        let valid = match cmd {
            CMD_UPLOAD_CAB => {
                if cab_is_opnm {
                    slot < CAB_IR_BANK
                        && self.dsp.load_cab_nam_opnm(&body[28..], self.defer_nam_prewarm).is_ok()
                } else {
                    slot < CAB_IR_BANK && body.len() > 28 && self.store_cab_ir(slot, &body[28..])
                }
            }
            CMD_UPLOAD_NAM => {
                slot < NAM_BANK
                    && body.len() >= 28 + OPNM_WIRE_LEN
                    && if self.defer_nam_prewarm {
                        self.dsp.nam.decode_opnm_deferred(&body[28..]).is_ok()
                    } else {
                        self.dsp.nam.decode_opnm(&body[28..]).is_ok()
                    }
            }
            _ => {
                slot < LIB_SLOTS
                    && body.len() >= 28 + OWBX_WIRE_LEN
                    && WhiteboxSpec::decode(&body[28..]).is_some()
            }
        };
        if !valid {
            return false;
        }
        let table = match cmd {
            CMD_UPLOAD_CAB => self.cab_slots_mut(),
            CMD_UPLOAD_NAM => self.nam_slots_mut(),
            _ => self.alt_slots_mut(),
        };
        table[slot].occupied = true;
        table[slot].name.fill(0);
        table[slot].name[..15].copy_from_slice(&body[12..27]);
        let mut long_nm = [0u8; SLOT_LONG_NAME_LEN];
        if body.len() >= 8220 && &body[8168..8172] == b"NM48" {
            sanitize_model_display_name(&body[8172..8220], &mut long_nm);
        } else {
            sanitize_model_display_name(&body[12..27], &mut long_nm);
        }
        if cmd == CMD_UPLOAD_CAB {
            self.cab_long_names_mut()[slot] = long_nm;
            self.point_blocks_at(6, CAB_IR_SLOT_PARAM_IDX, (slot + 1) as f32);
            if cab_is_opnm {
                #[cfg(target_os = "none")]
                unsafe {
                    (*SDRAM_CAB_NAM_OPNM.0.get()).copy_from_slice(&body[28..28 + OPNM_WIRE_LEN]);
                }
                #[cfg(not(target_os = "none"))]
                {
                    let mut b = alloc::boxed::Box::new([0u8; OPNM_WIRE_LEN]);
                    b.copy_from_slice(&body[28..28 + OPNM_WIRE_LEN]);
                    self.cab_nam_opnm = Some(b);
                }
                self.cab_nam_slot = Some(slot);
                self.cab_ir_stereo[slot] = false;
                self.cab_ir_len[slot] = 0;
            } else {
                if self.cab_nam_slot == Some(slot) {
                    self.cab_nam_slot = None;
                }
                self.dsp.load_cab_ir_i32(&body[28..]);
                self.dirty_cab_mask |= 1u16 << slot;
            }
            self.loaded_cab_slot = Some(slot + 1);
        } else if cmd == CMD_UPLOAD_NAM {
            self.nam_long_names_mut()[slot] = long_nm;
            self.nam_bank_mut()[slot].copy_from_slice(&body[28..28 + OPNM_WIRE_LEN]);
            self.nam_bank_ok[slot] = true;
            if let Some(first_nam) = (0..BLOCK_COUNT).find(|&s| {
                !crate::is_effect_empty(self.dsp.slots[s].effect_id)
                    && effect_category_from_id(self.dsp.slots[s].effect_id, s) == 3
            }) {
                let v = (slot + 1) as f32;
                self.dsp.slots[first_nam].params[NAM_SLOT_PARAM_IDX] = v;
                let off = preset_param_offset(first_nam, NAM_SLOT_PARAM_IDX);
                self.active_preset[off..off + 4].copy_from_slice(&v.to_le_bytes());
            }
            let mut enabled_any_nam = false;
            for s in 0..BLOCK_COUNT {
                if !crate::is_effect_empty(self.dsp.slots[s].effect_id)
                    && effect_category_from_id(self.dsp.slots[s].effect_id, s) == 3
                {
                    enabled_any_nam = true;
                    self.dsp.slots[s].enabled = true;
                    self.active_preset[0x84 + s * 0x44] = 1;
                }
            }
            if !enabled_any_nam && crate::is_effect_empty(self.dsp.slots[3].effect_id) {
                let nam_id = crate::default_effect_id_for_category(3);
                self.set_slot_effect_id(3, nam_id);
                self.dsp.slots[3].enabled = true;
                self.dsp.slots[3].params[NAM_SLOT_PARAM_IDX] = (slot + 1) as f32;
                let base3 = 0x84 + 3 * 0x44;
                self.active_preset[base3] = 1;
                let off3 = base3 + 8 + NAM_SLOT_PARAM_IDX * 4;
                self.active_preset[off3..off3 + 4]
                    .copy_from_slice(&((slot + 1) as f32).to_le_bytes());
            }
            self.loaded_nam_slot = Some(slot + 1);
            self.loaded_nam_b_slot = None;
            self.sync_amp_mix_assets();
            self.dirty_nam_mask |= 1u16 << slot;
        } else if let Some(mut spec) = WhiteboxSpec::decode(&body[28..]) {
            spec.enabled = true;
            self.dsp.whitebox.load_spec(spec);
            self.dsp.slots[4].enabled = true;
            self.active_preset[0x84 + 4 * 0x44] = 1;
        }
        self.save_active_to_bank_if_auto();
        true
    }

    /// Handles one assembled firmware command `(sub, cmd, body)` and emits zero or more response SysEx frames.
    pub fn handle_command<F>(&mut self, sub: u8, cmd: u32, body: &[u8], tag: u8, mut emit_sysex: F)
    where
        F: FnMut(&[u8]),
    {
        self.midi_rx_packets = self.midi_rx_packets.wrapping_add(1);
        let _ = self
            .spi_tx_ring
            .send_packet(RMT_MIDI, (cmd & 0xFFFF) as u16, &body[..body.len().min(64)]);
        self.drain_spi_bridge();

        match cmd {
            CMD_SESSION_OPEN => {
                // Match Stock GP-150 USB-MIDI session-open reply (`[0x70, 0x10, 0x08, 0x00, 1, 0, 0, 0]`).
                self.emit_packet(
                    3,
                    CMD_SESSION_OPEN,
                    &[0x70, 0x10, 0x08, 0x00, 0x01, 0x00, 0x00, 0x00],
                    tag,
                    &mut emit_sysex,
                );
            }
            CMD_PRESET_READ => {
                let slot = if body.len() >= 7 && body[6] == 0 {
                    let s = normalize_preset_slot(u16::from_le_bytes([body[4], body[5]]));
                    if self.global.preset_spillover && s != self.active_slot {
                        self.dsp.trigger_spillover(0.55);
                    }
                    self.load_bank_slot(s);
                    s
                } else {
                    normalize_preset_slot(self.active_slot)
                };
                self.active_preset[4..6].copy_from_slice(&slot.to_le_bytes());
                let mut preset_copy = self.active_preset;
                // Overlay live effective DSP slot enable/model states & active scene param overrides
                // onto the wire copy without mutating the base `self.active_preset` bytes.
                let sc_idx = self.active_scenes.active_scene.min((SCENE_COUNT - 1) as u8) as usize;
                let sc = self.active_scenes.scenes[sc_idx];
                let ov_cnt = (sc.override_count as usize).min(crate::SCENE_MAX_OVERRIDES);
                for s in 0..BLOCK_COUNT {
                    let base = 0x84 + s * 0x44;
                    let eid = self.dsp.slots[s].effect_id;
                    preset_copy[base] =
                        u8::from(!crate::is_effect_empty(eid) && self.dsp.slots[s].enabled);
                    preset_copy[base + 4..base + 8].copy_from_slice(&eid.to_le_bytes());
                }
                for ov in &sc.overrides[..ov_cnt] {
                    let s = ov.slot_idx as usize;
                    let p = ov.param_idx as usize;
                    if s < BLOCK_COUNT && p < MAX_SLOT_PARAMS {
                        let off = preset_param_offset(s, p);
                        let v = (ov.value_tenths as f32) * 0.1;
                        preset_copy[off..off + 4].copy_from_slice(&v.to_le_bytes());
                    }
                }
                // Keep global IR resolution authoritative in preset wire snapshot.
                let pref_f = self.global.ir_taps_pref.min(2) as f32;
                for s in 0..BLOCK_COUNT {
                    let eid = self.dsp.slots[s].effect_id;
                    if !crate::is_effect_empty(eid) && effect_category_from_id(eid, s) == 6 {
                        let off = preset_param_offset(s, crate::CAB_IR_RES_PARAM_IDX);
                        preset_copy[off..off + 4].copy_from_slice(&pref_f.to_le_bytes());
                    }
                }
                self.emit_packet(3, CMD_PRESET_READ, &preset_copy, tag, &mut emit_sysex);
            }
            CMD_PRESET_SAVE if body.len() >= 24 => {
                let slot = normalize_preset_slot(u16::from_le_bytes([body[4], body[5]]));
                self.active_slot = slot;
                self.active_preset[4..6].copy_from_slice(&slot.to_le_bytes());
                self.active_preset[0x2c..0x3c].copy_from_slice(&body[8..24]);
                self.active_preset[PRESET_SCHEMA_OFFSET..PRESET_SCHEMA_OFFSET + 2]
                    .copy_from_slice(&PRESET_SCHEMA_V9.to_le_bytes());
                self.active_preset[PRESET_BPM_OFFSET..PRESET_BPM_OFFSET + 2]
                    .copy_from_slice(&self.dsp.tempo_bpm.to_le_bytes());
                let preset_copy = self.active_preset;
                self.bank_presets_mut()[slot as usize] = preset_copy;
                let ctrl_copy = self.ctrl_map;
                self.bank_ctrl_maps_mut()[slot as usize] = ctrl_copy;
                let midi_copy = self.midi_cfg;
                self.bank_midi_cfgs_mut()[slot as usize] = midi_copy;
                let scenes_copy = self.active_scenes;
                self.bank_scenes_mut()[slot as usize] = scenes_copy;
                self.mark_preset_saved();
                self.dirty_save_slot = Some(slot);
                emit_ack(tag, true, &mut emit_sysex);
            }
            CMD_PRESET_RENAME if body.len() >= 22 => {
                let slot = normalize_preset_slot(u16::from_le_bytes([body[4], body[5]]));
                if slot == self.active_slot {
                    self.active_preset[0x2c..0x3c].copy_from_slice(&body[6..22]);
                    self.mark_preset_saved();
                }
                self.bank_presets_mut()[slot as usize][0x2c..0x3c]
                    .copy_from_slice(&body[6..22]);
                self.dirty_save_slot = Some(slot);
                emit_ack(tag, true, &mut emit_sysex);
            }
            CMD_FX_POWER if body.len() >= 6 => {
                let s = (body[4] as usize).min(BLOCK_COUNT - 1);
                let en = !crate::is_effect_empty(self.dsp.slots[s].effect_id) && body[5] != 0;
                self.set_slot_power(s, en);
                self.save_active_to_bank_if_auto();
                let _ = self
                    .spi_tx_ring
                    .send_packet(RMT_DSP, DSP_CMD_POWER, &[s as u8, u8::from(en)]);
                self.drain_spi_bridge();
                emit_ack(tag, true, &mut emit_sysex);
            }
            CMD_FX_SELECT if body.len() >= 9 => {
                let s = (body[8] as usize).min(BLOCK_COUNT - 1);
                let fx_id = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
                if !self.can_set_slot_effect(s, fx_id) {
                    emit_ack(tag, false, &mut emit_sysex);
                    return;
                }
                self.set_slot_effect_id(s, fx_id);
                self.save_active_to_bank_if_auto();
                let mut pkt = [0u8; 5];
                pkt[0] = s as u8;
                pkt[1..5].copy_from_slice(&fx_id.to_le_bytes());
                let _ = self.spi_tx_ring.send_packet(RMT_DSP, DSP_CMD_SELECT, &pkt);
                self.drain_spi_bridge();
                emit_ack(tag, true, &mut emit_sysex);
            }
            CMD_FX_PARAM if body.len() >= 14 => {
                let s = (body[12] as usize).min(BLOCK_COUNT - 1);
                let raw_p = body[13] as usize;
                let p = raw_p.min(MODEL_SELECT_PARAM_IDX);
                let raw_val = f32::from_le_bytes([body[8], body[9], body[10], body[11]]);
                let val = if raw_val.is_finite() { raw_val } else { 0.0 };
                self.set_slot_param(s, p, val);
                if !crate::is_effect_empty(self.dsp.slots[s].effect_id) {
                    self.save_active_to_bank_if_auto();
                    let applied = if p < MAX_SLOT_PARAMS {
                        self.dsp.slots[s].params[p]
                    } else {
                        effect_model_from_id(self.dsp.slots[s].effect_id, s) as f32
                    };
                    let mut pkt = [0u8; 6];
                    pkt[0] = s as u8;
                    pkt[1] = p as u8;
                    pkt[2..6].copy_from_slice(&applied.to_le_bytes());
                    let _ = self.spi_tx_ring.send_packet(RMT_DSP, DSP_CMD_PARAM, &pkt);
                    self.drain_spi_bridge();
                }
                emit_ack(tag, true, &mut emit_sysex);
            }
            CMD_CHAIN_ORDER if body.len() >= 16 => {
                let order = &body[4..16];
                self.active_preset[0x78..0x84].copy_from_slice(order);
                self.dsp.order.copy_from_slice(order);
                self.save_active_to_bank_if_auto();
                let _ = self.spi_tx_ring.send_packet(RMT_DSP, DSP_CMD_ORDER, order);
                self.drain_spi_bridge();
                emit_ack(tag, true, &mut emit_sysex);
            }
            CMD_SLOTS_CAB | CMD_SLOTS_NAM | CMD_SLOTS_ALT => {
                let tag_hdr = match cmd {
                    CMD_SLOTS_CAB => 0x1042u16,
                    CMD_SLOTS_NAM => 0x1052u16,
                    _ => 0x1092u16,
                };
                let mut reply = [0u8; 4 + LIB_SLOTS * 20];
                let reply_len = reply.len() as u16;
                reply[0..2].copy_from_slice(&tag_hdr.to_le_bytes());
                reply[2..4].copy_from_slice(&reply_len.to_le_bytes());
                let table = match cmd {
                    CMD_SLOTS_CAB => self.cab_slots_ref(),
                    CMD_SLOTS_NAM => self.nam_slots_ref(),
                    _ => self.alt_slots_ref(),
                };
                for (i, entry) in table.iter().enumerate() {
                    let off = 4 + i * 20;
                    reply[off..off + 2].copy_from_slice(&(i as u16).to_le_bytes());
                    reply[off + 2..off + 4]
                        .copy_from_slice(&(u16::from(entry.occupied)).to_le_bytes());
                    reply[off + 4..off + 20].copy_from_slice(&entry.name);
                }
                self.emit_packet(3, cmd, &reply, tag, &mut emit_sysex);
            }
            CMD_UPLOAD_CAB | CMD_UPLOAD_NAM | CMD_UPLOAD_ALT if body.len() >= 28 => {
                let ok = self.apply_import_record_body(cmd, body);
                emit_ack(tag, ok, &mut emit_sysex);
            }
            CMD_CUSTOM_BULK_XFER => {
                let op = body.first().copied().unwrap_or(0);
                let mut reply_status: Option<BulkStatus> = None;
                match op {
                    BULK_OP_START if body.len() >= 12 => {
                        let Some(target) = BulkTarget::from_u8(body[1]) else {
                            let mut err_st = self.bulk.status();
                            err_st.state = BulkState::Error;
                            err_st.error = BulkError::InvalidArgs;
                            let mut wire = [0u8; BulkStatus::WIRE_LEN];
                            err_st.encode(&mut wire);
                            self.emit_packet(3, CMD_CUSTOM_BULK_XFER, &wire, tag, &mut emit_sysex);
                            return;
                        };
                        let slot = u16::from_le_bytes([body[2], body[3]]);
                        let total_len = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
                        let expected_crc32 =
                            u32::from_le_bytes([body[8], body[9], body[10], body[11]]);
                        let max_len = match target {
                            BulkTarget::CabIr | BulkTarget::Nam => BULK_ASSET_MAX_LEN,
                            BulkTarget::OtaApp => self.ota_stage_cap(),
                            BulkTarget::UserFx => crate::USER_FX_MAX_BYTES,
                        };
                        let st = self.bulk.start(
                            target,
                            slot,
                            total_len,
                            expected_crc32,
                            self.battery_pct,
                            self.battery_charging,
                            max_len,
                        );
                        if st.state == BulkState::Receiving {
                            self.bulk_commit_pending = false;
                            self.bulk_reboot_requested = false;
                        }
                        reply_status = Some(st);
                    }
                    BULK_OP_CHUNK if body.len() > 6 => {
                        let req_ack = (body[1] & 1) != 0;
                        let offset = u32::from_le_bytes([body[2], body[3], body[4], body[5]]);
                        let data = &body[6..];
                        let target = self.bulk.target;
                        let (st, should_reply) = match target {
                            BulkTarget::CabIr | BulkTarget::Nam => {
                                #[cfg(target_os = "none")]
                                let asset_buf = unsafe { &mut *SDRAM_BULK_ASSET_BUF.0.get() };
                                #[cfg(not(target_os = "none"))]
                                let asset_buf = &mut self.bulk_asset_buf;
                                self.bulk.receive_chunk(offset, data, req_ack, asset_buf)
                            }
                            BulkTarget::UserFx => {
                                #[cfg(target_os = "none")]
                                let ufx_buf = unsafe { &mut *SDRAM_BULK_USER_FX_BUF.0.get() };
                                #[cfg(not(target_os = "none"))]
                                let ufx_buf = {
                                    if self.bulk_user_fx_buf.len() < crate::USER_FX_MAX_BYTES {
                                        self.bulk_user_fx_buf.resize(crate::USER_FX_MAX_BYTES, 0);
                                    }
                                    &mut self.bulk_user_fx_buf[..crate::USER_FX_MAX_BYTES]
                                };
                                self.bulk.receive_chunk(offset, data, req_ack, ufx_buf)
                            }
                            BulkTarget::OtaApp => {
                                #[cfg(target_os = "none")]
                                {
                                    let buf = if self.ota_stage_ptr == 0 || self.ota_stage_len == 0 {
                                        &mut [][..]
                                    } else {
                                        unsafe {
                                            core::slice::from_raw_parts_mut(
                                                self.ota_stage_ptr as *mut u8,
                                                self.ota_stage_len,
                                            )
                                        }
                                    };
                                    self.bulk.receive_chunk(offset, data, req_ack, buf)
                                }
                                #[cfg(not(target_os = "none"))]
                                {
                                    if self.ota_stage_host.len() < crate::BULK_OTA_MAX_LEN {
                                        self.ota_stage_host.resize(crate::BULK_OTA_MAX_LEN, 0);
                                    }
                                    self.bulk.receive_chunk(
                                        offset,
                                        data,
                                        req_ack,
                                        &mut self.ota_stage_host,
                                    )
                                }
                            }
                        };
                        if should_reply {
                            reply_status = Some(st);
                        }
                    }
                    BULK_OP_COMMIT => {
                        let target = self.bulk.target;
                        let total = self.bulk.total_len as usize;
                        let check_res = match target {
                            BulkTarget::CabIr | BulkTarget::Nam => {
                                #[cfg(target_os = "none")]
                                let asset_buf = unsafe { &*SDRAM_BULK_ASSET_BUF.0.get() };
                                #[cfg(not(target_os = "none"))]
                                let asset_buf = &self.bulk_asset_buf;
                                self.bulk.begin_commit(asset_buf)
                            }
                            BulkTarget::UserFx => {
                                #[cfg(target_os = "none")]
                                let ufx_buf = unsafe { &*SDRAM_BULK_USER_FX_BUF.0.get() };
                                #[cfg(not(target_os = "none"))]
                                let ufx_buf = &self.bulk_user_fx_buf[..];
                                self.bulk.begin_commit(ufx_buf)
                            }
                            BulkTarget::OtaApp => {
                                #[cfg(target_os = "none")]
                                {
                                    let s = if self.ota_stage_ptr == 0 || self.ota_stage_len == 0 {
                                        &[][..]
                                    } else {
                                        unsafe {
                                            core::slice::from_raw_parts(
                                                self.ota_stage_ptr as *const u8,
                                                self.ota_stage_len,
                                            )
                                        }
                                    };
                                    self.bulk.begin_commit(s)
                                }
                                #[cfg(not(target_os = "none"))]
                                {
                                    self.bulk.begin_commit(&self.ota_stage_host)
                                }
                            }
                        };
                        if check_res.is_ok() {
                            match target {
                                BulkTarget::CabIr | BulkTarget::Nam => {
                                    self.commit_bulk_asset(target, total);
                                }
                                BulkTarget::UserFx => {
                                    self.commit_bulk_user_fx(self.bulk.slot as usize, total);
                                }
                                BulkTarget::OtaApp => {
                                    if self.hw_deferred_bulk_flash {
                                        self.bulk_commit_pending = true;
                                    } else {
                                        self.bulk.finish_flash();
                                    }
                                }
                            }
                        }
                        reply_status = Some(self.bulk.status());
                    }
                    BULK_OP_STATUS => {
                        reply_status = Some(self.bulk.status());
                    }
                    BULK_OP_ABORT => {
                        self.bulk.abort();
                        self.bulk_commit_pending = false;
                        self.bulk_reboot_requested = false;
                        reply_status = Some(self.bulk.status());
                    }
                    BULK_OP_REBOOT => {
                        if self.bulk.state == BulkState::ReadyToReboot {
                            self.bulk_reboot_requested = true;
                        }
                        reply_status = Some(self.bulk.status());
                    }
                    _ => {
                        let mut st = self.bulk.status();
                        st.state = BulkState::Error;
                        st.error = BulkError::InvalidArgs;
                        reply_status = Some(st);
                    }
                }
                if let Some(st) = reply_status {
                    let mut wire = [0u8; BulkStatus::WIRE_LEN];
                    st.encode(&mut wire);
                    self.emit_packet(3, CMD_CUSTOM_BULK_XFER, &wire, tag, &mut emit_sysex);
                }
            }
            CMD_CUSTOM_INFO => {
                let mut info = CustomFwInfo::open_default();
                info.capabilities |= CustomFwInfo::USB_FX_LOOP;
                info.sample_rate = self.dsp.sample_rate.max(44_100);
                let mut reply = [0u8; CustomFwInfo::WIRE_LEN];
                info.encode(&mut reply);
                self.emit_packet(3, CMD_CUSTOM_INFO, &reply, tag, &mut emit_sysex);
            }
            CMD_CUSTOM_TELEMETRY => {
                // Optional host edit-screen GR meter control: `[op=1, slot_or_0xFF]`
                if body.len() >= 2 && body[0] == 1 {
                    let s = body[1] as usize;
                    self.set_host_gr_slot((s < BLOCK_COUNT).then_some(s));
                }
                // Only run a synthetic block in offline/unit-test environments when SAI isn't pumping.
                if self.dsp.blocks_processed == 0 {
                    let _ = self.dsp.run_self_test(1);
                }
                let mut reply = [0u8; CustomTelemetry::WIRE_LEN];
                self.telemetry().encode(&mut reply);
                self.emit_packet(3, CMD_CUSTOM_TELEMETRY, &reply, tag, &mut emit_sysex);
            }
            CMD_CUSTOM_PRESET_NAMES => {
                // Batched preset name scan: request `[start_slot_1based, count (1..=16)]`
                // Reply: `[start_slot, actual_count, total_slots, active_slot, names[actual_count * 16]]`
                let start_slot = body
                    .first()
                    .copied()
                    .unwrap_or(PRESET_SLOT_MIN as u8)
                    .clamp(PRESET_SLOT_MIN as u8, PRESET_SLOT_MAX as u8);
                let req_count = body.get(1).copied().unwrap_or(16).clamp(1, 16);
                let avail = (PRESET_SLOT_MAX as usize + 1).saturating_sub(start_slot as usize);
                let count = (req_count as usize).min(avail).min(16);
                let mut reply = [0u8; 4 + 16 * 16];
                reply[0] = start_slot;
                reply[1] = count as u8;
                reply[2] = PRESET_SLOT_COUNT as u8;
                reply[3] = normalize_preset_slot(self.active_slot) as u8;
                let bank = self.bank_presets_ref();
                for i in 0..count {
                    let slot_idx = (start_slot as usize) + i;
                    let off = 4 + i * 16;
                    if slot_idx < BANK_CACHE_SLOTS {
                        let p = &bank[slot_idx];
                        reply[off..off + 16].copy_from_slice(&p[0x2c..0x3c]);
                    }
                }
                self.emit_packet(
                    3,
                    CMD_CUSTOM_PRESET_NAMES,
                    &reply[..4 + count * 16],
                    tag,
                    &mut emit_sysex,
                );
            }
            CMD_CUSTOM_DSP_TEST => {
                if !body.is_empty() && body[0] == 1 {
                    self.dsp.global_bypass = body.get(1).copied().unwrap_or(0) != 0;
                }
                let blocks = if body.len() >= 4 {
                    u16::from_le_bytes([body[2], body[3]]).clamp(1, 32)
                } else {
                    8
                };
                let report = self.dsp.run_self_test(blocks);
                let mut reply = [0u8; crate::CustomDspTestReport::WIRE_LEN];
                report.encode(&mut reply);
                self.emit_packet(3, CMD_CUSTOM_DSP_TEST, &reply, tag, &mut emit_sysex);
            }
            CMD_CUSTOM_GLOBAL => {
                if body.first() == Some(&1) {
                    if let Some(g) = GlobalSettings::decode(&body[1..]) {
                        self.global = g;
                        self.dsp.no_cab_left = g.no_cab_left;
                        self.dsp.no_cab_right = g.no_cab_right;
                        let target_taps = crate::ir_res_index_to_taps(g.ir_taps_pref as f32);
                        if self.dsp.ir_taps != target_taps {
                            self.dsp.set_ir_taps(target_taps);
                            self.dsp.ensure_ir_partitions_ready();
                        }
                        let pref_f = g.ir_taps_pref.min(2) as f32;
                        for cab_pos in 0..BLOCK_COUNT {
                            if !crate::is_effect_empty(self.dsp.slots[cab_pos].effect_id)
                                && effect_category_from_id(self.dsp.slots[cab_pos].effect_id, cab_pos) == 6
                            {
                                self.dsp.slots[cab_pos].params[crate::CAB_IR_RES_PARAM_IDX] = pref_f;
                                let off = preset_param_offset(cab_pos, crate::CAB_IR_RES_PARAM_IDX);
                                self.active_preset[off..off + 4].copy_from_slice(&pref_f.to_le_bytes());
                            }
                        }
                    }
                }
                let mut reply = [0u8; GlobalSettings::WIRE_LEN];
                self.global.encode(&mut reply);
                self.emit_packet(3, CMD_CUSTOM_GLOBAL, &reply, tag, &mut emit_sysex);
            }
            CMD_CUSTOM_TUNER => {
                if body.first() == Some(&1) {
                    if let Some(mut t) = TunerState::decode(&body[1..]) {
                        // Preserve latest measured pitch when toggling mode/calibration.
                        t.freq_hz = self.tuner.freq_hz;
                        t.note_idx = self.tuner.note_idx;
                        t.octave = self.tuner.octave;
                        t.cents = self.tuner.cents;
                        self.tuner = t;
                    }
                }
                #[cfg(not(target_os = "none"))]
                if self.tuner.enabled {
                    if let Some((f, n, o, c)) = self.dsp.detect_tuner_pitch(self.tuner.a4_hz) {
                        self.tuner.freq_hz = f;
                        self.tuner.note_idx = n;
                        self.tuner.octave = o;
                        self.tuner.cents = c;
                    }
                }
                let mut reply = [0u8; TunerState::WIRE_LEN];
                self.tuner.encode(&mut reply);
                self.emit_packet(3, CMD_CUSTOM_TUNER, &reply, tag, &mut emit_sysex);
            }
            CMD_CUSTOM_DRUM => {
                if body.first() == Some(&1) {
                    if let Some(d) = DrumState::decode(&body[1..]) {
                        let was_sync = self.drum.sync;
                        self.drum = d;
                        if d.sync {
                            self.dsp.tempo_bpm = d.bpm.clamp(40, 250);
                        } else if was_sync {
                            self.dsp.tempo_bpm = self.preset_saved_bpm();
                        }
                    }
                }
                let mut reply = [0u8; DrumState::WIRE_LEN];
                self.drum.encode(&mut reply);
                self.emit_packet(3, CMD_CUSTOM_DRUM, &reply, tag, &mut emit_sysex);
            }
            CMD_CUSTOM_CTRL_MAP => {
                if body.first() == Some(&1) {
                    if let Some(m) = PresetControlMap::decode(&body[1..]) {
                        self.ctrl_map = m;
                        let slot = normalize_preset_slot(self.active_slot);
                        self.bank_ctrl_maps_mut()[slot as usize] = m;
                    }
                }
                let mut reply = [0u8; PresetControlMap::WIRE_LEN];
                self.ctrl_map.encode(&mut reply);
                self.emit_packet(3, CMD_CUSTOM_CTRL_MAP, &reply, tag, &mut emit_sysex);
            }
            CMD_CUSTOM_FACTORY_RESET => {
                let scope = body.first().copied().unwrap_or(2);
                self.perform_factory_reset(scope);
                emit_ack(tag, true, &mut emit_sysex);
            }
            CMD_CUSTOM_FW_STATUS => {
                let mut reply = [0u8; FwUpdateStatus::WIRE_LEN];
                self.fw_status.encode(&mut reply);
                self.emit_packet(3, CMD_CUSTOM_FW_STATUS, &reply, tag, &mut emit_sysex);
            }
            CMD_CUSTOM_AUDIO_CFG => {
                if body.first() == Some(&1)
                    && let Some(cfg) = AudioEngineConfig::decode(&body[1..])
                {
                    self.dsp.set_sample_rate(cfg.sample_rate);
                    self.dsp.set_ir_taps(cfg.ir_taps);
                    self.dsp.ensure_ir_partitions_ready();
                    let pref = match self.dsp.ir_taps {
                        512 => 0u8,
                        2048 => 2u8,
                        _ => 1u8,
                    };
                    self.global.ir_taps_pref = pref;
                    let pref_f = pref as f32;
                    for cab_pos in 0..BLOCK_COUNT {
                        if !crate::is_effect_empty(self.dsp.slots[cab_pos].effect_id)
                            && effect_category_from_id(self.dsp.slots[cab_pos].effect_id, cab_pos) == 6
                        {
                            self.dsp.slots[cab_pos].params[crate::CAB_IR_RES_PARAM_IDX] = pref_f;
                            let off = preset_param_offset(cab_pos, crate::CAB_IR_RES_PARAM_IDX);
                            self.active_preset[off..off + 4].copy_from_slice(&pref_f.to_le_bytes());
                        }
                    }
                }
                let cfg = AudioEngineConfig {
                    sample_rate: self.dsp.sample_rate,
                    ir_taps: self.dsp.ir_taps,
                };
                let mut reply = [0u8; AudioEngineConfig::WIRE_LEN];
                cfg.encode(&mut reply);
                self.emit_packet(3, CMD_CUSTOM_AUDIO_CFG, &reply, tag, &mut emit_sysex);
            }
            CMD_CUSTOM_WHITEBOX => {
                self.handle_custom_whitebox_cmd(body, tag, &mut emit_sysex);
            }
            CMD_CUSTOM_SLOT_ROUTES => {
                if body.first() == Some(&1) && body.len() > BLOCK_COUNT {
                    for i in 0..BLOCK_COUNT {
                        self.set_slot_route(i, body[1 + i]);
                    }
                    self.save_active_to_bank_if_auto();
                }
                let routes = self.dsp.routes;
                self.emit_packet(3, CMD_CUSTOM_SLOT_ROUTES, &routes, tag, &mut emit_sysex);
            }
            CMD_CUSTOM_FL_INSPECT => {
                match body.first().copied().unwrap_or(0) {
                    1 => {
                        let diag = self.boot_diag;
                        self.emit_packet(3, CMD_CUSTOM_FL_INSPECT, &diag, tag, &mut emit_sysex);
                    }
                    2 => {
                        let diag = self.last_fault;
                        self.emit_packet(3, CMD_CUSTOM_FL_INSPECT, &diag, tag, &mut emit_sysex);
                    }
                    3 => {
                        self.last_fault = [0u8; crate::FAULT_DUMP_WIRE_LEN];
                        self.clear_fault_requested = true;
                        let zeros = [0u8; crate::FAULT_DUMP_WIRE_LEN];
                        self.emit_packet(3, CMD_CUSTOM_FL_INSPECT, &zeros, tag, &mut emit_sysex);
                    }
                    4 => {
                        self.bulk_reboot_requested = true;
                        self.emit_packet(3, CMD_CUSTOM_FL_INSPECT, &[1u8], tag, &mut emit_sysex);
                    }
                    _ => {
                        let diag = self.flash_diag;
                        self.emit_packet(3, CMD_CUSTOM_FL_INSPECT, &diag, tag, &mut emit_sysex);
                    }
                }
            }
            CMD_CUSTOM_AUDIO_DIAG => {
                let diag = self.audio_diag;
                self.emit_packet(3, CMD_CUSTOM_AUDIO_DIAG, &diag, tag, &mut emit_sysex);
            }
            CMD_CUSTOM_BT_DIAG => {
                if body.len() >= 2 && body[0] == 1 {
                    let en = body[1] != 0;
                    self.bt_enabled_req = Some(en);
                    self.bt_diag[4] = (self.bt_diag[4] & !2) | (u8::from(en) << 1);
                    if !en {
                        self.bt_diag[1] = 0;
                        self.bt_diag[2] = 0;
                    }
                }
                let diag = self.bt_diag;
                self.emit_packet(3, CMD_CUSTOM_BT_DIAG, &diag, tag, &mut emit_sysex);
            }
            CMD_CUSTOM_NAM_DIAG => {
                let mut reply = [0u8; CustomNamDiag::WIRE_LEN];
                self.nam_diag().encode(&mut reply);
                self.emit_packet(3, CMD_CUSTOM_NAM_DIAG, &reply, tag, &mut emit_sysex);
            }
            CMD_CUSTOM_EXT_DIAG => {
                let mut reply = [0u8; CustomExtDiag::WIRE_LEN];
                self.ext_diag().encode(&mut reply);
                self.dsp.raw_adc_peak_hold_host = 0.0;
                self.emit_packet(3, CMD_CUSTOM_EXT_DIAG, &reply, tag, &mut emit_sysex);
            }
            CMD_CUSTOM_MIDI_STOMP => {
                match body.first().copied().unwrap_or(0) {
                    1 if body.len() >= 2 + StompAssign::WIRE_LEN => {
                        let idx = (body[1] as usize).min(STOMP_SLOT_COUNT - 1);
                        if let Some(st) = StompAssign::decode(&body[2..2 + StompAssign::WIRE_LEN]) {
                            self.midi_cfg.stomps[idx] = st;
                            self.save_active_to_bank();
                        }
                    }
                    2 if body.len() >= 2 + STOMP_SLOT_COUNT * StompAssign::WIRE_LEN => {
                        self.global.footswitch_mode = body[1].min(4);
                        let mut off = 2usize;
                        for s in &mut self.midi_cfg.stomps {
                            if let Some(st) = StompAssign::decode(&body[off..off + StompAssign::WIRE_LEN]) {
                                *s = st;
                            }
                            off += StompAssign::WIRE_LEN;
                        }
                        self.save_active_to_bank();
                    }
                    3 if body.len() >= 2 => {
                        self.global.footswitch_mode = body[1].min(4);
                    }
                    4 if body.len() >= 3 => {
                        let idx = (body[1] as usize).min(STOMP_SLOT_COUNT - 1);
                        let pressed = body[2] != 0;
                        let _ = self.trigger_stomp_slot(idx, pressed, None, 0);
                    }
                    _ => {}
                }
                let mut reply = [0u8; 1 + STOMP_SLOT_COUNT * StompAssign::WIRE_LEN];
                reply[0] = self.global.footswitch_mode.min(4);
                for (i, s) in self.midi_cfg.stomps.iter().enumerate() {
                    let off = 1 + i * StompAssign::WIRE_LEN;
                    s.encode(&mut reply[off..off + StompAssign::WIRE_LEN]);
                }
                self.emit_packet(3, CMD_CUSTOM_MIDI_STOMP, &reply, tag, &mut emit_sysex);
            }
            CMD_CUSTOM_LCD_LAYOUT => {
                self.handle_custom_lcd_layout_cmd(body, tag, &mut emit_sysex);
            }
            CMD_CUSTOM_USER_FX => {
                self.handle_user_fx_cmd(body, tag, &mut emit_sysex);
            }
            CMD_CUSTOM_SETLIST => {
                // Subcommands:
                // 0x00: Read setlist chunk [list_idx, start_song, count (<=8)]
                // 0x01: Write meta [list_idx, 0xFF, song_count, name[16]] OR song [list_idx, song_idx, preset, scene, bpm_lo, bpm_hi, name[16]]
                // 0x02: Select song [list_idx, song_idx]
                // 0x03: Persist setlist to flash [list_idx]
                let sub = body.first().copied().unwrap_or(0);
                let li = (body.get(1).copied().unwrap_or(self.global.active_setlist_idx) as usize)
                    .min(crate::SETLIST_COUNT - 1);
                match sub {
                    0x01 if body.len() >= 20 && body.get(2).copied() == Some(0xFF) => {
                        let cnt = body[3].min(crate::SETLIST_MAX_SONGS as u8);
                        if let Some(bank) = self.setlist_bank_mut_opt() {
                            bank.lists[li].song_count = cnt;
                            let mut nm = [0u8; 16];
                            nm.copy_from_slice(&body[4..20]);
                            bank.lists[li].name = nm;
                        }
                    }
                    0x01 if body.len() >= 23 => {
                        let si = (body[2] as usize).min(crate::SETLIST_MAX_SONGS - 1);
                        let preset_idx = body[3].clamp(PRESET_SLOT_MIN as u8, PRESET_SLOT_MAX as u8);
                        let scene = body[4].min((SCENE_COUNT - 1) as u8);
                        let bpm = u16::from_le_bytes([body[5], body[6]]);
                        let mut nm = [0u8; 16];
                        nm.copy_from_slice(&body[7..23]);
                        if let Some(bank) = self.setlist_bank_mut_opt() {
                            bank.lists[li].songs[si] = crate::SongEntry {
                                name: nm,
                                preset_idx,
                                default_scene: scene,
                                bpm_tenths: if bpm == 0 { 0 } else { bpm.clamp(400, 3000) },
                            };
                            if (si as u8) >= bank.lists[li].song_count {
                                bank.lists[li].song_count = (si as u8) + 1;
                            }
                        }
                    }
                    0x02 if body.len() >= 3 => {
                        let _ = self.select_setlist_song(li as u8, body[2]);
                    }
                    0x03 => {
                        self.dirty_setlist_save = Some(li as u8);
                    }
                    _ => {}
                }
                let start = (body.get(2).copied().unwrap_or(0) as usize)
                    .min(crate::SETLIST_MAX_SONGS - 1);
                let count = (body.get(3).copied().unwrap_or(8) as usize).clamp(1, 8);
                let mut reply = [0u8; 22 + 8 * crate::SongEntry::WIRE_LEN];
                let mut rlen = 22usize;
                reply[0] = li as u8;
                reply[1] = self.global.active_setlist_idx;
                reply[2] = self.global.active_song_idx;
                if let Some(bank) = self.setlist_bank_ref() {
                    let sl = &bank.lists[li];
                    reply[3] = sl.song_count;
                    reply[4] = start as u8;
                    let actual = count.min(crate::SETLIST_MAX_SONGS - start);
                    reply[5] = actual as u8;
                    reply[6..22].copy_from_slice(&sl.name);
                    for i in 0..actual {
                        let off = 22 + i * crate::SongEntry::WIRE_LEN;
                        sl.songs[start + i]
                            .encode_to(&mut reply[off..off + crate::SongEntry::WIRE_LEN]);
                    }
                    rlen = 22 + actual * crate::SongEntry::WIRE_LEN;
                }
                self.emit_packet(3, CMD_CUSTOM_SETLIST, &reply[..rlen], tag, &mut emit_sysex);
            }
            CMD_CUSTOM_SCENES => {
                match body.first().copied().unwrap_or(0) {
                    1 if body.len() >= 2 => {
                        let _ = self.select_scene(body[1]);
                    }
                    2 if body.len() >= 1 + crate::PRESET_SCENES_WIRE_LEN => {
                        if let Some(ps) = PresetScenes::decode(&body[1..]) {
                            self.active_scenes = ps;
                            let bank_idx = normalize_preset_slot(self.active_slot) as usize;
                            self.bank_scenes_mut()[bank_idx] = ps;
                            self.prestage_scene_nams();
                            let _ = self.select_scene(ps.active_scene);
                            self.save_active_to_bank_if_auto();
                        }
                    }
                    3 if body.len() >= 3 => {
                        self.copy_scene(body[1], body[2]);
                        self.save_active_to_bank_if_auto();
                    }
                    4 if body.len() >= 2 => {
                        self.reset_scene(body[1]);
                        self.save_active_to_bank_if_auto();
                    }
                    _ => {}
                }
                let mut reply = [0u8; crate::PRESET_SCENES_WIRE_LEN];
                self.active_scenes.encode(&mut reply);
                self.emit_packet(3, CMD_CUSTOM_SCENES, &reply, tag, &mut emit_sysex);
            }
            CMD_CUSTOM_SCENE_SYNC => {
                self.handle_custom_scene_sync_cmd(tag, &mut emit_sysex);
            }
            CMD_CUSTOM_LOOPER => {
                match body.first().copied().unwrap_or(0) {
                    1 if body.len() >= 2 => {
                        self.looper_action(body[1]);
                    }
                    2 if body.len() >= 4 => {
                        self.looper.level_pct = body[1].min(100);
                        self.looper.feedback_pct = body[2].min(100);
                        self.looper.post_fx = body[3] != 0;
                    }
                    _ => {}
                }
                let mut reply = [0u8; LooperStatus::WIRE_LEN];
                self.looper_status().encode(&mut reply);
                self.emit_packet(3, CMD_CUSTOM_LOOPER, &reply, tag, &mut emit_sysex);
            }
            CMD_CUSTOM_MIDI_CC_MAP => {
                match body.first().copied().unwrap_or(0) {
                    1 if body.len() >= 2 + MidiCcParamMap::WIRE_LEN => {
                        let idx = (body[1] as usize).min(MIDI_CC_MAP_COUNT - 1);
                        if let Some(m) = MidiCcParamMap::decode(&body[2..2 + MidiCcParamMap::WIRE_LEN]) {
                            self.midi_cfg.cc_maps[idx] = m;
                            self.save_active_to_bank();
                        }
                    }
                    2 if body.len() >= 1 + MIDI_CC_MAP_COUNT * MidiCcParamMap::WIRE_LEN => {
                        let mut off = 1usize;
                        for m in &mut self.midi_cfg.cc_maps {
                            if let Some(dec) = MidiCcParamMap::decode(&body[off..off + MidiCcParamMap::WIRE_LEN]) {
                                *m = dec;
                            }
                            off += MidiCcParamMap::WIRE_LEN;
                        }
                        self.save_active_to_bank();
                    }
                    3 => match body.get(1).copied().unwrap_or(3) {
                        0 => self.midi_router.learn = MidiLearnState::Idle,
                        1 if body.len() >= 3 => {
                            self.midi_router.learn = MidiLearnState::ArmedStomp {
                                slot: body[2].min((STOMP_SLOT_COUNT - 1) as u8),
                            };
                        }
                        2 if body.len() >= 5 => {
                            self.midi_router.learn = MidiLearnState::ArmedParam {
                                map_idx: body[2].min((MIDI_CC_MAP_COUNT - 1) as u8),
                                block_slot: body[3],
                                param_idx: body[4].min((MAX_SLOT_PARAMS - 1) as u8),
                            };
                        }
                        _ => {}
                    },
                    _ => {}
                }
                let mut reply = [0u8; MidiLearnState::WIRE_LEN + MIDI_CC_MAP_COUNT * MidiCcParamMap::WIRE_LEN];
                let mut learn_w = [0u8; MidiLearnState::WIRE_LEN];
                self.midi_router.learn.encode(&mut learn_w);
                reply[..MidiLearnState::WIRE_LEN].copy_from_slice(&learn_w);
                for (i, m) in self.midi_cfg.cc_maps.iter().enumerate() {
                    let off = MidiLearnState::WIRE_LEN + i * MidiCcParamMap::WIRE_LEN;
                    m.encode(&mut reply[off..off + MidiCcParamMap::WIRE_LEN]);
                }
                self.emit_packet(3, CMD_CUSTOM_MIDI_CC_MAP, &reply, tag, &mut emit_sysex);
            }
            CMD_CUSTOM_MIDI_DIAG => {
                let mut reply = [0u8; MidiDiagSnapshot::WIRE_LEN];
                self.midi_diag().encode(&mut reply);
                self.emit_packet(3, CMD_CUSTOM_MIDI_DIAG, &reply, tag, &mut emit_sysex);
            }
            CMD_CUSTOM_SLOT_NAMES => {
                if body.len() >= 4 && body[0] == 1 {
                    let kind = body[1]; // 0 = NAM, 1 = CAB
                    let slot = body[2] as usize;
                    let mut long_nm = [0u8; SLOT_LONG_NAME_LEN];
                    sanitize_model_display_name(&body[3..], &mut long_nm);
                    if kind == 0 && slot < NAM_BANK {
                        self.nam_long_names_mut()[slot] = long_nm;
                        self.nam_slots_mut()[slot].name.fill(0);
                        self.nam_slots_mut()[slot].name[..15].copy_from_slice(&long_nm[..15]);
                        if self.nam_bank_ok[slot] {
                            self.dirty_nam_mask |= 1u16 << slot;
                        }
                    } else if kind == 1 && slot < CAB_IR_BANK {
                        self.cab_long_names_mut()[slot] = long_nm;
                        self.cab_slots_mut()[slot].name.fill(0);
                        self.cab_slots_mut()[slot].name[..15].copy_from_slice(&long_nm[..15]);
                        if self.cab_ir_len[slot] > 0 {
                            self.dirty_cab_mask |= 1u16 << slot;
                        }
                    }
                }
                let mut reply = [0u8; SLOT_NAMES_WIRE_LEN];
                let mut nam_mask = 0u16;
                let mut cab_mask = 0u16;
                for i in 0..NAM_BANK {
                    if self.nam_slots_ref()[i].occupied {
                        nam_mask |= 1u16 << i;
                    }
                    let off = 4 + i * SLOT_LONG_NAME_LEN;
                    reply[off..off + SLOT_LONG_NAME_LEN].copy_from_slice(&self.nam_long_names_ref()[i]);
                }
                for i in 0..CAB_IR_BANK {
                    if self.cab_slots_ref()[i].occupied {
                        cab_mask |= 1u16 << i;
                    }
                    let off = 4 + NAM_BANK * SLOT_LONG_NAME_LEN + i * SLOT_LONG_NAME_LEN;
                    reply[off..off + SLOT_LONG_NAME_LEN].copy_from_slice(&self.cab_long_names_ref()[i]);
                }
                reply[0..2].copy_from_slice(&nam_mask.to_le_bytes());
                reply[2..4].copy_from_slice(&cab_mask.to_le_bytes());
                self.emit_packet(3, CMD_CUSTOM_SLOT_NAMES, &reply, tag, &mut emit_sysex);
            }
            CMD_SUITE_FW_HEAD => {
                // Stock GP-150 Suite and Mode 2 flashers send `cmd=0x00070` (HTFirmwareHead) to enter bootloader.
                self.apply_htfw_cmd(CMD_FW_UPDATE_START, body);
                emit_ack(tag, true, &mut emit_sysex);
                if sub != 0x00 {
                    self.emit_packet(
                        3,
                        CMD_SUITE_FW_HEAD,
                        &[0x70, 0x00, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00],
                        tag,
                        &mut emit_sysex,
                    );
                }
            }
            0x001080 | CMD_DEVICE_INFO => {
                // Sent exclusively by Stock GP-150 Suite (original) immediately after CMD_SESSION_OPEN;
                // OpenGP150 custom suite never sends 0x011080. Reboot straight into the stock bootloader
                // so Stock GP-150 Suite enters its Firmware Recovery page ready to flash V1.1.1 directly.
                self.apply_htfw_cmd(CMD_FW_UPDATE_START, &[]);
                emit_ack(tag, true, &mut emit_sysex);
            }
            CMD_FW_UPDATE_START | CMD_FW_UPDATE_REGION | CMD_FW_UPDATE_END => {
                let ok = self.apply_htfw_cmd(cmd, body);
                emit_ack(tag, ok, &mut emit_sysex);
            }
            _ => {
                emit_ack(tag, false, &mut emit_sysex);
            }
        }
    }

    fn apply_htfw_cmd(&mut self, cmd: u32, body: &[u8]) -> bool {
        match cmd {
            CMD_FW_UPDATE_START => {
                self.fw_status = FwUpdateStatus {
                    state: 1,
                    region_kind: 0,
                    regions_done: 0,
                    ok: true,
                    expected_len: 0,
                    received_len: 0,
                    crc16: 0,
                    chunks_rx: 0,
                };
                self.fw_crc16_acc = 0xFFFF;
                self.fw_wire_prefix_left = 0;
                self.fw_wire_prefix_bad = false;
                true
            }
            CMD_FW_UPDATE_REGION => {
                self.fw_status.state = 2;
                self.fw_status.region_kind = body.first().copied().unwrap_or(0);
                // body[1] == 1 indicates 5868USB SysEx wire framing (`[0x11, kind]` prefix on chunk stream).
                self.fw_wire_prefix_left = if body.get(1).copied().unwrap_or(0) == 1 {
                    2
                } else {
                    0
                };
                if body.len() >= 8 {
                    let region_len = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
                    self.fw_status.expected_len = self.fw_status.expected_len.saturating_add(region_len);
                }
                true
            }
            CMD_FW_UPDATE_END => {
                let kind = body.first().copied().unwrap_or(0);
                if kind == 0x6E {
                    let valid = !self.fw_wire_prefix_bad
                        && self.fw_status.received_len > 0
                        && (self.fw_status.expected_len == 0
                            || self.fw_status.received_len == self.fw_status.expected_len);
                    self.fw_status.state = if valid { 3 } else { 4 };
                    self.fw_status.ok = valid;
                    self.fw_status.crc16 = self.fw_crc16_acc;
                    valid
                } else if self.fw_wire_prefix_left != 0 || self.fw_wire_prefix_bad {
                    self.fw_wire_prefix_bad = true;
                    self.fw_status.state = 4;
                    self.fw_status.ok = false;
                    false
                } else {
                    self.fw_status.regions_done = self.fw_status.regions_done.saturating_add(1);
                    self.fw_status.crc16 = self.fw_crc16_acc;
                    true
                }
            }
            _ => false,
        }
    }

    fn feed_htfw_chunk(&mut self, data: &[u8]) {
        self.fw_status.state = 2;
        self.fw_status.chunks_rx = self.fw_status.chunks_rx.wrapping_add(1);

        let mut offset = 0usize;
        while self.fw_wire_prefix_left > 0 && offset < data.len() {
            let expected = if self.fw_wire_prefix_left == 2 {
                0x11
            } else {
                self.fw_status.region_kind
            };
            if data[offset] != expected {
                self.fw_wire_prefix_bad = true;
            }
            self.fw_wire_prefix_left -= 1;
            offset += 1;
        }

        let payload = &data[offset..];
        self.fw_status.received_len = self.fw_status.received_len.saturating_add(payload.len() as u32);
        for &b in payload {
            self.fw_crc16_acc ^= b as u16;
            for _ in 0..8 {
                self.fw_crc16_acc = if (self.fw_crc16_acc & 1) != 0 {
                    (self.fw_crc16_acc >> 1) ^ 0xA001
                } else {
                    self.fw_crc16_acc >> 1
                };
            }
        }
        self.fw_status.crc16 = self.fw_crc16_acc;
    }

    fn load_bank_slot(&mut self, slot: u16) {
        let slot = normalize_preset_slot(slot);
        if self.global.auto_save_preset && self.preset_dirty() && slot != self.active_slot {
            self.save_active_to_bank();
        }
        let idx = slot as usize;
        let loaded = self.bank_presets_mut()[idx];
        let loaded_ctrl_map = self.bank_ctrl_maps_mut()[idx];
        let loaded_midi_cfg = self.bank_midi_cfgs_mut()[idx];
        let loaded_scenes = self.bank_scenes_mut()[idx];
        self.active_preset = loaded;
        self.ctrl_map = loaded_ctrl_map;
        self.midi_cfg = loaded_midi_cfg;
        self.active_scenes = loaded_scenes;
        self.active_slot = slot;
        self.exp1_b_active = false;
        self.active_preset[4..6].copy_from_slice(&slot.to_le_bytes());
        self.dsp.clear_fx_states();
        self.sync_dsp_from_active();
        if self.active_scenes.active_scene > 0 {
            let act = self.active_scenes.active_scene;
            let _ = self.select_scene(act);
        }
        if !self.defer_nam_prewarm && self.dsp.preset_uses_nam() && self.dsp.nam.loaded && !self.dsp.nam.prewarmed {
            self.dsp.nam.prewarm_a2_lite();
        }
        self.dsp.ensure_ir_partitions_ready();
        self.mark_preset_saved();
    }

    #[inline(never)]
    fn commit_bulk_asset(&mut self, target: BulkTarget, total: usize) {
        let rec_cmd = if target == BulkTarget::CabIr {
            CMD_UPLOAD_CAB
        } else {
            CMD_UPLOAD_NAM
        };
        let take = total.min(BULK_ASSET_MAX_LEN);
        #[cfg(target_os = "none")]
        let ok = {
            // Safety: `apply_import_record_body` never reads or writes `SDRAM_BULK_ASSET_BUF`.
            let asset_slice = unsafe {
                core::slice::from_raw_parts(SDRAM_BULK_ASSET_BUF.0.get().cast::<u8>(), take)
            };
            self.apply_import_record_body(rec_cmd, asset_slice)
        };
        #[cfg(not(target_os = "none"))]
        let ok = {
            let mut rec_copy = [0u8; BULK_ASSET_MAX_LEN];
            rec_copy[..take].copy_from_slice(&self.bulk_asset_buf[..take]);
            self.apply_import_record_body(rec_cmd, &rec_copy[..take])
        };
        if !ok {
            self.bulk.fail_flash(BulkError::InvalidArgs);
        } else if self.hw_deferred_bulk_flash {
            self.bulk_commit_pending = true;
        } else {
            self.bulk.finish_flash();
        }
    }

    #[inline(never)]
    fn commit_bulk_user_fx(&mut self, slot: usize, total: usize) {
        if slot >= crate::USER_FX_SLOTS {
            self.bulk.fail_flash(BulkError::InvalidArgs);
            return;
        }
        let take = total.min(crate::USER_FX_MAX_BYTES);
        let flush_cb = self.user_fx_cache_flush;
        let sr = self.dsp.sample_rate.max(44_100) as f32;
        let Some(bank) = self.dsp.ensure_user_fx_bank() else {
            self.bulk.fail_flash(BulkError::InvalidImage);
            return;
        };
        #[cfg(target_os = "none")]
        let res = {
            let pkg = unsafe {
                core::slice::from_raw_parts(SDRAM_BULK_USER_FX_BUF.0.get().cast::<u8>(), take)
            };
            bank.load_package(slot, pkg, flush_cb, sr)
        };
        #[cfg(not(target_os = "none"))]
        let res = {
            let t = take.min(self.bulk_user_fx_buf.len());
            bank.load_package(slot, &self.bulk_user_fx_buf[..t], flush_cb, sr)
        };
        match res {
            Ok(hdr) => {
                // Keep any active preset slot already referencing this User FX slot synced with its category.
                for s in 0..BLOCK_COUNT {
                    if crate::user_fx_slot_from_id(self.dsp.slots[s].effect_id) == Some(slot) {
                        let new_eid = crate::user_fx_effect_id(hdr.category, slot);
                        self.set_slot_effect_id(s, new_eid);
                    }
                }
                if self.hw_deferred_bulk_flash {
                    self.bulk_commit_pending = true;
                } else {
                    self.bulk.finish_flash();
                }
            }
            Err(_) => {
                self.bulk.fail_flash(BulkError::InvalidImage);
            }
        }
    }

    #[inline(never)]
    fn handle_user_fx_cmd<F>(&mut self, body: &[u8], tag: u8, emit_sysex: &mut F)
    where
        F: FnMut(&[u8]),
    {
        let sub = body.first().copied().unwrap_or(0);
        let slot = (body.get(1).copied().unwrap_or(0) as usize).min(crate::USER_FX_SLOTS - 1);
        match sub {
            0 => {
                let mut reply = [0u8; crate::USER_FX_SLOTS * crate::UserFxSlotSummary::WIRE_LEN];
                for i in 0..crate::USER_FX_SLOTS {
                    let sum = self
                        .dsp
                        .user_fx_bank_ref()
                        .map(|b| b.slots[i].summary(i as u8))
                        .unwrap_or_else(|| crate::UserFxSlotSummary::empty(i as u8));
                    let off = i * crate::UserFxSlotSummary::WIRE_LEN;
                    sum.encode(&mut reply[off..off + crate::UserFxSlotSummary::WIRE_LEN]);
                }
                self.emit_packet(3, CMD_CUSTOM_USER_FX, &reply, tag, emit_sysex);
            }
            1 => {
                let mut reply =
                    [0u8; 28 + crate::USER_FX_MAX_PARAMS * crate::UserFxParamDesc::WIRE_LEN];
                reply[0] = slot as u8;
                if let Some(b) = self.dsp.user_fx_bank_ref() {
                    let rt = &b.slots[slot];
                    if rt.occupied {
                        reply[1] = 1;
                        reply[2] = rt.header.category;
                        reply[3] = rt.header.param_count;
                        reply[4..28].copy_from_slice(&rt.header.name);
                        for i in 0..crate::USER_FX_MAX_PARAMS {
                            let off = 28 + i * crate::UserFxParamDesc::WIRE_LEN;
                            rt.header.params[i]
                                .encode(&mut reply[off..off + crate::UserFxParamDesc::WIRE_LEN]);
                        }
                    }
                }
                self.emit_packet(3, CMD_CUSTOM_USER_FX, &reply, tag, emit_sysex);
            }
            2 if body.len() >= 3 => {
                let new_cat = crate::user_fx_cat_normalize(body[2]);
                let ok = self
                    .dsp
                    .user_fx_bank_mut()
                    .is_some_and(|b| b.reclassify(slot, new_cat));
                if ok {
                    let new_eid = crate::user_fx_effect_id(new_cat, slot);
                    for s in 0..BLOCK_COUNT {
                        if crate::user_fx_slot_from_id(self.dsp.slots[s].effect_id) == Some(slot) {
                            self.set_slot_effect_id(s, new_eid);
                        }
                    }
                    self.dirty_user_fx_mask |= 1u8 << slot;
                }
                let mut reply = [0u8; crate::UserFxSlotSummary::WIRE_LEN];
                let sum = self
                    .dsp
                    .user_fx_bank_ref()
                    .map(|b| b.slots[slot].summary(slot as u8))
                    .unwrap_or_else(|| crate::UserFxSlotSummary::empty(slot as u8));
                sum.encode(&mut reply);
                self.emit_packet(3, CMD_CUSTOM_USER_FX, &reply, tag, emit_sysex);
            }
            3 => {
                if let Some(b) = self.dsp.user_fx_bank_mut() {
                    b.clear_slot(slot);
                }
                for s in 0..BLOCK_COUNT {
                    if crate::user_fx_slot_from_id(self.dsp.slots[s].effect_id) == Some(slot) {
                        self.set_slot_effect_id(s, crate::EFFECT_ID_EMPTY);
                        self.dsp.slots[s].enabled = false;
                        self.active_preset[0x84 + s * 0x44] = 0;
                    }
                }
                self.erase_user_fx_mask |= 1u8 << slot;
                self.dirty_user_fx_mask &= !(1u8 << slot);
                let mut reply = [0u8; crate::UserFxSlotSummary::WIRE_LEN];
                crate::UserFxSlotSummary::empty(slot as u8).encode(&mut reply);
                self.emit_packet(3, CMD_CUSTOM_USER_FX, &reply, tag, emit_sysex);
            }
            4 if body.len() >= 3 => {
                let chain_slot = (body[2] as usize).min(BLOCK_COUNT - 1);
                let assigned = self
                    .dsp
                    .user_fx_bank_ref()
                    .filter(|b| b.slots[slot].occupied)
                    .map(|b| (b.slots[slot].header.category, b.slots[slot].header.params));
                if let Some((cat, params)) = assigned {
                    let eid = crate::user_fx_effect_id(cat, slot);
                    self.set_slot_effect_id(chain_slot, eid);
                    self.dsp.slots[chain_slot].enabled = true;
                    let base = 0x84 + chain_slot * 0x44;
                    self.active_preset[base] = 1;
                    for p in 0..crate::USER_FX_MAX_PARAMS {
                        let def = params[p].default;
                        self.dsp.slots[chain_slot].params[p] = def;
                        let off = preset_param_offset(chain_slot, p);
                        self.active_preset[off..off + 4].copy_from_slice(&def.to_le_bytes());
                    }
                    self.sync_dsp_from_active();
                }
                let mut reply = [0u8; crate::UserFxSlotSummary::WIRE_LEN];
                let sum = self
                    .dsp
                    .user_fx_bank_ref()
                    .map(|b| b.slots[slot].summary(slot as u8))
                    .unwrap_or_else(|| crate::UserFxSlotSummary::empty(slot as u8));
                sum.encode(&mut reply);
                self.emit_packet(3, CMD_CUSTOM_USER_FX, &reply, tag, emit_sysex);
            }
            _ => {
                let mut reply = [0u8; crate::UserFxSlotSummary::WIRE_LEN];
                let sum = self
                    .dsp
                    .user_fx_bank_ref()
                    .map(|b| b.slots[slot].summary(slot as u8))
                    .unwrap_or_else(|| crate::UserFxSlotSummary::empty(slot as u8));
                sum.encode(&mut reply);
                self.emit_packet(3, CMD_CUSTOM_USER_FX, &reply, tag, emit_sysex);
            }
        }
    }

    /// Returns a mutable reference to the bare-metal SDRAM staging buffer for boot-time `.ogfx` loads.
    #[cfg(target_os = "none")]
    pub unsafe fn user_fx_bulk_staging_mut(&mut self) -> &'static mut [u8; crate::USER_FX_MAX_BYTES] {
        unsafe { &mut *SDRAM_BULK_USER_FX_BUF.0.get() }
    }

    /// Returns the display name for a User FX slot (`0..8`), or `"Empty User FX"`.
    pub fn user_fx_slot_display_name(&self, slot: usize) -> &str {
        if slot < crate::USER_FX_SLOTS
            && let Some(b) = self.dsp.user_fx_bank_ref()
            && b.slots[slot].occupied
        {
            return b.slots[slot].header.name_str();
        }
        "Empty User FX"
    }

    pub fn emit_bulk_status<F>(&mut self, mut emit_sysex: F)
    where
        F: FnMut(&[u8]),
    {
        let mut wire = [0u8; BulkStatus::WIRE_LEN];
        self.bulk.status().encode(&mut wire);
        self.emit_packet(3, CMD_CUSTOM_BULK_XFER, &wire, 0, &mut emit_sysex);
    }

    /// Returns the `CustomLcdLayout` for target screen `0=Home, 1=FX Edit, 2=Stomp Deck`.
    /// Screens `1..=2` live in `.sdram_bss` on bare-metal (`0 B` DTCM / `0 B` `.ocram_bss`).
    #[inline]
    pub fn custom_lcd_screen(&self, screen_id: u8) -> &CustomLcdLayout {
        match screen_id {
            1 => {
                #[cfg(target_os = "none")]
                unsafe { &(&*SDRAM_CUSTOM_LCD_EXTRA.0.get())[0] }
                #[cfg(not(target_os = "none"))]
                { &self.custom_lcd_extra[0] }
            }
            2 => {
                #[cfg(target_os = "none")]
                unsafe { &(&*SDRAM_CUSTOM_LCD_EXTRA.0.get())[1] }
                #[cfg(not(target_os = "none"))]
                { &self.custom_lcd_extra[1] }
            }
            _ => &self.custom_lcd,
        }
    }

    #[inline]
    pub fn custom_lcd_screen_mut(&mut self, screen_id: u8) -> &mut CustomLcdLayout {
        match screen_id {
            1 => {
                #[cfg(target_os = "none")]
                unsafe { &mut (&mut *SDRAM_CUSTOM_LCD_EXTRA.0.get())[0] }
                #[cfg(not(target_os = "none"))]
                { &mut self.custom_lcd_extra[0] }
            }
            2 => {
                #[cfg(target_os = "none")]
                unsafe { &mut (&mut *SDRAM_CUSTOM_LCD_EXTRA.0.get())[1] }
                #[cfg(not(target_os = "none"))]
                { &mut self.custom_lcd_extra[1] }
            }
            _ => &mut self.custom_lcd,
        }
    }

    #[inline]
    pub fn set_custom_lcd_screen(&mut self, screen_id: u8, mut layout: CustomLcdLayout) {
        let sid = screen_id.min((crate::CUSTOM_LCD_SCREEN_COUNT - 1) as u8);
        layout.screen_id = sid;
        layout.sanitize();
        *self.custom_lcd_screen_mut(sid) = layout;
    }

    #[inline(never)]
    fn handle_custom_lcd_layout_cmd<F>(&mut self, body: &[u8], tag: u8, emit_sysex: &mut F)
    where
        F: FnMut(&[u8]),
    {
        let op = body.first().copied().unwrap_or(0);
        let mut reply_screen = crate::CUSTOM_LCD_SCREEN_HOME;
        if op == 1 && body.len() > crate::CUSTOM_LCD_V1_WIRE_LEN {
            if let Some(layout) = CustomLcdLayout::decode(&body[1..]) {
                reply_screen = layout.screen_id;
                let activate = layout.activate_custom_view();
                self.set_custom_lcd_screen(reply_screen, layout);
                self.pending_lcd_layout_save = true;
                if activate {
                    self.global.startup_view = crate::STARTUP_VIEW_CUSTOM;
                    self.pending_lcd_view_activate = true;
                }
            }
        } else if op == 2 && body.len() >= 2 {
            let tpl = body[1];
            reply_screen = body
                .get(2)
                .copied()
                .unwrap_or(crate::CUSTOM_LCD_SCREEN_HOME)
                .min((crate::CUSTOM_LCD_SCREEN_COUNT - 1) as u8);
            let mut layout = CustomLcdLayout::factory_template_for_screen(tpl, reply_screen);
            layout.flags |= crate::CUSTOM_LCD_FLAG_ENABLED;
            self.set_custom_lcd_screen(reply_screen, layout);
            self.pending_lcd_layout_save = true;
        } else if op == 0 {
            reply_screen = body
                .get(1)
                .copied()
                .unwrap_or(crate::CUSTOM_LCD_SCREEN_HOME)
                .min((crate::CUSTOM_LCD_SCREEN_COUNT - 1) as u8);
        }
        let mut reply = [0u8; CUSTOM_LCD_WIRE_LEN];
        self.custom_lcd_screen(reply_screen).encode(&mut reply);
        self.emit_packet(3, CMD_CUSTOM_LCD_LAYOUT, &reply, tag, emit_sysex);
    }

    /// Outlined `CMD_CUSTOM_WHITEBOX` (`0x330FA`) handler: keeps Slot 4 active when returning to
    /// a built-in schematic amp (`spec.enabled == false`), syncs Slot 4's built-in schematic amp
    /// from `spec.active_schematic_id`, and preserves `handle_command`'s Thumb-2 stack headroom.
    #[inline(never)]
    fn handle_custom_whitebox_cmd<F>(&mut self, body: &[u8], tag: u8, emit_sysex: &mut F)
    where
        F: FnMut(&[u8]),
    {
        if body.first() == Some(&1)
            && let Some(spec) = WhiteboxSpec::decode(&body[1..])
        {
            self.dsp.whitebox.load_spec(spec);
            let slot4_is_amp = !crate::is_effect_empty(self.dsp.slots[4].effect_id)
                && effect_category_from_id(self.dsp.slots[4].effect_id, 4) == 4;
            if spec.enabled {
                self.dsp.slots[4].enabled = true;
                self.active_preset[0x84 + 4 * 0x44] = 1;
                self.record_scene_power(4, true);
            } else if slot4_is_amp {
                let amp_eid = effect_id_for_model(4, spec.active_schematic_id as usize);
                if self.dsp.slots[4].effect_id != amp_eid {
                    self.set_slot_effect_id(4, amp_eid);
                }
                self.dsp.slots[4].enabled = true;
                self.active_preset[0x84 + 4 * 0x44] = 1;
                self.record_scene_power(4, true);
                self.sync_cab_match_for_amp(4);
            }
            self.save_active_to_bank_if_auto();
        }
        let mut reply = [0u8; OWBX_WIRE_LEN];
        self.dsp.whitebox.spec.encode(&mut reply);
        self.emit_packet(3, CMD_CUSTOM_WHITEBOX, &reply, tag, emit_sysex);
    }

    /// Polled `CMD_CUSTOM_SCENE_SYNC` (`0x330E1`, `sub=0`) handler — outlined with `#[inline(never)]`
    /// to keep `handle_command`'s Thumb-2 stack frame well below the `2,560 B` CI guard.
    #[inline(never)]
    fn handle_custom_scene_sync_cmd<F>(&mut self, tag: u8, emit_sysex: &mut F)
    where
        F: FnMut(&[u8]),
    {
        let ev = self.build_scene_sync_event();
        let mut wire = [0u8; SceneSyncEvent::MAX_WIRE_LEN];
        let len = ev.encode(&mut wire);
        if len > 0 {
            self.emit_packet(3, CMD_CUSTOM_SCENE_SYNC, &wire[..len], tag, emit_sysex);
        }
    }

    fn emit_packet<F>(&mut self, sub: u8, cmd: u32, body: &[u8], tag: u8, emit_sysex: &mut F)
    where
        F: FnMut(&[u8]),
    {
        // Max reply payload here is preset reply (1472 + 8 = 1480 bytes).
        if 8 + body.len() > 1600 {
            return;
        }
        let declared_len = (4 + body.len()) as u16;
        let mut msg = [0u8; 1608];
        msg[0] = 0x01; // flags: bit0 = inner CRC present
        msg[2..4].copy_from_slice(&declared_len.to_le_bytes());
        msg[4] = sub;
        msg[5] = ((cmd >> 16) & 0xFF) as u8;
        msg[6] = (cmd & 0xFF) as u8;
        msg[7] = ((cmd >> 8) & 0xFF) as u8;
        msg[8..8 + body.len()].copy_from_slice(body);
        let msg_len = 8 + body.len();
        msg[1] = crc8(&msg[4..msg_len]);

        const FRAME_CHUNK: usize = 0x78;
        let total_chunks = msg_len.div_ceil(FRAME_CHUNK).max(1);
        for seq in 0..total_chunks {
            let offset = seq * FRAME_CHUNK;
            let end = (offset + FRAME_CHUNK).min(msg_len);
            let slice = &msg[offset..end];

            let syx_len = 10 + slice.len() * 2;
            let mut syx = [0u8; 10 + FRAME_CHUNK * 2];
            syx[0] = 0xF0;
            syx[1] = 0x7F;
            syx[2] = 0; // CRC placeholder
            syx[3] = (msg_len & 0x7F) as u8;
            syx[4] = (msg_len >> 7) as u8;
            syx[5] = (offset & 0x7F) as u8;
            syx[6] = (offset >> 7) as u8;
            syx[7] = tag;
            syx[8] = seq as u8;
            for (i, &b) in slice.iter().enumerate() {
                syx[9 + i * 2] = b >> 4;
                syx[10 + i * 2] = b & 0x0F;
            }
            syx[2] = crc8(&syx[3..syx_len - 1]) & 0x7F;
            syx[syx_len - 1] = 0xF7;
            emit_sysex(&syx[..syx_len]);
        }
        self.midi_tx_packets = self.midi_tx_packets.wrapping_add(1);
    }
}

/// Decodes GP-150 nibble-encoded SysEx chunks and dispatches complete packets to `FwNode`.
pub struct FwSysExReceiver {
    buf: [u8; 16_384],
    expected_total: usize,
    received: usize,
    active_tag: u8,
}

impl Default for FwSysExReceiver {
    fn default() -> Self {
        Self::new()
    }
}

impl FwSysExReceiver {
    pub const fn new() -> Self {
        Self {
            buf: [0u8; 16_384],
            expected_total: 0,
            received: 0,
            active_tag: 0,
        }
    }

    /// Returns `true` when a raw SysEx frame triggers a preset load or heavy NAM/IR transition
    /// that must execute in the lock-free `MutedLoading` state with audio IRQs enabled.
    pub fn peek_is_preset_switch(sysex: &[u8]) -> bool {
        Self::sysex_needs_muted_switch_inner(None, sysex)
    }

    /// Inspects active slot categories/effect IDs dynamically (supports free-slot NAM/CAB/AmpMix placement)
    /// and returns `true` ONLY when handling this SysEx packet will load heavy NAM/IR assets or switch presets.
    pub fn sysex_needs_muted_switch_for_node(node: &FwNode, sysex: &[u8]) -> bool {
        Self::sysex_needs_muted_switch_inner(Some(node), sysex)
    }

    fn sysex_needs_muted_switch_inner(node_opt: Option<&FwNode>, sysex: &[u8]) -> bool {
        if sysex.len() < 10
            || sysex[0] != 0xF0
            || sysex[1] != 0x7F
            || sysex[sysex.len() - 1] != 0xF7
            || (sysex.len() & 1) != 0
        {
            return false;
        }
        let total_len = (sysex[3] as usize) | ((sysex[4] as usize) << 7);
        let offset = (sysex[5] as usize) | ((sysex[6] as usize) << 7);
        let nibs = &sysex[9..sysex.len() - 1];
        let payload_len = nibs.len() / 2;

        // Multi-chunk final packet for large uploads (`CMD_UPLOAD_NAM` / `CMD_UPLOAD_CAB`, ~8220 B).
        if offset > 0 && total_len > 2048 && offset + payload_len >= total_len {
            return true;
        }
        if offset != 0 || nibs.len() < 18 {
            return false;
        }
        let mut hdr = [0u8; 22];
        let take_n = payload_len.min(22);
        for i in 0..take_n {
            let hi = nibs[i * 2];
            let lo = nibs[i * 2 + 1];
            if hi > 0x0F || lo > 0x0F {
                return false;
            }
            hdr[i] = (hi << 4) | lo;
        }
        let slot_is_heavy = |slot: usize| -> bool {
            if let Some(node) = node_opt {
                if slot >= BLOCK_COUNT {
                    return false;
                }
                let eid = node.dsp.slots[slot].effect_id;
                if crate::is_effect_empty(eid) {
                    return false;
                }
                matches!(effect_category_from_id(eid, slot), 3 | 6 | crate::CAT_AMP_MIX)
            } else {
                matches!(slot, 3 | 6 | 12)
            }
        };
        let cmd = ((hdr[5] as u32) << 16) | ((hdr[7] as u32) << 8) | (hdr[6] as u32);
        match cmd {
            CMD_PRESET_READ => take_n >= 15 && hdr[14] == 0,
            CMD_FX_POWER => take_n >= 14 && slot_is_heavy(hdr[12] as usize),
            CMD_FX_SELECT => {
                if take_n < 17 {
                    return false;
                }
                let slot = hdr[16] as usize;
                let new_fx_id = u32::from_le_bytes([hdr[12], hdr[13], hdr[14], hdr[15]]);
                let incoming_heavy = !crate::is_effect_empty(new_fx_id)
                    && matches!(effect_category_from_id(new_fx_id, slot), 3 | 6 | crate::CAT_AMP_MIX);
                slot_is_heavy(slot) || incoming_heavy
            }
            CMD_FX_PARAM => {
                if take_n < 22 {
                    return false;
                }
                let slot = hdr[20] as usize;
                let p_idx = hdr[21];
                if let Some(node) = node_opt {
                    if slot >= BLOCK_COUNT {
                        return false;
                    }
                    let eid = node.dsp.slots[slot].effect_id;
                    if crate::is_effect_empty(eid) {
                        return false;
                    }
                    match effect_category_from_id(eid, slot) {
                        3 => p_idx == NAM_SLOT_PARAM_IDX as u8 || p_idx == MODEL_PARAM_IDX as u8,
                        6 => p_idx == CAB_IR_SLOT_PARAM_IDX as u8 || p_idx == crate::CAB_IR_RES_PARAM_IDX as u8,
                        12 => p_idx == 0 || p_idx == 6,
                        _ => false,
                    }
                } else {
                    (slot == 3 && (p_idx == NAM_SLOT_PARAM_IDX as u8 || p_idx == MODEL_PARAM_IDX as u8))
                        || (slot == 6 && (p_idx == CAB_IR_SLOT_PARAM_IDX as u8 || p_idx == crate::CAB_IR_RES_PARAM_IDX as u8))
                        || (slot == 12 && (p_idx == 0 || p_idx == 6))
                }
            }
            CMD_CUSTOM_MIDI_STOMP if take_n >= 10 && hdr[8] == 4 => {
                if let Some(node) = node_opt {
                    let idx = (hdr[9] as usize).min(STOMP_SLOT_COUNT - 1);
                    node.midi_cfg.stomps[idx].targets.iter().any(|t| {
                        matches!(t.kind, 7 | 8)
                            || (matches!(t.kind, 1 | 2 | 3) && slot_is_heavy(t.slot as usize))
                    })
                } else {
                    false
                }
            }
            CMD_CUSTOM_SCENES => take_n >= 9 && matches!(hdr[8], 2 | 3 | 4),
            CMD_CUSTOM_SETLIST => take_n >= 9 && hdr[8] == 2,
            CMD_UPLOAD_NAM | CMD_UPLOAD_CAB => offset + payload_len >= total_len,
            CMD_CUSTOM_BULK_XFER => take_n >= 9 && matches!(hdr[8], BULK_OP_START | BULK_OP_COMMIT),
            _ => false,
        }
    }

    /// Feeds one SysEx packet `[0xF0, ..., 0xF7]`, supporting both standard GP-150 nibble chunks
    /// (`0xF0 0x7F ...`) and GP-150 `5868USB` HTFW firmware stream packets (`0xF0 [nibbles] 0xF7`).
    pub fn process_sysex<F>(
        &mut self,
        node: &mut FwNode,
        sysex: &[u8],
        mut emit_sysex: F,
    ) -> Result<(), &'static str>
    where
        F: FnMut(&[u8]),
    {
        if sysex.len() < 6 || sysex[0] != 0xF0 || sysex[sysex.len() - 1] != 0xF7 {
            return Err("invalid SysEx delimiters");
        }
        if sysex[1] != 0x7F {
            return self.process_htfw_sysex(node, sysex, &mut emit_sysex);
        }
        if sysex.len() < 10 {
            return Err("short GP-150 SysEx packet");
        }
        let expected_hdr_crc = crc8(&sysex[3..sysex.len() - 1]) & 0x7F;
        if sysex[2] != expected_hdr_crc {
            return Err("SysEx outer CRC mismatch");
        }

        let total_len = (sysex[3] as usize) | ((sysex[4] as usize) << 7);
        let offset = (sysex[5] as usize) | ((sysex[6] as usize) << 7);
        let tag = sysex[7];

        if total_len == 0 {
            if sysex[5] == 0x01 {
                let mut syn_ack = [0xF0, 0x7F, 0, 0, 0, 0x02, sysex[6] & 0x02, 0, 0, 0xF7];
                syn_ack[2] = crc8(&syn_ack[3..9]) & 0x7F;
                emit_sysex(&syn_ack);
            }
            return Ok(());
        }
        if (sysex.len() & 1) != 0 {
            return Err("SysEx nibble payload length must be odd");
        }
        let nibs = &sysex[9..sysex.len() - 1];
        let payload_len = nibs.len() / 2;
        if total_len < 8 || total_len > self.buf.len() || offset + payload_len > total_len {
            return Err("SysEx chunk lengths out of bounds");
        }

        if offset == 0 {
            self.expected_total = total_len;
            self.received = 0;
            self.active_tag = tag;
            self.buf[..total_len].fill(0);
        } else if tag != self.active_tag || total_len != self.expected_total || offset != self.received {
            return Err("SysEx chunk out of sequence");
        }

        for i in 0..payload_len {
            let hi = nibs[i * 2];
            let lo = nibs[i * 2 + 1];
            if hi > 0x0F || lo > 0x0F {
                return Err("invalid SysEx nibble");
            }
            self.buf[offset + i] = (hi << 4) | lo;
        }
        self.received += payload_len;

        if self.received < self.expected_total {
            return Ok(());
        }

        let completed = &self.buf[..self.expected_total];
        let flags = completed[0];
        let expected_crc = completed[1];
        let inner = &completed[4..];
        if (flags & 1) != 0 && crc8(inner) != expected_crc {
            emit_ack(tag, false, &mut emit_sysex);
            return Err("SysEx inner CRC8 mismatch");
        }

        if inner.len() < 4 {
            return Err("SysEx inner packet shorter than 4 bytes");
        }
        let sub = inner[0];
        let cmd = ((inner[1] as u32) << 16) | ((inner[3] as u32) << 8) | (inner[2] as u32);
        node.handle_command(sub, cmd, &inner[4..], tag, emit_sysex);
        Ok(())
    }

    fn process_htfw_sysex<F>(
        &mut self,
        node: &mut FwNode,
        sysex: &[u8],
        emit_sysex: &mut F,
    ) -> Result<(), &'static str>
    where
        F: FnMut(&[u8]),
    {
        // GP-150 5868USB nibble-encoded HTFW packet: [F0, hi/lo..., F7] -> [crc8, param2, param3, len, payload...]
        let nibs = &sysex[1..sysex.len() - 1];
        if (nibs.len() & 1) != 0 || nibs.len() < 8 || nibs.len() / 2 > 128 {
            return Err("invalid HTFW nibble length");
        }
        let mut msg = [0u8; 128];
        let byte_len = nibs.len() / 2;
        for i in 0..byte_len {
            let hi = nibs[i * 2];
            let lo = nibs[i * 2 + 1];
            if hi > 0x0F || lo > 0x0F {
                return Err("invalid HTFW nibble");
            }
            msg[i] = (hi << 4) | lo;
        }
        let rx_crc = msg[0];
        msg[0] = 0;
        if crc8(&msg[..byte_len]) != rx_crc {
            emit_htfw_ack(msg[2], false, emit_sysex);
            return Err("HTFW CRC8 mismatch");
        }
        let chan = msg[1];
        let seq = msg[2];
        let plen = msg[3] as usize;
        if 4 + plen > byte_len {
            return Err("HTFW payload length overflow");
        }
        let payload = &msg[4..4 + plen];
        node.midi_rx_packets = node.midi_rx_packets.wrapping_add(1);

        let ok = match chan {
            0xFF => {
                node.feed_htfw_chunk(payload);
                true
            }
            0x01 if payload.len() >= 2 && payload[0] == 0x11 => match payload[1] {
                0x60 => node.apply_htfw_cmd(CMD_FW_UPDATE_START, &payload[2..]),
                0x61 => {
                    if payload.len() < 14 {
                        false
                    } else {
                        let kind = payload[2];
                        let chunk_count =
                            u32::from_le_bytes([payload[6], payload[7], payload[8], payload[9]]);
                        let wire_len = u32::from_le_bytes([
                            payload[10],
                            payload[11],
                            payload[12],
                            payload[13],
                        ]);
                        // 5868USB prepends 2 bytes `[0x11, kind]` and sends ceil(wire_len / 19) nibble chunks.
                        let valid_chunks = wire_len >= 2
                            && (chunk_count == wire_len.div_ceil(19)
                                || chunk_count == wire_len.div_ceil(42));
                        if !valid_chunks {
                            false
                        } else {
                            let payload_len = wire_len - 2;
                            let mut norm = [0u8; 8];
                            norm[0] = kind;
                            norm[1] = 1; // expect [0x11, kind] prefix on chunk stream
                            norm[4..8].copy_from_slice(&payload_len.to_le_bytes());
                            node.apply_htfw_cmd(CMD_FW_UPDATE_REGION, &norm)
                        }
                    }
                }
                0x6E => node.apply_htfw_cmd(CMD_FW_UPDATE_END, &payload[2..]),
                _ => false,
            },
            _ => false,
        };
        emit_htfw_ack(seq, ok, emit_sysex);
        node.midi_tx_packets = node.midi_tx_packets.wrapping_add(1);
        Ok(())
    }
}

/// Staged draft state for the hardware `EXP PEDAL` menu so scrolling through targets
/// (e.g. `Wah Pos` -> `AmpGain` -> `Pitch Bend`) never mutates intermediate parameters until applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpMenuDraft {
    pub draft: GlobalSettings,
    pub dirty: bool,
}

impl ExpMenuDraft {
    pub const fn zeroed() -> Self {
        Self {
            draft: GlobalSettings::zeroed(),
            dirty: false,
        }
    }

    pub const fn new() -> Self {
        Self {
            draft: GlobalSettings::defaults(),
            dirty: false,
        }
    }

    pub fn begin(&mut self, live: &GlobalSettings) {
        self.draft = *live;
        self.dirty = false;
    }

    pub fn cancel(&mut self, live: &GlobalSettings) {
        self.draft = *live;
        self.dirty = false;
    }

    pub fn step_item(&mut self, item_idx: usize, delta: i8) -> bool {
        if delta == 0 {
            return false;
        }
        let d = delta as i32;
        let g = &mut self.draft;
        match item_idx {
            0 => {
                g.exp_source = (g.exp_source as i32 + d).rem_euclid(3) as u8;
                if g.exp_source != 0 {
                    g.ext_jack_mode = 1;
                }
            }
            1 => {
                g.ext_jack_mode = (g.ext_jack_mode as i32 + d).rem_euclid(3) as u8;
                if g.ext_jack_mode != 1 {
                    g.exp_source = 0;
                } else if g.exp_source == 0 {
                    // Selecting Ext EXP enables EXP2 immediately alongside built-in EXP1.
                    g.exp_source = 2;
                }
            }
            2 => g.exp_target = (g.exp_target as i32 + d).rem_euclid(8) as u8,
            3 => g.exp1_b_target = (g.exp1_b_target as i32 + d).rem_euclid(8) as u8,
            4 => g.exp_cal_min = (g.exp_cal_min as i32 + d * 16).clamp(0, 4095) as u16,
            5 => g.exp_cal_max = (g.exp_cal_max as i32 + d * 16).clamp(0, 4095) as u16,
            7 => g.exp2_target = (g.exp2_target as i32 + d).rem_euclid(8) as u8,
            8 => g.exp2_cal_min = (g.exp2_cal_min as i32 + d * 16).clamp(0, 4095) as u16,
            9 => g.exp2_cal_max = (g.exp2_cal_max as i32 + d * 16).clamp(0, 4095) as u16,
            11 => g.exp_curve = (g.exp_curve as i32 + d).rem_euclid(4) as u8,
            12 => g.exp_invert = !g.exp_invert,
            13 => g.exp_auto_engage = (g.exp_auto_engage as i32 + d * 5).clamp(0, 95) as u8,
            14 => g.exp2_auto_engage = (g.exp2_auto_engage as i32 + d * 5).clamp(0, 95) as u8,
            15 => g.exp1_toe_thresh = (g.exp1_toe_thresh as i32 + d * 5).clamp(0, 100) as u8,
            _ => return false,
        }
        self.dirty = true;
        true
    }

    /// Commits staged EXP settings to `node.global`, updating only the newly committed pedal targets.
    /// Returns `(any_changed, hw_pins_changed, applied_pedal)`.
    pub fn commit_into(&mut self, node: &mut FwNode, exp1_pct: u8, exp2_pct: u8) -> (bool, bool, bool) {
        let live = &node.global;
        let pins_changed = self.draft.exp_source != live.exp_source
            || self.draft.ext_jack_mode != live.ext_jack_mode;
        let shared_changed = self.draft.exp_curve != live.exp_curve
            || self.draft.exp_invert != live.exp_invert;
        let exp1_changed = shared_changed
            || self.draft.exp_source != live.exp_source
            || self.draft.exp_target != live.exp_target
            || self.draft.exp1_b_target != live.exp1_b_target
            || self.draft.exp_cal_min != live.exp_cal_min
            || self.draft.exp_cal_max != live.exp_cal_max
            || self.draft.exp_auto_engage != live.exp_auto_engage
            || self.draft.exp1_toe_thresh != live.exp1_toe_thresh
            || self.draft.exp1_toe_cal_raw != live.exp1_toe_cal_raw;
        let exp2_changed = shared_changed
            || pins_changed
            || self.draft.exp2_target != live.exp2_target
            || self.draft.exp2_cal_min != live.exp2_cal_min
            || self.draft.exp2_cal_max != live.exp2_cal_max
            || self.draft.exp2_auto_engage != live.exp2_auto_engage;

        self.dirty = false;
        if !pins_changed && !exp1_changed && !exp2_changed {
            return (false, false, false);
        }

        node.global.exp_source = self.draft.exp_source;
        node.global.ext_jack_mode = self.draft.ext_jack_mode;
        node.global.exp_target = self.draft.exp_target;
        node.global.exp1_b_target = self.draft.exp1_b_target;
        node.global.exp_cal_min = self.draft.exp_cal_min;
        node.global.exp_cal_max = self.draft.exp_cal_max;
        node.global.exp2_target = self.draft.exp2_target;
        node.global.exp2_cal_min = self.draft.exp2_cal_min;
        node.global.exp2_cal_max = self.draft.exp2_cal_max;
        node.global.exp_curve = self.draft.exp_curve;
        node.global.exp_invert = self.draft.exp_invert;
        node.global.exp_auto_engage = self.draft.exp_auto_engage;
        node.global.exp2_auto_engage = self.draft.exp2_auto_engage;
        node.global.exp1_toe_thresh = self.draft.exp1_toe_thresh;
        node.global.exp1_toe_cal_raw = self.draft.exp1_toe_cal_raw;

        let mut applied_pedal = false;
        if exp1_changed && node.global.exp_source != 1 {
            node.apply_exp_pedal(0, exp1_pct);
            applied_pedal = true;
        }
        if exp2_changed && node.global.ext_jack_mode == 1 && node.global.exp_source != 0 {
            node.apply_exp_pedal(2, exp2_pct);
            applied_pedal = true;
        }
        (true, pins_changed, applied_pedal)
    }
}

impl Default for ExpMenuDraft {
    fn default() -> Self {
        Self::new()
    }
}

/// Dual-polarity heavy toe-press detector for virtual `EXP 1-A / EXP 1-B` pedal switching.
/// Matches stock GP-150 behavior: pressing firmly past calibrated toe compresses the rubber
/// bumper, overshooting `exp_cal_max`. Debounced for `120 ms` with hysteresis so normal 100%
/// sweeps never false-trigger.
#[derive(Debug, Clone, Copy, Default)]
pub struct ExpToeDetector {
    press_start_ms: Option<u32>,
    latched: bool,
    last_toggle_ms: Option<u32>,
}

impl ExpToeDetector {
    pub const DEBOUNCE_MS: u32 = 35;
    pub const COOLDOWN_MS: u32 = 350;

    pub const fn new() -> Self {
        Self {
            press_start_ms: None,
            latched: false,
            last_toggle_ms: None,
        }
    }

    pub fn reset(&mut self) {
        self.press_start_ms = None;
        self.latched = false;
        self.last_toggle_ms = None;
    }

    /// Feeds a smoothed ADC sample `raw` (`0..=4095`) and returns `true` once on each heavy toe press.
    /// Release hysteresis is strictly positive so relaxing back to resting `100%` unlatches reliably
    /// without ever requiring rocking the pedal back down to `0%`.
    pub fn poll(
        &mut self,
        raw: u16,
        cal_min: u16,
        cal_max: u16,
        toe_cal_raw: u16,
        sensitivity_pct: u8,
        now_ms: u32,
    ) -> bool {
        if sensitivity_pct == 0 {
            self.reset();
            return false;
        }
        let span = cal_max.abs_diff(cal_min) as i32;
        if span < 64 {
            return false;
        }
        let inc = cal_max > cal_min;
        let max_i = cal_max as i32;
        let raw_i = raw as i32;
        let sens = sensitivity_pct.clamp(1, 100) as i32;

        // Distance past calibrated toe position in the toe-ward direction (positive = overshoot).
        let over = if inc { raw_i - max_i } else { max_i - raw_i };
        let mut trigger_over = if toe_cal_raw != 0 {
            let cal_over = if inc {
                toe_cal_raw as i32 - max_i
            } else {
                max_i - toe_cal_raw as i32
            };
            if cal_over > 4 {
                // Higher sensitivity (100) -> 45% of calibrated overshoot; lower (1) -> 95%.
                let scale_pct = 95 - ((sens - 1) * 50) / 99;
                ((cal_over * scale_pct) / 100).max(6)
            } else {
                let margin_pct = 24 - (sens * 20) / 100;
                ((span * margin_pct.max(3)) / 1000).max(8)
            }
        } else {
            // Auto margin: higher sensitivity (100) -> ~0.4% past max; lower (1) -> ~2.4% past max.
            let margin_pct = 24 - (sens * 20) / 100;
            ((span * margin_pct.max(3)) / 1000).max(8)
        };
        // Keep trigger reachable inside the 12-bit ADC rail [5..4090].
        if inc {
            if cal_max >= 4088 {
                let triggered = raw >= 4092;
                let released = raw <= cal_max.saturating_sub(6);
                if self.latched {
                    if released {
                        self.latched = false;
                        self.press_start_ms = None;
                    }
                    return false;
                }
                if triggered {
                    if self
                        .last_toggle_ms
                        .is_some_and(|prev| now_ms.wrapping_sub(prev) < Self::COOLDOWN_MS)
                    {
                        return false;
                    }
                    match self.press_start_ms {
                        None => {
                            self.press_start_ms = Some(now_ms);
                            return false;
                        }
                        Some(t0) if now_ms.wrapping_sub(t0) >= Self::DEBOUNCE_MS => {
                            self.latched = true;
                            self.press_start_ms = None;
                            self.last_toggle_ms = Some(now_ms);
                            return true;
                        }
                        Some(_) => return false,
                    }
                }
                self.press_start_ms = None;
                return false;
            }
            if max_i + trigger_over > 4090 {
                trigger_over = (4090 - max_i).max(4);
            }
        } else if max_i - trigger_over < 5 {
            trigger_over = (max_i - 5).max(4);
        }
        // Strictly positive release hysteresis so resting at 100% (`over ~= 0`) always unlatches.
        let release_over = ((trigger_over * 45) / 100)
            .max(2)
            .min(trigger_over.saturating_sub(2).max(2));

        if self.latched {
            if over <= release_over {
                self.latched = false;
                self.press_start_ms = None;
            }
            return false;
        }
        if over >= trigger_over {
            if self
                .last_toggle_ms
                .is_some_and(|prev| now_ms.wrapping_sub(prev) < Self::COOLDOWN_MS)
            {
                return false;
            }
            match self.press_start_ms {
                None => {
                    self.press_start_ms = Some(now_ms);
                    false
                }
                Some(t0) if now_ms.wrapping_sub(t0) >= Self::DEBOUNCE_MS => {
                    self.latched = true;
                    self.press_start_ms = None;
                    self.last_toggle_ms = Some(now_ms);
                    true
                }
                Some(_) => false,
            }
        } else {
            self.press_start_ms = None;
            false
        }
    }
}

fn emit_htfw_ack<F>(seq: u8, ok: bool, emit_sysex: &mut F)
where
    F: FnMut(&[u8]),
{
    let mut raw = [0u8, 0x13, seq, 0x01, if ok { 0 } else { 1 }];
    raw[0] = crc8(&raw);
    let mut syx = [0u8; 12];
    syx[0] = 0xF0;
    for (i, &b) in raw.iter().enumerate() {
        syx[1 + i * 2] = b >> 4;
        syx[2 + i * 2] = b & 0x0F;
    }
    syx[11] = 0xF7;
    emit_sysex(&syx);
}

fn emit_ack<F>(tag: u8, ok: bool, emit_sysex: &mut F)
where
    F: FnMut(&[u8]),
{
    let mut syx = [0xF0, 0x7F, 0, 0, 0, 0, if ok { 0 } else { 1 }, tag & 0x7F, 0, 0xF7];
    syx[2] = crc8(&syx[3..9]) & 0x7F;
    emit_sysex(&syx);
}

#[cfg(test)]
mod auto_save_tests {
    use super::*;

    #[test]
    fn global_settings_auto_save_preset_roundtrip_and_default_off() {
        let mut g = GlobalSettings::defaults();
        assert!(!g.auto_save_preset);
        let mut wire = [0u8; GlobalSettings::WIRE_LEN];
        g.encode(&mut wire);
        assert_eq!(wire[61], 0);
        assert_eq!(GlobalSettings::decode(&wire), Some(g));

        g.auto_save_preset = true;
        g.encode(&mut wire);
        assert_eq!(wire[61], 1);
        assert_eq!(GlobalSettings::decode(&wire), Some(g));
    }

    #[test]
    fn exp_pedal_motion_does_not_mark_preset_dirty() {
        let mut node = FwNode::new();
        node.init_defaults();
        node.load_bank_slot(1);
        assert!(!node.preset_dirty());
        let before = node.active_preset;
        for pct in [0u8, 25, 50, 75, 100] {
            node.apply_exp_pedal(0, pct);
            node.apply_exp_pedal(2, pct);
        }
        assert!(!node.preset_dirty());
        // A genuine edit still marks dirty, and pedal motion afterwards keeps it dirty.
        node.set_slot_param(4, 0, 91.5);
        assert!(node.preset_dirty());
        node.apply_exp_pedal(0, 40);
        assert!(node.preset_dirty());
        let _ = before;
    }

    #[test]
    fn switching_preset_discards_when_auto_save_off_and_preserves_when_on() {
        let mut node = FwNode::new();
        node.init_defaults();
        node.load_bank_slot(1);
        let orig_p0 = node.dsp.slots[4].params[0];

        // Default auto_save_preset == false: edits stay dirty in RAM and are discarded on switch
        assert!(!node.global.auto_save_preset);
        node.set_slot_param(4, 0, 91.5);
        node.save_active_to_bank_if_auto();
        assert!(node.preset_dirty());
        node.switch_preset(2);
        node.switch_preset(1);
        assert!((node.dsp.slots[4].params[0] - orig_p0).abs() < 1e-4);

        // When auto_save_preset == true: edits persist across preset switches
        node.global.auto_save_preset = true;
        node.set_slot_param(4, 0, 88.0);
        assert!(node.preset_dirty());
        node.switch_preset(2);
        node.switch_preset(1);
        assert!((node.dsp.slots[4].params[0] - 88.0).abs() < 1e-4);
    }
}
