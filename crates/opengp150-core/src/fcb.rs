// SPDX-License-Identifier: GPL-3.0-only
// Clean-room NXP i.MX RT106x FlexSPI Configuration Block (FCB) & LUT definitions for GP-150.

/// Magic tag `"FCFB"` at FCB offset `0x000`.
pub const FCB_TAG: u32 = 0x4246_4346;
/// Structure version `V1.4.0` (`0x5601_0400`) at FCB offset `0x004`.
pub const FCB_VERSION: u32 = 0x5601_0400;
/// NXP i.MX RT106x Image Vector Table (IVT) magic header (`tag=0xD1, len=0x0020, ver=0x41`).
pub const IMXRT_IVT_HEADER: u32 = 0x4120_00D1;

/// BootROM FCB read sequence mode for GP-150 16 MiB SPI NOR flash (`0x0000_0000`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FcbReadMode {
    /// 1-1-4 Quad Output Fast Read (`0x6B` + 24-bit addr + 8 dummy + quad read), matching ROM table `0x0003_3668` seq 2.
    QuadOutput6b,
    /// 1-1-1 Fast Read (`0x0B` + 24-bit addr + 8 dummy + 1-bit read), matching ROM table `0x0003_3668` seq 1 (works even with QE=0).
    FastRead1b0b,
}

#[inline]
fn put_u32(buf: &mut [u8; 512], off: usize, val: u32) {
    let b = val.to_le_bytes();
    buf[off] = b[0];
    buf[off + 1] = b[1];
    buf[off + 2] = b[2];
    buf[off + 3] = b[3];
}

/// Builds a 512-byte i.MX RT106x FlexSPI Configuration Block (`flexspi_nor_config_t`) for
/// GP-150 (`16 MiB` SPI NOR on FlexSPI1 Port A1, Sector 0 = flash offset `0x0000_0000`).
pub fn build_gp150_fcb(mode: FcbReadMode) -> [u8; 512] {
    let mut fcb = [0u8; 512];

    // memConfig (0x000..0x1BF)
    put_u32(&mut fcb, 0x000, FCB_TAG);
    put_u32(&mut fcb, 0x004, FCB_VERSION);
    // 0x008 reserved0 = 0
    fcb[0x00C] = 1; // readSampleClkSrc: LoopbackFromDqsPad (verified in stock init 0x10a54)
    fcb[0x00D] = 3; // csHoldTime = 3 (verified in 0x33778)
    fcb[0x00E] = 3; // csSetupTime = 3 (verified in 0x33778)
    fcb[0x00F] = 0; // columnAddressWidth = 0

    // 0x010..0x03F: deviceModeCfgEnable=0, configCmdEnable=0 (all 0)
    // 0x040: controllerMiscOption = 0
    fcb[0x044] = 1; // deviceType = SerialNOR
    fcb[0x045] = match mode {
        FcbReadMode::QuadOutput6b => 4, // QuadPads
        FcbReadMode::FastRead1b0b => 1, // SinglePad
    };
    fcb[0x046] = 3; // serialClkFreq = 3 (60 MHz safe cold-boot clock for BootROM; app scales to 120 MHz)
    fcb[0x047] = 0; // lutCustomSeqEnable = 0

    put_u32(&mut fcb, 0x050, 16 * 1024 * 1024); // sflashA1Size = 16 MiB

    // lookupTable[64] starts at offset 0x080
    // Seq 0 (BootROM XIP / NOR read)
    match mode {
        FcbReadMode::QuadOutput6b => {
            put_u32(&mut fcb, 0x080, 0x0818_046B); // CMD 0x6B (1 pad), RADDR 24-bit (1 pad)
            put_u32(&mut fcb, 0x084, 0x2604_3208); // DUMMY 8 cycles (4 pad), READ (4 pad)
        }
        FcbReadMode::FastRead1b0b => {
            put_u32(&mut fcb, 0x080, 0x0818_040B); // CMD 0x0B (1 pad), RADDR 24-bit (1 pad)
            put_u32(&mut fcb, 0x084, 0x2404_3008); // DUMMY 8 cycles (1 pad), READ (1 pad)
        }
    }
    // Seq 1: Read Status Register 1 (0x05)
    put_u32(&mut fcb, 0x080 + 4 * 4, 0x2404_0405);
    // Seq 3: Write Enable (0x06)
    put_u32(&mut fcb, 0x080 + 12 * 4, 0x0000_0406);
    // Seq 5: Erase Sector 4 KB (0x20)
    put_u32(&mut fcb, 0x080 + 20 * 4, 0x0818_0420);
    // Seq 9: Page Program 1-1-1 (0x02)
    put_u32(&mut fcb, 0x080 + 36 * 4, 0x0818_0402);
    put_u32(&mut fcb, 0x080 + 37 * 4, 0x0000_2004);
    // Seq 11: Chip Erase (0xC7)
    put_u32(&mut fcb, 0x080 + 44 * 4, 0x0000_04C7);

    // Serial NOR config parameters (0x1C0..0x1FF)
    put_u32(&mut fcb, 0x1C0, 256); // pageSize
    put_u32(&mut fcb, 0x1C4, 4096); // sectorSize
    fcb[0x1C8] = 1; // ipcmdSerialClkFreq = 30 MHz
    fcb[0x1C9] = 1; // isUniformBlockSize = true
    put_u32(&mut fcb, 0x1D0, 65536); // blockSize = 64 KiB

    fcb
}

#[cfg(test)]
mod tests {
    use super::*;

    fn le32(b: &[u8], off: usize) -> u32 {
        u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
    }

    #[test]
    fn fcb_layout_matches_imxrt1060_nor_spec() {
        let q = build_gp150_fcb(FcbReadMode::QuadOutput6b);
        assert_eq!(q.len(), 512);
        assert_eq!(le32(&q, 0x000), 0x4246_4346); // "FCFB"
        assert_eq!(le32(&q, 0x004), 0x5601_0400);
        assert_eq!(q[0x00C], 1);
        assert_eq!(q[0x00D], 3);
        assert_eq!(q[0x00E], 3);
        assert_eq!(q[0x044], 1);
        assert_eq!(q[0x045], 4);
        assert_eq!(q[0x046], 3);
        assert_eq!(le32(&q, 0x050), 16 * 1024 * 1024);
        assert_eq!(le32(&q, 0x080), 0x0818_046B);
        assert_eq!(le32(&q, 0x084), 0x2604_3208);
        assert_eq!(le32(&q, 0x1C0), 256);
        assert_eq!(le32(&q, 0x1C4), 4096);
        assert_eq!(le32(&q, 0x1D0), 65536);

        let s = build_gp150_fcb(FcbReadMode::FastRead1b0b);
        assert_eq!(s[0x045], 1);
        assert_eq!(le32(&s, 0x080), 0x0818_040B);
        assert_eq!(le32(&s, 0x084), 0x2404_3008);
    }
}
