// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150 Setlist & Song Mode data structures + QSPI partition constants.
// Stored in free QSPI flash tail (`0x00FA_4000..0x00FA_C000`, 8 x 4 KiB sectors)
// and `.sdram_bss` in firmware RAM (5,280 B, zero DTCM/OCRAM impact).

use crate::{PRESET_SLOT_MAX, PRESET_SLOT_MIN, SCENE_COUNT, crc32_ieee};

pub const SETLIST_COUNT: usize = 8;
pub const SETLIST_MAX_SONGS: usize = 32;
pub const SETLIST_NAME_LEN: usize = 16;
pub const SETLIST_MAGIC: [u8; 4] = *b"OGS1";

/// Free contiguous QSPI flash tail after `NAM 11..15` (`0x00F9_4000..0x00FA_3000`).
pub const FLASH_SETLIST_BASE: u32 = 0x00FA_4000;
pub const FLASH_SETLIST_SECTOR_STRIDE: u32 = 0x1000; // 4 KiB per setlist (32 KiB total)

/// Returns the QSPI flash address for setlist `idx` (`0..8`).
#[inline]
pub const fn setlist_flash_addr(idx: usize) -> Option<u32> {
    if idx < SETLIST_COUNT {
        Some(FLASH_SETLIST_BASE + (idx as u32) * FLASH_SETLIST_SECTOR_STRIDE)
    } else {
        None
    }
}

/// Single ordered song entry inside a `Setlist` (20 bytes wire size).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SongEntry {
    pub name: [u8; SETLIST_NAME_LEN],
    pub preset_idx: u8,    // 1..=99
    pub default_scene: u8, // 0..=3 (S1..S4)
    pub bpm_tenths: u16,   // 0 = keep preset BPM, else 400..=3000 (40.0..=300.0 BPM)
}

impl SongEntry {
    pub const WIRE_LEN: usize = 20;

    pub const fn empty() -> Self {
        Self {
            name: [0; SETLIST_NAME_LEN],
            preset_idx: PRESET_SLOT_MIN as u8,
            default_scene: 0,
            bpm_tenths: 0,
        }
    }

    pub fn from_parts(name: &str, preset_idx: u8, default_scene: u8, bpm_tenths: u16) -> Self {
        let mut buf = [0u8; SETLIST_NAME_LEN];
        let src = name.as_bytes();
        let n = src.len().min(SETLIST_NAME_LEN);
        buf[..n].copy_from_slice(&src[..n]);
        Self {
            name: buf,
            preset_idx: preset_idx.clamp(PRESET_SLOT_MIN as u8, PRESET_SLOT_MAX as u8),
            default_scene: default_scene.min((SCENE_COUNT - 1) as u8),
            bpm_tenths: if bpm_tenths == 0 {
                0
            } else {
                bpm_tenths.clamp(400, 3000)
            },
        }
    }

    pub fn name_str(&self) -> &str {
        let end = self
            .name
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(SETLIST_NAME_LEN);
        core::str::from_utf8(&self.name[..end]).unwrap_or("Song")
    }

    pub fn encode_to(&self, out: &mut [u8]) {
        if out.len() < Self::WIRE_LEN {
            return;
        }
        out[0..16].copy_from_slice(&self.name);
        out[16] = self
            .preset_idx
            .clamp(PRESET_SLOT_MIN as u8, PRESET_SLOT_MAX as u8);
        out[17] = self.default_scene.min((SCENE_COUNT - 1) as u8);
        out[18..20].copy_from_slice(&self.bpm_tenths.to_le_bytes());
    }

    pub fn decode_from(bytes: &[u8]) -> Self {
        if bytes.len() < Self::WIRE_LEN {
            return Self::empty();
        }
        let mut name = [0u8; SETLIST_NAME_LEN];
        name.copy_from_slice(&bytes[0..16]);
        let bpm_raw = u16::from_le_bytes([bytes[18], bytes[19]]);
        Self {
            name,
            preset_idx: bytes[16].clamp(PRESET_SLOT_MIN as u8, PRESET_SLOT_MAX as u8),
            default_scene: bytes[17].min((SCENE_COUNT - 1) as u8),
            bpm_tenths: if bpm_raw == 0 {
                0
            } else {
                bpm_raw.clamp(400, 3000)
            },
        }
    }
}

/// Named ordered list of up to 32 songs (`660` bytes serialized).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Setlist {
    pub name: [u8; SETLIST_NAME_LEN],
    pub song_count: u8,
    pub songs: [SongEntry; SETLIST_MAX_SONGS],
}

impl Setlist {
    pub const WIRE_LEN: usize = 16 + 1 + 3 + SETLIST_MAX_SONGS * SongEntry::WIRE_LEN; // 660 B
    pub const FLASH_RECORD_LEN: usize = 8 + Self::WIRE_LEN; // magic(4) + crc32(4) + data(660) = 668 B

    pub const fn empty() -> Self {
        Self {
            name: [0; SETLIST_NAME_LEN],
            song_count: 0,
            songs: [SongEntry::empty(); SETLIST_MAX_SONGS],
        }
    }

    pub fn set_name(&mut self, s: &str) {
        self.name.fill(0);
        let b = s.as_bytes();
        let n = b.len().min(SETLIST_NAME_LEN);
        self.name[..n].copy_from_slice(&b[..n]);
    }

    pub fn name_str(&self) -> &str {
        let end = self
            .name
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(SETLIST_NAME_LEN);
        core::str::from_utf8(&self.name[..end]).unwrap_or("Setlist")
    }

    pub fn encode(&self, out: &mut [u8; Self::WIRE_LEN]) {
        out.fill(0);
        out[0..16].copy_from_slice(&self.name);
        out[16] = self.song_count.min(SETLIST_MAX_SONGS as u8);
        for (i, song) in self.songs.iter().enumerate() {
            let off = 20 + i * SongEntry::WIRE_LEN;
            song.encode_to(&mut out[off..off + SongEntry::WIRE_LEN]);
        }
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < Self::WIRE_LEN {
            return None;
        }
        let mut name = [0u8; SETLIST_NAME_LEN];
        name.copy_from_slice(&bytes[0..16]);
        let song_count = bytes[16].min(SETLIST_MAX_SONGS as u8);
        let mut songs = [SongEntry::empty(); SETLIST_MAX_SONGS];
        for (i, slot) in songs.iter_mut().enumerate() {
            let off = 20 + i * SongEntry::WIRE_LEN;
            *slot = SongEntry::decode_from(&bytes[off..off + SongEntry::WIRE_LEN]);
        }
        Some(Self {
            name,
            song_count,
            songs,
        })
    }

    pub fn encode_flash_record(&self, out: &mut [u8; Self::FLASH_RECORD_LEN]) {
        let mut payload = [0u8; Self::WIRE_LEN];
        self.encode(&mut payload);
        let crc = crc32_ieee(&payload);
        out[0..4].copy_from_slice(&SETLIST_MAGIC);
        out[4..8].copy_from_slice(&crc.to_le_bytes());
        out[8..8 + Self::WIRE_LEN].copy_from_slice(&payload);
    }

    pub fn decode_flash_record(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < Self::FLASH_RECORD_LEN || bytes[0..4] != SETLIST_MAGIC {
            return None;
        }
        let expected = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        let payload = &bytes[8..8 + Self::WIRE_LEN];
        if crc32_ieee(payload) != expected {
            return None;
        }
        Self::decode(payload)
    }

    /// Steps to next/previous song index with wrap-around across `0..song_count`.
    #[inline]
    pub fn step_song(&self, current: u8, delta: i32) -> u8 {
        let cnt = self.song_count.min(SETLIST_MAX_SONGS as u8) as i32;
        if cnt <= 0 {
            return 0;
        }
        let cur = (current as i32).clamp(0, cnt - 1);
        (((cur + delta) % cnt) + cnt) as u8 % (cnt as u8)
    }

    /// Returns the song immediately following `current` (for LCD "NEXT:" preview).
    pub fn next_song(&self, current: u8) -> Option<&SongEntry> {
        let cnt = self.song_count.min(SETLIST_MAX_SONGS as u8);
        if cnt == 0 {
            return None;
        }
        let next = self.step_song(current, 1) as usize;
        self.songs.get(next)
    }
}

/// Complete bank of 8 named setlists (`5,280` bytes serialized, fits cleanly in `.sdram_bss`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetlistBank {
    pub lists: [Setlist; SETLIST_COUNT],
}

impl Default for SetlistBank {
    fn default() -> Self {
        Self::defaults()
    }
}

impl SetlistBank {
    pub const fn empty() -> Self {
        Self {
            lists: [Setlist::empty(); SETLIST_COUNT],
        }
    }

    pub fn reset_defaults(&mut self) {
        for i in 0..SETLIST_COUNT {
            let list = &mut self.lists[i];
            list.name.fill(0);
            list.song_count = 0;
            for song in list.songs.iter_mut() {
                song.name.fill(0);
                song.preset_idx = PRESET_SLOT_MIN as u8;
                song.default_scene = 0;
                song.bpm_tenths = 0;
            }
        }
        self.lists[0].set_name("Live Set 1");
        self.lists[0].song_count = 4;
        self.lists[0].songs[0] = SongEntry::from_parts("Opening Riff", 1, 0, 1240);
        self.lists[0].songs[1] = SongEntry::from_parts("Clean Verse", 2, 0, 960);
        self.lists[0].songs[2] = SongEntry::from_parts("Big Chorus", 1, 2, 1320);
        self.lists[0].songs[3] = SongEntry::from_parts("Outro Solo", 3, 3, 1400);
        for i in 1..SETLIST_COUNT {
            let mut nm = [0u8; SETLIST_NAME_LEN];
            nm[..8].copy_from_slice(b"Setlist ");
            nm[8] = b'1' + (i as u8);
            self.lists[i].name = nm;
        }
    }

    pub fn defaults() -> Self {
        let mut bank = Self::empty();
        bank.reset_defaults();
        bank
    }
}
