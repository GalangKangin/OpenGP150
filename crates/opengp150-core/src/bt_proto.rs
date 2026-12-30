// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-Core — Clean-room JieLi (U12) Bluetooth Audio + BLE MIDI protocol over LPSPI1 Slave DMA.
//
// Reverse-engineered from stock GP-150 V1.1.1 (`0x5c04..0x5e78`, `0x1cde0..0x1d400`, `0x2adce..0x2b100`, `0x2d940..0x2dd20`):
// - Physical transport: 172-byte (`0xAC`) LPSPI1 Slave Mode 3 DMA frames:
//   `[wire_len: u16_le (1..=170)][wire: [u8; 170]]`.
// - On-wire Mode-1 DataXfer framing (`wire[0] == 0x7F`, `wire[1] = crc8(&wire[2..wire_len]) & 0x7F`):
//   * 14-bit 7-bit-safe integer encoding: `enc14(v) = [v & 0x7F, (v >> 7) & 0x7F]`, `dec14(lo, hi) = (lo & 0x7F) | ((hi & 0x7F) << 7)`.
//   * Control packets (`wire[2..4] == [0, 0]`, `wire[4] = ctrl_type`):
//     - `ctrl_type = 0` (8 B): Data Ack `[0x7F, crc, 0, 0, 0, 0, seq_id & 0x7F, 0]` (`0x1cad2`)
//     - `ctrl_type = 1` (8 B): Handshake Req `[0x7F, crc, 0, 0, 1, 0x03, 0, 0]` -> reply `ctrl_type = 2`
//     - `ctrl_type = 2` (8 B): Handshake Ack `[0x7F, crc, 0, 0, 2, 0x03, 0, 0]`
//     - `ctrl_type = 3` (16 B): Window / retransmit request
//     - `ctrl_type = 4` (16 B): Whole-message resend request on CRC error/timeout (`0x1d1c8`)
//   * Data packets (`dec14(wire[2], wire[3]) = total_msg_len > 0`):
//     - `dec14(wire[4], wire[5]) = offset`, `wire[6] = seq_id & 0x7F`, `wire[7] = frag_idx & 0x7F`, `wire[8..wire_len] = chunk` (up to 162 B).
//     - Reassembled message has 4-byte inner DataXfer header `[flags=0x01, crc8(body), body_len_lo, body_len_hi]` + `body`.
// - RMT channel multiplexer (`body = [rmt_flags, channel, cmd_lo, cmd_hi, payload..]`):
//   * `RMT_SYS = 1`: BT/BLE names (`0x0002`, `0x0008`), version query (`0x0004`), BT Audio switch (`0x0001`),
//     BLE switch (`0x0007`), BT Audio status (`0x0003`), BLE Server status (`0x0006`), BLE Client status (`0x000B`).
//   * `RMT_TRSMIT = 4` & `RMT_MIDI = 5`: `[len: u32_le][midi_or_sysex_bytes: len]`.

use crate::crc8;
use crate::dataxfer::{RMT_MIDI, RMT_SYS, RMT_TRSMIT};

pub const LPSPI1_DMA_FRAME_LEN: usize = 172;
pub const LPSPI1_WIRE_MAX: usize = 170;
pub const LPSPI1_CHUNK_MAX: usize = 162;
const BT_MSG_BUF_MAX: usize = 2048;

#[inline]
pub const fn enc14(v: usize) -> [u8; 2] {
    [(v & 0x7F) as u8, ((v >> 7) & 0x7F) as u8]
}

#[inline]
pub const fn dec14(lo: u8, hi: u8) -> usize {
    ((lo & 0x7F) as usize) | (((hi & 0x7F) as usize) << 7)
}

/// Builds an 8-byte Mode-1 DataXfer handshake control packet (`ctrl_type = 1` Req or `2` Ack).
pub fn build_handshake_wire(ctrl_type: u8, flags: u8) -> [u8; 8] {
    let mut w = [0x7F, 0, 0, 0, ctrl_type, flags & 0x7F, 0, 0];
    w[1] = crc8(&w[2..8]) & 0x7F;
    w
}

/// Builds an 8-byte Mode-1 DataXfer Data ACK packet (`ctrl_type = 0`, stock `0x1cad2`).
pub fn build_data_ack_wire(seq_id: u8) -> [u8; 8] {
    let mut w = [0x7F, 0, 0, 0, 0, 0, seq_id & 0x7F, 0];
    w[1] = crc8(&w[2..8]) & 0x7F;
    w
}

/// Builds a 16-byte Mode-1 DataXfer whole-message resend request (`ctrl_type = 4`, stock `0x1d1c8`).
pub fn build_resend_req_wire(seq_id: u8, total_msg_len: usize) -> [u8; 16] {
    let [t_lo, t_hi] = enc14(total_msg_len);
    let mut w = [
        0x7F,
        0,
        0,
        0,
        4,
        6,
        seq_id & 0x7F,
        0,
        0,
        0,
        0,
        0,
        t_lo,
        t_hi,
        0,
        0,
    ];
    w[1] = crc8(&w[2..16]) & 0x7F;
    w
}

/// Packs a raw wire packet (`1..=170` bytes) into a 172-byte LPSPI1 DMA frame `[len_lo, len_hi, wire..]`.
pub fn pack_spi_dma_frame(wire: &[u8], out: &mut [u8; LPSPI1_DMA_FRAME_LEN]) {
    out.fill(0);
    let n = wire.len().min(LPSPI1_WIRE_MAX);
    out[0..2].copy_from_slice(&(n as u16).to_le_bytes());
    out[2..2 + n].copy_from_slice(&wire[..n]);
}

/// Parsed short MIDI channel event from BLE MIDI (`PC` or `CC`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BleMidiShortEvent {
    ProgramChange(u8),
    ControlChange(u8, u8),
}

/// Strips BLE-MIDI RFC 7612 / MMA timestamp bytes (`0x80..0xFF` header/timestamp markers) and extracts
/// clean MIDI byte streams (`on_midi_byte`, preserving running status & interleaved real-time) plus complete
/// SysEx frames (`0xF0 .. 0xF7`, `on_sysex`).
pub struct BleMidiParser {
    sysex_buf: [u8; 1024],
    sysex_len: usize,
    in_sysex: bool,
    status: u8,
    need_data: u8,
    data0: u8,
    have_data0: bool,
}

impl Default for BleMidiParser {
    fn default() -> Self {
        Self::new()
    }
}

impl BleMidiParser {
    pub const fn new() -> Self {
        Self {
            sysex_buf: [0; 1024],
            sysex_len: 0,
            in_sysex: false,
            status: 0,
            need_data: 0,
            data0: 0,
            have_data0: false,
        }
    }

    #[inline]
    const fn expected_data_len(st: u8) -> u8 {
        match st & 0xF0 {
            0xC0 | 0xD0 => 1,
            0x80 | 0x90 | 0xA0 | 0xB0 | 0xE0 => 2,
            0xF0 => match st {
                0xF1 | 0xF3 => 1,
                0xF2 => 2,
                _ => 0,
            },
            _ => 0,
        }
    }

    /// Strips BLE-MIDI RFC 7612 / MMA timestamps and feeds clean raw MIDI bytes (`on_midi_byte`)
    /// plus complete SysEx frames (`0xF0..0xF7`, `on_sysex`).
    ///
    /// Supports single events, multiple events per BLE packet, MMA Running Status
    /// (`[Hdr, Ts, d0, d1]`), SysEx continuation across packets, and interleaved Real-Time (`0xF8..0xFF`).
    pub fn feed_bytes_raw<FByte, FSysex>(
        &mut self,
        bytes: &[u8],
        mut on_midi_byte: FByte,
        mut on_sysex: FSysex,
    ) where
        FByte: FnMut(u8),
        FSysex: FnMut(&[u8]),
    {
        if bytes.is_empty() {
            return;
        }
        // Standard MMA BLE-MIDI packets start with a 1-byte Header `10xxxxxx` (`0x80..0xBF`), followed by
        // either a Timestamp `1xxxxxxx` (normal packet) or SysEx continuation data `0xxxxxxx` (`in_sysex`).
        let is_ble_pkt = (bytes[0] & 0xC0) == 0x80
            && (self.in_sysex || (bytes.len() >= 2 && (bytes[1] & 0x80) != 0));
        if !is_ble_pkt {
            // Raw serial MIDI fallback (no MMA BLE header/timestamps).
            for &b in bytes {
                if b >= 0xF8 {
                    on_midi_byte(b);
                } else if b == 0xF0 {
                    self.in_sysex = true;
                    self.sysex_len = 1;
                    self.sysex_buf[0] = 0xF0;
                    self.status = 0;
                } else if self.in_sysex {
                    if b == 0xF7 {
                        if self.sysex_len < self.sysex_buf.len() {
                            self.sysex_buf[self.sysex_len] = 0xF7;
                            self.sysex_len += 1;
                            on_sysex(&self.sysex_buf[..self.sysex_len]);
                        }
                        self.in_sysex = false;
                        self.sysex_len = 0;
                    } else if (b & 0x80) == 0 {
                        if self.sysex_len < self.sysex_buf.len() {
                            self.sysex_buf[self.sysex_len] = b;
                            self.sysex_len += 1;
                        } else {
                            self.in_sysex = false;
                            self.sysex_len = 0;
                        }
                    } else {
                        self.in_sysex = false;
                        self.sysex_len = 0;
                        if b < 0xF0 {
                            self.status = b;
                            self.have_data0 = false;
                        }
                        on_midi_byte(b);
                    }
                } else {
                    if (b & 0x80) != 0 && b < 0xF0 {
                        self.status = b;
                        self.have_data0 = false;
                    }
                    on_midi_byte(b);
                }
            }
            return;
        }

        // Skip Header byte (byte 0).
        let mut i = 1usize;
        let mut expect_ts = !self.in_sysex;
        let mut after_ts = false;
        let mut need_data = 0u8;

        while i < bytes.len() {
            let b = bytes[i];
            i += 1;

            if b >= 0xF8 {
                on_midi_byte(b);
                if self.in_sysex {
                    continue;
                }
                expect_ts = need_data == 0;
                after_ts = false;
                continue;
            }

            if self.in_sysex {
                if (b & 0x80) == 0 {
                    if self.sysex_len < self.sysex_buf.len() {
                        self.sysex_buf[self.sysex_len] = b;
                        self.sysex_len += 1;
                    } else {
                        self.in_sysex = false;
                        self.sysex_len = 0;
                    }
                    continue;
                }
                // Status/Timestamp inside SysEx: timestamp before `0xF7` or Real-Time (`0xF8..0xFF`).
                if b == 0xF7 {
                    if self.sysex_len < self.sysex_buf.len() {
                        self.sysex_buf[self.sysex_len] = 0xF7;
                        self.sysex_len += 1;
                        on_sysex(&self.sysex_buf[..self.sysex_len]);
                    }
                    self.in_sysex = false;
                    self.sysex_len = 0;
                    expect_ts = true;
                    after_ts = false;
                    need_data = 0;
                    continue;
                }
                // Skip timestamp byte `b`, inspect next byte if it's `0xF7` or Real-Time (`>= 0xF8`).
                continue;
            }

            if expect_ts {
                if (b & 0x80) != 0 {
                    expect_ts = false;
                    after_ts = true;
                    continue;
                }
                // Running status payload continuation without repeating timestamp.
                expect_ts = false;
            }

            if after_ts {
                after_ts = false;
                if b == 0xF0 {
                    self.in_sysex = true;
                    self.sysex_len = 1;
                    self.sysex_buf[0] = 0xF0;
                    self.status = 0;
                    self.have_data0 = false;
                    need_data = 0;
                    continue;
                }
                if (b & 0x80) != 0 {
                    if b < 0xF0 {
                        self.status = b;
                        self.have_data0 = false;
                    } else {
                        self.status = 0;
                    }
                    need_data = Self::expected_data_len(b);
                    on_midi_byte(b);
                    expect_ts = need_data == 0;
                    continue;
                }
                // Running Status after timestamp: `[Hdr, Ts, d0, d1]`: emit data byte(s) against `self.status`.
                if self.status >= 0x80 && self.status < 0xF0 {
                    need_data = Self::expected_data_len(self.status).saturating_sub(1);
                    on_midi_byte(b);
                    expect_ts = need_data == 0;
                }
                continue;
            }

            if (b & 0x80) == 0 {
                on_midi_byte(b);
                if need_data > 0 {
                    need_data -= 1;
                }
                if need_data == 0 {
                    expect_ts = true;
                }
            } else {
                // Unexpected timestamp before expected data count finished -> re-sync to next timestamp.
                after_ts = true;
                need_data = 0;
            }
        }
        self.need_data = need_data;
    }

    pub fn feed_bytes<FShort, FSysex>(
        &mut self,
        bytes: &[u8],
        mut on_short: FShort,
        on_sysex: FSysex,
    ) where
        FShort: FnMut(BleMidiShortEvent),
        FSysex: FnMut(&[u8]),
    {
        let mut cur_status = self.status & 0xF0;
        let mut have_d0 = self.have_data0;
        let mut d0 = self.data0;
        self.feed_bytes_raw(
            bytes,
            |b| {
                if (b & 0x80) != 0 {
                    if b < 0xF0 {
                        cur_status = b & 0xF0;
                        have_d0 = false;
                    }
                    return;
                }
                match cur_status {
                    0xC0 => on_short(BleMidiShortEvent::ProgramChange(b & 0x7F)),
                    0xB0 => {
                        if !have_d0 {
                            d0 = b & 0x7F;
                            have_d0 = true;
                        } else {
                            have_d0 = false;
                            on_short(BleMidiShortEvent::ControlChange(d0, b & 0x7F));
                        }
                    }
                    _ => have_d0 = false,
                }
            },
            on_sysex,
        );
        if cur_status != 0 && (self.status & 0xF0) != cur_status {
            self.status = cur_status;
        }
        self.have_data0 = have_d0;
        self.data0 = d0;
    }
}

/// Clean-room no_std LZO1X-1 decompressor into a fixed caller buffer.
/// Returns the decompressed byte count on success, or `None` on malformed/overflow input.
pub fn lzo1x_decompress_slice(src: &[u8], dst: &mut [u8]) -> Option<usize> {
    if src.is_empty() {
        return None;
    }
    let mut ip = 0usize;
    let mut op = 0usize;

    let read_u8 = |ip: &mut usize| -> Option<usize> {
        let b = *src.get(*ip)?;
        *ip += 1;
        Some(b as usize)
    };

    let read_ext_len = |ip: &mut usize, mut len: usize| -> Option<usize> {
        loop {
            let b = *src.get(*ip)?;
            *ip += 1;
            if b == 0 {
                len = len.checked_add(255)?;
            } else {
                return len.checked_add(b as usize);
            }
        }
    };

    let copy_match = |dst: &mut [u8], op: &mut usize, dist: usize, len: usize| -> Option<()> {
        if dist == 0 || dist > *op || *op + len > dst.len() {
            return None;
        }
        for _ in 0..len {
            let b = dst[*op - dist];
            dst[*op] = b;
            *op += 1;
        }
        Some(())
    };

    let copy_lit = |dst: &mut [u8], op: &mut usize, ip: &mut usize, count: usize| -> Option<()> {
        if *ip + count > src.len() || *op + count > dst.len() {
            return None;
        }
        dst[*op..*op + count].copy_from_slice(&src[*ip..*ip + count]);
        *ip += count;
        *op += count;
        Some(())
    };

    let mut t = src[ip] as usize;
    let mut gt_first = false;

    if t > 17 {
        ip += 1;
        t -= 17;
        copy_lit(dst, &mut op, &mut ip, t)?;
        if t < 4 {
            t = read_u8(&mut ip)?;
            gt_first = true;
        } else {
            t = read_u8(&mut ip)?;
            if t < 16 {
                let b1 = read_u8(&mut ip)?;
                let d = 1 + 0x0800 + (t >> 2) + (b1 << 2);
                copy_match(dst, &mut op, d, 3)?;
                let trail = (src.get(ip.checked_sub(2)?)? & 3) as usize;
                if trail > 0 {
                    copy_lit(dst, &mut op, &mut ip, trail)?;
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
            let lit = if t == 0 { read_ext_len(&mut ip, 15)? } else { t };
            copy_lit(dst, &mut op, &mut ip, lit + 3)?;

            t = read_u8(&mut ip)?;
            if t < 16 {
                let b1 = read_u8(&mut ip)?;
                let d = 1 + 0x0800 + (t >> 2) + (b1 << 2);
                copy_match(dst, &mut op, d, 3)?;
                let trail = (src.get(ip.checked_sub(2)?)? & 3) as usize;
                if trail == 0 {
                    continue;
                }
                copy_lit(dst, &mut op, &mut ip, trail)?;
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
                    len = read_ext_len(&mut ip, 31)?;
                }
                let lo = read_u8(&mut ip)?;
                let hi = read_u8(&mut ip)?;
                let dist = 1 + (lo >> 2) + (hi << 6);
                (len + 2, dist)
            } else if t >= 16 {
                let off_hi = (t & 8) << 11;
                let mut len = t & 7;
                if len == 0 {
                    len = read_ext_len(&mut ip, 7)?;
                }
                let lo = read_u8(&mut ip)?;
                let hi = read_u8(&mut ip)?;
                let dist = off_hi + (lo >> 2) + (hi << 6);
                if dist == 0 {
                    return Some(op);
                }
                (len + 2, dist + 0x4000)
            } else {
                let dist = 1 + (t >> 2) + (read_u8(&mut ip)? << 2);
                (2, dist)
            };

            copy_match(dst, &mut op, m_pos, m_len)?;
            let trail = (src.get(ip.checked_sub(2)?)? & 3) as usize;
            if trail == 0 {
                break;
            }
            copy_lit(dst, &mut op, &mut ip, trail)?;
            t = read_u8(&mut ip)?;
        }
    }
}

/// Complete JieLi (`U12`) Bluetooth Audio + BLE MIDI link state machine.
pub struct BtLinkState {
    pub link_up: bool,
    pub bt_enabled: bool,
    pub bt_audio_connected: bool,
    pub ble_connected: bool,
    pub bt_audio_status: u8,
    pub ble_status: u8,
    pub ble_client_status: u8,
    pub trrs_mic_active: bool,
    pub last_rx_cmd: u16,
    pub bt_fw_ver: [u8; 4],
    pub rx_frames: u32,
    pub tx_frames: u32,
    pub rx_rmt_packets: u32,
    pub tx_rmt_packets: u32,
    pub rx_data_acks: u16,
    pub rx_resends: u16,
    pub rx_crc_err: u16,
    pub last_rx_wire: [u8; 8],
    pub last_rx_rmt: [u8; 8],

    init_step: u8,
    last_init_ms: u32,
    last_poll_status_ms: u32,
    sync_retry_cnt: u8,
    active_midi_channel: u8,
    active_midi_cmd: u16,
    tx_seq_id: u8,

    // Priority control / ACK wire queue (up to 4 small <=16B control frames)
    ctrl_queue: [[u8; 16]; 4],
    ctrl_lens: [u8; 4],
    ctrl_head: usize,
    ctrl_tail: usize,
    ctrl_count: usize,

    // Outgoing RMT message fragmentation buffer (one message at a time, up to 2048 B)
    tx_msg_buf: [u8; BT_MSG_BUF_MAX],
    tx_msg_len: usize,
    tx_msg_offset: usize,
    tx_msg_frag_idx: u8,
    tx_msg_seq: u8,
    tx_waiting_ack: bool,
    tx_sent_ms: u32,
    tx_retries: u8,

    // Small RMT command queue (up to 8 RMT commands waiting to be wrapped into `tx_msg_buf`)
    rmt_cmd_q: [([u8; 40], u8); 8],
    rmt_q_head: usize,
    rmt_q_tail: usize,
    rmt_q_count: usize,

    // Outgoing BLE MIDI / SysEx FIFO (up to 32 packets waiting on previous Data Ack)
    ble_tx_q: [([u8; 276], u16); 32],
    ble_tx_head: usize,
    ble_tx_tail: usize,
    ble_tx_count: usize,

    // Incoming DataXfer reassembly & optional LZO1X decompression buffer (kept in .ocram_bss, not on DTCM stack)
    rx_msg_buf: [u8; BT_MSG_BUF_MAX],
    rx_decomp_buf: [u8; BT_MSG_BUF_MAX],
    rx_msg_expected: usize,
    rx_msg_received: usize,
    rx_msg_seq: u8,

    pub ble_midi: BleMidiParser,
}

impl Default for BtLinkState {
    fn default() -> Self {
        Self::new()
    }
}

impl BtLinkState {
    pub const fn new() -> Self {
        Self {
            link_up: false,
            bt_enabled: false,
            bt_audio_connected: false,
            ble_connected: false,
            bt_audio_status: 0,
            ble_status: 0,
            ble_client_status: 0,
            trrs_mic_active: false,
            last_rx_cmd: 0,
            bt_fw_ver: [0; 4],
            rx_frames: 0,
            tx_frames: 0,
            rx_rmt_packets: 0,
            tx_rmt_packets: 0,
            rx_data_acks: 0,
            rx_resends: 0,
            rx_crc_err: 0,
            last_rx_wire: [0; 8],
            last_rx_rmt: [0; 8],

            init_step: 0,
            last_init_ms: 0,
            last_poll_status_ms: 0,
            sync_retry_cnt: 0,
            active_midi_channel: RMT_TRSMIT,
            active_midi_cmd: 2,
            tx_seq_id: 1,

            ctrl_queue: [[0; 16]; 4],
            ctrl_lens: [0; 4],
            ctrl_head: 0,
            ctrl_tail: 0,
            ctrl_count: 0,

            tx_msg_buf: [0; BT_MSG_BUF_MAX],
            tx_msg_len: 0,
            tx_msg_offset: 0,
            tx_msg_frag_idx: 1,
            tx_msg_seq: 0,
            tx_waiting_ack: false,
            tx_sent_ms: 0,
            tx_retries: 0,

            rmt_cmd_q: [([0; 40], 0); 8],
            rmt_q_head: 0,
            rmt_q_tail: 0,
            rmt_q_count: 0,

            ble_tx_q: [([0; 276], 0); 32],
            ble_tx_head: 0,
            ble_tx_tail: 0,
            ble_tx_count: 0,

            rx_msg_buf: [0; BT_MSG_BUF_MAX],
            rx_decomp_buf: [0; BT_MSG_BUF_MAX],
            rx_msg_expected: 0,
            rx_msg_received: 0,
            rx_msg_seq: 0,

            ble_midi: BleMidiParser::new(),
        }
    }

    /// Initializes non-zero defaults after zero-initialized static placement (`.ocram_bss`).
    pub fn init_defaults(&mut self) {
        self.bt_enabled = false;
        self.sync_retry_cnt = 0;
        self.active_midi_channel = RMT_TRSMIT;
        self.active_midi_cmd = 2;
        self.tx_seq_id = 1;
        self.tx_msg_frag_idx = 1;
        self.ble_tx_head = 0;
        self.ble_tx_tail = 0;
        self.ble_tx_count = 0;
    }

    fn queue_ctrl_wire(&mut self, wire: &[u8]) {
        if self.ctrl_count >= 4 || wire.len() > 16 {
            return;
        }
        self.ctrl_queue[self.ctrl_tail][..wire.len()].copy_from_slice(wire);
        self.ctrl_lens[self.ctrl_tail] = wire.len() as u8;
        self.ctrl_tail = (self.ctrl_tail + 1) & 3;
        self.ctrl_count += 1;
    }

    fn pop_ctrl_wire(&mut self, out: &mut [u8; 16]) -> Option<usize> {
        if self.ctrl_count == 0 {
            return None;
        }
        let n = self.ctrl_lens[self.ctrl_head] as usize;
        out[..n].copy_from_slice(&self.ctrl_queue[self.ctrl_head][..n]);
        self.ctrl_head = (self.ctrl_head + 1) & 3;
        self.ctrl_count -= 1;
        Some(n)
    }

    fn queue_small_rmt(&mut self, rmt_flags: u8, channel: u8, cmd: u16, payload: &[u8]) {
        if self.rmt_q_count >= 8 || 4 + payload.len() > 40 {
            return;
        }
        let mut buf = [0u8; 40];
        buf[0] = rmt_flags;
        buf[1] = channel;
        buf[2..4].copy_from_slice(&cmd.to_le_bytes());
        buf[4..4 + payload.len()].copy_from_slice(payload);
        let len = (4 + payload.len()) as u8;
        self.rmt_cmd_q[self.rmt_q_tail] = (buf, len);
        self.rmt_q_tail = (self.rmt_q_tail + 1) & 7;
        self.rmt_q_count += 1;
    }

    /// Stock `RMT_SYS` 6-byte control packet (`[0x01, 0x01, cmd_lo, cmd_hi, val, 0x00]`,
    /// used by `0x0000`, `0x0001`, `0x0007`, and `0x001D`).
    fn queue_sys_u8_padded(&mut self, cmd: u16, val: u8) {
        self.queue_small_rmt(0x01, RMT_SYS, cmd, &[val, 0x00]);
    }

    /// Stock `RMT_SYS` 8-byte version query (`[0x03, 0x01, 0x04, 0x00, 0, 0, 0, 0]`, `0x2dc1e`).
    fn queue_sys_ver_query(&mut self) {
        self.queue_small_rmt(0x03, RMT_SYS, 0x0004, &[0, 0, 0, 0]);
    }

    /// Stock `RMT_SYS` 36-byte BT Audio (`0x0002`) / BLE (`0x0008`) device name announcement (`0x2dc86`/`0x2db38`).
    fn queue_sys_name_36(&mut self, cmd: u16, name: &[u8]) {
        let mut payload = [0u8; 32];
        let n = name.len().min(31);
        payload[..n].copy_from_slice(&name[..n]);
        self.queue_small_rmt(0x01, RMT_SYS, cmd, &payload);
    }

    fn start_tx_rmt_body(&mut self, body: &[u8]) -> bool {
        if self.tx_msg_len > 0 || 4 + body.len() > BT_MSG_BUF_MAX {
            return false;
        }
        let blen = body.len() as u16;
        self.tx_msg_buf[0] = 0x01; // inner CRC present
        self.tx_msg_buf[1] = crc8(body);
        self.tx_msg_buf[2..4].copy_from_slice(&blen.to_le_bytes());
        self.tx_msg_buf[4..4 + body.len()].copy_from_slice(body);
        self.tx_msg_len = 4 + body.len();
        self.tx_msg_offset = 0;
        self.tx_msg_frag_idx = 1;
        if self.tx_seq_id == 0 {
            self.tx_seq_id = 1;
        }
        self.tx_msg_seq = self.tx_seq_id & 0x7F;
        self.tx_seq_id = (self.tx_seq_id.wrapping_add(1)) & 0x7F;
        if self.tx_seq_id == 0 {
            self.tx_seq_id = 1;
        }
        self.tx_waiting_ack = false;
        self.tx_retries = 0;
        self.tx_rmt_packets = self.tx_rmt_packets.wrapping_add(1);
        true
    }

    /// Updates TRRS headset mic / BT audio route (`RMT_SYS 0x001D`) when state changes.
    pub fn set_trrs_mic_active(&mut self, active: bool) {
        if self.trrs_mic_active != active {
            self.trrs_mic_active = active;
            if self.link_up {
                self.queue_sys_u8_padded(0x001D, u8::from(active));
            }
        }
    }

    /// Toggles or sets Bluetooth Audio + BLE radio enable (`RMT_SYS` commands `0x0001` & `0x0007`).
    pub fn set_bt_enabled(&mut self, enabled: bool) {
        self.bt_enabled = enabled;
        self.sync_retry_cnt = 0;
        let v = u8::from(enabled);
        self.queue_sys_u8_padded(0x0001, v);
        self.queue_sys_u8_padded(0x0007, v);
        if !enabled {
            self.bt_audio_status = 0;
            self.ble_status = 0;
            self.bt_audio_connected = false;
            self.ble_connected = false;
        }
    }

    /// Queues an outgoing BLE MIDI / SysEx packet (`RMT_TRSMIT = 4` `cmd=2` or `RMT_MIDI = 5`).
    pub fn queue_ble_midi_tx(&mut self, midi_bytes: &[u8]) -> bool {
        if midi_bytes.is_empty() || midi_bytes.len() > 276 || 8 + midi_bytes.len() + 3 > BT_MSG_BUF_MAX - 4 {
            return false;
        }
        if self.tx_msg_len == 0 && self.rmt_q_count == 0 && self.ble_tx_count == 0 {
            return self.load_ble_midi_tx_now(midi_bytes);
        }
        if self.ble_tx_count >= 32 {
            return false;
        }
        let dst = &mut self.ble_tx_q[self.ble_tx_tail];
        dst.0[..midi_bytes.len()].copy_from_slice(midi_bytes);
        dst.1 = midi_bytes.len() as u16;
        self.ble_tx_tail = (self.ble_tx_tail + 1) & 31;
        self.ble_tx_count += 1;
        true
    }

    fn load_ble_midi_tx_now(&mut self, midi_bytes: &[u8]) -> bool {
        if midi_bytes.is_empty() || 8 + midi_bytes.len() + 3 > BT_MSG_BUF_MAX - 4 {
            return false;
        }
        if self.tx_msg_len > 0 {
            return false;
        }
        let payload_len = if self.active_midi_channel == RMT_MIDI {
            if midi_bytes.first() == Some(&0xF0) {
                let tail_f7 = usize::from(midi_bytes.last() == Some(&0xF7));
                let body_bytes = &midi_bytes[1..midi_bytes.len().saturating_sub(tail_f7)];
                // RFC 7612 BLE-MIDI packet: [0x80 hdr, 0x80 ts, 0xF0, body..., 0x80 ts, 0xF7]
                self.tx_msg_buf[12] = 0x80;
                self.tx_msg_buf[13] = 0x80;
                self.tx_msg_buf[14] = 0xF0;
                self.tx_msg_buf[15..15 + body_bytes.len()].copy_from_slice(body_bytes);
                let end = 15 + body_bytes.len();
                self.tx_msg_buf[end] = 0x80;
                self.tx_msg_buf[end + 1] = 0xF7;
                5 + body_bytes.len()
            } else {
                // RFC 7612 short MIDI packet: [0x80 hdr, 0x80 ts, status, d1?, d2?]
                self.tx_msg_buf[12] = 0x80;
                self.tx_msg_buf[13] = 0x80;
                self.tx_msg_buf[14..14 + midi_bytes.len()].copy_from_slice(midi_bytes);
                2 + midi_bytes.len()
            }
        } else {
            self.tx_msg_buf[12..12 + midi_bytes.len()].copy_from_slice(midi_bytes);
            midi_bytes.len()
        };

        let total_body = 8 + payload_len;
        let blen = total_body as u16;
        self.tx_msg_buf[0] = 0x01;
        self.tx_msg_buf[2..4].copy_from_slice(&blen.to_le_bytes());
        self.tx_msg_buf[4] = 0x00; // streaming data matching `0x80001168`
        self.tx_msg_buf[5] = self.active_midi_channel;
        self.tx_msg_buf[6..8].copy_from_slice(&self.active_midi_cmd.to_le_bytes());
        self.tx_msg_buf[8..12].copy_from_slice(&(payload_len as u32).to_le_bytes());
        self.tx_msg_buf[1] = crc8(&self.tx_msg_buf[4..4 + total_body]);
        self.tx_msg_len = 4 + total_body;
        self.tx_msg_offset = 0;
        self.tx_msg_frag_idx = 1;
        if self.tx_seq_id == 0 {
            self.tx_seq_id = 1;
        }
        self.tx_msg_seq = self.tx_seq_id & 0x7F;
        self.tx_seq_id = (self.tx_seq_id.wrapping_add(1)) & 0x7F;
        if self.tx_seq_id == 0 {
            self.tx_seq_id = 1;
        }
        self.tx_waiting_ack = false;
        self.tx_retries = 0;
        self.tx_rmt_packets = self.tx_rmt_packets.wrapping_add(1);
        true
    }

    /// Periodic 10 ms housekeeping: drives the boot handshake and stock V1.1.1 `RMT_SYS` bringup.
    pub fn tick_10ms(&mut self, now_ms: u32) {
        if self.tx_waiting_ack && now_ms.wrapping_sub(self.tx_sent_ms) >= 350 {
            if self.tx_retries < 2 {
                self.tx_retries += 1;
                self.tx_msg_offset = 0;
                self.tx_msg_frag_idx = 1;
                self.tx_waiting_ack = false;
            } else {
                // Drop after 2 retries so TX queue never stalls if JieLi doesn't send ctrl=4 ACK.
                self.tx_msg_len = 0;
                self.tx_waiting_ack = false;
            }
        }

        if !self.link_up {
            let interval = if self.tx_frames == 0 { 150 } else { 500 };
            if now_ms.wrapping_sub(self.last_init_ms) >= interval && self.ctrl_count == 0 {
                self.last_init_ms = now_ms;
                let hs = build_handshake_wire(1, 0x03);
                self.queue_ctrl_wire(&hs);
            }
            return;
        }

        // Exact stock V1.1.1 normal boot sequence (6 steps, 30 ms apart, no 0x0000 reset on boot):
        // 0: 0x001D (TRRS mic), 1: 0x0004 (FW ver), 2: 0x0002 (BT name), 3: 0x0008 (BLE name),
        // 4: 0x0001 (BT Audio), 5: 0x0007 (BLE GATT / MIDI)
        if self.init_step < 6
            && now_ms.wrapping_sub(self.last_init_ms) >= 30
            && self.rmt_q_count < 4
        {
            self.last_init_ms = now_ms;
            match self.init_step {
                0 => {
                    self.queue_sys_u8_padded(0x001D, u8::from(self.trrs_mic_active));
                    self.init_step = 1;
                }
                1 => {
                    self.queue_sys_ver_query();
                    self.init_step = 2;
                }
                2 => {
                    self.queue_sys_name_36(0x0002, b"GP-150 Audio");
                    self.init_step = 3;
                }
                3 => {
                    self.queue_sys_name_36(0x0008, b"GP-150 BLE");
                    self.init_step = 4;
                }
                4 => {
                    self.queue_sys_u8_padded(0x0001, u8::from(self.bt_enabled));
                    self.init_step = 5;
                }
                5 => {
                    self.queue_sys_u8_padded(0x0007, u8::from(self.bt_enabled));
                    self.last_poll_status_ms = now_ms;
                    self.init_step = 6;
                }
                _ => {}
            }
            return;
        }

        // Steady-state status synchronization with backoff (`0x2a0e8..0x2a124`), capped at 5 attempts so
        // non-changing JieLi statuses cannot trigger infinite SPI retry spam.
        if self.init_step >= 6 && self.rmt_q_count == 0 && self.tx_msg_len == 0 {
            let need_aud_sync = if self.bt_enabled {
                self.bt_audio_status == 0
            } else {
                self.bt_audio_status != 0
            };
            let need_ble_sync = if self.bt_enabled {
                self.ble_status == 0
            } else {
                self.ble_status != 0
            };
            if !need_aud_sync && !need_ble_sync {
                self.sync_retry_cnt = 0;
            } else if self.sync_retry_cnt < 5 {
                let interval = 500u32 << self.sync_retry_cnt.min(3);
                if now_ms.wrapping_sub(self.last_poll_status_ms) >= interval {
                    self.last_poll_status_ms = now_ms;
                    self.sync_retry_cnt = self.sync_retry_cnt.saturating_add(1);
                    let v = u8::from(self.bt_enabled);
                    if need_aud_sync {
                        self.queue_sys_u8_padded(0x0001, v);
                    }
                    if need_ble_sync {
                        self.queue_sys_u8_padded(0x0007, v);
                    }
                }
            }
        }
    }

    /// Returns `true` if there is a control or data frame ready to transmit over `LPSPI1`.
    pub fn has_pending_tx(&self) -> bool {
        self.ctrl_count > 0
            || (self.tx_msg_len > 0 && !self.tx_waiting_ack)
            || (self.tx_msg_len == 0 && (self.rmt_q_count > 0 || self.ble_tx_count > 0))
    }

    /// Returns `true` when BT is intentionally OFF, boot init finished, and nothing is queued.
    pub fn is_idle_off(&self) -> bool {
        !self.bt_enabled && self.init_step >= 6 && !self.has_pending_tx()
    }

    /// Formats the next 172-byte LPSPI1 DMA frame `[len_lo, len_hi, wire..]` into `out_dma`.
    pub fn poll_next_tx_frame(
        &mut self,
        now_ms: u32,
        out_dma: &mut [u8; LPSPI1_DMA_FRAME_LEN],
    ) -> bool {
        let mut ctrl = [0u8; 16];
        if let Some(n) = self.pop_ctrl_wire(&mut ctrl) {
            pack_spi_dma_frame(&ctrl[..n], out_dma);
            self.tx_frames = self.tx_frames.wrapping_add(1);
            return true;
        }

        if self.tx_msg_len == 0 && self.rmt_q_count > 0 {
            let (buf, len) = self.rmt_cmd_q[self.rmt_q_head];
            self.rmt_q_head = (self.rmt_q_head + 1) & 7;
            self.rmt_q_count -= 1;
            let _ = self.start_tx_rmt_body(&buf[..len as usize]);
        } else if self.tx_msg_len == 0 && self.ble_tx_count > 0 {
            let (buf, len) = self.ble_tx_q[self.ble_tx_head];
            self.ble_tx_head = (self.ble_tx_head + 1) & 31;
            self.ble_tx_count -= 1;
            let n = (len as usize).min(buf.len());
            let _ = self.load_ble_midi_tx_now(&buf[..n]);
        }

        if self.tx_msg_len > 0 && !self.tx_waiting_ack {
            let rem = self.tx_msg_len.saturating_sub(self.tx_msg_offset);
            if rem == 0 {
                self.tx_msg_len = 0;
                return false;
            }
            let chunk_len = rem.min(LPSPI1_CHUNK_MAX);
            let [tot_lo, tot_hi] = enc14(self.tx_msg_len);
            let [off_lo, off_hi] = enc14(self.tx_msg_offset);
            let mut wire = [0u8; LPSPI1_WIRE_MAX];
            wire[0] = 0x7F;
            wire[2] = tot_lo;
            wire[3] = tot_hi;
            wire[4] = off_lo;
            wire[5] = off_hi;
            wire[6] = self.tx_msg_seq & 0x7F;
            wire[7] = self.tx_msg_frag_idx & 0x7F;
            wire[8..8 + chunk_len]
                .copy_from_slice(&self.tx_msg_buf[self.tx_msg_offset..self.tx_msg_offset + chunk_len]);
            let wire_len = 8 + chunk_len;
            wire[1] = crc8(&wire[2..wire_len]) & 0x7F;
            pack_spi_dma_frame(&wire[..wire_len], out_dma);

            self.tx_msg_offset += chunk_len;
            let next_frag = self.tx_msg_frag_idx.wrapping_add(1) & 0x7F;
            self.tx_msg_frag_idx = if next_frag == 0 { 1 } else { next_frag };
            self.tx_sent_ms = now_ms;
            if self.tx_msg_offset >= self.tx_msg_len {
                self.tx_waiting_ack = true;
            }
            self.tx_frames = self.tx_frames.wrapping_add(1);
            return true;
        }

        false
    }

    /// Processes a received 172-byte LPSPI1 DMA frame `[len_lo, len_hi, wire..]`, emitting raw
    /// timestamp-stripped BLE-MIDI stream bytes (`on_midi_byte`) and complete SysEx frames (`on_sysex`).
    pub fn on_rx_dma_frame_raw<FByte, FSysex>(
        &mut self,
        dma_frame: &[u8; LPSPI1_DMA_FRAME_LEN],
        on_midi_byte: FByte,
        on_sysex: FSysex,
    ) -> bool
    where
        FByte: FnMut(u8),
        FSysex: FnMut(&[u8]),
    {
        let wire_len = u16::from_le_bytes([dma_frame[0], dma_frame[1]]) as usize;
        if !(8..=LPSPI1_WIRE_MAX).contains(&wire_len) {
            return false;
        }
        self.on_rx_wire_inner(&dma_frame[2..2 + wire_len], on_midi_byte, on_sysex)
    }

    /// Processes a received 172-byte LPSPI1 DMA frame `[len_lo, len_hi, wire..]`.
    pub fn on_rx_dma_frame<FShort, FSysex>(
        &mut self,
        dma_frame: &[u8; LPSPI1_DMA_FRAME_LEN],
        on_short: FShort,
        on_sysex: FSysex,
    ) -> bool
    where
        FShort: FnMut(BleMidiShortEvent),
        FSysex: FnMut(&[u8]),
    {
        let wire_len = u16::from_le_bytes([dma_frame[0], dma_frame[1]]) as usize;
        if !(8..=LPSPI1_WIRE_MAX).contains(&wire_len) {
            return false;
        }
        self.on_rx_wire(&dma_frame[2..2 + wire_len], on_short, on_sysex)
    }

    /// Processes a raw Mode-1 DataXfer wire slice (`wire[0] == 0x7F`).
    pub fn on_rx_wire<FShort, FSysex>(
        &mut self,
        wire: &[u8],
        mut on_short: FShort,
        on_sysex: FSysex,
    ) -> bool
    where
        FShort: FnMut(BleMidiShortEvent),
        FSysex: FnMut(&[u8]),
    {
        let mut st = 0u8;
        let mut have_d0 = false;
        let mut d0 = 0u8;
        self.on_rx_wire_inner(
            wire,
            |b| {
                if (b & 0x80) != 0 {
                    if b < 0xF0 {
                        st = b & 0xF0;
                        have_d0 = false;
                    }
                    return;
                }
                match st {
                    0xC0 => on_short(BleMidiShortEvent::ProgramChange(b & 0x7F)),
                    0xB0 => {
                        if !have_d0 {
                            d0 = b & 0x7F;
                            have_d0 = true;
                        } else {
                            have_d0 = false;
                            on_short(BleMidiShortEvent::ControlChange(d0, b & 0x7F));
                        }
                    }
                    _ => have_d0 = false,
                }
            },
            on_sysex,
        )
    }

    fn on_rx_wire_inner<FByte, FSysex>(
        &mut self,
        wire: &[u8],
        on_midi_byte: FByte,
        on_sysex: FSysex,
    ) -> bool
    where
        FByte: FnMut(u8),
        FSysex: FnMut(&[u8]),
    {
        if wire.len() < 8 || wire[0] != 0x7F {
            return false;
        }
        let expected_crc = crc8(&wire[2..]) & 0x7F;
        if wire[1] != expected_crc {
            self.rx_crc_err = self.rx_crc_err.saturating_add(1);
            return false;
        }
        self.rx_frames = self.rx_frames.wrapping_add(1);
        let copy_n = wire.len().min(8);
        self.last_rx_wire = [0; 8];
        self.last_rx_wire[..copy_n].copy_from_slice(&wire[..copy_n]);
        let total_len = dec14(wire[2], wire[3]);

        // Control frame (`total_len == 0`)
        if total_len == 0 {
            let ctrl_type = wire[4];
            match ctrl_type {
                0 => {
                    // Data Ack (`0x1d3aa`)
                    self.rx_data_acks = self.rx_data_acks.saturating_add(1);
                    self.tx_msg_len = 0;
                    self.tx_waiting_ack = false;
                    if !self.link_up {
                        self.link_up = true;
                        self.init_step = 0;
                    }
                }
                1 => {
                    // Handshake Req -> reply with Handshake Ack (`ctrl_type = 2`, stock `0x1cf48`)
                    let ack = build_handshake_wire(2, wire[5] & 0x03);
                    self.queue_ctrl_wire(&ack);
                    if !self.link_up {
                        self.link_up = true;
                        self.init_step = 0;
                    }
                }
                2 => {
                    // Handshake Ack
                    if !self.link_up {
                        self.link_up = true;
                        self.init_step = 0;
                    }
                }
                3 | 4 => {
                    // Window Nack / Resend Whole Message (`0x1d414` / `0x1d4a4`)
                    self.rx_resends = self.rx_resends.saturating_add(1);
                    if self.tx_msg_len > 0 {
                        self.tx_msg_offset = 0;
                        self.tx_msg_frag_idx = 1;
                        self.tx_waiting_ack = false;
                    }
                }
                _ => {}
            }
            return true;
        }

        if !self.link_up {
            self.link_up = true;
        }

        let offset = dec14(wire[4], wire[5]);
        let seq_id = wire[6] & 0x7F;
        let chunk = &wire[8..];
        if !(8..=BT_MSG_BUF_MAX).contains(&total_len) || offset + chunk.len() > total_len {
            return false;
        }

        if offset == 0 || seq_id != self.rx_msg_seq || total_len != self.rx_msg_expected {
            self.rx_msg_expected = total_len;
            self.rx_msg_received = 0;
            self.rx_msg_seq = seq_id;
        }

        self.rx_msg_buf[offset..offset + chunk.len()].copy_from_slice(chunk);
        self.rx_msg_received = (offset + chunk.len()).max(self.rx_msg_received);

        if self.rx_msg_received < self.rx_msg_expected {
            return true;
        }

        let flags = self.rx_msg_buf[0];
        let inner_crc = self.rx_msg_buf[1];
        let declared_len = u16::from_le_bytes([self.rx_msg_buf[2], self.rx_msg_buf[3]]) as usize;
        // Inner CRC covers the entire wire body `[4..total_len]` (`0x1cc64`); on CRC mismatch, request resend (`0x1cc7a`).
        if (flags & 1) != 0 && crc8(&self.rx_msg_buf[4..total_len]) != inner_crc {
            self.rx_crc_err = self.rx_crc_err.saturating_add(1);
            let resend = build_resend_req_wire(seq_id, total_len);
            self.queue_ctrl_wire(&resend);
            return false;
        }

        // Valid Data message -> send 8-byte `ctrl_type = 0` Data Ack (`0x1cc8a`)
        let data_ack = build_data_ack_wire(seq_id);
        self.queue_ctrl_wire(&data_ack);

        let body_len = if (flags & 2) != 0 {
            let Some(dec_len) = lzo1x_decompress_slice(
                &self.rx_msg_buf[4..total_len],
                &mut self.rx_decomp_buf,
            ) else {
                return false;
            };
            if dec_len < 4 || (declared_len > 0 && dec_len != declared_len) {
                return false;
            }
            dec_len
        } else {
            if 4 + declared_len > total_len || declared_len < 4 {
                return false;
            }
            self.rx_decomp_buf[..declared_len].copy_from_slice(&self.rx_msg_buf[4..4 + declared_len]);
            declared_len
        };

        let rmt_flags = self.rx_decomp_buf[0];
        if (rmt_flags & 0x08) == 0 || self.last_rx_rmt[0] == 0 || (self.last_rx_rmt[0] & 0x08) != 0 {
            let rmt_n = body_len.min(8);
            self.last_rx_rmt = [0; 8];
            self.last_rx_rmt[..rmt_n].copy_from_slice(&self.rx_decomp_buf[..rmt_n]);
        }
        let channel = self.rx_decomp_buf[1];
        let cmd = u16::from_le_bytes([self.rx_decomp_buf[2], self.rx_decomp_buf[3]]);
        self.rx_rmt_packets = self.rx_rmt_packets.wrapping_add(1);
        self.last_rx_cmd = ((channel as u16) << 8) | (cmd & 0xFF);

        // If RMT packet requests an RMT-level ACK (`(rmt_flags & 0x0B) == 0x01`), queue 4-byte RMT ACK (`0x0A`, `0x800162ec`).
        if (rmt_flags & 0x0B) == 0x01 {
            self.queue_small_rmt((rmt_flags & !0x07) | 0x0A, channel, cmd, &[]);
        }
        // Ignore pure RMT ACK replies (`(rmt_flags & 0x08) != 0 && body_len == 4`)
        if (rmt_flags & 0x08) != 0 && body_len == 4 {
            return true;
        }

        match channel {
            RMT_SYS => {
                let payload = &self.rx_decomp_buf[4..body_len];
                match cmd {
                    0x0003 if !payload.is_empty() => {
                        let prev = self.bt_audio_status;
                        self.bt_audio_status = payload[0];
                        self.bt_audio_connected = payload[0] != 0;
                        if (self.bt_audio_status != 0) == self.bt_enabled {
                            self.sync_retry_cnt = 0;
                        }
                        if prev == 0 && payload[0] != 0 {
                            let trrs = u8::from(self.trrs_mic_active);
                            self.queue_sys_u8_padded(0x001D, trrs);
                        }
                    }
                    0x0004 if payload.len() >= 4 => {
                        self.bt_fw_ver.copy_from_slice(&payload[..4]);
                    }
                    0x0006 if !payload.is_empty() => {
                        self.ble_status = payload[0];
                        self.ble_connected = self.ble_status >= 2 || self.ble_client_status >= 8;
                        if (self.ble_status != 0) == self.bt_enabled {
                            self.sync_retry_cnt = 0;
                        }
                    }
                    0x000B if !payload.is_empty() => {
                        self.ble_client_status = payload[0];
                        self.ble_connected = self.ble_status >= 2 || self.ble_client_status >= 8;
                    }
                    _ => {}
                }
            }
            RMT_MIDI | RMT_TRSMIT => {
                self.active_midi_channel = channel;
                self.active_midi_cmd = if cmd == 1 { 1 } else { 2 };
                let payload = &self.rx_decomp_buf[4..body_len];
                let midi_slice = if payload.len() >= 4 {
                    let declared =
                        u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]) as usize;
                    if declared > 0 && 4 + declared <= payload.len() {
                        &payload[4..4 + declared]
                    } else {
                        payload
                    }
                } else {
                    payload
                };
                self.ble_midi.feed_bytes_raw(midi_slice, on_midi_byte, on_sysex);
            }
            _ => {}
        }

        true
    }

    /// Encodes a 32-byte live Bluetooth / JieLi U12 protocol diagnostic snapshot for `CMD_CUSTOM_BT_DIAG`.
    pub fn bt_diag_bytes(&self, gpio1_10: bool, rx_to: u16, tx_to: u16) -> [u8; 32] {
        let mut out = [0u8; 32];
        out[0] = self.init_step;
        out[1] = self.bt_audio_status;
        out[2] = self.ble_status;
        out[3] = self.ble_client_status;
        out[4] = (u8::from(self.link_up))
            | (u8::from(self.bt_enabled) << 1)
            | (u8::from(gpio1_10) << 2)
            | (u8::from(self.tx_waiting_ack) << 3)
            | (u8::from(self.rmt_q_count > 0) << 4)
            | (u8::from(self.tx_msg_len > 0) << 5);
        out[5] = (self.rx_crc_err.min(15) as u8)
            | (((rx_to.saturating_add(tx_to)).min(15) as u8) << 4);
        out[6..8].copy_from_slice(&self.last_rx_cmd.to_le_bytes());
        out[8..12].copy_from_slice(&self.bt_fw_ver);
        out[12..14].copy_from_slice(&self.rx_data_acks.to_le_bytes());
        out[14..16].copy_from_slice(&(self.rx_rmt_packets.min(65535) as u16).to_le_bytes());
        out[16..24].copy_from_slice(&self.last_rx_wire);
        out[24..32].copy_from_slice(&self.last_rx_rmt);
        out
    }
}

/// Maximum staging size for single NAM / Cab IR / Alt assets via `CMD_CUSTOM_BULK_XFER`.
pub const BULK_ASSET_MAX_LEN: usize = 8448;
/// Maximum staging size for staged OTA Region `0x62` app images in external SDRAM (1.5 MiB).
pub const BULK_OTA_MAX_LEN: usize = 1_572_864;

pub const BULK_OP_START: u8 = 0x01;
pub const BULK_OP_CHUNK: u8 = 0x02;
pub const BULK_OP_COMMIT: u8 = 0x03;
pub const BULK_OP_STATUS: u8 = 0x04;
pub const BULK_OP_ABORT: u8 = 0x05;
pub const BULK_OP_REBOOT: u8 = 0x06;

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BulkTarget {
    CabIr = 0,
    Nam = 1,
    OtaApp = 2,
    UserFx = 3,
}

impl BulkTarget {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::CabIr),
            1 => Some(Self::Nam),
            2 => Some(Self::OtaApp),
            3 => Some(Self::UserFx),
            _ => None,
        }
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BulkState {
    Idle = 0,
    Receiving = 1,
    Verifying = 2,
    Flashing = 3,
    ReadyToReboot = 4,
    Done = 5,
    Error = 6,
}

impl BulkState {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Receiving,
            2 => Self::Verifying,
            3 => Self::Flashing,
            4 => Self::ReadyToReboot,
            5 => Self::Done,
            6 => Self::Error,
            _ => Self::Idle,
        }
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BulkError {
    None = 0,
    InvalidArgs = 1,
    LowBattery = 2,
    CrcMismatch = 3,
    InvalidImage = 4,
    Incomplete = 5,
    FlashWriteFailed = 6,
    FlashVerifyFailed = 7,
    Busy = 8,
}

impl BulkError {
    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::None,
            1 => Self::InvalidArgs,
            2 => Self::LowBattery,
            3 => Self::CrcMismatch,
            4 => Self::InvalidImage,
            5 => Self::Incomplete,
            6 => Self::FlashWriteFailed,
            7 => Self::FlashVerifyFailed,
            8 => Self::Busy,
            _ => Self::InvalidArgs,
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::None => "OK",
            Self::InvalidArgs => "Invalid transfer parameters or slot out of range",
            Self::LowBattery => "Low battery (< 25%) while unplugged — connect USB power or charge GP-150",
            Self::CrcMismatch => "CRC-32 integrity check failed — transfer corrupted",
            Self::InvalidImage => "Unsafe or malformed firmware image rejected",
            Self::Incomplete => "Incomplete transfer — missing chunks before commit",
            Self::FlashWriteFailed => "SPI NOR flash erase/program failed",
            Self::FlashVerifyFailed => "SPI NOR flash readback verification error",
            Self::Busy => "Another bulk transfer or flash commit is already active",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BulkStatus {
    pub state: BulkState,
    pub error: BulkError,
    pub progress_pct: u8,
    pub target: BulkTarget,
    pub confirmed_offset: u32,
    pub total_len: u32,
}

impl BulkStatus {
    pub const WIRE_LEN: usize = 12;

    pub fn encode(&self, out: &mut [u8; Self::WIRE_LEN]) {
        out[0] = self.state as u8;
        out[1] = self.error as u8;
        out[2] = self.progress_pct.min(100);
        out[3] = self.target as u8;
        out[4..8].copy_from_slice(&self.confirmed_offset.to_le_bytes());
        out[8..12].copy_from_slice(&self.total_len.to_le_bytes());
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < Self::WIRE_LEN {
            return None;
        }
        Some(Self {
            state: BulkState::from_u8(bytes[0]),
            error: BulkError::from_u8(bytes[1]),
            progress_pct: bytes[2].min(100),
            target: BulkTarget::from_u8(bytes[3]).unwrap_or(BulkTarget::CabIr),
            confirmed_offset: u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
            total_len: u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
        })
    }
}

/// Standard IEEE 802.3 CRC-32 used for full-image verification of staged bulk/OTA transfers.
pub fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Validates a Region `0x62` GP-150 bare-metal application image before flashing active SPI NOR.
pub fn validate_ota_app_image(img: &[u8]) -> Result<(), BulkError> {
    if img.len() < 4096 || img.len() > BULK_OTA_MAX_LEN {
        return Err(BulkError::InvalidImage);
    }
    if img[0..8] != [0xFFu8; 8] || img[8] != b'V' {
        return Err(BulkError::InvalidImage);
    }
    let s1_off = u32::from_le_bytes([img[0x10], img[0x11], img[0x12], img[0x13]]) as usize;
    let s1_len = u32::from_le_bytes([img[0x14], img[0x15], img[0x16], img[0x17]]) as usize;
    let s1_dst = u32::from_le_bytes([img[0x18], img[0x19], img[0x1A], img[0x1B]]);
    let s2_off = u32::from_le_bytes([img[0x1C], img[0x1D], img[0x1E], img[0x1F]]) as usize;
    let s2_len = u32::from_le_bytes([img[0x20], img[0x21], img[0x22], img[0x23]]) as usize;
    let s2_dst = u32::from_le_bytes([img[0x24], img[0x25], img[0x26], img[0x27]]);

    if s1_dst != 0x0000_0000
        || s2_dst != 0x8000_0000
        || s1_off != 0x0003_8028
        || s1_len < 1024
        || s1_len > 224 * 1024
        || s2_len < 256
        || s2_off != s1_off.saturating_add(s1_len)
        || 0x28usize.saturating_add(s1_len).saturating_add(s2_len) > img.len()
    {
        return Err(BulkError::InvalidImage);
    }

    let itcm = &img[0x28..0x28 + s1_len];
    let sp = u32::from_le_bytes([itcm[0], itcm[1], itcm[2], itcm[3]]);
    let reset = u32::from_le_bytes([itcm[4], itcm[5], itcm[6], itcm[7]]);
    if !(0x2000_1000..=0x2000_8000).contains(&sp) || (sp & 7) != 0 {
        return Err(BulkError::InvalidImage);
    }
    if (reset & 1) == 0 || reset < 0x0000_0040 || reset >= s1_len as u32 {
        return Err(BulkError::InvalidImage);
    }
    let mut irq_handlers = 0usize;
    let vec_max = itcm.len().min(192 * 4);
    let mut off = 16 * 4;
    while off + 4 <= vec_max {
        let v = u32::from_le_bytes([itcm[off], itcm[off + 1], itcm[off + 2], itcm[off + 3]]);
        if (v & 1) == 1 && v < s1_len as u32 {
            irq_handlers += 1;
        }
        off += 4;
    }
    if irq_handlers < 5 {
        return Err(BulkError::InvalidImage);
    }
    Ok(())
}

/// Reusable, heap-free windowed bulk transfer & two-phase staging state machine.
#[derive(Debug, Clone, Copy)]
pub struct BulkTransferEngine {
    pub state: BulkState,
    pub error: BulkError,
    pub target: BulkTarget,
    pub slot: u16,
    pub total_len: u32,
    pub confirmed_offset: u32,
    pub expected_crc32: u32,
    pub progress_pct: u8,
    pub flash_sector_cursor: u32,
}

impl BulkTransferEngine {
    pub const fn new() -> Self {
        Self {
            state: BulkState::Idle,
            error: BulkError::None,
            target: BulkTarget::CabIr,
            slot: 0,
            total_len: 0,
            confirmed_offset: 0,
            expected_crc32: 0,
            progress_pct: 0,
            flash_sector_cursor: 0,
        }
    }

    pub fn is_active(&self) -> bool {
        matches!(
            self.state,
            BulkState::Receiving | BulkState::Verifying | BulkState::Flashing
        )
    }

    pub fn status(&self) -> BulkStatus {
        BulkStatus {
            state: self.state,
            error: self.error,
            progress_pct: self.progress_pct,
            target: self.target,
            confirmed_offset: self.confirmed_offset,
            total_len: self.total_len,
        }
    }

    pub fn start(
        &mut self,
        target: BulkTarget,
        slot: u16,
        total_len: u32,
        expected_crc32: u32,
        battery_pct: u8,
        battery_charging: bool,
        max_stage_len: usize,
    ) -> BulkStatus {
        if matches!(self.state, BulkState::Verifying | BulkState::Flashing) {
            return BulkStatus {
                state: BulkState::Error,
                error: BulkError::Busy,
                progress_pct: self.progress_pct,
                target: self.target,
                confirmed_offset: self.confirmed_offset,
                total_len: self.total_len,
            };
        }
        if total_len == 0 || (total_len as usize) > max_stage_len {
            self.state = BulkState::Error;
            self.error = BulkError::InvalidArgs;
            self.progress_pct = 0;
            return self.status();
        }
        if target == BulkTarget::OtaApp && !battery_charging && battery_pct < 25 {
            self.state = BulkState::Error;
            self.error = BulkError::LowBattery;
            self.progress_pct = 0;
            return self.status();
        }
        // Offset-based resume if the exact same transfer was interrupted mid-stream.
        if self.state == BulkState::Receiving
            && self.target == target
            && self.slot == slot
            && self.total_len == total_len
            && self.expected_crc32 == expected_crc32
            && self.confirmed_offset <= total_len
        {
            self.error = BulkError::None;
            self.progress_pct = ((self.confirmed_offset as u64 * 90) / total_len as u64) as u8;
            return self.status();
        }
        self.state = BulkState::Receiving;
        self.error = BulkError::None;
        self.target = target;
        self.slot = slot;
        self.total_len = total_len;
        self.confirmed_offset = 0;
        self.expected_crc32 = expected_crc32;
        self.progress_pct = 0;
        self.flash_sector_cursor = 0;
        self.status()
    }

    /// Feeds one chunk at `offset`. Returns `(status, should_reply_now)`.
    /// In-order sequential chunks advance `confirmed_offset`; out-of-order gaps trigger an immediate
    /// status reply with the current `confirmed_offset` so the host rewinds cleanly.
    pub fn receive_chunk(
        &mut self,
        offset: u32,
        data: &[u8],
        req_ack: bool,
        stage_buf: &mut [u8],
    ) -> (BulkStatus, bool) {
        if self.state != BulkState::Receiving {
            return (self.status(), true);
        }
        let data_len_u32 = match u32::try_from(data.len()) {
            Ok(v) if v > 0 => v,
            _ => {
                self.state = BulkState::Error;
                self.error = BulkError::InvalidArgs;
                return (self.status(), true);
            }
        };
        let Some(end) = offset.checked_add(data_len_u32) else {
            self.state = BulkState::Error;
            self.error = BulkError::InvalidArgs;
            return (self.status(), true);
        };
        let off_usize = offset as usize;
        let Some(end_usize) = off_usize.checked_add(data.len()) else {
            self.state = BulkState::Error;
            self.error = BulkError::InvalidArgs;
            return (self.status(), true);
        };
        if end > self.total_len || end_usize > stage_buf.len() {
            self.state = BulkState::Error;
            self.error = BulkError::InvalidArgs;
            return (self.status(), true);
        }
        if offset == self.confirmed_offset {
            stage_buf[off_usize..end_usize].copy_from_slice(data);
            self.confirmed_offset = end;
            self.progress_pct = ((end as u64 * 90) / self.total_len as u64) as u8;
            (self.status(), req_ack || self.confirmed_offset == self.total_len)
        } else if offset < self.confirmed_offset {
            // Idempotent duplicate chunk already committed to staging buffer.
            (self.status(), req_ack)
        } else {
            // Gap detected (`offset > confirmed_offset`): force immediate ACK so host rewinds.
            (self.status(), true)
        }
    }

    pub fn begin_commit(&mut self, stage_buf: &[u8]) -> Result<(), BulkError> {
        if self.state != BulkState::Receiving {
            return Err(BulkError::InvalidArgs);
        }
        if self.total_len == 0
            || self.confirmed_offset != self.total_len
            || (self.total_len as usize) > stage_buf.len()
        {
            self.state = BulkState::Error;
            self.error = BulkError::Incomplete;
            return Err(BulkError::Incomplete);
        }
        self.state = BulkState::Verifying;
        self.progress_pct = 91;
        let payload = &stage_buf[..self.total_len as usize];
        if crc32_ieee(payload) != self.expected_crc32 {
            self.state = BulkState::Error;
            self.error = BulkError::CrcMismatch;
            return Err(BulkError::CrcMismatch);
        }
        if self.target == BulkTarget::OtaApp
            && let Err(e) = validate_ota_app_image(payload)
        {
            self.state = BulkState::Error;
            self.error = e;
            return Err(e);
        }
        self.state = BulkState::Flashing;
        self.error = BulkError::None;
        self.progress_pct = 92;
        self.flash_sector_cursor = 0;
        Ok(())
    }

    pub fn advance_flash_progress(&mut self, done: u32, total: u32) {
        if self.state == BulkState::Flashing {
            let pct = if total == 0 {
                99
            } else {
                92 + ((done.min(total) as u64 * 7) / total as u64) as u8
            };
            self.progress_pct = pct.clamp(92, 99);
        }
    }

    pub fn finish_flash(&mut self) {
        self.state = if self.target == BulkTarget::OtaApp {
            BulkState::ReadyToReboot
        } else {
            BulkState::Done
        };
        self.error = BulkError::None;
        self.progress_pct = 100;
    }

    pub fn fail_flash(&mut self, err: BulkError) {
        self.state = BulkState::Error;
        self.error = err;
    }

    pub fn abort(&mut self) {
        self.state = BulkState::Idle;
        self.error = BulkError::None;
        self.progress_pct = 0;
        self.confirmed_offset = 0;
        self.total_len = 0;
        self.flash_sector_cursor = 0;
    }
}

/// Real-time `no_std` stereo I2S conditioner for JieLi (`U12`) Bluetooth Audio RX (`DATA01`):
/// - Removes any residual I2S DAC/ADC DC offset via a `10 Hz` 1st-order high-pass filter.
/// - Detects persistent 1-sample L/R I2S frame slips (`lag = -1, 0, +1` over `24` active blocks)
///   and 180-degree channel polarity inversion (`inv_r` over `48` active blocks) with hysteresis
///   so normal stereo tracks remain untouched while phasey/off-center links snap back to center.
#[derive(Debug, Clone, Copy)]
pub struct BtStereoAligner {
    dc_x_l: f32,
    dc_y_l: f32,
    dc_x_r: f32,
    dc_y_r: f32,
    prev_l: f32,
    prev_r: f32,
    delay_carry: f32,
    corr_ema: [f32; 3],
    lag_state: i8,
    lag_cand: i8,
    lag_streak: u8,
    inv_r: bool,
    inv_streak: u8,
    uninv_streak: u8,
}

impl Default for BtStereoAligner {
    fn default() -> Self {
        Self::new()
    }
}

impl BtStereoAligner {
    pub const fn new() -> Self {
        Self {
            dc_x_l: 0.0,
            dc_y_l: 0.0,
            dc_x_r: 0.0,
            dc_y_r: 0.0,
            prev_l: 0.0,
            prev_r: 0.0,
            delay_carry: 0.0,
            corr_ema: [0.0; 3],
            lag_state: 0,
            lag_cand: 0,
            lag_streak: 0,
            inv_r: false,
            inv_streak: 0,
            uninv_streak: 0,
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    #[inline(always)]
    pub const fn lag(&self) -> i8 {
        self.lag_state
    }

    #[inline(always)]
    pub const fn inverted(&self) -> bool {
        self.inv_r
    }

    #[inline(never)]
    pub fn process_block(&mut self, l: &mut [f32], r: &mut [f32]) -> ([i8; 3], bool) {
        const DC_R: f32 = 0.998_691_4; // ~10 Hz @ 48 kHz
        let n = l.len().min(r.len());
        let mut el = 0.0f32;
        let mut er = 0.0f32;
        let mut c_m1 = 0.0f32;
        let mut c_0 = 0.0f32;
        let mut c_p1 = 0.0f32;
        let mut pl = self.prev_l;
        let mut pr = self.prev_r;

        for i in 0..n {
            let xl = l[i];
            let xr = r[i];
            let yl = (xl - self.dc_x_l) + DC_R * self.dc_y_l;
            let yr = (xr - self.dc_x_r) + DC_R * self.dc_y_r;
            self.dc_x_l = xl;
            self.dc_y_l = if yl.is_finite() { yl } else { 0.0 };
            self.dc_x_r = xr;
            self.dc_y_r = if yr.is_finite() { yr } else { 0.0 };
            let dl = self.dc_y_l;
            let dr = self.dc_y_r;
            l[i] = dl;
            r[i] = dr;
            el += dl * dl;
            er += dr * dr;
            c_m1 += dl * pr;
            c_0 += dl * dr;
            c_p1 += pl * dr;
            pl = dl;
            pr = dr;
        }
        self.prev_l = pl;
        self.prev_r = pr;

        let prod = el * er;
        let corr_valid = prod > 1.0e-10 && prod.is_finite();
        if corr_valid {
            let mut inv_d = f32::from_bits(0x5F37_59DF - (prod.to_bits() >> 1));
            inv_d *= 1.5 - 0.5 * prod * inv_d * inv_d;
            inv_d *= 1.5 - 0.5 * prod * inv_d * inv_d;
            inv_d *= 1.5 - 0.5 * prod * inv_d * inv_d;
            self.corr_ema[0] = self.corr_ema[0] * 0.85 + (c_m1 * inv_d).clamp(-1.0, 1.0) * 0.15;
            self.corr_ema[1] = self.corr_ema[1] * 0.85 + (c_0 * inv_d).clamp(-1.0, 1.0) * 0.15;
            self.corr_ema[2] = self.corr_ema[2] * 0.85 + (c_p1 * inv_d).clamp(-1.0, 1.0) * 0.15;

            let a_m1 = self.corr_ema[0].abs();
            let a_0 = self.corr_ema[1].abs();
            let a_p1 = self.corr_ema[2].abs();
            let cand = if a_m1 > 0.35 && a_m1 > a_0 + 0.008 && a_m1 > a_p1 + 0.020 {
                -1i8
            } else if a_p1 > 0.35 && a_p1 > a_0 + 0.008 && a_p1 > a_m1 + 0.020 {
                1i8
            } else {
                0i8
            };
            if cand == self.lag_cand {
                self.lag_streak = self.lag_streak.saturating_add(1);
                if self.lag_streak >= 24 && self.lag_state != cand {
                    self.lag_state = cand;
                    self.delay_carry = 0.0;
                }
            } else {
                self.lag_cand = cand;
                self.lag_streak = 1;
            }

            let aligned_corr = match self.lag_state {
                -1 => self.corr_ema[0],
                1 => self.corr_ema[2],
                _ => self.corr_ema[1],
            };
            if aligned_corr < -0.45 {
                self.uninv_streak = 0;
                self.inv_streak = self.inv_streak.saturating_add(1);
                if self.inv_streak >= 48 {
                    self.inv_r = true;
                }
            } else if aligned_corr > 0.25 {
                self.inv_streak = 0;
                self.uninv_streak = self.uninv_streak.saturating_add(1);
                if self.uninv_streak >= 48 {
                    self.inv_r = false;
                }
            } else {
                self.inv_streak = 0;
                self.uninv_streak = 0;
            }
        }

        match self.lag_state {
            -1 => {
                // R arrived 1 sample early (`L[n]` matches `R[n-1]`): delay R by 1 sample.
                let mut carry = self.delay_carry;
                for sr in r[..n].iter_mut() {
                    let next = *sr;
                    *sr = carry;
                    carry = next;
                }
                self.delay_carry = carry;
            }
            1 => {
                // L arrived 1 sample early (`L[n-1]` matches `R[n]`): delay L by 1 sample.
                let mut carry = self.delay_carry;
                for sl in l[..n].iter_mut() {
                    let next = *sl;
                    *sl = carry;
                    carry = next;
                }
                self.delay_carry = carry;
            }
            _ => {
                self.delay_carry = 0.0;
            }
        }
        if self.inv_r {
            for sr in r[..n].iter_mut() {
                *sr = -*sr;
            }
        }

        let c0 = (self.corr_ema[0] * 127.0).clamp(-127.0, 127.0) as i8;
        let c1 = (self.corr_ema[1] * 127.0).clamp(-127.0, 127.0) as i8;
        let c2 = (self.corr_ema[2] * 127.0).clamp(-127.0, 127.0) as i8;
        ([c0, c1, c2], corr_valid)
    }
}
