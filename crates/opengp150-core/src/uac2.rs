// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-Core — Clean-room USB Audio Class 2.0 (UAC2) Isochronous packetizer & drift controller.
//
// Reverse-engineered from stock GP-150 V1.1.1 (`0x2349c..0x23f00`, `0x24550..0x24674`, `0x3870c`):
// - `Interface 1` (`EP1 IN 0x81`, ISO, `mps = 256`, `bInterval = 1`):
//   * High-Speed Alt 1: 6 channels, 16-bit PCM (`12 B/frame`)
//   * High-Speed Alt 2: 6 channels, 24-in-32-bit PCM (`24 B/frame`)
//   * Full-Speed Alt 1: 2 channels, 24-in-32-bit PCM (`8 B/frame`)
// - `Interface 2` (`EP1 OUT 0x01`, ISO, `mps = 256`, `bInterval = 1`):
//   * High-Speed Alt 1: 4 channels, 16-bit PCM (`8 B/frame`)
//   * High-Speed Alt 2: 4 channels, 24-in-32-bit PCM (`16 B/frame`)
//   * Full-Speed Alt 1: 2 channels, 24-in-32-bit PCM (`8 B/frame`)
// - Stock 40-microframe schedule (`0x3870c`): averages 6.0 frames per 125 us microframe (48 kHz)
//   with `5`/`7` microframe entries for zero-glitch asynchronous/adaptive ring-level tracking.

/// Exact 40-microframe UAC2 IN packet frame-count table from stock GP-150 V1.1.1 (`0x3870c`).
/// Sum = 240 frames over 40 microframes (5.0 ms @ 48 kHz = 6.0 frames/microframe).
pub const UAC2_UFRAME_SCHEDULE: [u8; 40] = [
    6, 6, 6, 6, 6, 5, 7, 6, 6, 6,
    6, 6, 6, 6, 5, 7, 6, 6, 6, 6,
    6, 6, 6, 6, 5, 7, 6, 6, 6, 6,
    6, 6, 6, 5, 7, 6, 6, 6, 6, 6,
];

/// Tracks UAC2 Isochronous IN microframe packet sizes with ring-buffer fill drift compensation.
#[derive(Debug, Clone, Copy)]
pub struct Uac2InScheduler {
    idx: usize,
    frac_44k: u32,
}

impl Default for Uac2InScheduler {
    fn default() -> Self {
        Self::new()
    }
}

impl Uac2InScheduler {
    pub const fn new() -> Self {
        Self {
            idx: 0,
            frac_44k: 0,
        }
    }

    pub fn reset(&mut self) {
        self.idx = 0;
        self.frac_44k = 0;
    }

    /// Computes the number of audio frames to pack into the next ISO IN packet.
    ///
    /// - High-Speed (`125 us` microframes): `5..=7` frames @ 48 kHz (`5..=6` @ 44.1 kHz).
    /// - Full-Speed (`1 ms` frames): `47..=49` frames @ 48 kHz (`44..=45` @ 44.1 kHz).
    pub fn next_frame_count(
        &mut self,
        high_speed: bool,
        sample_rate: u32,
        ring_fill_frames: usize,
        max_frames_for_mps: usize,
    ) -> usize {
        let count = if high_speed {
            let base = if sample_rate < 46_000 {
                // 44,100 / 8,000 = 5.5125 frames/uframe (5 + 41/80)
                self.frac_44k += 41;
                if self.frac_44k >= 80 {
                    self.frac_44k -= 80;
                    6usize
                } else {
                    5usize
                }
            } else {
                let c = UAC2_UFRAME_SCHEDULE[self.idx] as usize;
                self.idx = if self.idx + 1 >= UAC2_UFRAME_SCHEDULE.len() {
                    0
                } else {
                    self.idx + 1
                };
                c
            };
            if ring_fill_frames < 48 {
                base.saturating_sub(1).max(4)
            } else if ring_fill_frames > 192 {
                (base + 1).min(7)
            } else {
                base
            }
        } else {
            let base = if sample_rate < 46_000 { 44usize } else { 48usize };
            if ring_fill_frames < 64 {
                base.saturating_sub(1)
            } else if ring_fill_frames > 224 {
                base + 1
            } else {
                base
            }
        };
        count.min(max_frames_for_mps).max(1)
    }
}

/// Unpacks an incoming UAC2 `EP1 OUT` Isochronous packet (`16-bit` or `24-in-32-bit`, `2` or `4` channels)
/// into stereo `f32` slices `out_l` and `out_r` (`[-1.0, 1.0]`), returning the number of frames decoded.
///
/// For 4-channel HS playback, mixes Host Ch 1/2 (`L0, R0`) + Host Ch 3/4 (`L1, R1`) so both main DAW
/// out and auxiliary DAW buses play through cleanly.
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
pub fn unpack_uac2_out_packet(
    pkt: &[u8],
    channels: usize,
    bits: u8,
    out_l: &mut [f32],
    out_r: &mut [f32],
) -> usize {
    visit_out_frames(pkt, channels, bits, out_l.len().min(out_r.len()), |i, frame| {
        [out_l[i], out_r[i]] = mix_playback_pairs(frame);
    })
}

#[inline]
pub fn mix_playback_pairs([l, r, aux_l, aux_r]: [f32; 4]) -> [f32; 2] {
    [(l + aux_l).clamp(-1.0, 1.0), (r + aux_r).clamp(-1.0, 1.0)]
}

/// Decodes both playback pairs without mixing them. Stereo packets leave the second pair at zero.
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
pub fn unpack_uac2_out_frames(pkt: &[u8], channels: usize, bits: u8, out: &mut [[f32; 4]]) -> usize {
    visit_out_frames(pkt, channels, bits, out.len(), |i, frame| out[i] = frame)
}

#[inline(always)]
fn visit_out_frames(
    pkt: &[u8],
    channels: usize,
    bits: u8,
    limit: usize,
    mut write: impl FnMut(usize, [f32; 4]),
) -> usize {
    let ch = channels.clamp(2, 4);
    let bytes_per_sample = if bits <= 16 { 2usize } else { 4usize };
    let frame_bytes = ch * bytes_per_sample;
    if frame_bytes == 0 || pkt.len() < frame_bytes {
        return 0;
    }
    let frames = (pkt.len() / frame_bytes).min(limit);
    const INV_I16: f32 = 1.0 / 32_768.0;
    const INV_I32: f32 = 1.0 / 2_147_483_648.0;

    for f in 0..frames {
        let base = f * frame_bytes;
        if bytes_per_sample == 2 {
            let l0 = i16::from_le_bytes([pkt[base], pkt[base + 1]]) as f32 * INV_I16;
            let r0 = i16::from_le_bytes([pkt[base + 2], pkt[base + 3]]) as f32 * INV_I16;
            let (l1, r1) = if ch >= 4 {
                (
                    i16::from_le_bytes([pkt[base + 4], pkt[base + 5]]) as f32 * INV_I16,
                    i16::from_le_bytes([pkt[base + 6], pkt[base + 7]]) as f32 * INV_I16,
                )
            } else {
                (0.0, 0.0)
            };
            write(f, [l0, r0, l1, r1]);
        } else {
            let l0 = i32::from_le_bytes([pkt[base], pkt[base + 1], pkt[base + 2], pkt[base + 3]])
                as f32
                * INV_I32;
            let r0 =
                i32::from_le_bytes([pkt[base + 4], pkt[base + 5], pkt[base + 6], pkt[base + 7]])
                    as f32
                    * INV_I32;
            let (l1, r1) = if ch >= 4 {
                (
                    i32::from_le_bytes([
                        pkt[base + 8],
                        pkt[base + 9],
                        pkt[base + 10],
                        pkt[base + 11],
                    ]) as f32
                        * INV_I32,
                    i32::from_le_bytes([
                        pkt[base + 12],
                        pkt[base + 13],
                        pkt[base + 14],
                        pkt[base + 15],
                    ]) as f32
                        * INV_I32,
                )
            } else {
                (0.0, 0.0)
            };
            write(f, [l0, r0, l1, r1]);
        }
    }
    frames
}

/// Packs `count` 6-channel audio frames (`[-1.0, 1.0]`) into a UAC2 `EP1 IN` Isochronous packet buffer
/// (`16-bit` or `24-in-32-bit` left-justified PCM, `2` or `6` channels) and returns the packet byte length.
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
pub fn pack_uac2_in_packet(
    frames: &[[f32; 6]],
    count: usize,
    channels: usize,
    bits: u8,
    dst: &mut [u8; 256],
) -> usize {
    let ch = if channels <= 2 { 2usize } else { 6usize };
    let bytes_per_sample = if bits <= 16 { 2usize } else { 4usize };
    let frame_bytes = ch * bytes_per_sample;
    let max_frames = 256 / frame_bytes;
    let n = count.min(frames.len()).min(max_frames);
    let total_bytes = n * frame_bytes;

    for f in 0..n {
        let base = f * frame_bytes;
        let src = &frames[f];
        for c in 0..ch {
            let s = if src[c].is_finite() {
                src[c].clamp(-1.0, 1.0)
            } else {
                0.0
            };
            let off = base + c * bytes_per_sample;
            if bytes_per_sample == 2 {
                let q15 = (s * 32_767.0).clamp(-32_768.0, 32_767.0) as i16;
                dst[off..off + 2].copy_from_slice(&q15.to_le_bytes());
            } else {
                let q23 = (s * 8_388_607.0).clamp(-8_388_608.0, 8_388_607.0) as i32;
                let word = q23 << 8;
                dst[off..off + 4].copy_from_slice(&word.to_le_bytes());
            }
        }
    }
    total_bytes
}
