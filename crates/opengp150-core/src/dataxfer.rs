// SPDX-License-Identifier: GPL-3.0-only
// Clean-room DataXfer (0xEFFE) SPI1/co-processor ring frame codec.

use crate::crc8;

pub const SYNC_MAGIC: u16 = 0xEFFE;
pub const FLAG_CRC8: u8 = 0x01;

// Logical channel types multiplexed across DataXfer SPI1 frames.
pub const RMT_SYS: u8 = 1;
pub const RMT_TRSMIT: u8 = 4;
pub const RMT_MIDI: u8 = 5;
pub const RMT_DSP: u8 = 6;

pub const RING_CAP: usize = 2048;
const RING_MASK: usize = RING_CAP - 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RmtPacket<'a> {
    pub channel: u8,
    pub cmd: u16,
    pub payload: &'a [u8],
}

/// Fixed-size lock-free style ring buffer used for SPI1 CPU<->DSP DataXfer framing.
/// Aligned to 32 bytes for Cortex-M7F D-cache line / DMA friendliness.
#[repr(C, align(32))]
pub struct ByteRing {
    buf: [u8; RING_CAP],
    head: usize,
    tail: usize,
    len: usize,
}

impl Default for ByteRing {
    fn default() -> Self {
        Self::new()
    }
}

impl ByteRing {
    pub const fn new() -> Self {
        Self {
            buf: [0u8; RING_CAP],
            head: 0,
            tail: 0,
            len: 0,
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    pub fn free(&self) -> usize {
        RING_CAP - self.len
    }

    #[inline]
    pub fn push_slice(&mut self, data: &[u8]) -> Result<(), &'static str> {
        if data.len() > self.free() {
            return Err("DataXfer ring overflow");
        }
        for &b in data {
            self.buf[self.head] = b;
            self.head = (self.head + 1) & RING_MASK;
            self.len += 1;
        }
        Ok(())
    }

    #[inline]
    pub fn peek_at(&self, offset: usize) -> Option<u8> {
        if offset >= self.len {
            return None;
        }
        Some(self.buf[(self.tail + offset) & RING_MASK])
    }

    #[inline]
    pub fn consume(&mut self, count: usize) {
        let drop_n = count.min(self.len);
        self.tail = (self.tail + drop_n) & RING_MASK;
        self.len -= drop_n;
    }

    #[inline]
    pub fn pop_byte(&mut self) -> Option<u8> {
        if self.len == 0 {
            return None;
        }
        let b = self.buf[self.tail];
        self.tail = (self.tail + 1) & RING_MASK;
        self.len -= 1;
        Some(b)
    }

    /// Encodes and enqueues a `DataXfer` (`0xEFFE`) packet with CRC-8 protection and 4-byte padding.
    ///
    /// Wire layout (observed GP-150 DataXfer):
    /// `[magic: u16_le=0xEFFE][aligned_len: u16_le][flags: u8][crc8: u8][body_len: u16_le][channel: u8][rsv: u8][cmd: u16_le][payload...][0-pad to 4]`
    pub fn send_packet(&mut self, channel: u8, cmd: u16, payload: &[u8]) -> Result<(), &'static str> {
        let body_len = 4 + payload.len();
        if body_len + 12 > self.free() || body_len > 1536 {
            return Err("DataXfer frame too large for ring");
        }

        let mut body = [0u8; 1540];
        body[0] = channel;
        body[1] = 0;
        body[2..4].copy_from_slice(&cmd.to_le_bytes());
        body[4..body_len].copy_from_slice(payload);

        let aligned_body = (body_len + 3) & !3;
        let frame_span = aligned_body + 4;
        let crc = crc8(&body[..body_len]);

        let mut hdr = [0u8; 8];
        hdr[0..2].copy_from_slice(&SYNC_MAGIC.to_le_bytes());
        hdr[2..4].copy_from_slice(&(frame_span as u16).to_le_bytes());
        hdr[4] = FLAG_CRC8;
        hdr[5] = crc;
        hdr[6..8].copy_from_slice(&(body_len as u16).to_le_bytes());

        self.push_slice(&hdr)?;
        self.push_slice(&body[..aligned_body])
    }

    /// Scans the ring for the next valid `0xEFFE` packet and writes `[channel, cmd_lo, cmd_hi, payload...]` into `scratch`.
    pub fn recv_frame<'a>(&mut self, scratch: &'a mut [u8]) -> Option<RmtPacket<'a>> {
        while self.len >= 8 {
            let magic = u16::from_le_bytes([self.peek_at(0)?, self.peek_at(1)?]);
            if magic != SYNC_MAGIC {
                self.consume(1);
                continue;
            }
            let frame_span = u16::from_le_bytes([self.peek_at(2)?, self.peek_at(3)?]) as usize;
            let total_bytes = 4 + frame_span;
            if frame_span < 8 || total_bytes > RING_CAP {
                self.consume(2);
                continue;
            }
            if self.len < total_bytes {
                return None;
            }

            let flags = self.peek_at(4)?;
            let expected_crc = self.peek_at(5)?;
            let body_len = u16::from_le_bytes([self.peek_at(6)?, self.peek_at(7)?]) as usize;
            if body_len < 4 || body_len + 4 > frame_span || body_len > scratch.len() {
                self.consume(2);
                continue;
            }

            for (i, dst) in scratch[..body_len].iter_mut().enumerate() {
                *dst = self.peek_at(8 + i)?;
            }

            if (flags & FLAG_CRC8) != 0 && crc8(&scratch[..body_len]) != expected_crc {
                self.consume(2);
                continue;
            }

            self.consume(total_bytes);
            let channel = scratch[0];
            let cmd = u16::from_le_bytes([scratch[2], scratch[3]]);
            return Some(RmtPacket {
                channel,
                cmd,
                payload: &scratch[4..body_len],
            });
        }
        None
    }
}
