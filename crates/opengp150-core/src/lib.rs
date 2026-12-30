// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-Core — Shared clean-room no_std firmware, DataXfer, and guitar DSP engine.

#![no_std]

#[cfg(not(target_os = "none"))]
extern crate alloc;

pub mod acoustic_sim;
pub mod bt_proto;
pub mod cab_sim;
pub mod dataxfer;
pub mod drum_kit_data;
pub mod drums;
pub mod dsp;
pub mod ext_host;
pub mod fcb;
pub mod fs_ctrl;
pub mod fw_node;
pub mod lcd_fonts;
pub mod lcd_ui;
pub mod looper;
pub mod micro_doubler;
pub mod midi;
pub mod nam;
#[cfg(not(target_os = "none"))]
pub mod ogp_bundle;
pub mod pmu;
pub mod setlist;
pub mod simd_arm;
pub mod spillover;
pub mod uac2;
pub mod user_fx;
pub mod whitebox;

pub use setlist::{
    FLASH_SETLIST_BASE, FLASH_SETLIST_SECTOR_STRIDE, SETLIST_COUNT, SETLIST_MAX_SONGS, Setlist,
    SetlistBank, SongEntry, setlist_flash_addr,
};
pub use user_fx::{
    FLASH_USER_FX_BASE, FLASH_USER_FX_SLOT_STRIDE, OGFX_ABI_VERSION, OGFX_FLAG_NATIVE_ARM,
    OGFX_FLAG_STEREO, OGFX_MAGIC, OGFX_STATUS_FLAG_FAULTED, USER_FX_CAT_AMP, USER_FX_CAT_CAB,
    USER_FX_CAT_DLY, USER_FX_CAT_DST, USER_FX_CAT_EQ, USER_FX_CAT_MOD, USER_FX_CAT_NR,
    USER_FX_CAT_OTHER, USER_FX_CAT_PRE, USER_FX_CAT_RVB, USER_FX_CAT_VOL, USER_FX_CAT_WAH,
    USER_FX_HEADER_LEN, USER_FX_MAX_BYTES, USER_FX_MAX_CODE_LEN, USER_FX_MAX_PARAMS,
    USER_FX_MAX_STATE_BYTES, USER_FX_SLOTS, USER_FX_VALID_CATS, UserFxBank, UserFxHeader,
    UserFxParamDesc, UserFxSlotSummary, is_user_fx_id, user_fx_cat_chain_index,
    user_fx_cat_from_str, user_fx_cat_normalize, user_fx_cat_short_name, user_fx_effect_id,
    user_fx_slot_flash_addr, user_fx_slot_from_id,
};

pub use bt_proto::{
    BULK_ASSET_MAX_LEN, BULK_OP_ABORT, BULK_OP_CHUNK, BULK_OP_COMMIT, BULK_OP_REBOOT,
    BULK_OP_START, BULK_OP_STATUS, BULK_OTA_MAX_LEN, BulkError, BulkState, BulkStatus, BulkTarget,
    BulkTransferEngine, crc32_ieee, validate_ota_app_image,
};
pub use cab_sim::{CabMicModel, CabRoomType, WhiteboxCabId};

pub const DEVICE_ID_GP150: u16 = 0x1500;
pub const PRESET_LEN: usize = 0x468; // 1128 bytes
pub const BLOCK_COUNT: usize = 12;
pub const CATEGORY_COUNT: usize = 14;
pub const CAT_EQ: usize = 7;
pub const CAT_AMP_MIX: usize = 12;
pub const CAT_USB_FX_LOOP: usize = 13;
pub const USB_MODE_FX_LOOP: u8 = 3;
/// TRRS headset mic route: Phone / Camera stock default (USB Ch 1–2 & Ch 5–6; in FX Loop, Ch 5–6 only; no live DAC monitor).
pub const TRRS_MIC_ROUTE_PHONE_CAM: u8 = 0;
/// TRRS headset mic route: Monitor Live (DAC Main/Phones + USB Ch 1–2 & Ch 5–6; in FX Loop, DAC + Ch 5–6 without polluting loop send).
pub const TRRS_MIC_ROUTE_MONITOR_LIVE: u8 = 1;
/// TRRS headset mic route: USB Ch 3–4 Only (isolated onto USB Capture Ch 3–4; zero live feedback or Ch 1–2 / Ch 5–6 bleed).
pub const TRRS_MIC_ROUTE_USB_34: u8 = 2;
/// Footswitch / Scene RGB LED color IDs (`0..=7`, packed into 4-bit nibbles & `StompAssign.led_color`).
pub const FS_LED_AUTO: u8 = 0;
pub const FS_LED_RED: u8 = 1;
pub const FS_LED_GREEN: u8 = 2;
pub const FS_LED_AMBER: u8 = 3;
pub const FS_LED_BLUE: u8 = 4;
pub const FS_LED_MAGENTA: u8 = 5;
pub const FS_LED_CYAN: u8 = 6;
pub const FS_LED_WHITE: u8 = 7;
pub const FS_LED_MAX: u8 = FS_LED_WHITE;

/// Startup LCD screen: Original 2x6 chain view (legacy ID `0` kept for compatibility).
pub const STARTUP_VIEW_RIG_VIEW: u8 = 0;
/// Startup LCD screen: Simplified / Full-Screen Stomp Deck view (default for fresh setups).
pub const STARTUP_VIEW_SIMPLIFIED: u8 = 1;
/// Startup LCD screen: User-customized layout (`CustomLcdLayout`).
pub const STARTUP_VIEW_CUSTOM: u8 = 2;

/// Canonical UI display order for startup view selectors: `Simplified -> Original -> Custom`.
pub const VIEW_MODE_CYCLE_ORDER: [u8; 3] = [
    STARTUP_VIEW_SIMPLIFIED,
    STARTUP_VIEW_RIG_VIEW,
    STARTUP_VIEW_CUSTOM,
];

/// Advances `startup_view` along `Simplified -> Original -> Custom -> Simplified`.
#[inline]
pub const fn next_startup_view(cur: u8) -> u8 {
    match cur {
        STARTUP_VIEW_SIMPLIFIED => STARTUP_VIEW_RIG_VIEW,
        STARTUP_VIEW_RIG_VIEW => STARTUP_VIEW_CUSTOM,
        _ => STARTUP_VIEW_SIMPLIFIED,
    }
}

/// Human-readable name for `startup_view` (`0=Original`, `1=Simplified`, `2=Custom`).
#[inline]
pub const fn startup_view_label(v: u8) -> &'static str {
    match v {
        STARTUP_VIEW_SIMPLIFIED => "Simplified",
        STARTUP_VIEW_CUSTOM => "Custom",
        _ => "Original",
    }
}

/// `GlobalSettings.fs_ab_hold_mode`: `FS A+B` hold toggles Looper directly from any mode.
pub const FS_AB_HOLD_DIRECT_LOOPER: u8 = 0;
/// `GlobalSettings.fs_ab_hold_mode`: `FS A+B` hold cycles `Stomp -> Scene -> Preset -> Looper -> Stomp`.
pub const FS_AB_HOLD_CYCLE_MODES: u8 = 1;

/// `GlobalSettings.enabled_fs_modes`: default 5-bit mask enabling all modes (`Preset..=Setlist`).
pub const DEFAULT_ENABLED_FS_MODES: u8 = 0x1F;
/// `GlobalSettings.hybrid_layout`: Classic (`Tap A=Preset+, Tap B=Scene+, Hold A=TapTempo, Hold B=Mode`).
pub const HYBRID_LAYOUT_CLASSIC: u8 = 0;
/// `GlobalSettings.hybrid_layout`: Preset-First (`Tap A=Preset+, Hold A=Preset-, Tap B=Stomp/Scene, Hold B=TapTempo`).
pub const HYBRID_LAYOUT_PRESET_FIRST: u8 = 1;
/// `GlobalSettings.hybrid_layout`: Scene+Preset (`Tap A=Scene-, Tap B=Scene+, Hold A=Preset-, Hold B=Preset+`).
pub const HYBRID_LAYOUT_SCENE_PRESET: u8 = 2;

/// `GlobalSettings.adc_input_mode`: Dual-gain auto crossfade (`Right +20 dB` -> `Left 0 dB`).
pub const ADC_INPUT_MODE_DUAL_AUTO: u8 = 0;
/// `GlobalSettings.adc_input_mode`: Left ADC channel only (`0 dB` high headroom).
pub const ADC_INPUT_MODE_LEFT_0DB: u8 = 1;
/// `GlobalSettings.adc_input_mode`: Right ADC channel only (`+20 dB` compensated by `1 / 10.01`).
pub const ADC_INPUT_MODE_RIGHT_20DB: u8 = 2;

/// `CAT_USB_FX_LOOP` parameter indices and gain range (`dB`, default `0.0 dB`).
pub const USB_FX_SEND_PARAM_IDX: usize = 0;
pub const USB_FX_RETURN_PARAM_IDX: usize = 1;
pub const USB_FX_LEVEL_MIN_DB: f32 = -30.0;
pub const USB_FX_LEVEL_MAX_DB: f32 = 12.0;

/// Number of built-in Quick Knob targets (`0..=19`).
pub const QUICK_KNOB_TARGET_COUNT: usize = 20;
/// First direct `(slot, param_idx)` Quick Knob ID (`20 + slot * 18 + param_idx`).
pub const QK_DIRECT_BASE: u8 = 20;
/// Last valid direct `(slot, param_idx)` Quick Knob ID (`20 + 12 * 18 - 1 = 235`).
pub const QK_DIRECT_MAX: u8 = 235;

/// Encodes a specific chain `(slot 0..12, param_idx 0..18)` as a direct Quick Knob ID (`20..=235`).
#[inline]
pub const fn qk_encode_slot_param(slot: usize, param_idx: usize) -> u8 {
    let s = if slot >= BLOCK_COUNT { BLOCK_COUNT - 1 } else { slot };
    let p = if param_idx >= MAX_SLOT_PARAMS { MAX_SLOT_PARAMS - 1 } else { param_idx };
    QK_DIRECT_BASE + (s * MAX_SLOT_PARAMS + p) as u8
}

/// Decodes a direct Quick Knob ID (`20..=235`) into `Some((slot, param_idx))`, or `None` for built-ins/invalid.
#[inline]
pub const fn qk_decode_slot_param(id: u8) -> Option<(usize, usize)> {
    if id < QK_DIRECT_BASE || id > QK_DIRECT_MAX {
        return None;
    }
    let rel = (id - QK_DIRECT_BASE) as usize;
    Some((rel / MAX_SLOT_PARAMS, rel % MAX_SLOT_PARAMS))
}

/// Returns `true` for any valid Quick Knob ID (`0..=235`).
#[inline]
pub const fn qk_is_valid(id: u8) -> bool {
    id <= QK_DIRECT_MAX
}
pub const QK_PVOL: u8 = 0;
pub const QK_BPM: u8 = 1;
pub const QK_GAIN: u8 = 2;
pub const QK_INPUT_DB: u8 = 3;
pub const QK_AMP_VOL: u8 = 4;
pub const QK_AMP_BASS: u8 = 5;
pub const QK_AMP_MID: u8 = 6;
pub const QK_AMP_TREBLE: u8 = 7;
pub const QK_CAB_VOL: u8 = 8;
pub const QK_DLY_MIX: u8 = 9;
pub const QK_DLY_TIME: u8 = 10;
pub const QK_RVB_MIX: u8 = 11;
pub const QK_MOD_MIX: u8 = 12;
pub const QK_NR_THRESH: u8 = 13;
pub const QK_BLOCK_P1: u8 = 14;
pub const QK_BLOCK_P2: u8 = 15;
pub const QK_BLOCK_P3: u8 = 16;
pub const QK_BLOCK_P4: u8 = 17;
pub const QK_BLOCK_P5: u8 = 18;
pub const QK_BLOCK_P6: u8 = 19;

pub const DEFAULT_FSSD_QUICK_KNOBS: [u8; 3] = [QK_PVOL, QK_BPM, QK_GAIN];
pub const DEFAULT_HOME_QUICK_KNOBS: [u8; 3] = [QK_BLOCK_P1, QK_BLOCK_P2, QK_BLOCK_P3];

/// Fixed 8-byte ASCII labels for the GP-150 LCD quick-knob picker & bar dock (`0..20`).
pub const QUICK_KNOB_SHORT_LABELS: [&[u8; 8]; QUICK_KNOB_TARGET_COUNT] = [
    b"P-VOL   ",
    b"BPM     ",
    b"Gain    ",
    b"In dB   ",
    b"Amp Vol ",
    b"Bass    ",
    b"Mid     ",
    b"Treble  ",
    b"Cab Vol ",
    b"Dly Mix ",
    b"DlyTime ",
    b"Rvb Mix ",
    b"Mod Mix ",
    b"NR Thr  ",
    b"Blk P1  ",
    b"Blk P2  ",
    b"Blk P3  ",
    b"Blk P4  ",
    b"Blk P5  ",
    b"Blk P6  ",
];

/// Clean trademark-free display names for Desktop and Android Suites (`0..20`).
pub const QUICK_KNOB_NAMES: [&str; QUICK_KNOB_TARGET_COUNT] = [
    "Preset Vol",
    "Global BPM",
    "Amp/Drive Gain",
    "Input Trim (dB)",
    "Amp Volume",
    "Amp Bass",
    "Amp Mid",
    "Amp Treble",
    "Cab Level",
    "Delay Mix",
    "Delay Time",
    "Reverb Mix",
    "Mod Mix",
    "Gate Thresh",
    "Block Param 1",
    "Block Param 2",
    "Block Param 3",
    "Block Param 4",
    "Block Param 5",
    "Block Param 6",
];
pub const MAX_SLOT_PARAMS: usize = 18;
pub const MODEL_SELECT_PARAM_IDX: usize = 18;
pub const PRESET_EXT_PARAMS_OFFSET: usize = 0x3B4;
pub const SAMPLE_RATE: u32 = 48_000;
pub const AUDIO_BLOCK_SAMPLES: usize = 64;
pub const PRESET_SLOT_MIN: u16 = 1;
pub const PRESET_SLOT_MAX: u16 = 99;
pub const PRESET_SLOT_COUNT: usize = 99;
pub const PRESET_SCHEMA_OFFSET: usize = 0x3C;
pub const PRESET_BPM_OFFSET: usize = 0x3E;
pub const PRESET_SCHEMA_V2: u16 = 0x0002;
pub const PRESET_SCHEMA_V3: u16 = 0x0003;
pub const PRESET_SCHEMA_V4: u16 = 0x0004;
pub const PRESET_SCHEMA_V5: u16 = 0x0005;
pub const PRESET_SCHEMA_V6: u16 = 0x0006;
pub const PRESET_SCHEMA_V7: u16 = 0x0007;
pub const PRESET_SCHEMA_V8: u16 = 0x0008;
pub const PRESET_SCHEMA_V9: u16 = 0x0009;

/// Byte offset inside a `PRESET_LEN` (1128 B) binary preset for `slot` (`0..12`), `param_idx` (`0..18`).
#[inline]
pub const fn preset_param_offset(slot: usize, param_idx: usize) -> usize {
    if param_idx < 15 {
        0x84 + slot * 0x44 + 8 + param_idx * 4
    } else {
        PRESET_EXT_PARAMS_OFFSET + slot * 12 + (param_idx - 15) * 4
    }
}

/// Clamps any preset slot index strictly into `1..=99` (`P000` is permanently removed).
#[inline]
pub const fn normalize_preset_slot(slot: u16) -> u16 {
    if slot < PRESET_SLOT_MIN {
        PRESET_SLOT_MIN
    } else if slot > PRESET_SLOT_MAX {
        PRESET_SLOT_MAX
    } else {
        slot
    }
}

// Standard GP-150 USB-MIDI SysEx command codes.
pub const CMD_PRESET_READ: u32 = 0x33011;
pub const CMD_PRESET_SAVE: u32 = 0x11020;
pub const CMD_PRESET_RENAME: u32 = 0x33021;
pub const CMD_FX_POWER: u32 = 0x33031;
pub const CMD_FX_SELECT: u32 = 0x33032;
pub const CMD_FX_PARAM: u32 = 0x33033;
pub const CMD_CHAIN_ORDER: u32 = 0x33034;
/// GP-150 Mode 2 USB-MIDI host-reply enable / session handshake command.
pub const CMD_SESSION_OPEN: u32 = 0x11070;
/// Stock GP-150 Suite device info query (`sub=0x01, cmd=0x11080`) sent immediately after `CMD_SESSION_OPEN`.
pub const CMD_DEVICE_INFO: u32 = 0x011080;

pub const CMD_SLOTS_CAB: u32 = 0x11042;
pub const CMD_SLOTS_NAM: u32 = 0x11052;
pub const CMD_SLOTS_ALT: u32 = 0x11092;

pub const CMD_UPLOAD_CAB: u32 = 0x11040;
pub const CMD_UPLOAD_NAM: u32 = 0x11050;
pub const CMD_UPLOAD_ALT: u32 = 0x11090;

pub const CMD_FW_UPDATE_START: u32 = 0x11060;
pub const CMD_FW_UPDATE_REGION: u32 = 0x11061;
pub const CMD_FW_UPDATE_END: u32 = 0x1106E;
/// Stock GP-150 Suite GP-150 firmware update handshake (`sub=0x02, cmd=0x70`, `HTFirmwareHead` payload).
pub const CMD_SUITE_FW_HEAD: u32 = 0x00070;

// OpenGP150 custom open-source firmware SysEx extensions.
pub const CMD_CUSTOM_LCD_LAYOUT: u32 = 0x330E0;
pub const CMD_CUSTOM_SCENE_SYNC: u32 = 0x330E1;
pub const CMD_CUSTOM_USER_FX: u32 = 0x330E2;
pub const CMD_CUSTOM_SETLIST: u32 = 0x330E3;
pub const CMD_CUSTOM_LOOPER: u32 = 0x330E4;
pub const CMD_CUSTOM_SCENES: u32 = 0x330E5;
pub const CMD_CUSTOM_BULK_XFER: u32 = 0x330E6;
pub const CMD_CUSTOM_PRESET_NAMES: u32 = 0x330E7;
pub const CMD_CUSTOM_MIDI_STOMP: u32 = 0x330E8;
pub const CMD_CUSTOM_MIDI_CC_MAP: u32 = 0x330E9;
pub const CMD_CUSTOM_SLOT_NAMES: u32 = 0x330EA;
pub const CMD_CUSTOM_EXT_DIAG: u32 = 0x330EB;
pub const CMD_CUSTOM_NAM_DIAG: u32 = 0x330EC;
pub const CMD_CUSTOM_BT_DIAG: u32 = 0x330ED;
pub const CMD_CUSTOM_AUDIO_DIAG: u32 = 0x330EE;
pub const CMD_CUSTOM_MIDI_DIAG: u32 = 0x330EF;
pub const CMD_CUSTOM_INFO: u32 = 0x330F0;
pub const CMD_CUSTOM_TELEMETRY: u32 = 0x330F1;
pub const CMD_CUSTOM_DSP_TEST: u32 = 0x330F2;
pub const CMD_CUSTOM_GLOBAL: u32 = 0x330F3;
pub const CMD_CUSTOM_TUNER: u32 = 0x330F4;
pub const CMD_CUSTOM_DRUM: u32 = 0x330F5;
pub const CMD_CUSTOM_CTRL_MAP: u32 = 0x330F6;
pub const CMD_CUSTOM_FACTORY_RESET: u32 = 0x330F7;
pub const CMD_CUSTOM_FW_STATUS: u32 = 0x330F8;
pub const CMD_CUSTOM_AUDIO_CFG: u32 = 0x330F9;
pub const CMD_CUSTOM_WHITEBOX: u32 = 0x330FA;
pub const CMD_CUSTOM_SLOT_ROUTES: u32 = 0x330FB;
pub const CMD_CUSTOM_FL_INSPECT: u32 = 0x330FC;
pub const CMD_CUSTOM_FL_CLEAR_SR: u32 = 0x330FD;
pub const CMD_CUSTOM_FL_TEST_SECTOR: u32 = 0x330FE;
pub const CMD_CUSTOM_FL_REBOOT_BL: u32 = 0x330FF;

/// CRC-8 (polynomial 0x31, init 0x00, non-reflected).
pub fn crc8(data: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &b in data {
        crc ^= b;
        for _ in 0..8 {
            crc = if (crc & 0x80) != 0 {
                (crc << 1) ^ 0x31
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// Custom firmware identity reply returned by `CMD_CUSTOM_INFO` (0x330F0).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomFwInfo {
    pub version: [u8; 3],
    pub capabilities: u8,
    pub sample_rate: u32,
    pub block_samples: u16,
    pub banner: [u8; 16],
    pub arch: [u8; 16],
    /// Full SemVer string (e.g., `"0.5.2-hotfix.1"`), NUL-padded UTF-8. Zeroed on legacy 44-byte replies.
    pub version_str: [u8; 20],
    /// Monotonic compile-time build identifier (`0` on legacy 44/64-byte replies).
    pub build_id: u32,
    /// Short 8-char ASCII git commit SHA (zeroed on legacy 44/64-byte replies).
    pub git_hash: [u8; 8],
}

const fn parse_pkg_ver_u8(s: &str) -> u8 {
    let bytes = s.as_bytes();
    let mut val = 0u16;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b >= b'0' && b <= b'9' {
            val = val * 10 + (b - b'0') as u16;
        }
        i += 1;
    }
    if val > 255 { 255 } else { val as u8 }
}

const fn pkg_pre_suffix(pre: &str) -> u8 {
    let b = pre.as_bytes();
    if b.is_empty() { b' ' } else { b[0] }
}

const fn parse_u32_env(s: &str) -> u32 {
    let bytes = s.as_bytes();
    let mut val = 0u32;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b >= b'0' && b <= b'9' {
            val = val.wrapping_mul(10).wrapping_add((b - b'0') as u32);
        }
        i += 1;
    }
    val
}

const fn hash_bytes_8(s: &str) -> [u8; 8] {
    let b = s.as_bytes();
    let mut out = [0u8; 8];
    let mut i = 0;
    while i < 8 && i < b.len() {
        out[i] = b[i];
        i += 1;
    }
    out
}

const fn ver_bytes_24(s: &str) -> [u8; 24] {
    let b = s.as_bytes();
    let mut out = [0u8; 24];
    let mut i = 0;
    while i < 24 && i < b.len() {
        out[i] = b[i];
        i += 1;
    }
    out
}

pub const fn crc32_ieee_const(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    let mut i = 0;
    while i < data.len() {
        crc ^= data[i] as u32;
        let mut bit = 0;
        while bit < 8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
            bit += 1;
        }
        i += 1;
    }
    !crc
}

/// Wire/HTFW numeric `[major, minor, patch]` automatically synced to Cargo package version.
pub const FW_VERSION: [u8; 3] = [
    parse_pkg_ver_u8(env!("CARGO_PKG_VERSION_MAJOR")),
    parse_pkg_ver_u8(env!("CARGO_PKG_VERSION_MINOR")),
    parse_pkg_ver_u8(env!("CARGO_PKG_VERSION_PATCH")),
];
const FW_VER_BYTES_VAL: [u8; 7] = [
    b'v',
    b'0' + (FW_VERSION[0] % 10),
    b'.',
    b'0' + (FW_VERSION[1] % 10),
    b'.',
    b'0' + (FW_VERSION[2] % 10),
    pkg_pre_suffix(env!("CARGO_PKG_VERSION_PRE")),
];
pub const FW_VERSION_BYTES: &[u8; 7] = &FW_VER_BYTES_VAL;
pub const FW_BUILD_ID: u32 = parse_u32_env(env!("OPENGP150_RESOLVED_BUILD_ID"));
pub const FW_GIT_HASH: &str = env!("OPENGP150_RESOLVED_GIT_HASH");
pub const FW_FULL_VERSION_STR: &str = env!("OPENGP150_RESOLVED_FULL_VERSION");
pub const FW_VERSION_STR: &str = FW_FULL_VERSION_STR;

/// Bootloader-transparent 48-byte `OGPB` build identity block embedded in firmware `.rodata`.
pub const OGPB_BLOCK_LEN: usize = 48;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FwBuildIdentity {
    pub build_id: u32,
    pub git_hash: [u8; 8],
    pub version_str: [u8; 24],
}

impl FwBuildIdentity {
    pub const fn current_block() -> [u8; OGPB_BLOCK_LEN] {
        let mut out = [0u8; OGPB_BLOCK_LEN];
        out[0] = b'O';
        out[1] = b'G';
        out[2] = b'P';
        out[3] = b'B';
        out[4] = 1; // format v1
        out[5] = 0;
        out[6] = 0;
        out[7] = 0;
        let bid = FW_BUILD_ID.to_le_bytes();
        out[8] = bid[0];
        out[9] = bid[1];
        out[10] = bid[2];
        out[11] = bid[3];
        let gh = hash_bytes_8(FW_GIT_HASH);
        let mut i = 0;
        while i < 8 {
            out[12 + i] = gh[i];
            i += 1;
        }
        let vs = ver_bytes_24(FW_FULL_VERSION_STR);
        let mut j = 0;
        while j < 24 {
            out[20 + j] = vs[j];
            j += 1;
        }
        let mut prefix = [0u8; 44];
        let mut k = 0;
        while k < 44 {
            prefix[k] = out[k];
            k += 1;
        }
        let crc = crc32_ieee_const(&prefix).to_le_bytes();
        out[44] = crc[0];
        out[45] = crc[1];
        out[46] = crc[2];
        out[47] = crc[3];
        out
    }

    pub fn scan_in_bytes(data: &[u8]) -> Option<Self> {
        if data.len() < OGPB_BLOCK_LEN {
            return None;
        }
        let limit = data.len() - OGPB_BLOCK_LEN;
        let mut i = 0;
        while i <= limit {
            if &data[i..i + 4] == b"OGPB" {
                let fmt = u16::from_le_bytes([data[i + 4], data[i + 5]]);
                if fmt == 1 {
                    let expected_crc = u32::from_le_bytes([
                        data[i + 44],
                        data[i + 45],
                        data[i + 46],
                        data[i + 47],
                    ]);
                    let actual_crc = crc32_ieee_const(&data[i..i + 44]);
                    if actual_crc == expected_crc {
                        let build_id = u32::from_le_bytes([
                            data[i + 8],
                            data[i + 9],
                            data[i + 10],
                            data[i + 11],
                        ]);
                        let mut git_hash = [0u8; 8];
                        git_hash.copy_from_slice(&data[i + 12..i + 20]);
                        let mut version_str = [0u8; 24];
                        version_str.copy_from_slice(&data[i + 20..i + 44]);
                        return Some(Self {
                            build_id,
                            git_hash,
                            version_str,
                        });
                    }
                }
            }
            i += 1;
        }
        None
    }

    pub fn git_hash_opt(&self) -> Option<&str> {
        let end = self.git_hash.iter().position(|&b| b == 0).unwrap_or(self.git_hash.len());
        let s = core::str::from_utf8(&self.git_hash[..end]).ok()?.trim();
        if s.is_empty() { None } else { Some(s) }
    }

    pub fn version_str_opt(&self) -> Option<&str> {
        let end = self.version_str.iter().position(|&b| b == 0).unwrap_or(self.version_str.len());
        let s = core::str::from_utf8(&self.version_str[..end]).ok()?.trim();
        if s.is_empty() { None } else { Some(s) }
    }
}

impl CustomFwInfo {
    pub const LEGACY_WIRE_LEN: usize = 44;
    pub const V2_WIRE_LEN: usize = 64;
    pub const WIRE_LEN: usize = 76;
    pub const USB_FX_LOOP: u8 = 1 << 1;

    pub fn open_default() -> Self {
        let mut banner = [0u8; 16];
        let b = b"OpenGP150-FW";
        banner[..b.len()].copy_from_slice(b);

        let mut arch = [0u8; 16];
        let a = b"i.MX-RT10xx M7F";
        arch[..a.len()].copy_from_slice(a);

        let mut version_str = [0u8; 20];
        let vbytes = FW_VERSION_STR.as_bytes();
        let vlen = vbytes.len().min(version_str.len());
        version_str[..vlen].copy_from_slice(&vbytes[..vlen]);

        Self {
            version: FW_VERSION,
            capabilities: 1, // clean-room custom firmware
            sample_rate: SAMPLE_RATE,
            block_samples: AUDIO_BLOCK_SAMPLES as u16,
            banner,
            arch,
            version_str,
            build_id: FW_BUILD_ID,
            git_hash: hash_bytes_8(FW_GIT_HASH),
        }
    }

    pub fn version_str_opt(&self) -> Option<&str> {
        let end = self
            .version_str
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(self.version_str.len());
        let s = core::str::from_utf8(&self.version_str[..end]).ok()?.trim();
        if s.is_empty() { None } else { Some(s) }
    }

    pub fn git_hash_opt(&self) -> Option<&str> {
        let end = self
            .git_hash
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(self.git_hash.len());
        let s = core::str::from_utf8(&self.git_hash[..end]).ok()?.trim();
        if s.is_empty() { None } else { Some(s) }
    }

    pub fn encode(&self, out: &mut [u8; Self::WIRE_LEN]) {
        out.fill(0);
        out[0..4].copy_from_slice(b"OGPF");
        out[4..7].copy_from_slice(&self.version);
        out[7] = self.capabilities;
        out[8..12].copy_from_slice(&self.sample_rate.to_le_bytes());
        out[12..14].copy_from_slice(&self.block_samples.to_le_bytes());
        out[14..30].copy_from_slice(&self.banner);
        out[30..44].copy_from_slice(&self.arch[..14]);
        out[44..64].copy_from_slice(&self.version_str);
        out[64..68].copy_from_slice(&self.build_id.to_le_bytes());
        out[68..76].copy_from_slice(&self.git_hash);
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < Self::LEGACY_WIRE_LEN || &bytes[0..4] != b"OGPF" {
            return None;
        }
        let mut banner = [0u8; 16];
        banner.copy_from_slice(&bytes[14..30]);
        let mut arch = [0u8; 16];
        arch[..14].copy_from_slice(&bytes[30..44]);
        let mut version_str = [0u8; 20];
        if bytes.len() >= Self::V2_WIRE_LEN {
            version_str.copy_from_slice(&bytes[44..64]);
        }
        let (build_id, git_hash) = if bytes.len() >= Self::WIRE_LEN {
            let mut gh = [0u8; 8];
            gh.copy_from_slice(&bytes[68..76]);
            (
                u32::from_le_bytes([bytes[64], bytes[65], bytes[66], bytes[67]]),
                gh,
            )
        } else {
            (0, [0u8; 8])
        };
        Some(Self {
            version: [bytes[4], bytes[5], bytes[6]],
            capabilities: bytes[7],
            sample_rate: u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
            block_samples: u16::from_le_bytes([bytes[12], bytes[13]]),
            banner,
            arch,
            version_str,
            build_id,
            git_hash,
        })
    }
}

/// Live custom firmware & CPU/DSP link telemetry returned by `CMD_CUSTOM_TELEMETRY` (0x330F1).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CustomTelemetry {
    pub sai_blocks: u32,
    pub spi_tx_frames: u32,
    pub spi_rx_frames: u32,
    pub midi_rx_packets: u32,
    pub midi_tx_packets: u32,
    pub active_slot: u16,
    pub active_blocks_mask: u16,
    pub global_bypass: bool,
    pub sample_rate_44k: bool,
    pub whitebox_active: bool,
    pub nam_active: bool,
    pub ir_taps: u16,
    pub dsp_load_pct: f32,
    pub input_peak: f32,
    pub output_peak: f32,
    pub battery_pct: u8,
    pub battery_charging: bool,
    /// Active dynamics Gain Reduction in dB (`-30.0..=0.0`, `0.0` when GR meter inactive).
    pub gr_db: f32,
    /// True when the active preset has unsaved edits compared to the stored bank slot.
    pub preset_dirty: bool,
    /// True when the output recently hit clip (auto-cleared, never permanently latched).
    pub output_clip: bool,
    /// True when virtual expression pedal `EXP 1-B` is engaged via heavy toe-press.
    pub exp1_b_active: bool,
    /// Active scene index (`0..=3`: `S1..S4`; `0` on legacy `< 39`-byte firmware replies).
    pub active_scene: u8,
    /// True when `active_scene` was populated by firmware (`bytes[39] & 0x01 != 0`).
    pub scene_valid: bool,
    /// Post-gain `USB FX Loop` Send peak (`0.0..=4.0` linear).
    pub usb_loop_send_peak: f32,
    /// Post-gain `USB FX Loop` Return peak (`0.0..=4.0` linear).
    pub usb_loop_return_peak: f32,
    /// True while `USB FX Loop` Send peak-hold `CLIP` (`>= -0.5 dBFS`) is latched.
    pub usb_loop_send_clip: bool,
    /// True while `USB FX Loop` Return peak-hold `CLIP` (`>= -0.5 dBFS`) is latched.
    pub usb_loop_return_clip: bool,
}

impl CustomTelemetry {
    pub const WIRE_LEN: usize = 44;

    pub fn encode(&self, out: &mut [u8; Self::WIRE_LEN]) {
        out[0..4].copy_from_slice(&self.sai_blocks.to_le_bytes());
        out[4..8].copy_from_slice(&self.spi_tx_frames.to_le_bytes());
        out[8..12].copy_from_slice(&self.spi_rx_frames.to_le_bytes());
        out[12..16].copy_from_slice(&self.midi_rx_packets.to_le_bytes());
        out[16..20].copy_from_slice(&self.midi_tx_packets.to_le_bytes());
        out[20..22].copy_from_slice(&self.active_slot.to_le_bytes());
        out[22..24].copy_from_slice(&self.active_blocks_mask.to_le_bytes());
        out[24] = u8::from(self.global_bypass)
            | (u8::from(self.sample_rate_44k) << 1)
            | (u8::from(self.whitebox_active) << 2)
            | (u8::from(self.battery_charging) << 3)
            | (u8::from(self.preset_dirty) << 4)
            | (u8::from(self.output_clip) << 5)
            | (u8::from(self.exp1_b_active) << 6);
        out[25] = u8::from(self.nam_active);
        out[26] = (self.ir_taps / 16).min(255) as u8;
        out[27] = (self.dsp_load_pct.clamp(0.0, 100.0) * 2.0) as u8;
        let in_pk = if self.input_peak.is_finite() { self.input_peak.clamp(0.0, 4.0) } else { 0.0 };
        let out_pk = if self.output_peak.is_finite() { self.output_peak.clamp(0.0, 4.0) } else { 0.0 };
        out[28..32].copy_from_slice(&in_pk.to_le_bytes());
        out[32..36].copy_from_slice(&out_pk.to_le_bytes());
        out[36] = self.battery_pct;
        let gr_mag = if self.gr_db.is_finite() { (-self.gr_db).clamp(0.0, 30.0) } else { 0.0 };
        out[37] = ((gr_mag * 8.0) + 0.5).min(240.0) as u8;
        out[38] = self.active_scene.min((SCENE_COUNT - 1) as u8);
        out[39] = u8::from(self.scene_valid)
            | (u8::from(self.usb_loop_send_clip) << 1)
            | (u8::from(self.usb_loop_return_clip) << 2);
        let send_pk = if self.usb_loop_send_peak.is_finite() {
            self.usb_loop_send_peak.clamp(0.0, 4.0)
        } else {
            0.0
        };
        let ret_pk = if self.usb_loop_return_peak.is_finite() {
            self.usb_loop_return_peak.clamp(0.0, 4.0)
        } else {
            0.0
        };
        out[40..42].copy_from_slice(&((send_pk * 16383.0) as u16).to_le_bytes());
        out[42..44].copy_from_slice(&((ret_pk * 16383.0) as u16).to_le_bytes());
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 36 {
            return None;
        }
        let active_blocks_mask = u16::from_le_bytes([bytes[22], bytes[23]]);
        let dsp_load_pct = if bytes[27] > 0 {
            (bytes[27] as f32) * 0.5
        } else {
            (active_blocks_mask.count_ones() as f32) * 2.5
        };
        let flags = bytes[24];
        let battery_pct = bytes.get(36).copied().unwrap_or(255);
        let battery_charging = bytes.len() >= 37 && (flags & 0x08) != 0;
        let preset_dirty = (flags & 0x10) != 0;
        let output_clip = (flags & 0x20) != 0;
        let exp1_b_active = (flags & 0x40) != 0;
        let gr_raw = bytes.get(37).copied().unwrap_or(0).min(240);
        let gr_db = -(gr_raw as f32) * 0.125;
        let active_scene = bytes.get(38).copied().unwrap_or(0).min((SCENE_COUNT - 1) as u8);
        let flags39 = bytes.get(39).copied().unwrap_or(0);
        let scene_valid = (flags39 & 0x01) != 0;
        let usb_loop_send_clip = bytes.len() >= 44 && (flags39 & 0x02) != 0;
        let usb_loop_return_clip = bytes.len() >= 44 && (flags39 & 0x04) != 0;
        let usb_loop_send_peak = if bytes.len() >= 42 {
            (u16::from_le_bytes([bytes[40], bytes[41]]) as f32 / 16383.0).clamp(0.0, 4.0)
        } else {
            0.0
        };
        let usb_loop_return_peak = if bytes.len() >= 44 {
            (u16::from_le_bytes([bytes[42], bytes[43]]) as f32 / 16383.0).clamp(0.0, 4.0)
        } else {
            0.0
        };
        let raw_in = f32::from_le_bytes([bytes[28], bytes[29], bytes[30], bytes[31]]);
        let raw_out = f32::from_le_bytes([bytes[32], bytes[33], bytes[34], bytes[35]]);
        let input_peak = if raw_in.is_finite() { raw_in.clamp(0.0, 4.0) } else { 0.0 };
        let output_peak = if raw_out.is_finite() { raw_out.clamp(0.0, 4.0) } else { 0.0 };
        Some(Self {
            sai_blocks: u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            spi_tx_frames: u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
            spi_rx_frames: u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
            midi_rx_packets: u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]),
            midi_tx_packets: u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]),
            active_slot: u16::from_le_bytes([bytes[20], bytes[21]]),
            active_blocks_mask,
            global_bypass: (flags & 0x01) != 0,
            sample_rate_44k: (flags & 0x02) != 0,
            whitebox_active: (flags & 0x04) != 0,
            nam_active: bytes[25] != 0,
            ir_taps: (bytes[26] as u16) * 16,
            dsp_load_pct,
            input_peak,
            output_peak,
            battery_pct,
            battery_charging,
            gr_db,
            preset_dirty,
            output_clip,
            exp1_b_active,
            active_scene,
            scene_valid,
            usb_loop_send_peak,
            usb_loop_return_peak,
            usb_loop_send_clip,
            usb_loop_return_clip,
        })
    }
}

/// Real-time sample-rate (`44100`/`48000` Hz) and Cab IR window (`512`/`1024`/`2048` samples)
/// exchanged via `CMD_CUSTOM_AUDIO_CFG` (`0x330F9`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioEngineConfig {
    pub sample_rate: u32,
    pub ir_taps: u16,
}

impl Default for AudioEngineConfig {
    fn default() -> Self {
        Self {
            sample_rate: SAMPLE_RATE,
            ir_taps: 512,
        }
    }
}

impl AudioEngineConfig {
    pub const WIRE_LEN: usize = 8;

    pub fn normalize(self) -> Self {
        let sample_rate = if self.sample_rate < 46_000 {
            44_100
        } else {
            48_000
        };
        let ir_taps = match self.ir_taps {
            0..=768 => 512,
            769..=1536 => 1024,
            _ => 2048,
        };
        Self { sample_rate, ir_taps }
    }

    pub fn encode(&self, out: &mut [u8; Self::WIRE_LEN]) {
        let n = self.normalize();
        out.fill(0);
        out[0..4].copy_from_slice(&n.sample_rate.to_le_bytes());
        out[4..6].copy_from_slice(&n.ir_taps.to_le_bytes());
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < Self::WIRE_LEN {
            return None;
        }
        let sample_rate = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        let ir_taps = u16::from_le_bytes([bytes[4], bytes[5]]);
        Some(Self { sample_rate, ir_taps }.normalize())
    }
}

/// Deterministic stereo DSP block-test result returned by `CMD_CUSTOM_DSP_TEST` (0x330F2).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CustomDspTestReport {
    pub blocks_processed: u16,
    pub active_blocks: u16,
    pub input_rms: f32,
    pub output_rms: f32,
    pub output_rms_r: f32,
    pub input_peak: f32,
    pub output_peak: f32,
}

impl CustomDspTestReport {
    pub const WIRE_LEN: usize = 24;

    pub fn encode(&self, out: &mut [u8; Self::WIRE_LEN]) {
        out[0..2].copy_from_slice(&self.blocks_processed.to_le_bytes());
        out[2..4].copy_from_slice(&self.active_blocks.to_le_bytes());
        out[4..8].copy_from_slice(&self.input_rms.to_le_bytes());
        out[8..12].copy_from_slice(&self.output_rms.to_le_bytes());
        out[12..16].copy_from_slice(&self.input_peak.to_le_bytes());
        out[16..20].copy_from_slice(&self.output_peak.to_le_bytes());
        out[20..24].copy_from_slice(&self.output_rms_r.to_le_bytes());
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < Self::WIRE_LEN {
            return None;
        }
        Some(Self {
            blocks_processed: u16::from_le_bytes([bytes[0], bytes[1]]),
            active_blocks: u16::from_le_bytes([bytes[2], bytes[3]]),
            input_rms: f32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
            output_rms: f32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
            input_peak: f32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]),
            output_peak: f32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]),
            output_rms_r: f32::from_le_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]),
        })
    }
}

/// Live NAM A2 Lite runtime diagnostics returned by `CMD_CUSTOM_NAM_DIAG` (0x330EC).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CustomNamDiag {
    pub nam_loaded: bool,
    pub nam_active: bool,
    pub nam_slot: u8,
    pub nam_channels: u8,
    pub nam_layers: u8,
    pub nam_route: u8,
    pub overrun_skips: u16,
    pub nam_frames: u32,
    pub nam_peak_l: f32,
    pub nam_peak_r: f32,
    pub nam_cycles: u32,
    pub cab_cycles: u32,
    pub isr_cycles: u32,
    pub nam_activation: u8,
    pub flags: u8, // bit 0: fpscr_fz_enabled, bit 1: nam_slot_enabled, bit 2: cab_deduped
    pub cpu_mhz: u16,
    pub die_temp_c: i8,
    pub weight_crc32: u32,
    pub dc_offset: f32,
    pub bt_corr: [i8; 3], // lag -1, 0, +1 stereo cross-correlation (-127..=127 -> -1.0..=+1.0)
    pub bt_corr_valid: u8,
    pub wb_cycles: u32,
    pub ir_b_cycles: u32,
    pub reverb_cycles: u32,
    pub delay_cycles: u32,
    pub mod_cycles: u32,
    pub other_fx_cycles: u32,
    pub isr_peak_cycles: u32,
    pub eq_cycles: u32,
}

impl CustomNamDiag {
    pub const WIRE_LEN: usize = 80;

    pub const fn zeroed() -> Self {
        Self {
            nam_loaded: false,
            nam_active: false,
            nam_slot: 0,
            nam_channels: 0,
            nam_layers: 0,
            nam_route: 0,
            overrun_skips: 0,
            nam_frames: 0,
            nam_peak_l: 0.0,
            nam_peak_r: 0.0,
            nam_cycles: 0,
            cab_cycles: 0,
            isr_cycles: 0,
            nam_activation: 0,
            flags: 0,
            cpu_mhz: 0,
            die_temp_c: 0,
            weight_crc32: 0,
            dc_offset: 0.0,
            bt_corr: [0; 3],
            bt_corr_valid: 0,
            wb_cycles: 0,
            ir_b_cycles: 0,
            reverb_cycles: 0,
            delay_cycles: 0,
            mod_cycles: 0,
            other_fx_cycles: 0,
            isr_peak_cycles: 0,
            eq_cycles: 0,
        }
    }

    pub fn encode(&self, out: &mut [u8; Self::WIRE_LEN]) {
        out[0] = u8::from(self.nam_loaded);
        out[1] = u8::from(self.nam_active);
        out[2] = self.nam_slot;
        out[3] = self.nam_channels;
        out[4] = self.nam_layers;
        out[5] = self.nam_route;
        out[6..8].copy_from_slice(&self.overrun_skips.to_le_bytes());
        out[8..12].copy_from_slice(&self.nam_frames.to_le_bytes());
        out[12..16].copy_from_slice(&self.nam_peak_l.to_le_bytes());
        out[16..20].copy_from_slice(&self.nam_peak_r.to_le_bytes());
        out[20..24].copy_from_slice(&self.nam_cycles.to_le_bytes());
        out[24..28].copy_from_slice(&self.cab_cycles.to_le_bytes());
        out[28..32].copy_from_slice(&self.isr_cycles.to_le_bytes());
        out[32] = self.nam_activation;
        out[33] = self.flags;
        out[34] = (self.cpu_mhz / 4).min(255) as u8;
        out[35] = self.die_temp_c as u8;
        out[36..40].copy_from_slice(&self.weight_crc32.to_le_bytes());
        out[40..44].copy_from_slice(&self.dc_offset.to_le_bytes());
        out[44] = self.bt_corr[0] as u8;
        out[45] = self.bt_corr[1] as u8;
        out[46] = self.bt_corr[2] as u8;
        out[47] = self.bt_corr_valid;
        out[48..52].copy_from_slice(&self.wb_cycles.to_le_bytes());
        out[52..56].copy_from_slice(&self.ir_b_cycles.to_le_bytes());
        out[56..60].copy_from_slice(&self.reverb_cycles.to_le_bytes());
        out[60..64].copy_from_slice(&self.delay_cycles.to_le_bytes());
        out[64..68].copy_from_slice(&self.mod_cycles.to_le_bytes());
        out[68..72].copy_from_slice(&self.other_fx_cycles.to_le_bytes());
        out[72..76].copy_from_slice(&self.isr_peak_cycles.to_le_bytes());
        out[76..80].copy_from_slice(&self.eq_cycles.to_le_bytes());
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 36 {
            return None;
        }
        let (weight_crc32, dc_offset, bt_corr, bt_corr_valid) = if bytes.len() >= 48 {
            (
                u32::from_le_bytes([bytes[36], bytes[37], bytes[38], bytes[39]]),
                f32::from_le_bytes([bytes[40], bytes[41], bytes[42], bytes[43]]),
                [bytes[44] as i8, bytes[45] as i8, bytes[46] as i8],
                bytes[47],
            )
        } else {
            (0, 0.0, [0; 3], 0)
        };
        let (wb_cycles, ir_b_cycles, reverb_cycles, delay_cycles, mod_cycles, other_fx_cycles, isr_peak_cycles) =
            if bytes.len() >= 76 {
                let r32 = |o: usize| u32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]);
                (r32(48), r32(52), r32(56), r32(60), r32(64), r32(68), r32(72))
            } else {
                (0, 0, 0, 0, 0, 0, 0)
            };
        let eq_cycles = if bytes.len() >= Self::WIRE_LEN {
            u32::from_le_bytes([bytes[76], bytes[77], bytes[78], bytes[79]])
        } else {
            0
        };
        Some(Self {
            nam_loaded: bytes[0] != 0,
            nam_active: bytes[1] != 0,
            nam_slot: bytes[2],
            nam_channels: bytes[3],
            nam_layers: bytes[4],
            nam_route: bytes[5],
            overrun_skips: u16::from_le_bytes([bytes[6], bytes[7]]),
            nam_frames: u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
            nam_peak_l: f32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]),
            nam_peak_r: f32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]),
            nam_cycles: u32::from_le_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]),
            cab_cycles: u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]),
            isr_cycles: u32::from_le_bytes([bytes[28], bytes[29], bytes[30], bytes[31]]),
            nam_activation: bytes[32],
            flags: bytes[33],
            cpu_mhz: (bytes[34] as u16) * 4,
            die_temp_c: bytes[35] as i8,
            weight_crc32,
            dc_offset,
            bt_corr,
            bt_corr_valid,
            wb_cycles,
            ir_b_cycles,
            reverb_cycles,
            delay_cycles,
            mod_cycles,
            other_fx_cycles,
            isr_peak_cycles,
            eq_cycles,
        })
    }
}

/// Extended Ch641 PMU + gain-staging diagnostics returned by `CMD_CUSTOM_EXT_DIAG` (0x330EB).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CustomExtDiag {
    pub pmu_raw: [u8; 8],
    pub pmu_raw_len: u8,
    pub pmu_status: u8,
    pub pmu_flags: u8, // bit0=vbus, bit1=usb_chg, bit2=rev, bit3=dc9v, bit4=charging, bit5=mode_ok
    pub bat_pct: u8,
    pub pmu_aux: u16,
    pub pmu_tx: u16,
    pub pmu_ack: u16,
    pub bat_adc_raw: u16,
    pub bat_mv: u16,
    pub guitar_in_peak: f32,
    pub guitar_in_rms: f32,
    pub amp_in_peak: f32,
    pub amp_stage_peaks: [f32; 4],
    pub amp_out_peak: f32,
    pub pmu_chg_state: u8, // PmuChargeState as u8
    pub pmu_raw_soc: u8,
    pub pmu_ocv_mv: u16,
    pub pmu_filt_mv: u16,
    pub pmu_chg_ma: i16, // CHG_MA_UNAVAILABLE (i16::MIN) when no shunt readout
    pub exp1_raw: u16,   // Live filtered 12-bit ADC raw reading (0..=4095, 0xFFFF = unavailable)
    pub exp2_raw: u16,   // Live filtered 12-bit ext EXP2 ADC reading (0..=4095, 0xFFFF = unavailable)
    pub raw_adc_peak: f32,  // Raw 24-bit ADC input peak normalized to 2^31 full scale
    pub post_dsp_peak: f32, // Post-DSP output peak normalized to 2^31 full scale
    pub input_trim_db: i8,  // Global input trim setting in dB
    pub codec_regs: [u8; 4], // [es8156_reg12, es8156_reg13, adc_pga_reg, adc_ctl1_reg]
    /// Live output-mute & power-rail GPIO bitmask (`bit0=GPIO2[27]`, `bit1=GPIO2[13]`,
    /// `bit2=GPIO2[10]`, `bit3=GPIO2[4]`, `bit4=GPIO1[27]`, `bit5=GPIO2[5]`, `bit6=GPIO1[22]`, `bit7=1` valid).
    pub mute_gpio_state: u8,
    /// Global Main Output routing mode (`0=Stereo`, `1=Mono Sum (L+R)`, `2=Left Only`).
    pub main_out_mode: u8,
}

impl Default for CustomExtDiag {
    fn default() -> Self {
        Self::zeroed()
    }
}

impl CustomExtDiag {
    pub const LEGACY_WIRE_LEN: usize = 66;
    pub const WIRE_LEN: usize = 81;

    pub const fn zeroed() -> Self {
        Self {
            pmu_raw: [0; 8],
            pmu_raw_len: 0,
            pmu_status: 0,
            pmu_flags: 0,
            bat_pct: 255,
            pmu_aux: 0,
            pmu_tx: 0,
            pmu_ack: 0,
            bat_adc_raw: 0,
            bat_mv: 0,
            guitar_in_peak: 0.0,
            guitar_in_rms: 0.0,
            amp_in_peak: 0.0,
            amp_stage_peaks: [0.0; 4],
            amp_out_peak: 0.0,
            pmu_chg_state: 0,
            pmu_raw_soc: 255,
            pmu_ocv_mv: 0,
            pmu_filt_mv: 0,
            pmu_chg_ma: pmu::CHG_MA_UNAVAILABLE,
            exp1_raw: 0xFFFF,
            exp2_raw: 0xFFFF,
            raw_adc_peak: 0.0,
            post_dsp_peak: 0.0,
            input_trim_db: 0,
            codec_regs: [0xFF; 4],
            mute_gpio_state: 0,
            main_out_mode: 0,
        }
    }

    pub fn encode(&self, out: &mut [u8; Self::WIRE_LEN]) {
        out.fill(0);
        out[0..8].copy_from_slice(&self.pmu_raw);
        out[8] = self.pmu_raw_len;
        out[9] = self.pmu_status;
        out[10] = self.pmu_flags;
        out[11] = self.bat_pct;
        out[12..14].copy_from_slice(&self.pmu_aux.to_le_bytes());
        out[14..16].copy_from_slice(&self.pmu_tx.to_le_bytes());
        out[16..18].copy_from_slice(&self.pmu_ack.to_le_bytes());
        out[18..20].copy_from_slice(&self.bat_adc_raw.to_le_bytes());
        out[20..22].copy_from_slice(&self.bat_mv.to_le_bytes());
        out[22..26].copy_from_slice(&self.guitar_in_peak.to_le_bytes());
        out[26..30].copy_from_slice(&self.guitar_in_rms.to_le_bytes());
        out[30..34].copy_from_slice(&self.amp_in_peak.to_le_bytes());
        for i in 0..4 {
            let off = 34 + i * 4;
            out[off..off + 4].copy_from_slice(&self.amp_stage_peaks[i].to_le_bytes());
        }
        out[50..54].copy_from_slice(&self.amp_out_peak.to_le_bytes());
        out[54] = self.pmu_chg_state;
        out[55] = self.pmu_raw_soc;
        out[56..58].copy_from_slice(&self.pmu_ocv_mv.to_le_bytes());
        out[58..60].copy_from_slice(&self.pmu_filt_mv.to_le_bytes());
        out[60..62].copy_from_slice(&self.pmu_chg_ma.to_le_bytes());
        out[62..64].copy_from_slice(&self.exp1_raw.to_le_bytes());
        out[64..66].copy_from_slice(&self.exp2_raw.to_le_bytes());
        out[66..70].copy_from_slice(&self.raw_adc_peak.to_le_bytes());
        out[70..74].copy_from_slice(&self.post_dsp_peak.to_le_bytes());
        out[74] = self.input_trim_db as u8;
        out[75..79].copy_from_slice(&self.codec_regs);
        out[79] = self.mute_gpio_state;
        out[80] = self.main_out_mode.min(2);
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 54 {
            return None;
        }
        let mut pmu_raw = [0u8; 8];
        pmu_raw.copy_from_slice(&bytes[0..8]);
        let mut amp_stage_peaks = [0.0f32; 4];
        for i in 0..4 {
            let off = 34 + i * 4;
            amp_stage_peaks[i] =
                f32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]]);
        }
        let (pmu_chg_state, pmu_raw_soc, pmu_ocv_mv, pmu_filt_mv, pmu_chg_ma) = if bytes.len() >= 62 {
            (
                bytes[54],
                bytes[55],
                u16::from_le_bytes([bytes[56], bytes[57]]),
                u16::from_le_bytes([bytes[58], bytes[59]]),
                i16::from_le_bytes([bytes[60], bytes[61]]),
            )
        } else {
            (0, 255, 0, 0, pmu::CHG_MA_UNAVAILABLE)
        };
        let (exp1_raw, exp2_raw) = if bytes.len() >= 66 {
            (
                u16::from_le_bytes([bytes[62], bytes[63]]),
                u16::from_le_bytes([bytes[64], bytes[65]]),
            )
        } else {
            (0xFFFF, 0xFFFF)
        };
        let (raw_adc_peak, post_dsp_peak, input_trim_db, codec_regs) = if bytes.len() >= 79 {
            (
                f32::from_le_bytes([bytes[66], bytes[67], bytes[68], bytes[69]]),
                f32::from_le_bytes([bytes[70], bytes[71], bytes[72], bytes[73]]),
                bytes[74] as i8,
                [bytes[75], bytes[76], bytes[77], bytes[78]],
            )
        } else {
            (0.0, 0.0, 0, [0xFF; 4])
        };
        let (mute_gpio_state, main_out_mode) = if bytes.len() >= Self::WIRE_LEN {
            (bytes[79], bytes[80].min(2))
        } else {
            (0, 0)
        };
        Some(Self {
            pmu_raw,
            pmu_raw_len: bytes[8],
            pmu_status: bytes[9],
            pmu_flags: bytes[10],
            bat_pct: bytes[11],
            pmu_aux: u16::from_le_bytes([bytes[12], bytes[13]]),
            pmu_tx: u16::from_le_bytes([bytes[14], bytes[15]]),
            pmu_ack: u16::from_le_bytes([bytes[16], bytes[17]]),
            bat_adc_raw: u16::from_le_bytes([bytes[18], bytes[19]]),
            bat_mv: u16::from_le_bytes([bytes[20], bytes[21]]),
            guitar_in_peak: f32::from_le_bytes([bytes[22], bytes[23], bytes[24], bytes[25]]),
            guitar_in_rms: f32::from_le_bytes([bytes[26], bytes[27], bytes[28], bytes[29]]),
            amp_in_peak: f32::from_le_bytes([bytes[30], bytes[31], bytes[32], bytes[33]]),
            amp_stage_peaks,
            amp_out_peak: f32::from_le_bytes([bytes[50], bytes[51], bytes[52], bytes[53]]),
            pmu_chg_state,
            pmu_raw_soc,
            pmu_ocv_mv,
            pmu_filt_mv,
            pmu_chg_ma,
            exp1_raw,
            exp2_raw,
            raw_adc_peak,
            post_dsp_peak,
            input_trim_db,
            codec_regs,
            mute_gpio_state,
            main_out_mode,
        })
    }
}

pub fn decode_cstr(bytes: &[u8]) -> &str {
    let nul = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    core::str::from_utf8(&bytes[..nul]).unwrap_or("?")
}

/// CRC-16/MODBUS (poly 0xA001 reflected, init 0xFFFF).
pub fn crc16_modbus(data: &[u8]) -> u16 {
    let mut crc = 0xFFFFu16;
    for &b in data {
        crc ^= b as u16;
        for _ in 0..8 {
            crc = if (crc & 1) != 0 {
                (crc >> 1) ^ 0xA001
            } else {
                crc >> 1
            };
        }
    }
    crc
}

/// CPU frequency scaling profile stored in `GlobalSettings::cpu_mode`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpuMode {
    Auto = 0,
    Eco = 1,
    Stock = 2,
    Boost = 3,
    Turbo = 4,
    Extreme = 5,
}

/// Verified RT1062 OPP register parameters `(mhz, pll_arm_div_select, arm_podf, ipg_podf, dcdc_trg)`
/// (`DCDC_REG3`: `0x0E=1.150V`, `0x12=1.250V`, `0x14=1.300V`, `0x16=1.350V`, `0x18=1.400V`).
#[inline]
pub const fn opp_config_for_mhz(target_mhz: u16) -> (u16, u32, u32, u32, u32) {
    match target_mhz {
        0..=564 => (528, 88, 1, 3, 0x0E),   // VCO 1056 MHz / 2 = 528 MHz @ 1.150 V
        565..=660 => (600, 100, 1, 3, 0x12),// VCO 1200 MHz / 2 = 600 MHz @ 1.250 V
        661..=756 => (720, 60, 0, 3, 0x14), // VCO  720 MHz / 1 = 720 MHz @ 1.300 V
        757..=828 => (792, 66, 0, 3, 0x16), // VCO  792 MHz / 1 = 792 MHz @ 1.350 V
        _ => (864, 72, 0, 3, 0x18),         // VCO 1728 MHz / 2 / 1 = 864 MHz @ 1.400 V
    }
}

/// Gapless preset scenes (`S1..S4`) packed alongside each preset (`OGS1` 580 B inside 4 KiB flash sector).
pub const SCENE_COUNT: usize = 4;
pub const SCENE_MAX_OVERRIDES: usize = 32;
pub const PRESET_SCENES_WIRE_LEN: usize = 4 + 2 + SCENE_COUNT * (2 + BLOCK_COUNT + 1 + SCENE_MAX_OVERRIDES * 4) + 2; // 580 B

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SceneParamOverride {
    pub slot_idx: u8,
    pub param_idx: u8,
    pub value_tenths: i16,
}

impl SceneParamOverride {
    pub const fn empty() -> Self {
        Self {
            slot_idx: 0xFF,
            param_idx: 0xFF,
            value_tenths: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SceneState {
    pub bypass_mask: u16,
    pub slot_model_overrides: [u8; BLOCK_COUNT],
    pub override_count: u8,
    pub overrides: [SceneParamOverride; SCENE_MAX_OVERRIDES],
}

impl SceneState {
    pub const fn empty_from_mask(bypass_mask: u16) -> Self {
        Self {
            bypass_mask,
            slot_model_overrides: [0xFF; BLOCK_COUNT],
            override_count: 0,
            overrides: [SceneParamOverride::empty(); SCENE_MAX_OVERRIDES],
        }
    }

    pub fn set_param_override(&mut self, slot_idx: u8, param_idx: u8, value: f32) {
        let clamped_v = value * 10.0;
        let tenths = if clamped_v.is_finite() {
            (clamped_v + if clamped_v >= 0.0 { 0.5 } else { -0.5 }).clamp(i16::MIN as f32, i16::MAX as f32) as i16
        } else {
            0
        };
        let n = (self.override_count as usize).min(SCENE_MAX_OVERRIDES);
        for i in 0..n {
            if self.overrides[i].slot_idx == slot_idx && self.overrides[i].param_idx == param_idx {
                self.overrides[i].value_tenths = tenths;
                return;
            }
        }
        if n < SCENE_MAX_OVERRIDES {
            self.overrides[n] = SceneParamOverride {
                slot_idx,
                param_idx,
                value_tenths: tenths,
            };
            self.override_count = (n + 1) as u8;
        }
    }

    pub fn remove_param_override(&mut self, slot_idx: u8, param_idx: u8) {
        let n = (self.override_count as usize).min(SCENE_MAX_OVERRIDES);
        for i in 0..n {
            if self.overrides[i].slot_idx == slot_idx && self.overrides[i].param_idx == param_idx {
                for j in i..n.saturating_sub(1) {
                    self.overrides[j] = self.overrides[j + 1];
                }
                self.overrides[n - 1] = SceneParamOverride::empty();
                self.override_count = (n - 1) as u8;
                return;
            }
        }
    }

    /// Returns the scene-specific NAM bank slot override (`1..=NAM_BANK`) for `chain_nam_slot`, if set.
    /// Legacy `0` values are ignored (`None`) so no phantom `NAM: Base` slot can reappear.
    pub fn nam_slot_idx(&self, chain_nam_slot: usize) -> Option<u8> {
        let s = chain_nam_slot as u8;
        let p = NAM_SLOT_PARAM_IDX as u8;
        let n = (self.override_count as usize).min(SCENE_MAX_OVERRIDES);
        for i in 0..n {
            let ov = self.overrides[i];
            if ov.slot_idx == s && ov.param_idx == p {
                let idx = (ov.value_tenths.max(0) as i32 + 5) / 10;
                if idx < 1 {
                    return None;
                }
                return Some(idx.min(NAM_BANK as i32) as u8);
            }
        }
        None
    }

    /// Sets or clears a scene-specific NAM bank slot override (`1..=NAM_BANK`, `OGS1`-compatible).
    pub fn set_nam_slot_idx(&mut self, chain_nam_slot: usize, nam_idx: Option<u8>) {
        let s = chain_nam_slot as u8;
        let p = NAM_SLOT_PARAM_IDX as u8;
        match nam_idx {
            Some(idx) if idx >= 1 => self.set_param_override(s, p, idx.min(NAM_BANK as u8) as f32),
            _ => self.remove_param_override(s, p),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PresetScenes {
    pub active_scene: u8,
    pub scenes: [SceneState; SCENE_COUNT],
}

impl Default for PresetScenes {
    fn default() -> Self {
        Self::zeroed()
    }
}

impl PresetScenes {
    pub const WIRE_LEN: usize = PRESET_SCENES_WIRE_LEN;

    pub const fn zeroed() -> Self {
        Self {
            active_scene: 0,
            scenes: [SceneState::empty_from_mask(0); SCENE_COUNT],
        }
    }

    pub fn from_preset_bytes(preset: &[u8]) -> Self {
        let mut mask = 0u16;
        if preset.len() >= PRESET_LEN {
            for s in 0..BLOCK_COUNT {
                if preset[0x84 + s * 0x44] != 0 {
                    mask |= 1u16 << s;
                }
            }
        }
        Self {
            active_scene: 0,
            scenes: [SceneState::empty_from_mask(mask); SCENE_COUNT],
        }
    }

    pub fn encode(&self, out: &mut [u8]) -> usize {
        if out.len() < Self::WIRE_LEN {
            return 0;
        }
        out[..Self::WIRE_LEN].fill(0);
        out[0..4].copy_from_slice(b"OGS1");
        out[4] = 1;
        out[5] = self.active_scene.min((SCENE_COUNT - 1) as u8);
        let mut off = 6usize;
        for sc in &self.scenes {
            out[off..off + 2].copy_from_slice(&sc.bypass_mask.to_le_bytes());
            off += 2;
            out[off..off + BLOCK_COUNT].copy_from_slice(&sc.slot_model_overrides);
            off += BLOCK_COUNT;
            let cnt = sc.override_count.min(SCENE_MAX_OVERRIDES as u8);
            out[off] = cnt;
            off += 1;
            for i in 0..SCENE_MAX_OVERRIDES {
                let ov = sc.overrides[i];
                out[off] = ov.slot_idx;
                out[off + 1] = ov.param_idx;
                out[off + 2..off + 4].copy_from_slice(&ov.value_tenths.to_le_bytes());
                off += 4;
            }
        }
        let crc = crc16_modbus(&out[..Self::WIRE_LEN - 2]);
        out[Self::WIRE_LEN - 2..Self::WIRE_LEN].copy_from_slice(&crc.to_le_bytes());
        Self::WIRE_LEN
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        const SCENE_STRIDE: usize = 2 + BLOCK_COUNT + 1 + SCENE_MAX_OVERRIDES * 4;
        const LEGACY_3_LEN: usize = 6 + 3 * SCENE_STRIDE + 2;
        if bytes.len() < LEGACY_3_LEN || &bytes[0..4] != b"OGS1" || bytes[4] != 1 {
            return None;
        }
        let scene_count_wire = if bytes.len() >= Self::WIRE_LEN {
            let expected_crc = u16::from_le_bytes([bytes[Self::WIRE_LEN - 2], bytes[Self::WIRE_LEN - 1]]);
            if crc16_modbus(&bytes[..Self::WIRE_LEN - 2]) != expected_crc {
                return None;
            }
            SCENE_COUNT
        } else {
            let expected_crc = u16::from_le_bytes([bytes[LEGACY_3_LEN - 2], bytes[LEGACY_3_LEN - 1]]);
            if crc16_modbus(&bytes[..LEGACY_3_LEN - 2]) != expected_crc {
                return None;
            }
            3
        };
        let mut out = Self::zeroed();
        out.active_scene = bytes[5].min((SCENE_COUNT - 1) as u8);
        let mut off = 6usize;
        for sc in out.scenes.iter_mut().take(scene_count_wire) {
            sc.bypass_mask = u16::from_le_bytes([bytes[off], bytes[off + 1]]);
            off += 2;
            sc.slot_model_overrides.copy_from_slice(&bytes[off..off + BLOCK_COUNT]);
            off += BLOCK_COUNT;
            sc.override_count = bytes[off].min(SCENE_MAX_OVERRIDES as u8);
            off += 1;
            for i in 0..SCENE_MAX_OVERRIDES {
                sc.overrides[i] = SceneParamOverride {
                    slot_idx: bytes[off],
                    param_idx: bytes[off + 1],
                    value_tenths: i16::from_le_bytes([bytes[off + 2], bytes[off + 3]]),
                };
                off += 4;
            }
        }
        if scene_count_wire == 3 {
            // Backward-compatible migration: initialize S4 cleanly from S1.
            out.scenes[3] = out.scenes[0];
        }
        Some(out)
    }
}

/// Unsolicited scene-change push event emitted via `CMD_CUSTOM_SCENE_SYNC` (`0x330E1`, `sub = 3`, `tag = 0`).
/// Always fits in a single SysEx frame (`<= 170` bytes) over both USB-MIDI and BLE-MIDI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SceneSyncEvent {
    pub active_scene: u8,
    pub active_slot: u16,
    pub bypass_mask: u16,
    pub has_model_overrides: bool,
    pub preset_dirty: bool,
    pub overrides_truncated: bool,
    pub override_count: u8,
    pub overrides: [SceneParamOverride; SCENE_MAX_OVERRIDES],
}

impl Default for SceneSyncEvent {
    fn default() -> Self {
        Self::zeroed()
    }
}

impl SceneSyncEvent {
    pub const VERSION: u8 = 1;
    pub const MIN_WIRE_LEN: usize = 8;
    pub const MAX_WIRE_LEN: usize = 8 + SCENE_MAX_OVERRIDES * 4;

    pub const fn zeroed() -> Self {
        Self {
            active_scene: 0,
            active_slot: PRESET_SLOT_MIN,
            bypass_mask: 0,
            has_model_overrides: false,
            preset_dirty: false,
            overrides_truncated: false,
            override_count: 0,
            overrides: [SceneParamOverride::empty(); SCENE_MAX_OVERRIDES],
        }
    }

    pub fn encode(&self, out: &mut [u8]) -> usize {
        let cnt = (self.override_count as usize).min(SCENE_MAX_OVERRIDES);
        let len = Self::MIN_WIRE_LEN + cnt * 4;
        if out.len() < len {
            return 0;
        }
        out[0] = Self::VERSION;
        out[1] = self.active_scene.min((SCENE_COUNT - 1) as u8);
        out[2..4].copy_from_slice(&normalize_preset_slot(self.active_slot).to_le_bytes());
        out[4..6].copy_from_slice(&(self.bypass_mask & 0x0FFF).to_le_bytes());
        out[6] = u8::from(self.has_model_overrides)
            | (u8::from(self.preset_dirty) << 1)
            | (u8::from(self.overrides_truncated) << 2);
        out[7] = cnt as u8;
        let mut off = 8usize;
        for ov in &self.overrides[..cnt] {
            out[off] = ov.slot_idx;
            out[off + 1] = ov.param_idx;
            out[off + 2..off + 4].copy_from_slice(&ov.value_tenths.to_le_bytes());
            off += 4;
        }
        len
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < Self::MIN_WIRE_LEN || bytes[0] != Self::VERSION {
            return None;
        }
        let cnt = (bytes[7] as usize).min(SCENE_MAX_OVERRIDES);
        let need = Self::MIN_WIRE_LEN + cnt * 4;
        if bytes.len() < need {
            return None;
        }
        let mut overrides = [SceneParamOverride::empty(); SCENE_MAX_OVERRIDES];
        let mut off = 8usize;
        for dst in overrides.iter_mut().take(cnt) {
            *dst = SceneParamOverride {
                slot_idx: bytes[off],
                param_idx: bytes[off + 1],
                value_tenths: i16::from_le_bytes([bytes[off + 2], bytes[off + 3]]),
            };
            off += 4;
        }
        let flags = bytes[6];
        Some(Self {
            active_scene: bytes[1].min((SCENE_COUNT - 1) as u8),
            active_slot: normalize_preset_slot(u16::from_le_bytes([bytes[2], bytes[3]])),
            bypass_mask: u16::from_le_bytes([bytes[4], bytes[5]]) & 0x0FFF,
            has_model_overrides: (flags & 0x01) != 0,
            preset_dirty: (flags & 0x02) != 0,
            overrides_truncated: (flags & 0x04) != 0,
            override_count: cnt as u8,
            overrides,
        })
    }
}

pub const CUSTOM_LCD_MAGIC_V1: [u8; 4] = *b"OGL1";
pub const CUSTOM_LCD_MAGIC_V2: [u8; 4] = *b"OGL2";
pub const CUSTOM_LCD_MAGIC: [u8; 4] = *b"OGL3";
pub const CUSTOM_LCD_VERSION_V1: u8 = 1;
pub const CUSTOM_LCD_VERSION_V2: u8 = 2;
pub const CUSTOM_LCD_VERSION: u8 = 3;
pub const CUSTOM_LCD_MAX_WIDGETS: usize = 16;
/// Hard cap on simultaneously visible SDF `RotaryKnob` widgets per frame so corrupt or
/// overly dense layouts can never starve USB/switch polling on Cortex-M7F.
pub const CUSTOM_LCD_MAX_ROTARY_KNOBS: usize = 6;
pub const CUSTOM_LCD_V1_WIRE_LEN: usize = 223;
pub const CUSTOM_LCD_V2_WIRE_LEN: usize = 252;
pub const CUSTOM_LCD_V3_WIRE_LEN: usize = 256;
pub const CUSTOM_LCD_WIRE_LEN: usize = CUSTOM_LCD_V3_WIRE_LEN;

/// Remappable hardware button action in `Custom` mode (`CustomLcdLayout.btn_map`).
/// Button slot order: `[0 = EDIT, 1 = PARA press, 2 = BACK, 3 = GLOBAL]`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CustomBtnAction {
    Auto = 0,
    FxGrid2x6 = 1,
    QuickKnobEdit = 2,
    OriginalView = 3,
    StompDeckFssd = 4,
    Tuner = 5,
    Looper = 6,
    GlobalSettings = 7,
    CustomPageNext = 8,
    CustomPagePrev = 9,
}

impl CustomBtnAction {
    pub const COUNT: usize = 10;

    #[inline]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::FxGrid2x6,
            2 => Self::QuickKnobEdit,
            3 => Self::OriginalView,
            4 => Self::StompDeckFssd,
            5 => Self::Tuner,
            6 => Self::Looper,
            7 => Self::GlobalSettings,
            8 => Self::CustomPageNext,
            9 => Self::CustomPagePrev,
            _ => Self::Auto,
        }
    }

    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Auto => "Auto (Default)",
            Self::FxGrid2x6 => "FX Grid (2x6)",
            Self::QuickKnobEdit => "Quick-Knob Edit",
            Self::OriginalView => "Original View",
            Self::StompDeckFssd => "Stomp Deck (FSSD)",
            Self::Tuner => "Tuner",
            Self::Looper => "Looper",
            Self::GlobalSettings => "Global Settings",
            Self::CustomPageNext => "Custom Page Next",
            Self::CustomPagePrev => "Custom Page Prev",
        }
    }
}

/// Default `Custom` mode hardware button map: `[EDIT, PARA press, BACK, GLOBAL]`.
pub const DEFAULT_CUSTOM_BTN_MAP: [u8; 4] = [
    CustomBtnAction::FxGrid2x6 as u8,
    CustomBtnAction::QuickKnobEdit as u8,
    CustomBtnAction::Auto as u8,
    CustomBtnAction::GlobalSettings as u8,
];
pub const CUSTOM_LCD_SCREEN_COUNT: usize = 3;
pub const CUSTOM_LCD_SCREEN_HOME: u8 = 0;
pub const CUSTOM_LCD_SCREEN_FX_EDIT: u8 = 1;
pub const CUSTOM_LCD_SCREEN_STOMP: u8 = 2;
/// `CustomLcdLayout.flags` bit 0: custom layout overrides this target screen when `startup_view == Custom`.
pub const CUSTOM_LCD_FLAG_ENABLED: u8 = 0x01;
/// `CustomLcdLayout.flags` bit 1: on `CMD_CUSTOM_LCD_LAYOUT` write, activate `startup_view = Custom` immediately.
pub const CUSTOM_LCD_FLAG_ACTIVATE_VIEW: u8 = 0x02;
pub const CUSTOM_LCD_TEMPLATE_COUNT: usize = 7;

pub const CUSTOM_LCD_TEMPLATE_NAMES: [&str; CUSTOM_LCD_TEMPLATE_COUNT] = [
    "Compact 3-Knob",
    "Block Matrix",
    "FX Chain Grid",
    "Classic Rig",
    "Stage Deck",
    "Big Stage",
    "Blank Canvas",
];

/// Widget kinds supported by the Multi-Screen Custom LCD GUI Maker (`0..=17`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LcdWidgetKind {
    TopMeter = 0,
    BodyMeter = 1,
    PresetTitle = 2,
    StatusIcons = 3,
    ScenePills = 4,
    SignalChain = 5,
    StompTiles = 6,
    QuickKnobDock = 7,
    SingleParam = 8,
    BpmBadge = 9,
    ExpVolBadge = 10,
    ActiveModel = 11,
    FooterHints = 12,
    TunerStrip = 13,
    CustomText = 14,
    RotaryKnob = 15,
    LooperMini = 16,
    ShapePrim = 17,
}

impl LcdWidgetKind {
    pub const COUNT: usize = 18;

    #[inline]
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::TopMeter),
            1 => Some(Self::BodyMeter),
            2 => Some(Self::PresetTitle),
            3 => Some(Self::StatusIcons),
            4 => Some(Self::ScenePills),
            5 => Some(Self::SignalChain),
            6 => Some(Self::StompTiles),
            7 => Some(Self::QuickKnobDock),
            8 => Some(Self::SingleParam),
            9 => Some(Self::BpmBadge),
            10 => Some(Self::ExpVolBadge),
            11 => Some(Self::ActiveModel),
            12 => Some(Self::FooterHints),
            13 => Some(Self::TunerStrip),
            14 => Some(Self::CustomText),
            15 => Some(Self::RotaryKnob),
            16 => Some(Self::LooperMini),
            17 => Some(Self::ShapePrim),
            _ => None,
        }
    }

    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            Self::TopMeter => "Top Edge Meter",
            Self::BodyMeter => "Body Level Meter",
            Self::PresetTitle => "Preset Title",
            Self::StatusIcons => "Status & Battery",
            Self::ScenePills => "Scene Pills",
            Self::SignalChain => "FX Chain Strip / Grid",
            Self::StompTiles => "Stomp Deck Tiles",
            Self::QuickKnobDock => "Quick Knob Dock",
            Self::SingleParam => "Single Parameter",
            Self::BpmBadge => "BPM Badge",
            Self::ExpVolBadge => "EXP 1-A / 1-B Badge",
            Self::ActiveModel => "Active Amp / NAM",
            Self::FooterHints => "Footer Hints",
            Self::TunerStrip => "Mini Tuner Strip",
            Self::CustomText => "Static Label / Banner",
            Self::RotaryKnob => "Rotary Quick Knob",
            Self::LooperMini => "Looper Mini Status",
            Self::ShapePrim => "Rect / Divider / Icon",
        }
    }
}

/// One placed widget inside a `CustomLcdLayout` (`13 B` on `OGL2` wire, `12 B` on legacy `OGL1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LcdWidget {
    pub kind: u8,
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
    /// Kind-specific primary arg (`PresetTitle` scale 1..3, `SignalChain` 0=Strip/1=Grid,
    /// `QuickKnobDock` 0=Bars/1=Text/2=Rotary, `SingleParam`/`RotaryKnob` quick-knob ID `0..=235`,
    /// `ShapePrim` 0=Rect/1=Divider/2=Icon).
    pub arg0: u8,
    /// Style flags: `bits 0..=3` palette color `0..=15`, `bits 4..=5` `font_scale` (`0=auto,1=1x,2=2x,3=3x`),
    /// `bit 6` = fill background, `bit 7` = draw 1px border.
    pub arg1: u8,
    /// Extended layout flags (`OGL2`): `bits 0..=1` `align` (`0=Left,1=Center,2=Right`),
    /// `bits 2..=3` `radius` (`0..=3` px), `bit 4` = `hidden` (`0=visible`),
    /// `bits 5..=7` = `page` (`0=All pages, 1..=7=Page 0..6`).
    pub arg2: u8,
    /// Draw Z-order (`0..=255`, ascending draw order).
    pub z_order: u8,
}

impl LcdWidget {
    pub const V1_WIRE_LEN: usize = 12;
    pub const WIRE_LEN: usize = 13;

    pub const fn empty() -> Self {
        Self { kind: 0, x: 0, y: 0, w: 0, h: 0, arg0: 0, arg1: 0, arg2: 0, z_order: 0 }
    }

    pub const fn new(
        kind: LcdWidgetKind,
        x: u16,
        y: u16,
        w: u16,
        h: u16,
        arg0: u8,
        arg1: u8,
    ) -> Self {
        Self { kind: kind as u8, x, y, w, h, arg0, arg1, arg2: 0, z_order: 0 }
    }

    pub const fn with_ext(mut self, arg2: u8, z_order: u8) -> Self {
        self.arg2 = arg2;
        self.z_order = z_order;
        self
    }

    #[inline] pub const fn color_idx(&self) -> u8 { self.arg1 & 0x0F }
    #[inline] pub const fn font_scale(&self) -> u8 { (self.arg1 >> 4) & 0x03 }
    #[inline] pub const fn has_fill(&self) -> bool { (self.arg1 & 0x40) != 0 }
    #[inline] pub const fn has_border(&self) -> bool { (self.arg1 & 0x80) != 0 }
    #[inline] pub const fn align(&self) -> u8 { self.arg2 & 0x03 }
    #[inline] pub const fn radius(&self) -> u8 { (self.arg2 >> 2) & 0x03 }
    #[inline] pub const fn is_visible(&self) -> bool { (self.arg2 & 0x10) == 0 }
    #[inline] pub const fn page(&self) -> u8 { (self.arg2 >> 5) & 0x07 }

    #[inline]
    pub fn set_visible(&mut self, visible: bool) {
        if visible {
            self.arg2 &= !0x10;
        } else {
            self.arg2 |= 0x10;
        }
    }

    #[inline]
    pub fn set_page(&mut self, page: u8) {
        self.arg2 = (self.arg2 & 0x1F) | ((page & 0x07) << 5);
    }

    #[inline]
    pub fn set_align(&mut self, align: u8) {
        self.arg2 = (self.arg2 & !0x03) | (align.min(2) & 0x03);
    }

    #[inline]
    pub fn set_radius(&mut self, radius: u8) {
        self.arg2 = (self.arg2 & !0x0C) | ((radius.min(3) & 0x03) << 2);
    }

    #[inline]
    pub fn set_font_scale(&mut self, scale: u8) {
        self.arg1 = (self.arg1 & !0x30) | ((scale.min(3) & 0x03) << 4);
    }

    #[inline]
    pub fn set_fill(&mut self, fill: bool) {
        if fill { self.arg1 |= 0x40; } else { self.arg1 &= !0x40; }
    }

    #[inline]
    pub fn set_border(&mut self, border: bool) {
        if border { self.arg1 |= 0x80; } else { self.arg1 &= !0x80; }
    }

    #[inline]
    pub fn set_color_idx(&mut self, color: u8) {
        self.arg1 = (self.arg1 & !0x0F) | (color & 0x0F);
    }

    #[inline]
    pub const fn visible_on_page(&self, active_page_0based: u8) -> bool {
        self.is_visible() && (self.page() == 0 || self.page() == active_page_0based.saturating_add(1))
    }
}

/// User-customizable `320×240` GP-150 screen layout (`CMD_CUSTOM_LCD_LAYOUT = 0x330E0`, `OGL3` `256 B` wire).
/// Targets one of 3 screens (`0 = Home`, `1 = FX Edit`, `2 = Stomp Deck / FSSD`).
/// `btn_map` remaps `[EDIT, PARA press, BACK, GLOBAL]` in `Custom` mode (`CustomBtnAction`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CustomLcdLayout {
    pub screen_id: u8,
    pub flags: u8,
    pub bg_rgb565: u16,
    pub accent_rgb565: u16,
    pub knob_targets: [u8; 3],
    pub custom_banner: [u8; 16],
    pub widget_count: u8,
    pub widgets: [LcdWidget; CUSTOM_LCD_MAX_WIDGETS],
    pub btn_map: [u8; 4],
}

impl Default for CustomLcdLayout {
    fn default() -> Self {
        Self::factory_template(0)
    }
}

impl CustomLcdLayout {
    pub const WIRE_LEN: usize = CUSTOM_LCD_WIRE_LEN;
    pub const V2_WIRE_LEN: usize = CUSTOM_LCD_V2_WIRE_LEN;
    pub const V1_WIRE_LEN: usize = CUSTOM_LCD_V1_WIRE_LEN;

    /// All-zero `const` constructor so bare-metal `FW_NODE` / `.sdram_bss` stays cleanly zero-init.
    pub const fn zeroed() -> Self {
        Self {
            screen_id: 0,
            flags: 0,
            bg_rgb565: 0,
            accent_rgb565: 0,
            knob_targets: [0; 3],
            custom_banner: [0; 16],
            widget_count: 0,
            widgets: [LcdWidget::empty(); CUSTOM_LCD_MAX_WIDGETS],
            btn_map: DEFAULT_CUSTOM_BTN_MAP,
        }
    }

    #[inline]
    pub const fn screen_enabled(&self) -> bool {
        (self.flags & CUSTOM_LCD_FLAG_ENABLED) != 0
    }

    #[inline]
    pub const fn activate_custom_view(&self) -> bool {
        (self.flags & CUSTOM_LCD_FLAG_ACTIVATE_VIEW) != 0
    }

    /// Clamps header fields, widget coordinates/dimensions to `320×240`, hides invalid kinds or
    /// zero-sized entries, and caps simultaneously visible `RotaryKnob` widgets to
    /// [`CUSTOM_LCD_MAX_ROTARY_KNOBS`].
    pub fn sanitize(&mut self) {
        self.screen_id = self.screen_id.min((CUSTOM_LCD_SCREEN_COUNT - 1) as u8);
        let cnt = (self.widget_count as usize).min(CUSTOM_LCD_MAX_WIDGETS);
        self.widget_count = cnt as u8;
        for t in &mut self.knob_targets {
            *t = (*t).min(QK_DIRECT_MAX);
        }
        for act in &mut self.btn_map {
            *act = CustomBtnAction::from_u8(*act) as u8;
        }
        let mut visible_knobs_per_page = [0usize; 7];
        for w in &mut self.widgets[..cnt] {
            if LcdWidgetKind::from_u8(w.kind).is_none() {
                w.kind = LcdWidgetKind::ShapePrim as u8;
                w.arg2 |= 0x10; // hidden
                w.w = 0;
                w.h = 0;
                continue;
            }
            if w.x >= 320 || w.y >= 240 || w.w == 0 || w.h == 0 {
                w.x = w.x.min(319);
                w.y = w.y.min(239);
                w.w = 0;
                w.h = 0;
                w.arg2 |= 0x10; // hidden
                continue;
            }
            w.w = w.w.min(320 - w.x);
            w.h = w.h.min(240 - w.y);
            if w.kind == LcdWidgetKind::RotaryKnob as u8 && w.is_visible() {
                let p = w.page();
                if p == 0 {
                    // Visible on all pages: hide only if any page would exceed the cap.
                    if visible_knobs_per_page.iter().any(|&c| c >= CUSTOM_LCD_MAX_ROTARY_KNOBS) {
                        w.arg2 |= 0x10; // hidden
                    } else {
                        for c in &mut visible_knobs_per_page {
                            *c += 1;
                        }
                    }
                } else {
                    let pi = (p as usize - 1).min(6);
                    if visible_knobs_per_page[pi] >= CUSTOM_LCD_MAX_ROTARY_KNOBS {
                        w.arg2 |= 0x10; // hidden
                    } else {
                        visible_knobs_per_page[pi] += 1;
                    }
                }
            }
        }
        for w in &mut self.widgets[cnt..] {
            *w = LcdWidget::empty();
        }
    }

    /// Returns default per-screen layout (`0=Home` enabled, `1=FX Edit` & `2=Stomp Deck` disabled until opted-in).
    pub fn default_for_screen(screen_id: u8) -> Self {
        let sid = screen_id.min((CUSTOM_LCD_SCREEN_COUNT - 1) as u8);
        let tpl = match sid {
            CUSTOM_LCD_SCREEN_FX_EDIT => 0,
            CUSTOM_LCD_SCREEN_STOMP => 4,
            _ => 0,
        };
        let mut l = Self::factory_template_for_screen(tpl, sid);
        l.flags = if sid == CUSTOM_LCD_SCREEN_HOME { CUSTOM_LCD_FLAG_ENABLED } else { 0 };
        l
    }

    /// Returns one of 7 crisp neutral trademark-free `320×240` starter templates for `screen_id` (`0..=2`):
    /// `0 = Compact 3-Knob`, `1 = Block Matrix`, `2 = FX Chain Grid`, `3 = Classic Rig`,
    /// `4 = Stage Deck`, `5 = Big Stage`, `6 = Blank Canvas`.
    pub fn factory_template_for_screen(idx: u8, screen_id: u8) -> Self {
        let mut l = Self::factory_template(idx);
        l.screen_id = screen_id.min((CUSTOM_LCD_SCREEN_COUNT - 1) as u8);
        l
    }

    /// Returns one of 7 crisp neutral trademark-free `320×240` starter templates (`screen_id = 0`):
    /// `0 = Compact 3-Knob`, `1 = Block Matrix`, `2 = FX Chain Grid`, `3 = Classic Rig`,
    /// `4 = Stage Deck`, `5 = Big Stage`, `6 = Blank Canvas`.
    pub fn factory_template(idx: u8) -> Self {
        const BG_DARK: u16 = 0x0842; // #0B0D12
        const ACCENT_CYAN: u16 = 0x053D; // #0EA5E9
        const ACCENT_ORANGE: u16 = 0xF2A3; // #F2541B
        let mut banner = [0u8; 16];
        let b = b"OPENGP150 LIVE";
        banner[..b.len()].copy_from_slice(b);

        let mut layout = Self {
            screen_id: CUSTOM_LCD_SCREEN_HOME,
            flags: CUSTOM_LCD_FLAG_ENABLED,
            bg_rgb565: BG_DARK,
            accent_rgb565: ACCENT_CYAN,
            knob_targets: DEFAULT_FSSD_QUICK_KNOBS,
            custom_banner: banner,
            widget_count: 0,
            widgets: [LcdWidget::empty(); CUSTOM_LCD_MAX_WIDGETS],
            btn_map: DEFAULT_CUSTOM_BTN_MAP,
        };
        let push = |l: &mut Self, mut w: LcdWidget| {
            let i = l.widget_count as usize;
            if i < CUSTOM_LCD_MAX_WIDGETS {
                if w.z_order == 0 {
                    w.z_order = i as u8;
                }
                l.widgets[i] = w;
                l.widget_count += 1;
            }
        };
        match idx {
            0 => {
                // 0: Compact 3-Knob (clean simplified rotary layout with page 1 & page 2 knobs)
                layout.knob_targets = [QK_GAIN, QK_AMP_VOL, QK_PVOL];
                push(&mut layout, LcdWidget::new(LcdWidgetKind::TopMeter, 0, 0, 320, 4, 0, 0));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::PresetTitle, 4, 6, 178, 22, 2, 0));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::ScenePills, 184, 6, 62, 22, 0, 0));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::StatusIcons, 248, 6, 68, 22, 0, 0));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::ActiveModel, 4, 34, 72, 140, 0, 0xC1));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::RotaryKnob, 82, 42, 74, 124, QK_GAIN, 0x82).with_ext(1 << 5, 5));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::RotaryKnob, 162, 42, 74, 124, QK_AMP_VOL, 0x81).with_ext(1 << 5, 6));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::RotaryKnob, 242, 42, 74, 124, QK_PVOL, 0x83).with_ext(1 << 5, 7));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::RotaryKnob, 82, 42, 74, 124, QK_AMP_BASS, 0x81).with_ext(2 << 5, 8));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::RotaryKnob, 162, 42, 74, 124, QK_AMP_MID, 0x81).with_ext(2 << 5, 9));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::RotaryKnob, 242, 42, 74, 124, QK_AMP_TREBLE, 0x81).with_ext(2 << 5, 10));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::SignalChain, 4, 182, 312, 54, 0, 0x80));
            }
            1 => {
                // 1: Block Matrix (6 parameter cards + active model + quick-knob dock)
                layout.knob_targets = [QK_GAIN, QK_AMP_MID, QK_DLY_MIX];
                push(&mut layout, LcdWidget::new(LcdWidgetKind::TopMeter, 0, 0, 320, 4, 0, 0));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::PresetTitle, 4, 8, 212, 24, 2, 0));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::StatusIcons, 218, 8, 98, 24, 0, 0));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::ActiveModel, 4, 36, 196, 24, 0, 0x81));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::BpmBadge, 204, 36, 112, 24, 0, 0x81));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::SingleParam, 4, 64, 100, 48, QK_GAIN, 0x82));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::SingleParam, 110, 64, 100, 48, QK_AMP_BASS, 0x81));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::SingleParam, 216, 64, 100, 48, QK_AMP_MID, 0x81));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::SingleParam, 4, 116, 100, 48, QK_AMP_TREBLE, 0x81));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::SingleParam, 110, 116, 100, 48, QK_DLY_MIX, 0x84));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::SingleParam, 216, 116, 100, 48, QK_RVB_MIX, 0x85));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::QuickKnobDock, 0, 176, 320, 64, 0, 0));
            }
            2 => {
                // 2: FX Chain Grid (2x6 icon grid + header + quick-knob dock)
                layout.knob_targets = DEFAULT_HOME_QUICK_KNOBS;
                push(&mut layout, LcdWidget::new(LcdWidgetKind::TopMeter, 0, 0, 320, 4, 0, 0));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::PresetTitle, 4, 8, 212, 24, 2, 0));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::StatusIcons, 218, 8, 98, 24, 0, 0));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::ScenePills, 4, 36, 192, 20, 0, 0));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::BpmBadge, 200, 36, 116, 20, 0, 0x81));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::SignalChain, 4, 60, 312, 112, 1, 0x80));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::QuickKnobDock, 0, 176, 320, 64, 2, 0));
            }
            3 => {
                // 3: Classic Rig
                layout.knob_targets = DEFAULT_HOME_QUICK_KNOBS;
                push(&mut layout, LcdWidget::new(LcdWidgetKind::PresetTitle, 4, 4, 212, 24, 2, 0));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::StatusIcons, 218, 4, 98, 24, 0, 0));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::BodyMeter, 4, 30, 312, 16, 0, 0));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::ExpVolBadge, 4, 48, 312, 16, 0, 0));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::SignalChain, 4, 66, 312, 92, 0, 0));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::QuickKnobDock, 0, 162, 320, 56, 1, 0));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::FooterHints, 0, 222, 320, 18, 0, 0));
            }
            4 => {
                // 4: Stage Deck
                layout.knob_targets = DEFAULT_FSSD_QUICK_KNOBS;
                push(&mut layout, LcdWidget::new(LcdWidgetKind::TopMeter, 0, 0, 320, 4, 0, 0));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::PresetTitle, 4, 8, 212, 26, 2, 0));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::StatusIcons, 218, 8, 98, 26, 0, 0));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::ScenePills, 4, 38, 312, 20, 0, 0));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::StompTiles, 4, 62, 312, 110, 0, 0));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::QuickKnobDock, 0, 176, 320, 64, 0, 0));
            }
            5 => {
                // 5: Big Stage
                layout.accent_rgb565 = ACCENT_ORANGE;
                layout.knob_targets = [QK_PVOL, QK_BPM, QK_GAIN];
                push(&mut layout, LcdWidget::new(LcdWidgetKind::TopMeter, 0, 0, 320, 4, 0, 0));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::BpmBadge, 4, 8, 100, 22, 0, 0x81));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::StatusIcons, 216, 8, 100, 22, 0, 0));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::PresetTitle, 4, 36, 312, 56, 3, 0x80));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::ScenePills, 4, 98, 312, 28, 0, 0));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::ActiveModel, 4, 132, 312, 38, 0, 0x82));
                push(&mut layout, LcdWidget::new(LcdWidgetKind::QuickKnobDock, 0, 176, 320, 64, 0, 0));
            }
            _ => {
                // 6: Blank Canvas
                layout.knob_targets = DEFAULT_FSSD_QUICK_KNOBS;
            }
        }
        layout.sanitize();
        layout
    }

    /// Encodes this layout in `OGL3` (`256 B`) multi-screen format including `btn_map[0..4]`.
    pub fn encode(&self, out: &mut [u8; CUSTOM_LCD_WIRE_LEN]) {
        out.fill(0);
        out[0..4].copy_from_slice(&CUSTOM_LCD_MAGIC);
        out[4] = CUSTOM_LCD_VERSION;
        self.write_v2_body(out);
        for i in 0..4 {
            out[250 + i] = CustomBtnAction::from_u8(self.btn_map[i]) as u8;
        }
        let crc = crc16_modbus(&out[0..254]);
        out[254..256].copy_from_slice(&crc.to_le_bytes());
    }

    /// Encodes this layout in legacy `OGL2` (`252 B`) format (for backward-compatibility tests).
    pub fn encode_v2(&self, out: &mut [u8; CUSTOM_LCD_V2_WIRE_LEN]) {
        out.fill(0);
        out[0..4].copy_from_slice(&CUSTOM_LCD_MAGIC_V2);
        out[4] = CUSTOM_LCD_VERSION_V2;
        self.write_v2_body(out);
        let crc = crc16_modbus(&out[0..250]);
        out[250..252].copy_from_slice(&crc.to_le_bytes());
    }

    fn write_v2_body(&self, out: &mut [u8]) {
        out[5] = self.screen_id.min((CUSTOM_LCD_SCREEN_COUNT - 1) as u8);
        out[6] = self.flags;
        out[7..9].copy_from_slice(&self.bg_rgb565.to_le_bytes());
        out[9..11].copy_from_slice(&self.accent_rgb565.to_le_bytes());
        for i in 0..3 {
            out[11 + i] = self.knob_targets[i].min(QK_DIRECT_MAX);
        }
        out[14..30].copy_from_slice(&self.custom_banner);
        let cnt = (self.widget_count as usize).min(CUSTOM_LCD_MAX_WIDGETS);
        out[30] = cnt as u8;
        for i in 0..CUSTOM_LCD_MAX_WIDGETS {
            let base = 31 + i * LcdWidget::WIRE_LEN;
            let w = if i < cnt { self.widgets[i] } else { LcdWidget::empty() };
            out[base] = w.kind.min((LcdWidgetKind::COUNT - 1) as u8);
            out[base + 1..base + 3].copy_from_slice(&w.x.to_le_bytes());
            out[base + 3..base + 5].copy_from_slice(&w.y.to_le_bytes());
            out[base + 5..base + 7].copy_from_slice(&w.w.to_le_bytes());
            out[base + 7..base + 9].copy_from_slice(&w.h.to_le_bytes());
            out[base + 9] = w.arg0;
            out[base + 10] = w.arg1;
            out[base + 11] = w.arg2;
            out[base + 12] = w.z_order;
        }
    }

    /// Encodes this layout in legacy `OGL1` (`223 B`) format (for backward-compatibility tests).
    pub fn encode_v1(&self, out: &mut [u8; CUSTOM_LCD_V1_WIRE_LEN]) {
        out.fill(0);
        out[0..4].copy_from_slice(&CUSTOM_LCD_MAGIC_V1);
        out[4] = CUSTOM_LCD_VERSION_V1;
        out[5..7].copy_from_slice(&self.bg_rgb565.to_le_bytes());
        out[7..9].copy_from_slice(&self.accent_rgb565.to_le_bytes());
        for i in 0..3 {
            out[9 + i] = self.knob_targets[i].min(QK_DIRECT_MAX);
        }
        out[12..28].copy_from_slice(&self.custom_banner);
        let cnt = (self.widget_count as usize).min(CUSTOM_LCD_MAX_WIDGETS);
        out[28] = cnt as u8;
        for i in 0..CUSTOM_LCD_MAX_WIDGETS {
            let base = 29 + i * LcdWidget::V1_WIRE_LEN;
            let w = if i < cnt { self.widgets[i] } else { LcdWidget::empty() };
            out[base] = w.kind.min(14);
            out[base + 1..base + 3].copy_from_slice(&w.x.to_le_bytes());
            out[base + 3..base + 5].copy_from_slice(&w.y.to_le_bytes());
            out[base + 5..base + 7].copy_from_slice(&w.w.to_le_bytes());
            out[base + 7..base + 9].copy_from_slice(&w.h.to_le_bytes());
            out[base + 9] = w.arg0;
            out[base + 10] = w.arg1;
            out[base + 11] = 0;
        }
        let crc = crc16_modbus(&out[0..221]);
        out[221..223].copy_from_slice(&crc.to_le_bytes());
    }

    /// Decodes `OGL3` (`256 B`), legacy `OGL2` (`252 B`, default `btn_map`), OR legacy `OGL1` (`223 B`, Screen 0 enabled + default `btn_map`).
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let is_v3 = bytes.len() >= CUSTOM_LCD_V3_WIRE_LEN
            && bytes[0..4] == CUSTOM_LCD_MAGIC
            && bytes[4] == CUSTOM_LCD_VERSION;
        let is_v2 = bytes.len() >= CUSTOM_LCD_V2_WIRE_LEN
            && bytes[0..4] == CUSTOM_LCD_MAGIC_V2
            && bytes[4] == CUSTOM_LCD_VERSION_V2;
        if is_v3 || is_v2 {
            let (crc_off, btn_map) = if is_v3 {
                (
                    254usize,
                    [
                        CustomBtnAction::from_u8(bytes[250]) as u8,
                        CustomBtnAction::from_u8(bytes[251]) as u8,
                        CustomBtnAction::from_u8(bytes[252]) as u8,
                        CustomBtnAction::from_u8(bytes[253]) as u8,
                    ],
                )
            } else {
                (250usize, DEFAULT_CUSTOM_BTN_MAP)
            };
            let expected_crc = u16::from_le_bytes([bytes[crc_off], bytes[crc_off + 1]]);
            if crc16_modbus(&bytes[0..crc_off]) != expected_crc {
                return None;
            }
            let cnt = bytes[30] as usize;
            if cnt > CUSTOM_LCD_MAX_WIDGETS {
                return None;
            }
            let mut custom_banner = [0u8; 16];
            custom_banner.copy_from_slice(&bytes[14..30]);
            let mut widgets = [LcdWidget::empty(); CUSTOM_LCD_MAX_WIDGETS];
            for (i, dst) in widgets.iter_mut().enumerate().take(cnt) {
                let base = 31 + i * LcdWidget::WIRE_LEN;
                let kind = bytes[base];
                LcdWidgetKind::from_u8(kind)?;
                *dst = LcdWidget {
                    kind,
                    x: u16::from_le_bytes([bytes[base + 1], bytes[base + 2]]),
                    y: u16::from_le_bytes([bytes[base + 3], bytes[base + 4]]),
                    w: u16::from_le_bytes([bytes[base + 5], bytes[base + 6]]),
                    h: u16::from_le_bytes([bytes[base + 7], bytes[base + 8]]),
                    arg0: bytes[base + 9],
                    arg1: bytes[base + 10],
                    arg2: bytes[base + 11],
                    z_order: bytes[base + 12],
                };
            }
            let mut layout = Self {
                screen_id: bytes[5].min((CUSTOM_LCD_SCREEN_COUNT - 1) as u8),
                flags: bytes[6],
                bg_rgb565: u16::from_le_bytes([bytes[7], bytes[8]]),
                accent_rgb565: u16::from_le_bytes([bytes[9], bytes[10]]),
                knob_targets: [
                    bytes[11].min(QK_DIRECT_MAX),
                    bytes[12].min(QK_DIRECT_MAX),
                    bytes[13].min(QK_DIRECT_MAX),
                ],
                custom_banner,
                widget_count: cnt as u8,
                widgets,
                btn_map,
            };
            layout.sanitize();
            return Some(layout);
        }

        // Legacy v1 `OGL1` (`223 B`) backward-compatible decode -> Screen 0 enabled.
        if bytes.len() < CUSTOM_LCD_V1_WIRE_LEN
            || bytes[0..4] != CUSTOM_LCD_MAGIC_V1
            || bytes[4] != CUSTOM_LCD_VERSION_V1
        {
            return None;
        }
        let expected_crc = u16::from_le_bytes([bytes[221], bytes[222]]);
        if crc16_modbus(&bytes[0..221]) != expected_crc {
            return None;
        }
        let cnt = bytes[28] as usize;
        if cnt > CUSTOM_LCD_MAX_WIDGETS {
            return None;
        }
        let mut custom_banner = [0u8; 16];
        custom_banner.copy_from_slice(&bytes[12..28]);
        let mut widgets = [LcdWidget::empty(); CUSTOM_LCD_MAX_WIDGETS];
        for (i, dst) in widgets.iter_mut().enumerate().take(cnt) {
            let base = 29 + i * LcdWidget::V1_WIRE_LEN;
            let kind = bytes[base];
            LcdWidgetKind::from_u8(kind)?;
            *dst = LcdWidget {
                kind,
                x: u16::from_le_bytes([bytes[base + 1], bytes[base + 2]]),
                y: u16::from_le_bytes([bytes[base + 3], bytes[base + 4]]),
                w: u16::from_le_bytes([bytes[base + 5], bytes[base + 6]]),
                h: u16::from_le_bytes([bytes[base + 7], bytes[base + 8]]),
                arg0: bytes[base + 9],
                arg1: bytes[base + 10],
                arg2: 0,
                z_order: i as u8,
            };
        }
        let mut layout = Self {
            screen_id: CUSTOM_LCD_SCREEN_HOME,
            flags: CUSTOM_LCD_FLAG_ENABLED,
            bg_rgb565: u16::from_le_bytes([bytes[5], bytes[6]]),
            accent_rgb565: u16::from_le_bytes([bytes[7], bytes[8]]),
            knob_targets: [
                bytes[9].min(QK_DIRECT_MAX),
                bytes[10].min(QK_DIRECT_MAX),
                bytes[11].min(QK_DIRECT_MAX),
            ],
            custom_banner,
            widget_count: cnt as u8,
            widgets,
            btn_map: DEFAULT_CUSTOM_BTN_MAP,
        };
        layout.sanitize();
        Some(layout)
    }

    /// Lightweight 32-bit digest for LCD dirty tracking without copying 256 B onto the stack.
    pub fn content_hash(&self) -> u32 {
        let mut h: u32 = 0x811C_9DC5;
        let mix = |h: &mut u32, b: u8| {
            *h ^= b as u32;
            *h = h.wrapping_mul(0x0100_0193);
        };
        mix(&mut h, self.screen_id);
        mix(&mut h, self.flags);
        for b in self.btn_map { mix(&mut h, b); }
        for b in self.bg_rgb565.to_le_bytes() { mix(&mut h, b); }
        for b in self.accent_rgb565.to_le_bytes() { mix(&mut h, b); }
        for b in self.knob_targets { mix(&mut h, b); }
        for b in self.custom_banner { mix(&mut h, b); }
        let cnt = (self.widget_count as usize).min(CUSTOM_LCD_MAX_WIDGETS);
        mix(&mut h, cnt as u8);
        for w in &self.widgets[..cnt] {
            mix(&mut h, w.kind);
            for b in w.x.to_le_bytes() { mix(&mut h, b); }
            for b in w.y.to_le_bytes() { mix(&mut h, b); }
            for b in w.w.to_le_bytes() { mix(&mut h, b); }
            for b in w.h.to_le_bytes() { mix(&mut h, b); }
            mix(&mut h, w.arg0);
            mix(&mut h, w.arg1);
            mix(&mut h, w.arg2);
            mix(&mut h, w.z_order);
        }
        h
    }
}

/// One band of the 4-band global parametric equalizer (`freq_hz`, `gain_db10`, `q_x10`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GlobalEqBand {
    /// Center/corner frequency in Hz (`20..=20000`).
    pub freq_hz: u16,
    /// Gain in tenths of a dB (`-120..=+120`, corresponding to `-12.0..=+12.0 dB`).
    pub gain_db10: i16,
    /// Quality factor * 10 (`3..=100`, corresponding to `Q 0.3..=10.0`).
    pub q_x10: u8,
}

impl GlobalEqBand {
    pub const fn default_bands() -> [Self; 4] {
        [
            Self { freq_hz: 100, gain_db10: 0, q_x10: 10 },
            Self { freq_hz: 400, gain_db10: 0, q_x10: 14 },
            Self { freq_hz: 1600, gain_db10: 0, q_x10: 14 },
            Self { freq_hz: 5000, gain_db10: 0, q_x10: 10 },
        ]
    }
}

/// Device-wide GP-150 I/O, EQ, USB, MIDI & Expression settings (`CMD_CUSTOM_GLOBAL` 0x330F3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GlobalSettings {
    pub input_level_db: i8,
    pub output_vol: u8,
    pub no_cab_left: bool,
    pub no_cab_right: bool,
    pub usb_audio_vol: u8,
    pub usb_rec_vol: u8,
    pub usb_mode: u8, // 0=Normal, 1=Dry, 2=Reamp, 3=FX Loop
    pub bt_vol: u8,
    pub midi_channel: u8,   // 0=Omni, 1..=16
    pub midi_in_source: u8, // 0=TRS, 1=USB, 2=BLE, 3=All (USB+BLE+TRS)
    pub midi_cc_profile: u8, // 0=Factory CC Map, 1=Custom
    pub eq_enabled: bool,
    pub eq_post: bool,
    pub eq_low_cut_hz: u16,  // 0=Off, else 20..=500 Hz
    pub eq_high_cut_hz: u16, // 0=Off, else 2000..=20000 Hz
    pub eq_band_types: u8,   // bit0: Band 1 (0=LowShelf, 1=Peak); bit1: Band 4 (0=HighShelf, 1=Peak)
    pub eq_bands: [GlobalEqBand; 4],
    pub hp_mode: u8,    // 0=TRS, 1=TRRS
    pub main_out_mode: u8, // 0=Stereo, 1=Mono Sum (L+R), 2=Left Only
    pub usb_charge: u8, // 0=Charge, 1=No Power, 2=Reverse
    pub exp_cal_min: u16,
    pub exp_cal_max: u16,
    pub exp_target: u8, // 0=Preset, 1=Wah Pos, 2=Vol Block, 3=Out Vol, 4=Amp Gain, 5=Delay Mix, 6=Off, 7=Pitch Bend
    pub exp1_b_target: u8, // 0=Preset, 1=Wah Pos, 2=Vol Block, 3=Out Vol, 4=Amp Gain, 5=Delay Mix, 6=Off, 7=Pitch Bend
    pub cpu_mode: u8,   // 0=Auto (528-792), 1=Eco (528), 2=Stock (600), 3=Boost (720), 4=Turbo (792), 5=Extreme (864)
    pub lcd_brightness: u8, // 10..=100 (%)
    pub exp_source: u8,     // 0=Built-In, 1=Ext EXP, 2=Both
    pub ext_jack_mode: u8,  // 0=Dual FS, 1=Ext EXP, 2=TRS MIDI
    pub exp2_target: u8,    // 0=Preset, 1=Wah Pos, 2=Vol Block, 3=Out Vol, 4=Amp Gain, 5=Delay Mix, 6=Off, 7=Pitch Bend
    pub exp2_cal_min: u16,
    pub exp2_cal_max: u16,
    pub exp_curve: u8,           // 0=Linear, 1=Log, 2=Exp, 3=S-Curve
    pub exp_invert: bool,        // true = flip Heel/Toe polarity
    pub exp_auto_engage: u8,     // 0=Off, 1..=100 auto-engage threshold %
    pub exp2_auto_engage: u8,    // 0=Off, 1..=100 EXP2 auto-engage threshold % (default 5)
    pub footswitch_mode: u8,     // 0=Patch, 1=Stomp, 2=Scenes, 3=Hybrid (Preset/Scene)
    pub midi_tx_feedback: bool,  // Send CC/PC feedback on stomp/preset changes
    pub midi_clock_sync: bool,   // Lock preset/delay BPM to incoming MIDI Clock (0xF8)
    pub auto_save_preset: bool,  // Automatically save dirty preset edits on preset switch
    pub fine_param_step: bool,   // False = Normal (1.0) encoder/UI step, True = Extra-Fine (0.1) step
    pub global_cc_vol: u8,       // 0..=127 or 0xFF=Off (Global Output Volume CC#)
    pub global_cc_gain: u8,      // 0..=127 or 0xFF=Off (Global Input Gain CC#)
    pub global_cc_stomp_mode: u8,// 0..=127 or 0xFF=Off (Toggle Patch/Stomp Mode CC#)
    pub exp1_toe_thresh: u8,     // 0=Off, 1..=100 heavy toe-press sensitivity for EXP 1-A/1-B switch
    pub exp1_toe_cal_raw: u16,   // Calibrated "Press strongly" ADC value (0 = auto-derive from cal min/max)
    pub ir_taps_pref: u8,        // Persistent global Cab IR window: 0=512, 1=1024, 2=2048
    pub scene_led_colors: [u8; 4], // Per-scene HW FS LED colors (0=Auto, 1=Red, 2=Green, 3=Amber, 4=Blue, 5=Magenta, 6=Cyan, 7=White)
    pub reamp_dry_monitor: bool, // Allow dry guitar monitoring when USB Re-Amp host playback is idle
    pub preset_spillover: bool,  // Preserve decaying DLY/RVB tails across preset changes
    pub exp1_auto_engage_mode: u8, // 0=Off, 1=Heel-Off, 2=Toe-Off
    pub exp2_auto_engage_mode: u8, // 0=Off, 1=Heel-Off, 2=Toe-Off
    pub exp_disengage_delay_10ms: u8, // 25..=60 (250..=600 ms disengage delay)
    pub exp_auto_deadzone: u8,   // 2..=20 (%)
    pub active_setlist_idx: u8,  // 0..=7
    pub active_song_idx: u8,     // 0..=31
    pub setlist_in_cycle: bool,  // Include Setlist mode in Hold FS B cycle
    pub drum_phones_only: bool,  // Mute drums on main output when headphones are unplugged
    pub looper_bar_sync: bool,   // Bar-quantize looper Rec/Stop to Drum Machine downbeat
    pub drum_tone: u8,           // 0..=100 Drum EQ tilt (50=flat)
    pub trrs_mic_enabled: bool,  // Enable TRRS headset mic input (SAI1 RX DATA02)
    pub trrs_mic_vol: u8,        // 0..=100 TRRS headset mic volume (default 80)
    pub trrs_mic_route: u8,      // 0=Phone/Cam, 1=Monitor Live, 2=USB Ch 3-4 Only
    pub startup_view: u8,        // 0=Original (2x6 chain), 1=Simplified (rotary, default), 2=Custom
    pub fssd_quick_knobs: [u8; 3], // Customizable K1..K3 targets on Simplified (FSSD) screen (`0..=235`)
    pub home_quick_knobs: [u8; 3], // Customizable K1..K3 targets on Original (2x6 chain) screen (`0..=235`)
    pub fs_ab_hold_mode: u8,     // 0=Direct Looper (default), 1=Cycle Modes (Stomp->Scene->Preset->Looper)
    pub enabled_fs_modes: u8,    // 5-bit mask: bit0=Preset, bit1=Stomp, bit2=Scene, bit3=Hybrid, bit4=Setlist (default 0x1F)
    pub hybrid_layout: u8,       // 0=Classic, 1=Preset-First, 2=Scene+Preset
    pub adc_input_mode: u8,      // 0=Dual ADC Auto, 1=Left ADC Only (0 dB), 2=Right ADC Only (+20 dB)
}

impl Default for GlobalSettings {
    fn default() -> Self {
        Self::defaults()
    }
}

/// Applies the configured expression pedal response curve (`0=Linear, 1=Log, 2=Exp, 3=S-Curve`)
/// and optional polarity inversion to a normalized `0.0..=1.0` pedal position.
#[inline]
pub fn apply_exp_curve(norm: f32, curve: u8, invert: bool) -> f32 {
    let mut x = norm.clamp(0.0, 1.0);
    if invert {
        x = 1.0 - x;
    }
    match curve {
        1 => {
            // Audio Logarithmic (smooth early swell, finer control near heel)
            let x2 = x * x;
            (0.25 * x + 0.75 * x2 * x).clamp(0.0, 1.0)
        }
        2 => {
            // Exponential / Fast-rise (fast swell near heel, fine control near toe)
            let inv = 1.0 - x;
            (1.0 - inv * inv * inv).clamp(0.0, 1.0)
        }
        3 => {
            // Smooth S-Curve (Hermite smoothstep: gentle heel & toe, responsive mid-sweep)
            (x * x * (3.0 - 2.0 * x)).clamp(0.0, 1.0)
        }
        _ => x,
    }
}

/// Recommends an absolute software input gain trim (`-20..=+12 dB`) from a raw pre-trim ADC peak,
/// targeting `-6.0 dBFS` peak headroom. Leaves `fallback_trim_db` unchanged when `< -60 dBFS`.
pub fn recommend_gain_calibration_db(raw_adc_peak: f32, fallback_trim_db: i8) -> i8 {
    if !raw_adc_peak.is_finite() || raw_adc_peak < 0.001 {
        return fallback_trim_db.clamp(-20, 12);
    }
    let pk = raw_adc_peak.clamp(0.001, 4.0);
    let bits = pk.to_bits();
    let exp = ((bits >> 23) & 0xFF) as i32 - 127;
    let m = f32::from_bits((bits & 0x007F_FFFF) | 0x3F80_0000);
    let t = (m - 1.0) / (m + 1.0);
    let t2 = t * t;
    let log2_pk = exp as f32 + t * (2.885_39 + t2 * (0.961_796_7 + 0.577_078 * t2));
    let db = log2_pk * 6.020_6;
    let target = -6.0 - db;
    let rounded = if target >= 0.0 {
        (target + 0.5) as i32
    } else {
        (target - 0.5) as i32
    };
    rounded.clamp(-20, 12) as i8
}

/// Recommends a hardware input trim (`-20..=+12 dB`) targeting `-6.0 dBFS` peak headroom.
/// Leaves `current_trim_db` unchanged when signal peak is below `-60 dBFS` (`< 0.001`).
pub fn recommend_input_trim_db(peak_linear: f32, current_trim_db: i8) -> i8 {
    if !peak_linear.is_finite() || peak_linear < 0.001 {
        return current_trim_db.clamp(-20, 12);
    }
    let pk = peak_linear.clamp(0.001, 4.0);
    // Approximate 20 * log10(pk) using IEEE-754 exponent + rational mantissa log2 (no_std).
    let bits = pk.to_bits();
    let exp = ((bits >> 23) & 0xFF) as i32 - 127;
    let m = f32::from_bits((bits & 0x007F_FFFF) | 0x3F80_0000);
    let t = (m - 1.0) / (m + 1.0);
    let t2 = t * t;
    let log2_pk = exp as f32 + t * (2.885_39 + t2 * (0.961_796_7 + 0.577_078 * t2));
    let db = log2_pk * 6.020_6;
    let delta = -6.0 - db;
    let rounded = if delta >= 0.0 {
        (delta + 0.5) as i32
    } else {
        (delta - 0.5) as i32
    };
    (current_trim_db as i32 + rounded).clamp(-20, 12) as i8
}

impl GlobalSettings {
    pub const WIRE_LEN: usize = 91;

    pub const fn zeroed() -> Self {
        Self {
            input_level_db: 0,
            output_vol: 0,
            no_cab_left: false,
            no_cab_right: false,
            usb_audio_vol: 0,
            usb_rec_vol: 0,
            usb_mode: 0,
            bt_vol: 0,
            midi_channel: 0,
            midi_in_source: 0,
            midi_cc_profile: 0,
            eq_enabled: false,
            eq_post: false,
            eq_low_cut_hz: 0,
            eq_high_cut_hz: 0,
            eq_band_types: 0,
            eq_bands: GlobalEqBand::default_bands(),
            hp_mode: 0,
            main_out_mode: 0,
            usb_charge: 0,
            exp_cal_min: 0,
            exp_cal_max: 0,
            exp_target: 0,
            exp1_b_target: 1,
            cpu_mode: CpuMode::Auto as u8,
            lcd_brightness: 0,
            exp_source: 0,
            ext_jack_mode: 0,
            exp2_target: 0,
            exp2_cal_min: 0,
            exp2_cal_max: 0,
            exp_curve: 0,
            exp_invert: false,
            exp_auto_engage: 0,
            exp2_auto_engage: 0,
            footswitch_mode: 0,
            midi_tx_feedback: false,
            midi_clock_sync: false,
            auto_save_preset: false,
            fine_param_step: false,
            global_cc_vol: 0xFF,
            global_cc_gain: 0xFF,
            global_cc_stomp_mode: 0xFF,
            exp1_toe_thresh: 0,
            exp1_toe_cal_raw: 0,
            ir_taps_pref: 0,
            scene_led_colors: [2, 3, 5, 6],
            reamp_dry_monitor: false,
            preset_spillover: false,
            exp1_auto_engage_mode: 0,
            exp2_auto_engage_mode: 0,
            exp_disengage_delay_10ms: 35,
            exp_auto_deadzone: 6,
            active_setlist_idx: 0,
            active_song_idx: 0,
            setlist_in_cycle: false,
            drum_phones_only: false,
            looper_bar_sync: false,
            drum_tone: 50,
            trrs_mic_enabled: false,
            trrs_mic_vol: 0,
            trrs_mic_route: TRRS_MIC_ROUTE_PHONE_CAM,
            startup_view: STARTUP_VIEW_RIG_VIEW,
            fssd_quick_knobs: DEFAULT_FSSD_QUICK_KNOBS,
            home_quick_knobs: DEFAULT_HOME_QUICK_KNOBS,
            fs_ab_hold_mode: FS_AB_HOLD_DIRECT_LOOPER,
            enabled_fs_modes: DEFAULT_ENABLED_FS_MODES,
            hybrid_layout: HYBRID_LAYOUT_CLASSIC,
            adc_input_mode: ADC_INPUT_MODE_DUAL_AUTO,
        }
    }

    pub const fn defaults() -> Self {
        Self {
            input_level_db: 0,
            output_vol: 80,
            no_cab_left: false,
            no_cab_right: false,
            usb_audio_vol: 80,
            usb_rec_vol: 80,
            usb_mode: 0,
            bt_vol: 80,
            midi_channel: 0,
            midi_in_source: 3, // All (USB + BLE + TRS)
            midi_cc_profile: 0,
            eq_enabled: false,
            eq_post: true,
            eq_low_cut_hz: 0,
            eq_high_cut_hz: 0,
            eq_band_types: 0,
            eq_bands: GlobalEqBand::default_bands(),
            hp_mode: 0,
            main_out_mode: 0,
            usb_charge: 0,
            exp_cal_min: 32,
            exp_cal_max: 4060,
            exp_target: 0,
            exp1_b_target: 1,
            cpu_mode: CpuMode::Auto as u8,
            lcd_brightness: 75,
            exp_source: 0,
            ext_jack_mode: 0,
            exp2_target: 0,
            exp2_cal_min: 32,
            exp2_cal_max: 4060,
            exp_curve: 0,
            exp_invert: false,
            exp_auto_engage: 0,
            exp2_auto_engage: 5,
            footswitch_mode: 0,
            midi_tx_feedback: true,
            midi_clock_sync: true,
            auto_save_preset: false,
            fine_param_step: false,
            global_cc_vol: 0xFF,
            global_cc_gain: 0xFF,
            global_cc_stomp_mode: 0xFF,
            exp1_toe_thresh: 60,
            exp1_toe_cal_raw: 0,
            ir_taps_pref: 0,
            scene_led_colors: [2, 3, 5, 6], // Green, Amber, Magenta, Cyan
            reamp_dry_monitor: false,
            preset_spillover: false,
            exp1_auto_engage_mode: 0,
            exp2_auto_engage_mode: 0,
            exp_disengage_delay_10ms: 35,
            exp_auto_deadzone: 6,
            active_setlist_idx: 0,
            active_song_idx: 0,
            setlist_in_cycle: false,
            drum_phones_only: false,
            looper_bar_sync: false,
            drum_tone: 50,
            trrs_mic_enabled: false,
            trrs_mic_vol: 80,
            trrs_mic_route: TRRS_MIC_ROUTE_PHONE_CAM,
            startup_view: STARTUP_VIEW_SIMPLIFIED,
            fssd_quick_knobs: DEFAULT_FSSD_QUICK_KNOBS,
            home_quick_knobs: DEFAULT_HOME_QUICK_KNOBS,
            fs_ab_hold_mode: FS_AB_HOLD_DIRECT_LOOPER,
            enabled_fs_modes: DEFAULT_ENABLED_FS_MODES,
            hybrid_layout: HYBRID_LAYOUT_CLASSIC,
            adc_input_mode: ADC_INPUT_MODE_DUAL_AUTO,
        }
    }

    pub fn encode(&self, out: &mut [u8; Self::WIRE_LEN]) {
        out.fill(0);
        out[0] = self.input_level_db as u8;
        out[1] = self.output_vol.min(100);
        out[2] = u8::from(self.no_cab_left);
        out[3] = u8::from(self.no_cab_right);
        out[4] = self.usb_audio_vol.min(100);
        out[5] = self.usb_rec_vol.min(100);
        out[6] = self.usb_mode.min(USB_MODE_FX_LOOP);
        out[7] = self.bt_vol.min(100);
        out[8] = self.midi_channel.min(16);
        out[9] = self.midi_in_source.min(3);
        out[10] = u8::from(self.eq_enabled);
        out[11] = u8::from(self.eq_post);
        out[12] = self.main_out_mode.min(2);
        out[13] = self.midi_cc_profile.min(1);
        out[14] = 0;
        out[15] = self.hp_mode.min(1);
        out[16..18].copy_from_slice(&self.exp_cal_min.to_le_bytes());
        out[18..20].copy_from_slice(&self.exp_cal_max.to_le_bytes());
        out[20] = self.usb_charge.min(2);
        // Pack exp_target in bits 0..=3 and (exp1_b_target + 1) in bits 4..=7 (0 => legacy default Wah Pos).
        out[21] = (self.exp_target.min(7)) | ((self.exp1_b_target.min(7) + 1) << 4);
        out[22] = self.cpu_mode.min(5);
        out[23] = self.lcd_brightness.clamp(10, 100);
        out[24] = self.exp_source.min(2);
        out[25] = self.ext_jack_mode.min(2);
        out[26] = self.exp2_target.min(7);
        out[27..29].copy_from_slice(&self.exp2_cal_min.min(4095).to_le_bytes());
        out[29..31].copy_from_slice(&self.exp2_cal_max.min(4095).to_le_bytes());
        out[31] = self.exp_curve.min(3);
        out[32] = u8::from(self.exp_invert);
        out[33] = self.exp_auto_engage.min(100);
        out[34] = self.footswitch_mode.min(4);
        out[35] = u8::from(self.midi_tx_feedback);
        out[36] = u8::from(self.midi_clock_sync);
        out[37] = if self.global_cc_vol == 0xFF { 0xFF } else { self.global_cc_vol & 0x7F };
        out[38] = if self.global_cc_gain == 0xFF { 0xFF } else { self.global_cc_gain & 0x7F };
        out[39] = if self.global_cc_stomp_mode == 0xFF { 0xFF } else { self.global_cc_stomp_mode & 0x7F };
        let lcut = if self.eq_low_cut_hz == 0 { 0 } else { self.eq_low_cut_hz.clamp(20, 500) };
        let hcut = if self.eq_high_cut_hz == 0 { 0 } else { self.eq_high_cut_hz.clamp(2000, 20000) };
        out[40..42].copy_from_slice(&lcut.to_le_bytes());
        out[42..44].copy_from_slice(&hcut.to_le_bytes());
        out[44] = self.eq_band_types & 0x03;
        for (i, band) in self.eq_bands.iter().enumerate() {
            let base = 45 + i * 4;
            let f = band.freq_hz.clamp(20, 20000);
            let g = band.gain_db10.clamp(-120, 120) as i8 as u8;
            let q = band.q_x10.clamp(3, 100);
            out[base..base + 2].copy_from_slice(&f.to_le_bytes());
            out[base + 2] = g;
            out[base + 3] = q;
        }
        out[61] = u8::from(self.auto_save_preset);
        out[62] = u8::from(self.fine_param_step);
        out[63] = if self.exp2_auto_engage == 0 {
            0xFF
        } else {
            self.exp2_auto_engage.min(100)
        };
        out[64] = if self.exp1_toe_thresh == 0 {
            0xFF
        } else {
            self.exp1_toe_thresh.min(100)
        };
        out[65..67].copy_from_slice(&self.exp1_toe_cal_raw.min(4095).to_le_bytes());
        out[67] = self.ir_taps_pref.min(2);
        out[68] = (self.scene_led_colors[0].min(FS_LED_MAX)) | ((self.scene_led_colors[1].min(FS_LED_MAX)) << 4);
        out[69] = (self.scene_led_colors[2].min(FS_LED_MAX)) | ((self.scene_led_colors[3].min(FS_LED_MAX)) << 4);
        out[70] = u8::from(self.reamp_dry_monitor)
            | (u8::from(self.preset_spillover) << 1)
            | ((self.exp1_auto_engage_mode.min(2)) << 2)
            | ((self.exp2_auto_engage_mode.min(2)) << 4)
            | (u8::from(self.drum_phones_only) << 6)
            | (u8::from(self.looper_bar_sync) << 7);
        out[71] = self.exp_disengage_delay_10ms.clamp(25, 60);
        out[72] = self.exp_auto_deadzone.clamp(2, 20);
        out[73] = self.active_setlist_idx.min((SETLIST_COUNT - 1) as u8);
        out[74] = self.active_song_idx.min((SETLIST_MAX_SONGS - 1) as u8);
        out[75] = u8::from(self.setlist_in_cycle);
        out[76] = self.drum_tone.min(100);
        out[77] = u8::from(self.trrs_mic_enabled);
        out[78] = self.trrs_mic_vol.min(100) + 1;
        out[79] = self.trrs_mic_route.min(TRRS_MIC_ROUTE_USB_34);
        out[80] = self.startup_view.min(STARTUP_VIEW_CUSTOM);
        for i in 0..3 {
            out[81 + i] = self.fssd_quick_knobs[i].min(QK_DIRECT_MAX) + 1;
            out[84 + i] = self.home_quick_knobs[i].min(QK_DIRECT_MAX) + 1;
        }
        out[87] = self.fs_ab_hold_mode.min(FS_AB_HOLD_CYCLE_MODES);
        let mask = self.enabled_fs_modes & DEFAULT_ENABLED_FS_MODES;
        out[88] = if mask == 0 { 0x01 } else { mask };
        out[89] = self.hybrid_layout.min(HYBRID_LAYOUT_SCENE_PRESET);
        out[90] = self.adc_input_mode.min(ADC_INPUT_MODE_RIGHT_20DB);
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 21 {
            return None;
        }
        let raw_brt = bytes.get(23).copied().unwrap_or(0);
        let lcd_brightness = if raw_brt == 0 {
            75
        } else {
            raw_brt.clamp(10, 100)
        };
        let raw_e2_min = if bytes.len() >= 29 {
            u16::from_le_bytes([bytes[27], bytes[28]])
        } else {
            0
        };
        let raw_e2_max = if bytes.len() >= 31 {
            u16::from_le_bytes([bytes[29], bytes[30]])
        } else {
            0
        };
        let (exp2_cal_min, exp2_cal_max) = if raw_e2_min == 0 && raw_e2_max == 0 {
            (32, 4060)
        } else {
            (raw_e2_min.min(4095), raw_e2_max.min(4095))
        };
        let cc_opt = |idx: usize| -> u8 {
            match bytes.get(idx).copied() {
                None | Some(0xFF) => 0xFF,
                Some(v) => v & 0x7F,
            }
        };
        let (eq_low_cut_hz, eq_high_cut_hz, eq_band_types, eq_bands) = if bytes.len() >= 61 {
            let lcut_raw = u16::from_le_bytes([bytes[40], bytes[41]]);
            let hcut_raw = u16::from_le_bytes([bytes[42], bytes[43]]);
            let lcut = if lcut_raw == 0 { 0 } else { lcut_raw.clamp(20, 500) };
            let hcut = if hcut_raw == 0 { 0 } else { hcut_raw.clamp(2000, 20000) };
            let btypes = bytes[44] & 0x03;
            let mut bands = GlobalEqBand::default_bands();
            for (i, band) in bands.iter_mut().enumerate() {
                let base = 45 + i * 4;
                let f = u16::from_le_bytes([bytes[base], bytes[base + 1]]).clamp(20, 20000);
                let g = ((bytes[base + 2] as i8) as i16).clamp(-120, 120);
                let q = bytes[base + 3].clamp(3, 100);
                *band = GlobalEqBand { freq_hz: f, gain_db10: g, q_x10: q };
            }
            (lcut, hcut, btypes, bands)
        } else {
            // Migrate legacy <61-byte firmware v0.x 3-band EQ into 4-band parametric EQ
            let low = (bytes[12] as i8).clamp(-12, 12) as i16 * 10;
            let mid = (bytes[13] as i8).clamp(-12, 12) as i16 * 10;
            let high = (bytes[14] as i8).clamp(-12, 12) as i16 * 10;
            let mut bands = GlobalEqBand::default_bands();
            bands[0] = GlobalEqBand { freq_hz: 250, gain_db10: low, q_x10: 10 };
            bands[2] = GlobalEqBand { freq_hz: 1100, gain_db10: mid, q_x10: 14 };
            bands[3] = GlobalEqBand { freq_hz: 2200, gain_db10: high, q_x10: 10 };
            (0, 0, 0, bands)
        };
        Some(Self {
            input_level_db: (bytes[0] as i8).clamp(-20, 20),
            output_vol: bytes[1].min(100),
            no_cab_left: bytes[2] != 0,
            no_cab_right: bytes[3] != 0,
            usb_audio_vol: bytes[4].min(100),
            usb_rec_vol: bytes[5].min(100),
            usb_mode: bytes[6].min(USB_MODE_FX_LOOP),
            bt_vol: bytes[7].min(100),
            midi_channel: bytes[8].min(16),
            midi_in_source: if bytes.len() < 35 {
                3 // Migrate legacy <35-byte v0.1.0-alpha flash (0=USB) to All (USB+BLE+TRS)
            } else {
                bytes[9].min(3)
            },
            eq_enabled: bytes[10] != 0,
            eq_post: bytes[11] != 0,
            eq_low_cut_hz,
            eq_high_cut_hz,
            eq_band_types,
            eq_bands,
            hp_mode: u8::from(bytes[15] != 0),
            main_out_mode: if bytes.len() >= 61 { bytes[12].min(2) } else { 0 },
            midi_cc_profile: if bytes.len() >= 61 { bytes[13].min(1) } else { 0 },
            usb_charge: bytes[20].min(2),
            exp_cal_min: u16::from_le_bytes([bytes[16], bytes[17]]),
            exp_cal_max: u16::from_le_bytes([bytes[18], bytes[19]]),
            exp_target: (bytes.get(21).copied().unwrap_or(0) & 0x0F).min(7),
            exp1_b_target: {
                let hi = (bytes.get(21).copied().unwrap_or(0) >> 4) & 0x0F;
                if hi == 0 { 1 } else { (hi - 1).min(7) }
            },
            cpu_mode: bytes.get(22).copied().unwrap_or(CpuMode::Auto as u8).min(5),
            lcd_brightness,
            exp_source: bytes.get(24).copied().unwrap_or(0).min(2),
            ext_jack_mode: bytes.get(25).copied().unwrap_or(0).min(2),
            exp2_target: bytes.get(26).copied().unwrap_or(0).min(7),
            exp2_cal_min,
            exp2_cal_max,
            exp_curve: bytes.get(31).copied().unwrap_or(0).min(3),
            exp_invert: bytes.get(32).copied().unwrap_or(0) != 0,
            exp_auto_engage: bytes.get(33).copied().unwrap_or(0).min(100),
            exp2_auto_engage: match bytes.get(63).copied() {
                None | Some(0) => 5,
                Some(0xFF) => 0,
                Some(v) => v.min(100),
            },
            footswitch_mode: bytes.get(34).copied().unwrap_or(0).min(4),
            midi_tx_feedback: bytes.get(35).copied().map(|v| v != 0).unwrap_or(true),
            midi_clock_sync: bytes.get(36).copied().map(|v| v != 0).unwrap_or(true),
            auto_save_preset: bytes.get(61).copied().unwrap_or(0) != 0,
            fine_param_step: bytes.get(62).copied().unwrap_or(0) != 0,
            global_cc_vol: cc_opt(37),
            global_cc_gain: cc_opt(38),
            global_cc_stomp_mode: cc_opt(39),
            exp1_toe_thresh: match bytes.get(64).copied() {
                None | Some(0) => 60,
                Some(0xFF) => 0,
                Some(v) => v.min(100),
            },
            exp1_toe_cal_raw: if bytes.len() >= 67 {
                u16::from_le_bytes([bytes[65], bytes[66]]).min(4095)
            } else {
                0
            },
            ir_taps_pref: bytes.get(67).copied().unwrap_or(0).min(2),
            scene_led_colors: if bytes.len() >= 70 {
                [
                    (bytes[68] & 0x0F).min(FS_LED_MAX),
                    ((bytes[68] >> 4) & 0x0F).min(FS_LED_MAX),
                    (bytes[69] & 0x0F).min(FS_LED_MAX),
                    ((bytes[69] >> 4) & 0x0F).min(FS_LED_MAX),
                ]
            } else {
                [2, 3, 5, 6]
            },
            reamp_dry_monitor: bytes.get(70).copied().unwrap_or(0) & 0x01 != 0,
            preset_spillover: bytes.get(70).copied().unwrap_or(0) & 0x02 != 0,
            exp1_auto_engage_mode: ((bytes.get(70).copied().unwrap_or(0) >> 2) & 0x03).min(2),
            exp2_auto_engage_mode: ((bytes.get(70).copied().unwrap_or(0) >> 4) & 0x03).min(2),
            drum_phones_only: bytes.get(70).copied().unwrap_or(0) & 0x40 != 0,
            looper_bar_sync: bytes.get(70).copied().unwrap_or(0) & 0x80 != 0,
            exp_disengage_delay_10ms: match bytes.get(71).copied() {
                None | Some(0) => 35,
                Some(v) => v.clamp(25, 60),
            },
            exp_auto_deadzone: match bytes.get(72).copied() {
                None | Some(0) => 6,
                Some(v) => v.clamp(2, 20),
            },
            active_setlist_idx: bytes.get(73).copied().unwrap_or(0).min((SETLIST_COUNT - 1) as u8),
            active_song_idx: bytes.get(74).copied().unwrap_or(0).min((SETLIST_MAX_SONGS - 1) as u8),
            setlist_in_cycle: bytes.get(75).copied().unwrap_or(0) != 0,
            drum_tone: if bytes.len() >= 77 {
                bytes[76].min(100)
            } else {
                50
            },
            trrs_mic_enabled: bytes.get(77).copied().unwrap_or(0) != 0,
            trrs_mic_vol: match bytes.get(78).copied() {
                None | Some(0) => 80,
                Some(v) => v.saturating_sub(1).min(100),
            },
            trrs_mic_route: bytes
                .get(79)
                .copied()
                .unwrap_or(TRRS_MIC_ROUTE_PHONE_CAM)
                .min(TRRS_MIC_ROUTE_USB_34),
            startup_view: bytes
                .get(80)
                .copied()
                .unwrap_or(STARTUP_VIEW_RIG_VIEW)
                .min(STARTUP_VIEW_CUSTOM),
            fssd_quick_knobs: [
                decode_quick_knob(bytes.get(81).copied(), DEFAULT_FSSD_QUICK_KNOBS[0]),
                decode_quick_knob(bytes.get(82).copied(), DEFAULT_FSSD_QUICK_KNOBS[1]),
                decode_quick_knob(bytes.get(83).copied(), DEFAULT_FSSD_QUICK_KNOBS[2]),
            ],
            home_quick_knobs: [
                decode_quick_knob(bytes.get(84).copied(), DEFAULT_HOME_QUICK_KNOBS[0]),
                decode_quick_knob(bytes.get(85).copied(), DEFAULT_HOME_QUICK_KNOBS[1]),
                decode_quick_knob(bytes.get(86).copied(), DEFAULT_HOME_QUICK_KNOBS[2]),
            ],
            fs_ab_hold_mode: bytes
                .get(87)
                .copied()
                .unwrap_or(FS_AB_HOLD_DIRECT_LOOPER)
                .min(FS_AB_HOLD_CYCLE_MODES),
            enabled_fs_modes: {
                let raw = if bytes.len() >= 89 {
                    bytes[88] & DEFAULT_ENABLED_FS_MODES
                } else {
                    let legacy_setlist = bytes.get(75).copied().unwrap_or(0) != 0;
                    0x0F | (u8::from(legacy_setlist) << 4)
                };
                if raw == 0 { 0x01 } else { raw }
            },
            hybrid_layout: bytes
                .get(89)
                .copied()
                .unwrap_or(HYBRID_LAYOUT_CLASSIC)
                .min(HYBRID_LAYOUT_SCENE_PRESET),
            adc_input_mode: bytes
                .get(90)
                .copied()
                .unwrap_or(ADC_INPUT_MODE_DUAL_AUTO)
                .min(ADC_INPUT_MODE_RIGHT_20DB),
        })
    }
}

#[inline]
const fn decode_quick_knob(raw: Option<u8>, fallback: u8) -> u8 {
    match raw {
        None | Some(0) => fallback,
        Some(v) => {
            let dec = v - 1;
            if dec > QK_DIRECT_MAX { QK_DIRECT_MAX } else { dec }
        }
    }
}

/// Live chromatic tuner configuration + measured pitch (`CMD_CUSTOM_TUNER` 0x330F4).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TunerState {
    pub enabled: bool,
    pub mode: u8, // 0=Bypass, 1=Thru, 2=Mute
    pub a4_hz: u16,
    pub input_src: u8, // 0=Guitar In, 1=USB
    pub note_idx: u8,  // 0..11 (C..B), 255=none
    pub octave: i8,
    pub cents: i8,
    pub freq_hz: f32,
    pub offset_cents: i8,   // -50..=+50
    pub flat_semitones: u8, // 0..=4
}

impl Default for TunerState {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: 0,
            a4_hz: 440,
            input_src: 0,
            note_idx: 255,
            octave: 0,
            cents: 0,
            freq_hz: 0.0,
            offset_cents: 0,
            flat_semitones: 0,
        }
    }
}

impl TunerState {
    pub const WIRE_LEN: usize = 12;

    pub const fn zeroed() -> Self {
        Self {
            enabled: false,
            mode: 0,
            a4_hz: 0,
            input_src: 0,
            note_idx: 0,
            octave: 0,
            cents: 0,
            freq_hz: 0.0,
            offset_cents: 0,
            flat_semitones: 0,
        }
    }

    pub fn encode(&self, out: &mut [u8; Self::WIRE_LEN]) {
        out[0] = u8::from(self.enabled);
        out[1] = self.mode.min(2);
        out[2..4].copy_from_slice(&self.a4_hz.clamp(430, 450).to_le_bytes());
        out[4] = self.input_src.min(1);
        out[5] = self.note_idx;
        out[6] = self.octave as u8;
        out[7] = self.cents as u8;
        out[8..12].copy_from_slice(&self.freq_hz.to_le_bytes());
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < Self::WIRE_LEN {
            return None;
        }
        Some(Self {
            enabled: bytes[0] != 0,
            mode: bytes[1].min(2),
            a4_hz: u16::from_le_bytes([bytes[2], bytes[3]]).clamp(430, 450),
            input_src: bytes[4].min(1),
            note_idx: bytes[5],
            octave: bytes[6] as i8,
            cents: (bytes[7] as i8).clamp(-50, 50),
            freq_hz: f32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
            offset_cents: 0,
            flat_semitones: 0,
        })
    }
}

/// Built-in drum machine configuration (`CMD_CUSTOM_DRUM` 0x330F5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrumState {
    pub enabled: bool,
    pub bpm: u16,
    pub style: u8,
    pub volume: u8,
    pub sync: bool,
    pub subdivision: u8,
}

impl Default for DrumState {
    fn default() -> Self {
        Self {
            enabled: false,
            bpm: 120,
            style: 0,
            volume: 65,
            sync: false,
            subdivision: 0,
        }
    }
}

impl DrumState {
    pub const WIRE_LEN: usize = 8;

    pub const fn zeroed() -> Self {
        Self {
            enabled: false,
            bpm: 0,
            style: 0,
            volume: 0,
            sync: false,
            subdivision: 0,
        }
    }

    pub fn encode(&self, out: &mut [u8; Self::WIRE_LEN]) {
        out.fill(0);
        out[0] = u8::from(self.enabled);
        out[1..3].copy_from_slice(&self.bpm.clamp(40, 250).to_le_bytes());
        out[3] = self.style.min(99);
        out[4] = self.volume.min(100);
        out[5] = u8::from(self.sync);
        out[6] = self.subdivision.min(crate::drums::DRUM_SUBDIV_COUNT - 1);
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < Self::WIRE_LEN {
            return None;
        }
        Some(Self {
            enabled: bytes[0] != 0,
            bpm: u16::from_le_bytes([bytes[1], bytes[2]]).clamp(40, 250),
            style: bytes[3].min(99),
            volume: bytes[4].min(100),
            sync: bytes[5] != 0,
            subdivision: bytes[6].min(crate::drums::DRUM_SUBDIV_COUNT - 1),
        })
    }

    #[inline]
    pub const fn pack_u32(&self) -> u32 {
        let sub = if self.subdivision >= crate::drums::DRUM_SUBDIV_COUNT {
            0
        } else {
            self.subdivision
        } as u32;
        let flags = (self.enabled as u32) | ((self.sync as u32) << 1) | ((sub & 0x0F) << 2);
        let bpm = (if self.bpm < 40 { 40 } else if self.bpm > 250 { 250 } else { self.bpm }) as u32;
        let style = (if self.style > 99 { 99 } else { self.style }) as u32;
        let vol = (if self.volume > 100 { 100 } else { self.volume }) as u32;
        flags | (bpm << 8) | (style << 16) | (vol << 24)
    }

    #[inline]
    pub const fn unpack_u32(v: u32) -> Self {
        let raw_sub = ((v >> 2) & 0x0F) as u8;
        let subdivision = if raw_sub >= crate::drums::DRUM_SUBDIV_COUNT {
            0
        } else {
            raw_sub
        };
        let raw_bpm = ((v >> 8) & 0xFF) as u16;
        let bpm = if raw_bpm < 40 { 40 } else if raw_bpm > 250 { 250 } else { raw_bpm };
        let style = ((v >> 16) & 0xFF) as u8;
        let volume = ((v >> 24) & 0xFF) as u8;
        Self {
            enabled: (v & 1) != 0,
            sync: (v & 2) != 0,
            bpm,
            style: if style > 99 { 99 } else { style },
            volume: if volume > 100 { 100 } else { volume },
            subdivision,
        }
    }
}

/// Per-preset Expression pedal target assignment (`EXP 1-A`, `EXP 1-B`, `EXP 2`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExpAssign {
    pub slot: u8,
    pub param: u8,
    pub min_val: u8,
    pub max_val: u8,
}

/// Per-preset CTRL footswitch assignment (`CTRL A/B/C`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CtrlAssign {
    pub mode: u8, // 0=Off, 1=Stomp, 2=Tap, 3=Tuner, 4=Drum, 5=Patch+
    pub target_slot: u8,
}

/// Single expression pedal morph target supporting tenths precision and per-target response curve.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExpMorphTarget {
    pub slot: u8,
    pub param: u8,
    pub min_tenths: u16,
    pub max_tenths: u16,
    pub curve: u8, // 0=Linear, 1=Log, 2=Exp
    pub enabled: bool,
}

impl ExpMorphTarget {
    pub const fn disabled() -> Self {
        Self {
            slot: 0,
            param: 0,
            min_tenths: 0,
            max_tenths: 1000,
            curve: 0,
            enabled: false,
        }
    }

    pub const fn from_assign(a: ExpAssign) -> Self {
        Self {
            slot: a.slot,
            param: a.param,
            min_tenths: a.min_val as u16 * 10,
            max_tenths: a.max_val as u16 * 10,
            curve: 0,
            enabled: true,
        }
    }

    #[inline]
    pub fn evaluate_value(&self, norm_01: f32, invert: bool) -> f32 {
        let curved = apply_exp_curve(norm_01, self.curve.min(2), invert);
        let lo = (self.min_tenths.min(1000) as f32) * 0.1;
        let hi = (self.max_tenths.min(1000) as f32) * 0.1;
        lo + (hi - lo) * curved
    }

    pub const WIRE_LEN: usize = 7;

    pub fn encode_to(&self, out: &mut [u8]) {
        if out.len() < Self::WIRE_LEN {
            return;
        }
        out[0] = self.slot.min((BLOCK_COUNT - 1) as u8);
        out[1] = self.param.min(17);
        out[2..4].copy_from_slice(&self.min_tenths.min(1000).to_le_bytes());
        out[4..6].copy_from_slice(&self.max_tenths.min(1000).to_le_bytes());
        out[6] = (self.curve.min(2)) | (u8::from(self.enabled) << 7);
    }

    pub fn decode_from(bytes: &[u8]) -> Self {
        if bytes.len() < Self::WIRE_LEN {
            return Self::disabled();
        }
        Self {
            slot: bytes[0].min((BLOCK_COUNT - 1) as u8),
            param: bytes[1].min(17),
            min_tenths: u16::from_le_bytes([bytes[2], bytes[3]]).min(1000),
            max_tenths: u16::from_le_bytes([bytes[4], bytes[5]]).min(1000),
            curve: bytes[6] & 0x03,
            enabled: (bytes[6] & 0x80) != 0,
        }
    }
}

/// Per-preset EXP, CTRL footswitch, and Quick-Knob control routing (`CMD_CUSTOM_CTRL_MAP` 0x330F6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PresetControlMap {
    pub exp: [ExpAssign; 3],
    pub ctrl: [CtrlAssign; 3],
    pub quick_knobs: [u8; 3],
    /// Action performed on `EXP 1-A <-> EXP 1-B` heavy toe-press:
    /// `0` = Toggle `exp[1].slot`, `1` = Toggle `exp1_b_toggle_mask`, `2` = None (sweep only).
    pub exp1_b_auto_action: u8,
    /// 12-bit chain slot mask toggled when `exp1_b_auto_action == 1`.
    pub exp1_b_toggle_mask: u16,
    /// Up to 4 simultaneous morph targets for `EXP 1-A` (slot 0 mirrors `exp[0]` by default).
    pub exp1a_morph: [ExpMorphTarget; 4],
    /// Up to 4 simultaneous morph targets for `EXP 1-B` (slot 0 mirrors `exp[1]` by default).
    pub exp1b_morph: [ExpMorphTarget; 4],
}

impl Default for PresetControlMap {
    fn default() -> Self {
        let e0 = ExpAssign { slot: 11, param: 0, min_val: 0, max_val: 100 };
        let e1 = ExpAssign { slot: 1, param: 0, min_val: 0, max_val: 100 };
        let e2 = ExpAssign { slot: 9, param: 0, min_val: 0, max_val: 100 };
        Self {
            exp: [e0, e1, e2],
            ctrl: [
                CtrlAssign {
                    mode: 1,
                    target_slot: 2,
                },
                CtrlAssign {
                    mode: 1,
                    target_slot: 8,
                },
                CtrlAssign {
                    mode: 2,
                    target_slot: 9,
                },
            ],
            quick_knobs: [3, 9, 10],
            exp1_b_auto_action: 0,
            exp1_b_toggle_mask: 0,
            exp1a_morph: [
                ExpMorphTarget::from_assign(e0),
                ExpMorphTarget::disabled(),
                ExpMorphTarget::disabled(),
                ExpMorphTarget::disabled(),
            ],
            exp1b_morph: [
                ExpMorphTarget::from_assign(e1),
                ExpMorphTarget::disabled(),
                ExpMorphTarget::disabled(),
                ExpMorphTarget::disabled(),
            ],
        }
    }
}

impl PresetControlMap {
    pub const LEGACY_WIRE_LEN: usize = 28;
    pub const WIRE_LEN: usize = 84;

    pub const fn zeroed() -> Self {
        Self {
            exp: [ExpAssign {
                slot: 0,
                param: 0,
                min_val: 0,
                max_val: 0,
            }; 3],
            ctrl: [CtrlAssign {
                mode: 0,
                target_slot: 0,
            }; 3],
            quick_knobs: [0; 3],
            exp1_b_auto_action: 0,
            exp1_b_toggle_mask: 0,
            exp1a_morph: [ExpMorphTarget::disabled(); 4],
            exp1b_morph: [ExpMorphTarget::disabled(); 4],
        }
    }

    pub fn encode(&self, out: &mut [u8; Self::WIRE_LEN]) {
        out.fill(0);
        for (i, e) in self.exp.iter().enumerate() {
            let off = i * 4;
            out[off] = e.slot.min((BLOCK_COUNT - 1) as u8);
            out[off + 1] = e.param.min(17);
            out[off + 2] = e.min_val.min(100);
            out[off + 3] = e.max_val.min(100);
        }
        for (i, c) in self.ctrl.iter().enumerate() {
            let off = 12 + i * 2;
            out[off] = c.mode.min(8);
            out[off + 1] = c.target_slot.min((BLOCK_COUNT - 1) as u8);
        }
        for i in 0..3 {
            out[18 + i] = self.quick_knobs[i].min((BLOCK_COUNT - 1) as u8);
        }
        out[24] = self.exp1_b_auto_action.min(2);
        out[25..27].copy_from_slice(&(self.exp1_b_toggle_mask & 0x0FFF).to_le_bytes());
        for (i, m) in self.exp1a_morph.iter().enumerate() {
            let off = 28 + i * 7;
            m.encode_to(&mut out[off..off + 7]);
        }
        for (i, m) in self.exp1b_morph.iter().enumerate() {
            let off = 56 + i * 7;
            m.encode_to(&mut out[off..off + 7]);
        }
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 24 {
            return None;
        }
        let mut map = Self::default();
        for i in 0..3 {
            let off = i * 4;
            map.exp[i] = ExpAssign {
                slot: bytes[off].min((BLOCK_COUNT - 1) as u8),
                param: bytes[off + 1].min(17),
                min_val: bytes[off + 2].min(100),
                max_val: bytes[off + 3].min(100),
            };
        }
        for i in 0..3 {
            let off = 12 + i * 2;
            map.ctrl[i] = CtrlAssign {
                mode: bytes[off].min(8),
                target_slot: bytes[off + 1].min((BLOCK_COUNT - 1) as u8),
            };
        }
        for i in 0..3 {
            map.quick_knobs[i] = bytes[18 + i].min((BLOCK_COUNT - 1) as u8);
        }
        if bytes.len() >= 27 {
            map.exp1_b_auto_action = bytes[24].min(2);
            map.exp1_b_toggle_mask = u16::from_le_bytes([bytes[25], bytes[26]]) & 0x0FFF;
        }
        if bytes.len() >= Self::WIRE_LEN {
            for i in 0..4 {
                let off = 28 + i * 7;
                map.exp1a_morph[i] = ExpMorphTarget::decode_from(&bytes[off..off + 7]);
            }
            for i in 0..4 {
                let off = 56 + i * 7;
                map.exp1b_morph[i] = ExpMorphTarget::decode_from(&bytes[off..off + 7]);
            }
        } else {
            map.exp1a_morph = [
                ExpMorphTarget::from_assign(map.exp[0]),
                ExpMorphTarget::disabled(),
                ExpMorphTarget::disabled(),
                ExpMorphTarget::disabled(),
            ];
            map.exp1b_morph = [
                ExpMorphTarget::from_assign(map.exp[1]),
                ExpMorphTarget::disabled(),
                ExpMorphTarget::disabled(),
                ExpMorphTarget::disabled(),
            ];
        }
        Some(map)
    }
}

/// HTFW firmware update staging status (`CMD_CUSTOM_FW_STATUS` 0x330F8).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FwUpdateStatus {
    pub state: u8, // 0=Idle, 1=Started, 2=Receiving, 3=Finished, 4=Error
    pub region_kind: u8,
    pub regions_done: u8,
    pub ok: bool,
    pub expected_len: u32,
    pub received_len: u32,
    pub crc16: u16,
    pub chunks_rx: u16,
}

impl FwUpdateStatus {
    pub const WIRE_LEN: usize = 16;

    pub const fn zeroed() -> Self {
        Self {
            state: 0,
            region_kind: 0,
            regions_done: 0,
            ok: false,
            expected_len: 0,
            received_len: 0,
            crc16: 0,
            chunks_rx: 0,
        }
    }

    pub fn encode(&self, out: &mut [u8; Self::WIRE_LEN]) {
        out[0] = self.state;
        out[1] = self.region_kind;
        out[2] = self.regions_done;
        out[3] = u8::from(self.ok);
        out[4..8].copy_from_slice(&self.expected_len.to_le_bytes());
        out[8..12].copy_from_slice(&self.received_len.to_le_bytes());
        out[12..14].copy_from_slice(&self.crc16.to_le_bytes());
        out[14..16].copy_from_slice(&self.chunks_rx.to_le_bytes());
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < Self::WIRE_LEN {
            return None;
        }
        Some(Self {
            state: bytes[0],
            region_kind: bytes[1],
            regions_done: bytes[2],
            ok: bytes[3] != 0,
            expected_len: u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
            received_len: u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
            crc16: u16::from_le_bytes([bytes[12], bytes[13]]),
            chunks_rx: u16::from_le_bytes([bytes[14], bytes[15]]),
        })
    }
}

/// Canonical 12-slot short names aligned between DSP, desktop UI, and hardware LCD.
pub const SLOT_LABELS: [&str; BLOCK_COUNT] = [
    "PRE", "WAH", "DST", "NAM", "AMP", "NR", "CAB", "EQ", "MOD", "DLY", "RVB", "VOL",
];

/// Parameter index reserved for the per-block effect model selector.
pub const MODEL_PARAM_IDX: usize = 14;
/// CAB block parameter index selecting the IR slot (`0` = built-in, `1..=CAB_IR_BANK` = user IR).
pub const CAB_IR_SLOT_PARAM_IDX: usize = 3;
/// CAB block parameter index selecting UPOLS FFT IR resolution (`0` = 512, `1` = 1024, `2` = 2048 taps).
pub const CAB_IR_RES_PARAM_IDX: usize = 16;

/// Converts `CAB_IR_RES_PARAM_IDX` value (`0..=2`) to UPOLS FFT tap count (`512 | 1024 | 2048`).
#[inline]
pub fn ir_res_index_to_taps(v: f32) -> u16 {
    if !v.is_finite() {
        return 1024;
    }
    match (v.clamp(0.0, 2.0) + 0.5) as u8 {
        0 => 512,
        2 => 2048,
        _ => 1024,
    }
}
/// CAB block parameter index selecting channel mode (`0` = Mono, `1` = Stereo; active for Built-in Cab & User IR).
pub const CAB_MODE_PARAM_IDX: usize = 15;
/// MOD block parameter index selecting channel mode (`0` = Mono, `1` = Stereo; default `1` = Stereo).
pub const MOD_STEREO_PARAM_IDX: usize = 15;
/// RVB block parameter index selecting channel mode (`0` = Mono, `1` = Stereo; default `1` = Stereo).
pub const RVB_STEREO_PARAM_IDX: usize = 15;
/// NAM block parameter index selecting the user NAM model slot (`1..=NAM_BANK`).
pub const NAM_SLOT_PARAM_IDX: usize = 6;
/// NAM block parameter index selecting dedicated musical Gain (`0.0..=10.0`, default `5.0` = unity).
pub const NAM_GAIN_PARAM_IDX: usize = 8;
/// NAM block parameter index selecting hardware input calibration headroom in dBu (`-20..=+24`, default `+12 dBu`).
pub const NAM_IN_CAL_PARAM_IDX: usize = 9;
/// NAM block parameter index selecting optional tube power amp + OT + reactive speaker voicing (`0=Off`, `1=6L6`, `2=EL34`, `3=EL84`, `4=KT88`).
pub const NAM_PWR_AMP_PARAM_IDX: usize = 10;
/// NAM block parameter index selecting NFB & reactive load Presence (`0.0..=10.0`, default `5.0`).
pub const NAM_PRES_PARAM_IDX: usize = 11;
/// NAM block parameter index selecting NFB Depth Resonance (`0.0..=10.0`, default `5.0`).
pub const NAM_RES_PARAM_IDX: usize = 12;
pub const CAB_IR_BANK: usize = 10;
pub const CAB_IR_BANK_TAPS: usize = 1024;
/// Magic header for stereo (`1 -> 2` channel) User Cab IR wire payloads (`CMD_UPLOAD_CAB`).
pub const STIR_MAGIC: [u8; 4] = *b"STIR";
/// Max taps per channel for stereo Cab IR (`16 + 960*2*4 = 7696 B <= 8140 B`; flash: `256 + 960*2*2 = 4096 B`).
pub const CAB_STEREO_IR_TAPS: usize = 960;
pub const NAM_BANK: usize = 15;
pub const SLOT_LONG_NAME_LEN: usize = 48;
pub const SLOT_NAMES_WIRE_LEN: usize = 4 + (NAM_BANK + CAB_IR_BANK) * SLOT_LONG_NAME_LEN;

/// Returns a short 1-indexed numbered label (e.g. `"MOD 1"`, `"MOD 2"`) when duplicate categories exist
/// in the 12-slot chain, or the plain category tag (`"MOD"`, `"DLY"`, `"AMIX"`) when unique.
pub fn slot_display_label(effect_ids: &[u32; BLOCK_COUNT], slot_idx: usize) -> ([u8; 5], usize) {
    let s = slot_idx.min(BLOCK_COUNT - 1);
    let eid = effect_ids[s];
    if is_effect_empty(eid) {
        return (*b"---  ", 3);
    }
    let cat = effect_category_from_id(eid, s);
    let base: &[u8] = match cat {
        0 => b"PRE",
        1 => b"WAH",
        2 => b"DST",
        3 => b"NAM",
        4 => b"AMP",
        5 => b"NR",
        6 => b"CAB",
        7 => b"EQ",
        8 => b"MOD",
        9 => b"DLY",
        10 => b"RVB",
        11 => b"VOL",
        CAT_AMP_MIX => b"AMIX",
        CAT_USB_FX_LOOP => b"USB",
        _ => b"BLK",
    };
    let mut total = 0usize;
    let mut ord = 1usize;
    for i in 0..BLOCK_COUNT {
        if !is_effect_empty(effect_ids[i]) && effect_category_from_id(effect_ids[i], i) == cat {
            total += 1;
            if i < s {
                ord += 1;
            }
        }
    }
    let mut out = [b' '; 5];
    let blen = base.len().min(4);
    out[..blen].copy_from_slice(&base[..blen]);
    if total > 1 {
        if blen <= 3 {
            out[blen] = b' ';
            out[blen + 1] = b'0' + (ord.min(9) as u8);
            (out, blen + 2)
        } else {
            out[4] = b'0' + (ord.min(9) as u8);
            (out, 5)
        }
    } else {
        (out, blen)
    }
}

/// Sanitizes a user model/IR filename or display label into a 48-byte zero-padded UTF-8/ASCII buffer,
/// trimming whitespace and stripping `.nam`, `.namb`, `.opnm`, `.wav`, `.amp` extensions case-insensitively.
pub fn sanitize_model_display_name(raw: &[u8], out: &mut [u8; SLOT_LONG_NAME_LEN]) {
    out.fill(0);
    let mut start = 0usize;
    let mut end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    while start < end && (raw[start] == b' ' || raw[start] == b'\t') {
        start += 1;
    }
    while end > start && (raw[end - 1] == b' ' || raw[end - 1] == b'\t' || raw[end - 1] == b'\r' || raw[end - 1] == b'\n') {
        end -= 1;
    }
    let trimmed = &raw[start..end];
    // Strip path prefix if any
    let base_start = trimmed
        .iter()
        .rposition(|&b| b == b'/' || b == b'\\')
        .map(|i| i + 1)
        .unwrap_or(0);
    let mut s = &trimmed[base_start..];
    for ext in [b".namb".as_slice(), b".opnm", b".nam", b".wav", b".amp"] {
        if s.len() > ext.len() {
            let tail = &s[s.len() - ext.len()..];
            if tail
                .iter()
                .zip(ext.iter())
                .all(|(&a, &b)| a.to_ascii_lowercase() == b)
            {
                s = &s[..s.len() - ext.len()];
                break;
            }
        }
    }
    let mut w = 0usize;
    for &b in s {
        if w >= SLOT_LONG_NAME_LEN {
            break;
        }
        if (0x20..=0x7E).contains(&b) {
            out[w] = b;
            w += 1;
        }
    }
}

/// Zero-data-loss SPI NOR flash byte address for Cab IR slot `0..CAB_IR_BANK` (each 4 KiB sector):
/// - Slots `0..=7` (`IR 1..8`): `0x00F6_8000..0x00F7_0000` (preserved in-place)
/// - Slots `8..=9` (`IR 9..10`): `0x00F9_0000..0x00F9_2000`
pub const fn cab_slot_flash_addr(bank_idx: usize) -> Option<u32> {
    if bank_idx < 8 {
        Some(0x00F6_8000 + (bank_idx as u32) * 0x1000)
    } else if bank_idx < CAB_IR_BANK {
        Some(0x00F9_0000 + ((bank_idx - 8) as u32) * 0x1000)
    } else {
        None
    }
}

/// Zero-data-loss SPI NOR flash byte address for NAM slot `0..NAM_BANK` (each 3 × 4 KiB = 12 KiB):
/// - Slots `0..=9` (`NAM 1..10`): `0x00F7_0000..0x00F8_E000` (preserved in-place)
/// - Slots `10..=14` (`NAM 11..15`): `0x00F9_4000..0x00FA_3000` (after Cab IR 9..10 at `0x00F9_0000..0x00F9_2000`)
pub const fn nam_slot_flash_addr(bank_idx: usize) -> Option<u32> {
    if bank_idx < 10 {
        Some(0x00F7_0000 + (bank_idx as u32) * (3 * 0x1000))
    } else if bank_idx < NAM_BANK {
        Some(0x00F9_4000 + ((bank_idx - 10) as u32) * (3 * 0x1000))
    } else {
        None
    }
}

/// Distinct DSP models per category: `(short LCD name <= 6 chars, full name)`.
pub const MODELS: [&[(&str, &str)]; CATEGORY_COUNT] = [
    &[
        ("COMP", "Studio Compressor"),
        ("BOOST", "Clean Boost"),
        ("TREBLE", "Treble Booster"),
        ("OCTUP", "Octave Up Fuzz"),
        ("PDROP", "Poly Drop"),
        ("ACOUST", "Acoustic Sim"),
        ("PITCH", "Pitch Shift"),
        ("SMHARM", "Smart Harm"),
        ("EXPPCH", "EXP Pitch"),
    ],
    &[("CRYWAH", "Cryer Wah"), ("BRTWAH", "Brit 847 Wah"), ("AUTO", "Envelope Auto-Wah")],
    &[("GRNSK9", "Green Skreamer 9"), ("RODENT", "Black Rodent Dist"), ("YLWOD1", "Yellow Super OD-1"), ("PIFUZZ", "Big Pie Fuzz"), ("CENTOD", "Gold Centaurian OD"), ("ROUNDZ", "69 Round Face Fuzz"), ("ORGDST", "Tangerine DS-1"), ("MTLZNE", "Metal Zoner"), ("BPREAM", "Blue Driver OD"), ("OBSESS", "Obsessive Comp Drive"), ("SK808", "Green Skreamer 808"), ("BLUBRK", "Brit Blues Cracker"), ("DAWNOD", "Dawn Glory OD")],
    &[("NAM", "NAM A2 Lite Loader")],
    &[
        ("DBLCAL", "Twin Cali Clean"),
        ("CHIM30", "Brit Chime 30"),
        ("STK800", "Brit Stack 800"),
        ("CT120", "Citrus Roar 120"),
        ("SOL100", "Solo Lead 100"),
        ("TRDCH1", "Dual Tread Ch1 (Clean)"),
        ("TRDCH2", "Dual Tread Ch2 (Amber)"),
        ("TRDCH3", "Dual Tread Ch3 (Crimson)"),
        ("DOM30", "Brit Dom 30"),
        ("TWD59", "Tweed 59"),
        ("PLX68", "Brit Plex 68"),
        ("USHI65", "US High 65"),
        ("BTQODS", "Boutique ODS"),
        ("BASS15", "Studio Bass 15"),
        ("BS300", "Tube Bass 300"),
        ("ACPRE", "Acoustic Studio Pre"),
    ],
    &[("GATE", "Noise Gate"), ("EXPAND", "Soft Downward Expander")],
    &[("CAB", "Whitebox Dual-Mic Cab / IR")],
    &[("PARA5", "5-Band Parametric EQ"), ("GTR7EQ", "Sculpt 7G (Guitar 7-Band EQ)"), ("BSS7EQ", "LowSculpt 7B (Bass 7-Band EQ)"), ("TILT", "Tilt EQ"), ("MIDBST", "Mid Boost EQ")],
    &[("CHORUS", "Vintage Tri-Chorus"), ("DETUNE", "Detune / Symphonic"), ("OPTTRM", "Optical Tremolo"), ("FLANGE", "Thru-Zero Flanger"), ("PHASER", "Script Phase 90"), ("HRMTRM", "Harmonic Tremolo"), ("ROTARY", "Rotary Speaker"), ("WHAMMR", "Red Whammer"), ("DOUBLE", "Micro Doubler")],
    &[("DIGI", "Studio Digital Delay"), ("BBD", "Analog BBD Delay"), ("DUAL", "Dual / Ping-Pong Delay"), ("TAPE", "Vintage Tape Echo"), ("STER", "Stereo Delay")],
    &[("ROOM", "Tight Room / Chamber"), ("HALL", "Dynamic Hall"), ("PLATE", "Studio Plate"), ("SPRING", "Spring Tank"), ("SHIMMR", "Ambient Shimmer")],
    &[("VOLUME", "Volume")],
    &[("AMPMIX", "Amp Mix (Dual Amp / Dual NAM)")],
    &[("USB FX", "USB FX Loop")],
];

pub const fn model_count(cat: usize) -> usize {
    if cat < CATEGORY_COUNT { MODELS[cat].len() } else { 1 }
}

/// Model index (`0..model_count`) encoded in an OpenGP150 `0xE4CC_VVVV` effect ID.
pub const fn effect_model_from_id(effect_id: u32, fallback_slot: usize) -> usize {
    let cat = effect_category_from_id(effect_id, fallback_slot);
    if cat == 11 || cat >= CATEGORY_COUNT || (effect_id & 0xFF00_0000) != 0xE400_0000 {
        return 0;
    }
    let v = (effect_id & 0xFFFF) as usize;
    let m = if v == 0 { 0 } else { v - 1 };
    let n = model_count(cat);
    if m >= n { n - 1 } else { m }
}

pub const fn effect_id_for_model(cat: usize, model: usize) -> u32 {
    let c = if cat >= CATEGORY_COUNT { CAT_AMP_MIX } else { cat };
    if c == 11 {
        return default_effect_id_for_category(11);
    }
    let n = model_count(c);
    let m = if model >= n { n - 1 } else { model };
    0xE400_0000 | ((c as u32) << 16) | (m as u32 + 1)
}

pub fn model_name(cat: usize, model: usize) -> (&'static str, &'static str) {
    let list = MODELS[cat.min(CATEGORY_COUNT - 1)];
    list[model.min(list.len() - 1)]
}

/// Returns the parameter index storing `Cab Match` (`0=Off | 1=On`) for AMP block `model` (`0..=15`).
#[inline]
pub const fn amp_cab_match_param_idx(model: usize) -> usize {
    match model {
        3 => 8,
        5..=7 => 10,
        _ => 9,
    }
}

/// Single-source-of-truth EQ model IDs shared identically across firmware DSP, LCD, Desktop, and Android.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EqModel {
    Para5Band = 0,
    Gtr7Band = 1,
    Bass7Band = 2,
    Tilt = 3,
    MidBoost = 4,
}

impl EqModel {
    #[inline]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Para5Band,
            1 => Self::Gtr7Band,
            2 => Self::Bass7Band,
            3 => Self::Tilt,
            _ => Self::MidBoost,
        }
    }

    #[inline]
    pub const fn from_usize(v: usize) -> Self {
        Self::from_u8(if v > 4 { 4 } else { v as u8 })
    }
}

/// Single-source-of-truth Delay model IDs shared identically across firmware DSP, LCD, Desktop, and Android.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DlyModel {
    Digital = 0,
    AnalogBbd = 1,
    DualPingPong = 2,
    VintageTape = 3,
    StereoDelay = 4,
}

impl DlyModel {
    #[inline]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Digital,
            1 => Self::AnalogBbd,
            2 => Self::DualPingPong,
            3 => Self::VintageTape,
            _ => Self::StereoDelay,
        }
    }

    #[inline]
    pub const fn from_usize(v: usize) -> Self {
        Self::from_u8(if v > 4 { 4 } else { v as u8 })
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamUnit {
    Percent,
    Ms,
    Hz,
    Db,
    Dbu,
    Ratio,
    Degrees,
    Q,
    Toggle,
    SyncDiv,
    CompMode,
    PhaserStage,
    RotarySpeed,
    AmpCalChan,
    AmpChimeChan,
    AmpChimeRect,
    AmpHiLo,
    AmpCitrusFac,
    AmpSoloChan,
    AmpTreadCh1Mode,
    AmpTreadMode,
    AmpTreadRect,
    AmpPowerTube,
    AmpPowerVariac,
    NamPowerAmp,
    CabModel,
    CabMode,
    CabIrRes,
    CabMic,
    CabMicFlags,
    CabRoomType,
    AmpMixModel,
    AmpMixFlags,
    AmpMixRouting,
    PhaseInv,
    BoostVoice,
    Voltage918,
    TrebleRange,
    TransistorGeSi,
    OctMode,
    OctVoice,
    PolyDropInterval,
    PolyDropTrack,
    WahVoice,
    AutoWahDir,
    AutoWahMode,
    G9Clip,
    AsymOdClip,
    RodentMode,
    PiFuzzToneMode,
    PiFuzzVoice,
    MythosClip,
    OrgDstMod,
    ObsidianPeak,
    BlkBoxComp,
    DawnGain,
    GateAttack,
    EqVoice,
    ChorusMode,
    DetuneMode,
    TremWave,
    TremMode,
    FlangeMode,
    PhaserVoice,
    PitchBendMode,
    PitchBendFeel,
    PitchBendDir,
    PitchTrack,
    HarmKey,
    HarmScale,
    HarmInterval,
    ExpPitchPreset,
    AmpPlexInput,
    AmpBassMidShift,
    AmpOdsMode,
    AmpDomChan,
    AmpTweedIn,
    AmpTweedRect,
    BbdModMode,
    DualRatio,
    TapeHead,
    RvbVoice,
    SpringTank,
    ShimmerInt,
    VolTaper,
    SlotIndex,
    ModelIndex,
    Decimal1,
    Plain,
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamTaper {
    Linear,
    Log,
}

/// On-device parameter descriptor stored strictly in flash `.rodata` (zero DTCM usage).
#[derive(Debug, Clone, Copy)]
pub struct BlockParamDesc {
    pub param_idx: u8,
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub step: f32,
    pub default: f32,
    pub unit: ParamUnit,
    pub taper: ParamTaper,
}

const fn pdesc(
    param_idx: u8,
    name: &'static str,
    min: f32,
    max: f32,
    step: f32,
    default: f32,
    unit: ParamUnit,
    taper: ParamTaper,
) -> BlockParamDesc {
    BlockParamDesc {
        param_idx,
        name,
        min,
        max,
        step,
        default,
        unit,
        taper,
    }
}

const PARAMS_PRE_COMP: [BlockParamDesc; 10] = [
    pdesc(0, "Thresh", -48.0, 0.0, 1.0, -18.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(1, "Ratio", 1.5, 20.0, 0.5, 4.0, ParamUnit::Ratio, ParamTaper::Log),
    pdesc(2, "Attack", 0.5, 100.0, 0.5, 10.0, ParamUnit::Ms, ParamTaper::Log),
    pdesc(3, "Release", 10.0, 1000.0, 5.0, 120.0, ParamUnit::Ms, ParamTaper::Log),
    pdesc(4, "Makeup", 0.0, 24.0, 0.5, 4.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(5, "SC HPF", 20.0, 250.0, 5.0, 60.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(6, "Mix", 0.0, 100.0, 1.0, 100.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(7, "Mode", 0.0, 2.0, 1.0, 0.0, ParamUnit::CompMode, ParamTaper::Linear),
    pdesc(8, "AllBtn/Lim", 0.0, 1.0, 1.0, 0.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 8.0, 1.0, 0.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_PRE_BOOST: [BlockParamDesc; 5] = [
    pdesc(0, "Drive", 0.0, 100.0, 1.0, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Level", 0.0, 100.0, 1.0, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(2, "Voicing", 0.0, 2.0, 1.0, 0.0, ParamUnit::BoostVoice, ParamTaper::Linear),
    pdesc(3, "Rail", 0.0, 1.0, 1.0, 0.0, ParamUnit::Voltage918, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 8.0, 1.0, 1.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_PRE_TREBLE: [BlockParamDesc; 5] = [
    pdesc(0, "Drive", 0.0, 100.0, 1.0, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Level", 0.0, 100.0, 1.0, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(2, "Range", 0.0, 2.0, 1.0, 0.0, ParamUnit::TrebleRange, ParamTaper::Linear),
    pdesc(3, "Transistr", 0.0, 1.0, 1.0, 0.0, ParamUnit::TransistorGeSi, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 8.0, 1.0, 2.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_PRE_OCTUP: [BlockParamDesc; 5] = [
    pdesc(0, "Drive", 0.0, 100.0, 1.0, 60.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Level", 0.0, 100.0, 1.0, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(2, "Octave", 0.0, 1.0, 1.0, 0.0, ParamUnit::OctMode, ParamTaper::Linear),
    pdesc(3, "Voicing", 0.0, 1.0, 1.0, 0.0, ParamUnit::OctVoice, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 8.0, 1.0, 3.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_PRE_POLY_DROP: [BlockParamDesc; 5] = [
    pdesc(0, "Drop", 0.0, 12.0, 1.0, 1.0, ParamUnit::PolyDropInterval, ParamTaper::Linear),
    pdesc(1, "Mix", 0.0, 100.0, 1.0, 100.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(2, "Tracking", 0.0, 1.0, 1.0, 0.0, ParamUnit::PolyDropTrack, ParamTaper::Linear),
    pdesc(3, "Level", 0.0, 100.0, 1.0, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 8.0, 1.0, 4.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_WAH_PEDAL: [BlockParamDesc; 5] = [
    pdesc(0, "Position", 0.0, 100.0, 1.0, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Q", 0.0, 100.0, 1.0, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(2, "Level", 0.0, 100.0, 1.0, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(3, "Inductor", 0.0, 2.0, 1.0, 0.0, ParamUnit::WahVoice, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 2.0, 1.0, 0.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_WAH_AUTO: [BlockParamDesc; 7] = [
    pdesc(0, "Sens", 0.0, 100.0, 1.0, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Q", 0.0, 100.0, 1.0, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(2, "Level", 0.0, 100.0, 1.0, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(3, "Decay", 10.0, 500.0, 5.0, 120.0, ParamUnit::Ms, ParamTaper::Log),
    pdesc(4, "Dir", 0.0, 1.0, 1.0, 0.0, ParamUnit::AutoWahDir, ParamTaper::Linear),
    pdesc(5, "Filter", 0.0, 1.0, 1.0, 0.0, ParamUnit::AutoWahMode, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 2.0, 1.0, 2.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_DST_GREEN: [BlockParamDesc; 6] = [
    pdesc(0, "Drive", 0.0, 100.0, 1.0, 48.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Tone", 0.0, 100.0, 1.0, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(2, "Level", 0.0, 100.0, 1.0, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(3, "Clip", 0.0, 1.0, 1.0, 0.0, ParamUnit::G9Clip, ParamTaper::Linear),
    pdesc(4, "Fat 100n", 0.0, 1.0, 1.0, 0.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 12.0, 1.0, 0.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_DST_RODENT: [BlockParamDesc; 6] = [
    pdesc(0, "Distort", 0.0, 100.0, 1.0, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Filter", 0.0, 100.0, 1.0, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(2, "Volume", 0.0, 100.0, 1.0, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(3, "Mode", 0.0, 2.0, 1.0, 0.0, ParamUnit::RodentMode, ParamTaper::Linear),
    pdesc(4, "Bright", 0.0, 1.0, 1.0, 0.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 12.0, 1.0, 1.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_DST_YELLOW: [BlockParamDesc; 6] = [
    pdesc(0, "Drive", 0.0, 100.0, 1.0, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Tone", 0.0, 100.0, 1.0, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(2, "Level", 0.0, 100.0, 1.0, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(3, "Clip", 0.0, 1.0, 1.0, 0.0, ParamUnit::AsymOdClip, ParamTaper::Linear),
    pdesc(4, "C6 Bright", 0.0, 1.0, 1.0, 0.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 12.0, 1.0, 2.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_DST_PIFUZZ: [BlockParamDesc; 6] = [
    pdesc(0, "Sustain", 0.0, 100.0, 1.0, 62.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Tone", 0.0, 100.0, 1.0, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(2, "Volume", 0.0, 100.0, 1.0, 52.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(3, "ToneMode", 0.0, 2.0, 1.0, 0.0, ParamUnit::PiFuzzToneMode, ParamTaper::Linear),
    pdesc(4, "Voicing", 0.0, 2.0, 1.0, 0.0, ParamUnit::PiFuzzVoice, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 12.0, 1.0, 3.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_DST_MYTHOS: [BlockParamDesc; 6] = [
    pdesc(0, "Gain", 0.0, 100.0, 1.0, 45.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Treble", 0.0, 100.0, 1.0, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(2, "Output", 0.0, 100.0, 1.0, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(3, "Diodes", 0.0, 1.0, 1.0, 0.0, ParamUnit::MythosClip, ParamTaper::Linear),
    pdesc(4, "Fat", 0.0, 1.0, 1.0, 0.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 12.0, 1.0, 4.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_DST_FUZZ: [BlockParamDesc; 6] = [
    pdesc(0, "Fuzz", 0.0, 100.0, 1.0, 65.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Bias", 0.0, 100.0, 1.0, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(2, "Volume", 0.0, 100.0, 1.0, 52.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(3, "Transistr", 0.0, 1.0, 1.0, 0.0, ParamUnit::TransistorGeSi, ParamTaper::Linear),
    pdesc(4, "Cleanup", 0.0, 1.0, 1.0, 0.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 12.0, 1.0, 5.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_DST_ORG: [BlockParamDesc; 5] = [
    pdesc(0, "Dist", 0.0, 100.0, 1.0, 58.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Tone", 0.0, 100.0, 1.0, 45.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(2, "Level", 0.0, 100.0, 1.0, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(3, "Mod", 0.0, 2.0, 1.0, 0.0, ParamUnit::OrgDstMod, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 12.0, 1.0, 6.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_DST_METAL: [BlockParamDesc; 7] = [
    pdesc(0, "Dist", 0.0, 100.0, 1.0, 65.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "High", 0.0, 100.0, 1.0, 52.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(2, "Level", 0.0, 100.0, 1.0, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(3, "Low", 0.0, 100.0, 1.0, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(4, "Mid", 0.0, 100.0, 1.0, 45.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(5, "Mid Freq", 200.0, 5000.0, 25.0, 800.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(14, "Model", 0.0, 12.0, 1.0, 7.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_DST_PBOX: [BlockParamDesc; 6] = [
    pdesc(0, "Gain", 0.0, 100.0, 1.0, 48.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Treble", 0.0, 100.0, 1.0, 52.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(2, "Volume", 0.0, 100.0, 1.0, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(3, "Bass", 0.0, 100.0, 1.0, 52.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(4, "Comp", 0.0, 2.0, 1.0, 0.0, ParamUnit::BlkBoxComp, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 12.0, 1.0, 8.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_DST_OBSIDIAN: [BlockParamDesc; 6] = [
    pdesc(0, "Drive", 0.0, 100.0, 1.0, 52.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Tone", 0.0, 100.0, 1.0, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(2, "Volume", 0.0, 100.0, 1.0, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(3, "Peak", 0.0, 1.0, 1.0, 0.0, ParamUnit::ObsidianPeak, ParamTaper::Linear),
    pdesc(4, "Rail", 0.0, 1.0, 1.0, 0.0, ParamUnit::Voltage918, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 12.0, 1.0, 9.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_DST_BLUES: [BlockParamDesc; 6] = [
    pdesc(0, "Gain", 0.0, 100.0, 1.0, 48.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Tone", 0.0, 100.0, 1.0, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(2, "Volume", 0.0, 100.0, 1.0, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(3, "High Cut", 0.0, 1.0, 1.0, 0.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(4, "HardClip", 0.0, 1.0, 1.0, 0.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 12.0, 1.0, 11.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_DST_DAWN: [BlockParamDesc; 6] = [
    pdesc(0, "Drive", 0.0, 100.0, 1.0, 48.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Tone", 0.0, 100.0, 1.0, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(2, "Volume", 0.0, 100.0, 1.0, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(3, "Gain Sw", 0.0, 1.0, 1.0, 0.0, ParamUnit::DawnGain, ParamTaper::Linear),
    pdesc(4, "Hi Cut", 0.0, 1.0, 1.0, 0.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 12.0, 1.0, 12.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_NAM: [BlockParamDesc; 12] = [
    pdesc(8, "Gain", 0.0, 10.0, 0.1, 5.0, ParamUnit::Decimal1, ParamTaper::Linear),
    pdesc(1, "Output", -24.0, 12.0, 1.0, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(2, "Bass", 0.0, 10.0, 0.1, 5.0, ParamUnit::Decimal1, ParamTaper::Linear),
    pdesc(3, "Middle", 0.0, 10.0, 0.1, 5.0, ParamUnit::Decimal1, ParamTaper::Linear),
    pdesc(4, "Treble", 0.0, 10.0, 0.1, 5.0, ParamUnit::Decimal1, ParamTaper::Linear),
    pdesc(5, "EQ", 0.0, 1.0, 1.0, 1.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(6, "NAM Slot", 1.0, NAM_BANK as f32, 1.0, 1.0, ParamUnit::SlotIndex, ParamTaper::Linear),
    pdesc(7, "Norm", 0.0, 1.0, 1.0, 1.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(9, "In Cal", -20.0, 24.0, 1.0, 12.0, ParamUnit::Dbu, ParamTaper::Linear),
    pdesc(10, "Power Amp", 0.0, 4.0, 1.0, 0.0, ParamUnit::NamPowerAmp, ParamTaper::Linear),
    pdesc(11, "Presence", 0.0, 10.0, 0.1, 5.0, ParamUnit::Decimal1, ParamTaper::Linear),
    pdesc(12, "Resonance", 0.0, 10.0, 0.1, 5.0, ParamUnit::Decimal1, ParamTaper::Linear),
];
const PARAMS_AMP_DBLCAL: [BlockParamDesc; 12] = [
    pdesc(0, "Gain", 0.0, 100.0, 1.0, 45.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(1, "Master", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(2, "Bass", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(3, "Middle", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(4, "Treble", 0.0, 100.0, 1.0, 55.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(5, "Presence", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(6, "Channel", 0.0, 1.0, 1.0, 0.0, ParamUnit::AmpCalChan, ParamTaper::Linear),
    pdesc(7, "Bright", 0.0, 1.0, 1.0, 0.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(8, "MidBoost", 0.0, 1.0, 1.0, 0.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(9, "Cab Match", 0.0, 1.0, 1.0, 1.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(11, "Output", -18.0, 12.0, 0.5, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 15.0, 1.0, 0.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_AMP_CHIM30: [BlockParamDesc; 12] = [
    pdesc(0, "Gain", 0.0, 100.0, 1.0, 55.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(1, "Master", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(2, "Bass", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(3, "Middle", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(4, "Treble", 0.0, 100.0, 1.0, 55.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(5, "Tone Cut", 0.0, 100.0, 1.0, 45.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(6, "Channel", 0.0, 1.0, 1.0, 0.0, ParamUnit::AmpChimeChan, ParamTaper::Linear),
    pdesc(7, "Bright", 0.0, 1.0, 1.0, 0.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(8, "Rectifier", 0.0, 1.0, 1.0, 0.0, ParamUnit::AmpChimeRect, ParamTaper::Linear),
    pdesc(9, "Cab Match", 0.0, 1.0, 1.0, 1.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(11, "Output", -18.0, 12.0, 0.5, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 15.0, 1.0, 1.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_AMP_STK800: [BlockParamDesc; 12] = [
    pdesc(0, "Gain", 0.0, 100.0, 1.0, 65.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(1, "Master", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(2, "Bass", 0.0, 100.0, 1.0, 55.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(3, "Middle", 0.0, 100.0, 1.0, 55.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(4, "Treble", 0.0, 100.0, 1.0, 55.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(5, "Presence", 0.0, 100.0, 1.0, 55.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(6, "Input", 0.0, 1.0, 1.0, 0.0, ParamUnit::AmpHiLo, ParamTaper::Linear),
    pdesc(7, "Bright", 0.0, 1.0, 1.0, 1.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(8, "Boost", 0.0, 1.0, 1.0, 0.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(9, "Cab Match", 0.0, 1.0, 1.0, 1.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(11, "Output", -18.0, 12.0, 0.5, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 15.0, 1.0, 2.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_AMP_CT120: [BlockParamDesc; 11] = [
    pdesc(0, "Gain", 0.0, 100.0, 1.0, 65.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(1, "Master", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(2, "Bass", 0.0, 100.0, 1.0, 55.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(3, "Middle", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(4, "Treble", 0.0, 100.0, 1.0, 55.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(5, "HF Drive", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(6, "FAC", 0.0, 5.0, 1.0, 2.0, ParamUnit::AmpCitrusFac, ParamTaper::Linear),
    pdesc(7, "Boost", 0.0, 1.0, 1.0, 0.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(8, "Cab Match", 0.0, 1.0, 1.0, 1.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(11, "Output", -18.0, 12.0, 0.5, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 15.0, 1.0, 3.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_AMP_SOL100: [BlockParamDesc; 12] = [
    pdesc(0, "Gain", 0.0, 100.0, 1.0, 65.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(1, "Master", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(2, "Bass", 0.0, 100.0, 1.0, 55.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(3, "Middle", 0.0, 100.0, 1.0, 55.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(4, "Treble", 0.0, 100.0, 1.0, 55.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(5, "Presence", 0.0, 100.0, 1.0, 55.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(6, "Channel", 0.0, 2.0, 1.0, 0.0, ParamUnit::AmpSoloChan, ParamTaper::Linear),
    pdesc(7, "Bright", 0.0, 1.0, 1.0, 0.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(8, "Depth", 0.0, 100.0, 1.0, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(9, "Cab Match", 0.0, 1.0, 1.0, 1.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(11, "Output", -18.0, 12.0, 0.5, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 15.0, 1.0, 4.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_AMP_TRDCH1: [BlockParamDesc; 13] = [
    pdesc(0, "Gain", 0.0, 100.0, 1.0, 35.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(1, "Master", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(2, "Bass", 0.0, 100.0, 1.0, 54.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(3, "Middle", 0.0, 100.0, 1.0, 48.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(4, "Treble", 0.0, 100.0, 1.0, 58.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(5, "Presence", 0.0, 100.0, 1.0, 54.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(6, "Mode", 0.0, 1.0, 1.0, 0.0, ParamUnit::AmpTreadCh1Mode, ParamTaper::Linear),
    pdesc(7, "Rectifier", 0.0, 1.0, 1.0, 1.0, ParamUnit::AmpTreadRect, ParamTaper::Linear),
    pdesc(8, "Tubes", 0.0, 1.0, 1.0, 0.0, ParamUnit::AmpPowerTube, ParamTaper::Linear),
    pdesc(9, "Power", 0.0, 1.0, 1.0, 0.0, ParamUnit::AmpPowerVariac, ParamTaper::Linear),
    pdesc(10, "Cab Match", 0.0, 1.0, 1.0, 1.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(11, "Output", -18.0, 12.0, 0.5, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 15.0, 1.0, 5.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_AMP_TRDCH2: [BlockParamDesc; 13] = [
    pdesc(0, "Gain", 0.0, 100.0, 1.0, 68.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(1, "Master", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(2, "Bass", 0.0, 100.0, 1.0, 58.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(3, "Middle", 0.0, 100.0, 1.0, 52.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(4, "Treble", 0.0, 100.0, 1.0, 62.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(5, "Presence", 0.0, 100.0, 1.0, 52.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(6, "Voicing", 0.0, 2.0, 1.0, 1.0, ParamUnit::AmpTreadMode, ParamTaper::Linear),
    pdesc(7, "Rectifier", 0.0, 1.0, 1.0, 1.0, ParamUnit::AmpTreadRect, ParamTaper::Linear),
    pdesc(8, "Tubes", 0.0, 1.0, 1.0, 0.0, ParamUnit::AmpPowerTube, ParamTaper::Linear),
    pdesc(9, "Power", 0.0, 1.0, 1.0, 0.0, ParamUnit::AmpPowerVariac, ParamTaper::Linear),
    pdesc(10, "Cab Match", 0.0, 1.0, 1.0, 1.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(11, "Output", -18.0, 12.0, 0.5, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 15.0, 1.0, 6.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_AMP_TRDCH3: [BlockParamDesc; 13] = [
    pdesc(0, "Gain", 0.0, 100.0, 1.0, 72.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(1, "Master", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(2, "Bass", 0.0, 100.0, 1.0, 54.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(3, "Middle", 0.0, 100.0, 1.0, 48.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(4, "Treble", 0.0, 100.0, 1.0, 64.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(5, "Presence", 0.0, 100.0, 1.0, 58.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(6, "Voicing", 0.0, 2.0, 1.0, 2.0, ParamUnit::AmpTreadMode, ParamTaper::Linear),
    pdesc(7, "Rectifier", 0.0, 1.0, 1.0, 0.0, ParamUnit::AmpTreadRect, ParamTaper::Linear),
    pdesc(8, "Tubes", 0.0, 1.0, 1.0, 0.0, ParamUnit::AmpPowerTube, ParamTaper::Linear),
    pdesc(9, "Power", 0.0, 1.0, 1.0, 0.0, ParamUnit::AmpPowerVariac, ParamTaper::Linear),
    pdesc(10, "Cab Match", 0.0, 1.0, 1.0, 1.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(11, "Output", -18.0, 12.0, 0.5, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 15.0, 1.0, 7.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_AMP_DOM30: [BlockParamDesc; 12] = [
    pdesc(0, "Gain", 0.0, 100.0, 1.0, 48.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(1, "Master", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(2, "Bass", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(3, "Middle", 0.0, 100.0, 1.0, 52.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(4, "Treble", 0.0, 100.0, 1.0, 58.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(5, "Tone Cut", 0.0, 100.0, 1.0, 40.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(6, "Channel", 0.0, 1.0, 1.0, 0.0, ParamUnit::AmpDomChan, ParamTaper::Linear),
    pdesc(7, "Bright", 0.0, 1.0, 1.0, 0.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(8, "Rectifier", 0.0, 1.0, 1.0, 1.0, ParamUnit::AmpChimeRect, ParamTaper::Linear),
    pdesc(9, "Cab Match", 0.0, 1.0, 1.0, 1.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(11, "Output", -18.0, 12.0, 0.5, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 15.0, 1.0, 8.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_AMP_TWD59: [BlockParamDesc; 12] = [
    pdesc(0, "Gain", 0.0, 100.0, 1.0, 48.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(1, "Master", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(2, "Bass", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(3, "Middle", 0.0, 100.0, 1.0, 58.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(4, "Treble", 0.0, 100.0, 1.0, 56.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(5, "Presence", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(6, "Input", 0.0, 1.0, 1.0, 0.0, ParamUnit::AmpTweedIn, ParamTaper::Linear),
    pdesc(7, "Bright", 0.0, 1.0, 1.0, 0.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(8, "Rectifier", 0.0, 1.0, 1.0, 0.0, ParamUnit::AmpTweedRect, ParamTaper::Linear),
    pdesc(9, "Cab Match", 0.0, 1.0, 1.0, 1.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(11, "Output", -18.0, 12.0, 0.5, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 15.0, 1.0, 9.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_AMP_PLX68: [BlockParamDesc; 12] = [
    pdesc(0, "Gain", 0.0, 100.0, 1.0, 62.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(1, "Master", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(2, "Bass", 0.0, 100.0, 1.0, 52.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(3, "Middle", 0.0, 100.0, 1.0, 60.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(4, "Treble", 0.0, 100.0, 1.0, 58.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(5, "Presence", 0.0, 100.0, 1.0, 55.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(6, "Input", 0.0, 2.0, 1.0, 0.0, ParamUnit::AmpPlexInput, ParamTaper::Linear),
    pdesc(7, "BrightCap", 0.0, 1.0, 1.0, 1.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(8, "Boost", 0.0, 1.0, 1.0, 0.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(9, "Cab Match", 0.0, 1.0, 1.0, 1.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(11, "Output", -18.0, 12.0, 0.5, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 15.0, 1.0, 10.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_AMP_USHI65: [BlockParamDesc; 12] = [
    pdesc(0, "Gain", 0.0, 100.0, 1.0, 72.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(1, "Master", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(2, "Bass", 0.0, 100.0, 1.0, 56.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(3, "Middle", 0.0, 100.0, 1.0, 48.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(4, "Treble", 0.0, 100.0, 1.0, 62.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(5, "Presence", 0.0, 100.0, 1.0, 58.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(6, "Resonance", 0.0, 100.0, 1.0, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(7, "Bright", 0.0, 1.0, 1.0, 0.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(8, "Tight", 0.0, 1.0, 1.0, 1.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(9, "Cab Match", 0.0, 1.0, 1.0, 1.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(11, "Output", -18.0, 12.0, 0.5, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 15.0, 1.0, 11.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_AMP_BTQODS: [BlockParamDesc; 12] = [
    pdesc(0, "Gain", 0.0, 100.0, 1.0, 58.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(1, "Master", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(2, "Bass", 0.0, 100.0, 1.0, 54.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(3, "Middle", 0.0, 100.0, 1.0, 64.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(4, "Treble", 0.0, 100.0, 1.0, 56.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(5, "Presence", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(6, "Mode", 0.0, 1.0, 1.0, 1.0, ParamUnit::AmpOdsMode, ParamTaper::Linear),
    pdesc(7, "Bright", 0.0, 1.0, 1.0, 0.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(8, "MidBoost", 0.0, 1.0, 1.0, 0.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(9, "Cab Match", 0.0, 1.0, 1.0, 1.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(11, "Output", -18.0, 12.0, 0.5, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 15.0, 1.0, 12.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_AMP_BASS15: [BlockParamDesc; 12] = [
    pdesc(0, "Gain", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(1, "Master", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(2, "Bass", 0.0, 100.0, 1.0, 56.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(3, "Middle", 0.0, 100.0, 1.0, 52.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(4, "Treble", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(5, "Presence", 0.0, 100.0, 1.0, 48.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(6, "Mid Shift", 0.0, 4.0, 1.0, 2.0, ParamUnit::AmpBassMidShift, ParamTaper::Linear),
    pdesc(7, "Ultra-Lo", 0.0, 1.0, 1.0, 0.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(8, "Ultra-Hi", 0.0, 1.0, 1.0, 0.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(9, "Cab Match", 0.0, 1.0, 1.0, 0.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(11, "Output", -18.0, 12.0, 0.5, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 15.0, 1.0, 13.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_AMP_BS300: [BlockParamDesc; 12] = [
    pdesc(0, "Gain", 0.0, 100.0, 1.0, 55.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(1, "Master", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(2, "Bass", 0.0, 100.0, 1.0, 58.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(3, "Middle", 0.0, 100.0, 1.0, 54.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(4, "Treble", 0.0, 100.0, 1.0, 52.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(5, "Presence", 0.0, 100.0, 1.0, 52.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(6, "Mid Shift", 0.0, 4.0, 1.0, 2.0, ParamUnit::AmpBassMidShift, ParamTaper::Linear),
    pdesc(7, "Ultra-Lo", 0.0, 1.0, 1.0, 0.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(8, "Ultra-Hi", 0.0, 1.0, 1.0, 0.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(9, "Cab Match", 0.0, 1.0, 1.0, 0.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(11, "Output", -18.0, 12.0, 0.5, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 15.0, 1.0, 14.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_AMP_ACPRE: [BlockParamDesc; 12] = [
    pdesc(0, "Gain", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(1, "Master", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(2, "Body", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(3, "NotchFrq", 0.0, 100.0, 1.0, 40.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(4, "Air", 0.0, 100.0, 1.0, 54.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(5, "NotchDpt", 0.0, 100.0, 1.0, 0.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(6, "Comp", 0.0, 100.0, 1.0, 25.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(7, "Phase", 0.0, 1.0, 1.0, 0.0, ParamUnit::PhaseInv, ParamTaper::Linear),
    pdesc(8, "LowCut80", 0.0, 1.0, 1.0, 1.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(9, "Cab Match", 0.0, 1.0, 1.0, 0.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(11, "Output", -18.0, 12.0, 0.5, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 15.0, 1.0, 15.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_NR: [BlockParamDesc; 6] = [
    pdesc(0, "Thresh", -80.0, -10.0, 1.0, -52.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(1, "Decay", 5.0, 500.0, 5.0, 60.0, ParamUnit::Ms, ParamTaper::Log),
    pdesc(2, "Hysteres", 0.0, 18.0, 0.5, 4.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(3, "Attack", 0.0, 1.0, 1.0, 0.0, ParamUnit::GateAttack, ParamTaper::Linear),
    pdesc(4, "Range", -80.0, -6.0, 1.0, -60.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 1.0, 1.0, 0.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_CAB: [BlockParamDesc; 17] = [
    pdesc(CAB_MODE_PARAM_IDX as u8, "Mode", 0.0, 1.0, 1.0, 0.0, ParamUnit::CabMode, ParamTaper::Linear),
    pdesc(3, "IR Slot", 0.0, 10.0, 1.0, 0.0, ParamUnit::SlotIndex, ParamTaper::Linear),
    pdesc(CAB_IR_RES_PARAM_IDX as u8, "IR Res", 0.0, 2.0, 1.0, 0.0, ParamUnit::CabIrRes, ParamTaper::Linear),
    pdesc(6, "Cab Model", 0.0, 7.0, 1.0, 0.0, ParamUnit::CabModel, ParamTaper::Linear),
    pdesc(7, "Mic A Type", 0.0, 3.0, 1.0, 0.0, ParamUnit::CabMic, ParamTaper::Linear),
    pdesc(4, "Mic A Vol", 0.0, 100.0, 0.1, 80.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(8, "Mic A Pos", 0.0, 100.0, 0.1, 25.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(9, "Mic A Dist", 0.0, 100.0, 0.1, 20.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(10, "Mic B Type", 0.0, 3.0, 1.0, 1.0, ParamUnit::CabMic, ParamTaper::Linear),
    pdesc(5, "Mic B Vol", 0.0, 100.0, 0.1, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(11, "Mic B Pos", 0.0, 100.0, 0.1, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(12, "Mic B Dist", 0.0, 100.0, 0.1, 30.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(13, "Mic Flags", 0.0, 7.0, 1.0, 0.0, ParamUnit::CabMicFlags, ParamTaper::Linear),
    pdesc(14, "Room Mix", 0.0, 100.0, 1.0, 15.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(0, "Level", 0.0, 100.0, 1.0, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Lo Cut", 20.0, 2000.0, 10.0, 80.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(2, "Hi Cut", 2000.0, 20000.0, 250.0, 16000.0, ParamUnit::Hz, ParamTaper::Log),
];
const PARAMS_EQ_TILT: [BlockParamDesc; 5] = [
    pdesc(0, "Bass", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(1, "Middle", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(2, "Treble", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(3, "Voicing", 0.0, 1.0, 1.0, 0.0, ParamUnit::EqVoice, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 4.0, 1.0, 3.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_EQ_MIDBST: [BlockParamDesc; 5] = [
    pdesc(0, "Bass", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(1, "Middle", 0.0, 100.0, 1.0, 0.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(2, "Treble", 0.0, 100.0, 1.0, 50.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(3, "Voicing", 0.0, 1.0, 1.0, 0.0, ParamUnit::EqVoice, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 4.0, 1.0, 4.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_EQ_PARA5: [BlockParamDesc; 19] = [
    pdesc(0, "Lo Cut", 20.0, 500.0, 5.0, 20.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(1, "B1 Freq", 30.0, 400.0, 5.0, 100.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(2, "B1 Gain", -15.0, 15.0, 0.1, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(3, "B1 Q", 0.3, 10.0, 0.1, 0.7, ParamUnit::Q, ParamTaper::Log),
    pdesc(4, "B2 Freq", 100.0, 1200.0, 10.0, 320.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(5, "B2 Gain", -15.0, 15.0, 0.1, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(6, "B2 Q", 0.3, 10.0, 0.1, 1.4, ParamUnit::Q, ParamTaper::Log),
    pdesc(7, "B3 Freq", 250.0, 4000.0, 20.0, 1000.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(8, "B3 Gain", -15.0, 15.0, 0.1, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(9, "B3 Q", 0.3, 10.0, 0.1, 1.4, ParamUnit::Q, ParamTaper::Log),
    pdesc(10, "B4 Freq", 800.0, 8000.0, 50.0, 3200.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(11, "B4 Gain", -15.0, 15.0, 0.1, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(12, "B4 Q", 0.3, 10.0, 0.1, 1.4, ParamUnit::Q, ParamTaper::Log),
    pdesc(13, "B5 Freq", 2000.0, 16000.0, 100.0, 8000.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(14, "B5 Gain", -15.0, 15.0, 0.1, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(15, "B5 Q", 0.3, 10.0, 0.1, 0.7, ParamUnit::Q, ParamTaper::Log),
    pdesc(16, "Hi Cut", 2000.0, 20000.0, 100.0, 20000.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(17, "Level", -15.0, 15.0, 0.1, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(MODEL_SELECT_PARAM_IDX as u8, "Model", 0.0, 4.0, 1.0, 0.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_AMP_MIX: [BlockParamDesc; 16] = [
    pdesc(0, "Src A", 0.0, (7 + NAM_BANK) as f32, 1.0, 0.0, ParamUnit::AmpMixModel, ParamTaper::Linear),
    pdesc(1, "Gain A", 0.0, 100.0, 0.1, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(2, "Level A", 0.0, 100.0, 0.1, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(3, "Bass A", 0.0, 100.0, 0.1, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(4, "Mid A", 0.0, 100.0, 0.1, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(5, "Treb A", 0.0, 100.0, 0.1, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(6, "Src B", 0.0, (7 + NAM_BANK) as f32, 1.0, 2.0, ParamUnit::AmpMixModel, ParamTaper::Linear),
    pdesc(7, "Gain B", 0.0, 100.0, 0.1, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(8, "Level B", 0.0, 100.0, 0.1, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(9, "Bass B", 0.0, 100.0, 0.1, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(10, "Mid B", 0.0, 100.0, 0.1, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(11, "Treb B", 0.0, 100.0, 0.1, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(12, "Mix", 0.0, 100.0, 0.1, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(13, "Align B", 0.0, 5.0, 0.05, 0.0, ParamUnit::Ms, ParamTaper::Linear),
    pdesc(14, "Phs/Rte", 0.0, 3.0, 1.0, 0.0, ParamUnit::AmpMixFlags, ParamTaper::Linear),
    pdesc(15, "Routing", 0.0, 1.0, 1.0, 0.0, ParamUnit::AmpMixRouting, ParamTaper::Linear),
];
const PARAMS_EQ_GTR7: [BlockParamDesc; 9] = [
    pdesc(0, "100Hz", -15.0, 15.0, 0.1, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(1, "200Hz", -15.0, 15.0, 0.1, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(2, "400Hz", -15.0, 15.0, 0.1, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(3, "800Hz", -15.0, 15.0, 0.1, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(4, "1.6k", -15.0, 15.0, 0.1, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(5, "3.2k", -15.0, 15.0, 0.1, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(6, "6.4k", -15.0, 15.0, 0.1, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(7, "Level", -15.0, 15.0, 0.1, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 4.0, 1.0, 1.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_EQ_BASS7: [BlockParamDesc; 9] = [
    pdesc(0, "50Hz", -15.0, 15.0, 0.1, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(1, "120Hz", -15.0, 15.0, 0.1, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(2, "400Hz", -15.0, 15.0, 0.1, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(3, "500Hz", -15.0, 15.0, 0.1, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(4, "800Hz", -15.0, 15.0, 0.1, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(5, "4.5k", -15.0, 15.0, 0.1, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(6, "10k", -15.0, 15.0, 0.1, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(7, "Level", -15.0, 15.0, 0.1, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 4.0, 1.0, 2.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_MOD_CHORUS: [BlockParamDesc; 9] = [
    pdesc(0, "Mix", 0.0, 100.0, 1.0, 45.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Rate", 0.05, 10.0, 0.05, 1.1, ParamUnit::Hz, ParamTaper::Log),
    pdesc(2, "Depth", 0.0, 100.0, 1.0, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(3, "PreDly", 0.0, 30.0, 0.5, 6.0, ParamUnit::Ms, ParamTaper::Linear),
    pdesc(5, "Tone", 800.0, 20000.0, 200.0, 9000.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(6, "Spread", 0.0, 180.0, 5.0, 120.0, ParamUnit::Degrees, ParamTaper::Linear),
    pdesc(7, "Mode", 0.0, 6.0, 1.0, 0.0, ParamUnit::ChorusMode, ParamTaper::Linear),
    pdesc(MOD_STEREO_PARAM_IDX as u8, "Out Mode", 0.0, 1.0, 1.0, 1.0, ParamUnit::CabMode, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 7.0, 1.0, 0.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_MOD_DETUNE: [BlockParamDesc; 9] = [
    pdesc(0, "Mix", 0.0, 100.0, 1.0, 45.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Rate", 0.05, 10.0, 0.05, 0.5, ParamUnit::Hz, ParamTaper::Log),
    pdesc(2, "Detune", 0.0, 100.0, 1.0, 45.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(3, "PreDly", 0.0, 30.0, 0.5, 10.0, ParamUnit::Ms, ParamTaper::Linear),
    pdesc(5, "Tone", 800.0, 20000.0, 200.0, 10000.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(6, "Spread", 0.0, 180.0, 5.0, 180.0, ParamUnit::Degrees, ParamTaper::Linear),
    pdesc(7, "Mode", 0.0, 1.0, 1.0, 0.0, ParamUnit::DetuneMode, ParamTaper::Linear),
    pdesc(MOD_STEREO_PARAM_IDX as u8, "Out Mode", 0.0, 1.0, 1.0, 1.0, ParamUnit::CabMode, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 7.0, 1.0, 1.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_MOD_OPTTRM: [BlockParamDesc; 9] = [
    pdesc(0, "Mix", 0.0, 100.0, 1.0, 100.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Rate", 0.05, 10.0, 0.05, 3.5, ParamUnit::Hz, ParamTaper::Log),
    pdesc(2, "Depth", 0.0, 100.0, 1.0, 60.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(5, "Tone", 800.0, 20000.0, 200.0, 10000.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(6, "Spread", 0.0, 180.0, 5.0, 90.0, ParamUnit::Degrees, ParamTaper::Linear),
    pdesc(7, "Wave", 0.0, 2.0, 1.0, 0.0, ParamUnit::TremWave, ParamTaper::Linear),
    pdesc(8, "Circuit", 0.0, 1.0, 1.0, 0.0, ParamUnit::TremMode, ParamTaper::Linear),
    pdesc(MOD_STEREO_PARAM_IDX as u8, "Out Mode", 0.0, 1.0, 1.0, 1.0, ParamUnit::CabMode, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 7.0, 1.0, 2.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_MOD_HRMTRM: [BlockParamDesc; 8] = [
    pdesc(0, "Mix", 0.0, 100.0, 1.0, 100.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Rate", 0.05, 10.0, 0.05, 3.5, ParamUnit::Hz, ParamTaper::Log),
    pdesc(2, "Depth", 0.0, 100.0, 1.0, 65.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(5, "Tone", 800.0, 20000.0, 200.0, 10000.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(6, "Spread", 0.0, 180.0, 5.0, 90.0, ParamUnit::Degrees, ParamTaper::Linear),
    pdesc(7, "Wave", 0.0, 2.0, 1.0, 0.0, ParamUnit::TremWave, ParamTaper::Linear),
    pdesc(MOD_STEREO_PARAM_IDX as u8, "Out Mode", 0.0, 1.0, 1.0, 1.0, ParamUnit::CabMode, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 7.0, 1.0, 5.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_MOD_FLANGE: [BlockParamDesc; 10] = [
    pdesc(0, "Mix", 0.0, 100.0, 1.0, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Rate", 0.05, 10.0, 0.05, 0.45, ParamUnit::Hz, ParamTaper::Log),
    pdesc(2, "Depth", 0.0, 100.0, 1.0, 65.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(3, "PreDly", 0.0, 30.0, 0.5, 2.0, ParamUnit::Ms, ParamTaper::Linear),
    pdesc(4, "Regen", -95.0, 95.0, 5.0, 45.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(5, "Tone", 800.0, 20000.0, 200.0, 8000.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(6, "Spread", 0.0, 180.0, 5.0, 90.0, ParamUnit::Degrees, ParamTaper::Linear),
    pdesc(7, "Mode", 0.0, 2.0, 1.0, 1.0, ParamUnit::FlangeMode, ParamTaper::Linear),
    pdesc(MOD_STEREO_PARAM_IDX as u8, "Out Mode", 0.0, 1.0, 1.0, 1.0, ParamUnit::CabMode, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 7.0, 1.0, 3.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_MOD_PHASER: [BlockParamDesc; 10] = [
    pdesc(0, "Mix", 0.0, 100.0, 1.0, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Rate", 0.05, 10.0, 0.05, 0.7, ParamUnit::Hz, ParamTaper::Log),
    pdesc(2, "Depth", 0.0, 100.0, 1.0, 70.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(4, "Regen", -95.0, 95.0, 5.0, 40.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(5, "Tone", 800.0, 20000.0, 200.0, 10000.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(6, "Spread", 0.0, 180.0, 5.0, 90.0, ParamUnit::Degrees, ParamTaper::Linear),
    pdesc(7, "Stages", 0.0, 2.0, 1.0, 0.0, ParamUnit::PhaserStage, ParamTaper::Linear),
    pdesc(8, "Voicing", 0.0, 1.0, 1.0, 0.0, ParamUnit::PhaserVoice, ParamTaper::Linear),
    pdesc(MOD_STEREO_PARAM_IDX as u8, "Out Mode", 0.0, 1.0, 1.0, 1.0, ParamUnit::CabMode, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 7.0, 1.0, 4.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_MOD_ROTARY: [BlockParamDesc; 8] = [
    pdesc(0, "Mix", 0.0, 100.0, 1.0, 100.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "FastHz", 0.05, 10.0, 0.1, 5.8, ParamUnit::Hz, ParamTaper::Log),
    pdesc(2, "Depth", 0.0, 100.0, 1.0, 75.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(5, "Tone", 800.0, 20000.0, 200.0, 7500.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(6, "Spread", 0.0, 180.0, 5.0, 120.0, ParamUnit::Degrees, ParamTaper::Linear),
    pdesc(7, "Speed", 0.0, 2.0, 1.0, 0.0, ParamUnit::RotarySpeed, ParamTaper::Linear),
    pdesc(MOD_STEREO_PARAM_IDX as u8, "Out Mode", 0.0, 1.0, 1.0, 1.0, ParamUnit::CabMode, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 7.0, 1.0, 6.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_MOD_WHAMMER: [BlockParamDesc; 7] = [
    pdesc(0, "Mix", 0.0, 100.0, 1.0, 100.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Pedal", 0.0, 100.0, 1.0, 100.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(2, "Mode", 0.0, 15.0, 1.0, 0.0, ParamUnit::PitchBendMode, ParamTaper::Linear),
    pdesc(3, "Feel", 0.0, 1.0, 1.0, 0.0, ParamUnit::PitchBendFeel, ParamTaper::Linear),
    pdesc(4, "Heel/Toe", 0.0, 1.0, 1.0, 0.0, ParamUnit::PitchBendDir, ParamTaper::Linear),
    pdesc(MOD_STEREO_PARAM_IDX as u8, "Out Mode", 0.0, 1.0, 1.0, 1.0, ParamUnit::CabMode, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 7.0, 1.0, 7.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_DLY_DIGI: [BlockParamDesc; 13] = [
    pdesc(0, "Mix", 0.0, 100.0, 1.0, 30.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Feedback", 0.0, 100.0, 1.0, 38.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(2, "Time", 1.0, 2000.0, 5.0, 350.0, ParamUnit::Ms, ParamTaper::Log),
    pdesc(3, "Sync", 0.0, 6.0, 1.0, 0.0, ParamUnit::SyncDiv, ParamTaper::Linear),
    pdesc(4, "Lo Cut", 20.0, 1000.0, 10.0, 100.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(5, "Hi Cut", 800.0, 20000.0, 200.0, 6500.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(6, "Mod Rate", 0.1, 6.0, 0.1, 1.2, ParamUnit::Hz, ParamTaper::Log),
    pdesc(7, "Mod Dpth", 0.0, 100.0, 1.0, 20.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(8, "Drive", 0.0, 100.0, 1.0, 25.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(9, "Spread", 0.0, 100.0, 1.0, 65.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(10, "Trails", 0.0, 1.0, 1.0, 1.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(11, "Ducking", 0.0, 1.0, 1.0, 0.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 4.0, 1.0, 0.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_DLY_BBD: [BlockParamDesc; 13] = [
    pdesc(0, "Mix", 0.0, 100.0, 1.0, 30.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Feedback", 0.0, 100.0, 1.0, 38.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(2, "Time", 1.0, 2000.0, 5.0, 350.0, ParamUnit::Ms, ParamTaper::Log),
    pdesc(3, "Sync", 0.0, 6.0, 1.0, 0.0, ParamUnit::SyncDiv, ParamTaper::Linear),
    pdesc(4, "Lo Cut", 20.0, 1000.0, 10.0, 100.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(5, "Hi Cut", 800.0, 20000.0, 200.0, 3400.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(6, "Mod Rate", 0.1, 6.0, 0.1, 1.2, ParamUnit::Hz, ParamTaper::Log),
    pdesc(7, "Mod Dpth", 0.0, 100.0, 1.0, 32.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(8, "Drive", 0.0, 100.0, 1.0, 40.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(9, "Spread", 0.0, 100.0, 1.0, 65.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(10, "Trails", 0.0, 1.0, 1.0, 1.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(11, "Mod Mode", 0.0, 2.0, 1.0, 0.0, ParamUnit::BbdModMode, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 4.0, 1.0, 1.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_DLY_DUAL: [BlockParamDesc; 13] = [
    pdesc(0, "Mix", 0.0, 100.0, 1.0, 30.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Feedback", 0.0, 100.0, 1.0, 38.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(2, "Time", 1.0, 2000.0, 5.0, 350.0, ParamUnit::Ms, ParamTaper::Log),
    pdesc(3, "Sync", 0.0, 6.0, 1.0, 0.0, ParamUnit::SyncDiv, ParamTaper::Linear),
    pdesc(4, "Lo Cut", 20.0, 1000.0, 10.0, 100.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(5, "Hi Cut", 800.0, 20000.0, 200.0, 8500.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(6, "Mod Rate", 0.1, 6.0, 0.1, 1.2, ParamUnit::Hz, ParamTaper::Log),
    pdesc(7, "Mod Dpth", 0.0, 100.0, 1.0, 20.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(8, "Drive", 0.0, 100.0, 1.0, 25.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(9, "Spread", 0.0, 100.0, 1.0, 95.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(10, "Trails", 0.0, 1.0, 1.0, 1.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(11, "Ratio", 0.0, 3.0, 1.0, 0.0, ParamUnit::DualRatio, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 4.0, 1.0, 2.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_DLY_TAPE: [BlockParamDesc; 14] = [
    pdesc(0, "Mix", 0.0, 100.0, 1.0, 30.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Feedback", 0.0, 100.0, 1.0, 38.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(2, "Time", 1.0, 2000.0, 5.0, 350.0, ParamUnit::Ms, ParamTaper::Log),
    pdesc(3, "Sync", 0.0, 6.0, 1.0, 0.0, ParamUnit::SyncDiv, ParamTaper::Linear),
    pdesc(4, "Lo Cut", 20.0, 1000.0, 10.0, 100.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(5, "Hi Cut", 800.0, 20000.0, 200.0, 4200.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(6, "Mod Rate", 0.1, 6.0, 0.1, 1.6, ParamUnit::Hz, ParamTaper::Log),
    pdesc(7, "Mod Dpth", 0.0, 100.0, 1.0, 38.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(8, "Drive", 0.0, 100.0, 1.0, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(9, "Spread", 0.0, 100.0, 1.0, 65.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(10, "Trails", 0.0, 1.0, 1.0, 1.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(11, "Heads", 0.0, 5.0, 1.0, 0.0, ParamUnit::TapeHead, ParamTaper::Linear),
    pdesc(12, "EP-3 Pre", 0.0, 1.0, 1.0, 1.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 4.0, 1.0, 3.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_DLY_STEREO: [BlockParamDesc; 11] = [
    pdesc(0, "Mix", 0.0, 100.0, 1.0, 30.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Feedback", 0.0, 95.0, 1.0, 38.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(2, "Time L", 20.0, 1500.0, 5.0, 360.0, ParamUnit::Ms, ParamTaper::Log),
    pdesc(3, "Sync", 0.0, 6.0, 1.0, 0.0, ParamUnit::SyncDiv, ParamTaper::Linear),
    pdesc(4, "Time R", 20.0, 1500.0, 5.0, 480.0, ParamUnit::Ms, ParamTaper::Log),
    pdesc(5, "Hi Cut", 1000.0, 16000.0, 100.0, 6500.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(6, "Mod Rate", 0.1, 5.0, 0.1, 0.8, ParamUnit::Hz, ParamTaper::Log),
    pdesc(7, "Mod Dpth", 0.0, 100.0, 1.0, 15.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(8, "Cross Fb", 0.0, 80.0, 1.0, 20.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(10, "Trails", 0.0, 1.0, 1.0, 1.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 4.0, 1.0, 4.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_RVB_STD: [BlockParamDesc; 13] = [
    pdesc(0, "Mix", 0.0, 100.0, 1.0, 28.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Decay", 100.0, 20000.0, 50.0, 1800.0, ParamUnit::Ms, ParamTaper::Log),
    pdesc(2, "PreDly", 0.0, 250.0, 1.0, 20.0, ParamUnit::Ms, ParamTaper::Linear),
    pdesc(3, "Damping", 500.0, 16000.0, 100.0, 5500.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(4, "Diffusn", 0.0, 100.0, 1.0, 75.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(5, "Mod Rate", 0.1, 5.0, 0.1, 0.6, ParamUnit::Hz, ParamTaper::Log),
    pdesc(6, "Mod Dpth", 0.0, 100.0, 1.0, 30.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(7, "Lo Cut", 20.0, 600.0, 10.0, 120.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(8, "Hi Cut", 1000.0, 20000.0, 250.0, 9000.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(9, "Trails", 0.0, 1.0, 1.0, 1.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(10, "Voicing", 0.0, 1.0, 1.0, 0.0, ParamUnit::RvbVoice, ParamTaper::Linear),
    pdesc(RVB_STEREO_PARAM_IDX as u8, "Out Mode", 0.0, 1.0, 1.0, 1.0, ParamUnit::CabMode, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 4.0, 1.0, 0.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_RVB_SPRING: [BlockParamDesc; 14] = [
    pdesc(0, "Mix", 0.0, 100.0, 1.0, 32.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Decay", 100.0, 20000.0, 50.0, 1400.0, ParamUnit::Ms, ParamTaper::Log),
    pdesc(2, "PreDly", 0.0, 250.0, 1.0, 8.0, ParamUnit::Ms, ParamTaper::Linear),
    pdesc(3, "Damping", 500.0, 16000.0, 100.0, 4200.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(4, "Diffusn", 0.0, 100.0, 1.0, 65.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(5, "Mod Rate", 0.1, 5.0, 0.1, 0.5, ParamUnit::Hz, ParamTaper::Log),
    pdesc(6, "Mod Dpth", 0.0, 100.0, 1.0, 18.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(7, "Lo Cut", 20.0, 600.0, 10.0, 140.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(8, "Hi Cut", 1000.0, 20000.0, 250.0, 6500.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(9, "Trails", 0.0, 1.0, 1.0, 1.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(10, "Drip", 0.0, 100.0, 1.0, 60.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(11, "Tank", 0.0, 1.0, 1.0, 0.0, ParamUnit::SpringTank, ParamTaper::Linear),
    pdesc(RVB_STEREO_PARAM_IDX as u8, "Out Mode", 0.0, 1.0, 1.0, 1.0, ParamUnit::CabMode, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 4.0, 1.0, 3.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_RVB_SHIMMER: [BlockParamDesc; 14] = [
    pdesc(0, "Mix", 0.0, 100.0, 1.0, 36.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Decay", 100.0, 20000.0, 50.0, 5500.0, ParamUnit::Ms, ParamTaper::Log),
    pdesc(2, "PreDly", 0.0, 250.0, 1.0, 35.0, ParamUnit::Ms, ParamTaper::Linear),
    pdesc(3, "Damping", 500.0, 16000.0, 100.0, 8500.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(4, "Diffusn", 0.0, 100.0, 1.0, 88.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(5, "Mod Rate", 0.1, 5.0, 0.1, 0.45, ParamUnit::Hz, ParamTaper::Log),
    pdesc(6, "Mod Dpth", 0.0, 100.0, 1.0, 42.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(7, "Lo Cut", 20.0, 600.0, 10.0, 120.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(8, "Hi Cut", 1000.0, 20000.0, 250.0, 13000.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(9, "Trails", 0.0, 1.0, 1.0, 1.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(10, "Shimmer", 0.0, 100.0, 1.0, 45.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(11, "Interval", 0.0, 2.0, 1.0, 0.0, ParamUnit::ShimmerInt, ParamTaper::Linear),
    pdesc(RVB_STEREO_PARAM_IDX as u8, "Out Mode", 0.0, 1.0, 1.0, 1.0, ParamUnit::CabMode, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 4.0, 1.0, 4.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_VOL: [BlockParamDesc; 3] = [
    pdesc(0, "Volume", 0.0, 100.0, 1.0, 75.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Min Vol", 0.0, 100.0, 1.0, 0.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(2, "Taper", 0.0, 1.0, 1.0, 0.0, ParamUnit::VolTaper, ParamTaper::Linear),
];

/// Resolves effect category (`0..CATEGORY_COUNT`) from a `0xE4CC_VVVV` ID, falling back to `fallback_slot` for legacy/zero IDs.
pub const fn effect_category_from_id(effect_id: u32, fallback_slot: usize) -> usize {
    if (effect_id & 0xFF00_0000) == 0xE400_0000 {
        let cat = ((effect_id >> 16) & 0xFF) as usize;
        if cat < CATEGORY_COUNT {
            return cat;
        }
    }
    if fallback_slot < BLOCK_COUNT {
        fallback_slot
    } else {
        BLOCK_COUNT - 1
    }
}

/// Sentinel effect ID representing an intentionally unloaded / empty chain slot (`0%` DSP cost).
pub const EFFECT_ID_EMPTY: u32 = 0xE4FF_0000;

/// Returns `true` when `effect_id` represents an empty (`None`) chain slot.
#[inline]
pub const fn is_effect_empty(effect_id: u32) -> bool {
    effect_id == EFFECT_ID_EMPTY
}

/// Returns `true` when `(effect_id, fallback_slot)` selects the dedicated `AMP MIX` block (`CAT_AMP_MIX`).
#[inline]
pub const fn is_amp_mix_effect(effect_id: u32, fallback_slot: usize) -> bool {
    !is_effect_empty(effect_id) && effect_category_from_id(effect_id, fallback_slot) == CAT_AMP_MIX
}

/// Returns `true` when `cat`/`model`/`param_idx` selects the block's effect model selector.
#[inline]
pub const fn is_model_select_param(cat: usize, model: usize, param_idx: usize) -> bool {
    if model_count(cat) <= 1 {
        false
    } else if cat == CAT_EQ && model == EqModel::Para5Band as usize {
        param_idx == MODEL_SELECT_PARAM_IDX
    } else {
        param_idx == MODEL_PARAM_IDX
    }
}

/// Returns the default active effect ID (`0xE4CC_0001`, or `0xE40B_0000` for VOL) for category `0..CATEGORY_COUNT`.
pub const fn default_effect_id_for_category(cat: usize) -> u32 {
    let c = if cat >= CATEGORY_COUNT { CAT_AMP_MIX } else { cat };
    let var = if c == 11 { 0 } else { 1 };
    0xE400_0000 | ((c as u32) << 16) | var
}

const PARAMS_PRE_ACOUSTIC: [BlockParamDesc; 7] = [
    pdesc(0, "Body", 0.0, 3.0, 1.0, 0.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Size/Top", 0.0, 100.0, 1.0, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(2, "Body Res", 0.0, 100.0, 1.0, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(3, "Air", 0.0, 100.0, 1.0, 55.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(4, "Input", 0.0, 1.0, 1.0, 0.0, ParamUnit::Toggle, ParamTaper::Linear),
    pdesc(5, "Level", 0.0, 100.0, 1.0, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 8.0, 1.0, 5.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_PRE_PITCH: [BlockParamDesc; 7] = [
    pdesc(0, "Semitones", -24.0, 24.0, 1.0, 12.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(1, "Detune", -50.0, 50.0, 1.0, 0.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(2, "Mix", 0.0, 100.0, 1.0, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(3, "Tone", 0.0, 100.0, 1.0, 70.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(4, "Track", 0.0, 1.0, 1.0, 1.0, ParamUnit::PitchTrack, ParamTaper::Linear),
    pdesc(5, "Level", 0.0, 100.0, 1.0, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 8.0, 1.0, 6.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_PRE_SMHARM: [BlockParamDesc; 7] = [
    pdesc(0, "Key", 0.0, 11.0, 1.0, 0.0, ParamUnit::HarmKey, ParamTaper::Linear),
    pdesc(1, "Scale", 0.0, 5.0, 1.0, 0.0, ParamUnit::HarmScale, ParamTaper::Linear),
    pdesc(2, "Interval", 0.0, 9.0, 1.0, 5.0, ParamUnit::HarmInterval, ParamTaper::Linear),
    pdesc(3, "Mix", 0.0, 100.0, 1.0, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(4, "Tone", 0.0, 100.0, 1.0, 70.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(5, "Level", 0.0, 100.0, 1.0, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 8.0, 1.0, 7.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_PRE_EXPPCH: [BlockParamDesc; 7] = [
    pdesc(0, "Sweep", 0.0, 100.0, 1.0, 0.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Heel", -24.0, 24.0, 1.0, 0.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(2, "Toe", -24.0, 24.0, 1.0, 12.0, ParamUnit::Plain, ParamTaper::Linear),
    pdesc(3, "Preset", 0.0, 5.0, 1.0, 0.0, ParamUnit::ExpPitchPreset, ParamTaper::Linear),
    pdesc(4, "Mix", 0.0, 100.0, 1.0, 100.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(5, "Level", 0.0, 100.0, 1.0, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 8.0, 1.0, 8.0, ParamUnit::ModelIndex, ParamTaper::Linear),
];
const PARAMS_MOD_MICRO_DOUBLER: [BlockParamDesc; 8] = [
    pdesc(0, "Detune", 0.0, 35.0, 1.0, 9.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Spread", 5.0, 35.0, 0.5, 18.0, ParamUnit::Ms, ParamTaper::Linear),
    pdesc(2, "HiCut", 2000.0, 16000.0, 200.0, 10000.0, ParamUnit::Hz, ParamTaper::Log),
    pdesc(3, "Width", 0.0, 100.0, 1.0, 85.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(4, "Mix", 0.0, 100.0, 1.0, 45.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(5, "Level", 0.0, 100.0, 1.0, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(14, "Model", 0.0, 8.0, 1.0, 8.0, ParamUnit::ModelIndex, ParamTaper::Linear),
    pdesc(MOD_STEREO_PARAM_IDX as u8, "Out Mode", 0.0, 1.0, 1.0, 1.0, ParamUnit::CabMode, ParamTaper::Linear),
];

const PARAMS_USER_FX_GENERIC: [BlockParamDesc; 8] = [
    pdesc(0, "Param 1", 0.0, 100.0, 1.0, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(1, "Param 2", 0.0, 100.0, 1.0, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(2, "Param 3", 0.0, 100.0, 1.0, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(3, "Param 4", 0.0, 100.0, 1.0, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(4, "Param 5", 0.0, 100.0, 1.0, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(5, "Param 6", 0.0, 100.0, 1.0, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(6, "Param 7", 0.0, 100.0, 1.0, 50.0, ParamUnit::Percent, ParamTaper::Linear),
    pdesc(7, "Param 8", 0.0, 100.0, 1.0, 50.0, ParamUnit::Percent, ParamTaper::Linear),
];

const PARAMS_USB_FX_LOOP: [BlockParamDesc; 2] = [
    pdesc(0, "Send", USB_FX_LEVEL_MIN_DB, USB_FX_LEVEL_MAX_DB, 0.5, 0.0, ParamUnit::Db, ParamTaper::Linear),
    pdesc(1, "Return", USB_FX_LEVEL_MIN_DB, USB_FX_LEVEL_MAX_DB, 0.5, 0.0, ParamUnit::Db, ParamTaper::Linear),
];

pub fn effect_param_descs(effect_id: u32, fallback_slot: usize) -> &'static [BlockParamDesc] {
    if is_effect_empty(effect_id) {
        return &[];
    }
    if is_user_fx_id(effect_id) {
        return &PARAMS_USER_FX_GENERIC;
    }
    let cat = effect_category_from_id(effect_id, fallback_slot);
    let model = effect_model_from_id(effect_id, fallback_slot);
    match (cat, model) {
        (0, 0) => &PARAMS_PRE_COMP,
        (0, 1) => &PARAMS_PRE_BOOST,
        (0, 2) => &PARAMS_PRE_TREBLE,
        (0, 3) => &PARAMS_PRE_OCTUP,
        (0, 4) => &PARAMS_PRE_POLY_DROP,
        (0, 5) => &PARAMS_PRE_ACOUSTIC,
        (0, 6) => &PARAMS_PRE_PITCH,
        (0, 7) => &PARAMS_PRE_SMHARM,
        (0, _) => &PARAMS_PRE_EXPPCH,
        (1, 2) => &PARAMS_WAH_AUTO,
        (1, _) => &PARAMS_WAH_PEDAL,
        (2, 1) => &PARAMS_DST_RODENT,
        (2, 2) => &PARAMS_DST_YELLOW,
        (2, 3) => &PARAMS_DST_PIFUZZ,
        (2, 4) => &PARAMS_DST_MYTHOS,
        (2, 5) => &PARAMS_DST_FUZZ,
        (2, 6) => &PARAMS_DST_ORG,
        (2, 7) => &PARAMS_DST_METAL,
        (2, 8) => &PARAMS_DST_PBOX,
        (2, 9) => &PARAMS_DST_OBSIDIAN,
        (2, 11) => &PARAMS_DST_BLUES,
        (2, 12) => &PARAMS_DST_DAWN,
        (2, _) => &PARAMS_DST_GREEN,
        (3, _) => &PARAMS_NAM,
        (4, 1) => &PARAMS_AMP_CHIM30,
        (4, 2) => &PARAMS_AMP_STK800,
        (4, 3) => &PARAMS_AMP_CT120,
        (4, 4) => &PARAMS_AMP_SOL100,
        (4, 5) => &PARAMS_AMP_TRDCH1,
        (4, 6) => &PARAMS_AMP_TRDCH2,
        (4, 7) => &PARAMS_AMP_TRDCH3,
        (4, 8) => &PARAMS_AMP_DOM30,
        (4, 9) => &PARAMS_AMP_TWD59,
        (4, 10) => &PARAMS_AMP_PLX68,
        (4, 11) => &PARAMS_AMP_USHI65,
        (4, 12) => &PARAMS_AMP_BTQODS,
        (4, 13) => &PARAMS_AMP_BASS15,
        (4, 14) => &PARAMS_AMP_BS300,
        (4, 15) => &PARAMS_AMP_ACPRE,
        (4, _) => &PARAMS_AMP_DBLCAL,
        (5, _) => &PARAMS_NR,
        (6, _) => &PARAMS_CAB,
        (7, m) => match EqModel::from_usize(m) {
            EqModel::Para5Band => &PARAMS_EQ_PARA5,
            EqModel::Gtr7Band => &PARAMS_EQ_GTR7,
            EqModel::Bass7Band => &PARAMS_EQ_BASS7,
            EqModel::Tilt => &PARAMS_EQ_TILT,
            EqModel::MidBoost => &PARAMS_EQ_MIDBST,
        },
        (8, 1) => &PARAMS_MOD_DETUNE,
        (8, 2) => &PARAMS_MOD_OPTTRM,
        (8, 3) => &PARAMS_MOD_FLANGE,
        (8, 4) => &PARAMS_MOD_PHASER,
        (8, 5) => &PARAMS_MOD_HRMTRM,
        (8, 6) => &PARAMS_MOD_ROTARY,
        (8, 7) => &PARAMS_MOD_WHAMMER,
        (8, 8) => &PARAMS_MOD_MICRO_DOUBLER,
        (8, _) => &PARAMS_MOD_CHORUS,
        (9, m) => match DlyModel::from_usize(m) {
            DlyModel::AnalogBbd => &PARAMS_DLY_BBD,
            DlyModel::DualPingPong => &PARAMS_DLY_DUAL,
            DlyModel::VintageTape => &PARAMS_DLY_TAPE,
            DlyModel::StereoDelay => &PARAMS_DLY_STEREO,
            DlyModel::Digital => &PARAMS_DLY_DIGI,
        },
        (10, 3) => &PARAMS_RVB_SPRING,
        (10, 4) => &PARAMS_RVB_SHIMMER,
        (10, _) => &PARAMS_RVB_STD,
        (12, _) => &PARAMS_AMP_MIX,
        (CAT_USB_FX_LOOP, _) => &PARAMS_USB_FX_LOOP,
        _ => &PARAMS_VOL,
    }
}

pub fn block_param_descs(slot_idx: usize) -> &'static [BlockParamDesc] {
    effect_param_descs(default_effect_id_for_category(slot_idx), slot_idx)
}

/// Re-anchors and clamps `(param_cursor, param_scroll)` whenever the active slot's effect type
/// or model changes, preventing stale out-of-range indices and menu jumping on the LCD.
pub fn clamp_menu_after_effect_change(
    new_effect_id: u32,
    slot_idx: usize,
    was_editing_model: bool,
    cursor: u8,
    scroll: u8,
    visible_rows: usize,
) -> (u8, u8) {
    let descs = effect_param_descs(new_effect_id, slot_idx);
    if descs.is_empty() {
        return (0, 0);
    }
    let count = descs.len();
    let vis = visible_rows.max(1);
    let max_scroll = count.saturating_sub(vis);
    let new_cur = if was_editing_model {
        descs
            .iter()
            .position(|d| d.unit == ParamUnit::ModelIndex)
            .unwrap_or(0)
    } else {
        (cursor as usize).min(count - 1)
    };
    let mut new_scroll = (scroll as usize).min(max_scroll);
    if new_cur < new_scroll {
        new_scroll = new_cur;
    } else if new_cur >= new_scroll + vis {
        new_scroll = new_cur + 1 - vis;
    }
    (new_cur as u8, new_scroll as u8)
}

/// Returns `true` when `UiPage::BlockParams` renders the 3-dial rotary quick-knob edit view
/// (`Simplified` startup view, non-empty slot, not USB FX Loop, and not 7-band GEQ).
pub fn is_rotary_block_edit(startup_view: u8, effect_id: u32, slot_idx: usize) -> bool {
    if startup_view != STARTUP_VIEW_SIMPLIFIED || is_effect_empty(effect_id) {
        return false;
    }
    let cat = effect_category_from_id(effect_id, slot_idx);
    if cat == CAT_USB_FX_LOOP {
        return false;
    }
    let is_geq7 = cat == CAT_EQ
        && matches!(
            EqModel::from_usize(effect_model_from_id(effect_id, slot_idx)),
            EqModel::Gtr7Band | EqModel::Bass7Band
        );
    !is_geq7
}

/// Returns the parameter descriptor index controlled when turning `PARA` inside `Simplified`
/// rotary `BLOCK EDIT` (selects Model / NAM Slot / IR Slot / AMP MIX Src A without leaving the
/// current parameter page). Returns `None` for single-model utility blocks like `VOL`/`USER_FX`.
pub fn block_para_model_desc_index(effect_id: u32, slot_idx: usize) -> Option<usize> {
    if is_effect_empty(effect_id) {
        return None;
    }
    let descs = effect_param_descs(effect_id, slot_idx);
    let cat = effect_category_from_id(effect_id, slot_idx);
    if let Some(idx) = descs.iter().position(|d| d.unit == ParamUnit::ModelIndex) {
        return Some(idx);
    }
    match cat {
        3 => descs.iter().position(|d| d.param_idx as usize == NAM_SLOT_PARAM_IDX),
        6 => descs.iter().position(|d| d.param_idx as usize == CAB_IR_SLOT_PARAM_IDX),
        CAT_AMP_MIX => (!descs.is_empty()).then_some(0),
        _ => None,
    }
}

/// Moves a slot from `from_pos` to `to_pos` in the 12-slot `order` permutation array (shifting
/// intervening slots instead of swapping), keeping all 12 slot IDs intact. Returns `true` if changed.
pub fn move_block_in_order(order: &mut [u8; BLOCK_COUNT], from_pos: usize, to_pos: usize) -> bool {
    if from_pos >= BLOCK_COUNT || to_pos >= BLOCK_COUNT || from_pos == to_pos {
        return false;
    }
    let moved = order[from_pos];
    if from_pos < to_pos {
        for i in from_pos..to_pos {
            order[i] = order[i + 1];
        }
    } else {
        for i in (to_pos + 1..=from_pos).rev() {
            order[i] = order[i - 1];
        }
    }
    order[to_pos] = moved;
    true
}

#[inline]
pub fn default_params_for_effect(effect_id: u32, fallback_slot: usize) -> [f32; MAX_SLOT_PARAMS] {
    let mut out = [0.0f32; MAX_SLOT_PARAMS];
    if is_effect_empty(effect_id) {
        return out;
    }
    let descs = effect_param_descs(effect_id, fallback_slot);
    for d in descs {
        let idx = d.param_idx as usize;
        if idx < MAX_SLOT_PARAMS {
            out[idx] = if d.unit == ParamUnit::ModelIndex {
                effect_model_from_id(effect_id, fallback_slot) as f32
            } else {
                d.default
            };
        }
    }
    let cat = effect_category_from_id(effect_id, fallback_slot);
    let model = effect_model_from_id(effect_id, fallback_slot);
    if cat == 10 {
        match model {
            0 => {
                out[1] = 1100.0; // Tight Room
                out[2] = 12.0;
                out[3] = 4800.0;
                out[4] = 65.0;
            }
            1 => {
                out[0] = 30.0; // Dynamic Hall
                out[1] = 2800.0;
                out[2] = 28.0;
                out[3] = 5200.0;
                out[4] = 85.0;
            }
            2 => {
                out[0] = 28.0; // Studio Plate
                out[1] = 2100.0;
                out[2] = 10.0;
                out[3] = 8200.0;
                out[4] = 92.0;
            }
            _ => {}
        }
    } else if cat == 9 {
        match model {
            1 => {
                out[5] = 3400.0; // Analog BBD warmer repeats
                out[7] = 32.0;
                out[8] = 40.0;
            }
            2 => {
                out[9] = 95.0; // Dual/Ping-Pong wide spread
                out[5] = 8500.0;
            }
            3 => {
                out[5] = 4200.0; // Vintage Tape
                out[6] = 1.6;
                out[7] = 38.0;
                out[8] = 55.0;
            }
            _ => {}
        }
    }
    out
}

#[inline]
fn fast_log2_pos(x: f32) -> f32 {
    let v = if x < 1.0e-9 { 1.0e-9 } else { x };
    let bits = v.to_bits();
    let exp = ((bits >> 23) as i32) - 127;
    let m = f32::from_bits((bits & 0x007F_FFFF) | 0x3F80_0000);
    let f = m - 1.0;
    exp as f32 + f * (core::f32::consts::LOG2_E - 0.721347 * f + 0.480898 * f * f - 0.36067 * f * f * f)
}

#[inline]
fn fast_exp2_any(x: f32) -> f32 {
    let xc = x.clamp(-24.0, 24.0);
    let i = if xc >= 0.0 {
        xc as i32
    } else {
        (xc as i32) - if (xc - (xc as i32) as f32).abs() > 1e-6 { 1 } else { 0 }
    };
    let f = xc - i as f32;
    let p = 1.0 + f * (core::f32::consts::LN_2 + f * (0.2402265 + f * (0.0555041 + f * 0.0096181)));
    let bits = (((i + 127).clamp(1, 254)) as u32) << 23;
    f32::from_bits(bits) * p
}

/// Converts a raw physical parameter value to normalized `0.0..=1.0` slider/arc fraction.
pub fn param_to_norm(desc: &BlockParamDesc, val: f32) -> f32 {
    let lo = if desc.min.is_finite() { desc.min } else { 0.0 };
    let hi = if desc.max.is_finite() { desc.max } else { lo };
    if hi <= lo + 1e-6 {
        return 0.0;
    }
    let clamped = if val.is_finite() {
        val.clamp(lo, hi)
    } else if desc.default.is_finite() {
        desc.default.clamp(lo, hi)
    } else {
        lo
    };
    let n = if desc.taper == ParamTaper::Log && lo > 0.0 {
        let lmin = fast_log2_pos(lo);
        let lmax = fast_log2_pos(hi);
        (fast_log2_pos(clamped) - lmin) / (lmax - lmin).max(1e-6)
    } else {
        (clamped - lo) / (hi - lo).max(1e-6)
    };
    if n.is_finite() { n.clamp(0.0, 1.0) } else { 0.0 }
}

/// Converts a normalized `0.0..=1.0` knob position back to physical units.
pub fn norm_to_param(desc: &BlockParamDesc, norm: f32) -> f32 {
    let lo = if desc.min.is_finite() { desc.min } else { 0.0 };
    let hi = if desc.max.is_finite() { desc.max } else { lo };
    if hi <= lo + 1e-6 {
        return lo;
    }
    let t = if norm.is_finite() { norm.clamp(0.0, 1.0) } else { 0.0 };
    let v = if desc.taper == ParamTaper::Log && lo > 0.0 {
        let lmin = fast_log2_pos(lo);
        let lmax = fast_log2_pos(hi);
        fast_exp2_any(lmin + t * (lmax - lmin))
    } else {
        lo + t * (hi - lo)
    };
    if v.is_finite() { v.clamp(lo, hi) } else { lo }
}

#[inline]
fn round_f32(x: f32) -> f32 {
    let xc = x.clamp(-1_000_000.0, 1_000_000.0);
    ((xc + if xc >= 0.0 { 0.5 } else { -0.5 }) as i32) as f32
}

#[inline]
fn floor_f32(x: f32) -> f32 {
    let xc = x.clamp(-1_000_000.0, 1_000_000.0);
    let i = xc as i32;
    let f = i as f32;
    if xc < f { f - 1.0 } else { f }
}

#[inline]
fn ceil_f32(x: f32) -> f32 {
    let xc = x.clamp(-1_000_000.0, 1_000_000.0);
    let i = xc as i32;
    let f = i as f32;
    if xc > f { f + 1.0 } else { f }
}

/// Returns true when a CAB block parameter (`param_idx`) is inapplicable because a User IR
/// (`ir_slot >= 1`) is loaded on THAT specific Cab block instance.
///
/// Keeps IR-relevant controls enabled (`Level`, `Lo Cut`, `Hi Cut`, `IR Slot`);
/// disables all built-in Cab Model / Dual-Mic / Room controls (`4..=14`).
#[inline]
pub fn is_cab_param_disabled_for_ir(cat: usize, param_idx: u8, ir_slot_val: f32) -> bool {
    cat == 6 && ir_slot_val.is_finite() && ir_slot_val >= 0.5 && (4..=14).contains(&param_idx)
}

/// Returns true for NAM `Presence (11)` and `Resonance (12)` when `Power Amp (10)` is `Off` (`< 0.5`).
#[inline]
pub fn is_nam_power_param_disabled(cat: usize, param_idx: u8, power_amp_val: f32) -> bool {
    cat == 3
        && (!power_amp_val.is_finite() || power_amp_val < 0.5)
        && matches!(param_idx, 11 | 12)
}

/// Returns true for Dynamics block categories that support live Gain Reduction metering (PRE/Comp = 0, NR/Gate = 5).
#[inline]
pub fn is_dynamics_category(cat: usize) -> bool {
    cat == 0 || cat == 5
}

/// Returns true when the specific block effect is a Dynamics processor (Compressor `cat==0 && model==0` or Noise Gate `cat==5`).
#[inline]
pub fn is_dynamics_effect(effect_id: u32, slot: usize) -> bool {
    if is_effect_empty(effect_id) {
        return false;
    }
    let cat = effect_category_from_id(effect_id, slot);
    let model = effect_model_from_id(effect_id, slot);
    (cat == 0 && model == 0) || cat == 5
}

/// Returns the fine hardware/UI detent step (`0.1` for continuous linear controls).
#[inline]
pub fn fine_param_step(desc: &BlockParamDesc) -> f32 {
    match desc.unit {
        ParamUnit::Plain
        | ParamUnit::Percent
        | ParamUnit::Db
        | ParamUnit::Dbu
        | ParamUnit::Decimal1
        | ParamUnit::Q
        | ParamUnit::Ratio => 0.1,
        ParamUnit::Ms if desc.taper == ParamTaper::Linear => 0.1,
        _ => desc.step.max(0.1),
    }
}

/// Steps a parameter cleanly on hardware encoders, respecting discrete enums, Extra-Fine `0.1` vs Normal `1.0` continuous steps, and perceptual log tapers.
pub fn step_param_value(desc: &BlockParamDesc, cur: f32, delta: i8) -> f32 {
    step_param_value_with_mode(desc, cur, delta, true)
}

/// Accumulates signed raw quadrature edge counts (`POSDH`) and returns exact `div=4` detent steps.
#[inline]
pub fn accumulate_quadrature_steps(accum: &mut i16, raw_delta: i16) -> i8 {
    *accum = accum.saturating_add(raw_delta);
    let steps = *accum / 4;
    *accum %= 4;
    steps.clamp(-32, 32) as i8
}

/// Debounces mechanical quadrature detents: clears stale sub-detent residue after idle polls
/// and clamps isolated `+/-2` contact-bounce bursts from rest down to a single `+/-1` step.
#[derive(Clone, Copy, Debug, Default)]
pub struct EncoderFilter {
    pub accum: i16,
    pub idle_polls: u8,
    pub since_step_polls: u8,
}

impl EncoderFilter {
    pub fn step(&mut self, raw_delta: i16) -> i8 {
        if raw_delta == 0 {
            self.idle_polls = self.idle_polls.saturating_add(1);
            self.since_step_polls = self.since_step_polls.saturating_add(1);
            if self.idle_polls >= 30 {
                self.accum = 0;
            }
            return 0;
        }
        let from_rest = self.since_step_polls >= 6;
        self.idle_polls = 0;
        let raw_steps = accumulate_quadrature_steps(&mut self.accum, raw_delta);
        if raw_steps != 0 {
            self.since_step_polls = 0;
            if from_rest && raw_steps.abs() == 2 && raw_delta.abs() <= 9 {
                raw_steps.signum()
            } else {
                raw_steps
            }
        } else {
            self.since_step_polls = self.since_step_polls.saturating_add(1);
            0
        }
    }
}

/// Steps a parameter cleanly on hardware encoders using either Extra-Fine (`0.1`) or Normal (`1.0`) continuous increments.
pub fn step_param_value_with_mode(
    desc: &BlockParamDesc,
    cur: f32,
    delta: i8,
    extra_fine: bool,
) -> f32 {
    if delta == 0 {
        return cur.clamp(desc.min, desc.max);
    }
    let c = if cur.is_finite() { cur.clamp(desc.min, desc.max) } else { desc.default };
    let d = delta as f32;
    let step = match desc.unit {
        ParamUnit::Toggle
        | ParamUnit::SyncDiv
        | ParamUnit::CompMode
        | ParamUnit::PhaserStage
        | ParamUnit::RotarySpeed
        | ParamUnit::AmpCalChan
        | ParamUnit::AmpChimeChan
        | ParamUnit::AmpChimeRect
        | ParamUnit::AmpHiLo
        | ParamUnit::AmpCitrusFac
        | ParamUnit::AmpSoloChan
        | ParamUnit::AmpTreadCh1Mode
        | ParamUnit::AmpTreadMode
        | ParamUnit::AmpTreadRect
        | ParamUnit::AmpPowerTube
        | ParamUnit::AmpPowerVariac
        | ParamUnit::NamPowerAmp
        | ParamUnit::CabModel
        | ParamUnit::CabMode
        | ParamUnit::CabMic
        | ParamUnit::CabMicFlags
        | ParamUnit::CabRoomType
        | ParamUnit::AmpMixModel
        | ParamUnit::AmpMixFlags
        | ParamUnit::AmpMixRouting
        | ParamUnit::PhaseInv
        | ParamUnit::BoostVoice
        | ParamUnit::Voltage918
        | ParamUnit::TrebleRange
        | ParamUnit::TransistorGeSi
        | ParamUnit::OctMode
        | ParamUnit::OctVoice
        | ParamUnit::WahVoice
        | ParamUnit::AutoWahDir
        | ParamUnit::AutoWahMode
        | ParamUnit::G9Clip
        | ParamUnit::AsymOdClip
        | ParamUnit::RodentMode
        | ParamUnit::PiFuzzToneMode
        | ParamUnit::PiFuzzVoice
        | ParamUnit::MythosClip
        | ParamUnit::OrgDstMod
        | ParamUnit::ObsidianPeak
        | ParamUnit::BlkBoxComp
        | ParamUnit::DawnGain
        | ParamUnit::GateAttack
        | ParamUnit::EqVoice
        | ParamUnit::ChorusMode
        | ParamUnit::DetuneMode
        | ParamUnit::TremWave
        | ParamUnit::TremMode
        | ParamUnit::FlangeMode
        | ParamUnit::PhaserVoice
        | ParamUnit::PitchBendMode
        | ParamUnit::PitchBendFeel
        | ParamUnit::PitchBendDir
        | ParamUnit::PitchTrack
        | ParamUnit::HarmKey
        | ParamUnit::HarmScale
        | ParamUnit::HarmInterval
        | ParamUnit::ExpPitchPreset
        | ParamUnit::AmpPlexInput
        | ParamUnit::AmpBassMidShift
        | ParamUnit::AmpOdsMode
        | ParamUnit::AmpDomChan
        | ParamUnit::AmpTweedIn
        | ParamUnit::AmpTweedRect
        | ParamUnit::BbdModMode
        | ParamUnit::DualRatio
        | ParamUnit::TapeHead
        | ParamUnit::RvbVoice
        | ParamUnit::SpringTank
        | ParamUnit::ShimmerInt
        | ParamUnit::VolTaper
        | ParamUnit::SlotIndex
        | ParamUnit::ModelIndex => return (round_f32(c) + d).clamp(desc.min, desc.max),
        ParamUnit::Ms if desc.taper == ParamTaper::Log => {
            if c < 20.0 { 1.0 }
            else if c < 100.0 { 5.0 }
            else if c < 500.0 { 20.0 }
            else if c < 2000.0 { 50.0 }
            else if c < 6000.0 { 200.0 }
            else { 500.0 }
        }
        ParamUnit::Hz if desc.taper == ParamTaper::Log => {
            if desc.max <= 25.0 {
                if c < 1.0 { 0.05 } else if c < 3.0 { 0.1 } else { 0.25 }
            } else if c < 100.0 { 5.0 }
            else if c < 400.0 { 10.0 }
            else if c < 1500.0 { 50.0 }
            else if c < 6000.0 { 200.0 }
            else { 500.0 }
        }
        ParamUnit::Plain
        | ParamUnit::Percent
        | ParamUnit::Db
        | ParamUnit::Dbu => {
            if extra_fine { 0.1 } else { 1.0 }
        }
        ParamUnit::Q
        | ParamUnit::Ratio
        | ParamUnit::Decimal1 => {
            if extra_fine { 0.1 } else { desc.step.max(0.1) }
        }
        ParamUnit::Ms => {
            if extra_fine { 0.1 } else { 1.0 }
        }
        _ => desc.step.max(0.05),
    };
    if step >= 1.0 {
        let q = c / step;
        let rq = round_f32(q);
        let grid = if (q - rq).abs() <= 1e-3 {
            rq + d
        } else if d > 0.0 {
            ceil_f32(q) + (d - 1.0)
        } else {
            floor_f32(q) + (d + 1.0)
        };
        (grid * step).clamp(desc.min, desc.max)
    } else {
        let inv = 1.0 / step;
        let q = c * inv;
        let rq = round_f32(q);
        let grid = if (q - rq).abs() <= 1e-3 {
            rq + d
        } else if d > 0.0 {
            ceil_f32(q) + (d - 1.0)
        } else {
            floor_f32(q) + (d + 1.0)
        };
        (grid / inv).clamp(desc.min, desc.max)
    }
}

fn push_bytes(out: &mut [u8], pos: &mut usize, s: &[u8]) {
    let rem = out.len().saturating_sub(*pos);
    let n = s.len().min(rem);
    out[*pos..*pos + n].copy_from_slice(&s[..n]);
    *pos += n;
}

fn push_u32(out: &mut [u8], pos: &mut usize, mut v: u32) {
    let mut tmp = [0u8; 10];
    let mut n = 0usize;
    if v == 0 {
        tmp[0] = b'0';
        n = 1;
    } else {
        while v > 0 && n < tmp.len() {
            tmp[n] = b'0' + (v % 10) as u8;
            v /= 10;
            n += 1;
        }
    }
    for i in (0..n).rev() {
        push_bytes(out, pos, &[tmp[i]]);
    }
}

fn push_fixed1(out: &mut [u8], pos: &mut usize, val: f32, force_sign: bool) {
    let tenths = ((val * 10.0) + if val >= 0.0 { 0.5 } else { -0.5 }) as i32;
    if tenths < 0 {
        push_bytes(out, pos, b"-");
    } else if force_sign && tenths > 0 {
        push_bytes(out, pos, b"+");
    }
    let abs_t = tenths.unsigned_abs();
    push_u32(out, pos, abs_t / 10);
    push_bytes(out, pos, b".");
    push_u32(out, pos, abs_t % 10);
}

fn push_fixed2(out: &mut [u8], pos: &mut usize, val: f32) {
    let hundredths = ((val * 100.0).max(0.0) + 0.5) as u32;
    push_u32(out, pos, hundredths / 100);
    push_bytes(out, pos, b".");
    let frac = hundredths % 100;
    push_bytes(out, pos, &[b'0' + (frac / 10) as u8, b'0' + (frac % 10) as u8]);
}

/// Formats any parameter into compact real physical units (`1.80s`, `350ms`, `5.5kHz`, `-18dB`, `4.0:1`, `1/8D`, etc.)
/// without heap allocation so firmware LCD and desktop Suite share identical formatting.
pub fn format_param_value(desc: &BlockParamDesc, val: f32, cat: usize, out: &mut [u8]) -> usize {
    let v = if val.is_finite() { val.clamp(desc.min, desc.max) } else { desc.default };
    let mut pos = 0usize;
    match desc.unit {
        ParamUnit::ModelIndex => {
            let (short, _) = model_name(cat, v.max(0.0) as usize);
            push_bytes(out, &mut pos, short.as_bytes());
        }
        ParamUnit::SlotIndex => {
            let idx = (v + 0.5) as u32;
            if idx == 0 {
                push_bytes(out, &mut pos, b"BuiltIn");
            } else {
                push_bytes(out, &mut pos, b"User ");
                push_u32(out, &mut pos, idx);
            }
        }
        ParamUnit::Toggle => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"ON" } else { b"OFF" });
        }
        ParamUnit::SyncDiv => {
            let s = match (v + 0.5) as usize {
                0 => b"Off" as &[u8],
                1 => b"1/4",
                2 => b"1/8D",
                3 => b"1/8",
                4 => b"1/4T",
                5 => b"1/16",
                _ => b"1/2",
            };
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::CompMode => {
            let s = match (v + 0.5) as usize {
                0 => b"VCA" as &[u8],
                1 => b"OPTO",
                _ => b"FET",
            };
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::PhaserStage => {
            let s = match (v + 0.5) as usize {
                0 => b"4 Stg" as &[u8],
                1 => b"6 Stg",
                _ => b"8 Stg",
            };
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::RotarySpeed => {
            let s = match (v + 0.5) as usize {
                1 => b"FAST" as &[u8],
                2 => b"BRAKE",
                _ => b"SLOW",
            };
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::AmpCalChan => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"VIBR" } else { b"NORM" });
        }
        ParamUnit::AmpChimeChan => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"NORM" } else { b"CHIME" });
        }
        ParamUnit::AmpChimeRect => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"TUBE" } else { b"TIGHT" });
        }
        ParamUnit::AmpHiLo => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"LOW" } else { b"HIGH" });
        }
        ParamUnit::AmpCitrusFac => {
            let s = match (v + 0.5) as usize {
                0 => b"1:470p" as &[u8],
                1 => b"2:1.0n",
                2 => b"3:2.2n",
                3 => b"4:4.7n",
                4 => b"5:10n",
                _ => b"6:47n",
            };
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::AmpSoloChan => {
            let s = match (v + 0.5) as usize {
                1 => b"CRNCH" as &[u8],
                2 => b"CLEAN",
                _ => b"OD",
            };
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::AmpTreadCh1Mode => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"PUSHED" } else { b"CLEAN" });
        }
        ParamUnit::AmpTreadMode => {
            let s = match (v + 0.5) as usize {
                0 => b"RAW" as &[u8],
                1 => b"VINTG",
                _ => b"MODRN",
            };
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::AmpTreadRect => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"5U4TUB" } else { b"DIODE" });
        }
        ParamUnit::AmpPowerTube => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"EL34" } else { b"6L6GC" });
        }
        ParamUnit::AmpPowerVariac => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"SPONGY" } else { b"BOLD" });
        }
        ParamUnit::NamPowerAmp => {
            let s = match (v + 0.5) as usize {
                1 => b"6L6" as &[u8],
                2 => b"EL34",
                3 => b"EL84",
                4 => b"KT88",
                _ => b"Off",
            };
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::CabModel => {
            let s = WhiteboxCabId::from_u8((v + 0.5) as u8).short_label();
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::CabIrRes => {
            let s = match (v + 0.5) as usize {
                0 => b"512" as &[u8],
                2 => b"2048",
                _ => b"1024",
            };
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::CabMode => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"Stereo" } else { b"Mono" });
        }
        ParamUnit::CabMic => {
            let s = CabMicModel::from_u8((v + 0.5) as u8).short_label();
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::CabMicFlags => {
            let f = (v.max(0.0) + 0.5) as u8;
            push_bytes(out, &mut pos, if (f & 1) != 0 { b"45/" } else { b"0/" });
            push_bytes(out, &mut pos, if (f & 2) != 0 { b"45 " } else { b"0 " });
            push_bytes(out, &mut pos, if (f & 4) != 0 { b"INV" } else { b"NRM" });
        }
        ParamUnit::CabRoomType => {
            let s = CabRoomType::from_u8((v + 0.5) as u8).short_label();
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::AmpMixModel => {
            let idx = (v + 0.5) as usize;
            if idx < 8 {
                let (short, _) = model_name(4, idx);
                push_bytes(out, &mut pos, short.as_bytes());
            } else {
                push_bytes(out, &mut pos, b"NAM ");
                push_u32(out, &mut pos, (idx - 7).min(NAM_BANK) as u32);
            }
        }
        ParamUnit::AmpMixFlags => {
            let f = (v.max(0.0) + 0.5) as u8;
            push_bytes(out, &mut pos, if (f & 1) != 0 { b"INV/" } else { b"NRM/" });
            push_bytes(out, &mut pos, if (f & 2) != 0 { b"STER" } else { b"MONO" });
        }
        ParamUnit::AmpMixRouting => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"Ser A>B" } else { b"Paralll" });
        }
        ParamUnit::PhaseInv => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"Invert" } else { b"Norm" });
        }
        ParamUnit::BoostVoice => {
            let s = match (v + 0.5) as usize {
                1 => b"TPWRM" as &[u8],
                2 => b"MIDPS",
                _ => b"FLAT",
            };
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::Voltage918 => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"18V" } else { b"9V" });
        }
        ParamUnit::TrebleRange => {
            let s = match (v + 0.5) as usize {
                1 => b"MID10n" as &[u8],
                2 => b"FUL47n",
                _ => b"TRB4.7",
            };
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::TransistorGeSi => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"Si" } else { b"Ge" });
        }
        ParamUnit::OctMode => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"FUZZ" } else { b"OCT+FZ" });
        }
        ParamUnit::OctVoice => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"SCOOP" } else { b"OCTVO" });
        }
        ParamUnit::WahVoice => {
            let s = match (v + 0.5) as usize {
                1 => b"YELW" as &[u8],
                2 => b"WIDE",
                _ => b"REDI",
            };
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::AutoWahDir => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"DOWN" } else { b"UP" });
        }
        ParamUnit::AutoWahMode => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"LP" } else { b"BP" });
        }
        ParamUnit::PolyDropInterval => {
            let s = match (v + 0.5) as usize {
                0 => b"-1 st" as &[u8],
                1 => b"-2 st",
                2 => b"-3 st",
                3 => b"-4 st",
                4 => b"-5 st",
                5 => b"-6 st",
                6 => b"-7 st",
                7 => b"-8 st",
                8 => b"-9 st",
                9 => b"-10 st",
                10 => b"-11 st",
                11 => b"-12 st",
                _ => b"Oct+Dry",
            };
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::PolyDropTrack => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"Smooth" } else { b"Fast" });
        }
        ParamUnit::G9Clip => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"ASYM3" } else { b"SYM2" });
        }
        ParamUnit::AsymOdClip => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"SYM2" } else { b"ASYM3" });
        }
        ParamUnit::RodentMode => {
            let s = match (v + 0.5) as usize {
                1 => b"TURBO" as &[u8],
                2 => b"DIRTY",
                _ => b"VINTG",
            };
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::PiFuzzToneMode => {
            let s = match (v + 0.5) as usize {
                1 => b"FLAT" as &[u8],
                2 => b"BYPAS",
                _ => b"SCOOP",
            };
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::PiFuzzVoice => {
            let s = match (v + 0.5) as usize {
                1 => b"SIBER" as &[u8],
                2 => b"HORND",
                _ => b"CITY",
            };
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::MythosClip => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"SiMOD" } else { b"1N34A" });
        }
        ParamUnit::OrgDstMod => {
            let s = match (v + 0.5) as usize {
                1 => b"BRTLD" as &[u8],
                2 => b"DUALL",
                _ => b"STOCK",
            };
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::ObsidianPeak => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"HP13k" } else { b"LP33k" });
        }
        ParamUnit::BlkBoxComp => {
            let s = match (v + 0.5) as usize {
                1 => b"OPEN" as &[u8],
                2 => b"TIGHT",
                _ => b"STD",
            };
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::DawnGain => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"RED" } else { b"BLUE" });
        }
        ParamUnit::GateAttack => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"SMOOTH" } else { b"FAST" });
        }
        ParamUnit::EqVoice => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"TIGHT" } else { b"WIDE" });
        }
        ParamUnit::ChorusMode => {
            let s = match (v + 0.5) as usize {
                1 => b"CLSCh" as &[u8],
                2 => b"CLSVb",
                3 => b"Spc I",
                4 => b"SpcII",
                5 => b"Spc 3",
                6 => b"SpcIV",
                _ => b"TriCh",
            };
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::DetuneMode => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"SYMPH" } else { b"DUAL" });
        }
        ParamUnit::TremWave => {
            let s = match (v + 0.5) as usize {
                1 => b"TRI" as &[u8],
                2 => b"SQR",
                _ => b"SINE",
            };
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::TremMode => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"BIAS" } else { b"OPTO" });
        }
        ParamUnit::FlangeMode => {
            let s = match (v + 0.5) as usize {
                0 => b"BBD" as &[u8],
                2 => b"MATRX",
                _ => b"THRZR",
            };
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::PhaserVoice => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"BLOCK" } else { b"SCRPT" });
        }
        ParamUnit::BbdModMode => {
            let s = match (v + 0.5) as usize {
                1 => b"VIBRT" as &[u8],
                2 => b"OFF",
                _ => b"CHORS",
            };
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::DualRatio => {
            let s = match (v + 0.5) as usize {
                1 => b"1:1" as &[u8],
                2 => b"2:3T",
                3 => b"GOLD",
                _ => b"3:4D",
            };
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::TapeHead => {
            let s = match (v + 0.5) as usize {
                1 => b"HD 2" as &[u8],
                2 => b"HD 3",
                3 => b"1+2",
                4 => b"2+3",
                5 => b"1+2+3",
                _ => b"HD 1",
            };
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::RvbVoice => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"MODRN" } else { b"VINTG" });
        }
        ParamUnit::SpringTank => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"2-SPR" } else { b"3-SPR" });
        }
        ParamUnit::ShimmerInt => {
            let s = match (v + 0.5) as usize {
                1 => b"+12/7" as &[u8],
                2 => b"-12/+" ,
                _ => b"+12st",
            };
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::VolTaper => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"LIN" } else { b"LOG" });
        }
        ParamUnit::Ms => {
            if v >= 999.5 {
                let sec = v * 0.001;
                if sec >= 10.0 {
                    push_fixed1(out, &mut pos, sec, false);
                } else {
                    push_fixed2(out, &mut pos, sec);
                }
                push_bytes(out, &mut pos, b"s");
            } else if (v < 100.0 && desc.taper == ParamTaper::Linear) || v < 10.0 {
                push_fixed1(out, &mut pos, v, false);
                push_bytes(out, &mut pos, b"ms");
            } else {
                push_u32(out, &mut pos, (v + 0.5) as u32);
                push_bytes(out, &mut pos, b"ms");
            }
        }
        ParamUnit::Hz => {
            if v >= 999.5 {
                push_fixed1(out, &mut pos, v * 0.001, false);
                push_bytes(out, &mut pos, b"k");
            } else if v < 10.0 {
                push_fixed2(out, &mut pos, v);
                push_bytes(out, &mut pos, b"Hz");
            } else {
                push_u32(out, &mut pos, (v + 0.5) as u32);
                push_bytes(out, &mut pos, b"Hz");
            }
        }
        ParamUnit::Db => {
            if desc.min <= -23.95 && desc.min >= -24.05 && desc.max > 0.0 && v <= -23.95 {
                push_bytes(out, &mut pos, b"Mute");
            } else {
                push_fixed1(out, &mut pos, v, desc.min < 0.0 && desc.max > 0.0);
                push_bytes(out, &mut pos, b"dB");
            }
        }
        ParamUnit::Dbu => {
            push_fixed1(out, &mut pos, v, desc.min < 0.0 && desc.max > 0.0);
            push_bytes(out, &mut pos, b"dBu");
        }
        ParamUnit::PitchBendMode => {
            let s = match (v + 0.5) as usize {
                1 => b"+1Oct" as &[u8],
                2 => b"+5th",
                3 => b"+4th",
                4 => b"-2nd",
                5 => b"-4th",
                6 => b"-5th",
                7 => b"-1Oct",
                8 => b"-2Oct",
                9 => b"DvBmb",
                10 => b"Hm3M3",
                11 => b"Hm4+5",
                12 => b"Hm-54",
                13 => b"Hm-11",
                14 => b"DtShl",
                15 => b"DtDep",
                _ => b"+2Oct",
            };
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::PitchBendFeel => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"SMOOT" } else { b"CLSSC" });
        }
        ParamUnit::PitchBendDir => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"INVRT" } else { b"NORML" });
        }
        ParamUnit::PitchTrack => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"Poly" } else { b"Mono" });
        }
        ParamUnit::HarmKey => {
            const KEYS: [&[u8]; 12] = [
                b"C", b"C#", b"D", b"D#", b"E", b"F",
                b"F#", b"G", b"G#", b"A", b"A#", b"B",
            ];
            let idx = ((v + 0.5) as usize).min(11);
            push_bytes(out, &mut pos, KEYS[idx]);
        }
        ParamUnit::HarmScale => {
            let s = match (v + 0.5) as usize {
                1 => b"Minor" as &[u8],
                2 => b"Dorian",
                3 => b"Mixo",
                4 => b"HMin",
                5 => b"Penta",
                _ => b"Major",
            };
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::HarmInterval => {
            const IVS: [&[u8]; 10] = [
                b"-Oct", b"-6th", b"-5th", b"-4th", b"-3rd",
                b"+3rd", b"+4th", b"+5th", b"+6th", b"+Oct",
            ];
            let idx = ((v + 0.5) as usize).min(9);
            push_bytes(out, &mut pos, IVS[idx]);
        }
        ParamUnit::ExpPitchPreset => {
            let s = match (v + 0.5) as usize {
                1 => b"0>+12" as &[u8],
                2 => b"0>+24",
                3 => b"0>-12",
                4 => b"0>-24",
                5 => b"0>+7",
                _ => b"Custom",
            };
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::AmpPlexInput => {
            let s = match (v + 0.5) as usize {
                1 => b"BRIGHT" as &[u8],
                2 => b"NORM",
                _ => b"JUMPR",
            };
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::AmpBassMidShift => {
            let s = match (v + 0.5) as usize {
                0 => b"220Hz" as &[u8],
                1 => b"450Hz",
                3 => b"1.6kHz",
                4 => b"3.0kHz",
                _ => b"800Hz",
            };
            push_bytes(out, &mut pos, s);
        }
        ParamUnit::AmpOdsMode => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"OD" } else { b"CLEAN" });
        }
        ParamUnit::AmpDomChan => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"BRIGHT" } else { b"NORM" });
        }
        ParamUnit::AmpTweedIn => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"NORM" } else { b"BRIGHT" });
        }
        ParamUnit::AmpTweedRect => {
            push_bytes(out, &mut pos, if v >= 0.5 { b"TIGHT" } else { b"5AR4" });
        }
        ParamUnit::Ratio => {
            push_fixed1(out, &mut pos, v, false);
            push_bytes(out, &mut pos, b":1");
        }
        ParamUnit::Degrees => {
            push_u32(out, &mut pos, (v + 0.5) as u32);
            push_bytes(out, &mut pos, b"deg");
        }
        ParamUnit::Q => {
            if v >= 10.0 {
                push_fixed1(out, &mut pos, v, false);
            } else {
                push_fixed2(out, &mut pos, v);
            }
        }
        ParamUnit::Percent => {
            push_fixed1(out, &mut pos, v, false);
            push_bytes(out, &mut pos, b"%");
        }
        ParamUnit::Decimal1 => {
            push_fixed1(out, &mut pos, v, false);
        }
        ParamUnit::Plain => {
            push_fixed1(out, &mut pos, v.max(0.0), false);
        }
    }
    pos
}

/// Losslessly upgrades legacy `v0.1.x..v0.2.4` preset images (`schema_ver == 0` at `0x3C`) to Schema v2
/// and `v0.3.x` Schema v2 NAM blocks (`0..100` knobs) to Schema v3 Desktop NAM physical units (`Input/Output dB`, `0..10 ToneStack`, `EQ`, `Norm`).
pub fn migrate_legacy_preset_bytes(preset: &mut [u8; PRESET_LEN]) -> bool {
    if preset[0] != 0x11 || preset[1] != 0x30 {
        return false;
    }
    let ver = u16::from_le_bytes([preset[PRESET_SCHEMA_OFFSET], preset[PRESET_SCHEMA_OFFSET + 1]]);
    if ver >= PRESET_SCHEMA_V9 {
        return false;
    }
    let read_f32 = |buf: &[u8; PRESET_LEN], slot: usize, p: usize| -> f32 {
        let off = preset_param_offset(slot, p);
        let v = f32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]]);
        if v.is_finite() { v } else { 0.0 }
    };
    let write_f32 = |buf: &mut [u8; PRESET_LEN], slot: usize, p: usize, v: f32| {
        let off = preset_param_offset(slot, p);
        buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
    };
    if ver < PRESET_SCHEMA_V8 {
        preset[PRESET_EXT_PARAMS_OFFSET..PRESET_EXT_PARAMS_OFFSET + BLOCK_COUNT * 12].fill(0);
    }
    for s in 0..BLOCK_COUNT {
        let base = 0x84 + s * 0x44;
        let fx_id = u32::from_le_bytes([
            preset[base + 4],
            preset[base + 5],
            preset[base + 6],
            preset[base + 7],
        ]);
        if is_effect_empty(fx_id) {
            preset[base] = 0;
            preset[base + 1] = 0;
            continue;
        }
        let cat = effect_category_from_id(fx_id, s);
        let model = effect_model_from_id(fx_id, s);
        if ver < PRESET_SCHEMA_V2 {
            match (cat, model) {
                (0, 0) => {
                    // Legacy Comp (`p0=Sustain 0..100`, `p1=Volume 0..100`) -> real dB/ms studio comp
                    let old0 = read_f32(preset, s, 0).clamp(0.0, 100.0);
                    let old1 = read_f32(preset, s, 1).clamp(0.0, 100.0);
                    let defs = default_params_for_effect(fx_id, s);
                    for (p, &d) in defs.iter().enumerate() {
                        write_f32(preset, s, p, d);
                    }
                    write_f32(preset, s, 0, -8.0 - old0 * 0.32);
                    write_f32(preset, s, 4, old1 * 0.12);
                }
                (5, _) => {
                    let old0 = read_f32(preset, s, 0).clamp(0.0, 100.0);
                    let defs = default_params_for_effect(fx_id, s);
                    for (p, &d) in defs.iter().enumerate() {
                        write_f32(preset, s, p, d);
                    }
                    write_f32(preset, s, 0, -66.0 + old0 * 0.54);
                }
                (8, _) => {
                    let mix = read_f32(preset, s, 0).clamp(0.0, 100.0);
                    let old_rate = read_f32(preset, s, 1).clamp(0.0, 100.0);
                    let depth = read_f32(preset, s, 2).clamp(0.0, 100.0);
                    let defs = default_params_for_effect(fx_id, s);
                    for (p, &d) in defs.iter().enumerate() {
                        write_f32(preset, s, p, d);
                    }
                    write_f32(preset, s, 0, mix);
                    write_f32(preset, s, 1, (0.2 + old_rate * 0.035).clamp(0.05, 10.0));
                    write_f32(preset, s, 2, depth);
                }
                (9, _) => {
                    let mix = read_f32(preset, s, 0).clamp(0.0, 100.0);
                    let fb = read_f32(preset, s, 1).clamp(0.0, 100.0);
                    let old_time = read_f32(preset, s, 2).clamp(0.0, 100.0);
                    let defs = default_params_for_effect(fx_id, s);
                    for (p, &d) in defs.iter().enumerate() {
                        write_f32(preset, s, p, d);
                    }
                    write_f32(preset, s, 0, mix);
                    write_f32(preset, s, 1, fb);
                    write_f32(preset, s, 2, (20.0 + old_time * 6.55).clamp(1.0, 2000.0));
                }
                (10, _) => {
                    let mix = read_f32(preset, s, 0).clamp(0.0, 100.0);
                    let old_dec = read_f32(preset, s, 1).clamp(0.0, 100.0);
                    let defs = default_params_for_effect(fx_id, s);
                    for (p, &d) in defs.iter().enumerate() {
                        write_f32(preset, s, p, d);
                    }
                    write_f32(preset, s, 0, mix);
                    write_f32(preset, s, 1, (400.0 + old_dec * 60.0).clamp(100.0, 20000.0));
                }
                _ => {}
            }
        }
        if ver < PRESET_SCHEMA_V3 && cat == 3 {
            // Migrate legacy 0..100 NAM controls -> Desktop NAM physical controls (`Input/Output dB`, `0..10 ToneStack`, `EQ`, `Norm`)
            let old_in = read_f32(preset, s, 0).clamp(0.0, 100.0);
            let old_out = read_f32(preset, s, 1).clamp(0.0, 100.0);
            let old_bass = read_f32(preset, s, 2).clamp(0.0, 100.0);
            let old_mid = read_f32(preset, s, 3).clamp(0.0, 100.0);
            let old_treb = read_f32(preset, s, 4).clamp(0.0, 100.0);
            let old_slot = read_f32(preset, s, NAM_SLOT_PARAM_IDX).clamp(1.0, NAM_BANK as f32);
            write_f32(preset, s, 0, ((old_in - 50.0) * 0.4).clamp(-20.0, 20.0));
            write_f32(preset, s, 1, ((old_out - 50.0) * 0.8).clamp(-40.0, 40.0));
            write_f32(preset, s, 2, (old_bass * 0.1).clamp(0.0, 10.0));
            write_f32(preset, s, 3, (old_mid * 0.1).clamp(0.0, 10.0));
            write_f32(preset, s, 4, (old_treb * 0.1).clamp(0.0, 10.0));
            write_f32(preset, s, 5, 1.0);
            write_f32(preset, s, NAM_SLOT_PARAM_IDX, old_slot);
            write_f32(preset, s, 7, 1.0);
        }
        if ver < PRESET_SCHEMA_V4 && cat == 3 {
            write_f32(preset, s, NAM_GAIN_PARAM_IDX, 5.0);
            write_f32(preset, s, NAM_IN_CAL_PARAM_IDX, 12.0);
        }
        if ver < PRESET_SCHEMA_V5 && cat == 3 {
            let cur_out = read_f32(preset, s, 1).clamp(-24.0, 12.0);
            write_f32(preset, s, 0, 0.0);
            write_f32(preset, s, 1, cur_out);
            write_f32(preset, s, 10, 0.0);
        }
        if ver < PRESET_SCHEMA_V6 && cat == 3 {
            write_f32(preset, s, NAM_PWR_AMP_PARAM_IDX, 0.0);
            write_f32(preset, s, NAM_PRES_PARAM_IDX, 5.0);
            write_f32(preset, s, NAM_RES_PARAM_IDX, 5.0);
        }
        if ver < PRESET_SCHEMA_V7 {
            if cat == 4 {
                let midx = amp_cab_match_param_idx(model);
                let old_load = read_f32(preset, s, midx);
                let match_on = if (old_load - 5.0).abs() < 0.25 { 0.0 } else { 1.0 };
                write_f32(preset, s, midx, match_on);
            } else if cat == 6 {
                let old_mic = read_f32(preset, s, 7).clamp(0.0, 3.0);
                let old_ax = read_f32(preset, s, 8).clamp(0.0, 100.0);
                let old_dst = read_f32(preset, s, 9).clamp(0.0, 100.0);
                let old_room = read_f32(preset, s, 10).clamp(0.0, 100.0);
                write_f32(preset, s, 4, 80.0);
                write_f32(preset, s, 5, 50.0);
                write_f32(preset, s, 7, old_mic);
                write_f32(preset, s, 8, old_ax);
                write_f32(preset, s, 9, old_dst);
                write_f32(preset, s, 10, 1.0);
                write_f32(preset, s, 11, 55.0);
                write_f32(preset, s, 12, 30.0);
                write_f32(preset, s, 13, 0.0);
                write_f32(preset, s, 14, old_room);
            } else if cat == 7 && (fx_id & 0xFFFF) == 5 {
                // Migrate legacy EQ -> AMP MIX (`0xE407_0005`) to dedicated `CAT_AMP_MIX` (`0xE40C_0001`).
                let new_id = effect_id_for_model(CAT_AMP_MIX, 0);
                preset[base + 4..base + 8].copy_from_slice(&new_id.to_le_bytes());
                let src_b = read_f32(preset, s, 0).clamp(0.0, 17.0);
                let b_gain = read_f32(preset, s, 1).clamp(0.0, 100.0);
                let b_bass = read_f32(preset, s, 2).clamp(0.0, 100.0);
                let b_mid = read_f32(preset, s, 3).clamp(0.0, 100.0);
                let b_treb = read_f32(preset, s, 4).clamp(0.0, 100.0);
                let b_lvl = read_f32(preset, s, 5).clamp(0.0, 100.0);
                let blend = read_f32(preset, s, 8).clamp(0.0, 100.0);
                let spread = read_f32(preset, s, 9).clamp(0.0, 100.0);
                let ph = read_f32(preset, s, 10);
                let align = read_f32(preset, s, 11).clamp(0.0, 5.0);
                write_f32(preset, s, 0, 0.0);
                write_f32(preset, s, 1, 50.0);
                write_f32(preset, s, 2, 50.0);
                write_f32(preset, s, 3, 50.0);
                write_f32(preset, s, 4, 50.0);
                write_f32(preset, s, 5, 50.0);
                write_f32(preset, s, 6, src_b);
                write_f32(preset, s, 7, b_gain);
                write_f32(preset, s, 8, b_lvl);
                write_f32(preset, s, 9, b_bass);
                write_f32(preset, s, 10, b_mid);
                write_f32(preset, s, 11, b_treb);
                write_f32(preset, s, 12, blend);
                write_f32(preset, s, 13, align);
                let flags = u8::from(ph >= 0.5) | (u8::from(spread >= 50.0) << 1);
                write_f32(preset, s, 14, flags as f32);
            } else if cat == 7 && matches!(fx_id & 0xFFFF, 6 | 7) {
                let shifted_id = fx_id - 1;
                preset[base + 4..base + 8].copy_from_slice(&shifted_id.to_le_bytes());
                write_f32(preset, s, MODEL_PARAM_IDX, ((fx_id & 0xFFFF) - 2) as f32);
            }
        }
        if ver < PRESET_SCHEMA_V8 {
            let cur_eid = u32::from_le_bytes([
                preset[base + 4],
                preset[base + 5],
                preset[base + 6],
                preset[base + 7],
            ]);
            if effect_category_from_id(cur_eid, s) == CAT_EQ {
                let old_var = (cur_eid & 0xFFFF) as usize;
                let old_m = if old_var == 0 { 0 } else { old_var - 1 };
                let to_db = |v: f32| ((v.clamp(0.0, 100.0) - 50.0) * 0.24).clamp(-12.0, 12.0);
                match old_m {
                    0 => {
                        let b = read_f32(preset, s, 0);
                        let m = read_f32(preset, s, 1);
                        let t = read_f32(preset, s, 2);
                        let tight = read_f32(preset, s, 3) >= 0.5;
                        let nid = effect_id_for_model(CAT_EQ, EqModel::Para5Band as usize);
                        preset[base + 4..base + 8].copy_from_slice(&nid.to_le_bytes());
                        let defs = default_params_for_effect(nid, s);
                        for (p, &d) in defs.iter().enumerate() {
                            write_f32(preset, s, p, d);
                        }
                        write_f32(preset, s, 1, if tight { 160.0 } else { 250.0 });
                        write_f32(preset, s, 2, to_db(b));
                        write_f32(preset, s, 7, 1000.0);
                        write_f32(preset, s, 8, to_db(m));
                        write_f32(preset, s, 13, if tight { 3200.0 } else { 2200.0 });
                        write_f32(preset, s, 14, to_db(t));
                    }
                    1 => {
                        let nid = effect_id_for_model(CAT_EQ, EqModel::Tilt as usize);
                        preset[base + 4..base + 8].copy_from_slice(&nid.to_le_bytes());
                        write_f32(preset, s, MODEL_PARAM_IDX, EqModel::Tilt as u8 as f32);
                    }
                    2 => {
                        let nid = effect_id_for_model(CAT_EQ, EqModel::MidBoost as usize);
                        preset[base + 4..base + 8].copy_from_slice(&nid.to_le_bytes());
                        write_f32(preset, s, MODEL_PARAM_IDX, EqModel::MidBoost as u8 as f32);
                    }
                    3 => {
                        let lo_cut = read_f32(preset, s, 0).clamp(20.0, 500.0);
                        let lo_g = read_f32(preset, s, 1).clamp(-15.0, 15.0);
                        let lo_f = read_f32(preset, s, 2).clamp(30.0, 400.0);
                        let m1_g = read_f32(preset, s, 3).clamp(-15.0, 15.0);
                        let m1_f = read_f32(preset, s, 4).clamp(100.0, 1200.0);
                        let m1_q = read_f32(preset, s, 5).clamp(0.3, 10.0);
                        let m2_g = read_f32(preset, s, 6).clamp(-15.0, 15.0);
                        let m2_f = read_f32(preset, s, 7).clamp(250.0, 4000.0);
                        let m2_q = read_f32(preset, s, 8).clamp(0.3, 10.0);
                        let hi_g = read_f32(preset, s, 9).clamp(-15.0, 15.0);
                        let hi_f = read_f32(preset, s, 10).clamp(2000.0, 16000.0);
                        let hi_cut = read_f32(preset, s, 11).clamp(2000.0, 20000.0);
                        let lvl = read_f32(preset, s, 12).clamp(-15.0, 15.0);
                        let nid = effect_id_for_model(CAT_EQ, EqModel::Para5Band as usize);
                        preset[base + 4..base + 8].copy_from_slice(&nid.to_le_bytes());
                        let defs = default_params_for_effect(nid, s);
                        for (p, &d) in defs.iter().enumerate() {
                            write_f32(preset, s, p, d);
                        }
                        write_f32(preset, s, 0, lo_cut);
                        write_f32(preset, s, 1, lo_f);
                        write_f32(preset, s, 2, lo_g);
                        write_f32(preset, s, 4, m1_f);
                        write_f32(preset, s, 5, m1_g);
                        write_f32(preset, s, 6, m1_q);
                        write_f32(preset, s, 7, m2_f);
                        write_f32(preset, s, 8, m2_g);
                        write_f32(preset, s, 9, m2_q);
                        write_f32(preset, s, 13, hi_f);
                        write_f32(preset, s, 14, hi_g);
                        write_f32(preset, s, 16, hi_cut);
                        write_f32(preset, s, 17, lvl);
                    }
                    4 => {
                        let nid = effect_id_for_model(CAT_EQ, EqModel::Gtr7Band as usize);
                        preset[base + 4..base + 8].copy_from_slice(&nid.to_le_bytes());
                        write_f32(preset, s, MODEL_PARAM_IDX, EqModel::Gtr7Band as u8 as f32);
                    }
                    _ => {
                        let nid = effect_id_for_model(CAT_EQ, EqModel::Bass7Band as usize);
                        preset[base + 4..base + 8].copy_from_slice(&nid.to_le_bytes());
                        write_f32(preset, s, MODEL_PARAM_IDX, EqModel::Bass7Band as u8 as f32);
                    }
                }
            }
        }
        if ver < PRESET_SCHEMA_V9 && effect_category_from_id(
            u32::from_le_bytes([preset[base + 4], preset[base + 5], preset[base + 6], preset[base + 7]]),
            s,
        ) == 6 {
            let cur_res = read_f32(preset, s, CAB_IR_RES_PARAM_IDX);
            if !cur_res.is_finite() || cur_res > 2.0 {
                write_f32(preset, s, CAB_IR_RES_PARAM_IDX, 0.0); // default 512 taps (IR_TAPS)
            }
        }
        // Normalize legacy 0.0 NAM slot index to 1.0 (`1..=NAM_BANK`) so `NAM: Base` can never reappear.
        let final_eid = u32::from_le_bytes([
            preset[base + 4],
            preset[base + 5],
            preset[base + 6],
            preset[base + 7],
        ]);
        if effect_category_from_id(final_eid, s) == 3 {
            let cur_slot = read_f32(preset, s, NAM_SLOT_PARAM_IDX);
            if !cur_slot.is_finite() || cur_slot < 1.0 || cur_slot > NAM_BANK as f32 {
                let fixed = if !cur_slot.is_finite() || cur_slot < 1.0 {
                    1.0
                } else {
                    NAM_BANK as f32
                };
                write_f32(preset, s, NAM_SLOT_PARAM_IDX, fixed);
            }
        }
    }
    preset[PRESET_SCHEMA_OFFSET..PRESET_SCHEMA_OFFSET + 2]
        .copy_from_slice(&PRESET_SCHEMA_V9.to_le_bytes());
    true
}

/// Normalized `0..=1024` 7-point coordinates for the OpenGP150 audio-pulse logo.
pub const SPLASH_PULSE_NORM: [(u16, u16); 7] = [
    (230, 512),
    (352, 512),
    (424, 316),
    (516, 708),
    (606, 432),
    (664, 512),
    (794, 512),
];

/// Scales [`SPLASH_PULSE_NORM`] cleanly into an LCD bounding box `(box_x, box_y, box_w, box_h)`.
pub const fn scale_splash_pulse(box_x: u16, box_y: u16, box_w: u16, box_h: u16) -> [(u16, u16); 7] {
    let mut out = [(0u16, 0u16); 7];
    let mut i = 0usize;
    while i < 7 {
        let (nx, ny) = SPLASH_PULSE_NORM[i];
        let x = box_x as u32 + ((nx as u32 * box_w as u32) + 512) / 1024;
        let y = box_y as u32 + ((ny as u32 * box_h as u32) + 512) / 1024;
        out[i] = (x as u16, y as u16);
        i += 1;
    }
    out
}

/// Persistent Cortex-M7 crash dump magic (`"OGCF"`).
pub const FAULT_DUMP_MAGIC: [u8; 4] = *b"OGCF";
pub const FAULT_DUMP_VERSION: u8 = 1;
pub const FAULT_DUMP_WIRE_LEN: usize = 64;
pub const FAULT_FLAG_LCD_READY: u8 = 1 << 0;
pub const FAULT_FLAG_AUTO_REBOOT: u8 = 1 << 1;
pub const FAULT_FLAG_BOOT_LOOP_DFU: u8 = 1 << 2;
pub const FAULT_FLAG_PERSISTED: u8 = 1 << 3;

/// Fixed 64-byte CRC-protected Cortex-M7F exception record stored in OCRAM mailbox
/// (`0x2027_FF00`) during a fault and persisted to QSPI NOR (`0x00FF_E000`) on next boot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct FaultDumpRecord {
    pub version: u8,
    pub vec: u8,
    pub flags: u8,
    pub boot_loop_count: u8,
    pub pc: u32,
    pub lr: u32,
    pub sp: u32,
    pub cfsr: u32,
    pub hfsr: u32,
    pub bfar: u32,
    pub mmfar: u32,
    pub xpsr: u32,
    pub r0: u32,
    pub r1: u32,
    pub boot_stage: u32,
    pub uptime_ms: u32,
    pub fw_build_id: u32,
}

impl FaultDumpRecord {
    #[inline]
    pub fn encode(&self, out: &mut [u8; FAULT_DUMP_WIRE_LEN]) {
        out[0..4].copy_from_slice(&FAULT_DUMP_MAGIC);
        out[4] = if self.version == 0 { FAULT_DUMP_VERSION } else { self.version };
        out[5] = self.vec;
        out[6] = self.flags;
        out[7] = self.boot_loop_count;
        out[8..12].copy_from_slice(&self.pc.to_le_bytes());
        out[12..16].copy_from_slice(&self.lr.to_le_bytes());
        out[16..20].copy_from_slice(&self.sp.to_le_bytes());
        out[20..24].copy_from_slice(&self.cfsr.to_le_bytes());
        out[24..28].copy_from_slice(&self.hfsr.to_le_bytes());
        out[28..32].copy_from_slice(&self.bfar.to_le_bytes());
        out[32..36].copy_from_slice(&self.mmfar.to_le_bytes());
        out[36..40].copy_from_slice(&self.xpsr.to_le_bytes());
        out[40..44].copy_from_slice(&self.r0.to_le_bytes());
        out[44..48].copy_from_slice(&self.r1.to_le_bytes());
        out[48..52].copy_from_slice(&self.boot_stage.to_le_bytes());
        out[52..56].copy_from_slice(&self.uptime_ms.to_le_bytes());
        out[56..60].copy_from_slice(&self.fw_build_id.to_le_bytes());
        let crc = crc32_ieee_const(&out[0..60]);
        out[60..64].copy_from_slice(&crc.to_le_bytes());
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < FAULT_DUMP_WIRE_LEN {
            return None;
        }
        if bytes[0..4] != FAULT_DUMP_MAGIC || bytes[4] != FAULT_DUMP_VERSION {
            return None;
        }
        let expected_crc = crc32_ieee_const(&bytes[0..60]);
        let stored_crc = u32::from_le_bytes([bytes[60], bytes[61], bytes[62], bytes[63]]);
        if stored_crc != expected_crc {
            return None;
        }
        let r_u32 = |off: usize| -> u32 {
            u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]])
        };
        Some(Self {
            version: bytes[4],
            vec: bytes[5],
            flags: bytes[6],
            boot_loop_count: bytes[7],
            pc: r_u32(8),
            lr: r_u32(12),
            sp: r_u32(16),
            cfsr: r_u32(20),
            hfsr: r_u32(24),
            bfar: r_u32(28),
            mmfar: r_u32(32),
            xpsr: r_u32(36),
            r0: r_u32(40),
            r1: r_u32(44),
            boot_stage: r_u32(48),
            uptime_ms: r_u32(52),
            fw_build_id: r_u32(56),
        })
    }

    pub const fn vector_name(vec: u8) -> &'static str {
        match vec {
            2 => "NMI",
            3 => "HardFault",
            4 => "MemManage",
            5 => "BusFault",
            6 => "UsageFault",
            11 => "SVCall",
            12 => "DebugMon",
            14 => "PendSV",
            15 => "SysTick",
            _ => "IRQ/Unknown",
        }
    }

    /// Pure `no_std` CFSR bit decoder writing `|`-separated fault flags into `out`.
    pub fn write_cfsr_flags(cfsr: u32, out: &mut [u8; 160]) -> &str {
        if cfsr == 0 {
            return "none";
        }
        let bits: &[(u32, &[u8])] = &[
            (1 << 0, b"IACCVIOL"),
            (1 << 1, b"DACCVIOL"),
            (1 << 3, b"MUNSTKERR"),
            (1 << 4, b"MSTKERR"),
            (1 << 5, b"MLSPERR"),
            (1 << 7, b"MMARVALID"),
            (1 << 8, b"IBUSERR"),
            (1 << 9, b"PRECISERR"),
            (1 << 10, b"IMPRECISERR"),
            (1 << 11, b"UNSTKERR"),
            (1 << 12, b"STKERR"),
            (1 << 13, b"LSPERR"),
            (1 << 15, b"BFARVALID"),
            (1 << 16, b"UNDEFINSTR"),
            (1 << 17, b"INVSTATE"),
            (1 << 18, b"INVPC"),
            (1 << 19, b"NOCP"),
            (1 << 24, b"UNALIGNED"),
            (1 << 25, b"DIVBYZERO"),
        ];
        let mut pos = 0usize;
        for &(mask, name) in bits {
            if (cfsr & mask) != 0 {
                let need = if pos > 0 { 1 + name.len() } else { name.len() };
                if pos + need > out.len() {
                    break;
                }
                if pos > 0 {
                    out[pos] = b'|';
                    pos += 1;
                }
                out[pos..pos + name.len()].copy_from_slice(name);
                pos += name.len();
            }
        }
        if pos == 0 {
            "other"
        } else {
            core::str::from_utf8(&out[..pos]).unwrap_or("other")
        }
    }
}
