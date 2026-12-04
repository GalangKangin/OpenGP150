// SPDX-License-Identifier: GPL-3.0-only
use std::time::Duration;
use opengp150::firmware::FirmwarePackage;
use opengp150::link::{Link, TargetLink};
use opengp150::protocol::{
    CMD_MODE2_FW_BLOCK, CMD_MODE2_FW_FINISH, CMD_MODE2_FW_HEAD, CMD_MODE2_FW_SPEC,
    CMD_MODE2_FW_VERIFY, MODE2_FW_BLOCK_SIZE, build_mode2_fw_block,
    build_mode2_fw_head, build_mode2_region_spec,
};

fn main() -> Result<(), String> {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "../OpenGP150-FW-0.3.0-alpha-hotfix.3.bin".to_string());
    let bin = std::fs::read(&path)
        .map_err(|e| format!("read bin {path}: {e}"))?;
    let pkg = FirmwarePackage::parse(&bin)?;

    let mut target = TargetLink::Hardware(Link::connect(None)?);
    eprintln!("Initial mode={:?}", target.session_mode());
    if target.session_mode() != Some(0) {
        eprintln!("Rebooting to bootloader...");
        target.reboot_to_bootloader()?;
    }
    let TargetLink::Hardware(ref mut link) = target else {
        return Err("not hardware".into());
    };

    let head = build_mode2_fw_head(&bin)?;
    let t0 = std::time::Instant::now();
    let r = link.command_with_timeout(0, CMD_MODE2_FW_HEAD, &head, false, true, Duration::from_millis(2000));
    eprintln!("0x00070 sub=0 ({:?}) => {:?}", t0.elapsed(), r);
    std::thread::sleep(Duration::from_millis(50));

    for (ri, reg) in pkg.regions.iter().enumerate() {
        let spec = build_mode2_region_spec(
            u16::from(reg.kind),
            reg.crc16_expected,
            u16::from(reg.pad),
            reg.load_addr,
            reg.data.len() as u32,
        );
        let t0 = std::time::Instant::now();
        let r = link.command_with_timeout(1, CMD_MODE2_FW_SPEC, &spec, true, true, Duration::from_millis(8000));
        eprintln!("region {ri} 0x00020 sub=1 ({:?}) => {:?}", t0.elapsed(), r);

        let chunks: Vec<_> = reg.data.chunks(MODE2_FW_BLOCK_SIZE).enumerate().collect();
        let total = chunks.len();
        for (bi, chunk) in chunks {
            let block_idx = u16::try_from(bi + 1).map_err(|_| "overflow".to_string())?;
            let payload = build_mode2_fw_block(block_idx, chunk);
            let t0 = std::time::Instant::now();
            let r = link.command_with_timeout(1, CMD_MODE2_FW_BLOCK, &payload, true, true, Duration::from_millis(5000))?;
            if bi < 5 || bi % 15 == 0 || bi + 2 >= total {
                eprintln!("  block {}/{total} ({:?}) => {:?}", bi + 1, t0.elapsed(), r);
            }
        }

        let t0 = std::time::Instant::now();
        let r = link.command_with_timeout(1, CMD_MODE2_FW_VERIFY, &[0x50, 0x00, 0x02, 0x00], true, true, Duration::from_millis(8000));
        eprintln!("region {ri} 0x00050 sub=1 ({:?}) => {:?}", t0.elapsed(), r);
    }

    eprintln!("Exiting via 0x00060...");
    let _ = link.command_with_timeout(0, CMD_MODE2_FW_FINISH, &[0x60, 0x00, 0x02, 0x00], false, true, Duration::from_millis(2000));
    drop(target);
    std::thread::sleep(Duration::from_millis(4500));
    Ok(())
}
