// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150 — Clean-room Valeton GP-150 USB-MIDI SysEx protocol implementation.

use std::collections::BTreeMap;

pub use opengp150_core::{
    AudioEngineConfig, BULK_OP_ABORT, BULK_OP_CHUNK, BULK_OP_COMMIT, BULK_OP_REBOOT,
    BULK_OP_START, BULK_OP_STATUS, BulkError, BulkState, BulkStatus, BulkTarget, CMD_CHAIN_ORDER,
    CMD_CUSTOM_AUDIO_CFG, CMD_CUSTOM_AUDIO_DIAG, CMD_CUSTOM_BT_DIAG, CMD_CUSTOM_BULK_XFER,
    CMD_CUSTOM_CTRL_MAP, CMD_CUSTOM_DRUM, CMD_CUSTOM_DSP_TEST, CMD_CUSTOM_EXT_DIAG,
    CMD_CUSTOM_FACTORY_RESET, CMD_CUSTOM_FL_CLEAR_SR, CMD_CUSTOM_FL_INSPECT,
    CMD_CUSTOM_FL_REBOOT_BL, CMD_CUSTOM_FL_TEST_SECTOR, CMD_CUSTOM_FW_STATUS, CMD_CUSTOM_GLOBAL,
    CMD_CUSTOM_INFO, CMD_CUSTOM_LOOPER, CMD_CUSTOM_MIDI_CC_MAP, CMD_CUSTOM_MIDI_DIAG,
    CMD_CUSTOM_MIDI_STOMP, CMD_CUSTOM_NAM_DIAG, CMD_CUSTOM_PRESET_NAMES, CMD_CUSTOM_SCENES,
    CMD_CUSTOM_SLOT_NAMES, CMD_CUSTOM_SLOT_ROUTES, CMD_CUSTOM_TELEMETRY, CMD_CUSTOM_TUNER,
    CMD_CUSTOM_WHITEBOX, CMD_FW_UPDATE_END, CMD_FW_UPDATE_REGION, CMD_FW_UPDATE_START,
    CMD_FX_PARAM, CMD_FX_POWER, CMD_FX_SELECT, CMD_PRESET_READ, CMD_PRESET_RENAME,
    CMD_PRESET_SAVE, CMD_SESSION_OPEN, CMD_SLOTS_ALT, CMD_SLOTS_CAB, CMD_SLOTS_NAM,
    CMD_UPLOAD_ALT, CMD_UPLOAD_CAB, CMD_UPLOAD_NAM, CtrlAssign, CustomDspTestReport,
    CustomExtDiag, CustomFwInfo, CustomNamDiag, CustomTelemetry, DrumState, ExpAssign,
    FwUpdateStatus, GlobalSettings, PRESET_SCENES_WIRE_LEN, PRESET_SLOT_MAX, PRESET_SLOT_MIN,
    PresetControlMap, PresetScenes, SCENE_COUNT, TunerState, crc8, crc16_modbus, crc32_ieee,
    looper::{LooperState, LooperStatus},
    normalize_preset_slot,
    midi::{
        MIDI_CC_MAP_COUNT, MidiCcParamMap, MidiDiagSnapshot, MidiLearnState, PresetMidiConfig,
        STOMP_SLOT_COUNT, StompAssign, StompTarget, StompTargetKind,
    },
    whitebox::{OWBX_WIRE_LEN, WhiteboxSpec, WhiteboxTopology},
};

pub const FRAME_SIZE_DEFAULT: usize = 0x78;
pub const MAX_PAYLOAD_LEN: usize = 0x3e80;
pub const MAX_CHUNKS: usize = 0x80;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryKind {
    CabIr,
    Nam,
    Alt,
}

impl LibraryKind {
    pub fn read_cmd(self) -> u32 {
        match self {
            Self::CabIr => CMD_SLOTS_CAB,
            Self::Nam => CMD_SLOTS_NAM,
            Self::Alt => CMD_SLOTS_ALT,
        }
    }

    pub fn upload_cmd(self) -> u32 {
        match self {
            Self::CabIr => CMD_UPLOAD_CAB,
            Self::Nam => CMD_UPLOAD_NAM,
            Self::Alt => CMD_UPLOAD_ALT,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::CabIr => "Cabinet IR",
            Self::Nam => "NAM A2 Lite",
            Self::Alt => "Aux Library",
        }
    }
}

/// Clean-room LZO1X-1 decompressor (bounded by `expected_len` when known).
pub fn lzo1x_decompress(src: &[u8], expected_len: Option<usize>) -> Result<Vec<u8>, String> {
    if src.is_empty() {
        return Err("empty LZO1X stream".to_string());
    }

    let mut out = Vec::with_capacity(expected_len.unwrap_or(src.len().saturating_mul(2)));
    let mut ip = 0usize;

    let copy_match = |out: &mut Vec<u8>, dist: usize, len: usize| -> Result<(), String> {
        if dist == 0 || dist > out.len() {
            return Err(format!("LZO1X invalid match distance {dist} at out len {}", out.len()));
        }
        for _ in 0..len {
            let b = out[out.len() - dist];
            out.push(b);
        }
        Ok(())
    };

    let read_u8 = |ip: &mut usize| -> Result<usize, String> {
        let b = *src.get(*ip).ok_or_else(|| "unexpected end of LZO1X stream".to_string())?;
        *ip += 1;
        Ok(b as usize)
    };

    let read_ext_len = |src: &[u8], ip: &mut usize, base: usize| -> Result<usize, String> {
        let mut len = base;
        loop {
            let b = *src.get(*ip).ok_or_else(|| "unexpected end in LZO1X ext len".to_string())?;
            *ip += 1;
            if b == 0 {
                len += 255;
            } else {
                len += b as usize;
                return Ok(len);
            }
        }
    };

    let mut t = src[ip] as usize;
    let mut gt_first = false;

    if t > 17 {
        ip += 1;
        t -= 17;
        if ip + t > src.len() {
            return Err("LZO1X truncated initial literals".to_string());
        }
        out.extend_from_slice(&src[ip..ip + t]);
        ip += t;
        if t < 4 {
            t = read_u8(&mut ip)?;
            gt_first = true;
        } else {
            t = read_u8(&mut ip)?;
            if t < 16 {
                let d = 1 + 0x0800 + (t >> 2) + (read_u8(&mut ip)? << 2);
                copy_match(&mut out, d, 3)?;
                let trail = (src[ip - 2] & 3) as usize;
                if trail > 0 {
                    if ip + trail > src.len() {
                        return Err("LZO1X truncated initial trailing literals".to_string());
                    }
                    out.extend_from_slice(&src[ip..ip + trail]);
                    ip += trail;
                    t = read_u8(&mut ip)?;
                    gt_first = true;
                }
            } else {
                gt_first = true;
            }
        }
    }

    loop {
        if !gt_first {
            t = read_u8(&mut ip)?;
        }
        gt_first = false;

        if t < 16 {
            let mut lit = t;
            if lit == 0 {
                lit = read_ext_len(src, &mut ip, 15)?;
            }
            let lit_bytes = lit + 3;
            if ip + lit_bytes > src.len() {
                return Err("LZO1X truncated literal run".to_string());
            }
            out.extend_from_slice(&src[ip..ip + lit_bytes]);
            ip += lit_bytes;

            t = read_u8(&mut ip)?;
            if t < 16 {
                let d = 1 + 0x0800 + (t >> 2) + (read_u8(&mut ip)? << 2);
                copy_match(&mut out, d, 3)?;
                let trail = (src[ip - 2] & 3) as usize;
                if trail == 0 {
                    continue;
                }
                if ip + trail > src.len() {
                    return Err("LZO1X truncated trailing literals".to_string());
                }
                out.extend_from_slice(&src[ip..ip + trail]);
                ip += trail;
                t = read_u8(&mut ip)?;
            }
        }

        loop {
            let (m_len, m_pos) = if t >= 64 {
                let len = (t >> 5) - 1 + 2;
                let dist = 1 + ((t >> 2) & 7) + (read_u8(&mut ip)? << 3);
                (len, dist)
            } else if t >= 32 {
                let mut len = t & 31;
                if len == 0 {
                    len = read_ext_len(src, &mut ip, 31)?;
                }
                len += 2;
                let lo = read_u8(&mut ip)?;
                let hi = read_u8(&mut ip)?;
                let dist = 1 + (lo >> 2) + (hi << 6);
                (len, dist)
            } else if t >= 16 {
                let off_hi = (t & 8) << 11;
                let mut len = t & 7;
                if len == 0 {
                    len = read_ext_len(src, &mut ip, 7)?;
                }
                len += 2;
                let lo = read_u8(&mut ip)?;
                let hi = read_u8(&mut ip)?;
                let mut dist = off_hi + (lo >> 2) + (hi << 6);
                if dist == 0 {
                    if let Some(exp) = expected_len
                        && out.len() != exp
                    {
                        return Err(format!(
                            "LZO1X length mismatch: got {} bytes, expected {exp}",
                            out.len()
                        ));
                    }
                    return Ok(out);
                }
                dist += 0x4000;
                (len, dist)
            } else {
                let dist = 1 + (t >> 2) + (read_u8(&mut ip)? << 2);
                (2, dist)
            };

            copy_match(&mut out, m_pos, m_len)?;
            let trail = (src[ip - 2] & 3) as usize;
            if trail == 0 {
                break;
            }
            if ip + trail > src.len() {
                return Err("LZO1X truncated match trailing literals".to_string());
            }
            out.extend_from_slice(&src[ip..ip + trail]);
            ip += trail;
            t = read_u8(&mut ip)?;
        }
    }
}

/// Wraps an 8-byte+ inner frame into a MIDI SysEx packet (`F0 ... F7`) using nibble encoding.
pub fn to_sysex(frame: &[u8]) -> Result<Vec<u8>, String> {
    if frame.len() < 8 {
        return Err("frame must be at least 8 bytes".to_string());
    }
    let body_bytes = frame.len() - 8;
    let mut out = Vec::with_capacity(10 + body_bytes * 2);
    out.push(0xF0);
    out.push(frame[0]);
    out.push(0); // CRC8 & 0x7F placeholder
    out.extend_from_slice(&frame[2..8]);
    for &b in &frame[8..] {
        out.push(b >> 4);
        out.push(b & 0x0F);
    }
    out[2] = crc8(&out[3..]) & 0x7F;
    out.push(0xF7);
    Ok(out)
}

/// Validates and decodes a MIDI SysEx message (`F0 ... F7`) back into an inner frame.
pub fn from_sysex(sysex: &[u8]) -> Result<Vec<u8>, String> {
    if sysex.len() < 10 || sysex[0] != 0xF0 || *sysex.last().unwrap_or(&0) != 0xF7 {
        return Err("invalid SysEx delimiters or length".to_string());
    }
    let is_control = sysex[3] == 0 && sysex[4] == 0;
    if !is_control && (sysex.len() & 1) != 0 {
        return Err("SysEx nibble payload length must be even".to_string());
    }
    let expected_crc = crc8(&sysex[3..sysex.len() - 1]) & 0x7F;
    if sysex[2] != expected_crc {
        return Err(format!(
            "SysEx CRC mismatch: got 0x{:02x}, expected 0x{expected_crc:02x}",
            sysex[2]
        ));
    }
    if is_control {
        return Ok(sysex[1..sysex.len() - 1].to_vec());
    }
    let mut out = Vec::with_capacity(8 + (sysex.len() - 10) / 2);
    out.extend_from_slice(&sysex[1..9]);
    for pair in sysex[9..sysex.len() - 1].chunks_exact(2) {
        if pair[0] > 0x0F || pair[1] > 0x0F {
            return Err("invalid SysEx nibble > 0x0F".to_string());
        }
        out.push((pair[0] << 4) | pair[1]);
    }
    Ok(out)
}

/// Builds chunked raw frames ready to pass through `to_sysex`.
pub fn frames(
    sub: u8,
    cmd: u32,
    payload: &[u8],
    tag: u8,
    frame_size: usize,
) -> Result<Vec<Vec<u8>>, String> {
    if payload.len() > MAX_PAYLOAD_LEN {
        return Err(format!("payload exceeds {MAX_PAYLOAD_LEN} bytes"));
    }
    if frame_size == 0 || frame_size > FRAME_SIZE_DEFAULT {
        return Err(format!(
            "frame_size must be in 1..={FRAME_SIZE_DEFAULT}, got {frame_size}"
        ));
    }

    let declared_len = (payload.len() + 4) as u16;
    let mut msg = Vec::with_capacity(8 + payload.len());
    msg.push(0x01); // flags: bit0 = inner CRC present
    msg.push(0x00); // CRC placeholder
    msg.extend_from_slice(&declared_len.to_le_bytes());
    msg.push(sub);
    msg.push(((cmd >> 16) & 0xFF) as u8);
    msg.push((cmd & 0xFF) as u8);
    msg.push(((cmd >> 8) & 0xFF) as u8);
    msg.extend_from_slice(payload);
    msg[1] = crc8(&msg[4..]);

    let total_len = msg.len();
    let chunk_count = total_len.div_ceil(frame_size);
    if chunk_count > MAX_CHUNKS {
        return Err(format!("too many chunks: {chunk_count} > {MAX_CHUNKS}"));
    }

    let mut out = Vec::with_capacity(chunk_count);
    for (seq, chunk_data) in msg.chunks(frame_size).enumerate() {
        let offset = seq * frame_size;
        let mut frame = Vec::with_capacity(8 + chunk_data.len());
        frame.push(0x7F);
        frame.push(0x00); // inner chunk CRC placeholder
        frame.push((total_len & 0x7F) as u8);
        frame.push((total_len >> 7) as u8);
        frame.push((offset & 0x7F) as u8);
        frame.push((offset >> 7) as u8);
        frame.push(tag);
        frame.push(seq as u8);
        frame.extend_from_slice(chunk_data);
        frame[1] = crc8(&frame[2..]) & 0x7F;
        out.push(frame);
    }
    Ok(out)
}

pub fn ack_sysex(tag: u8) -> Vec<u8> {
    let mut frame = [0x7F, 0, 0, 0, 0, 0, tag & 0x7F, 0];
    frame[1] = crc8(&frame[2..]) & 0x7F;
    to_sysex(&frame).expect("8-byte ACK frame is valid")
}

/// Builds a 10-byte Mode 2 `SYN` handshake SysEx frame (`cmd=0x01`, e.g. `flags=0x02` for inner CRC-8).
pub fn build_syn_sysex(flags: u8) -> Vec<u8> {
    let mut frame = [0x7F, 0, 0, 0, 0x01, flags & 0x7F, 0, 0];
    frame[1] = crc8(&frame[2..]) & 0x7F;
    to_sysex(&frame).expect("10-byte SYN frame is valid")
}

/// Builds a 10-byte Mode 2 `SYN-ACK` handshake SysEx frame (`cmd=0x02`).
pub fn build_syn_ack_sysex(flags: u8) -> Vec<u8> {
    let mut frame = [0x7F, 0, 0, 0, 0x02, flags & 0x7F, 0, 0];
    frame[1] = crc8(&frame[2..]) & 0x7F;
    to_sysex(&frame).expect("10-byte SYN-ACK frame is valid")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    pub sub: u8,
    pub cmd: u32,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlFrame {
    Ack { msg_id: u8 },
    Syn { flags: u8 },
    SynAck { flags: u8 },
    Window { msg_id: u8, start_seq: u8, next_offset: u16, rem_len: u16 },
    ResendReq { msg_id: u8, total_len: u16 },
    Unknown { kind: u8, bytes: Vec<u8> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RxEvent {
    Packet(Packet),
    Ack { tag: u8, ok: bool },
    Control(ControlFrame),
}

#[derive(Default)]
struct Assembly {
    buf: Vec<u8>,
    received: Vec<bool>,
    received_bytes: usize,
}

#[derive(Default)]
pub struct Parser {
    assemblies: BTreeMap<u8, Assembly>,
    pub last_packet_tag: u8,
}

impl Parser {
    pub fn receive(&mut self, sysex: &[u8]) -> Result<Option<RxEvent>, String> {
        if let Some(ok) = parse_ht_midi_ack(sysex) {
            return Ok(Some(RxEvent::Ack { tag: 0xFE, ok }));
        }
        let frame = from_sysex(sysex)?;
        let total_len = (frame[2] as usize) | ((frame[3] as usize) << 7);
        let offset = (frame[4] as usize) | ((frame[5] as usize) << 7);
        let tag = frame[6];

        if total_len == 0 {
            let kind = frame[4];
            return Ok(Some(match kind {
                0x00 => RxEvent::Ack {
                    tag,
                    ok: frame[5] == 0,
                },
                0x01 => RxEvent::Control(ControlFrame::Syn { flags: frame[5] }),
                0x02 => RxEvent::Control(ControlFrame::SynAck { flags: frame[5] }),
                0x03 => RxEvent::Control(ControlFrame::Window {
                    msg_id: tag,
                    start_seq: frame[5],
                    next_offset: (*frame.get(8).unwrap_or(&0) as u16)
                        | ((*frame.get(9).unwrap_or(&0) as u16) << 7),
                    rem_len: (*frame.get(10).unwrap_or(&0) as u16)
                        | ((*frame.get(11).unwrap_or(&0) as u16) << 7),
                }),
                0x04 => RxEvent::Control(ControlFrame::ResendReq {
                    msg_id: tag,
                    total_len: (*frame.get(8).unwrap_or(&0) as u16)
                        | ((*frame.get(9).unwrap_or(&0) as u16) << 7),
                }),
                _ => RxEvent::Control(ControlFrame::Unknown { kind, bytes: frame }),
            }));
        }

        let payload = &frame[8..];
        if offset + payload.len() > total_len {
            return Err("chunk exceeds declared total_len".to_string());
        }

        let asm = self.assemblies.entry(tag).or_insert_with(|| Assembly {
            buf: vec![0u8; total_len],
            received: vec![false; total_len],
            received_bytes: 0,
        });
        if asm.buf.len() != total_len {
            self.assemblies.remove(&tag);
            return Err("mismatched total_len in multi-chunk assembly".to_string());
        }

        for (i, &b) in payload.iter().enumerate() {
            let idx = offset + i;
            if !asm.received[idx] {
                asm.buf[idx] = b;
                asm.received[idx] = true;
                asm.received_bytes += 1;
            }
        }

        if asm.received_bytes < total_len {
            return Ok(None);
        }

        let completed = self.assemblies.remove(&tag).unwrap().buf;
        if completed.len() < 8 {
            return Err("reassembled message shorter than 8 bytes".to_string());
        }
        let flags = completed[0];
        let expected_crc = completed[1];
        let declared_len = u16::from_le_bytes([completed[2], completed[3]]) as usize;
        let inner = &completed[4..];

        if (flags & 1) != 0 {
            let actual = crc8(inner);
            if actual != expected_crc {
                return Err(format!(
                    "inner CRC8 mismatch: got 0x{actual:02x}, expected 0x{expected_crc:02x}"
                ));
            }
        }

        let decoded = if ((flags >> 1) & 1) != 0 {
            lzo1x_decompress(inner, Some(declared_len))?
        } else {
            inner.to_vec()
        };

        if decoded.len() < 4 {
            return Err("decoded packet shorter than 4-byte header".to_string());
        }
        let sub = decoded[0];
        let cmd = ((decoded[1] as u32) << 16) | ((decoded[3] as u32) << 8) | (decoded[2] as u32);
        self.last_packet_tag = tag;
        Ok(Some(RxEvent::Packet(Packet {
            sub,
            cmd,
            body: decoded[4..].to_vec(),
        })))
    }
}

pub fn validate_preset_name(name: &str) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.len() > 16 {
        return Err("name must be 1-16 bytes, no control chars".to_string());
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err("name must be 1-16 bytes, no control chars".to_string());
    }
    Ok(trimmed.to_string())
}

pub fn build_preset_read(slot: Option<u16>) -> Vec<u8> {
    let (lo, hi, cur_flag) = match slot {
        Some(s) => {
            let b = s.to_le_bytes();
            (b[0], b[1], 0u8)
        }
        None => (0xFF, 0xFF, 1u8),
    };
    vec![0x11, 0x30, 0x02, 0x00, lo, hi, cur_flag]
}

pub fn build_preset_save(slot: u16, name: &str) -> Result<Vec<u8>, String> {
    let clean = validate_preset_name(name)?;
    let mut out = vec![0u8; 24];
    out[0..4].copy_from_slice(&0x00181020u32.to_le_bytes());
    out[4..6].copy_from_slice(&slot.to_le_bytes());
    out[8..8 + clean.len()].copy_from_slice(clean.as_bytes());
    Ok(out)
}

pub fn build_preset_rename(slot: u16, name: &str) -> Result<Vec<u8>, String> {
    let clean = validate_preset_name(name)?;
    let mut out = vec![0u8; 24];
    out[0] = b'!';
    out[1] = b'0';
    out[2] = 0x18;
    out[3] = 0x00;
    out[4..6].copy_from_slice(&slot.to_le_bytes());
    out[6..6 + clean.len()].copy_from_slice(clean.as_bytes());
    Ok(out)
}

pub fn build_fx_power(slot_idx: u8, enabled: bool) -> Vec<u8> {
    let mut out = vec![0u8; 8];
    out[0..4].copy_from_slice(&0x00083031u32.to_le_bytes());
    out[4] = slot_idx;
    out[5] = u8::from(enabled);
    out
}

pub fn build_fx_select(slot_idx: u8, effect_id: u32) -> Vec<u8> {
    let mut out = vec![0u8; 12];
    out[0..4].copy_from_slice(&0x000c3032u32.to_le_bytes());
    out[4..8].copy_from_slice(&effect_id.to_le_bytes());
    out[8] = slot_idx;
    out
}

pub fn build_fx_param(slot_idx: u8, effect_id: u32, param_idx: u8, value: f32) -> Vec<u8> {
    let mut out = vec![0u8; 16];
    out[0..4].copy_from_slice(&0x00103033u32.to_le_bytes());
    out[4..8].copy_from_slice(&effect_id.to_be_bytes());
    out[8..12].copy_from_slice(&value.to_le_bytes());
    out[12] = slot_idx;
    out[13] = param_idx;
    out
}

pub fn build_chain_order(order: &[u8; 12]) -> Result<Vec<u8>, String> {
    let mut seen = [false; 12];
    for &x in order {
        if x as usize >= 12 || seen[x as usize] {
            return Err(format!("invalid signal chain permutation: {order:?}"));
        }
        seen[x as usize] = true;
    }
    let mut out = vec![0u8; 16];
    out[0..4].copy_from_slice(&0x00103034u32.to_le_bytes());
    out[4..16].copy_from_slice(order);
    Ok(out)
}

pub fn build_slots_read(kind: LibraryKind) -> Vec<u8> {
    vec![(kind.read_cmd() & 0xFF) as u8, 0x10, 0x02, 0x00]
}

pub fn build_custom_dsp_test(toggle_bypass: Option<bool>, blocks: u16) -> Vec<u8> {
    let b = blocks.to_le_bytes();
    match toggle_bypass {
        Some(bypass) => vec![1, u8::from(bypass), b[0], b[1]],
        None => vec![0, 0, b[0], b[1]],
    }
}

/// Encodes a fixed-size custom state write payload (`[1, wire...]`) for `0x330F3..=0x330F6`.
pub fn encode_custom_write<const N: usize>(encode: impl FnOnce(&mut [u8; N])) -> Vec<u8> {
    let mut buf = [0u8; N];
    encode(&mut buf);
    let mut out = Vec::with_capacity(1 + N);
    out.push(1);
    out.extend_from_slice(&buf);
    out
}

/// Encodes a Valeton `5868USB` nibble-framed SysEx message `[0xF0, hi/lo..., 0xF7]`.
///
/// Matches `HTFirmware::timerCallback` / `getMidiMessage` framing (`chan=0x01` ctrl, `0xFF` chunk).
/// Chunk size used by `5868USB` when HTFW SysEx nibble-encoding (`+0x88 == 1`) is enabled
/// (`(4 + 19) * 2 + 2 = 48` SysEx bytes <= 64-byte USB endpoint packet).
pub const HTFW_NIBBLE_CHUNK: usize = 0x13;
/// Un-nibbled fallback chunk size in `5868USB` (`+0x88 == 0`).
pub const HTFW_PLAIN_CHUNK: usize = 0x2A;
/// Maximum retry count observed in `5868USB` (`HTFirmware::timerCallback` / `reciveACKData`).
pub const HTFW_MAX_RETRIES: usize = 6;

/// Builds the 14-byte `0x11 0x61` HTFW region-start payload observed in `5868USB`:
/// `[0x11, 0x61, kind, 0x00, 0x00, 0x00, chunk_count (LE32), wire_len (LE32)]`,
/// where `wire_len = 2 + payload_len` accounts for the `[0x11, kind]` wire prefix
/// and `chunk_count = ceil(wire_len / 19)`.
pub fn build_htfw_region_start(kind: u8, payload_len: usize) -> [u8; 14] {
    let wire_len = 2usize.saturating_add(payload_len) as u32;
    let chunk_count = (wire_len as usize).div_ceil(HTFW_NIBBLE_CHUNK) as u32;
    let mut meta = [0u8; 14];
    meta[0] = 0x11;
    meta[1] = 0x61;
    meta[2] = kind;
    meta[3] = 0x00;
    meta[4] = 0x00;
    meta[5] = 0x00;
    meta[6..10].copy_from_slice(&chunk_count.to_le_bytes());
    meta[10..14].copy_from_slice(&wire_len.to_le_bytes());
    meta
}

pub fn encode_ht_midi_frame(chan: u8, seq: u8, payload: &[u8]) -> Result<Vec<u8>, String> {
    if payload.len() > 120 {
        return Err(format!("HTFW payload {} exceeds 120 bytes", payload.len()));
    }
    let mut msg = Vec::with_capacity(4 + payload.len());
    msg.push(0);
    msg.push(chan);
    msg.push(seq);
    msg.push(payload.len() as u8);
    msg.extend_from_slice(payload);
    msg[0] = crc8(&msg);

    let mut syx = Vec::with_capacity(2 + msg.len() * 2);
    syx.push(0xF0);
    for b in msg {
        syx.push(b >> 4);
        syx.push(b & 0x0F);
    }
    syx.push(0xF7);
    Ok(syx)
}

/// Parses a `5868USB` `0x13`/`0x14` HTFW nibble-encoded ACK reply; returns `Some(ok)` if matched.
pub fn parse_ht_midi_ack(sysex: &[u8]) -> Option<bool> {
    if sysex.len() < 12 || sysex.first() != Some(&0xF0) || sysex.last() != Some(&0xF7) {
        return None;
    }
    if sysex[1] == 0x7F || !(sysex.len() - 2).is_multiple_of(2) {
        return None;
    }
    let nibs = &sysex[1..sysex.len() - 1];
    let mut raw = Vec::with_capacity(nibs.len() / 2);
    for pair in nibs.chunks_exact(2) {
        if pair[0] > 0x0F || pair[1] > 0x0F {
            return None;
        }
        raw.push((pair[0] << 4) | pair[1]);
    }
    if raw.len() < 5 {
        return None;
    }
    let rx_crc = raw[0];
    raw[0] = 0;
    if crc8(&raw) != rx_crc {
        return None;
    }
    if raw[1] == 0x13 || raw[1] == 0x14 {
        return Some(raw.get(4).copied().unwrap_or(1) == 0);
    }
    None
}

/// Valeton Mode 2 bootloader firmware-update commands (`0x84EF:0x0187`).
pub const CMD_MODE2_FW_HEAD: u32 = 0x00070; // sub = 0
pub const CMD_MODE2_FW_SPEC: u32 = 0x00020; // sub = 1
pub const CMD_MODE2_FW_BLOCK: u32 = 0x00030; // sub = 1
pub const CMD_MODE2_FW_CLOSE: u32 = 0x00040; // sub = 0
pub const CMD_MODE2_FW_VERIFY: u32 = 0x00050; // sub = 1
pub const CMD_MODE2_FW_FINISH: u32 = 0x00060; // sub = 0

/// Stock GP-150 bootloader SDRAM (`0x8000_0da4..0x8000_0dfe`) encodes Mode 2 replies as
/// `reply_sub = 0x08 | ((handler_err & 1) << 2) | (orig_sub & 3)`:
/// - `0x09` = ACK OK (`err = 0`) for `sub = 1` steps (`0x00020`, `0x00030`, `0x00050`)
/// - `0x08` = ACK OK (`err = 0`) for `sub = 0` steps (`0x00070`)
/// - `0x0D` / `0x0C` = ACK ERROR / NAK (`err = 1`)
/// - `0x03` = Data/status reply (`5868USB` `HTDevice::reciveACKData` `body[4] == 0`).
pub const MODE2_REPLY_SUB_ACK_OK: u8 = 0x09;
pub const MODE2_REPLY_SUB_ACK_OK_SUB0: u8 = 0x08;
pub const MODE2_REPLY_SUB_ACK_ERR: u8 = 0x0D;
pub const MODE2_REPLY_SUB_DATA_OK: u8 = 0x03;
pub const MODE2_REPLY_SUB_OK: u8 = MODE2_REPLY_SUB_ACK_OK;

/// Validates a Mode 2 bootloader/device reply for a firmware-update step (`0x00070`, `0x00020`,
/// `0x00030`, `0x00050`).
///
/// Accepts genuine stock bootloader `sub = 0x09` / `0x08` ACKs (`err = 0`) and `sub = 0x03`
/// data replies with `body[4] == 0`. Rejects missing replies when `require_packet` is set,
/// mismatched command IDs, `err = 1` NAKs (`0x0C` / `0x0D`), unknown `sub` codes, malformed
/// short bodies, and non-zero payload status bytes (`body[4] != 0`).
pub fn validate_mode2_step_reply(
    step: &str,
    expected_cmd: u32,
    reply: Option<&Packet>,
    require_packet: bool,
) -> Result<(), String> {
    let Some(pkt) = reply else {
        if require_packet {
            return Err(format!(
                "bootloader rejected step {step} (0x{expected_cmd:05x}), status no-reply"
            ));
        }
        return Ok(());
    };
    if pkt.cmd != expected_cmd {
        return Err(format!(
            "bootloader rejected step {step} (0x{expected_cmd:05x}), status unexpected-cmd=0x{:05x}",
            pkt.cmd
        ));
    }
    if (pkt.sub & 0x0C) == 0x0C {
        return Err(format!(
            "bootloader rejected step {step} (0x{expected_cmd:05x}), status 0x{:02X} (NAK)",
            pkt.sub
        ));
    }
    if pkt.sub == MODE2_REPLY_SUB_ACK_OK || pkt.sub == MODE2_REPLY_SUB_ACK_OK_SUB0 {
        if pkt.body.len() >= 5 {
            let status = pkt.body[4];
            if status != 0 {
                return Err(format!(
                    "bootloader rejected step {step} (0x{expected_cmd:05x}), status {status}"
                ));
            }
        }
        return Ok(());
    }
    if pkt.sub != MODE2_REPLY_SUB_DATA_OK {
        return Err(format!(
            "bootloader rejected step {step} (0x{expected_cmd:05x}), status {}",
            pkt.sub
        ));
    }
    if pkt.body.len() >= 5 {
        let status = pkt.body[4];
        if status != 0 {
            return Err(format!(
                "bootloader rejected step {step} (0x{expected_cmd:05x}), status {status}"
            ));
        }
    } else if !pkt.body.is_empty() {
        return Err(format!(
            "bootloader rejected step {step} (0x{expected_cmd:05x}), status short-body({}B)",
            pkt.body.len()
        ));
    }
    Ok(())
}
pub const MODE2_FW_BLOCK_SIZE: usize = 0x1000;

/// Builds the 68-byte Mode 2 `0x00070` (`sub=0`) firmware header payload from a parsed `HTFW` `.bin`.
pub fn build_mode2_fw_head(bin_bytes: &[u8]) -> Result<Vec<u8>, String> {
    if bin_bytes.len() < 56 {
        return Err(format!(
            "HTFW package shorter than 56-byte header ({} bytes)",
            bin_bytes.len()
        ));
    }
    let mut out = Vec::with_capacity(68);
    out.extend_from_slice(&[0x70, 0x00, 0x02, 0x00]);
    out.extend_from_slice(&bin_bytes[0..4]); // "HTFW"
    let f4 = u16::from_le_bytes([bin_bytes[4], bin_bytes[5]]) as u32;
    let f6 = u16::from_le_bytes([bin_bytes[6], bin_bytes[7]]) as u32;
    out.extend_from_slice(&f4.to_le_bytes());
    out.extend_from_slice(&f6.to_le_bytes());
    out.extend_from_slice(&bin_bytes[8..12]);
    out.extend_from_slice(&bin_bytes[12..28]); // 16-byte device name
    out.extend_from_slice(&bin_bytes[28..32]);
    for &b in &bin_bytes[32..36] {
        out.extend_from_slice(&(b as u16).to_le_bytes());
    }
    out.extend_from_slice(&bin_bytes[36..40]); // decompressed_size
    out.extend_from_slice(&bin_bytes[40..56]);
    Ok(out)
}

/// Builds the 28-byte Mode 2 `0x00020` (`sub=1`) region-spec payload (`spec_24B` after `[0x20, 0x00, 0x02, 0x00]`).
pub fn build_mode2_region_spec(
    kind: u16,
    crc16_expected: u16,
    pad: u16,
    load_addr: u32,
    data_len: u32,
) -> Vec<u8> {
    let block_size = MODE2_FW_BLOCK_SIZE as u32;
    let blocks = data_len.div_ceil(block_size);
    let mut out = Vec::with_capacity(28);
    out.extend_from_slice(&[0x20, 0x00, 0x02, 0x00]);
    out.extend_from_slice(&kind.to_le_bytes());
    // Preserves the raw 2-byte CRC field (`entry[0..2]`) encoded as `u16_le(from_le(entry[0..2]))`.
    out.extend_from_slice(&crc16_expected.to_be_bytes());
    out.extend_from_slice(&pad.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&load_addr.to_le_bytes());
    out.extend_from_slice(&data_len.to_le_bytes());
    out.extend_from_slice(&block_size.to_le_bytes());
    out.extend_from_slice(&blocks.to_le_bytes());
    out
}

/// Builds a Mode 2 `0x00030` (`sub=1`) 4 KiB flash-block payload.
pub fn build_mode2_fw_block(block_idx_1based: u16, chunk: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + chunk.len());
    out.extend_from_slice(&0x0030u16.to_le_bytes());
    out.extend_from_slice(&0x0002u16.to_le_bytes());
    out.extend_from_slice(&block_idx_1based.to_le_bytes());
    out.extend_from_slice(&(chunk.len() as u16).to_le_bytes());
    out.extend_from_slice(chunk);
    out
}

fn push_ext_len(out: &mut Vec<u8>, mut extra: usize) {
    while extra > 255 {
        out.push(0);
        extra -= 255;
    }
    out.push(extra as u8);
}

fn emit_literal_gap(out: &mut Vec<u8>, gap: &[u8], trail_idx: Option<usize>) {
    if gap.is_empty() {
        return;
    }
    if gap.len() <= 3 {
        if let Some(ti) = trail_idx {
            out[ti] |= gap.len() as u8;
            out.extend_from_slice(gap);
        } else {
            out.push((17 + gap.len()) as u8);
            out.extend_from_slice(gap);
        }
        return;
    }

    let lit_code = gap.len() - 3;
    if lit_code <= 15 {
        out.push(lit_code as u8);
    } else {
        out.push(0);
        push_ext_len(out, lit_code - 15);
    }
    out.extend_from_slice(gap);
}

/// Clean-room greedy LZO1X-1 compressor compatible with `lzo1x_decompress` and HTFW bootloaders.
pub fn lzo1x_compress(src: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(src.len() + src.len() / 16 + 16);
    if src.is_empty() {
        out.extend_from_slice(&[0x11, 0x00, 0x00]);
        return out;
    }
    if src.len() < 4 {
        out.push((17 + src.len()) as u8);
        out.extend_from_slice(src);
        out.extend_from_slice(&[0x11, 0x00, 0x00]);
        return out;
    }

    const HASH_BITS: usize = 14;
    let mut head = vec![-1i32; 1 << HASH_BITS];
    let hash4 = |s: &[u8]| -> usize {
        let v = u32::from_le_bytes([s[0], s[1], s[2], s[3]]);
        ((v.wrapping_mul(2_654_435_761)) >> (32 - HASH_BITS)) as usize
    };

    let mut ip = 0usize;
    let mut lit_start = 0usize;
    let mut trail_idx: Option<usize> = None;

    while ip + 4 <= src.len() {
        let h = hash4(&src[ip..ip + 4]);
        let cand = head[h];
        head[h] = ip as i32;

        if cand >= 0 {
            let mpos = cand as usize;
            let dist = ip - mpos;
            if dist > 0 && dist <= 0xBFFF && src[mpos..mpos + 4] == src[ip..ip + 4] {
                let mut mlen = 4usize;
                while ip + mlen < src.len() && src[mpos + mlen] == src[ip + mlen] {
                    mlen += 1;
                }

                emit_literal_gap(&mut out, &src[lit_start..ip], trail_idx);

                if dist <= 0x0800 && mlen <= 8 {
                    let d = dist - 1;
                    out.push((((mlen - 1) << 5) | ((d & 7) << 2)) as u8);
                    out.push((d >> 3) as u8);
                } else if dist <= 0x4000 {
                    let d = dist - 1;
                    let len_field = mlen - 2;
                    if len_field <= 31 {
                        out.push((32 | len_field) as u8);
                    } else {
                        out.push(32);
                        push_ext_len(&mut out, len_field - 31);
                    }
                    out.push(((d & 0x3F) << 2) as u8);
                    out.push((d >> 6) as u8);
                } else {
                    let d = dist - 0x4000;
                    let len_field = mlen - 2;
                    let hi_bit = ((d >> 14) & 1) << 3;
                    if len_field <= 7 {
                        out.push((16 | hi_bit | len_field) as u8);
                    } else {
                        out.push((16 | hi_bit) as u8);
                        push_ext_len(&mut out, len_field - 7);
                    }
                    out.push(((d & 0x3F) << 2) as u8);
                    out.push(((d >> 6) & 0xFF) as u8);
                }

                trail_idx = Some(out.len() - 2);
                let match_end = ip + mlen;
                ip += 1;
                while ip < match_end && ip + 4 <= src.len() {
                    head[hash4(&src[ip..ip + 4])] = ip as i32;
                    ip += 1;
                }
                ip = match_end;
                lit_start = ip;
                continue;
            }
        }
        ip += 1;
    }

    emit_literal_gap(&mut out, &src[lit_start..], trail_idx);
    out.extend_from_slice(&[0x11, 0x00, 0x00]);
    out
}
